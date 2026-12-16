//! The ACP agent registry (<https://github.com/agentclientprotocol/registry>) and agents added by hand.
//!
//! The registry is one public JSON file, fetched with `curl` only when you open "Browse the
//! registry" (nothing about you is sent). An entry is added as an [`AcpAgent`] that runs through
//! `npx` or `uvx`, as Electron's `AcpRegistrySupport` does, with the same rule: the package must
//! be pinned to an exact version. Entries that ship only as a downloaded binary are listed but
//! cannot be added: Polaris does not download or unpack programs.

use crate::model::AcpAgent;
use anyhow::{Context, Result, bail};
use serde_json::Value;

pub const REGISTRY_URL: &str = "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";
const MAX_BYTES: usize = 1024 * 1024;

/// How an entry runs, from the registry's `distribution`.
#[derive(Clone, Debug, PartialEq)]
pub enum Launch {
    Npx { package: String, args: Vec<String>, env: Vec<(String, String)> },
    Uvx { package: String, args: Vec<String>, env: Vec<(String, String)> },
    /// Only a platform binary archive: not supported here.
    BinaryOnly,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RegistryAgent {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub launch: Launch,
}

impl RegistryAgent {
    /// The program the entry needs on this machine.
    pub fn runner(&self) -> Option<&'static str> {
        match self.launch {
            Launch::Npx { .. } => Some("npx"),
            Launch::Uvx { .. } => Some("uvx"),
            Launch::BinaryOnly => None,
        }
    }

    pub fn to_agent(&self) -> Option<AcpAgent> {
        let (command, args, env) = match &self.launch {
            Launch::Npx { package, args, env } => ("npx", [vec!["-y".to_owned(), package.clone()], args.clone()].concat(), env),
            Launch::Uvx { package, args, env } => ("uvx", [vec![package.clone()], args.clone()].concat(), env),
            Launch::BinaryOnly => return None,
        };
        Some(AcpAgent { id: self.id.clone(), name: self.name.clone(), command: command.into(), args, env: env.clone(), version: self.version.clone(), source: "registry".into() })
    }
}

fn valid_id(id: &str) -> bool {
    id.len() <= 128 && id.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit()) && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
}

/// `name@1.2.3` (an npm package, scoped or not) or `name==1.2.3` / `name@1.2.3` (a Python one):
/// anything that is not an exact version could change under you.
fn pinned(package: &str, python: bool) -> bool {
    if package.len() > 256 || package.chars().any(char::is_whitespace) {
        return false;
    }
    let (name, version) = match package.rfind(['@', '=']) {
        Some(at) if at > 0 => {
            let (n, v) = package.split_at(at);
            let n = n.strip_suffix('=').unwrap_or(n);
            if !python && v.starts_with('=') {
                return false;
            }
            (n, v.trim_start_matches(['@', '=']))
        }
        _ => return false,
    };
    let version = version.strip_prefix('v').unwrap_or(version);
    let core = version.split(['-', '+']).next().unwrap_or("");
    let parts: Vec<&str> = core.split('.').collect();
    !name.is_empty() && parts.len() == 3 && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_owned)).take(64).collect()
}

fn env_of(v: &Value) -> Vec<(String, String)> {
    v.as_object().into_iter().flatten().filter_map(|(k, x)| Some((k.clone(), x.as_str()?.to_owned()))).collect()
}

/// Reads the registry file. Entries that do not fit the rules are left out.
pub fn parse_registry(json: &str) -> Result<Vec<RegistryAgent>> {
    let v: Value = serde_json::from_str(json).context("The registry is not valid JSON")?;
    let list = v["agents"].as_array().context("The registry has no agents")?;
    let mut out = vec![];
    for a in list.iter().take(512) {
        let (Some(id), Some(name)) = (a["id"].as_str(), a["name"].as_str()) else { continue };
        if !valid_id(id) || name.trim().is_empty() {
            continue;
        }
        let d = &a["distribution"];
        let launch = if let Some(p) = d["npx"]["package"].as_str().filter(|p| pinned(p, false)) {
            Launch::Npx { package: p.to_owned(), args: strings(&d["npx"]["args"]), env: env_of(&d["npx"]["env"]) }
        } else if let Some(p) = d["uvx"]["package"].as_str().filter(|p| pinned(p, true)) {
            Launch::Uvx { package: p.to_owned(), args: strings(&d["uvx"]["args"]), env: env_of(&d["uvx"]["env"]) }
        } else if d["binary"].is_object() {
            Launch::BinaryOnly
        } else {
            continue;
        };
        out.push(RegistryAgent {
            id: id.to_owned(),
            name: name.trim().chars().take(160).collect(),
            version: a["version"].as_str().unwrap_or_default().chars().take(64).collect(),
            description: a["description"].as_str().unwrap_or_default().chars().take(1024).collect(),
            launch,
        });
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(out)
}

/// Downloads the registry (one GET, no cookies, at most 1 MB).
pub async fn fetch() -> Result<Vec<RegistryAgent>> {
    let out = crate::platform::acmd("curl")
        .args(["-q", "-sS", "-f", "-m", "30", "--proto", "=https", "--max-filesize", &MAX_BYTES.to_string(), REGISTRY_URL])
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .context("Could not run curl")?;
    if !out.status.success() {
        bail!("Could not read the registry: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    parse_registry(&String::from_utf8_lossy(&out.stdout))
}

/// Entries whose name, id or description contains every word typed.
pub fn search<'a>(list: &'a [RegistryAgent], query: &str) -> Vec<&'a RegistryAgent> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    list.iter()
        .filter(|a| {
            let hay = format!("{} {} {}", a.name, a.id, a.description).to_lowercase();
            words.iter().all(|w| hay.contains(w))
        })
        .collect()
}

/// Splits a line of arguments the way a shell would for quotes, but runs nothing.
pub fn split_args(line: &str) -> Result<Vec<String>> {
    let (mut out, mut cur, mut quote, mut any) = (vec![], String::new(), None::<char>, false);
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match (c, quote) {
            ('\\', Some('"') | None) => {
                cur.push(chars.next().context("The line ends with a backslash")?);
                any = true;
            }
            ('"' | '\'', None) => (quote, any) = (Some(c), true),
            (q, Some(open)) if q == open => quote = None,
            (c, None) if c.is_whitespace() => {
                if any {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            (c, _) => {
                cur.push(c);
                any = true;
            }
        }
    }
    if quote.is_some() {
        bail!("A quote is not closed");
    }
    if any {
        out.push(cur);
    }
    Ok(out)
}

/// An agent typed in by hand. `command` is one program, not a shell line.
pub fn custom(name: &str, command: &str, args: &str) -> Result<AcpAgent> {
    let name = name.trim();
    let command = command.trim();
    if command.is_empty() {
        bail!("Enter the program that starts the agent.");
    }
    if command.chars().any(char::is_whitespace) && !std::path::Path::new(command).is_absolute() {
        bail!("The program is one name or path. Put its arguments in the next field.");
    }
    let name = if name.is_empty() { command.rsplit(['/', '\\']).next().unwrap_or(command) } else { name };
    let id: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '-' }).collect::<String>().trim_matches('-').to_owned();
    if !valid_id(&id) {
        bail!("Use a name with letters or digits.");
    }
    Ok(AcpAgent { id, name: name.chars().take(160).collect(), command: command.to_owned(), args: split_args(args)?, env: vec![], version: String::new(), source: "custom".into() })
}

#[cfg(test)]
mod tests {
    use super::*;

    const REGISTRY: &str = r#"{"version":"1.0.0","agents":[
      {"id":"zed-demo","name":"Zed Demo","version":"1.2.3","description":"A demo agent","distribution":{"npx":{"package":"@zed/demo@1.2.3","args":["--acp"],"env":{"K":"v"}}}},
      {"id":"py","name":"Py Agent","version":"0.4.0","description":"Python","distribution":{"uvx":{"package":"py-agent==0.4.0"}}},
      {"id":"loose","name":"Loose","version":"1","description":"","distribution":{"npx":{"package":"loose@latest"}}},
      {"id":"bin","name":"Binary","version":"2.0.0","description":"","distribution":{"binary":{"darwin-aarch64":{"archive":"https://x/y.zip","cmd":"./y"}}}},
      {"id":"Bad Id","name":"Bad","version":"1","description":"","distribution":{"npx":{"package":"bad@1.0.0"}}}]}"#;

    #[test]
    fn reads_the_registry_and_keeps_only_safe_entries() {
        let list = parse_registry(REGISTRY).unwrap();
        let ids: Vec<&str> = list.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, vec!["bin", "py", "zed-demo"], "loose version and bad id dropped, sorted by name");
        let zed = list.iter().find(|a| a.id == "zed-demo").unwrap().to_agent().unwrap();
        assert_eq!((zed.command.as_str(), zed.args.clone()), ("npx", vec!["-y".to_owned(), "@zed/demo@1.2.3".into(), "--acp".into()]));
        assert_eq!(zed.env, vec![("K".to_owned(), "v".to_owned())]);
        let py = list.iter().find(|a| a.id == "py").unwrap().to_agent().unwrap();
        assert_eq!((py.command.as_str(), py.args), ("uvx", vec!["py-agent==0.4.0".to_owned()]));
        assert!(list.iter().find(|a| a.id == "bin").unwrap().to_agent().is_none(), "binary-only cannot be added");
    }

    #[test]
    fn versions_must_be_exact() {
        assert!(pinned("pkg@1.2.3", false) && pinned("@s/pkg@v1.2.3-beta.1", false) && pinned("pkg==1.2.3", true));
        assert!(!pinned("pkg", false) && !pinned("pkg@latest", false) && !pinned("pkg@^1.2.3", false) && !pinned("pkg@1.2", false));
        assert!(!pinned("pkg==1.2.3", false), "== is not npm syntax");
        assert!(!pinned("pkg@1.2.3 --x", false));
    }

    #[test]
    fn search_needs_every_word() {
        let list = parse_registry(REGISTRY).unwrap();
        assert_eq!(search(&list, "demo agent").len(), 1);
        assert_eq!(search(&list, "").len(), list.len());
        assert!(search(&list, "demo zzz").is_empty());
    }

    #[test]
    fn arguments_split_like_a_shell_without_running_one() {
        assert_eq!(split_args(r#"--a "b c" 'd e' f\ g"#).unwrap(), vec!["--a", "b c", "d e", "f g"]);
        assert_eq!(split_args("").unwrap(), Vec::<String>::new());
        assert_eq!(split_args(r#"x "" y"#).unwrap(), vec!["x", "", "y"]);
        assert!(split_args(r#"a "b"#).is_err());
    }

    #[test]
    fn custom_agents() {
        let a = custom("My Agent", "my-agent", "--acp --verbose").unwrap();
        assert_eq!((a.id.as_str(), a.command.as_str(), a.args.len(), a.source.as_str()), ("my-agent", "my-agent", 2, "custom"));
        assert_eq!(custom("", "/opt/tools/gem", "").unwrap().name, "gem");
        assert!(custom("x", "run this --now", "").is_err(), "a shell line is refused");
        assert!(custom("x", "  ", "").is_err());
    }
}
