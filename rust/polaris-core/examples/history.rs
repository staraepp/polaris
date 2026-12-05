//! `cargo run -p polaris-core --example history` — totals of the CLI history.
#[tokio::main]
async fn main() {
    let h = polaris_core::history::load(vec![]).await;
    let mut by = std::collections::BTreeMap::<(String, String), (usize, u64, f64)>::new();
    for r in &h.records {
        let m = by.entry((r.provider.label().into(), r.model.clone())).or_default();
        (m.0, m.1, m.2) = (m.0 + 1, m.1 + r.input_tokens + r.output_tokens, m.2 + r.cost_usd);
    }
    for ((p, m), (n, t, c)) in by {
        println!("{p:12} {m:36} {n:6} responses {t:12} tokens ${c:.2}");
    }
    println!("unpriced: {:?}", h.unpriced);
}
