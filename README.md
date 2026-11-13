# Polaris

A native Linux home for your coding agents. Polaris runs **Claude Code** and **Codex** side by side with your own subscriptions, in one fast window written in Rust: no Electron, no webview, no Node.

![Polaris dashboard](docs/screenshots/dashboard.webp)

Polaris is an open-source hard fork of [T3 Code](https://github.com/pingdotgg/t3code) by T3 Tools (MIT). The native app lives in [`rust/`](./rust); the original TypeScript/Electron app it grew from is still in this repository (see [Repository map](#repository-map)).

## Showcase

The screenshot above is the home page, with real data from a running install:

- **Greeting and Orbie**, the assistant's bot. Every project gets its own bot.
- **Spend and tokens**: total, this week, today, and tokens per turn.
- **Usage limits**: your Claude 5-hour and weekly limits, with time until reset.
- **Models used** and **models by project**.
- **Start, Threads and Activity**: jump into a new thread, pick up an old one, see the last 18 weeks as a heatmap.

More in the app: a composer glow that follows how hard the agent is thinking, a rainbow border while you type, Discord Rich Presence, a project panel with branch and changes, an import of your threads from the Electron Polaris, and your own font.

## Install (Linux)

Polaris builds from source into one binary, `polaris`. Checked on Arch (CachyOS) with Rust 1.99; any Rust new enough for edition 2024 (1.85 or later) works.

**1. Build tools and libraries**

| Distro          | Packages                                                                                                                                                   |
| --------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Arch / CachyOS  | `sudo pacman -S --needed rustup base-devel git curl sqlite fontconfig vulkan-icd-loader libxkbcommon wayland` then `rustup default stable`                 |
| Debian / Ubuntu | `sudo apt install build-essential git curl sqlite3 fontconfig libvulkan1 libxkbcommon0 libwayland-client0 pkg-config` and Rust from [rustup.rs](https://rustup.rs) |
| Fedora          | `sudo dnf install gcc git curl sqlite fontconfig vulkan-loader libxkbcommon wayland-devel pkgconf` and Rust from [rustup.rs](https://rustup.rs)           |

The window is drawn with wgpu (Vulkan, falling back to software rendering) and runs on Wayland or X11. A working GPU driver is recommended.

**2. Build and install**

```sh
git clone https://github.com/arcthurr/polaris-rust polaris
cd polaris/rust
cargo install --path polaris-app --locked   # writes ~/.cargo/bin/polaris
polaris                                     # or: polaris /path/to/repo
```

The first build takes a few minutes. Make sure `~/.cargo/bin` is on your `PATH`. To update, pull and run the same `cargo install` line again.

**3. Add it to your app menu (optional)**

This makes Polaris start like any other desktop app. It works in bash, zsh and fish, and uses its own file name so it does not replace an older Polaris entry:

```sh
mkdir -p ~/.local/share/applications
printf '%s\n' '[Desktop Entry]' 'Type=Application' 'Name=Polaris (Rust)' 'Comment=Coding agents in one native window' "Exec=$HOME/.cargo/bin/polaris %U" 'Terminal=false' 'Categories=Development;' > ~/.local/share/applications/polaris-rust.desktop
update-desktop-database ~/.local/share/applications 2>/dev/null
```

"Polaris (Rust)" now shows up in your launcher. It always starts the newest build, so updating needs no change here. To remove it, delete `~/.local/share/applications/polaris-rust.desktop`.

If typing `polaris` in a terminal starts a different app, run `type -a polaris`: another `polaris` earlier in your `PATH` wins. Use `~/.cargo/bin/polaris`, or rely on the menu entry, which uses the full path.

**4. Agents**

Install and sign in to at least one agent in a terminal first. Settings → Providers shows what Polaris found.

- Claude Code: install [Claude Code](https://claude.com/claude-code), then `claude auth login`
- Codex: install the [Codex CLI](https://developers.openai.com/codex/cli), then `codex login`

Optional extras (`git`, `kdialog`/`zenity` for folder dialogs, `xdg-open`, the Discord app) are listed in [`rust/README.md`](./rust/README.md#install-on-linux), together with where data lives and how to uninstall.

## Run from a checkout

```sh
cd rust
cargo run -p polaris-app --release
cargo test
```

## Security and privacy

- Everything runs on your machine. State is one file, `~/.polaris/rust-state.json` (override with `POLARIS_HOME`), readable only by you.
- The only network call Polaris makes itself is the read-only Claude usage request to `api.anthropic.com`, using the token Claude Code already stored. It goes to curl over stdin, never on a command line. Your agents talk to their own providers.
- Prompts go to the agent over stdin, never as command-line arguments.
- Links in agent output open only if they are `http`, `https` or `mailto`.
- Cloning refuses option-like input and blocks command-running git transports.
- Discord Rich Presence is local only and can hide project and file names (Settings → Integrations).
- The access picker matters: _Full access_ runs the agent without permission prompts. Use it on projects you trust. Isolated runs are switched off for now.

Found a vulnerability? Please open a private security advisory on GitHub rather than a public issue.

## Repository map

| Path                | What lives there                                                              |
| ------------------- | ----------------------------------------------------------------------------- |
| `rust/polaris-app`  | The native UI (Iced 0.14)                                                     |
| `rust/polaris-core` | No UI: state, providers (Claude, Codex), usage, Discord, import               |
| `apps/`, `packages/` | The original TypeScript/Electron Polaris, kept for reference and for importing |
| `docs/`             | Screenshots and upstream's user and internals docs                            |
| `AGENTS.md`         | How to work on this repository (for people and coding agents)                 |

## Credits

- **[T3 Code](https://github.com/pingdotgg/t3code)** by T3 Tools Inc. (MIT): the project Polaris is forked from.
- **[Staraepp's Polaris](https://github.com/staraepp/polaris)** was the forked and remade version of T3 Code in electron which, in this repo, is rewritten in Rust.
- **[Iced](https://github.com/iced-rs/iced)** (MIT): the Rust GUI toolkit.
- **[Claude Code](https://claude.com/claude-code)** by Anthropic and **[Codex](https://github.com/openai/codex)** by OpenAI: the agents Polaris drives.
- **bot-avatars** by Jakub Antalik (MIT): Orbie and the project bots.
- **[claude-rpc](https://github.com/rar-file/claude-rpc)** (MIT): the idea and the Discord application behind Rich Presence.
- **[Lucide](https://lucide.dev)** (ISC): icons.
- **border-beam** (MIT): the origin of the composer beam. See `apps/web/src/polaris/vendor/border-beam/NOTICE.md`.

## Contributing

Polaris is a personal project shared in the open. Issues and small pull requests are welcome; read [AGENTS.md](./AGENTS.md) first. For bugs in T3 Code itself, go to [upstream](https://github.com/pingdotgg/t3code).

## License

[MIT](./LICENSE). Copyright T3 Tools Inc. for T3 Code, and staraepp for the Polaris changes. Third-party notices for bundled code are kept next to that code.
