//! The URL guard for registration by URL. It runs before any network call.
//!
//! A URL is accepted only when it uses `s3://` or `https://`, has no userinfo, query, fragment
//! or dot segments, and starts with an entry of `GEO_ALLOWED_SOURCE_PREFIXES`. Prefixes end in
//! `/`, so a match is always at a segment boundary and the host (or bucket) is exact.

use crate::error::ApiError;

fn refuse(message: impl Into<String>) -> ApiError {
    ApiError::unprocessable("source_not_allowed", message)
}

/// Returns the normalised URL (scheme and host lower-cased) or the 422 to answer with.
pub fn check(raw: &str, prefixes: &[String]) -> Result<String, ApiError> {
    let raw = raw.trim();
    let (scheme, rest) = if let Some(r) = raw.strip_prefix("s3://") {
        ("s3", r)
    } else if let Some(r) = raw.strip_prefix("https://") {
        ("https", r)
    } else {
        return Err(refuse(
            "Only s3:// and https:// URLs can be registered (http:// is refused).",
        ));
    };
    if raw.contains('?') || raw.contains('#') {
        return Err(refuse("The URL may not contain a query or a fragment."));
    }
    let (authority, path) = rest
        .split_once('/')
        .ok_or_else(|| refuse("The URL must name an object under a host or bucket."))?;
    if authority.is_empty() {
        return Err(refuse("The URL has no host or bucket."));
    }
    if authority.contains('@') {
        return Err(refuse("The URL may not contain userinfo."));
    }
    if path.is_empty() {
        return Err(refuse("The URL must name an object."));
    }
    for seg in path.split('/') {
        let lower = seg.to_ascii_lowercase();
        if seg.is_empty() || seg == "." || seg == ".." || lower.contains("%2e") {
            return Err(refuse(
                "The URL may not contain empty or dot path segments.",
            ));
        }
    }
    let authority = if scheme == "https" {
        authority.to_ascii_lowercase()
    } else {
        authority.to_string()
    };
    let normalised = format!("{scheme}://{authority}/{path}");
    let allowed = prefixes.iter().any(|p| normalised.starts_with(p.as_str()));
    if !allowed {
        return Err(refuse(
            "The URL is outside the source prefixes this server allows (GEO_ALLOWED_SOURCE_PREFIXES).",
        ));
    }
    Ok(normalised)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prefixes() -> Vec<String> {
        vec![
            "s3://openui-geo/tests/".into(),
            "https://data.example.com/levdex/".into(),
        ]
    }

    fn code(raw: &str) -> String {
        match check(raw, &prefixes()) {
            Ok(_) => "ok".into(),
            Err(e) => e.code.into(),
        }
    }

    #[test]
    fn inside_an_allowed_prefix_is_accepted() {
        assert_eq!(
            check("s3://openui-geo/tests/a.geoparquet", &prefixes()).unwrap(),
            "s3://openui-geo/tests/a.geoparquet"
        );
        assert_eq!(
            check("https://Data.Example.com/levdex/x.pmtiles", &prefixes()).unwrap(),
            "https://data.example.com/levdex/x.pmtiles"
        );
    }

    #[test]
    fn host_must_match_exactly() {
        assert_eq!(
            code("https://data.example.com.evil.net/levdex/x.pmtiles"),
            "source_not_allowed"
        );
        assert_eq!(
            code("https://data.example.com@evil.net/levdex/x.pmtiles"),
            "source_not_allowed"
        );
    }

    #[test]
    fn path_must_match_at_a_segment_boundary() {
        assert_eq!(
            code("https://data.example.com/levdexx/x.pmtiles"),
            "source_not_allowed"
        );
        assert_eq!(
            code("https://data.example.com/levdex"),
            "source_not_allowed"
        );
    }

    #[test]
    fn userinfo_is_refused() {
        assert_eq!(
            code("https://u:p@data.example.com/levdex/x.pmtiles"),
            "source_not_allowed"
        );
    }

    #[test]
    fn dot_segments_are_refused() {
        assert_eq!(
            code("https://data.example.com/levdex/../x.pmtiles"),
            "source_not_allowed"
        );
        assert_eq!(
            code("https://data.example.com/levdex/%2e%2e/x.pmtiles"),
            "source_not_allowed"
        );
    }

    #[test]
    fn http_is_refused() {
        assert_eq!(
            code("http://data.example.com/levdex/x.pmtiles"),
            "source_not_allowed"
        );
    }

    #[test]
    fn query_and_fragment_are_refused() {
        assert_eq!(
            code("https://data.example.com/levdex/x.pmtiles?sig=1"),
            "source_not_allowed"
        );
        assert_eq!(
            code("https://data.example.com/levdex/x.pmtiles#f"),
            "source_not_allowed"
        );
    }

    #[test]
    fn outside_every_prefix_is_refused() {
        assert_eq!(
            code("https://elsewhere.example.org/x.pmtiles"),
            "source_not_allowed"
        );
        assert_eq!(
            code("s3://other-bucket/tests/a.geoparquet"),
            "source_not_allowed"
        );
    }
}
