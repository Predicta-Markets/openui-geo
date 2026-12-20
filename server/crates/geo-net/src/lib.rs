//! The address policy for every server-side fetch of a host-registered URL.
//!
//! Dataset registration, boundary registration, tile reads and raster reads all reach a URL the
//! host chose. Each one goes through this crate: resolve the host once, refuse every address that
//! is not public, and connect to the addresses that were checked. The only exemption is
//! `GEO_ALLOW_PRIVATE_SOURCES`, a list of `host[:port]` entries. Being on
//! `GEO_ALLOWED_SOURCE_PREFIXES` grants nothing here.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Hosts (and optionally ports) that may resolve to a private, loopback, link-local or metadata
/// address. Empty by default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrivateSources {
    /// Lower-case host, and the port when the entry named one.
    entries: Vec<(String, Option<u16>)>,
}

impl PrivateSources {
    /// Parse `host[:port]` entries, as `GEO_ALLOW_PRIVATE_SOURCES` is written. Empty items are
    /// skipped. An entry with a scheme, path, userinfo, query or an invalid port is refused.
    pub fn parse<S: AsRef<str>>(items: impl IntoIterator<Item = S>) -> Result<Self, String> {
        let mut entries = Vec::new();
        for item in items {
            let raw = item.as_ref().trim();
            if !raw.is_empty() {
                entries.push(parse_entry(raw)?);
            }
        }
        Ok(Self { entries })
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// True when `host` (and `port`, when given) is on the list. An entry with no port matches any
    /// port. A `None` port matches any entry for the host: a DNS resolver does not know the port,
    /// and the caller checked the port before it connected.
    pub fn allows(&self, host: &str, port: Option<u16>) -> bool {
        let host = normal_host(host);
        self.entries.iter().any(|(h, p)| {
            *h == host
                && match (p, port) {
                    (None, _) | (Some(_), None) => true,
                    (Some(a), Some(b)) => *a == b,
                }
        })
    }
}

fn normal_host(h: &str) -> String {
    h.trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase()
}

fn parse_port(p: &str) -> Result<u16, String> {
    match p.parse::<u16>() {
        Ok(v) if v > 0 => Ok(v),
        _ => Err(format!("port {p:?} is not a valid port number")),
    }
}

fn parse_entry(raw: &str) -> Result<(String, Option<u16>), String> {
    let bad = || format!("{raw:?} must be host or host:port, with no scheme, path or userinfo");
    if raw.contains("://")
        || raw.contains(['/', '@', '?', '#'])
        || raw.contains(char::is_whitespace)
    {
        return Err(bad());
    }
    // A bare IP address (IPv4, or IPv6 without brackets) has no port.
    if raw.parse::<IpAddr>().is_ok() {
        return Ok((normal_host(raw), None));
    }
    if let Some(rest) = raw.strip_prefix('[') {
        let (h, after) = rest.split_once(']').ok_or_else(bad)?;
        if h.parse::<Ipv6Addr>().is_err() {
            return Err(bad());
        }
        let port = match after {
            "" => None,
            p => Some(parse_port(p.strip_prefix(':').ok_or_else(bad)?)?),
        };
        return Ok((normal_host(h), port));
    }
    let (host, port) = match raw.rsplit_once(':') {
        Some((h, p)) => (h, Some(parse_port(p)?)),
        None => (raw, None),
    };
    let valid_name = !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.' || b == b'_');
    if !valid_name {
        return Err(bad());
    }
    Ok((host.to_ascii_lowercase(), port))
}

/// True for an address that is not public: private, loopback, link-local, multicast, unspecified,
/// carrier-grade NAT, or an IPv4 address carried inside an IPv6 one (IPv4-mapped, IPv4-compatible,
/// NAT64 `64:ff9b::/96`), which is checked as the IPv4 address it wraps.
pub fn is_blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => blocked_v4(v4),
        IpAddr::V6(v6) => match embedded_v4(v6) {
            Some(v4) => blocked_v4(v4),
            None => blocked_v6(v6),
        },
    }
}

/// The IPv4 address inside an IPv6 address, for the forms that carry one.
fn embedded_v4(v6: Ipv6Addr) -> Option<Ipv4Addr> {
    if let Some(v4) = v6.to_ipv4_mapped() {
        return Some(v4);
    }
    let s = v6.segments();
    let head_zero = s[..6].iter().all(|&x| x == 0);
    // NAT64 well-known prefix 64:ff9b::/96, RFC 6052.
    let nat64 = s[0] == 0x0064 && s[1] == 0xff9b && s[2..6].iter().all(|&x| x == 0);
    // IPv4-compatible ::/96 (deprecated); ::1 and :: are handled as IPv6 below.
    let compatible = head_zero && (s[6] != 0 || s[7] > 1);
    (nat64 || compatible)
        .then(|| Ipv4Addr::new((s[6] >> 8) as u8, s[6] as u8, (s[7] >> 8) as u8, s[7] as u8))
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

/// Why a host was refused. The messages name no host and no address, so a caller that shows them
/// to a client does not reveal the stored location.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("the host could not be resolved")]
    Unresolved,
    #[error(
        "the source resolves to a private, loopback, link-local or metadata address, which is not allowed"
    )]
    Private(IpAddr),
}

/// Refuses an empty answer, and any non-public address unless the host is on `allow`.
pub fn check(
    host: &str,
    port: Option<u16>,
    addrs: &[IpAddr],
    allow: &PrivateSources,
) -> Result<(), Refusal> {
    if addrs.is_empty() {
        return Err(Refusal::Unresolved);
    }
    if allow.allows(host, port) {
        return Ok(());
    }
    match addrs.iter().find(|ip| is_blocked_ip(**ip)) {
        Some(ip) => Err(Refusal::Private(*ip)),
        None => Ok(()),
    }
}

/// Resolves `host` once. An IP literal is returned as it is, with no DNS lookup. `port` is used
/// only to make the lookup; a `None` port is fine for a lookup.
pub async fn resolve(host: &str, port: Option<u16>) -> Result<Vec<IpAddr>, Refusal> {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = bare.parse::<IpAddr>() {
        return Ok(vec![ip]);
    }
    tokio::net::lookup_host((bare, port.unwrap_or(0)))
        .await
        .map(|it| it.map(|sa| sa.ip()).collect::<Vec<_>>())
        .map_err(|_| Refusal::Unresolved)
}

/// Resolves `host` once, checks every address, and returns the addresses to connect to. Connect
/// only to the returned addresses: a second lookup could answer differently.
pub async fn resolve_checked(
    host: &str,
    port: Option<u16>,
    allow: &PrivateSources,
) -> Result<Vec<IpAddr>, Refusal> {
    let addrs = resolve(host, port).await?;
    check(host, port, &addrs, allow)?;
    Ok(addrs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn private_loopback_link_local_and_metadata_are_blocked() {
        for s in [
            "10.0.0.1",
            "172.16.5.4",
            "192.168.1.1",
            "127.0.0.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "224.0.0.1",
            "::1",
            "::",
            "fc00::1",
            "fd12::1",
            "fe80::1",
            "ff02::1",
            // IPv4-mapped forms of the same addresses.
            "::ffff:10.0.0.1",
            "::ffff:169.254.169.254",
            "::ffff:127.0.0.1",
            // NAT64 forms of the same addresses.
            "64:ff9b::a9fe:a9fe",
            "64:ff9b::7f00:1",
            "64:ff9b::a00:1",
            // IPv4-compatible forms.
            "::a9fe:a9fe",
            "::7f00:1",
        ] {
            assert!(is_blocked_ip(ip(s)), "{s} should be blocked");
        }
    }

    #[test]
    fn public_addresses_are_allowed() {
        for s in [
            "93.184.216.34",
            "8.8.8.8",
            "2606:4700:4700::1111",
            "::ffff:93.184.216.34",
            "64:ff9b::5db8:d822",
        ] {
            assert!(!is_blocked_ip(ip(s)), "{s} should be allowed");
        }
    }

    #[test]
    fn parses_host_and_port_entries() {
        let p = PrivateSources::parse(["rustfs:9000", " LocalHost ", "[::1]:8080", "10.0.0.5", ""])
            .unwrap();
        assert!(p.allows("rustfs", Some(9000)));
        assert!(!p.allows("rustfs", Some(9001)));
        assert!(p.allows("localhost", Some(443)), "no port matches any port");
        assert!(p.allows("::1", Some(8080)));
        assert!(!p.allows("::1", Some(8081)));
        assert!(p.allows("10.0.0.5", None));
        assert!(!p.allows("10.0.0.6", None));
        assert!(p.allows("rustfs", None), "a resolver names no port");
    }

    #[test]
    fn refuses_malformed_entries() {
        for bad in [
            "http://rustfs:9000",
            "rustfs/path",
            "user@rustfs",
            "rustfs:0",
            "rustfs:99999",
            "rustfs:port",
            ":9000",
            "[::1]x",
            "bad host",
            "[10.0.0.1]",
        ] {
            assert!(
                PrivateSources::parse([bad]).is_err(),
                "{bad} should be refused"
            );
        }
    }

    #[test]
    fn check_refuses_unlisted_private_addresses_and_empty_answers() {
        let none = PrivateSources::default();
        assert_eq!(
            check("h", None, &[ip("10.0.0.1")], &none),
            Err(Refusal::Private(ip("10.0.0.1")))
        );
        assert_eq!(check("h", None, &[], &none), Err(Refusal::Unresolved));
        assert!(check("h", None, &[ip("93.184.216.34")], &none).is_ok());
        let listed = PrivateSources::parse(["h"]).unwrap();
        assert!(check("h", None, &[ip("10.0.0.1")], &listed).is_ok());
    }

    #[test]
    fn refusal_messages_name_no_host_or_address() {
        let msg = Refusal::Private(ip("169.254.169.254")).to_string();
        assert!(msg.contains("private"), "{msg}");
        assert!(!msg.contains("169.254"), "{msg}");
    }

    #[tokio::test]
    async fn localhost_resolves_offline_and_is_refused_unless_listed() {
        let none = PrivateSources::default();
        let r = resolve_checked("localhost", Some(9), &none).await;
        assert!(matches!(r, Err(Refusal::Private(_))), "{r:?}");
        let listed = PrivateSources::parse(["localhost"]).unwrap();
        let addrs = resolve_checked("localhost", Some(9), &listed)
            .await
            .unwrap();
        assert!(!addrs.is_empty());
    }

    #[tokio::test]
    async fn literal_addresses_are_checked_without_dns() {
        let none = PrivateSources::default();
        assert_eq!(
            resolve_checked("169.254.169.254", Some(80), &none).await,
            Err(Refusal::Private(ip("169.254.169.254")))
        );
        assert_eq!(
            resolve_checked("[fe80::1]", Some(80), &none).await,
            Err(Refusal::Private(ip("fe80::1")))
        );
    }
}
