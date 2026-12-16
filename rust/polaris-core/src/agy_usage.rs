//! What Antigravity has used, read from its own conversation databases
//! (`~/.gemini/antigravity*/conversations/*.db`), for the Usage tab's Cost and Tokens views.
//! Ports the Electron server's `usage/antigravityUsageReader.ts`.
//!
//! Each database keeps usage as protobuf blobs: `gen_metadata` (one per model call) and `steps`
//! (per step). The same call can appear in both and in several files (a forked conversation
//! copies its parent), so records that share any identity key are merged into one, keeping the
//! larger count of each kind. Only a copy of each file is opened, never the live one.

use crate::history::{Entry, Tokens};
use crate::model::{ProviderKind, new_id};
use rusqlite::Connection;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// A protobuf message's fields by number. Only what the usage records need.
#[derive(Default)]
struct Fields(HashMap<u64, Vec<Field>>);

enum Field {
    Num(u64),
    Bytes(Vec<u8>),
}

fn varint(bytes: &[u8], at: &mut usize) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..70).step_by(7) {
        let b = *bytes.get(*at)?;
        *at += 1;
        if shift == 63 && b > 1 {
            return None;
        }
        value |= u64::from(b & 127).checked_shl(shift)?;
        if b < 128 {
            return Some(value);
        }
    }
    None
}

impl Fields {
    /// `None` for anything that is not well-formed protobuf.
    fn parse(bytes: &[u8]) -> Option<Fields> {
        let (mut at, mut out) = (0, Fields::default());
        while at < bytes.len() {
            let tag = varint(bytes, &mut at)?;
            let (number, wire) = (tag / 8, tag % 8);
            if number == 0 {
                return None;
            }
            let field = match wire {
                0 => Field::Num(varint(bytes, &mut at)?),
                // Fixed-width numbers are not read; they are skipped.
                1 | 5 => {
                    at = at.checked_add(if wire == 1 { 8 } else { 4 }).filter(|e| *e <= bytes.len())?;
                    continue;
                }
                2 => {
                    let len = usize::try_from(varint(bytes, &mut at)?).ok()?;
                    let end = at.checked_add(len).filter(|e| *e <= bytes.len())?;
                    let f = Field::Bytes(bytes[at..end].to_vec());
                    at = end;
                    f
                }
                _ => return None,
            };
            out.0.entry(number).or_default().push(field);
        }
        Some(out)
    }

    fn num(&self, key: u64) -> u64 {
        match self.0.get(&key).and_then(|v| v.first()) {
            Some(Field::Num(n)) => *n,
            _ => 0,
        }
    }

    fn bytes(&self, key: u64) -> Option<&[u8]> {
        match self.0.get(&key).and_then(|v| v.first()) {
            Some(Field::Bytes(b)) => Some(b),
            _ => None,
        }
    }

    fn nested(&self, key: u64) -> Fields {
        self.bytes(key).and_then(Fields::parse).unwrap_or_default()
    }

    fn text(&self, key: u64) -> String {
        self.bytes(key).and_then(|b| std::str::from_utf8(b).ok()).map(|s| s.trim().to_owned()).unwrap_or_default()
    }

    /// Unix seconds from a `{seconds, nanos}` message.
    fn timestamp(&self) -> Option<u64> {
        Some(self.num(1)).filter(|s| *s > 0)
    }
}

const MODEL_IDS: &[(u64, &str)] = &[
    (246, "gemini-2.5-pro"),
    (312, "gemini-2.5-flash"),
    (313, "gemini-2.5-flash-thinking"),
    (329, "gemini-2.5-flash-thinking"),
    (330, "gemini-2.5-flash-lite"),
    (281, "claude-sonnet-4"),
    (282, "claude-sonnet-4"),
    (290, "claude-opus-4"),
    (291, "claude-opus-4"),
    (333, "claude-sonnet-4-5"),
    (334, "claude-sonnet-4-5"),
    (340, "claude-haiku-4-5"),
    (341, "claude-haiku-4-5"),
    (1026, "claude-opus-4-6"),
    (1035, "claude-sonnet-4-6"),
    (1016, "gemini-3.1-pro"),
    (1036, "gemini-3.1-pro"),
    (1037, "gemini-3.1-pro"),
    (1018, "gemini-3-flash-preview"),
    (1084, "gemini-3-flash-preview"),
    (1047, "gemini-3-flash-preview"),
];

fn known_model(id: u64) -> Option<&'static str> {
    MODEL_IDS.iter().find(|(k, _)| *k == id).map(|(_, v)| *v)
}

/// A display name made into a price-table id: "Claude Opus 5.5 (High)" → "claude-opus-5-5".
fn model_name(name: &str, id: u64) -> String {
    if !name.is_empty() {
        let mut n = name.to_lowercase();
        if let Some(open) = n.rfind('(').filter(|_| n.ends_with(')')) {
            n.truncate(open);
        }
        let n = n.trim().replace(' ', "-");
        if n.starts_with("claude-") {
            return reorder_claude(&n).replace('.', "-");
        }
        return n;
    }
    known_model(id).map(str::to_owned).unwrap_or_else(|| if id > 0 { format!("antigravity-model-{id}") } else { String::new() })
}

/// `claude-4.5-sonnet` → `claude-sonnet-4.5` (the version moved behind the family).
fn reorder_claude(n: &str) -> String {
    let rest = &n["claude-".len()..];
    let Some((version, family)) = rest.split_once('-') else { return n.to_owned() };
    let is_version = version.starts_with('4') && version.chars().all(|c| c.is_ascii_digit() || c == '.');
    let family_word = family.split('-').next().unwrap_or("");
    if is_version && matches!(family_word, "sonnet" | "opus" | "haiku") {
        format!("claude-{family}-{version}")
    } else {
        n.to_owned()
    }
}

struct Metadata {
    model: String,
    at: Option<u64>,
    usages: Vec<Fields>,
}

fn metadata(bytes: &[u8], step: bool) -> Option<Metadata> {
    let root = Fields::parse(bytes)?;
    if !step && root.bytes(1).is_none() {
        return None;
    }
    let data = if step { root } else { root.nested(1) };
    let model = if step { data.nested(24) } else { Fields::default() };
    let model = if step { &model } else { &data };
    let usage_key = if step { 9 } else { 4 };
    let mut usages: Vec<Fields> = data.bytes(usage_key).and_then(Fields::parse).into_iter().collect();
    for retry in data.0.get(&(if step { 28 } else { 17 })).into_iter().flatten() {
        let Field::Bytes(b) = retry else { return None };
        usages.extend(Fields::parse(b)?.bytes(2).and_then(Fields::parse));
    }
    let name = if step { model.text(12) } else { model.text(19) };
    let name = if name.is_empty() { model.text(if step { 8 } else { 21 }) } else { name };
    let at = if step {
        data.nested(8).timestamp().or_else(|| data.nested(1).timestamp())
    } else {
        data.nested(9).nested(4).timestamp()
    };
    Some(Metadata { model: model_name(&name, model.num(if step { 1 } else { 3 })), at, usages })
}

/// One usage record before merging.
struct Candidate {
    entry: Entry,
    keys: Vec<String>,
    /// 2: its own time, 1: the conversation's, 0: the file's.
    time_quality: u8,
}

fn read_database(db: &Connection, session: &str, file_time: u64) -> rusqlite::Result<Vec<Candidate>> {
    let has = |t: &str| db.query_row("select 1 from sqlite_master where type='table' and name=?1", [t], |_| Ok(())).is_ok();
    if !has("gen_metadata") && !has("steps") {
        return Err(rusqlite::Error::InvalidQuery);
    }
    let read = |sql: &str, step: bool| -> rusqlite::Result<Vec<(i64, Metadata)>> {
        let mut st = db.prepare(sql)?;
        let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?)))?;
        let mut out = vec![];
        for row in rows {
            let (idx, blob) = row?;
            out.push((idx, metadata(&blob, step).ok_or(rusqlite::Error::InvalidQuery)?));
        }
        Ok(out)
    };
    let generations = if has("gen_metadata") { read("SELECT idx, data FROM gen_metadata ORDER BY idx", false)? } else { vec![] };
    let steps = if has("steps") { read("SELECT idx, metadata FROM steps WHERE metadata IS NOT NULL ORDER BY idx", true)? } else { vec![] };
    let mut conversation_time = None;
    if has("trajectory_metadata_blob") {
        let mut st = db.prepare("SELECT data FROM trajectory_metadata_blob")?;
        for blob in st.query_map([], |r| r.get::<_, Vec<u8>>(0))?.flatten() {
            conversation_time = conversation_time.or_else(|| Fields::parse(&blob).and_then(|f| f.nested(2).timestamp()));
        }
    }
    let generation_models: HashMap<i64, &str> = generations.iter().map(|(i, m)| (*i, m.model.as_str())).collect();
    let mut out = vec![];
    for (source, list) in [("step", &steps), ("generation", &generations)] {
        for (index, (idx, meta)) in list.iter().enumerate() {
            for (u_index, usage) in meta.usages.iter().enumerate() {
                let output = usage.num(3).max(usage.num(9) + usage.num(10));
                let tokens = Tokens { input: usage.num(2), cache_read: usage.num(5), cache_write: usage.num(4), output };
                if tokens.total() == 0 {
                    continue;
                }
                let keys: Vec<String> = [11u64, 12, 7].into_iter().filter_map(|k| Some(usage.text(k)).filter(|t| !t.is_empty()).map(|t| format!("antigravity:{k}:{t}"))).collect();
                let model = known_model(usage.num(1)).map(str::to_owned).filter(|m| !m.is_empty())
                    .or_else(|| Some(meta.model.clone()).filter(|m| !m.is_empty()))
                    .or_else(|| if source == "step" { generation_models.get(idx).map(|m| (*m).to_owned()).filter(|m| !m.is_empty()) } else { None })
                    .or_else(|| Some(model_name("", usage.num(1))).filter(|m| !m.is_empty()))
                    .unwrap_or_else(|| "antigravity-unknown".to_owned());
                let key = keys.first().cloned().unwrap_or_else(|| format!("antigravity:{session}:{source}:{index}:{u_index}"));
                out.push(Candidate {
                    entry: Entry {
                        at: meta.at.or(conversation_time).unwrap_or(file_time),
                        provider: ProviderKind::Antigravity,
                        model,
                        cwd: String::new(),
                        tokens,
                        cost: None,
                        fast: false,
                        key: Some(key),
                    },
                    keys,
                    time_quality: if meta.at.is_some() { 2 } else if conversation_time.is_some() { 1 } else { 0 },
                });
            }
        }
    }
    Ok(out)
}

fn databases(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let path = e.path();
        match e.file_type() {
            Ok(k) if k.is_dir() => databases(&path, out),
            Ok(k) if k.is_file() && path.extension().is_some_and(|x| x == "db") => out.push(path),
            _ => {}
        }
    }
}

fn open_copy(source: &Path, f: impl FnOnce(&Connection) -> rusqlite::Result<Vec<Candidate>>) -> Option<Vec<Candidate>> {
    let tmp = std::env::temp_dir().join(new_id("polaris-agy"));
    crate::store::private_dir(&tmp).ok()?;
    let result = (|| {
        let db = tmp.join("copy.sqlite");
        std::fs::copy(source, &db).ok()?;
        let mut wal = source.as_os_str().to_owned();
        wal.push("-wal");
        if Path::new(&wal).exists() {
            std::fs::copy(&wal, tmp.join("copy.sqlite-wal")).ok()?;
        }
        f(&Connection::open(&db).ok()?).ok()
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    result
}

/// Merges candidates that share an identity key into one (union-find, as the Electron reader does).
fn merge(candidates: Vec<Candidate>) -> Vec<Entry> {
    fn find(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    let mut groups: Vec<Option<Candidate>> = vec![];
    let mut parent: Vec<usize> = vec![];
    let mut owner: HashMap<String, usize> = HashMap::new();
    for c in candidates {
        let at = groups.len();
        let keys = c.keys.clone();
        groups.push(Some(c));
        parent.push(at);
        for key in keys {
            if let Some(&other) = owner.get(&key) {
                let (a, b) = (find(&mut parent, at), find(&mut parent, other));
                if a != b {
                    // The earlier group is the one that stays.
                    let (keep, drop) = (a.min(b), a.max(b));
                    let (first, second) = (groups[keep].take(), groups[drop].take());
                    if let (Some(first), Some(second)) = (first, second) {
                        groups[keep] = Some(combine(first, second));
                    }
                    parent[drop] = keep;
                }
            }
            owner.insert(key, at);
        }
    }
    groups.into_iter().flatten().map(|c| c.entry).collect()
}

/// `first` came earlier, so its identity wins; the larger of each count and the better time stay.
fn combine(first: Candidate, second: Candidate) -> Candidate {
    let a_better = first.time_quality > second.time_quality || (first.time_quality == second.time_quality && first.entry.at <= second.entry.at);
    let (best_at, best_quality) = if a_better { (first.entry.at, first.time_quality) } else { (second.entry.at, second.time_quality) };
    let (x, y) = (first.entry.tokens, second.entry.tokens);
    let mut entry = first.entry;
    if entry.model == "antigravity-unknown" {
        entry.model = second.entry.model;
    }
    entry.at = best_at;
    entry.tokens = Tokens { input: x.input.max(y.input), cache_read: x.cache_read.max(y.cache_read), cache_write: x.cache_write.max(y.cache_write), output: x.output.max(y.output) };
    let mut keys = first.keys;
    for k in second.keys {
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    Candidate { entry, keys, time_quality: best_quality }
}

/// Every model call recorded under `dirs` (each a `conversations` folder).
pub fn scan(dirs: &[PathBuf]) -> Vec<Entry> {
    let mut files = vec![];
    for dir in dirs {
        databases(dir, &mut files);
    }
    let mut seen = std::collections::HashSet::new();
    let mut all = vec![];
    for path in files {
        let canonical = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if !seen.insert(canonical) {
            continue;
        }
        let file_time = std::fs::metadata(&path).ok().and_then(|m| m.modified().ok()).and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        let session = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        all.extend(open_copy(&path, |db| read_database(db, &session, file_time)).unwrap_or_default());
    }
    merge(all)
}

/// Antigravity's conversation folders: the CLI's, and the IDE's.
pub fn default_dirs() -> Vec<PathBuf> {
    let gemini = crate::platform::home().join(".gemini");
    ["antigravity-cli/conversations", "antigravity/conversations"].iter().map(|r| gemini.join(r)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn varint_bytes(mut v: u64) -> Vec<u8> {
        let mut out = vec![];
        loop {
            let b = (v & 127) as u8;
            v >>= 7;
            if v == 0 {
                out.push(b);
                return out;
            }
            out.push(b | 128);
        }
    }
    fn num(field: u64, v: u64) -> Vec<u8> {
        [varint_bytes(field * 8), varint_bytes(v)].concat()
    }
    fn bytes(field: u64, b: &[u8]) -> Vec<u8> {
        [varint_bytes(field * 8 + 2), varint_bytes(b.len() as u64), b.to_vec()].concat()
    }

    /// A `gen_metadata` blob: usage with `uncached`, `cached`, `output`, an id and a time.
    fn generation(uncached: u64, cached: u64, output: u64, call: &str, at: u64, model: &str) -> Vec<u8> {
        let usage = [num(2, uncached), num(5, cached), num(3, output), bytes(11, call.as_bytes())].concat();
        let data = [bytes(4, &usage), bytes(19, model.as_bytes()), bytes(9, &bytes(4, &num(1, at)))].concat();
        bytes(1, &data)
    }

    fn database(path: &Path, blobs: &[Vec<u8>]) {
        let db = Connection::open(path).unwrap();
        db.execute_batch("create table gen_metadata (idx integer primary key, data blob);").unwrap();
        for (i, b) in blobs.iter().enumerate() {
            db.execute("insert into gen_metadata values (?1, ?2)", rusqlite::params![i as i64, b]).unwrap();
        }
    }

    #[test]
    fn protobuf_fields() {
        let f = Fields::parse(&[num(1, 300), bytes(2, b"hi"), bytes(3, &num(1, 7))].concat()).unwrap();
        assert_eq!((f.num(1), f.text(2), f.nested(3).num(1)), (300, "hi".to_owned(), 7));
        assert!(Fields::parse(&[0x0a, 0x05, 1]).is_none(), "a truncated field is refused");
        assert!(Fields::parse(&[0x00]).is_none(), "field number 0 is refused");
    }

    #[test]
    fn names_become_price_table_ids() {
        assert_eq!(model_name("Claude Opus 5.5 (High)", 0), "claude-opus-5-5");
        assert_eq!(model_name("Claude 4.5 Sonnet", 0), "claude-sonnet-4-5");
        assert_eq!(model_name("Gemini 3.1 Pro (Low)", 0), "gemini-3.1-pro");
        assert_eq!(model_name("", 1016), "gemini-3.1-pro");
        assert_eq!(model_name("", 99999), "antigravity-model-99999");
        assert_eq!(model_name("", 0), "");
    }

    #[test]
    fn reads_calls_and_counts_a_forked_copy_once() {
        let dir = std::env::temp_dir().join(new_id("agy-usage"));
        std::fs::create_dir_all(dir.join("a")).unwrap();
        let now = crate::model::now_secs();
        // The second file repeats call "c1" (a fork) with a larger count, and adds "c2".
        database(&dir.join("a/one.db"), &[generation(100, 40, 10, "c1", now - 60, "Gemini 3.1 Pro (High)")]);
        database(&dir.join("a/two.db"), &[generation(100, 40, 12, "c1", now - 60, "Gemini 3.1 Pro (High)"), generation(5, 0, 2, "c2", now - 30, "Gemini 3.1 Pro (High)")]);
        let found = scan(std::slice::from_ref(&dir));
        assert_eq!(found.len(), 2, "c1 counts once");
        let c1 = found.iter().find(|e| e.tokens.input == 100).unwrap();
        assert_eq!((c1.tokens.cache_read, c1.tokens.output), (40, 12), "the larger count wins");
        assert_eq!((c1.provider, c1.model.as_str(), c1.at), (ProviderKind::Antigravity, "gemini-3.1-pro", now - 60));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_broken_file_is_skipped() {
        let dir = std::env::temp_dir().join(new_id("agy-usage"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("bad.db"), b"not a database").unwrap();
        database(&dir.join("good.db"), &[generation(1, 0, 1, "k", crate::model::now_secs(), "x")]);
        assert_eq!(scan(std::slice::from_ref(&dir)).len(), 1);
        std::fs::remove_dir_all(dir).ok();
    }
}
