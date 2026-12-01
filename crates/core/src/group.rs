//! Optional group of friends. Shares only nickname, service, percentage and reset time.

use crate::{domain::Snapshot, error::Error, fsutil};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::PathBuf,
    sync::{Mutex, MutexGuard},
};
use ts_rs::TS;

const SYNC_SECS: i64 = 600;
const MAX_BACKOFF_SECS: i64 = 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Post,
    Put,
    Delete,
}

pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
}

/// Sends one request. Returns an error only when no answer was received.
pub trait GroupApi: Send + Sync {
    fn call(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        body: Option<&[u8]>,
    ) -> Result<Response, String>;
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Membership {
    server: String,
    member_id: String,
    token: String,
    code: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../../src/api/generated/")]
pub struct SharedWindow {
    pub id: String,
    pub used_percent: f64,
    #[ts(type = "number")]
    pub resets_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../src/api/generated/")]
pub struct SharedService {
    pub service: String,
    pub windows: Vec<SharedWindow>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Board {
    code: String,
    owner_id: String,
    members: Vec<BoardMember>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BoardMember {
    id: String,
    nickname: String,
    updated_at: Option<i64>,
    services: Vec<SharedService>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../../src/api/generated/")]
pub struct GroupView {
    /// False when this build has no group server.
    pub available: bool,
    pub joined: bool,
    pub code: Option<String>,
    pub is_owner: bool,
    /// Ranked by the limit closest to running out; members without recent data come last.
    pub members: Vec<RankedMember>,
    pub issue: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../../src/api/generated/")]
pub struct RankedMember {
    pub id: String,
    pub nickname: String,
    pub is_me: bool,
    pub peak: Option<f64>,
    pub service: Option<String>,
    #[ts(type = "number | null")]
    pub resets_at: Option<i64>,
}

#[derive(Default)]
struct State {
    membership: Option<Membership>,
    board: Option<Board>,
    issue: Option<String>,
    failures: u32,
    next_at: i64,
    syncing: bool,
}

pub struct GroupService {
    server: Option<String>,
    api: Box<dyn GroupApi>,
    path: PathBuf,
    state: Mutex<State>,
    /// Serializes create, join and leave.
    changing: Mutex<()>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl GroupService {
    pub fn new(server: Option<String>, api: Box<dyn GroupApi>, path: PathBuf) -> Self {
        let mut state = State::default();
        match fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<Membership>(&bytes) {
                // A token must never reach a server other than the one that issued it.
                Ok(m) if Some(&m.server) == server.as_ref() => state.membership = Some(m),
                Ok(_) => {}
                Err(_) => state.issue = Some("The saved group could not be read".into()),
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => state.issue = Some(format!("The saved group could not be read: {e}")),
        }
        Self {
            server,
            api,
            path,
            state: Mutex::new(state),
            changing: Mutex::new(()),
        }
    }

    pub fn create(&self, nickname: &str) -> Result<(), String> {
        self.enter("/v1/groups", &serde_json::json!({ "nickname": nickname }))
    }

    pub fn join(&self, code: &str, nickname: &str) -> Result<(), String> {
        let body = serde_json::json!({ "code": code, "nickname": nickname });
        self.enter("/v1/members", &body)
    }

    fn enter(&self, path: &str, body: &serde_json::Value) -> Result<(), String> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Entered {
            member_id: String,
            token: String,
            code: String,
        }
        let _changing = lock(&self.changing);
        let server = self.server.clone().ok_or("Groups are not available")?;
        if lock(&self.state).membership.is_some() {
            return Err("Leave your current group first".into());
        }
        let body = body.to_string();
        let r = self
            .api
            .call(Method::Post, path, None, Some(body.as_bytes()))?;
        if r.status != 201 {
            return Err(message(&r));
        }
        let e: Entered = serde_json::from_slice(&r.body).map_err(|_| unexpected())?;
        let membership = Membership {
            server,
            member_id: e.member_id,
            token: e.token,
            code: e.code,
        };
        if let Err(error) = self.save(&membership) {
            // Without the token on disk the member could never leave, so undo it.
            let token = Some(membership.token.as_str());
            let _ = self.api.call(Method::Delete, "/v1/members/me", token, None);
            return Err(error.to_string());
        }
        *lock(&self.state) = State {
            membership: Some(membership),
            ..State::default()
        };
        Ok(())
    }

    fn save(&self, m: &Membership) -> Result<(), Error> {
        let bytes = serde_json::to_vec(m).map_err(|source| Error::Json {
            path: self.path.clone(),
            source,
        })?;
        // New files are created readable only by the user.
        Ok(fsutil::write_atomic(&self.path, &bytes)?)
    }

    fn forget(&self, issue: Option<String>) {
        let mut state = State {
            issue,
            ..State::default()
        };
        if let Err(e) = fs::remove_file(&self.path)
            && e.kind() != io::ErrorKind::NotFound
        {
            state.issue = Some(format!("Could not delete the saved group: {e}"));
        }
        *lock(&self.state) = state;
    }

    pub fn leave(&self) -> Result<(), String> {
        let _changing = lock(&self.changing);
        let Some(m) = lock(&self.state).membership.clone() else {
            return Ok(());
        };
        let r = self
            .api
            .call(Method::Delete, "/v1/members/me", Some(&m.token), None)?;
        if r.status != 204 && !not_member(&r) {
            return Err(message(&r));
        }
        self.forget(None);
        Ok(())
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        let safe = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
        if id.is_empty() || id == "me" || !id.bytes().all(safe) {
            return Err("Unknown member".into());
        }
        let Some(m) = lock(&self.state).membership.clone() else {
            return Err("You are not in a group".into());
        };
        let path = format!("/v1/members/{id}");
        let r = self.api.call(Method::Delete, &path, Some(&m.token), None)?;
        if r.status != 204 {
            return Err(message(&r));
        }
        lock(&self.state).next_at = 0;
        Ok(())
    }

    /// Whether a sync should start now. The caller must then call `sync`.
    pub fn begin_sync(&self, now: i64) -> bool {
        let mut s = lock(&self.state);
        let due = s.membership.is_some() && !s.syncing && now >= s.next_at;
        s.syncing |= due;
        due
    }

    pub fn sync(&self, snapshot: &Snapshot) {
        let now = snapshot.generated_at;
        let Some(m) = lock(&self.state).membership.clone() else {
            lock(&self.state).syncing = false;
            return;
        };
        let body = serde_json::json!({ "services": shared(snapshot) }).to_string();
        let result = self.api.call(
            Method::Put,
            "/v1/usage",
            Some(&m.token),
            Some(body.as_bytes()),
        );
        let mut s = lock(&self.state);
        // The user may have left or changed groups while the request was in flight.
        if s.membership
            .as_ref()
            .is_none_or(|current| current.token != m.token)
        {
            return;
        }
        s.syncing = false;
        let board = match result {
            Ok(r) if not_member(&r) => {
                drop(s);
                self.forget(Some("You are no longer in this group".into()));
                return;
            }
            Ok(r) if r.status == 200 => {
                serde_json::from_slice::<Board>(&r.body).map_err(|_| unexpected())
            }
            Ok(r) => Err(message(&r)),
            Err(e) => Err(e),
        };
        match board {
            Ok(board) => {
                s.board = Some(board);
                s.issue = None;
                s.failures = 0;
                s.next_at = now + SYNC_SECS;
            }
            Err(e) => {
                let delay = SYNC_SECS << s.failures.min(4);
                s.next_at = now + delay.min(MAX_BACKOFF_SECS);
                s.failures += 1;
                s.issue = Some(e);
            }
        }
    }

    pub fn view(&self, now: i64) -> GroupView {
        let s = lock(&self.state);
        let me = s.membership.as_ref();
        let board = s.board.as_ref();
        let my_id = me.map(|m| m.member_id.as_str());
        GroupView {
            available: self.server.is_some(),
            joined: me.is_some(),
            code: board
                .map(|b| b.code.clone())
                .or_else(|| me.map(|m| m.code.clone())),
            is_owner: board.is_some_and(|b| Some(b.owner_id.as_str()) == my_id),
            members: board.map(|b| rank(b, my_id, now)).unwrap_or_default(),
            issue: s.issue.clone(),
        }
    }
}

/// The only place that decides what leaves this computer.
fn shared(snapshot: &Snapshot) -> Vec<SharedService> {
    snapshot
        .providers
        .iter()
        .filter(|p| !p.limits.is_empty())
        .map(|p| SharedService {
            service: p.id.clone(),
            windows: p
                .limits
                .iter()
                .take(6)
                .map(|l| SharedWindow {
                    id: l.id.clone(),
                    used_percent: l.used_percent.clamp(0.0, 1000.0),
                    resets_at: l.resets_at,
                })
                .collect(),
        })
        .collect()
}

fn rank(board: &Board, my_id: Option<&str>, now: i64) -> Vec<RankedMember> {
    const STALE_SECS: i64 = 86_400;
    let mut members: Vec<_> = board
        .members
        .iter()
        .map(|m| {
            let recent = m.updated_at.is_some_and(|t| now - t < STALE_SECS);
            let peak = m
                .services
                .iter()
                .filter(|_| recent)
                .flat_map(|s| s.windows.iter().map(move |w| (s, w)))
                .filter(|(_, w)| w.resets_at > now)
                .max_by(|a, b| a.1.used_percent.total_cmp(&b.1.used_percent));
            RankedMember {
                id: m.id.clone(),
                nickname: m.nickname.clone(),
                is_me: Some(m.id.as_str()) == my_id,
                peak: peak.map(|(_, w)| w.used_percent),
                service: peak.map(|(s, _)| s.service.clone()),
                resets_at: peak.map(|(_, w)| w.resets_at),
            }
        })
        .collect();
    let key = |m: &RankedMember| m.peak.unwrap_or(-1.0);
    members.sort_by(|a, b| {
        key(b)
            .total_cmp(&key(a))
            .then_with(|| a.nickname.cmp(&b.nickname))
    });
    members
}

fn error_code(r: &Response) -> Option<String> {
    #[derive(Deserialize)]
    struct Failure {
        error: String,
    }
    serde_json::from_slice::<Failure>(&r.body)
        .ok()
        .map(|f| f.error)
}

/// A proxy or outage may also answer 401, so the body has to say it too.
fn not_member(r: &Response) -> bool {
    r.status == 401 && error_code(r).as_deref() == Some("not_member")
}

fn message(r: &Response) -> String {
    match error_code(r).as_deref() {
        Some("bad_code") => "No group has this code. Ask for a new one".into(),
        Some("name_taken") => "Someone in the group already uses this name".into(),
        Some("full") => "This group is full".into(),
        Some("rate_limited") => "Too many attempts. Try again in an hour".into(),
        Some("invalid") => "Check the name and the code. Names have up to 24 letters".into(),
        Some("forbidden") => "Only the group owner can do this".into(),
        Some("not_found") => "This person already left".into(),
        Some("not_member") => "You are no longer in this group".into(),
        _ => format!("The group server answered with status {}", r.status),
    }
}

fn unexpected() -> String {
    "The group server returned an unexpected answer".into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{LimitWindow, LimitsSource, ProviderSnapshot, UsageSummary, UsageTotals};
    use std::sync::Arc;

    type Answer = Result<(u16, &'static str), String>;
    type Call = (Method, String, Option<String>, String);

    #[derive(Clone, Default)]
    struct Fake {
        answers: Arc<Mutex<Vec<Answer>>>,
        calls: Arc<Mutex<Vec<Call>>>,
    }

    impl GroupApi for Fake {
        fn call(
            &self,
            method: Method,
            path: &str,
            token: Option<&str>,
            body: Option<&[u8]>,
        ) -> Result<Response, String> {
            let body = String::from_utf8_lossy(body.unwrap_or_default()).into_owned();
            lock(&self.calls).push((method, path.into(), token.map(Into::into), body));
            let (status, body) = lock(&self.answers).remove(0)?;
            Ok(Response {
                status,
                body: body.into(),
            })
        }
    }

    const ENTERED: &str = r#"{"memberId":"me-1","token":"tok","code":"CODE"}"#;
    const BOARD: &str = r#"{"code":"NEW","ownerId":"me-1","members":[
        {"id":"me-1","nickname":"Ana","updatedAt":1000,"services":[{"service":"claude","windows":[{"id":"a","usedPercent":40,"resetsAt":5000}]}]},
        {"id":"b","nickname":"Bob","updatedAt":1000,"services":[{"service":"cursor","windows":[
            {"id":"a","usedPercent":99,"resetsAt":900},{"id":"b","usedPercent":80,"resetsAt":5000}]}]},
        {"id":"c","nickname":"Cid","updatedAt":null,"services":[]}]}"#;

    struct Rig {
        dir: tempfile::TempDir,
        api: Fake,
        service: GroupService,
    }

    fn open(dir: &tempfile::TempDir, api: &Fake, server: &str) -> GroupService {
        let path = dir.path().join("group.json");
        GroupService::new(Some(server.into()), Box::new(api.clone()), path)
    }

    fn rig(answers: Vec<Answer>) -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let api = Fake {
            answers: Arc::new(Mutex::new(answers)),
            ..Fake::default()
        };
        let service = open(&dir, &api, "https://s");
        Rig { dir, api, service }
    }

    fn snapshot(now: i64) -> Snapshot {
        Snapshot {
            generated_at: now,
            providers: vec![ProviderSnapshot {
                id: "claude".into(),
                name: "Claude".into(),
                limits: vec![LimitWindow::new(
                    "five-hour",
                    "5-hour session",
                    40.0,
                    5000,
                    100,
                )],
                limits_source: LimitsSource::Enabled,
                limits_observed_at: Some(1),
                usage: Some(UsageSummary {
                    today: UsageTotals {
                        tokens: 987_654,
                        ..Default::default()
                    },
                    ..Default::default()
                }),
                needs_sign_in: false,
                notes: vec!["private note".into()],
                issues: vec!["private issue".into()],
            }],
        }
    }

    #[test]
    fn nothing_is_sent_without_a_group() {
        let r = rig(vec![]);
        assert!(!r.service.begin_sync(1000));
        r.service.sync(&snapshot(1000));
        assert!(lock(&r.api.calls).is_empty());
    }

    #[test]
    fn sends_only_the_promised_fields() {
        let r = rig(vec![Ok((201, ENTERED)), Ok((200, BOARD))]);
        r.service.create("Ana").unwrap();
        assert!(r.service.begin_sync(1000));
        r.service.sync(&snapshot(1000));
        let (method, path, token, body) = lock(&r.api.calls)[1].clone();
        assert_eq!(
            (method, path.as_str(), token.as_deref()),
            (Method::Put, "/v1/usage", Some("tok"))
        );
        assert_eq!(
            body,
            r#"{"services":[{"service":"claude","windows":[{"id":"five-hour","usedPercent":40.0,"resetsAt":5000}]}]}"#
        );
    }

    #[test]
    fn ranks_by_live_peak_with_unknowns_last() {
        let r = rig(vec![Ok((201, ENTERED)), Ok((200, BOARD))]);
        r.service.create("Ana").unwrap();
        r.service.begin_sync(1000);
        r.service.sync(&snapshot(1000));
        let v = r.service.view(1000);
        let got: Vec<_> = v
            .members
            .iter()
            .map(|m| (m.nickname.as_str(), m.peak))
            .collect();
        assert_eq!(
            got,
            [("Bob", Some(80.0)), ("Ana", Some(40.0)), ("Cid", None)]
        );
        assert!(v.is_owner && v.members[1].is_me);
        assert_eq!(v.code.as_deref(), Some("NEW"));
        assert!(
            r.service
                .view(1000 + 86_400)
                .members
                .iter()
                .all(|m| m.peak.is_none())
        );
    }

    #[test]
    fn failure_keeps_the_board_and_backs_off() {
        let r = rig(vec![
            Ok((201, ENTERED)),
            Ok((200, BOARD)),
            Err("offline".into()),
        ]);
        r.service.create("Ana").unwrap();
        r.service.begin_sync(1000);
        r.service.sync(&snapshot(1000));
        assert!(!r.service.begin_sync(1599));
        assert!(r.service.begin_sync(1600));
        assert!(!r.service.begin_sync(1600));
        r.service.sync(&snapshot(1600));
        let v = r.service.view(1600);
        assert_eq!((v.members.len(), v.issue.as_deref()), (3, Some("offline")));
        assert!(!r.service.begin_sync(2199));
        assert!(r.service.begin_sync(2200));
    }

    #[test]
    fn removed_member_forgets_the_group_but_an_outage_does_not() {
        let gone = r#"{"error":"not_member"}"#;
        let r = rig(vec![
            Ok((201, ENTERED)),
            Ok((401, "<html>")),
            Ok((401, gone)),
        ]);
        r.service.create("Ana").unwrap();
        r.service.begin_sync(0);
        r.service.sync(&snapshot(0));
        assert!(r.service.view(0).joined);
        r.service.sync(&snapshot(9000));
        assert!(!r.service.view(0).joined);
        assert!(!r.dir.path().join("group.json").exists());
    }

    #[test]
    fn leave_keeps_membership_when_offline() {
        let r = rig(vec![
            Ok((201, ENTERED)),
            Err("offline".into()),
            Ok((204, "")),
        ]);
        r.service.create("Ana").unwrap();
        assert!(r.service.leave().is_err());
        assert!(r.service.view(0).joined);
        r.service.leave().unwrap();
        assert!(!r.service.view(0).joined);
    }

    #[test]
    fn membership_survives_restart_only_on_the_same_server() {
        let r = rig(vec![Ok((201, ENTERED))]);
        r.service.join("CODE", "Ana").unwrap();
        assert!(open(&r.dir, &r.api, "https://s").view(0).joined);
        assert!(!open(&r.dir, &r.api, "https://other").view(0).joined);
    }

    #[cfg(unix)]
    #[test]
    fn token_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let r = rig(vec![Ok((201, ENTERED))]);
        r.service.create("Ana").unwrap();
        let meta = fs::metadata(r.dir.path().join("group.json")).unwrap();
        assert_eq!(meta.permissions().mode() & 0o077, 0);
    }

    #[test]
    fn explains_errors_and_validates_ids() {
        let r = rig(vec![Ok((404, r#"{"error":"bad_code"}"#)), Ok((500, ""))]);
        assert!(r.service.join("X", "Ana").unwrap_err().contains("No group"));
        assert!(r.service.create("Ana").unwrap_err().contains("500"));
        assert!(r.service.remove("../groups").is_err());
    }
}
