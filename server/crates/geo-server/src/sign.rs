//! Short-lived signed tile URLs: HMAC-SHA256 over the dataset id, expiry and host.
//! MapLibre tile requests cannot always set headers, so `?exp=&host=&sig=` stands in for the token.

use hmac::{Hmac, Mac};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

fn mac(secret: &[u8], id: &str, exp: u64, host: &str) -> HmacSha256 {
    let mut m = HmacSha256::new_from_slice(secret).expect("hmac takes any key length");
    m.update(format!("tiles\n{id}\n{exp}\n{host}").as_bytes());
    m
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.is_ascii() {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

pub fn sign(secret: &[u8], id: &str, exp: u64, host: &str) -> String {
    hex(&mac(secret, id, exp, host).finalize().into_bytes())
}

/// True when the signature matches and `exp` (unix seconds) is still in the future.
pub fn verify(secret: &[u8], id: &str, exp: u64, host: &str, sig: &str, now: u64) -> bool {
    if exp <= now {
        return false;
    }
    match unhex(sig) {
        Some(bytes) => mac(secret, id, exp, host).verify_slice(&bytes).is_ok(),
        None => false,
    }
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Percent-encode everything except unreserved characters.
pub fn pct(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_tamper() {
        let s = sign(b"k", "ds_a", 2000, "levdex");
        assert!(verify(b"k", "ds_a", 2000, "levdex", &s, 1000));
        assert!(!verify(b"k", "ds_a", 2000, "levdex", &s, 2000), "expired");
        assert!(
            !verify(b"k", "ds_b", 2000, "levdex", &s, 1000),
            "other dataset"
        );
        assert!(!verify(b"k", "ds_a", 2000, "other", &s, 1000), "other host");
        assert!(
            !verify(b"k", "ds_a", 2001, "levdex", &s, 1000),
            "other expiry"
        );
        assert!(!verify(b"x", "ds_a", 2000, "levdex", &s, 1000), "other key");
        assert!(!verify(b"k", "ds_a", 2000, "levdex", "zz", 1000));
        assert!(!verify(b"k", "ds_a", 2000, "levdex", "", 1000));
    }
}
