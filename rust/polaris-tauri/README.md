# Polaris Tauri (port in progress)

The Electron UI from [`apps/web`](../../apps/web) running inside a Tauri window,
with a Rust backend instead of the Node server. The window loads the original
web UI unchanged; pixel parity is by construction, not by imitation.

```
Tauri window (WebView2 / WKWebView / WebKitGTK)
        │  http://127.0.0.1:<ephemeral>
        ▼
polaris-tauri local server (axum)
  ├─ serves apps/web/dist, injecting a desktopBridge shim
  ├─ environment HTTP API (descriptor, auth, snapshots)
  ├─ /ws: Effect-RPC JSON protocol
  └─ handlers ──► polaris-core (store, providers, git, usage, …)
```

- `src/main.rs`: Tauri bootstrap. Binds loopback first, then opens the window on it.
- `src/server.rs`: HTTP endpoints, UI asset serving, bridge injection.
- `src/rpc.rs`: Effect-RPC wire format and method dispatch over `/ws`.
- `src/bridge.js`: the Electron-preload equivalent (`window.desktopBridge`).
- `src/state.rs`: per-session token, WebSocket tickets, the `polaris-core` store.

## Run

```sh
cd rust
POLARIS_HOME=$(mktemp -d) cargo run -p polaris-tauri
```

The web UI has to be built first: `vp run --filter @t3tools/web build`
(or `pnpm --filter @t3tools/web exec vp build`) in the repo root.

Dev isolation: use a temporary `POLARIS_HOME`, never the real one.

## Port status

Every RPC in the web UI's protocol is dispatched from `rpc::handle_request`.
Methods not ported yet answer with an Effect-RPC defect exit, which the UI
handles as a failed call instead of a broken connection, and are logged as
`[rpc] not ported yet: <tag>`.

| Area                                                           | Status                                        |
| -------------------------------------------------------------- | --------------------------------------------- |
| Environment descriptor, bearer auth, WebSocket ticket          | ported                                        |
| `server.probe`, `server.getConfig`, `subscribeServerConfig`    | first pass                                    |
| Projects HTTP snapshot/create                                  | ported                                        |
| Orchestration shell HTTP snapshot                              | ported (threads/projects from `polaris-core`) |
| Thread detail, history, dispatch, subscriptions                | not ported                                    |
| Provider setup, pull requests, usage, skills, schedule, remote | not ported                                    |

## Not a fork of the UI

`apps/web` is kept exactly as the Electron app ships it. The Tauri-specific
pieces live only in this crate (the bridge script and the local server), so
UI changes made upstream stay mergeable.
