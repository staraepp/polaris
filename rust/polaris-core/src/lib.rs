//! Polaris core: everything except pixels.
//!
//! - [`model`] / [`store`]: projects, threads and messages, saved as JSON.
//! - [`provider`]: drivers that run Claude Code, Codex and OpenCode and turn their
//!   protocols into [`provider::AgentEvent`]s.
//! - [`sandbox`]: runs an agent inside a bubblewrap container so it can only
//!   touch the project folder.

pub mod acp_registry;
pub mod agy_usage;
pub mod attachment;
pub mod catalog;
pub mod checkpoint;
pub mod context;
pub mod discord;
pub mod files;
pub mod font;
pub mod forgejo;
pub mod clone;
pub mod git;
pub mod history;
pub mod import;
pub mod instance;
pub mod model;
pub mod platform;
#[cfg(target_os = "linux")]
pub mod portal;
pub mod provider;
pub mod pulls;
pub mod quota;
pub mod remote;
pub mod sandbox;
pub mod setup;
pub mod schedule;
pub mod settle;
pub mod skills;
pub mod snapshot;
pub mod store;
pub mod team;
pub mod themes;
pub mod update;
pub mod usage;
pub mod worktree;
