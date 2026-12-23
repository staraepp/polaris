//! `cargo run -p polaris-core --example turn -- <claude|codex|opencode|antigravity|cursor|grok|pi> <dir> <sandbox:0|1> <prompt> [model] [effort] [service-tier]`
//! Runs one turn and prints the events. Handy for checking a driver without the UI.
use polaris_core::model::ProviderKind;
use polaris_core::provider::*;

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let provider = match a[0].as_str() {
        "codex" => ProviderKind::Codex,
        "opencode" => ProviderKind::OpenCode,
        "antigravity" => ProviderKind::Antigravity,
        "cursor" => ProviderKind::Cursor,
        "grok" => ProviderKind::Grok,
        "pi" => ProviderKind::Pi,
        _ => ProviderKind::Claude,
    };
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let req = TurnRequest {
        provider,
        project_dir: a[1].clone().into(),
        sandbox: a[2] == "1",
        prompt: a[3].clone(),
        attachments: vec![],
        // POLARIS_REMOTE=user@host runs the turn there; <dir> is then a folder on it.
        remote: std::env::var("POLARIS_REMOTE").ok().map(|target| polaris_core::remote::Remote { target, port: None }),
        session_id: None,
        model: a.get(4).cloned(),
        effort: a.get(5).cloned(),
        service_tier: a.get(6).cloned(),
        access: Default::default(),
        acp: None,
    };
    let run = tokio::spawn(run_turn(req, tx));
    while let Some(ev) = rx.recv().await {
        println!("{ev:?}");
    }
    run.await.unwrap();
}
