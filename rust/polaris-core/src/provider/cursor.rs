//! Cursor: `cursor-agent acp`, the CLI's own Agent Client Protocol server (see `acp.rs`), with the
//! sign-in of `cursor-agent login`. Follows the Electron app's `CursorAcpSupport`.

use super::acp::{self, AcpSpec, Effort};
use super::{AgentEvent, TurnRequest};
use crate::catalog::{self, Access, Listed};
use crate::model::ProviderKind;
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::path::Path;
use tokio::sync::mpsc::UnboundedSender;

const SIGN_IN: &str = "Run `cursor-agent login` (Settings → Providers → Sign in).";

/// `ask` neither edits nor runs commands, which is what Supervised means where nobody can be asked.
fn mode_for(access: Access) -> Option<&'static str> {
    Some(if access == Access::Supervised { "ask" } else { "agent" })
}

fn args(access: Access) -> Vec<std::ffi::OsString> {
    let flag = match access {
        Access::Full => Some("--force"),
        Access::Auto => Some("--auto-review"),
        Access::AutoEdits | Access::Supervised => None,
    };
    flag.into_iter().chain(["acp"]).map(Into::into).collect()
}

pub fn spec(access: Access) -> AcpSpec {
    AcpSpec {
        name: "Cursor".into(),
        command: None,
        args: args(access),
        env: vec![],
        auth_methods: &["cursor_login"],
        sign_in_hint: SIGN_IN.into(),
        mode_for,
        // Models by their plain name, with effort as an option of its own instead of one model per level.
        client_meta: json!({"parameterizedModelPicker": true}),
        init_meta: Value::Null,
        effort: Effort::ConfigOption,
    }
}

/// Signed out, the CLI answers `authenticate` by opening a browser and waiting: look first.
async fn signed_out(program: &Path) -> bool {
    let out = crate::platform::acmd(program).arg("status").env("PATH", crate::sandbox::path_for(program)).stdin(std::process::Stdio::null()).kill_on_drop(true).output();
    match tokio::time::timeout(std::time::Duration::from_secs(20), out).await {
        Ok(Ok(o)) => String::from_utf8_lossy(&[o.stdout, o.stderr].concat()).contains("Not logged in"),
        _ => false,
    }
}

pub async fn run(req: &TurnRequest, tx: &UnboundedSender<AgentEvent>) -> Result<()> {
    if req.remote.is_none()
        && let Some(program) = super::locate(ProviderKind::Cursor)
        && signed_out(&program).await
    {
        bail!("Cursor is not signed in. {SIGN_IN}");
    }
    let mut req = req.clone();
    req.model = catalog::own_id(ProviderKind::Cursor, req.model.as_deref()).map(str::to_owned);
    acp::run(&req, tx, &spec(req.access)).await
}

/// The signed-in account's models.
pub async fn fetch_models(program: &Path) -> Result<Vec<Listed>> {
    if signed_out(program).await {
        bail!("Cursor is not signed in. {SIGN_IN}");
    }
    Ok(parse_models(&acp::ask(program, &spec(Access::Supervised), Some("cursor/list_available_models")).await?))
}

fn parse_models(answer: &Value) -> Vec<Listed> {
    let models = answer["models"].as_array().into_iter().flatten();
    models
        .filter_map(|m| {
            let id = m["value"].as_str().map(str::trim).filter(|s| !s.is_empty())?;
            let effort = acp::effort_config(&m["configOptions"]);
            Some(Listed {
                id: id.to_owned(),
                name: m["name"].as_str().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(id).to_owned(),
                levels: effort.map(|o| acp::option_values(o).into_iter().map(acp::level_name).collect()).unwrap_or_default(),
                default_level: effort.and_then(|o| o["currentValue"].as_str()).map(acp::level_name),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn access_levels_become_flags_and_modes() {
        assert_eq!(args(Access::Full), ["--force", "acp"]);
        assert_eq!(args(Access::Auto), ["--auto-review", "acp"]);
        assert_eq!(args(Access::AutoEdits), ["acp"]);
        assert_eq!((args(Access::Supervised), mode_for(Access::Supervised)), (vec!["acp".into()], Some("ask")));
        assert_eq!(mode_for(Access::Full), Some("agent"), "a thread that was Supervised leaves `ask`");
    }

    #[test]
    fn models_bring_their_effort_levels() {
        let list = parse_models(&json!({"models": [
            {"value": "gpt-5", "name": "GPT-5", "configOptions": [
                {"id": "fast", "name": "Fast", "type": "select", "currentValue": "false", "options": [{"value": "false"}, {"value": "true"}]},
                {"id": "effort", "name": "Effort", "type": "select", "currentValue": "medium", "options": [{"value": "medium", "name": "Medium"}, {"value": "extra-high", "name": "Extra High"}]}]},
            {"value": "composer", "name": "Composer"},
            {"value": " ", "name": "nothing"}]}));
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].levels.clone(), list[0].default_level.as_deref()), (vec!["medium".to_owned(), "xhigh".to_owned()], Some("medium")));
        assert!(list[1].levels.is_empty());
    }
}
