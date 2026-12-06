# Polaris (Rust, native)

A native rewrite of Polaris in Rust, with no webview and no Node. The TypeScript/Electron app on the [`electron` branch](https://github.com/staraepp/polaris/tree/electron) stays the reference for behavior and looks; `apps/...` paths below are on that branch. What the native app lacks is listed in the [main README](../README.md) and under _Not ported yet_.

## Install on Linux

Polaris builds from source into one binary, `polaris`, and needs no Node or webview. Checked on Arch (CachyOS) with Rust 1.99; any Rust new enough for edition 2024 (1.85 or later) works.

**1. Build tools and libraries**

| Distro          | Packages                                                                                                                                                   |
| --------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Arch / CachyOS  | `sudo pacman -S --needed rustup base-devel git curl fontconfig vulkan-icd-loader libxkbcommon wayland` then `rustup default stable`                        |
| Debian / Ubuntu | `sudo apt install build-essential git curl fontconfig libvulkan1 libxkbcommon0 libwayland-client0 pkg-config` and Rust from [rustup.rs](https://rustup.rs) |
| Fedora          | `sudo dnf install gcc git curl fontconfig vulkan-loader libxkbcommon wayland-devel pkgconf` and Rust from [rustup.rs](https://rustup.rs)                   |

On aarch64 or without building yourself, the _Rust_ workflow on GitHub Actions uploads a `polaris-rust-<arch>` binary for every push to `main`.

The window is drawn with wgpu (Vulkan, falling back to software rendering) and runs on Wayland or X11. A working GPU driver is recommended.

**2. Build and install**

```sh
git clone https://github.com/staraepp/polaris && cd polaris/rust
cargo install --path polaris-app --locked                  # writes ~/.cargo/bin/polaris
polaris                                                    # or: polaris /path/to/repo
```

The first build takes a few minutes. Make sure `~/.cargo/bin` is on your `PATH`. To update, pull and run the same `cargo install` line again. To install somewhere else, add `--root ~/.local` (the binary goes to `~/.local/bin`).

**3. App menu and taskbar (automatic)**

The first start of `polaris` writes `~/.local/share/applications/polaris-rust.desktop` and the icon `~/.local/share/icons/hicolor/256x256/apps/polaris-rust.png`, and the window uses the app id `polaris-rust`, so the launcher, taskbar and task manager show "Polaris Rust" with its icon. It follows the binary when you move or update it (also with `--root`). `POLARIS_NO_DESKTOP_ENTRY=1` turns it off; builds run from a `target/` folder are skipped. If typing `polaris` starts a different app, run `type -a polaris`: another `polaris` earlier in your `PATH` wins.

**4. Tools Polaris calls (install the ones you need)**

| Tool                                                                          | For                                                                        |
| ----------------------------------------------------------------------------- | -------------------------------------------------------------------------- |
| `claude` ([Claude Code](https://claude.com/claude-code)), `codex`, `opencode` | the agents themselves; Settings → Providers installs, updates and signs in |
| `git`                                                                         | branch and changes in the project panel, cloning projects                  |
| `curl`                                                                        | usage limits and the model price list                                      |
| `agy`, `opencode`                                                             | their usage in Tools → Usage                                               |
| `fc-list` (fontconfig)                                                        | the installed-font picker in Settings → Appearance                         |
| `kdialog` or `zenity`                                                         | "Choose folder", font, theme and background dialogs                        |
| `xdg-open`                                                                    | opening folders and links                                                  |
| `bwrap` (bubblewrap)                                                          | isolated projects                                                          |
| `gh` (GitHub CLI), signed in                                                  | pull requests                                                              |
| `grim` and `slurp`, `spectacle` or `gnome-screenshot`                         | SnapShots                                                                  |
| `ssh`                                                                         | projects on other machines                                                 |
| Discord desktop app                                                           | the Rich Presence card; Polaris connects to it by itself when it runs      |

**Where things live:** state is `~/.polaris/rust-state.json`; uploaded fonts, the background picture, waiting SnapShots and the cached price list are next to it (override with `POLARIS_HOME`). Importing from other apps is described below.

**Uninstall:** `cargo uninstall polaris-app`, then remove `~/.local/share/applications/polaris-rust.desktop`, `~/.local/share/icons/hicolor/256x256/apps/polaris-rust.png` and, if you want your data gone too, `~/.polaris/rust-state.json` and `~/.polaris/fonts/`.

## macOS and Windows

`polaris-core/src/platform.rs` holds what differs: home folder, finding programs (`.exe`, `.cmd`), opening links, file dialogs (`osascript`, PowerShell), font list and time zone. Discord uses a named pipe on Windows. Agent setup uses each maker's PowerShell installer on Windows (OpenCode: `npm`). SnapShots use `screencapture` on macOS and PowerShell on Windows (whole screen). Isolation (bubblewrap), the app-menu entry and clipboard attachments are Linux only. Packaging is in `packaging/` (the Linux AppImage is built with `appimagetool`, downloaded at a pinned version and checked by SHA-256); CI builds Linux (x86_64, ARM64), a universal macOS app and Windows (x64, ARM64), and a `rust-v*` tag collects them into a draft release. Sections below describe Linux unless they say otherwise.

## Run from a checkout

```sh
cd rust
cargo run -p polaris-app --release            # or: ... -- /path/to/repo to open a folder
POLARIS_THEME=light cargo run -p polaris-app  # dark is the default
cargo test
cargo run -p polaris-core --example turn -- claude /path/to/repo 1 "your prompt"   # drive a provider without the UI
```

State is one JSON file, `$POLARIS_HOME/rust-state.json` (default `~/.polaris`).

## Layout

- `polaris-core`: no UI. `model`/`store` (projects, threads, messages), `provider/{claude,codex,opencode}` (drivers → `AgentEvent`), `sandbox` (bubblewrap), `remote` (ssh), `history` (usage), `pulls`, `schedule`, `snapshot`, `themes`.
- `polaris-app`: Iced 0.14 UI. `theme.rs` holds the design tokens copied from `apps/web/src/index.css` (oklch converted at startup), `app.rs` state and updates, `view.rs` drawing.

## Providers

- **Claude Code**: `claude -p --output-format stream-json --include-partial-messages`, prompt over stdin, one process per turn, continued with `--resume <session>`.
- **Codex**: `codex app-server` (JSON-RPC over stdio): `initialize` → `thread/start` or `thread/resume` → `turn/start`. Written from the generated schema in `packages/effect-codex-app-server`; started against a real Codex inside isolation, but **a complete turn is not yet confirmed** (the test account was out of usage). Approvals are off (`approvalPolicy: never`).
- **OpenCode**: the OpenCode tab has "OpenCode default" and nothing else built in (locked until the CLI is found) (no `--model`, so OpenCode uses what it has chosen); a pick in Polaris is passed as `--model` for that thread. Polaris finds the CLI itself (`PATH`, `~/.opencode/bin`, ...), runs `opencode models` at startup, in Settings → Providers and each time the model picker opens, and lists the result, except `anthropic/` and `openai/` models, which belong to Claude Code and Codex. Thinking level maps to `--variant` (1.x) or `model#variant` (2.x, which also gets `--standalone`); the Access picker maps to OpenCode's `permission` config (`OPENCODE_CONFIG_CONTENT`: Supervised denies edits and commands, Auto-accept edits allows edits only, Auto and Full allow both). Model pickers lock every model whose CLI is not on PATH. Turns run `opencode run --format json [--session id] [--model provider/model] [--variant v] -- <prompt>`, one JSON event per stdout line (`text`, `reasoning`, `tool_use`, `step_finish`, `error`); the session id comes from `sessionID`. Checked with real turns on OpenCode 2.4.5.

## Project menu (right-click a project)

New thread, Rename, Isolate (or turn isolation off), Copy path, Open folder, Hide/Show, Delete. Hidden projects keep their threads and sit under "Hidden" in the sidebar. Delete removes the project and its threads from Polaris only; it never touches files on disk.

## Agent setup

Settings → Providers (`polaris-core/src/setup.rs`) shows each CLI's version and sign-in state from its own status command, never an address or key. **Install** shows the maker's installer command (`claude.ai/install.sh`, `chatgpt.com/codex/install.sh`, `opencode.ai/install`) and runs it only after a second click, with the output on the card and a ten-minute limit. **Update** runs the CLI's own updater. **Sign in** opens a terminal. CLIs are found on `PATH` and in the usual per-user folders, including nvm, fnm, Volta, pnpm, asdf and mise; the program's folder is added to the agent's `PATH`.

## Isolation

Off unless you turn it on: per project (the composer's button, the project menu or Settings) or for new projects (Settings → General). An isolated turn runs in bubblewrap (`polaris-core/src/sandbox.rs`): a read-only system, an empty home, a private `/tmp` and the project folder (read-only too under Supervised access). Limits: the network stays on; the agents' own data (`~/.claude`, `~/.claude.json`, `~/.codex`, OpenCode's) stays writable so login and history work, except the files that make a CLI run something (settings, hooks, plugins, skills, commands, agents), which are read-only. Polaris creates missing ones of those as empty files so they can be locked. Inside the sandbox Codex runs without its own sandbox, which cannot nest.

## Pull requests

**Tools → Pull requests** lists GitHub pull requests of your projects through your `gh` sign-in (`polaris-core/src/pulls.rs`): details, diff, comment, approve, merge, close, reopen, check out (refused with uncommitted changes). Actions that change GitHub ask first. _Review in a thread_ fills the composer and does not send. GitHub only.

## Scheduled tasks

Settings → Scheduled Tasks: a prompt run in a project every so often or at set times (`polaris-core/src/schedule.rs`). Tasks run only while Polaris is open; a run missed by more than 10 minutes is skipped.

## SnapShots

Off by default (Settings → SnapShots). The composer's camera button captures a region. For a global shortcut, bind `polaris --snapshot window|region|screen` (`polaris-rust` for the installed build) (the page shows the exact command) in your desktop's keyboard settings; Polaris never binds keys itself. That command captures with `grim`/`slurp` (Hyprland, wlroots; the active window needs Hyprland), Spectacle or GNOME Screenshot, leaves the picture in `<home>/snapshots/`, and the running app attaches it to the open thread. Captures not picked up within 10 minutes are deleted. The Electron app's accessibility text, flash and animation are not ported.

## Connections (SSH)

Settings → Connections adds SSH hosts and projects on them (`polaris-core/src/remote.rs`). Turns run as `ssh -T -o BatchMode=yes … sh -c …`: keys only, host trust as you set it up, agent forwarding off. The remote machine needs a POSIX `sh` and the agent CLI, signed in there. A watcher in the remote script stops the agent when the connection closes. Remote projects have no git panel, file changes, attachments or isolation. Tested with real Claude and OpenCode turns through a local stand-in for `ssh`, **not yet against a second machine**. Pairing, network access and T3 Connect are not part of this app.

## Look

Modeled on the Electron app and checked against a screenshot of it (dark): one rounded window with the sidebar (#0c0c0c) and the page (#121212) split by a hairline, a green glow with faint blueprint art over the sidebar header, borderless thread cards (selected = soft fill), the header bot, a centered "What should we build in …?" with the composer for new threads, the composer card (#171717, model · effort · access separated by hairlines, a gray "Isolated" button) with the checkout / ref strip under it, the floating project panel (split chevrons, branch, Commit, Changes) and the footer icons (Settings, Home, Workspace, Tools, refresh). `icons.rs` has Lucide icons as inline SVGs (ISC, `assets/lucide-NOTICE.md`). Settings has the Electron app's sections; what a section leaves out is said above or below.

## Motion

`anim.rs` holds the animation widgets; each keeps its clock in the widget tree and only redraws while it moves. `SmoothScroll`: a wheel notch glides 110 px in 200 ms (fixed length, so it never trails behind), touchpads scroll 1:1, the scrollbar fades and can be dragged. `Hover` fades hover and selected backgrounds (every flat button goes through `.flat(...)` in `view.rs`). `Reveal` raises pages, dialogs, menus and new messages in; `Grow` unfolds "Worked for" groups; `Switch` is the settings toggle; `Shimmer` sweeps "Working". Bots (`bot.rs`) are the real `bot-avatars` library the Electron app uses, rendered ahead of time: `python3 -I rust/tools/bake-bots/bake.py` (needs Firefox, curl and Pillow) draws them in a headless browser and writes `polaris-app/assets/bots/`. Each shape is stored in one reference colour and recoloured by a luminance table; Orbie's brand green is stored as rendered. Only live bots animate, and below 22 px they are smooth stills. The timeline's orbs (`orbs.rs`) are a port of `thinking-orbs`, and the dashboard's _Last 30 days_ (`activity.rs`) of `ActivityTile.tsx`.

Iced's quad shader replaces the fill with the border color instead of blending, so translucent borders punched dark rings into rounded corners; `theme::edge` composites them first. Use it for every border.

For screenshots without a screen grabber: `POLARIS_HOME=/tmp/copy POLARIS_SHOT=/tmp/x.rgba [POLARIS_SHOT_PAGE=chat] cargo run --release` captures the window after 2.5 s to `"<w> <h>\n"` + RGBA and quits (`shot.rs`).

## Composer pop-ups and usage

Each composer button (model, effort, access) opens its pop-up right above itself (`anim::probe` reports the button's bounds). The gauge button before Send is **Usage**: it reads the Claude 5-hour and weekly limits (`polaris-core/src/usage.rs`, the same endpoint Claude Code's `/usage` uses, via `curl`, token over stdin, read-only) when opened, on **Refresh**, at startup and every 5 minutes, so the composer knows the limits without the pop-up open (still read-only, and only the usage endpoint is called). Under 20 % left the composer shows "NN% left" in place of the gauge (amber under 20 %, red under 5 %); Settings → Appearance → _Always show usage left_ shows it all the time. The same pop-up, the dashboard and **Tools → Usage** also show Antigravity (`agy usage --json`) and OpenCode (`opencode stats` for the last 30 days, plus the Go plan limits when an OpenCode Go API key is stored); see `polaris-core/src/quota.rs`. Codex usage is not shown yet.

## Added later

- **Import** (`polaris-core/src/import.rs`): **Tools → Import** finds other Polaris and T3 Code instances (`~/.polaris*`, `~/.t3*`: `statev2.sqlite` or `rust-state.json`) and OpenCode's sessions (`~/.local/share/opencode/opencode*.db`), or looks in a folder you choose. On first launch the Electron Polaris is imported by itself. Sources are only read (databases are copied to a private temp folder), SQLite is built in, and running it again only adds what is new.
- **Sidebar** (`polaris-app/src/sidebar.rs`): the header artwork (captured from the Electron app for every theme, `assets/header/`), the inbox of threads with **Settle** on hover, and **Snoozed** and **Settled** sections. Right-click a thread to settle, snooze (the Electron app's presets) or delete it. Quiet threads settle by themselves after 3 days (Settings → General). The rules are in `polaris-core/src/settle.rs`; sending a message brings a thread back.
- **Usage, Import, Skills** (`pages.rs`, `skills_view.rs`): Usage has Cost, Tokens and Limits views. Import's first tab brings in Claude Code, Codex and OpenCode sessions folder by folder (`~/.claude/projects`, `~/.codex/sessions`, OpenCode's database; read only, and they arrive settled); the second reads other Polaris and T3 Code instances. Skills reads repository, personal and built-in skills and ships Polaris's templates (`assets/skills/`).
- **Look**: icons are Lucide (`icons.rs`, generated from the `lucide-react` version the Electron app uses), agent logos and the six themes come from the Electron source (`assets/providers/`, `palettes.rs`), and the mark is the green star (`assets/logo.svg`). Settings → Appearance picks System, Light or Dark and a theme. _Your themes_ copies a theme into an editable one and imports or exports the Electron app's theme files (`themes.rs`; transparency is dropped). _Background_ puts your own still picture behind the window with dim and blur (`looks.rs`; no video, no automatic contrast floor beyond the 30 % minimum).
- **Command palette** (`palette.rs`): Ctrl+K reaches every page and thread.
- **Dashboard** (home): Orbie's greeting, Start and Threads, today's spend with each agent's limits, models used, _Last 30 days_, and models by project. Spend and models come from the agent CLIs' own history on this computer (`history.rs`: Claude Code and Codex transcripts and OpenCode's database, read only), priced with LiteLLM's public list (fetched with `curl`, cached a day); models not on it are named and left unpriced. Until that has loaded, only turns run in this app are shown. Also First steps and pull request tiles.
- **Workspace**: plain-text documents, autosaved in the state file. **Tools** hub and **Skills** list (`~/.claude/skills`, `~/.codex/skills`, project skills).
- **Effects**: effort beam (`fx.rs` ports `composerFx.css`/`beamLooks.ts`; `beam.rs` draws it), idle beam, Orbie and per-project bots (shape from the same FNV-1a hash as `botLook.ts`, 8 silhouettes for 18 shapes), activity orb. Calm mode turns them off.

## Also in

"Choose folder…" uses `kdialog` or `zenity` (typing a path still works), ✕ deletes a thread, the context menu stays inside the window, and a per-thread model picker (Claude: opus/sonnet/haiku; Codex has no list yet).

## Work steps and typing

- A finished turn shows "Worked for …", a hairline and one bordered summary row ("Ran 5 commands and read 1 file"); a click lists every step. While a turn runs, its steps fold to one small, dim line with the current step; a click lists them all.
- Printable keys that no focused widget takes, in an open chat with no dialog or pop-up, focus the composer and are typed at the end of the draft (`Msg::TypeAhead`).

## New chat and custom font

- **New chat** (header button in a thread): opens a fresh thread in the same project with the old context dropped. Choices: _Clean slate_, _Start with /init_ (sends a prompt that has the agent study the project and write CLAUDE.md), or _Carry a summary_ (`polaris-core/src/context.rs` compresses the thread locally, with no model call: recent requests, the last reply to each, changed files; it is stored as `Thread.seed` and sent once ahead of the first prompt).
- **Font** (Settings → Appearance → Typography): pick any installed family (from `fc-list`) or upload a `.ttf`/`.otf` (copied to `<home>/fonts/custom.*`, family name read by `polaris-core/src/font.rs`). It changes at once, no restart: iced fixes its default font at startup, so every `text` goes through `uifont::text`, which sets the current family (`uifont.rs`); inputs, the composer and markdown set it too. Code, tool output and file changes keep `Font::MONOSPACE`. Use `uifont::text`, not `iced::widget::text`. Only bundle fonts with OFL/Apache licenses; uploaded ones stay on the user's machine.

## Not ported yet

Excalidraw boards and rich-text docs, skills studio (editing), voice, video backgrounds, keyword flames shader, liquid-gooey, calm palette, pairing and T3 Connect, SnapShot accessibility text, forges other than GitHub, customizing the dashboard, other providers (Cursor, Grok, ...), Codex usage limits, terminal, worktrees.

## Composer lists and copying

Shift+Enter on a list line (`- `, `* `, `+ `, `- [ ] `, `1. `) starts the next item with the same indent and marker (numbers count up); on an empty item it removes the marker and ends the list (`composer_lists.rs`). Every reply has a **Copy** button for its Markdown text, and every code block in a reply has its own **Copy** button (a custom `markdown::Viewer` in `view.rs`); the button shows "Copied" for the last thing copied.

## Composer glow

The border around the composer (`fx::pick_glow`, drawn by `beam.rs`) shows one thing at a time: **rainbow** while there is a draft (typing), **gold** while the agent works hard (reasoning level High or above, or 12+ tool calls in the turn), **silver** while it works lightly, and a slow **red flash** when nothing runs and under 20 % of any usage limit is left. Priority is that order. The light and its colours turn together as one rigid ring at one slow speed (`fx::GLOW_SECS`, 6 s per lap, placed by distance along the border), from one shared clock so switching looks never restarts the lap; the halo is thin concentric rings that may spill 10 px outside the card. A glow that starts fades in over 0.9 s while its comet tail grows out of the head; one that stops fades out over 0.7 s; a change of look cross-fades (the beam canvas stays mounted and keeps these fades in its state). Calm mode and the _Composer beam_ switch turn all of it off. `POLARIS_SHOT_GLOW=typing|gold|silver|red` forces one for screenshots.

## Discord Rich Presence

Built in (`polaris-core/src/discord.rs`, after [claude-rpc](https://github.com/rar-file/claude-rpc), MIT): a background thread talks to Discord's local IPC socket, reconnects whenever Discord restarts and re-sends the card every 15 s. The card reads **Working with <model>** / **in Polaris** with Polaris's star awake, and **Idle with <model>** with the star asleep. The art is the two GIFs in `polaris-app/assets/discord/`, which Discord fetches by URL from this repository (pinned to a commit). It uses claude-rpc's Discord application (`Settings.discord_client_id` overrides the id; the name at the top of the card comes from that application). A _View on GitHub →_ button appears when the project's `origin` is on GitHub; Settings → Integrations can turn it, or the whole card, off.

Discord's profile shows one card, so while Polaris shows its own it snoozes a running claude-rpc daemon with claude-rpc's pause marker (`$TMPDIR/claude-rpc/pause.json`, a 60 s lease refreshed every 15 s). `POLARIS_DISCORD_DEBUG=1` prints the IPC conversation to stderr.
