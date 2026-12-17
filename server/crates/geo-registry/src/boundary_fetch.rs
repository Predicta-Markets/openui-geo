//! Fetching a host-supplied boundary file: the SSRF boundary of registration.
//!
//! A registration names its source by URL. Before any byte is read, the URL must pass every rule
//! here: an allowed scheme, no userinfo, no dot segments, an allowlisted prefix, no object in the
//! managed prefixes, and, for http and https, no private, loopback or link-local address unless the
//! host itself is allowlisted. The connection is pinned to the validated address, redirects are not
//! followed, and the body is streamed to a server-owned file with a size limit and a timeout.
//! The pure rules are unit-tested below; no socket is opened by the tests.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::Path;
use std::time::Duration;

use futures::StreamExt;
use object_store::path::Path as ObjectPath;
use reqwest::{Client, StatusCode, Url, redirect::Policy};
use tokio::io::AsyncWriteExt;

use crate::RegistryError;
use crate::s3::{self, S3Settings};

/// Keys under these prefixes in the managed bucket belong to the catalog. No request may register
/// them by URL, whatever the allowlist says, so one host cannot read another host's boundary.
pub const MANAGED_PREFIXES: &[&str] = &["boundaries/"];

const MIB: u64 = 1024 * 1024;

/// What a fetch needs from the server's configuration.
#[derive(Debug, Clone)]
pub struct FetchConfig {
    /// `GEO_ALLOWED_SOURCE_PREFIXES`, as configured.
    pub allowed_prefixes: Vec<String>,
    /// Endpoint and keys. `None` means `s3://` sources are refused.
    pub s3: Option<S3Settings>,
    /// Largest file accepted, in bytes.
    pub max_bytes: u64,
    /// Time allowed for the whole download.
    pub timeout: Duration,
}

/// A source URL that passed every rule, ready to fetch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Http { url: Url, host: String, port: u16 },
    S3 { bucket: String, key: String },
}

fn invalid(m: impl Into<String>) -> RegistryError {
    RegistryError::Invalid(m.into())
}

/// Percent-decodes one path segment, so `%2e%2e` is seen as `..`.
fn decode_segment(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(hex) = std::str::from_utf8(&b[i + 1..i + 3])
            && let Ok(v) = u8::from_str_radix(hex, 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The path segments of the raw input, before any URL normalisation can remove a `..`.
fn raw_segments(raw: &str) -> Vec<String> {
    let after_scheme = raw.split_once("://").map_or(raw, |(_, rest)| rest);
    let path = after_scheme
        .split_once('/')
        .map_or("", |(_, path)| path)
        .split(['?', '#'])
        .next()
        .unwrap_or("");
    path.split('/').map(decode_segment).collect()
}

fn normalise_prefix(p: &str) -> String {
    Url::parse(p).map_or_else(|_| p.to_string(), |u| u.to_string())
}

/// True for a private, loopback, link-local, multicast or unspecified address, including
/// IPv4-mapped IPv6 addresses that wrap one of them.
pub fn is_blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => blocked_v4(v4),
        IpAddr::V6(v6) => v6
            .to_ipv4_mapped()
            .map_or_else(|| blocked_v6(v6), blocked_v4),
    }
}

fn blocked_v4(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_unspecified()
        || ip.is_multicast()
        || a == 0
        // Carrier-grade NAT, 100.64.0.0/10.
        || (a == 100 && (64..128).contains(&b))
}

fn blocked_v6(ip: Ipv6Addr) -> bool {
    let first = ip.segments()[0];
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        // Unique local, fc00::/7, and link-local, fe80::/10.
        || (first & 0xfe00) == 0xfc00
        || (first & 0xffc0) == 0xfe80
}

fn allowlisted_host(url: &Url, cfg: &FetchConfig) -> bool {
    cfg.allowed_prefixes
        .iter()
        .filter_map(|p| Url::parse(p).ok())
        .any(|p| {
            p.host_str() == url.host_str()
                && p.port_or_known_default() == url.port_or_known_default()
        })
}

/// True when `key` in `bucket` is under a managed prefix of the managed bucket. The key is also
/// compared in the form the object store will use (empty parts dropped), so no spelling of a
/// managed key reads differently here than it does there.
pub fn managed_key(bucket: &str, key: &str, cfg: &FetchConfig) -> bool {
    let canonical = ObjectPath::from(key);
    cfg.s3.as_ref().is_some_and(|s| s.bucket == bucket)
        && MANAGED_PREFIXES
            .iter()
            .any(|p| key.starts_with(p) || canonical.as_ref().starts_with(p))
}

const MANAGED_MESSAGE: &str = "objects under boundaries/ in the managed bucket belong to the \
catalog and cannot be registered by URL; upload the file instead.";

/// Checks a source URL against every rule that needs no network. Returns what to fetch.
pub fn parse_target(raw: &str, cfg: &FetchConfig) -> Result<Target, RegistryError> {
    let raw = raw.trim();
    let url = Url::parse(raw).map_err(|e| invalid(format!("source is not a valid URL: {e}")))?;
    let scheme = url.scheme().to_string();
    if !matches!(scheme.as_str(), "http" | "https" | "s3") {
        return Err(invalid(format!(
            "source must be an http, https or s3 URL, not {scheme}"
        )));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(invalid("source URL may not contain a username or password"));
    }
    let dots = |s: &str| s == "." || s == "..";
    let url_segments: Vec<String> = url
        .path_segments()
        .map(|it| it.map(decode_segment).collect())
        .unwrap_or_default();
    if raw_segments(raw).iter().any(|s| dots(s)) || url_segments.iter().any(|s| dots(s)) {
        return Err(invalid("source path may not contain . or .. segments"));
    }
    // `a//b` and an encoded `/` name the same object as `a/b` once a store drops empty parts, so
    // they could slip past the managed-prefix check below. A lone empty segment is the bare
    // `/` path, which the key check reports.
    let empty_or_slashed = |s: &String| s.is_empty() || s.contains('/');
    if url_segments.len() > 1 && url_segments.iter().any(empty_or_slashed)
        || url_segments.len() == 1 && url_segments[0].contains('/')
    {
        return Err(invalid(
            "source path may not contain empty segments or an encoded /",
        ));
    }
    let normalised = url.as_str();
    if !cfg
        .allowed_prefixes
        .iter()
        .any(|p| normalised.starts_with(&normalise_prefix(p)))
    {
        return Err(invalid(
            "source is not under an allowed prefix (GEO_ALLOWED_SOURCE_PREFIXES)",
        ));
    }

    let managed = |bucket: &str, key: &str| managed_key(bucket, key, cfg);
    if scheme == "s3" {
        let bucket = url.host_str().unwrap_or_default().to_string();
        let key = url_segments.join("/");
        if managed(&bucket, &key) {
            return Err(invalid(MANAGED_MESSAGE));
        }
        if key.is_empty() {
            return Err(invalid("an s3 source needs an object key after the bucket"));
        }
        return Ok(Target::S3 { bucket, key });
    }

    // A path-style URL on the configured endpoint reaches the same objects as an s3:// URL.
    if let Some(s3) = &cfg.s3
        && let Some(endpoint) = s3.endpoint_url.as_deref().and_then(|e| Url::parse(e).ok())
        && endpoint.scheme() == url.scheme()
        && endpoint.host_str() == url.host_str()
        && endpoint.port_or_known_default() == url.port_or_known_default()
    {
        let bucket = url_segments.first().cloned().unwrap_or_default();
        let key = url_segments.get(1..).unwrap_or(&[]).join("/");
        if managed(&bucket, &key) {
            return Err(invalid(MANAGED_MESSAGE));
        }
    }

    let host = url
        .host_str()
        .ok_or_else(|| invalid("source URL has no host"))?
        .to_string();
    let port = url
        .port_or_known_default()
        .ok_or_else(|| invalid("source URL has no port"))?;
    Ok(Target::Http { url, host, port })
}

/// Refuses addresses that are not public, unless the host itself is allowlisted.
pub fn check_addresses(host: &str, addrs: &[IpAddr], exempt: bool) -> Result<(), RegistryError> {
    if addrs.is_empty() {
        return Err(RegistryError::Unavailable(format!(
            "could not resolve {host}"
        )));
    }
    if exempt {
        return Ok(());
    }
    match addrs.iter().find(|ip| is_blocked_ip(**ip)) {
        Some(ip) => Err(invalid(format!(
            "source {host} resolves to {ip}, a private, loopback or link-local address; only allowlisted hosts may be reached there"
        ))),
        None => Ok(()),
    }
}

/// Redirects are not followed. A redirect can only lead somewhere the rules have not checked,
/// so the source must be registered at its final address.
pub fn refuse_status(status: StatusCode) -> Option<RegistryError> {
    if status.is_success() {
        None
    } else if status.is_redirection() {
        Some(invalid(
            "source redirected; redirects are not followed, so register the final URL",
        ))
    } else if status.is_client_error() {
        Some(invalid(format!("source answered {status}")))
    } else {
        Some(RegistryError::Unavailable(format!(
            "source answered {status}"
        )))
    }
}

/// `4 MiB`, or `1.5 MiB` when the limit is not whole mebibytes.
pub fn size_limit_text(max: u64) -> String {
    if max.is_multiple_of(MIB) {
        format!("{} MiB", max / MIB)
    } else {
        format!("{:.1} MiB", max as f64 / MIB as f64)
    }
}

/// Fails when a file is larger than the limit.
pub fn check_size(total: u64, max: u64) -> Result<(), RegistryError> {
    if total > max {
        Err(RegistryError::TooLarge(format!(
            "boundary file is larger than {}",
            size_limit_text(max)
        )))
    } else {
        Ok(())
    }
}

/// Fetches the source into `dest` and returns the bytes written.
pub async fn fetch_to(raw: &str, cfg: &FetchConfig, dest: &Path) -> Result<u64, RegistryError> {
    let target = parse_target(raw, cfg)?;
    tokio::time::timeout(cfg.timeout, fetch_target(target, cfg, dest))
        .await
        .map_err(|_| {
            RegistryError::Unavailable(format!(
                "fetching the boundary file took longer than {} seconds",
                cfg.timeout.as_secs()
            ))
        })?
}

async fn fetch_target(
    target: Target,
    cfg: &FetchConfig,
    dest: &Path,
) -> Result<u64, RegistryError> {
    match target {
        Target::Http { url, host, port } => fetch_http(url, host, port, cfg, dest).await,
        Target::S3 { bucket, key } => fetch_s3(&bucket, &key, cfg, dest).await,
    }
}

async fn fetch_http(
    url: Url,
    host: String,
    port: u16,
    cfg: &FetchConfig,
    dest: &Path,
) -> Result<u64, RegistryError> {
    let exempt = allowlisted_host(&url, cfg);
    let literal = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .parse::<IpAddr>()
        .ok();
    let addrs: Vec<IpAddr> = match literal {
        Some(ip) => vec![ip],
        None => tokio::net::lookup_host((host.as_str(), port))
            .await
            .map_err(|e| RegistryError::Unavailable(format!("could not resolve {host}: {e}")))?
            .map(|sa| sa.ip())
            .collect(),
    };
    check_addresses(&host, &addrs, exempt)?;

    let mut builder = Client::builder()
        .redirect(Policy::none())
        .timeout(cfg.timeout)
        .user_agent("geo-server");
    if literal.is_none() {
        // Connect to the address that was just checked, so a DNS change cannot move the target.
        let sockets: Vec<SocketAddr> = addrs.iter().map(|ip| SocketAddr::new(*ip, port)).collect();
        builder = builder.resolve_to_addrs(&host, &sockets);
    }
    let client = builder
        .build()
        .map_err(|e| RegistryError::Unavailable(format!("HTTP client: {e}")))?;
    let mut res = client.get(url).send().await.map_err(|e| {
        RegistryError::Unavailable(format!("could not reach the source: {}", e.without_url()))
    })?;
    if let Some(e) = refuse_status(res.status()) {
        return Err(e);
    }
    if let Some(len) = res.content_length() {
        check_size(len, cfg.max_bytes)?;
    }
    let mut file = tokio::fs::File::create(dest)
        .await
        .map_err(|e| RegistryError::Store(format!("creating {}: {e}", dest.display())))?;
    let mut total = 0u64;
    while let Some(chunk) = res.chunk().await.map_err(|e| {
        RegistryError::Unavailable(format!("reading the source: {}", e.without_url()))
    })? {
        total += chunk.len() as u64;
        check_size(total, cfg.max_bytes)?;
        file.write_all(&chunk)
            .await
            .map_err(|e| RegistryError::Store(format!("writing {}: {e}", dest.display())))?;
    }
    file.flush()
        .await
        .map_err(|e| RegistryError::Store(format!("writing {}: {e}", dest.display())))?;
    Ok(total)
}

async fn fetch_s3(
    bucket: &str,
    key: &str,
    cfg: &FetchConfig,
    dest: &Path,
) -> Result<u64, RegistryError> {
    let settings = cfg
        .s3
        .as_ref()
        .ok_or_else(|| RegistryError::Unavailable(crate::NOT_CONFIGURED.into()))?;
    let store = s3::client(settings, bucket)?;
    let path = ObjectPath::from(key);
    let missing = || invalid(format!("no object at s3://{bucket}/{key}"));
    let meta = store.head(&path).await.map_err(|e| match e {
        object_store::Error::NotFound { .. } => missing(),
        e => RegistryError::Unavailable(format!("could not read the source: {e}")),
    })?;
    check_size(meta.size, cfg.max_bytes)?;
    let mut stream = store
        .get(&path)
        .await
        .map_err(|e| RegistryError::Unavailable(format!("could not read the source: {e}")))?
        .into_stream();
    let mut file = tokio::fs::File::create(dest)
        .await
        .map_err(|e| RegistryError::Store(format!("creating {}: {e}", dest.display())))?;
    let mut total = 0u64;
    while let Some(chunk) = stream.next().await {
        let chunk =
            chunk.map_err(|e| RegistryError::Unavailable(format!("reading the source: {e}")))?;
        total += chunk.len() as u64;
        check_size(total, cfg.max_bytes)?;
        file.write_all(&chunk)
            .await
            .map_err(|e| RegistryError::Store(format!("writing {}: {e}", dest.display())))?;
    }
    file.flush()
        .await
        .map_err(|e| RegistryError::Store(format!("writing {}: {e}", dest.display())))?;
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENDPOINT: &str = "http://rustfs:9000";

    fn cfg(allowed: &[&str]) -> FetchConfig {
        FetchConfig {
            allowed_prefixes: allowed.iter().map(|s| s.to_string()).collect(),
            s3: Some(S3Settings {
                endpoint_url: Some(ENDPOINT.into()),
                bucket: "openui-geo".into(),
                region: "us-east-1".into(),
                access_key_id: "k".into(),
                secret_access_key: "s".into(),
            }),
            max_bytes: 4 * MIB,
            timeout: Duration::from_secs(5),
        }
    }

    const DEFAULT_ALLOW: &[&str] = &["s3://openui-geo/", "http://rustfs:9000/"];

    fn refused(raw: &str, c: &FetchConfig) -> String {
        match parse_target(raw, c) {
            Err(RegistryError::Invalid(m)) => m,
            other => panic!("{raw} should be refused, got {other:?}"),
        }
    }

    #[test]
    fn accepts_allowlisted_sources() {
        let c = cfg(DEFAULT_ALLOW);
        assert!(matches!(
            parse_target("s3://openui-geo/some/other.parquet", &c),
            Ok(Target::S3 { ref bucket, ref key }) if bucket == "openui-geo" && key == "some/other.parquet"
        ));
        assert!(matches!(
            parse_target("http://rustfs:9000/bucket/x.geojson", &c),
            Ok(Target::Http { ref host, port: 9000, .. }) if host == "rustfs"
        ));
    }

    #[test]
    fn refuses_unlisted_and_unsafe_urls() {
        let c = cfg(DEFAULT_ALLOW);
        assert!(refused("https://example.org/x.geojson", &c).contains("allowed prefix"));
        assert!(refused("ftp://rustfs:9000/x", &c).contains("not ftp"));
        assert!(refused("file:///etc/passwd", &c).contains("not file"));
        assert!(refused("http://user:pw@rustfs:9000/x", &c).contains("username or password"));
        assert!(refused("s3://openui-geo/a/../b.parquet", &c).contains(".. segments"));
        assert!(refused("s3://openui-geo/a/%2e%2e/b.parquet", &c).contains(".. segments"));
        assert!(refused("http://rustfs:9000/a/./b", &c).contains(". or .."));
    }

    #[test]
    fn managed_objects_are_refused_for_every_host_even_when_the_bucket_is_allowlisted() {
        let c = cfg(DEFAULT_ALLOW);
        assert!(refused("s3://openui-geo/boundaries/bnd_x.pmtiles", &c).contains("managed bucket"));
        assert!(refused("s3://openui-geo/boundaries/bnd_x.pmtiles", &c).contains("boundaries/"));
        // Path-style, through the configured endpoint: the same objects.
        assert!(
            refused("http://rustfs:9000/openui-geo/boundaries/bnd_x.pmtiles", &c)
                .contains("boundaries/")
        );
        // An empty segment or an encoded slash names the same object to the store.
        for spelled in [
            "s3://openui-geo//boundaries/bnd_x_2022.pmtiles",
            "s3://openui-geo/boundaries//bnd_x_2022.pmtiles",
            "s3://openui-geo/%2Fboundaries/bnd_x_2022.pmtiles",
            "s3://openui-geo/boundaries%2Fbnd_x_2022.pmtiles",
            "http://rustfs:9000/openui-geo//boundaries/bnd_x_2022.pmtiles",
            "http://rustfs:9000//openui-geo/boundaries/bnd_x_2022.pmtiles",
            "http://rustfs:9000/openui-geo/%2Fboundaries/bnd_x_2022.pmtiles",
        ] {
            assert!(parse_target(spelled, &c).is_err(), "{spelled} was accepted");
        }
        assert!(managed_key("openui-geo", "/boundaries/x.pmtiles", &c));
        // Other keys in the same bucket stay readable.
        assert!(parse_target("s3://openui-geo/boundaries-notes.txt", &c).is_ok());
    }

    #[test]
    fn a_managed_prefix_in_another_bucket_is_not_ours_to_refuse() {
        let c = cfg(&["s3://other-bucket/"]);
        assert!(parse_target("s3://other-bucket/boundaries/x.pmtiles", &c).is_ok());
    }

    #[test]
    fn s3_sources_need_storage_and_a_key() {
        let mut c = cfg(DEFAULT_ALLOW);
        assert!(refused("s3://openui-geo/", &c).contains("object key"));
        c.s3 = None;
        assert!(
            parse_target("s3://openui-geo/x.parquet", &c).is_ok(),
            "parsing needs no storage"
        );
    }

    #[test]
    fn private_and_loopback_addresses_are_blocked() {
        for ip in [
            "10.0.0.5",
            "127.0.0.1",
            "169.254.1.1",
            "192.168.1.9",
            "172.16.0.1",
            "100.64.0.1",
            "0.0.0.0",
            "224.0.0.1",
            "::1",
            "fe80::1",
            "fd00::1",
            "::ffff:127.0.0.1",
            "::ffff:10.1.2.3",
            "::",
        ] {
            let addr: IpAddr = ip.parse().unwrap();
            assert!(is_blocked_ip(addr), "{ip} should be blocked");
        }
        for ip in [
            "93.184.216.34",
            "8.8.8.8",
            "2606:4700::1111",
            "::ffff:93.184.216.34",
        ] {
            let addr: IpAddr = ip.parse().unwrap();
            assert!(!is_blocked_ip(addr), "{ip} should be allowed");
        }
    }

    #[test]
    fn the_private_block_has_an_exemption_only_for_allowlisted_hosts() {
        let c = cfg(DEFAULT_ALLOW);
        let rustfs: IpAddr = "172.18.0.4".parse().unwrap();
        let local: IpAddr = "10.0.0.5".parse().unwrap();
        // rustfs is allowlisted, so its private address is fine.
        let exempt = allowlisted_host(&Url::parse("http://rustfs:9000/x").unwrap(), &c);
        assert!(exempt);
        assert!(check_addresses("rustfs", &[rustfs], exempt).is_ok());
        // An unlisted private address is refused.
        let other = allowlisted_host(&Url::parse("http://10.0.0.5/x").unwrap(), &c);
        assert!(!other);
        let m = match check_addresses("10.0.0.5", &[local], other) {
            Err(RegistryError::Invalid(m)) => m,
            r => panic!("expected refusal, got {r:?}"),
        };
        assert!(m.contains("only allowlisted hosts"), "{m}");
        // Nothing resolving is an error, not a pass.
        assert!(matches!(
            check_addresses("nowhere", &[], false),
            Err(RegistryError::Unavailable(_))
        ));
    }

    #[test]
    fn redirects_and_error_statuses_are_refused() {
        assert!(refuse_status(StatusCode::OK).is_none());
        let r = refuse_status(StatusCode::FOUND).expect("a redirect is refused");
        assert!(r.to_string().contains("redirects are not followed"));
        assert!(matches!(
            refuse_status(StatusCode::NOT_FOUND),
            Some(RegistryError::Invalid(_))
        ));
        assert!(matches!(
            refuse_status(StatusCode::BAD_GATEWAY),
            Some(RegistryError::Unavailable(_))
        ));
    }

    #[test]
    fn size_limit_is_checked_and_named() {
        assert!(check_size(4 * MIB, 4 * MIB).is_ok());
        let e = check_size(4 * MIB + 1, 4 * MIB).unwrap_err();
        assert_eq!(e.to_string(), "boundary file is larger than 4 MiB");
        assert_eq!(size_limit_text(3 * MIB + MIB / 2), "3.5 MiB");
    }
}
