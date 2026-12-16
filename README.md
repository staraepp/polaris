# Polaris

A native home for your coding agents on Linux, macOS and Windows. Polaris runs **Claude Code**, **Codex**, **Google Antigravity** and **OpenCode** side by side with your own subscriptions, in one fast window written in Rust: no Electron, no webview, no Node.

![Polaris home dashboard](docs/screenshots/home.webp)

Polaris is an open-source hard fork of [T3 Code](https://github.com/pingdotgg/t3code) by T3 Tools (MIT). `main` is the native app, in [`rust/`](./rust). The TypeScript/Electron app it grew from lives on the [`electron` branch](https://github.com/staraepp/polaris/tree/electron).

> [!IMPORTANT]
> **This native rewrite does not have all the features of the Electron app.** Missing here:
>
> - **Updates:** Settings → Updates rebuilds the Linux app from source; the AppImage and macOS app are not replaced, so download those again. The Electron app's own builds are [macOS (Apple Silicon)](https://polaris.sstarvfx.com/download/Polaris-mac.dmg) and [Windows (x64)](https://polaris.sstarvfx.com/download/Polaris-windows.exe).
> - **macOS and Windows:** built and tested on every push; see [Downloads](#downloads) for what differs.
> - **Agents:** Claude Code, Codex, Antigravity, OpenCode and configurable ACP agents. No approving single tool calls: you pick an access level per thread.
> - **Workspace:** plain-text documents only. No Excalidraw whiteboards, rich-text docs or skill editing.
> - **Coding tools:** system terminal, Git worktrees and manual checkpoint restore. Pull requests are GitHub only.
> - **Remote:** SSH projects only, with no git panel or attachments. No device pairing, network access, T3 Connect or mobile app.
> - **Look and extras:** no voice input, video backgrounds, keyword flames, gooey effects or dashboard customizing. Calm mode stops the decorative motion, but not the Electron app's warm palette and shorter wording. SnapShots carry no app text.
>
> Some newer parts are lightly tested: SSH against a real second machine, a full Codex turn under isolation, the agent installers, and the pull request actions that change GitHub.

## Screenshots

Captured from the native Rust app with synthetic demo data. Above is the **home dashboard**: Orbie's greeting, a new thread button for each project, recent threads, today's spend and remaining limits across Claude, Codex, Antigravity and OpenCode Go, and models used.

| Threads and project panel | Usage limits |
| :---: | :---: |
| [![Polaris chat thread with the project panel open](docs/screenshots/chat.webp)](docs/screenshots/chat.webp) | [![Polaris usage limits](docs/screenshots/limits.webp)](docs/screenshots/limits.webp) |
| **Threads and project panel.** Chat with changed-file cards and composer model, effort and access pickers, plus a project panel with agents, file tree, branch, context and live activity. | **Usage limits.** Claude, Codex, Antigravity and OpenCode Go windows with remaining percentages and reset times. |
| [![Polaris cost and tokens usage page](docs/screenshots/cost.webp)](docs/screenshots/cost.webp) | [![Polaris pull requests with inline diff](docs/screenshots/pull-requests.webp)](docs/screenshots/pull-requests.webp) |
| **Cost and tokens.** Totals, a daily chart and a per-model breakdown across providers, from the last 24 hours to a year. | **Pull requests.** Lists GitHub pull requests through your `gh` sign-in, with summary, comments, reviews, changed files and inline diff; review, comment, check out or merge from here. |
| [![Polaris scheduled tasks](docs/screenshots/tasks.webp)](docs/screenshots/tasks.webp) | [![Polaris appearance settings](docs/screenshots/appearance.webp)](docs/screenshots/appearance.webp) |
| **Scheduled tasks.** Prompts that run in a project at fixed times or intervals while Polaris is open. | **Appearance.** Calm mode, mascots, color scheme, themes, and your own font and background. |

More in the app: a composer glow that follows how hard the agent is thinking, a rainbow border while you type, Discord Rich Presence, several agents in one thread as tabs, a project panel with branch, changed files, file search and context, imports from the Electron Polaris, T3 Code or OpenCode, isolated projects, pull requests, SnapShots, Calm mode, your own themes and backgrounds, and your own font.

## Downloads

Every push to `main` updates the rolling [`rust-latest` release](https://github.com/staraepp/polaris/releases/tag/rust-latest) and the _Rust_ workflow under [Actions](https://github.com/staraepp/polaris/actions/workflows/rust.yml); tagged `rust-v*` builds collect into a release there too (the first is [`rust-v0.1.0`](https://github.com/staraepp/polaris/releases/tag/rust-v0.1.0)).

| System                       | File                                               |
| ---------------------------- | -------------------------------------------------- |
| Linux, x86_64 and ARM64      | `.AppImage` (any distro), `.deb` or `.tar.gz`      |
| macOS 11 or later, universal | `.dmg` or `.zip` (Intel and Apple silicon)         |
| Windows, x64 and ARM64       | `-setup.exe` installer or `.zip` with `polaris.exe` |

On Linux, one line installs the latest build as `polaris` in `~/.local/bin`:

```sh
curl -fsSL https://polaris.sstarvfx.com/install.sh | sh
```

Pass `--deb`, `--appimage`, `--dir DIR`, `--version TAG` or `--uninstall` through `sh -s --` (for example `curl -fsSL https://polaris.sstarvfx.com/install.sh | sh -s -- --deb`). The script is [`rust/packaging/install.sh`](./rust/packaging/install.sh) and downloads from the `rust-latest` release.

The Linux builds need glibc 2.35 or later. Make the AppImage executable (`chmod +x`) and run it. Nothing is signed by Apple or Microsoft:

- **macOS:** drag **Polaris Rust** to Applications, then right-click it and choose **Open**. If macOS says it is damaged, run `xattr -dr com.apple.quarantine "/Applications/Polaris Rust.app"`.
- **Windows:** the `-setup.exe` installer puts Polaris in your user folder with Start Menu and desktop shortcuts (no admin prompt). SmartScreen shows "Windows protected your PC": click **More info**, then **Run anyway**.

What differs outside Linux: no isolation; no pasting images or files from the clipboard (drop or attach them); on macOS no Claude usage limits (Claude Code keeps that sign-in in the Keychain, which Polaris does not read); on Windows SnapShots capture the whole screen only, installing OpenCode needs Node.js, and OpenCode installed that way may refuse prompts that contain line breaks.

## Build it yourself (Linux)

Polaris builds from source into one binary, `polaris`. Checked on Arch (CachyOS) with Rust 1.99; any Rust new enough for edition 2024 (1.85 or later) works.

**1. Build tools and libraries**

| Distro          | Packages                                                                                                                                                   |
| --------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Arch / CachyOS  | `sudo pacman -S --needed rustup base-devel git curl fontconfig vulkan-icd-loader libxkbcommon wayland` then `rustup default stable`                        |
| Debian / Ubuntu | `sudo apt install build-essential git curl fontconfig libvulkan1 libxkbcommon0 libwayland-client0 pkg-config` and Rust from [rustup.rs](https://rustup.rs) |
| Fedora          | `sudo dnf install gcc git curl fontconfig vulkan-loader libxkbcommon wayland-devel pkgconf` and Rust from [rustup.rs](https://rustup.rs)                   |

The window is drawn with wgpu (Vulkan, falling back to software rendering) and runs on Wayland or X11. A working GPU driver is recommended.

**2. Build and install**

```sh
git clone https://github.com/staraepp/polaris
cd polaris/rust
cargo install --path polaris-app --locked   # writes ~/.cargo/bin/polaris
polaris                                     # or: polaris /path/to/repo
```

The first build takes a few minutes. Make sure `~/.cargo/bin` is on your `PATH`. To update, pull and run the same `cargo install` line again.

**3. App menu and taskbar (automatic)**

The first time you start `polaris`, it adds itself to your app menu (`~/.local/share/applications/polaris-rust.desktop`) with its icon, and the window carries the same app id (`polaris-rust`), so the launcher, the taskbar and the task manager show it as "Polaris" with its icon. No extra command is needed. After a move or update it rewrites the entry to point at the current binary. Set `POLARIS_NO_DESKTOP_ENTRY=1` to turn this off; builds run from a `target/` folder are skipped.

If typing `polaris` in a terminal starts a different app, run `type -a polaris`: another `polaris` earlier in your `PATH` wins. Use `~/.cargo/bin/polaris`, or open it from the menu entry.

**4. Agents**

Settings → Providers installs, updates and signs in to the agents, and shows what Polaris found. By hand:

- Claude Code: install [Claude Code](https://claude.com/claude-code), then `claude auth login`
- Codex: install the [Codex CLI](https://developers.openai.com/codex/cli), then `codex login`
- Antigravity: install the [Antigravity CLI](https://antigravity.google/docs/cli/install) (`agy`), then `agy login`
- OpenCode: install [OpenCode](https://opencode.ai), then `opencode auth login`

Optional extras (`git`, the xdg portal or `kdialog`/`zenity` for folder dialogs, `xdg-open`, the Discord app) are listed in [`rust/README.md`](./rust/README.md#install-on-linux), together with where data lives and how to uninstall.

## Run from a checkout

```sh
cd rust
cargo run -p polaris-app --release
cargo test
```

## Security and privacy

- State is one file, `~/.polaris/rust-state.json` (override with `POLARIS_HOME`), readable only by you.
- Polaris itself goes online for: your Claude and OpenCode Go usage limits (token over stdin, never on a command line), a public model price list, GitHub through your `gh` sign-in, the SSH hosts you add, and an agent installer or updater when you ask for it. Your agents talk to their own providers.
- Prompts go to the agent over stdin or a protocol, except OpenCode, which takes them as an argument.
- Links in agent output open only if they are `http`, `https` or `mailto`.
- Cloning refuses option-like input and blocks command-running git transports.
- Discord Rich Presence is local only and can hide project and file names (Settings → Integrations).
- The access picker matters: _Full access_ runs the agent without permission prompts. Isolation (off unless you turn it on) limits what an agent can see; its limits are in [`rust/README.md`](./rust/README.md).

Found a vulnerability? Please open a private security advisory on GitHub rather than a public issue.

## Repository map

| Path                | What lives there                                  |
| ------------------- | ------------------------------------------------- |
| `rust/polaris-app`  | The native UI (Iced 0.14)                         |
| `rust/polaris-core` | No UI: state, agents, sandbox, usage and the rest |
| `docs/screenshots`  | Screenshots                                       |
| `AGENTS.md`         | How to work on this repository                    |

## Credits

- **[T3 Code](https://github.com/pingdotgg/t3code)** by T3 Tools Inc. (MIT): the project Polaris is forked from.
- **[Polaris for Electron](https://github.com/staraepp/polaris/tree/electron)** by staraepp: the fork of T3 Code this app rewrites in Rust.
- **[arcthurr](https://github.com/arcthurr)**: started the Rust rewrite.
- **[Iced](https://github.com/iced-rs/iced)** (MIT): the Rust GUI toolkit.
- **[Claude Code](https://claude.com/claude-code)** by Anthropic and **[Codex](https://github.com/openai/codex)** by OpenAI: the agents Polaris drives.
- **bot-avatars** by Jakub Antalik (MIT): Orbie and the project bots.
- **[claude-rpc](https://github.com/rar-file/claude-rpc)** (MIT): the idea and the Discord application behind Rich Presence.
- **[Lucide](https://lucide.dev)** (ISC): icons.
- **border-beam** (MIT): the origin of the composer beam. See [`border-beam-NOTICE.md`](./rust/polaris-app/assets/border-beam-NOTICE.md).

## Contributing

Polaris is a personal project shared in the open. Issues and small pull requests are welcome; read [AGENTS.md](./AGENTS.md) first. For bugs in T3 Code itself, go to [upstream](https://github.com/pingdotgg/t3code).

## License

[MIT](./LICENSE). Copyright T3 Tools Inc. for T3 Code, and staraepp for the Polaris changes. Third-party notices for bundled code are kept next to that code.
