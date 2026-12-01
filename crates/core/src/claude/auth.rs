//! Reads `claude auth status`, which says how someone signed in without exposing credentials.

use crate::remote::Quota;
use serde::Deserialize;

/// Shown as is, and recognized to tell that the sign-in is what is missing.
pub const SIGN_IN: &str = "Claude Code is signed out in the terminal";

pub fn parse(json: &[u8]) -> Result<Quota, String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Status {
        logged_in: bool,
        auth_method: Option<String>,
    }
    let s: Status = serde_json::from_slice(json)
        .map_err(|_| "Claude Code answered in an unexpected format".to_string())?;
    if !s.logged_in {
        return Err(SIGN_IN.into());
    }
    let subscription = s.auth_method.is_none_or(|m| m == "claude.ai");
    let notes = if subscription {
        vec![]
    } else {
        vec!["Claude Code is not using a Claude subscription, so there are no limits.".into()]
    };
    Ok(Quota {
        limits: vec![],
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_signed_out_from_signed_in() {
        // The exact fields Claude Code 2.1.332 prints when signed out.
        let out = br#"{"loggedIn":false,"authMethod":"none","apiProvider":"firstParty"}"#;
        assert_eq!(parse(out).unwrap_err(), SIGN_IN);
        let on =
            |m| parse(format!(r#"{{"loggedIn":true,"authMethod":"{m}"}}"#).as_bytes()).unwrap();
        assert!(on("claude.ai").notes.is_empty());
        assert_eq!(on("api_key").notes.len(), 1);
        assert!(parse(b"garbage").is_err());
    }
}
