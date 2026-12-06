//! Shared runtime state: the port/token of this session, the Polaris store and
//! the single-use WebSocket tickets handed to the web UI.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Instant;

use polaris_core::store::Store;

pub struct Inner {
    pub port: u16,
    pub token: String,
    pub environment_id: String,
    pub store: Mutex<Store>,
    pub tickets: Mutex<HashMap<String, Instant>>,
    pub ui_dir: PathBuf,
    /// File contents read once from the UI bundle (hash-named, never change).
    pub assets: RwLock<HashMap<String, (Vec<u8>, String)>>,
    /// The UI shell with the bridge script already injected.
    pub index_html: OnceLock<String>,
    /// The Electron client's settings, read from its profile so the same UI
    /// renders with the same preferences (calm mode, fonts, launch page...).
    pub client_settings: serde_json::Value,
    /// Set once the Tauri window exists (the HTTP server starts first).
    pub window: Mutex<Option<tauri::WebviewWindow>>,
}

#[derive(Clone)]
pub struct AppState(pub Arc<Inner>);

impl AppState {
    pub fn new(port: u16) -> Self {
        let store = Store::open_default().expect("open polaris store");
        Self::with_parts(port, store, ui_dir(), electron_client_settings())
    }

    /// Build state from explicit parts (tests use an isolated store and UI dir).
    pub fn with_parts(
        port: u16,
        store: Store,
        ui_dir: PathBuf,
        client_settings: serde_json::Value,
    ) -> Self {
        Self(Arc::new(Inner {
            port,
            token: uuid::Uuid::new_v4().to_string(),
            environment_id: "polaris-tauri-local".to_string(),
            store: Mutex::new(store),
            tickets: Mutex::new(HashMap::new()),
            ui_dir,
            assets: RwLock::new(HashMap::new()),
            index_html: OnceLock::new(),
            client_settings,
            window: Mutex::new(None),
        }))
    }

    /// Reads a UI file once; hashed bundle files never change under the same
    /// name, so later requests are served from memory.
    pub fn cached_asset(&self, relative: &str) -> Option<(Vec<u8>, String)> {
        if let Some((bytes, mime)) = self.0.assets.read().expect("assets").get(relative) {
            return Some((bytes.clone(), mime.clone()));
        }
        let path = self.0.ui_dir.join(relative);
        let bytes = std::fs::read(&path).ok()?;
        let mime = mime_guess::from_path(&path)
            .first_or_octet_stream()
            .to_string();
        self.0
            .assets
            .write()
            .expect("assets")
            .insert(relative.to_string(), (bytes.clone(), mime.clone()));
        Some((bytes, mime))
    }

    pub fn set_window(&self, window: tauri::WebviewWindow) {
        *self.0.window.lock().expect("window") = Some(window);
    }

    pub fn window(&self) -> Option<tauri::WebviewWindow> {
        self.0.window.lock().expect("window").clone()
    }

    pub fn http_base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.0.port)
    }

    pub fn ws_base_url(&self) -> String {
        format!("ws://127.0.0.1:{}", self.0.port)
    }

    /// Mint a single-use ticket for a WebSocket upgrade.
    pub fn issue_ticket(&self) -> String {
        let ticket = uuid::Uuid::new_v4().to_string();
        self.0
            .tickets
            .lock()
            .expect("tickets")
            .insert(ticket.clone(), Instant::now());
        ticket
    }

    /// Consume a ticket. Tickets live for a minute, enough for one upgrade.
    pub fn take_ticket(&self, ticket: &str) -> bool {
        let mut tickets = self.0.tickets.lock().expect("tickets");
        match tickets.remove(ticket) {
            Some(issued) => issued.elapsed().as_secs() < 60,
            None => false,
        }
    }
}

pub fn ui_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("POLARIS_UI_DIR") {
        return PathBuf::from(dir);
    }
    let beside_exe = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("ui")));
    if let Some(dir) = beside_exe {
        if dir.is_dir() {
            return dir;
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../apps/web/dist")
}

/// Opens the store, first importing existing Polaris/Electron data when the
/// store is empty - the same first-launch import the Iced app performs.
pub fn open_store() -> Store {
    let mut store = Store::open_default().expect("open polaris store");
    if store.state.projects.is_empty() {
        let sources = polaris_core::import::discover();
        if !sources.is_empty() {
            match polaris_core::import::run(&mut store, &sources) {
                Ok(report) => {
                    let _ = store.save();
                    eprintln!("polaris: imported {report:?}");
                }
                Err(error) => eprintln!("polaris: import failed: {error}"),
            }
        }
    }
    store
}

/// The user's real home, ignoring `POLARIS_HOME`: the Electron profile lives
/// there and a dev run still wants to render exactly like the installed app.
fn real_home() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_default()
}

/// The Electron client's saved preferences, so the same UI renders with the
/// same theme, fonts and feature switches instead of fresh-install defaults.
pub fn electron_client_settings() -> serde_json::Value {
    let path = real_home()
        .join(".polaris")
        .join("userdata")
        .join("client-settings.json");
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_else(|| serde_json::json!({}))
}
