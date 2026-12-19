//! Fetching a projection file by URL. `check_url` is pure and runs in the route before any
//! fetch, so every source (the HTTP one and the test fixtures) gets the same checks.
//! The HTTP source also resolves the host once, refuses private addresses (unless the host is in
//! `GEO_ALLOW_PRIVATE_SOURCES`, as for every other fetch) and connects only to the checked addresses.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;

use async_trait::async_trait;
use geo_net::{PrivateSources, Refusal};
use url::{Host, Url};

/// Fetches the bytes of a projection file. OUG-8's managed fetch replaces the HTTP one.
#[async_trait]
pub trait ProjectionSource: Send + Sync {
    /// The file's bytes. Fails with a sentence, including when the file is over `max_bytes`.
    async fn fetch(&self, url: &str, max_bytes: u64) -> Result<Vec<u8>, String>;
}

/// The production source: HTTP or HTTPS, redirects off, a timeout, and the size limit applied
/// as the bytes arrive.
pub struct HttpSource {
    /// `GEO_ALLOW_PRIVATE_SOURCES`: the only hosts that may resolve to a private address.
    allow_private: PrivateSources,
}

impl HttpSource {
    pub fn new(allow_private: PrivateSources) -> Result<Self, String> {
        // Build once to fail at startup, not on the first request, if TLS cannot be set up.
        Self::builder().build().map_err(|e| e.to_string())?;
        Ok(Self { allow_private })
    }

    fn builder() -> reqwest::ClientBuilder {
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(120))
            .user_agent("geo-server")
    }
}

fn too_large(max_bytes: u64) -> String {
    format!("the file is larger than {max_bytes} bytes")
}

#[async_trait]
impl ProjectionSource for HttpSource {
    async fn fetch(&self, url: &str, max_bytes: u64) -> Result<Vec<u8>, String> {
        let parsed = Url::parse(url).map_err(|_| "it is not a valid URL".to_string())?;
        let host = parsed.host_str().ok_or("it needs a host")?.to_string();
        let port = parsed.port_or_known_default().ok_or("it needs a port")?;
        // Resolve once, check every address, and connect only to the addresses that passed.
        let addrs = geo_net::resolve_checked(&host, Some(port), &self.allow_private)
            .await
            .map_err(|e| match e {
                Refusal::Unresolved => "the host could not be resolved".to_string(),
                Refusal::Private(_) => {
                    "the host resolves to a private, loopback, link-local or metadata address"
                        .to_string()
                }
            })?;
        let mut builder = Self::builder();
        let literal = host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<IpAddr>()
            .is_ok();
        if !literal {
            let sockets: Vec<std::net::SocketAddr> = addrs
                .iter()
                .map(|ip| std::net::SocketAddr::new(*ip, port))
                .collect();
            builder = builder.resolve_to_addrs(&host, &sockets);
        }
        let client = builder.build().map_err(|e| e.to_string())?;
        let mut res = client
            .get(url)
            .send()
            .await
            .map_err(|e| format!("request failed: {e}"))?;
        if !res.status().is_success() {
            return Err(format!("the host answered {}", res.status()));
        }
        if res.content_length().is_some_and(|n| n > max_bytes) {
            return Err(too_large(max_bytes));
        }
        let mut buf = Vec::new();
        while let Some(chunk) = res
            .chunk()
            .await
            .map_err(|e| format!("download failed: {e}"))?
        {
            if (buf.len() + chunk.len()) as u64 > max_bytes {
                return Err(too_large(max_bytes));
            }
            buf.extend_from_slice(&chunk);
        }
        Ok(buf)
    }
}

/// Parse and check a projection URL before any request is made. Returns the parsed URL.
pub fn check_url(raw: &str) -> Result<Url, String> {
    let raw = raw.trim();
    let url = Url::parse(raw).map_err(|_| "it is not a valid URL".to_string())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("it must start with http:// or https://".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("it must not contain a username or password".into());
    }
    if has_dot_segment(raw) {
        return Err("it must not contain '..' path segments".into());
    }
    match url.host() {
        None => Err("it needs a host".into()),
        Some(Host::Domain(name)) => {
            let name = name.trim_end_matches('.').to_ascii_lowercase();
            if !name.contains('.') {
                Err(format!(
                    "the host {name:?} has no dot; use a public name such as example.org"
                ))
            } else if name == "localhost" || name.ends_with(".localhost") {
                Err("the host is localhost".into())
            } else {
                Ok(url)
            }
        }
        Some(Host::Ipv4(ip)) => match blocked_ip(IpAddr::V4(ip)) {
            Some(kind) => Err(format!("the address is {kind}")),
            None => Ok(url),
        },
        Some(Host::Ipv6(ip)) => match blocked_ip(IpAddr::V6(ip)) {
            Some(kind) => Err(format!("the address is {kind}")),
            None => Ok(url),
        },
    }
}

/// A `..` segment, also when percent-encoded (`%2e%2e`, in any case).
fn has_dot_segment(raw: &str) -> bool {
    raw.split(['/', '\\'])
        .any(|seg| seg.replace("%2e", ".").replace("%2E", ".") == "..")
}

/// The kind of address a fetch must not reach, if it is one: loopback, private, link-local
/// (including the cloud metadata address), unspecified, multicast or shared address space.
fn blocked_ip(ip: IpAddr) -> Option<&'static str> {
    match ip {
        IpAddr::V4(v4) => blocked_v4(v4),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => blocked_v4(v4),
            None => blocked_v6(v6),
        },
    }
}

fn blocked_v4(ip: Ipv4Addr) -> Option<&'static str> {
    let o = ip.octets();
    if ip.is_loopback() {
        Some("a loopback address")
    } else if ip.is_private() {
        Some("a private address")
    } else if ip.is_link_local() {
        Some("a link-local address")
    } else if ip.is_unspecified() {
        Some("an unspecified address")
    } else if ip.is_multicast() {
        Some("a multicast address")
    } else if ip.is_broadcast() {
        Some("a broadcast address")
    } else if o[0] == 100 && (64..=127).contains(&o[1]) {
        Some("a shared address")
    } else {
        None
    }
}

fn blocked_v6(ip: Ipv6Addr) -> Option<&'static str> {
    let first = ip.segments()[0];
    if ip.is_loopback() {
        Some("a loopback address")
    } else if ip.is_unspecified() {
        Some("an unspecified address")
    } else if ip.is_multicast() {
        Some("a multicast address")
    } else if first & 0xfe00 == 0xfc00 {
        Some("a private address")
    } else if first & 0xffc0 == 0xfe80 {
        Some("a link-local address")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{HttpSource, ProjectionSource, check_url};

    /// The fetch itself refuses a private address, so a source that skips `check_url` is still
    /// covered. An IP literal needs no DNS lookup, so this makes no network call.
    #[tokio::test]
    async fn the_http_source_refuses_private_addresses() {
        let src = HttpSource::new(Default::default()).unwrap();
        for url in [
            "http://127.0.0.1:9/x.parquet",
            "http://169.254.169.254/latest/meta-data",
            "http://[::1]/x.csv",
        ] {
            let err = src.fetch(url, 1024).await.unwrap_err();
            assert!(err.contains("private"), "{url}: {err}");
        }
    }

    fn rejects(raw: &str, needle: &str) {
        let err = check_url(raw).unwrap_err();
        assert!(err.contains(needle), "{raw}: {err}");
    }

    #[test]
    fn allows_a_public_https_url() {
        assert!(check_url("https://projections.example.org/projection_sample.parquet").is_ok());
    }

    #[test]
    fn allows_a_public_ip_literal() {
        assert!(check_url("http://8.8.8.8/projection.csv").is_ok());
    }

    #[test]
    fn rejects_userinfo() {
        rejects(
            "https://user:pw@example.org/x.parquet",
            "username or password",
        );
        rejects("https://user@example.org/x.parquet", "username or password");
    }

    #[test]
    fn rejects_dot_dot_segments() {
        rejects("https://example.org/a/../b.parquet", "'..'");
    }

    #[test]
    fn rejects_encoded_dot_dot_segments() {
        rejects("https://example.org/%2e%2e/b.parquet", "'..'");
        rejects("https://example.org/a/%2E%2e/b.parquet", "'..'");
    }

    #[test]
    fn rejects_file_scheme() {
        rejects("file:///etc/passwd", "http:// or https://");
    }

    #[test]
    fn rejects_other_schemes() {
        rejects("ftp://example.org/x.csv", "http:// or https://");
    }

    #[test]
    fn rejects_single_label_host() {
        rejects("http://rustfs:9000/openui-geo/x.parquet", "has no dot");
    }

    #[test]
    fn rejects_localhost() {
        rejects("http://localhost:8080/x.csv", "localhost");
    }

    #[test]
    fn rejects_loopback_ipv4() {
        rejects("http://127.0.0.1/x.parquet", "loopback");
    }

    #[test]
    fn rejects_private_ipv4() {
        rejects("http://10.0.0.5/x.parquet", "private");
        rejects("http://192.168.1.1/x.parquet", "private");
    }

    #[test]
    fn rejects_link_local_metadata_address() {
        rejects("http://169.254.169.254/latest/meta-data", "link-local");
    }

    #[test]
    fn rejects_unspecified_ipv4() {
        rejects("http://0.0.0.0/x.parquet", "unspecified");
    }

    #[test]
    fn rejects_multicast_ipv4() {
        rejects("http://224.0.0.1/x.parquet", "multicast");
    }

    #[test]
    fn rejects_loopback_ipv6() {
        rejects("http://[::1]/x.parquet", "loopback");
    }

    #[test]
    fn rejects_unique_local_ipv6() {
        rejects("http://[fd00::1]/x.parquet", "private");
    }

    #[test]
    fn rejects_link_local_ipv6() {
        rejects("http://[fe80::1]/x.parquet", "link-local");
    }

    #[test]
    fn rejects_ipv4_mapped_loopback() {
        rejects("http://[::ffff:127.0.0.1]/x.parquet", "loopback");
    }
}
