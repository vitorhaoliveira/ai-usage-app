//! API prices in USD per million tokens, checked on 2026-12-29:
//! <https://platform.claude.com/docs/en/about-claude/pricing>

use super::transcripts::Usage;

struct Price {
    input: f64,
    output: f64,
    cache_read: f64,
}

const fn price(input: f64, output: f64, cache_read: f64) -> Price {
    Price {
        input,
        output,
        cache_read,
    }
}

fn lookup(model: &str, prompt_tokens: u64) -> Option<Price> {
    // IDs may carry a date (-20251001) or context ([1m]) suffix.
    let id = model.split('[').next().unwrap_or(model);
    let id = match id.rsplit_once('-') {
        Some((base, date)) if date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit()) => base,
        _ => id,
    };
    Some(match id {
        "claude-fable-5-2" | "claude-mythos-5-2" => price(8.0, 40.0, 0.20),
        "claude-fable-5-1" | "claude-mythos-5-1" => price(10.0, 50.0, 0.25),
        "claude-fable-5" | "claude-mythos-5" => price(10.0, 50.0, 1.0),
        "claude-opus-5-6" | "claude-opus-5-5" => price(4.0, 20.0, 0.20),
        "claude-opus-5" | "claude-opus-4-8" | "claude-opus-4-7" | "claude-opus-4-6"
        | "claude-opus-4-5" => price(5.0, 25.0, 0.50),
        "claude-sonnet-5-6" | "claude-sonnet-5-5" => price(2.0, 10.0, 0.10),
        "claude-sonnet-5" => price(2.0, 10.0, 0.20),
        "claude-sonnet-4-6" | "claude-sonnet-4-5" => price(3.0, 15.0, 0.30),
        "claude-haiku-5-5" if prompt_tokens > 100_000 => price(0.50, 2.50, 0.05),
        "claude-haiku-5-5" => price(0.10, 0.50, 0.01),
        "claude-haiku-4-5" => price(1.0, 5.0, 0.10),
        _ => return None,
    })
}

pub fn estimate_usd(model: &str, u: &Usage) -> Option<f64> {
    let p = lookup(model, u.prompt_tokens())?;
    let (w5m, w1h) = u.cache_writes();
    let tokens = u.input_tokens as f64 * p.input
        + w5m as f64 * p.input * 1.25
        + w1h as f64 * p.input * 2.0
        + u.cache_read_input_tokens as f64 * p.cache_read
        + u.output_tokens as f64 * p.output;
    let fast = if u.speed.as_deref() == Some("fast") {
        2.0
    } else {
        1.0
    };
    let geo = if u.inference_geo.as_deref() == Some("us") {
        1.1
    } else {
        1.0
    };
    Some(tokens / 1e6 * fast * geo + u.server_tool_use.web_search_requests as f64 * 0.01)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(json: serde_json::Value) -> Usage {
        serde_json::from_value(json).unwrap()
    }

    fn near(a: Option<f64>, b: f64) {
        assert!((a.unwrap() - b).abs() < 1e-9, "{a:?} != {b}");
    }

    #[test]
    fn prices_each_token_category() {
        let u = usage(serde_json::json!({
            "input_tokens": 1_000_000, "output_tokens": 1_000_000,
            "cache_read_input_tokens": 1_000_000, "cache_creation_input_tokens": 2_000_000,
            "cache_creation": {"ephemeral_5m_input_tokens": 1_000_000, "ephemeral_1h_input_tokens": 1_000_000},
            "server_tool_use": {"web_search_requests": 100}
        }));
        near(
            estimate_usd("claude-opus-5-5", &u),
            4.0 + 20.0 + 0.2 + 5.0 + 8.0 + 1.0,
        );
    }

    #[test]
    fn writes_without_ttl_breakdown_use_five_minute_price() {
        let u = usage(serde_json::json!({"cache_creation_input_tokens": 1_000_000}));
        near(estimate_usd("claude-opus-5-5", &u), 5.0);
    }

    #[test]
    fn haiku_long_prompt_counts_cache() {
        let u = usage(serde_json::json!({"cache_read_input_tokens": 1_000_000}));
        near(estimate_usd("claude-haiku-5-5", &u), 0.05);
    }

    #[test]
    fn fast_and_geo_multiply() {
        let u = usage(
            serde_json::json!({"input_tokens": 1_000_000, "speed": "fast", "inference_geo": "us"}),
        );
        near(estimate_usd("claude-opus-5-5", &u), 8.8);
    }

    #[test]
    fn strips_suffixes_and_rejects_unknown() {
        let u = usage(serde_json::json!({"input_tokens": 1_000_000}));
        near(estimate_usd("claude-haiku-4-5-20251001", &u), 1.0);
        near(estimate_usd("claude-opus-5-5[1m]", &u), 4.0);
        near(estimate_usd("claude-opus-5-6", &u), 4.0);
        near(estimate_usd("claude-sonnet-5-6", &u), 2.0);
        assert_eq!(estimate_usd("claude-future-9", &u), None);
    }
}
