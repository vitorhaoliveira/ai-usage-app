//! Adapters that reach outside the app. Only used after the user connects a service.

use ai_usage_core::{
    claude::auth,
    codex, copilot, cursor,
    remote::{Quota, QuotaSource},
};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(20);
const MAX_RESPONSE: u64 = 1 << 20;

/// Delegates authentication to the GitHub CLI, so the app never handles a token.
pub struct CopilotSource;

/// Apps opened from Finder or a desktop launcher do not inherit the shell's PATH.
fn find_tool(name: &str) -> Option<PathBuf> {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    dirs.extend(
        [
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/home/linuxbrew/.linuxbrew/bin",
            "/snap/bin",
            r"C:\Program Files\GitHub CLI",
        ]
        .map(Into::into),
    );
    if let Some(home) = dirs::home_dir() {
        dirs.extend(
            [".local/bin", ".claude/local", ".cargo/bin", ".codex/bin"].map(|d| home.join(d)),
        );
    }
    dirs.into_iter()
        .filter(|d| d.is_absolute())
        .map(|d| d.join(&file))
        .find(|p| p.is_file())
}

/// Asks Claude Code whether it is signed in. No credentials are involved.
pub struct ClaudeAuthSource;

impl QuotaSource for ClaudeAuthSource {
    fn available(&self) -> bool {
        false
    }

    fn fetch(&self) -> Result<Quota, String> {
        let mut cmd = Command::new(find_tool("claude").ok_or("Claude Code not found")?);
        cmd.args(["auth", "status", "--json"]);
        // Being signed out also makes it exit with an error, so only the answer matters.
        auth::parse(&run(cmd, TIMEOUT)?.1)
    }
}

impl QuotaSource for CopilotSource {
    fn available(&self) -> bool {
        find_tool("gh").is_some()
    }

    fn fetch(&self) -> Result<Quota, String> {
        let gh =
            find_tool("gh").ok_or("GitHub CLI not found. Install it and run `gh auth login`")?;
        let mut cmd = Command::new(gh);
        cmd.args(["api", "--hostname", "github.com", "copilot_internal/user"])
            .env("GH_PROMPT_DISABLED", "1");
        match run(cmd, TIMEOUT)? {
            (true, json) => copilot::parse(&json),
            (false, _) => Err(
                "GitHub did not return usage. Check `gh auth status` and your connection".into(),
            ),
        }
    }
}

/// Whether it succeeded and what it printed. Its stderr is dropped on purpose.
fn run(mut cmd: Command, timeout: Duration) -> Result<(bool, Vec<u8>), String> {
    hide_console(&mut cmd);
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Could not start the command: {e}"))?;
    let stdout = child.stdout.take();
    let reader = thread::spawn(move || {
        let mut out = Vec::new();
        if let Some(s) = stdout {
            let _ = s.take(MAX_RESPONSE).read_to_end(&mut out);
        }
        out
    });
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => {
                let out = reader.join().unwrap_or_default();
                return Ok((status.success(), out));
            }
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("The command took too long to answer".into());
            }
            None => thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// Asks the Codex installed on this computer, which handles its own sign-in.
pub struct CodexSource;

const CODEX: &str = if cfg!(windows) { "codex.exe" } else { "codex" };
const CODEX_MISSING: &str = "Codex not found. Install its CLI or its VS Code extension";

/// The CLI first, then the copy that comes inside editor extensions, newest first.
fn find_codex() -> Option<PathBuf> {
    let home = dirs::home_dir()?;
    find_tool("codex").or_else(|| {
        [".vscode", ".cursor", ".windsurf"]
            .into_iter()
            .flat_map(|editor| codex_in_extensions(&home.join(editor).join("extensions")))
            .max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
    })
}

fn codex_in_extensions(extensions: &Path) -> Vec<PathBuf> {
    let children = |dir: PathBuf| {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
    };
    children(extensions.to_owned())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("openai.chatgpt-"))
        })
        .flat_map(|ext| children(ext.join("bin")))
        .map(|platform| platform.join(CODEX))
        .filter(|p| p.is_file())
        .collect()
}

fn codex_command() -> Result<Command, String> {
    let mut cmd = Command::new(find_codex().ok_or(CODEX_MISSING)?);
    hide_console(&mut cmd);
    cmd.stderr(Stdio::null());
    Ok(cmd)
}

impl QuotaSource for CodexSource {
    fn available(&self) -> bool {
        find_codex().is_some()
    }

    fn fetch(&self) -> Result<Quota, String> {
        let mut cmd = codex_command()?;
        cmd.arg("app-server");
        codex::parse_rate_limits(&ask_codex(cmd, TIMEOUT)?)
    }
}

/// Speaks just enough of the app-server protocol to read the limits.
fn ask_codex(mut cmd: Command, timeout: Duration) -> Result<Vec<u8>, String> {
    const REQUESTS: &str = concat!(
        r#"{"id":1,"method":"initialize","params":{"clientInfo":{"name":"ai_usage","title":"AI Usage","version":""#,
        env!("CARGO_PKG_VERSION"),
        r#""}}}"#,
        "\n",
        r#"{"method":"initialized"}"#,
        "\n",
        r#"{"id":2,"method":"account/rateLimits/read"}"#,
        "\n"
    );
    let failed = || "Codex did not answer".to_string();
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| "Could not start Codex".to_string())?;
    let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let Some(out) = stdout else { return };
        for line in BufReader::new(out.take(MAX_RESPONSE))
            .lines()
            .map_while(Result::ok)
        {
            let id = serde_json::from_str::<serde_json::Value>(&line)
                .ok()
                .and_then(|v| v.get("id")?.as_u64());
            if id == Some(2) {
                let _ = tx.send(line.into_bytes());
                return;
            }
        }
    });
    let answer = match stdin {
        // Closing stdin ends the server, so it stays open until the answer arrives.
        Some(mut stdin) => stdin
            .write_all(REQUESTS.as_bytes())
            .map_err(|_| failed())
            .and_then(|()| rx.recv_timeout(timeout).map_err(|_| failed())),
        None => Err(failed()),
    };
    let _ = child.kill();
    let _ = child.wait();
    answer
}

/// Runs Codex's own sign-in, which opens the browser, and waits for it to finish.
/// Stops early when `cancelled`, so a closed browser tab never blocks another attempt.
pub fn codex_sign_in(cancelled: impl Fn() -> bool) -> Result<(), String> {
    const PATIENCE: Duration = Duration::from_secs(300);
    let mut cmd = codex_command()?;
    let mut child = cmd
        .arg("login")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .map_err(|_| "Could not start Codex".to_string())?;
    let deadline = Instant::now() + PATIENCE;
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) if status.success() => return Ok(()),
            Some(_) => return Err("The Codex sign-in did not finish".into()),
            None if cancelled() || Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("The Codex sign-in took too long. Try again".into());
            }
            None => thread::sleep(Duration::from_millis(200)),
        }
    }
}

fn hide_console(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

pub struct CursorSource {
    db: PathBuf,
}

impl CursorSource {
    pub fn new(db: PathBuf) -> Self {
        Self { db }
    }
}

impl QuotaSource for CursorSource {
    fn available(&self) -> bool {
        self.db.is_file()
    }

    fn fetch(&self) -> Result<Quota, String> {
        let stored =
            read_session(&self.db)?.ok_or("You are not signed in to Cursor on this computer")?;
        let cookie = cursor::session_cookie(&stored, chrono::Utc::now().timestamp())?;
        // No redirects: the session must not reach any other host.
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .https_only(true)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .timeout_global(Some(TIMEOUT))
            .build()
            .into();
        let mut response = agent
            .get("https://cursor.com/api/usage-summary")
            .header("Cookie", &cookie)
            .header("Accept", "application/json")
            .call()
            .map_err(|_| "Could not reach cursor.com")?;
        match response.status().as_u16() {
            200 => {
                let body = response
                    .body_mut()
                    .with_config()
                    .limit(MAX_RESPONSE)
                    .read_to_vec()
                    .map_err(|_| "Could not read the answer from cursor.com")?;
                cursor::parse(&body)
            }
            300..=399 | 401 | 403 => {
                Err("Cursor rejected the session. Open Cursor and sign in again".into())
            }
            status => Err(format!("cursor.com answered with status {status}")),
        }
    }
}

fn read_session(db: &Path) -> Result<Option<String>, String> {
    use rusqlite::{Connection, OpenFlags, OptionalExtension, types::ValueRef};
    let query = |path: &str, flags| -> rusqlite::Result<Option<String>> {
        let conn = Connection::open_with_flags(path, flags)?;
        conn.busy_timeout(Duration::from_secs(2))?;
        conn.query_row(
            "SELECT value FROM ItemTable WHERE key = 'cursorAuth/accessToken'",
            [],
            |row| {
                Ok(match row.get_ref(0)? {
                    ValueRef::Text(b) | ValueRef::Blob(b) => {
                        String::from_utf8_lossy(b).into_owned()
                    }
                    _ => String::new(),
                })
            },
        )
        .optional()
        .map(|v| v.filter(|s| !s.is_empty()))
    };
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let path = db.to_string_lossy();
    // Even a read-only open creates WAL side files in Cursor's folder. Immutable mode never
    // writes, so use it unless there is pending WAL data to read.
    let wal = std::fs::metadata(format!("{path}-wal"));
    let result = if wal.is_ok_and(|m| m.len() > 0) {
        query(&path, flags)
    } else {
        let escaped = path
            .replace('%', "%25")
            .replace('?', "%3f")
            .replace('#', "%23")
            .replace('\\', "/");
        let slash = if escaped.starts_with('/') { "" } else { "/" };
        query(
            &format!("file:{slash}{escaped}?immutable=1"),
            flags | OpenFlags::SQLITE_OPEN_URI,
        )
    };
    result.map_err(|_| "Could not read Cursor's local data".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_session_without_touching_the_directory() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("state #1.vscdb");
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; CREATE TABLE ItemTable (key TEXT, value BLOB);
             INSERT INTO ItemTable VALUES ('cursorAuth/accessToken', 'abc');",
        )
        .unwrap();
        drop(conn);
        let before = std::fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(read_session(&db).unwrap().as_deref(), Some("abc"));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), before);
    }

    #[test]
    fn reads_pending_wal_data_while_cursor_runs() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("state.vscdb");
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; CREATE TABLE ItemTable (key TEXT, value BLOB);
             INSERT INTO ItemTable VALUES ('cursorAuth/accessToken', 'new');",
        )
        .unwrap();
        assert_eq!(read_session(&db).unwrap().as_deref(), Some("new"));
    }

    #[test]
    fn signed_out_and_missing_database() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("state.vscdb");
        assert!(read_session(&db).is_err());
        rusqlite::Connection::open(&db)
            .unwrap()
            .execute_batch("CREATE TABLE ItemTable (key TEXT, value BLOB);")
            .unwrap();
        assert_eq!(read_session(&db).unwrap(), None);
    }

    #[test]
    fn finds_the_codex_inside_extensions_only() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["openai.chatgpt-1.2-darwin", "evil.chatgpt-1.2"] {
            let bin = dir.path().join(name).join("bin/macos");
            std::fs::create_dir_all(&bin).unwrap();
            std::fs::write(bin.join(CODEX), "").unwrap();
        }
        let found = codex_in_extensions(dir.path());
        assert_eq!(found.len(), 1);
        assert!(found[0].to_string_lossy().contains("openai.chatgpt"));
    }

    #[cfg(unix)]
    fn script(text: &str) -> Command {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", text]);
        cmd
    }

    #[cfg(unix)]
    #[test]
    fn codex_answer_is_picked_among_notifications() {
        let cmd = script(
            r#"read a; echo '{"id":1,"result":{}}'; echo noise; echo '{"method":"x"}'; echo '{"id":2,"result":7}'; sleep 5"#,
        );
        let start = Instant::now();
        let answer = ask_codex(cmd, TIMEOUT).unwrap();
        assert_eq!(answer, br#"{"id":2,"result":7}"#);
        assert!(start.elapsed() < Duration::from_secs(4));
    }

    #[cfg(unix)]
    #[test]
    fn codex_silence_and_crash_are_errors() {
        assert!(ask_codex(script("sleep 5"), Duration::from_millis(200)).is_err());
        assert!(ask_codex(script("exit 1"), TIMEOUT).is_err());
    }

    /// `cargo test -p ai-usage live_claude_auth -- --ignored --nocapture`
    #[test]
    #[ignore = "needs Claude Code installed"]
    fn live_claude_auth() {
        println!("{:#?}", ClaudeAuthSource.fetch());
    }

    /// `cargo test -p ai-usage live_codex -- --ignored --nocapture`
    #[test]
    #[ignore = "needs Codex installed"]
    fn live_codex() {
        println!("{:?}\n{:#?}", find_codex(), CodexSource.fetch());
    }

    /// Uses the real sign-in: `cargo test -p ai-usage live -- --ignored --nocapture`
    #[test]
    #[ignore = "needs the network and a signed-in GitHub CLI"]
    fn live_copilot() {
        println!("{:#?}", CopilotSource.fetch().unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn command_failure_and_timeout() {
        assert!(!run(Command::new("false"), TIMEOUT).unwrap().0);
        let mut slow = Command::new("sleep");
        slow.arg("5");
        assert!(run(slow, Duration::from_millis(100)).is_err());
    }
}
