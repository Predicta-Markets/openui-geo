//! The URL guard for registration by URL. It runs before any network call.
//!
//! A URL is accepted only when it uses `s3://` or `https://`, has no userinfo, query, fragment
//! or dot segments, and starts with an entry of `GEO_ALLOWED_SOURCE_PREFIXES`. Prefixes end in
//! `/`, so a match is always at a segment boundary and the host (or bucket) is exact.
//!
//! The URL is parsed once with the same WHATWG parser reqwest uses, and every rule runs on the
//! parsed form. The parser must not change anything but the case of an https host: a URL it
//! would rewrite (a `\` read as `/`, a tab or newline dropped, a dot segment resolved) is refused,
//! so the URL that is checked is the URL that is fetched.

use reqwest::Url;

use crate::error::ApiError;

fn refuse(message: impl Into<String>) -> ApiError {
    ApiError::unprocessable("source_not_allowed", message)
}

/// True for characters a URL parser drops or rewrites: backslashes, whitespace and controls.
fn has_rewritten_chars(raw: &str) -> bool {
    raw.chars()
        .any(|c| c == '\\' || c.is_whitespace() || c.is_control())
}

/// True for a path segment that is empty, a dot segment, or hides a dot, slash or backslash
/// behind percent-encoding.
fn unsafe_segment(seg: &str) -> bool {
    let lower = seg.to_ascii_lowercase();
    seg.is_empty()
        || seg == "."
        || seg == ".."
        || ["%2e", "%2f", "%5c"].iter().any(|e| lower.contains(e))
}

/// Returns the normalised URL (scheme and host lower-cased) or the 422 to answer with.
pub fn check(raw: &str, prefixes: &[String]) -> Result<String, ApiError> {
    let raw = raw.trim();
    if has_rewritten_chars(raw) {
        return Err(refuse(
            "The URL may not contain backslashes, spaces or control characters.",
        ));
    }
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
    if path.split('/').any(unsafe_segment) {
        return Err(refuse(
            "The URL may not contain empty or dot path segments.",
        ));
    }

    let url = Url::parse(raw).map_err(|_| refuse("The URL could not be parsed."))?;
    if url.scheme() != scheme
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.host_str().is_none_or(str::is_empty)
    {
        return Err(refuse(
            "The URL is not a plain s3:// or https:// object URL.",
        ));
    }
    if url
        .path_segments()
        .is_none_or(|mut s| s.any(unsafe_segment))
    {
        return Err(refuse(
            "The URL may not contain empty or dot path segments.",
        ));
    }
    // The parsed URL must be the input, up to the case of an https host.
    let authority = if scheme == "https" {
        authority.to_ascii_lowercase()
    } else {
        authority.to_string()
    };
    if url.as_str() != format!("{scheme}://{authority}/{path}") {
        return Err(refuse(
            "The URL is not in canonical form. Register it as a plain URL without default \
             ports, encoded host names or characters a URL parser would rewrite.",
        ));
    }
    let allowed = prefixes
        .iter()
        .any(|p| url.as_str().starts_with(p.as_str()));
    if !allowed {
        return Err(refuse(
            "The URL is outside the source prefixes this server allows (GEO_ALLOWED_SOURCE_PREFIXES).",
        ));
    }
    Ok(url.into())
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
    fn parser_rewrites_cannot_escape_a_prefix() {
        for raw in [
            "https://data.example.com/levdex/..\\secret/x.pmtiles",
            "https://data.example.com/levdex/.\t./x.pmtiles",
            "https://data.example.com/levdex/.\n./x.pmtiles",
            "https://data.example.com/levdex/..%5csecret/x.pmtiles",
            "https://data.example.com/levdex/..%5Csecret/x.pmtiles",
            "https://data.example.com/levdex/a%2f..%2fx.pmtiles",
            "https://data.example.com/levdex/a b.pmtiles",
            "https://data.example.com:443/levdex/x.pmtiles",
            "s3://openui-geo/tests/..\\other/a.geoparquet",
            "s3://openui-geo/tests/.\t./a.geoparquet",
        ] {
            assert_eq!(code(raw), "source_not_allowed", "{raw:?}");
        }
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
