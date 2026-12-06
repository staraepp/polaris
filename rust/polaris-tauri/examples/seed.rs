//! Dev helper for isolated runs:
//! `POLARIS_HOME=<temp> cargo run -p polaris-tauri --example seed -- <project path>`
//! adds one project and one thread to the store so the UI opens on the app
//! instead of the first-run wizard.

fn main() {
    let path = std::env::args()
        .nth(1)
        .expect("usage: seed <project path>");
    let mut store = polaris_core::store::Store::open_default().expect("open store");
    let project = store
        .add_project(std::path::Path::new(&path))
        .expect("add project");
    let thread = store
        .add_thread(&project, polaris_core::model::ProviderKind::Claude)
        .expect("add thread");
    println!("seeded project {project} thread {thread}");
}
