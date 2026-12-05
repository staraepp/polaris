//! `cargo run -p polaris-core --example setup -- <check|install|update> <claude|codex|opencode>`
use polaris_core::model::ProviderKind;
use polaris_core::setup::{self, Action, Auth};

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let provider = match a[1].as_str() {
        "codex" => ProviderKind::Codex,
        "opencode" => ProviderKind::OpenCode,
        _ => ProviderKind::Claude,
    };
    if a[0] != "check" {
        let action = if a[0] == "update" { Action::Update } else { Action::Install };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let print = tokio::spawn(async move {
            while let Some(l) = rx.recv().await {
                println!("| {l}");
            }
        });
        let result = setup::run(provider, action, tx).await;
        print.await.ok();
        println!("result: {result:?}");
    }
    let s = setup::check(provider).await;
    // How someone signed in is left out: this output may end up in logs.
    let auth = match s.auth {
        Auth::SignedIn(_) => "signed in",
        Auth::SignedOut => "signed out",
        Auth::Unknown => "unknown",
    };
    println!("path: {:?}\nversion: {}\n{auth}", s.path, s.version);
}
