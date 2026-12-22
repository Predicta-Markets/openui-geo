//! Vector tiles for geo-server.
//!
//! Serves PMTiles files (local, S3 or HTTP) through martin-core's PMTiles source.
//! GeoParquet datasets are served through the PMTiles made at registration; DuckDB tiling
//! waits for geo-query. This crate never runs SQL that came from a request.

use std::path::{Component, Path};
use std::sync::Arc;

use martin_core::CacheZoomRange;
use martin_core::tiles::Source;
use martin_core::tiles::pmtiles::{NO_PMT_CACHE, PmtCacheInstance, PmtilesSource};
use martin_tile_utils::{Encoding, TileCoord};
use std::error::Error as StdError;
use std::net::SocketAddr;

use object_store::aws::AmazonS3Builder;
use object_store::client::{HttpClient, HttpConnector};
use object_store::http::HttpBuilder;
use object_store::{ClientOptions, ObjectStore};
use serde_json::{Value, json};

pub mod postgis;

#[derive(Debug, thiserror::Error)]
pub enum TileError {
    #[error("location is not allowed: {0}")]
    NotAllowed(String),
    /// The host of an http(s) location resolves to a private, loopback, link-local or metadata
    /// address (see `geo_net`). The message names no location.
    #[error(
        "the source resolves to a private, loopback, link-local or metadata address, which is not allowed"
    )]
    PrivateAddress,
    #[error("cannot open tile source: {0}")]
    Open(String),
    #[error("cannot read tile: {0}")]
    Read(String),
    #[error("unsupported tile encoding")]
    Encoding,
}

/// Where sources may be read from, and how to reach S3.
#[derive(Clone, Default)]
pub struct SourceSettings {
    /// A location must start with one of these. Empty means nothing is allowed.
    pub allowed_prefixes: Vec<String>,
    pub s3_endpoint: Option<String>,
    pub s3_bucket: Option<String>,
    pub s3_region: Option<String>,
    pub s3_access_key_id: Option<String>,
    pub s3_secret_access_key: Option<String>,
    /// Hosts that may resolve to a private address (`GEO_ALLOW_PRIVATE_SOURCES`).
    pub allow_private: geo_net::PrivateSources,
}

impl SourceSettings {
    fn allows(&self, location: &str) -> bool {
        if let Some(b) = &self.s3_bucket
            && location.starts_with(&format!("s3://{b}/"))
        {
            return true;
        }
        self.allowed_prefixes
            .iter()
            .any(|p| !p.is_empty() && location.starts_with(p.as_str()))
    }
}

/// An opened PMTiles source.
#[derive(Clone)]
pub struct TileSource {
    inner: Arc<PmtilesSource>,
    gzipped: bool,
}

/// One tile, always gzip-encoded MVT. `data` is empty when the tile does not exist.
pub struct TileData {
    pub data: Vec<u8>,
}

fn has_traversal(p: &str) -> bool {
    Path::new(p)
        .components()
        .any(|c| matches!(c, Component::ParentDir))
}

impl TileSource {
    /// Open the PMTiles file at `location` after checking it against the allowed prefixes.
    pub async fn open(id: &str, location: &str, s: &SourceSettings) -> Result<Self, TileError> {
        if !s.allows(location) || has_traversal(location) {
            return Err(TileError::NotAllowed(location.to_string()));
        }
        let cache = PmtCacheInstance::new_auto_id(martin_core::tiles::pmtiles::PmtCache::new(
            8 * 1024 * 1024,
            None,
            None,
        ));
        let _ = NO_PMT_CACHE;
        let zoom = CacheZoomRange::default();
        let open_err = |e: &dyn std::fmt::Display| TileError::Open(e.to_string());
        let src = if let Some(rest) = location.strip_prefix("s3://") {
            let (bucket, key) = rest
                .split_once('/')
                .ok_or_else(|| TileError::NotAllowed(location.into()))?;
            let mut b = AmazonS3Builder::new()
                .with_bucket_name(bucket)
                .with_allow_http(true);
            if let Some(v) = &s.s3_endpoint {
                b = b.with_endpoint(v);
            }
            b = b.with_region(s.s3_region.as_deref().unwrap_or("us-east-1"));
            if let (Some(k), Some(sec)) = (&s.s3_access_key_id, &s.s3_secret_access_key) {
                b = b.with_access_key_id(k).with_secret_access_key(sec);
            }
            let store: Box<dyn ObjectStore> = Box::new(b.build().map_err(|e| open_err(&e))?);
            PmtilesSource::new(cache, id.into(), store, key.to_string(), zoom).await
        } else if location.starts_with("http://") || location.starts_with("https://") {
            let u = url_split(location).ok_or_else(|| TileError::NotAllowed(location.into()))?;
            // The address is checked now, before any connection; the connector checks every
            // connection it opens after this. Neither message names the location.
            let parsed = reqwest::Url::parse(location)
                .map_err(|_| TileError::NotAllowed(location.into()))?;
            let host = parsed
                .host_str()
                .ok_or_else(|| TileError::NotAllowed(location.into()))?;
            let port = parsed
                .port_or_known_default()
                .ok_or_else(|| TileError::NotAllowed(location.into()))?;
            geo_net::resolve_checked(host, Some(port), &s.allow_private)
                .await
                .map_err(|e| match e {
                    geo_net::Refusal::Private(_) => TileError::PrivateAddress,
                    geo_net::Refusal::Unresolved => {
                        TileError::Open("the source host could not be resolved".into())
                    }
                })?;
            let store: Box<dyn ObjectStore> = Box::new(
                HttpBuilder::new()
                    .with_url(u.0)
                    .with_http_connector(CheckedConnector {
                        allow: s.allow_private.clone(),
                        allow_http: location.starts_with("http://"),
                    })
                    .build()
                    .map_err(|e| open_err(&e))?,
            );
            PmtilesSource::new(cache, id.into(), store, u.1, zoom).await
        } else {
            PmtilesSource::new_local(cache, id.into(), location, zoom).await
        }
        .map_err(|e| open_err(&e))?;
        let gzipped = match src.get_tile_info().encoding {
            Encoding::Gzip => true,
            Encoding::Uncompressed => false,
            _ => return Err(TileError::Encoding),
        };
        Ok(Self {
            inner: Arc::new(src),
            gzipped,
        })
    }

    pub fn min_zoom(&self) -> Option<u8> {
        self.inner.get_tilejson().minzoom
    }
    pub fn max_zoom(&self) -> Option<u8> {
        self.inner.get_tilejson().maxzoom
    }

    /// TileJSON 3.0 from the PMTiles header and metadata, with the given tile URL templates.
    pub fn tilejson(&self, name: &str, tiles: &[String]) -> Value {
        let tj = serde_json::to_value(self.inner.get_tilejson()).unwrap_or_else(|_| json!({}));
        let nums = |v: &Value| -> Option<Value> {
            match v {
                Value::Array(_) => Some(v.clone()),
                Value::String(s) => s
                    .split(',')
                    .map(|p| p.trim().parse::<f64>().ok().map(|f| json!(f)))
                    .collect::<Option<Vec<_>>>()
                    .map(Value::Array),
                _ => None,
            }
        };
        let mut out = json!({
            "tilejson": "3.0.0",
            "name": name,
            "scheme": "xyz",
            "format": "pbf",
            "tiles": tiles,
            "minzoom": tj["minzoom"],
            "maxzoom": tj["maxzoom"],
            "vector_layers": tj.get("vector_layers").cloned().unwrap_or_else(|| json!([])),
        });
        if let Some(b) = nums(&tj["bounds"]) {
            out["bounds"] = b;
        }
        if let Some(c) = nums(&tj["center"]) {
            out["center"] = c;
        }
        out
    }

    /// The gzip MVT bytes of a tile; empty when the tile is not in the file.
    pub async fn tile(&self, z: u8, x: u32, y: u32) -> Result<TileData, TileError> {
        let Some(c) = TileCoord::new_checked(z, x, y) else {
            return Ok(TileData { data: vec![] });
        };
        let raw = self
            .inner
            .get_tile(c, None)
            .await
            .map_err(|e| TileError::Read(e.to_string()))?;
        let raw: Vec<u8> = raw.to_vec();
        if raw.is_empty() || self.gzipped {
            return Ok(TileData { data: raw });
        }
        Ok(TileData { data: gzip(&raw) })
    }
}

/// Opened sources, kept so a file's header and directories are read once.
#[derive(Default)]
pub struct SourceCache(tokio::sync::Mutex<std::collections::HashMap<(String, String), TileSource>>);

impl SourceCache {
    pub async fn get(
        &self,
        id: &str,
        location: &str,
        s: &SourceSettings,
    ) -> Result<TileSource, TileError> {
        let key = (id.to_string(), location.to_string());
        let mut map = self.0.lock().await;
        if let Some(src) = map.get(&key) {
            return Ok(src.clone());
        }
        let src = TileSource::open(id, location, s).await?;
        map.retain(|(i, _), _| i != id);
        map.insert(key, src.clone());
        Ok(src)
    }

    /// Forget a dataset, for example after it is deleted.
    pub async fn forget(&self, id: &str) {
        self.0.lock().await.retain(|(i, _), _| i != id);
    }
}

pub fn gzip(bytes: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let _ = e.write_all(bytes);
    e.finish().unwrap_or_default()
}

/// Split `https://host/a/b.pmtiles` into (`https://host`, `a/b.pmtiles`).
/// The HTTP client for a remote PMTiles source. Redirects are off, so a redirect is an error and
/// is never followed. Every connection resolves its host through `CheckedResolver`, which refuses a
/// private address and returns only the addresses it checked, so the connection goes there.
#[derive(Debug)]
struct CheckedConnector {
    allow: geo_net::PrivateSources,
    /// `http://` is accepted only for a location that was written as `http://`.
    allow_http: bool,
}

impl HttpConnector for CheckedConnector {
    fn connect(&self, _options: &ClientOptions) -> object_store::Result<HttpClient> {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .https_only(!self.allow_http)
            .dns_resolver(std::sync::Arc::new(CheckedResolver {
                allow: self.allow.clone(),
            }))
            .build()
            .map_err(|e| object_store::Error::Generic {
                store: "HTTP",
                source: Box::new(e),
            })?;
        Ok(HttpClient::new(client))
    }
}

#[derive(Debug)]
struct CheckedResolver {
    allow: geo_net::PrivateSources,
}

impl reqwest::dns::Resolve for CheckedResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        let allow = self.allow.clone();
        Box::pin(async move {
            // The port is set by reqwest from the URL; the check is by host here.
            let ips = geo_net::resolve_checked(&host, None, &allow)
                .await
                .map_err(|e| Box::new(e) as Box<dyn StdError + Send + Sync>)?;
            let addrs: reqwest::dns::Addrs =
                Box::new(ips.into_iter().map(|ip| SocketAddr::new(ip, 0)));
            Ok(addrs)
        })
    }
}

fn url_split(u: &str) -> Option<(String, String)> {
    let (scheme, rest) = u.split_once("://")?;
    let (host, path) = rest.split_once('/')?;
    (!path.is_empty()).then(|| (format!("{scheme}://{host}"), path.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> String {
        let d = std::fs::canonicalize(format!("{}/../../../testdata", env!("CARGO_MANIFEST_DIR")))
            .unwrap();
        format!("{}/", d.display())
    }
    fn fixture() -> String {
        format!("{}wards_sample.pmtiles", dir())
    }
    fn settings() -> SourceSettings {
        SourceSettings {
            allowed_prefixes: vec![dir()],
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn header_values() {
        let s = TileSource::open("ds_w", &fixture(), &settings())
            .await
            .unwrap();
        assert_eq!(s.min_zoom(), Some(8));
        assert_eq!(s.max_zoom(), Some(12));
        let tj = s.tilejson("wards", &["http://x/{z}/{x}/{y}".into()]);
        assert_eq!(tj["bounds"][0], 36.65, "{tj}");
        assert_eq!(tj["vector_layers"][0]["id"], "wards");
        assert_eq!(tj["tiles"][0], "http://x/{z}/{x}/{y}");
    }

    #[tokio::test]
    async fn tile_inside_and_outside_zoom_range() {
        let s = TileSource::open("ds_w", &fixture(), &settings())
            .await
            .unwrap();
        // Nairobi at z8: x=153, y=125.
        let t = s.tile(8, 154, 128).await.unwrap();
        assert!(!t.data.is_empty());
        assert_eq!(&t.data[..2], &[0x1f, 0x8b]);
        assert!(s.tile(3, 4, 3).await.unwrap().data.is_empty());
    }

    /// Private, loopback, link-local, metadata and NAT64 literal hosts are refused when opened,
    /// before any connection. Each is on the prefix list, so only the address check refuses it.
    #[tokio::test]
    async fn private_http_locations_are_refused_before_any_connection() {
        for loc in [
            "http://10.0.0.1/x.pmtiles",
            "http://169.254.169.254/x.pmtiles",
            "https://127.0.0.1:9/x.pmtiles",
            "http://[::1]:9/x.pmtiles",
            "https://[::ffff:10.0.0.1]/x.pmtiles",
            "https://[64:ff9b::a9fe:a9fe]/x.pmtiles",
        ] {
            let mut s = settings();
            let (prefix, _) = loc.rsplit_once('/').unwrap();
            s.allowed_prefixes.push(format!("{prefix}/"));
            assert!(
                matches!(
                    TileSource::open("a", loc, &s).await,
                    Err(TileError::PrivateAddress)
                ),
                "{loc} should be refused"
            );
        }
    }

    #[test]
    fn refused_addresses_are_not_named_in_the_error() {
        let msg = TileError::PrivateAddress.to_string();
        assert!(msg.contains("private"), "{msg}");
        assert!(!msg.contains("10.0.0.1") && !msg.contains("http"), "{msg}");
    }

    /// The resolver every connection of a remote tile source goes through. A name that resolves to
    /// a non-public address is refused unless it is on the private-source list; when it is listed,
    /// the connection gets exactly the addresses `resolve_checked` returns. Uses `localhost` and IP
    /// literals only, so the test makes no external lookup.
    #[tokio::test]
    async fn checked_resolver_refuses_private_names_and_pins_allowed_ones() {
        use reqwest::dns::{Name, Resolve};
        use std::net::IpAddr;

        let refused = CheckedResolver {
            allow: geo_net::PrivateSources::default(),
        };
        let localhost: Name = "localhost".parse().unwrap();
        assert!(refused.resolve(localhost).await.is_err());
        let literal: Name = "127.0.0.1".parse().unwrap();
        assert!(refused.resolve(literal).await.is_err());

        let allow = geo_net::PrivateSources::parse(["localhost"]).unwrap();
        let allowed = CheckedResolver {
            allow: allow.clone(),
        };
        let localhost: Name = "localhost".parse().unwrap();
        let mut got: Vec<IpAddr> = allowed
            .resolve(localhost)
            .await
            .unwrap()
            .map(|sa| sa.ip())
            .collect();
        let mut checked = geo_net::resolve_checked("localhost", None, &allow)
            .await
            .unwrap();
        got.sort();
        checked.sort();
        assert!(!got.is_empty());
        assert_eq!(got, checked);
    }

    #[tokio::test]
    async fn disallowed_locations_are_refused() {
        let none = SourceSettings::default();
        assert!(matches!(
            TileSource::open("a", &fixture(), &none).await,
            Err(TileError::NotAllowed(_))
        ));
        let traversal = format!("{}x/../../etc/passwd", settings().allowed_prefixes[0]);
        assert!(matches!(
            TileSource::open("a", &traversal, &settings()).await,
            Err(TileError::NotAllowed(_))
        ));
    }
}
