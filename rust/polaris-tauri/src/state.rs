//! Shared runtime state: the port/token of this session, the Polaris store and
//! the single-use WebSocket tickets handed to the web UI.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use polaris_core::store::Store;

pub struct Inner {
    pub port: u16,
    pub token: String,
    pub environment_id: String,
    pub store: Mutex<Store>,
    pub tickets: Mutex<HashMap<String, Instant>>,
    pub ui_dir: PathBuf,
}

#[derive(Clone)]
pub struct AppState(pub Arc<Inner>);

impl AppState {
    pub fn new(port: u16) -> Self {
        let store = Store::open_default().expect("open polaris store");
        Self::with_parts(port, store, ui_dir())
    }

    /// Build state from explicit parts (tests use an isolated store and UI dir).
    pub fn with_parts(port: u16, store: Store, ui_dir: PathBuf) -> Self {
        Self(Arc::new(Inner {
            port,
            token: uuid::Uuid::new_v4().to_string(),
            environment_id: "polaris-tauri-local".to_string(),
            store: Mutex::new(store),
            tickets: Mutex::new(HashMap::new()),
            ui_dir,
        }))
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
