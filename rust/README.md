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

New thread, Rename, Isolation (coming soon), Copy path, Open folder, Hide/Show, Delete. Hidden projects keep their threads and sit under "Hidden" in the sidebar. Delete removes the project and its threads from Polaris only; it never touches files on disk.

## Isolation (coming soon)

Isolated runs are switched off for now: the composer's "Isolated" button is always gray and opens a "Coming soon" dialog, and every turn runs without the sandbox, with the access picked in the composer. The bubblewrap code (`polaris-core/src/sandbox.rs`) is kept for when it returns.

## Look

Modeled on the Electron app and checked against a screenshot of it (dark): one rounded window with the sidebar (#0c0c0c) and the page (#121212) split by a hairline, a green glow with faint blueprint art over the sidebar header, borderless thread cards (selected = soft fill), the header bot, a centered "What should we build in …?" with the composer for new threads, the composer card (#171717, model · effort · access separated by hairlines, a gray "Isolated" button) with the checkout / ref strip under it, the floating project panel (split chevrons, branch, Commit, Changes) and the footer icons (Settings, Home, Workspace, Tools, refresh). `icons.rs` has Lucide-style inline SVGs (ISC). Ported settings: Project, General, Appearance (theme, text size), Keybindings, Providers, Source Control, Storage, Archive; the other pages say they are not ported.

## Motion

`anim.rs` holds the animation widgets; each keeps its clock in the widget tree and only redraws while it moves. `SmoothScroll`: a wheel notch glides 110 px in 200 ms (fixed length, so it never trails behind), touchpads scroll 1:1, the scrollbar fades and can be dragged. `Hover` fades hover and selected backgrounds (every flat button goes through `.flat(...)` in `view.rs`). `Reveal` raises pages, dialogs, menus and new messages in; `Grow` unfolds "Worked for" groups; `Switch` is the settings toggle; `Shimmer` sweeps "Working". Bots (`bot.rs`) use the 18 outlines of `bot-avatars` (MIT, `bot_shapes.rs`): idle bots look around, blink and jump with a turn now and then, working bots hop, bots of threads quiet for 30 minutes sleep. Only the header and dashboard bots (and working ones) animate.

Iced's quad shader replaces the fill with the border color instead of blending, so translucent borders punched dark rings into rounded corners; `theme::edge` composites them first. Use it for every border.

For screenshots without a screen grabber: `POLARIS_HOME=/tmp/copy POLARIS_SHOT=/tmp/x.rgba [POLARIS_SHOT_PAGE=chat] cargo run --release` captures the window after 2.5 s to `"<w> <h>\n"` + RGBA and quits (`shot.rs`).

## Composer pop-ups and usage

Each composer button (model, effort, access) opens its pop-up right above itself (`anim::probe` reports the button's bounds). The gauge button before Send is **Usage**: it reads the Claude 5-hour and weekly limits (`polaris-core/src/usage.rs`, the same endpoint Claude Code's `/usage` uses, via `curl`, token over stdin, read-only) when opened and on **Refresh**, never in the background. The gauge turns amber at 80 % used and red at 95 %. Codex usage is not shown yet.

## Added later

- **Import** (`polaris-core/src/import.rs`): on first launch, and from Settings → Storage / Tools, copies projects and threads (user and assistant text, plus the Claude session id so a thread can continue) from `~/.polaris/userdata/statev2.sqlite`. Read-only: the DB and WAL are copied to a temp folder and queried with the `sqlite3` CLI.
- **Dashboard** (home): Orbie's greeting, Start, Threads and an Activity heatmap (threads touched per day).
- **Workspace**: plain-text documents, autosaved in the state file. **Tools** hub and **Skills** list (`~/.claude/skills`, `~/.codex/skills`, project skills).
- **Effects**: effort beam (`fx.rs` ports `composerFx.css`/`beamLooks.ts`; `beam.rs` draws it), idle beam, Orbie and per-project bots (shape from the same FNV-1a hash as `botLook.ts`, 8 silhouettes for 18 shapes), activity orb. Calm mode turns them off.

## Also in

"Choose folder…" uses `kdialog` or `zenity` (typing a path still works), ✕ deletes a thread, the context menu stays inside the window, and a per-thread model picker (Claude: opus/sonnet/haiku; Codex has no list yet).

## Not ported yet

Excalidraw boards and rich-text docs, skills studio (editing), usage, pull requests, voice, backgrounds, keyword flames shader, liquid-gooey, calm palette, import of Claude/Codex/OpenCode/T3 Code session files, remote access, the other providers (Cursor, Grok, OpenCode, ...), effort picker, attachments, diff panel, terminal, git/worktrees.
