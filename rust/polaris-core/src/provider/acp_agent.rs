//! An agent added in Settings → ACP Agents (from the registry or by hand), run through the
//! generic ACP client. Its model is `acp:<id>`; the agent keeps its own model choice.

use super::acp::{self, AcpSpec};
use super::{AgentEvent, TurnRequest};
use crate::catalog::Access;
use crate::model::AcpAgent;
use anyhow::{Context, Result};
use tokio::sync::mpsc::UnboundedSender;

/// Nothing is known about an arbitrary agent's modes: permission requests are answered from the
/// access level instead (`acp::pick_option`).
fn no_mode(_: Access) -> Option<&'static str> {
    None
}

pub fn spec(agent: &AcpAgent) -> AcpSpec {
    AcpSpec {
        name: agent.name.clone(),
        command: Some(agent.command.clone()),
        args: agent.args.iter().map(Into::into).collect(),
        env: agent.env.clone(),
        // Registry agents sign in on their own (an environment variable, or their own login).
        auth_methods: &[],
        sign_in_hint: format!("Sign in to {} the way its own documentation says.", agent.name),
        mode_for: no_mode,
        client_meta: serde_json::Value::Null,
        init_meta: serde_json::Value::Null,
        effort: acp::Effort::None,
    }
}

pub async fn run(req: &TurnRequest, tx: &UnboundedSender<AgentEvent>) -> Result<()> {
    let agent = req.acp.as_ref().context("This thread's ACP agent was removed. Pick another model, or add the agent again in Settings → ACP Agents.")?;
    // `req.model` names the agent, not one of its models.
    let mut req = req.clone();
    req.model = None;
    acp::run(&req, tx, &spec(agent)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_spec_carries_the_agents_command_and_environment() {
        let agent = AcpAgent {
            id: "demo".into(),
            name: "Demo".into(),
            command: "npx".into(),
            args: vec!["-y".into(), "demo@1.2.3".into()],
            env: vec![("KEY".into(), "v".into())],
            version: "1.2.3".into(),
            source: "registry".into(),
        };
        let s = spec(&agent);
        assert_eq!((s.command.as_deref(), s.args.len(), s.env.len()), (Some("npx"), 2, 1));
        assert_eq!(agent.model_id(), "acp:demo");
        assert!(s.auth_methods.is_empty());
    }
}
