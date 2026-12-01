//! Incremental reader for Claude Code JSONL files. Only the model, timestamp,
//! identifiers and token counts are extracted; no conversation text is kept.

use super::pricing;
use crate::{
    domain::UsageTotals,
    error::Result,
    jsonl::{JsonlTail, first_day},
};
use chrono::{DateTime, Local, NaiveDate, Utc};
use serde::{Deserialize, Deserializer};
use std::{collections::HashMap, path::PathBuf};

fn nullable<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(
    d: D,
) -> std::result::Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Usage {
    #[serde(deserialize_with = "nullable")]
    pub input_tokens: u64,
    #[serde(deserialize_with = "nullable")]
    pub output_tokens: u64,
    #[serde(deserialize_with = "nullable")]
    pub cache_read_input_tokens: u64,
    #[serde(deserialize_with = "nullable")]
    pub cache_creation_input_tokens: u64,
    cache_creation: Option<CacheCreation>,
    #[serde(deserialize_with = "nullable")]
    pub server_tool_use: ServerToolUse,
    pub speed: Option<String>,
    pub inference_geo: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct CacheCreation {
    ephemeral_1h_input_tokens: u64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ServerToolUse {
    pub web_search_requests: u64,
}

impl Usage {
    /// (5 minutes, 1 hour). Without a breakdown, assumes 5 minutes.
    pub fn cache_writes(&self) -> (u64, u64) {
        let total = self.cache_creation_input_tokens;
        let hour = self
            .cache_creation
            .as_ref()
            .map_or(0, |c| c.ephemeral_1h_input_tokens)
            .min(total);
        (total - hour, hour)
    }

    pub fn prompt_tokens(&self) -> u64 {
        self.input_tokens + self.cache_read_input_tokens + self.cache_creation_input_tokens
    }
}

#[derive(Deserialize)]
struct Line {
    #[serde(rename = "type")]
    kind: String,
    timestamp: DateTime<Utc>,
    #[serde(rename = "requestId")]
    request_id: Option<String>,
    message: Message,
}

#[derive(Deserialize)]
struct Message {
    id: String,
    model: String,
    usage: Usage,
}

struct Entry {
    day: NaiveDate,
    tokens: u64,
    output: u64,
    usd: Option<f64>,
}

pub struct TranscriptReader {
    tail: JsonlTail,
    entries: Entries,
}

type Entries = HashMap<(String, Option<String>), Entry>;

impl TranscriptReader {
    pub fn new(root: PathBuf) -> Self {
        Self {
            tail: JsonlTail::new(root),
            entries: HashMap::new(),
        }
    }

    pub fn refresh(&mut self, now: DateTime<Local>) -> Result<()> {
        let first_day = first_day(now);
        self.entries.retain(|_, e| e.day >= first_day);
        let entries = &mut self.entries;
        self.tail
            .refresh(now, |_, line| ingest(entries, line, first_day))
    }

    /// Totals for today and the last seven local calendar days.
    pub fn totals(&self, now: DateTime<Local>) -> (UsageTotals, UsageTotals) {
        let (mut today, mut week) = (UsageTotals::default(), UsageTotals::default());
        let (start, end) = (first_day(now), now.date_naive());
        for e in self
            .entries
            .values()
            .filter(|e| (start..=end).contains(&e.day))
        {
            add(&mut week, e);
            if e.day == end {
                add(&mut today, e);
            }
        }
        (today, week)
    }
}

fn ingest(entries: &mut Entries, raw: &[u8], first_day: NaiveDate) {
    // The format is not a public contract: lines of other types are ignored.
    let Ok(line) = serde_json::from_slice::<Line>(raw) else {
        return;
    };
    let day = line.timestamp.with_timezone(&Local).date_naive();
    if line.kind != "assistant" || line.message.model == "<synthetic>" || day < first_day {
        return;
    }
    let u = &line.message.usage;
    let entry = Entry {
        day,
        tokens: u.prompt_tokens() + u.output_tokens,
        output: u.output_tokens,
        usd: pricing::estimate_usd(&line.message.model, u),
    };
    // Each response block repeats the same usage; resumed sessions also copy lines.
    let key = (line.message.id, line.request_id);
    match entries.get(&key) {
        Some(old) if old.tokens >= entry.tokens => {}
        _ => {
            entries.insert(key, entry);
        }
    }
}

fn add(t: &mut UsageTotals, e: &Entry) {
    t.tokens += e.tokens;
    t.output_tokens += e.output;
    match e.usd {
        Some(usd) => *t.estimated_usd.get_or_insert(0.0) += usd,
        None => t.unpriced_messages += 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs::{self, File},
        io::{Seek, SeekFrom, Write},
    };

    fn line(id: &str, when: DateTime<Local>, output: u64) -> String {
        serde_json::json!({
            "type": "assistant", "timestamp": when.to_rfc3339(), "requestId": "r",
            "message": {"id": id, "model": "claude-opus-5-5", "usage": {
                "input_tokens": 10, "output_tokens": output,
                "cache_creation": null, "server_tool_use": null}}
        })
        .to_string()
    }

    fn setup() -> (tempfile::TempDir, File, TranscriptReader, DateTime<Local>) {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("project/subagents");
        fs::create_dir_all(&sub).unwrap();
        let file = File::create(sub.join("a.jsonl")).unwrap();
        let reader = TranscriptReader::new(dir.path().to_owned());
        (dir, file, reader, Local::now())
    }

    #[test]
    fn dedupes_blocks_and_keeps_most_complete() {
        let (_d, mut f, mut r, now) = setup();
        for out in [5, 90, 90] {
            writeln!(f, "{}", line("m1", now, out)).unwrap();
        }
        r.refresh(now).unwrap();
        assert_eq!(r.totals(now).0.output_tokens, 90);
        assert_eq!(r.totals(now).0.tokens, 100);
    }

    #[test]
    fn waits_for_partial_line() {
        let (_d, mut f, mut r, now) = setup();
        let l = line("m1", now, 7);
        write!(f, "{}", &l[..20]).unwrap();
        r.refresh(now).unwrap();
        assert_eq!(r.totals(now).0.tokens, 0);
        writeln!(f, "{}", &l[20..]).unwrap();
        r.refresh(now).unwrap();
        assert_eq!(r.totals(now).0.output_tokens, 7);
    }

    #[test]
    fn separates_today_week_and_older() {
        let (_d, mut f, mut r, now) = setup();
        for (id, days) in [("a", 0), ("b", 6), ("c", 7)] {
            writeln!(f, "{}", line(id, now - chrono::Duration::days(days), 1)).unwrap();
        }
        r.refresh(now).unwrap();
        let (today, week) = r.totals(now);
        assert_eq!((today.output_tokens, week.output_tokens), (1, 2));
    }

    #[test]
    fn survives_garbage_and_truncation() {
        let (_d, mut f, mut r, now) = setup();
        writeln!(f, "garbage\n{{\"type\":\"user\"}}\n{}", line("m1", now, 3)).unwrap();
        r.refresh(now).unwrap();
        f.set_len(0).unwrap();
        f.seek(SeekFrom::Start(0)).unwrap();
        writeln!(f, "{}", line("m2", now, 4)).unwrap();
        r.refresh(now).unwrap();
        assert_eq!(r.totals(now).0.output_tokens, 7);
    }

    #[test]
    fn missing_directory_is_empty() {
        let mut r = TranscriptReader::new("/nonexistent/path".into());
        r.refresh(Local::now()).unwrap();
    }
}
