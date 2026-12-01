//! Usage rules and provider adapters. Depends on neither Tauri nor the network.

pub mod alerts;
pub mod claude;
pub mod codex;
pub mod copilot;
pub mod cursor;
pub mod domain;
pub mod error;
mod forecast;
mod fsutil;
pub mod group;
mod jsonl;
pub mod prefs;
pub mod remote;

use chrono::{DateTime, Local};
pub use domain::{ProviderSnapshot, Snapshot};

/// Port implemented by each AI service.
pub trait Provider: Send {
    /// `None` when the service is not used on this computer.
    fn snapshot(&mut self, now: DateTime<Local>) -> Option<ProviderSnapshot>;
}

pub fn collect(providers: &mut [Box<dyn Provider>], now: DateTime<Local>) -> Snapshot {
    let mut providers: Vec<_> = providers
        .iter_mut()
        .filter_map(|p| p.snapshot(now))
        .collect();
    for p in &mut providers {
        let observed_at = p.limits_observed_at.unwrap_or(now.timestamp());
        for limit in &mut p.limits {
            limit.exhausts_at = forecast::exhausts_at(limit, observed_at, now.timestamp());
        }
    }
    Snapshot {
        generated_at: now.timestamp(),
        providers,
    }
}
