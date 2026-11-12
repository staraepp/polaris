# Polaris (Rust, native Linux)

A native rewrite of Polaris in Rust, with no webview and no Node. The existing TypeScript app in the repo root is untouched and stays the reference for behavior and looks.

```sh
cd rust
cargo run -p polaris-app --release            # or: ... -- /path/to/repo to open a folder
POLARIS_THEME=light cargo run -p polaris-app  # dark is the default
cargo test
cargo run -p polaris-core --example turn -- claude /path/to/repo 1 "your prompt"   # drive a provider without the UI
```

State is one JSON file, `$POLARIS_HOME/rust-state.json` (default `~/.polaris`).

## Layout

- `polaris-core`: no UI. `model`/`store` (projects, threads, messages), `provider/{claude,codex}` (drivers → `AgentEvent`), `sandbox` (bubblewrap).
- `polaris-app`: Iced 0.14 UI. `theme.rs` holds the design tokens copied from `apps/web/src/index.css` (oklch converted at startup), `app.rs` state and updates, `view.rs` drawing.

## Providers

- **Claude Code**: `claude -p --output-format stream-json --include-partial-messages`, prompt over stdin, one process per turn, continued with `--resume <session>`.
- **Codex**: `codex app-server` (JSON-RPC over stdio): `initialize` → `thread/start` or `thread/resume` → `turn/start`. Written from the generated schema in `packages/effect-codex-app-server`; **not yet run against a real Codex** (not installed on the dev machine). Approvals are off (`approvalPolicy: never`).

## Project menu (right-click a project)

New thread, Rename, Turn isolation on/off, Copy path, Open folder, Hide/Show, Delete. Hidden projects keep their threads and sit under "Hidden" in the sidebar. Delete removes the project and its threads from Polaris only; it never touches files on disk.

## Isolation (on by default per project)

Agents run inside `bwrap`: read-only system, empty `$HOME` (tmpfs), private `/tmp`, **only the project folder writable**, network on (the agent needs its API). Only the agent's own config (`~/.claude`, `~/.codex`) and a read-only `~/.gitconfig` are mounted, so login works; that means the agent can read its own credentials. `~/.ssh`, other repos and browser profiles do not exist inside. Needs `bubblewrap`; without it a sandboxed turn fails with a clear message instead of running unprotected. Inside the sandbox Claude runs with `bypassPermissions` and Codex with `danger-full-access` (the container is the boundary); with isolation off Claude uses `acceptEdits` and Codex `workspace-write`.

## Look

Modeled on the Electron app: green-glow sidebar header, thread cards (project, age, title, branch, provider), centered chat column with Orbie, a composer card with model, effort and access pickers (access = Isolated / Full access), a floating project panel (branch, changes) and a Settings page with the same section list as the web app. `icons.rs` has Lucide-style inline SVGs (ISC). Not pixel-verified against Electron yet. Ported settings: Project, General, Appearance (theme, text size), Keybindings, Providers, Source Control, Storage, Archive; the other pages say they are not ported.

## Added later

- **Import** (`polaris-core/src/import.rs`): on first launch, and from Settings → Storage / Tools, copies projects and threads (user and assistant text, plus the Claude session id so a thread can continue) from `~/.polaris/userdata/statev2.sqlite`. Read-only: the DB and WAL are copied to a temp folder and queried with the `sqlite3` CLI.
- **Dashboard** (home): Orbie's greeting, Start, Threads and an Activity heatmap (threads touched per day).
- **Workspace**: plain-text documents, autosaved in the state file. **Tools** hub and **Skills** list (`~/.claude/skills`, `~/.codex/skills`, project skills).
- **Effects**: effort beam (`fx.rs` ports `composerFx.css`/`beamLooks.ts`; `beam.rs` draws it), idle beam, Orbie and per-project bots (shape from the same FNV-1a hash as `botLook.ts`, 8 silhouettes for 18 shapes), activity orb. Calm mode turns them off.

## Also in

"Choose folder…" uses `kdialog` or `zenity` (typing a path still works), ✕ deletes a thread, the context menu stays inside the window, and a per-thread model picker (Claude: opus/sonnet/haiku; Codex has no list yet).

## Not ported yet

Excalidraw boards and rich-text docs, skills studio (editing), usage, pull requests, voice, backgrounds, keyword flames shader, liquid-gooey, calm palette, import of Claude/Codex/OpenCode/T3 Code session files, remote access, the other providers (Cursor, Grok, OpenCode, ...), effort picker, attachments, diff panel, terminal, git/worktrees.
