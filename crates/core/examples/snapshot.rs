//! Diagnostics: `cargo run --release -p ai-usage-core --example snapshot -- ~/.claude`
use ai_usage_core::{
    Provider,
    claude::{ClaudeProvider, limits::LimitsStore},
    remote::{Quota, QuotaSource, RemoteProvider},
};
use std::sync::Arc;

struct NoCheck;

impl QuotaSource for NoCheck {
    fn fetch(&self) -> Result<Quota, String> {
        Ok(Quota::default())
    }
    fn available(&self) -> bool {
        false
    }
}

fn main() {
    let dir = std::env::args().nth(1).expect("pass the Claude directory");
    let store = LimitsStore::new(std::env::temp_dir().join("ai-usage-nonexistent.json"));
    let auth = RemoteProvider::new(
        "claude",
        "Claude",
        Arc::new(NoCheck),
        Arc::default(),
        Arc::new(|| {}),
    );
    let mut provider = ClaudeProvider::new(dir.into(), store, auth);
    for _ in 0..2 {
        let start = std::time::Instant::now();
        let snapshot = provider.snapshot(chrono::Local::now());
        println!("{:?}\n{snapshot:#?}", start.elapsed());
    }
}
