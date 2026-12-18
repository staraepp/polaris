//! xdg-desktop-portal file dialogs (linux).
//!
//! the portal shows the desktop's own chooser, which also works where
//! spawning kdialog/zenity does not (sandboxed apps, wayland compositors
//! without xdg activation). callers fall back to those when there is no
//! portal on the session bus.

use std::collections::HashMap;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use crate::platform::Pick;

const DEST: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const CHOOSER: &str = "org.freedesktop.portal.FileChooser";
const REQUEST: &str = "org.freedesktop.portal.Request";

/// Whether the file chooser is exposed by the current portal backend.
pub fn available() -> bool {
    let Ok(conn) = Connection::session() else { return false };
    let Ok(chooser) = Proxy::new(&conn, DEST, PATH, CHOOSER) else { return false };
    chooser.get_property::<u32>("version").is_ok()
}

pub enum Outcome {
    /// the dialog ran; empty means the user cancelled.
    Picked(Vec<PathBuf>),
    /// no portal answered; the caller should try something else.
    Unavailable,
}

fn filters(extensions: &[&str]) -> Vec<(String, Vec<(u32, String)>)> {
    if extensions.is_empty() {
        return vec![];
    }
    let patterns: Vec<String> = extensions.iter().map(|e| format!("*.{e}")).collect();
    vec![(format!("Files ({})", patterns.join(" ")), patterns.into_iter().map(|p| (0, p)).collect())]
}

fn handle_token() -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default();
    format!("polaris_portal_{}_{}_{}", std::process::id(), now, N.fetch_add(1, Ordering::Relaxed))
}

fn options<'a>(kind: Pick, extensions: &[&str], token: &'a str) -> HashMap<&'a str, Value<'a>> {
    let mut o: HashMap<&str, Value<'_>> = HashMap::new();
    o.insert("handle_token", Value::new(token));
    o.insert("modal", Value::new(true));
    if kind == Pick::Folder {
        o.insert("directory", Value::new(true));
    } else {
        if kind == Pick::Files {
            o.insert("multiple", Value::new(true));
        }
        let f = filters(extensions);
        if !f.is_empty() {
            o.insert("filters", Value::new(f));
        }
    }
    o
}

/// shows the portal dialog and blocks until it closes. run off the ui thread.
pub fn pick(kind: Pick, title: &str, extensions: &[&str]) -> Outcome {
    let Ok(conn) = Connection::session() else { return Outcome::Unavailable };
    let Some(sender) = conn.unique_name() else { return Outcome::Unavailable };
    let tag: String = sender.as_str().trim_start_matches(':').chars().map(|c| if c == '.' { '_' } else { c }).collect();
    let token = handle_token();
    let handle_path = format!("/org/freedesktop/portal/desktop/request/{tag}/{token}");
    let opts = options(kind, extensions, &token);
    let Ok(chooser) = Proxy::new(&conn, DEST, PATH, CHOOSER) else { return Outcome::Unavailable };
    // Older portals ignore the directory option and would show a file picker.
    if kind == Pick::Folder && !chooser.get_property::<u32>("version").is_ok_and(|version| version >= 3) {
        return Outcome::Unavailable;
    }
    // Subscribe before calling, or a fast answer could be missed.
    let Ok(request) = Proxy::new(&conn, DEST, handle_path.as_str(), REQUEST) else { return Outcome::Unavailable };
    let alternate_request;
    let Ok(mut signals) = request.receive_signal("Response") else { return Outcome::Unavailable };
    let handle: OwnedObjectPath = match chooser.call("OpenFile", &open_file_args(title, opts)) {
        Ok(handle) => handle,
        Err(_) => return Outcome::Unavailable,
    };
    if handle.as_str() != handle_path {
        let Ok(proxy) = Proxy::new(&conn, DEST, handle.clone(), REQUEST) else { return Outcome::Unavailable };
        alternate_request = proxy;
        let Ok(alternate_signals) = alternate_request.receive_signal("Response") else { return Outcome::Unavailable };
        signals = alternate_signals;
    }
    if let Some(msg) = signals.next() {
        let Ok((response, results)) = msg.body().deserialize::<(u32, HashMap<String, OwnedValue>)>() else { return Outcome::Unavailable };
        return match paths_from_response(response, &results) {
            Some(paths) => Outcome::Picked(paths),
            None => Outcome::Unavailable,
        };
    }
    Outcome::Unavailable
}

fn open_file_args<'a>(
    title: &'a str,
    options: HashMap<&'a str, Value<'a>>,
) -> (&'static str, &'a str, HashMap<&'a str, Value<'a>>) {
    ("", title, options)
}

fn paths_from_response(response: u32, results: &HashMap<String, OwnedValue>) -> Option<Vec<PathBuf>> {
    match response {
        // 0 success, 1 cancelled, 2 other error.
        1 => Some(vec![]),
        0 => {
            let uris: Vec<String> = Vec::try_from(results.get("uris")?.try_clone().ok()?).ok()?;
            Some(uris.iter().filter_map(|u| uri_to_path(u)).collect())
        }
        _ => None,
    }
}

fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let path = match rest.strip_prefix('/') {
        Some(p) => format!("/{p}"),
        None => {
            let (host, p) = rest.split_once('/')?;
            if host != "localhost" {
                return None;
            }
            format!("/{p}")
        }
    };
    Some(PathBuf::from(OsString::from_vec(percent_decode(&path))))
}

fn percent_decode(s: &str) -> Vec<u8> {
    fn hex(b: u8) -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let byte = bytes[i];
        let decoded = if byte == b'%' && i + 2 < bytes.len() {
            match (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                (Some(h), Some(l)) => Some((h << 4) | l),
                _ => None,
            }
        } else {
            None
        };
        match decoded {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(byte);
                i += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::{LE, serialized::Context, to_bytes};

    #[test]
    fn uris_become_paths() {
        assert_eq!(uri_to_path("file:///home/a/b.txt"), Some(PathBuf::from("/home/a/b.txt")));
        assert_eq!(uri_to_path("file://localhost/home/a%20b/c%23d"), Some(PathBuf::from("/home/a b/c#d")));
        assert_eq!(uri_to_path("file:///home/a/%zz"), Some(PathBuf::from("/home/a/%zz")));
        assert_eq!(uri_to_path("https://example.com/x"), None);
        assert_eq!(uri_to_path("file://otherhost/x"), None);
        assert_eq!(uri_to_path("/plain/path"), None);
    }

    #[test]
    fn response_codes_map() {
        assert_eq!(paths_from_response(1, &HashMap::new()), Some(vec![]));
        assert_eq!(paths_from_response(2, &HashMap::new()), None);
        assert_eq!(paths_from_response(0, &HashMap::new()), None);
    }

    #[test]
    fn uris_come_out_of_the_results_dict() {
        let mut wire: HashMap<&str, Value<'_>> = HashMap::new();
        wire.insert("uris", Value::new(vec!["file:///a/b".to_owned(), "file:///c%20d".to_owned()]));
        let encoded = to_bytes(Context::new_dbus(LE, 0), &wire).unwrap();
        let results: HashMap<String, OwnedValue> = encoded.deserialize().unwrap().0;
        assert_eq!(paths_from_response(0, &results), Some(vec![PathBuf::from("/a/b"), PathBuf::from("/c d")]));
    }

    #[test]
    fn open_file_sends_title_and_options_in_separate_arguments() {
        use zbus::zvariant::DynamicType;
        type FileChooserArgs<'a> = (&'a str, &'a str, HashMap<String, OwnedValue>);

        let opts = options(Pick::Files, &["ttf", "otf"], "tok");
        let body = open_file_args("Attach files", opts);
        assert_eq!(body.signature().to_string(), "(ssa{sv})");
        let encoded = to_bytes(Context::new_dbus(LE, 0), &body).unwrap();
        let ((parent, title, back), _): (FileChooserArgs, _) = encoded.deserialize().unwrap();
        assert_eq!((parent, title), ("", "Attach files"));
        assert!(bool::try_from(&back["multiple"]).unwrap());
        assert!(!back.contains_key("directory"));
        assert!(back.contains_key("filters"));

        let folder = options(Pick::Folder, &[], "tok");
        assert!(bool::try_from(&folder["directory"]).unwrap());
        assert!(!folder.contains_key("filters"));
        assert!(!folder.contains_key("multiple"));
        assert_eq!(filters(&[]), vec![]);
    }
}
