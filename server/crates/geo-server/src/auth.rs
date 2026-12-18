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
    /// HMAC key for signed tile URLs; `None` turns `?sig=` off.
    signing: Option<Vec<u8>>,
}

/// Set when a request was authenticated by a signed tile URL instead of a token.
#[derive(Clone, Debug)]
pub struct Signed {
    pub exp: u64,
    pub sig: String,
}

/// The dataset id a tile path addresses: `/v1/tiles/{id}.json` or `/v1/tiles/{id}/z/x/y`.
/// Only these paths accept a signature.
pub fn tile_path_id(path: &str) -> Option<&str> {
    let rest = path.strip_prefix("/v1/tiles/")?;
    let first = rest.split('/').next()?;
    let id = if rest.contains('/') {
        first
    } else {
        first.strip_suffix(".json")?
    };
    (!id.is_empty()).then_some(id)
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
            signing: None,
        }
    }

    pub fn with_signing(mut self, secret: &[u8]) -> Self {
        self.signing = Some(secret.to_vec());
        self
    }

    /// Check `?exp=&host=&sig=` for a tile path. The host must be a configured one; what that
    /// host may read is still checked by the route.
    fn verify_signed(&self, path: &str, query: Option<&str>) -> Option<(String, Signed)> {
        let secret = self.signing.as_ref()?;
        let id = tile_path_id(path)?;
        let q: std::collections::HashMap<String, String> =
            axum::extract::Query::try_from_uri(&format!("/?{}", query?).parse().ok()?)
                .ok()?
                .0;
        let (exp, host, sig) = (q.get("exp")?, q.get("host")?, q.get("sig")?);
        let exp: u64 = exp.parse().ok()?;
        if !self.entries.iter().any(|(h, _)| h == host) {
            return None;
        }
        crate::sign::verify(secret, id, exp, host, sig, crate::sign::now()).then(|| {
            (
                host.clone(),
                Signed {
                    exp,
                    sig: sig.clone(),
                },
            )
        })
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
    // A bearer header decides alone; a signature is only tried when there is none.
    let host = match bearer(&req) {
        Some(t) => auth.authenticate(t).map(str::to_string),
        None if req.headers().contains_key(header::AUTHORIZATION) => None,
        None => auth
            .verify_signed(req.uri().path(), req.uri().query())
            .map(|(h, signed)| {
                req.extensions_mut().insert(signed);
                h
            }),
    };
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
