//! Polaris Tauri shell: a real Tauri window around the original Polaris web UI.
//!
//! The UI is served by an in-process Rust server on loopback (see [`server`]),
//! which also speaks the environment HTTP + WebSocket RPC protocol the web UI
//! already knows. The actual product logic lives in `polaris-core`.

mod rpc;
mod server;
mod state;

#[cfg(test)]
mod tests;

use std::net::TcpListener;

fn main() {
    // Bind before the window exists so the UI can be pointed at the real port.
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
    listener.set_nonblocking(true).expect("nonblocking listener");
    let port = listener.local_addr().expect("loopback address").port();

    let state = state::AppState::new(port);

    tauri::Builder::default()
        .setup(move |app| {
            let server_state = state.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(error) = server::serve(listener, server_state).await {
                    eprintln!("polaris: local server stopped: {error}");
                }
            });

            let url = format!("http://127.0.0.1:{port}/");
            let url = url.parse().expect("loopback url");
            tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::External(url))
                .title("Polaris")
                .inner_size(1440.0, 900.0)
                .min_inner_size(900.0, 600.0)
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("polaris tauri app");
}
