//! Bearer-token auth for every `/v1/*` route.

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{HeaderValue, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::config::TokenEntry;
use crate::error::ApiError;

/// The host a request authenticated as; inserted as a request extension.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Host(pub String);

/// Holds a fixed-size digest per token, so comparisons never depend on token length.
pub struct Authenticator {
    entries: Vec<(String, [u8; 32])>,
}

impl std::fmt::Debug for Authenticator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let hosts: Vec<&str> = self.entries.iter().map(|(h, _)| h.as_str()).collect();
        f.debug_struct("Authenticator")
            .field("hosts", &hosts)
            .finish()
    }
}

fn digest(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

impl Authenticator {
    pub fn new(tokens: &[TokenEntry]) -> Self {
        Self {
            entries: tokens
                .iter()
                .map(|t| (t.host.clone(), digest(&t.token)))
                .collect(),
        }
    }

    /// Returns the host whose token matches. Every token is always compared.
    pub fn authenticate(&self, presented: &str) -> Option<&str> {
        let presented = digest(presented);
        let mut matched: Option<&str> = None;
        let mut hit = subtle::Choice::from(0);
        for (host, expected) in &self.entries {
            let eq = presented.ct_eq(expected);
            hit |= eq;
            if bool::from(eq) {
                matched = Some(host.as_str());
            }
        }
        if bool::from(hit) { matched } else { None }
    }
}

/// `/v1` and `/mcp` need a host token. `/mcpx` is not `/mcp`, so it stays an unknown path.
pub fn is_protected(path: &str) -> bool {
    path == "/v1" || path.starts_with("/v1/") || path == "/mcp" || path.starts_with("/mcp/")
}

fn bearer(req: &Request) -> Option<&str> {
    let value = req.headers().get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    let token = token.trim();
    (scheme.eq_ignore_ascii_case("bearer") && !token.is_empty()).then_some(token)
}

/// Runs before routing, so unknown `/v1/*` paths answer 401 without a token.
pub async fn require_token(
    State(auth): State<Arc<Authenticator>>,
    mut req: Request,
    next: Next,
) -> Response {
    if !is_protected(req.uri().path()) {
        return next.run(req).await;
    }
    let host = bearer(&req)
        .and_then(|t| auth.authenticate(t))
        .map(str::to_string);
    match host {
        Some(host) => {
            tracing::Span::current().record("host", host.as_str());
            req.extensions_mut().insert(Host(host));
            next.run(req).await
        }
        None => {
            let mut res = ApiError::unauthorized().into_response();
            res.headers_mut()
                .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
            res
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(host: &str, token: &str) -> TokenEntry {
        TokenEntry {
            host: host.into(),
            token: token.into(),
        }
    }

    #[test]
    fn every_position_matches_and_others_do_not() {
        let tokens = [
            entry("a", "tok-a"),
            entry("b", "tok-b"),
            entry("c", "tok-c"),
        ];
        let auth = Authenticator::new(&tokens);
        assert_eq!(auth.authenticate("tok-a"), Some("a"));
        assert_eq!(auth.authenticate("tok-b"), Some("b"));
        assert_eq!(auth.authenticate("tok-c"), Some("c"));
        assert_eq!(auth.authenticate("tok-"), None);
        assert_eq!(auth.authenticate(""), None);
        assert_eq!(auth.authenticate("tok-a-and-more"), None);
    }

    #[test]
    fn mcp_is_protected_and_mcpx_is_not() {
        assert!(is_protected("/mcp"));
        assert!(is_protected("/mcp/x"));
        assert!(!is_protected("/mcpx"));
        assert!(!is_protected("/mcp-other"));
        assert!(is_protected("/v1/datasets"));
        assert!(!is_protected("/health"));
    }

    #[test]
    fn tokens_never_appear_in_debug() {
        let tokens = [entry("a", "super-secret-token")];
        let auth = Authenticator::new(&tokens);
        assert!(!format!("{auth:?}").contains("super-secret-token"));
        assert!(!format!("{:?}", tokens[0]).contains("super-secret-token"));
    }
}
