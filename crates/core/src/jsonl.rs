//! Incremental reader for directories of append-only JSONL files.

use crate::error::Result;
use chrono::{DateTime, Days, Local, NaiveDate};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, BufRead, BufReader, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::SystemTime,
};

pub struct JsonlTail {
    root: PathBuf,
    offsets: HashMap<PathBuf, u64>,
}

impl JsonlTail {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            offsets: HashMap::new(),
        }
    }

    /// Calls `on_line` for each complete line added since the last refresh.
    pub fn refresh(
        &mut self,
        now: DateTime<Local>,
        mut on_line: impl FnMut(&Path, &[u8]),
    ) -> Result<()> {
        // A one-day margin avoids time zone issues when skipping old files.
        let oldest: SystemTime = (now - chrono::Duration::days(8)).into();
        let mut files = Vec::new();
        list(&self.root, &mut files)?;
        self.offsets.retain(|path, _| files.contains(path));
        for path in files {
            // A session may delete the file between listing and reading.
            match self.read_new(&path, oldest, &mut on_line) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                other => other?,
            }
        }
        Ok(())
    }

    fn read_new(
        &mut self,
        path: &Path,
        oldest: SystemTime,
        on_line: &mut impl FnMut(&Path, &[u8]),
    ) -> io::Result<()> {
        let meta = fs::metadata(path)?;
        let mut offset = self.offsets.get(path).copied().unwrap_or(0);
        if meta.len() < offset {
            offset = 0;
        }
        if meta.len() == offset || meta.modified()? < oldest {
            return Ok(());
        }
        let mut file = File::open(path)?;
        file.seek(SeekFrom::Start(offset))?;
        let mut reader = BufReader::with_capacity(256 * 1024, file);
        let mut line = Vec::new();
        loop {
            line.clear();
            let n = reader.read_until(b'\n', &mut line)?;
            // Line still being written: read it again on the next refresh.
            if n == 0 || line.last() != Some(&b'\n') {
                break;
            }
            offset += n as u64;
            on_line(path, &line);
        }
        self.offsets.insert(path.to_owned(), offset);
        Ok(())
    }
}

pub fn first_day(now: DateTime<Local>) -> NaiveDate {
    let today = now.date_naive();
    today.checked_sub_days(Days::new(6)).unwrap_or(today)
}

fn list(dir: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    let entries = match fs::read_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        other => other?,
    };
    for entry in entries {
        let entry = entry?;
        let kind = entry.file_type()?;
        let path = entry.path();
        if kind.is_dir() {
            list(&path, out)?;
        } else if kind.is_file() && path.extension().is_some_and(|e| e == "jsonl") {
            out.push(path);
        }
    }
    Ok(())
}
