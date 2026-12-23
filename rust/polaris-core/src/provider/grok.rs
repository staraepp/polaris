//! Grok Build: `grok agent stdio`, the CLI's own Agent Client Protocol server (see `acp.rs`), with
//! the sign-in of `grok login` or an `XAI_API_KEY`. Follows the Electron app's `GrokAcpSupport`.

use super::acp::{self, AcpSpec, Effort};
use super::{AgentEvent, TurnRequest};
use crate::catalog::{self, Access, Listed};
use crate::model::ProviderKind;
use anyhow::Result;
use serde_json::{Value, json};
use std::path::Path;
use tokio::sync::mpsc::UnboundedSender;

/// Its access is set when it starts, not per session.
fn no_mode(_: Access) -> Option<&'static str> {
    None
}

/// The mode is named even when it is the normal one: the user's own config may say otherwise.
fn args(access: Access) -> Vec<std::ffi::OsString> {
    let mode = match access {
        Access::Full => return ["agent", "--always-approve", "stdio"].map(Into::into).into(),
        Access::Auto => "auto",
        Access::AutoEdits => "acceptEdits",
        Access::Supervised => "default",
    };
    ["--permission-mode", mode, "agent", "stdio"].map(Into::into).into()
}

pub fn spec(access: Access, api_key: bool) -> AcpSpec {
    AcpSpec {
        name: "Grok Build".into(),
        command: None,
        args: args(access),
        env: vec![],
        // Never `grok.com`, the method that opens a browser.
        auth_methods: if api_key { &["xai.api_key", "cached_token"] } else { &["cached_token"] },
        sign_in_hint: "Run `grok login` (Settings → Providers → Sign in).".into(),
        mode_for: no_mode,
        client_meta: Value::Null,
        init_meta: json!({"clientType": "extension"}),
        effort: Effort::WithModel,
    }
}

fn has_key() -> bool {
    std::env::var("XAI_API_KEY").is_ok_and(|k| !k.trim().is_empty())
}

pub async fn run(req: &TurnRequest, tx: &UnboundedSender<AgentEvent>) -> Result<()> {
    let mut req = req.clone();
    req.model = catalog::own_id(ProviderKind::Grok, req.model.as_deref()).map(str::to_owned);
    acp::run(&req, tx, &spec(req.access, has_key())).await
}

/// The models it offers, which it says on starting; signed out there is only its default.
pub async fn fetch_models(program: &Path) -> Result<Vec<Listed>> {
    Ok(parse_models(&acp::ask(program, &spec(Access::Supervised, has_key()), None).await?))
}

fn parse_models(init: &Value) -> Vec<Listed> {
    let models = init["_meta"]["modelState"]["availableModels"].as_array().into_iter().flatten();
    models
        .filter_map(|m| {
            let id = m["modelId"].as_str().filter(|s| !s.is_empty())?;
            let efforts: Vec<&Value> = m["_meta"]["reasoningEfforts"].as_array().into_iter().flatten().collect();
            Some(Listed {
                id: id.to_owned(),
                name: m["name"].as_str().filter(|s| !s.is_empty()).unwrap_or(id).to_owned(),
                levels: efforts.iter().filter_map(|e| e["value"].as_str().or(e["id"].as_str()).map(str::to_owned)).collect(),
                default_level: m["_meta"]["reasoningEffort"].as_str().map(str::to_owned),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn access_levels_become_permission_modes() {
        assert_eq!(args(Access::Full), ["agent", "--always-approve", "stdio"]);
        assert_eq!(args(Access::AutoEdits), ["--permission-mode", "acceptEdits", "agent", "stdio"]);
        assert_eq!(args(Access::Supervised), ["--permission-mode", "default", "agent", "stdio"]);
        assert!([true, false].iter().all(|k| !spec(Access::Full, *k).auth_methods.contains(&"grok.com")), "no browser from a turn");
    }

    #[test]
    fn models_come_from_the_greeting() {
        // Shortened from what Grok Build 1.0.41 answers to `initialize`.
        let list = parse_models(&json!({"_meta": {"modelState": {"currentModelId": "grok-4.7", "availableModels": [
            {"modelId": "grok-4.7", "name": "Grok 4.7", "_meta": {"reasoningEffort": "high", "reasoningEfforts": [{"id": "xhigh", "value": "xhigh"}, {"id": "high", "value": "high"}]}},
            {"modelId": "default", "name": "Auto", "_meta": {}}]}}}));
        assert_eq!((list[0].name.as_str(), list[0].levels.len(), list[0].default_level.as_deref()), ("Grok 4.7", 2, Some("high")));
        assert!(list[1].levels.is_empty());
    }
}
