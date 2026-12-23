//! Antigravity: `agy acp`, the CLI's own Agent Client Protocol server (see `acp.rs`).
//! It uses the CLI's sign-in (`agy login`), so no runtime is downloaded and no key is handled here.

use super::acp::{self, AcpSpec};
use super::{AgentEvent, TurnRequest};
use crate::catalog::Access;
use tokio::sync::mpsc::UnboundedSender;

/// Antigravity's permission modes, as the Electron app maps its runtime modes.
fn mode_for(access: Access) -> Option<&'static str> {
    Some(match access {
        Access::Full => "yolo",
        Access::AutoEdits => "auto_edit",
        Access::Supervised | Access::Auto => "default",
    })
}

pub fn spec() -> AcpSpec {
    AcpSpec {
        name: "Antigravity".into(),
        command: None,
        args: vec!["acp".into()],
        env: vec![],
        auth_methods: &["oauth-personal"],
        sign_in_hint: "Run `agy login` (Settings → Providers → Sign in).".into(),
        mode_for,
        client_meta: serde_json::Value::Null,
        init_meta: serde_json::Value::Null,
        effort: acp::Effort::None,
    }
}

/// Antigravity has no effort setting: its models come in effort variants (`…-low`, `…-high`).
/// An effort the user picked moves a model to its variant of that level, when the account has one.
/// With none picked, the chosen model runs as it is.
pub fn with_effort(model: &str, effort: Option<&str>, known: impl Fn(&str) -> bool) -> String {
    const LEVELS: [&str; 4] = ["low", "medium", "high", "xhigh"];
    let Some(effort) = effort else { return model.to_owned() };
    let Some((base, suffix)) = model.rsplit_once('-').filter(|(_, s)| LEVELS.contains(s)) else { return model.to_owned() };
    let level = match effort {
        "low" | "medium" | "high" | "xhigh" => effort,
        "max" | "ultracode" => "xhigh",
        "ultrathink" => "high",
        _ => suffix,
    };
    let candidate = format!("{base}-{level}");
    if known(&candidate) { candidate } else { model.to_owned() }
}

pub async fn run(req: &TurnRequest, tx: &UnboundedSender<AgentEvent>) -> anyhow::Result<()> {
    let mut req = req.clone();
    if let Some(model) = req.model.as_deref() {
        req.model = Some(with_effort(model, req.effort.as_deref(), |id| crate::catalog::find_model(id).is_some()));
    }
    acp::run(&req, tx, &spec()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_follow_electron() {
        assert_eq!(mode_for(Access::Full), Some("yolo"));
        assert_eq!(mode_for(Access::AutoEdits), Some("auto_edit"));
        assert_eq!(mode_for(Access::Supervised), Some("default"));
        assert_eq!(spec().args, vec![std::ffi::OsString::from("acp")]);
    }

    #[test]
    fn effort_picks_the_models_variant() {
        let has = |id: &str| matches!(id, "m-low" | "m-high" | "m-xhigh");
        assert_eq!(with_effort("m-low", Some("high"), has), "m-high");
        assert_eq!(with_effort("m-low", Some("max"), has), "m-xhigh");
        assert_eq!(with_effort("m-low", Some("medium"), has), "m-low", "no medium variant: keep the model");
        assert_eq!(with_effort("m-high", None, has), "m-high", "no effort picked: the model as chosen");
        assert_eq!(with_effort("gemini-pro-orchestrator", Some("high"), has), "gemini-pro-orchestrator", "no level in the id");
    }
}
