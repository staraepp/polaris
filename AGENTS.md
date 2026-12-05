# AGENTS.md — Polaris

Polaris is a personal **hard fork** of T3 Code (MIT), a GUI that wraps coding-agent CLIs. `main` is the native app for Linux, macOS and Windows, written in Rust. The TypeScript/Electron app it grew from is on the [`electron`](https://github.com/staraepp/polaris/tree/electron) branch: it stays the reference for behavior and looks, and paths such as `apps/web/...` in code comments and docs refer to that branch.

Read this file first, then `rust/README.md` (what the app does and where).

## Commands

Run from `rust/`. Any Rust new enough for edition 2024 (1.85 or later).

| Command                                  | What it does                      |
| ---------------------------------------- | --------------------------------- |
| `cargo test --workspace`                 | All tests                         |
| `cargo clippy --workspace --all-targets` | Lint                              |
| `cargo run -p polaris-app --release`     | Run the app (see "Dev isolation") |
| `cargo build --release -p polaris-app`   | The one binary, `polaris`         |

CI is `.github/workflows/rust.yml`: check, clippy, test, build and package on Linux, macOS and Windows. Keep platform differences in `polaris-core/src/platform.rs` or a clearly gated block.

## Layout

- `rust/polaris-core`: no UI. State, agent drivers, sandbox, SSH, usage, pull requests, schedules, SnapShots, themes, agent setup.
- `rust/polaris-app`: the Iced 0.14 UI.
- `rust/tools`: offline asset tools.

## Dev isolation (rule)

Every dev or screenshot run uses a temp state folder: `POLARIS_HOME=/tmp/<unique>`, with `POLARIS_NO_DESKTOP_ENTRY=1`. Never point a dev run at `~/.polaris`, never write to another app's files (`~/.t3`, OpenCode's, the agent CLIs' history), and never stop a process you did not start. Never kill by name pattern.

## Rules

- Small diffs. One feature per branch. Update docs in the same change.
- Add or update a test with every behavior change.
- Ask first: adding a dependency, changing the state format incompatibly, touching more than one provider driver, or anything new that sends data off the user's machine.
- Never commit secrets, tokens or API keys. Never put repo, thread or file names into Discord presence unless the user turned that on.
- Keep upstream's `LICENSE` and attribution. Check the license before copying a shader, asset or component, and keep its notice next to it.
- Keep colors and fonts customizable: use theme tokens and `uifont::text`.
