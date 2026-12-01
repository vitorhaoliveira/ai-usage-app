use ai_usage_core::group::{GroupApi, Method, Response};
use std::time::Duration;
use ureq::http;

const MAX_RESPONSE: u64 = 1 << 18;

/// Set at build time. The run-time override only exists in debug builds.
pub fn server() -> Option<String> {
    let built_in = option_env!("AI_USAGE_SERVER").map(str::to_string);
    let url = if cfg!(debug_assertions) {
        std::env::var("AI_USAGE_SERVER").ok().or(built_in)
    } else {
        built_in
    };
    url.map(|u| u.trim_end_matches('/').to_string())
        .filter(|u| u.starts_with("https://") || (cfg!(debug_assertions) && is_local(u)))
}

fn is_local(url: &str) -> bool {
    url.starts_with("http://127.0.0.1:")
}

pub struct HttpApi {
    base: String,
    agent: ureq::Agent,
}

impl HttpApi {
    pub fn new(base: String) -> Self {
        let agent = ureq::Agent::config_builder()
            .https_only(!is_local(&base))
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(15)))
            .build()
            .into();
        Self { base, agent }
    }
}

impl GroupApi for HttpApi {
    fn call(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        body: Option<&[u8]>,
    ) -> Result<Response, String> {
        let method = match method {
            Method::Post => http::Method::POST,
            Method::Put => http::Method::PUT,
            Method::Delete => http::Method::DELETE,
        };
        let mut request = http::Request::builder()
            .method(method)
            .uri(format!("{}{path}", self.base));
        if let Some(t) = token {
            request = request.header("Authorization", format!("Bearer {t}"));
        }
        let offline = || "Could not reach the group server".to_string();
        let result = match body {
            Some(b) => {
                let request = request
                    .header("Content-Type", "application/json")
                    .body(b)
                    .map_err(|_| offline())?;
                self.agent.run(request)
            }
            None => self.agent.run(request.body(()).map_err(|_| offline())?),
        };
        let mut response = result.map_err(|_| offline())?;
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .with_config()
            .limit(MAX_RESPONSE)
            .read_to_vec()
            .map_err(|_| offline())?;
        Ok(Response { status, body })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ai_usage_core::{Snapshot, group::GroupService};

    /// Needs `pnpm --filter ai-usage-server dev` running, or `AI_USAGE_LIVE_SERVER`.
    #[test]
    #[ignore = "needs the local group server"]
    fn live_group() {
        let dir = tempfile::tempdir().unwrap();
        let base = std::env::var("AI_USAGE_LIVE_SERVER")
            .unwrap_or_else(|_| "http://127.0.0.1:8787".to_string());
        let open = |name: &str| {
            let api = Box::new(HttpApi::new(base.clone()));
            GroupService::new(Some(base.clone()), api, dir.path().join(name))
        };
        let (ana, bob) = (open("ana.json"), open("bob.json"));
        let snapshot = Snapshot {
            generated_at: chrono::Utc::now().timestamp(),
            providers: vec![],
        };
        let now = snapshot.generated_at;
        ana.create("Ana").unwrap();
        let code = ana.view(now).code.unwrap();
        assert!(
            bob.join("AAAAAAAAAAAA", "Bob")
                .unwrap_err()
                .contains("No group")
        );
        assert!(bob.join(&code, "ana").unwrap_err().contains("already uses"));
        bob.join(&code.to_lowercase(), "Bob").unwrap();
        assert!(ana.begin_sync(now));
        ana.sync(&snapshot);
        let view = ana.view(now);
        assert_eq!(
            (view.members.len(), view.is_owner, view.issue),
            (2, true, None)
        );
        let bob_id = view.members.iter().find(|m| !m.is_me).unwrap().id.clone();
        ana.remove(&bob_id).unwrap();
        bob.begin_sync(now);
        bob.sync(&snapshot);
        assert!(!bob.view(now).joined);
        ana.sync(&snapshot);
        assert_ne!(ana.view(now).code.unwrap(), code);
        ana.leave().unwrap();
    }
}
