use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("read or write failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("{path} does not contain valid JSON: {source}")]
    Json {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error("Claude Code already has a status line configured; it was not changed")]
    StatusLineConflict,
    #[error("move AI Usage to the Applications folder and open it from there first")]
    TemporaryLocation,
    #[error("{0} does not contain a JSON object")]
    NotAnObject(PathBuf),
}

pub type Result<T> = std::result::Result<T, Error>;
