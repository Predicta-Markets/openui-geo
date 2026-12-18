//! The only network path of ingest: reads a registered source into a local file, under a byte cap.
//!
//! `s3://` objects go through the server's S3 client; the address check does not apply to them, and
//! they reach only the configured endpoint. `https://` (and `http://`, which the endpoint never
//! accepts but tests use) go through reqwest: the host is resolved once, every address must be
//! public (or the host listed in `GEO_ALLOW_PRIVATE_SOURCES`), the connection goes to those
//! addresses, and redirects are disabled, so a redirect is refused and never followed. GDAL is never
//! given a URL: it reads only the local copy.

use std::path::Path;
use std::time::Duration;

use geo_net::{PrivateSources, Refusal};
use geo_registry::{FileStore, GetError};
use tokio::io::AsyncWriteExt;

use crate::error::ApiError;

fn unreadable(message: impl Into<String>) -> ApiError {
    ApiError::unprocessable("source_unreadable", message)
}

fn map_get(e: GetError) -> ApiError {
    match e {
        GetError::TooLarge => ApiError::payload_too_large(
            "The source is larger than this server accepts (GEO_MAX_UPLOAD_BYTES).",
        ),
        GetError::Failed(m) => unreadable(m),
    }
}

/// Download `url` to `dest`. Returns the number of bytes written. `allow_private` is
/// `GEO_ALLOW_PRIVATE_SOURCES`: the only hosts that may resolve to a private address.
pub async fn download(
    url: &str,
    dest: &Path,
    max_bytes: u64,
    store: &dyn FileStore,
    allow_private: &PrivateSources,
) -> Result<u64, ApiError> {
    if url.starts_with("s3://") {
        return store
            .get_to_file(url, dest, max_bytes)
            .await
            .map_err(map_get);
    }
    let parsed = reqwest::Url::parse(url)
        .map_err(|_| unreadable("The URL is not valid."))?;
    let host = parsed
        .host_str()
        .ok_or_else(|| unreadable("The URL has no host."))?
        .to_string();
    let port = parsed
        .port_or_known_default()
        .ok_or_else(|| unreadable("The URL has no port."))?;
    let literal = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .parse::<std::net::IpAddr>()
        .is_ok();
    // Resolve once, check every address, and connect only to the addresses that passed.
    let addrs = geo_net::resolve_checked(&host, Some(port), allow_private)
        .await
        .map_err(|e| match e {
            Refusal::Unresolved => unreadable("The URL's host could not be resolved."),
            Refusal::Private(_) => ApiError::unprocessable(
                "source_private_address",
                "The URL resolves to a private, loopback, link-local or metadata address, which is not allowed. Only hosts in GEO_ALLOW_PRIVATE_SOURCES may be reached there.",
            ),
        })?;
    let mut builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(600));
    if !literal {
        let sockets: Vec<std::net::SocketAddr> = addrs
            .iter()
            .map(|ip| std::net::SocketAddr::new(*ip, port))
            .collect();
        builder = builder.resolve_to_addrs(&host, &sockets);
    }
    let client = builder.build().map_err(|e| {
        tracing::error!(error = %e, "cannot build the HTTP client");
        ApiError::internal()
    })?;
    let mut res = client
        .get(url)
        .send()
        .await
        .map_err(|e| unreadable(format!("The URL could not be fetched: {e}")))?;
    let status = res.status();
    if status.is_redirection() {
        return Err(ApiError::unprocessable(
            "redirect_refused",
            "The URL redirects. Register the final URL instead; redirects are not followed.",
        ));
    }
    if !status.is_success() {
        return Err(unreadable(format!("The URL answered {status}.")));
    }
    if res.content_length().is_some_and(|n| n > max_bytes) {
        return Err(map_get(GetError::TooLarge));
    }
    let mut file = tokio::fs::File::create(dest)
        .await
        .map_err(|_| ApiError::internal())?;
    let mut total: u64 = 0;
    while let Some(chunk) = res
        .chunk()
        .await
        .map_err(|e| unreadable(format!("The download failed: {e}")))?
    {
        total += chunk.len() as u64;
        if total > max_bytes {
            return Err(map_get(GetError::TooLarge));
        }
        file.write_all(&chunk)
            .await
            .map_err(|_| ApiError::internal())?;
    }
    file.flush().await.map_err(|_| ApiError::internal())?;
    Ok(total)
}
