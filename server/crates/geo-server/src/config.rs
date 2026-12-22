//! Configuration read from environment variables.
//!
//! `Config::from_lookup` takes a lookup function so tests never touch the process env.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::net::SocketAddr;
use std::path::PathBuf;

use serde::Deserialize;

/// One configured host token. Tokens are secrets: `Debug` never prints them.
#[derive(Clone, PartialEq, Eq)]
pub struct TokenEntry {
    pub host: String,
    pub token: String,
}

impl fmt::Debug for TokenEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokenEntry")
            .field("host", &self.host)
            .field("token", &"<redacted>")
            .finish()
    }
}

/// One named PostGIS connection (`GEO_PG_CONNECTIONS`, OUG-23). The URL logs in as a read-only role,
/// so it is a secret: `Debug` never prints the password.
#[derive(Clone, PartialEq, Eq)]
pub struct PgConnectionConfig {
    pub url: String,
    /// Default tile cache age in seconds for datasets on this connection.
    pub max_age: Option<u32>,
    /// Hosts (token hosts) that may use this connection (OUG-47): register datasets on it, and
    /// read through it datasets they own. `None` means every host.
    pub hosts: Option<BTreeSet<String>>,
}

impl PgConnectionConfig {
    /// Whether `host` may use this connection. No `hosts` list means every host may.
    pub fn allows_host(&self, host: &str) -> bool {
        match &self.hosts {
            None => true,
            Some(hosts) => hosts.contains(host),
        }
    }
}

impl fmt::Debug for PgConnectionConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PgConnectionConfig")
            .field("url", &redact_url(&self.url))
            .field("max_age", &self.max_age)
            .field("hosts", &self.hosts)
            .finish()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPgConnection {
    url: String,
    max_age: Option<u32>,
    hosts: Option<Vec<String>>,
}

/// Parse `{"name": {"url": "postgres://...", "max_age": 30, "hosts": ["levdex"]}}`. `hosts` is
/// optional; without it every host may use the connection. Error messages never echo a URL.
/// `hosts` is checked against the token hosts later, in `from_lookup`.
pub fn parse_pg_connections(raw: &str) -> Result<BTreeMap<String, PgConnectionConfig>, String> {
    let parsed: BTreeMap<String, RawPgConnection> = serde_json::from_str(raw).map_err(|e| {
        format!("must be a JSON object like {{\"name\": {{\"url\": \"postgres://...\"}}}}: {e}")
    })?;
    let mut out = BTreeMap::new();
    for (name, c) in parsed {
        if name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            return Err(format!(
                "connection name {name:?} must use lower case letters, digits and _"
            ));
        }
        if !(c.url.starts_with("postgres://") || c.url.starts_with("postgresql://"))
            || c.url.contains(char::is_whitespace)
        {
            return Err(format!(
                "connection {name:?} needs a postgres:// URL with no spaces"
            ));
        }
        if c.max_age.is_some_and(|m| !(1..=86_400).contains(&m)) {
            return Err(format!(
                "connection {name:?} has a max_age outside 1 to 86400 seconds"
            ));
        }
        let hosts = match c.hosts {
            None => None,
            Some(list) => {
                if list.is_empty() {
                    return Err(format!(
                        "connection {name:?} has an empty hosts list; leave hosts out to allow every host"
                    ));
                }
                let mut set = BTreeSet::new();
                for host in list {
                    if host.trim().is_empty() {
                        return Err(format!(
                            "connection {name:?} has an empty host name in hosts"
                        ));
                    }
                    if !set.insert(host.clone()) {
                        return Err(format!("connection {name:?} lists host {host:?} twice"));
                    }
                }
                Some(set)
            }
        };
        out.insert(
            name,
            PgConnectionConfig {
                url: c.url,
                max_age: c.max_age,
                hosts,
            },
        );
    }
    Ok(out)
}

/// Default largest boundary file, 256 MiB. Overridden by `GEO_BOUNDARY_MAX_BYTES`.
pub const DEFAULT_BOUNDARY_MAX_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Clone, Default)]
pub struct S3Config {
    pub endpoint_url: Option<String>,
    pub bucket: Option<String>,
    pub region: Option<String>,
    pub access_key_id: Option<String>,
    pub secret_access_key: Option<String>,
}

impl fmt::Debug for S3Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("S3Config")
            .field("endpoint_url", &self.endpoint_url)
            .field("bucket", &self.bucket)
            .field("region", &self.region)
            .field(
                "access_key_id",
                &self.access_key_id.as_ref().map(|_| "<redacted>"),
            )
            .field(
                "secret_access_key",
                &self.secret_access_key.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

#[derive(Clone)]
pub struct Config {
    pub bind: SocketAddr,
    pub tokens: Vec<TokenEntry>,
    pub database_url: String,
    pub s3: S3Config,
    /// Sidecar base URL, reached only by geo-server. Never sent to clients.
    pub raster_url: Option<String>,
    /// Public base URL of geo-server, used in TileJSON `tiles`, without a trailing slash.
    /// Optional at startup: vector TileJSON then uses the request `Host` header, raster TileJSON
    /// answers 503.
    pub public_url: Option<String>,
    pub query_max_rows: u32,
    pub query_timeout_ms: u64,
    /// Per-host rate limits, off when 0 (`ratelimit.rs`): API requests per minute, tile requests per
    /// minute (its own bucket), and wall-clock seconds of guarded query per minute.
    pub rate_limit_rpm: u32,
    pub rate_limit_tile_rpm: u32,
    pub rate_limit_query_seconds: u32,
    /// Cost guard: a query whose planner row estimate is above this is refused (0 = no guard).
    /// `GEO_QUERY_MAX_ESTIMATED_ROWS`; the default is high so ordinary queries pass.
    pub query_max_estimated_rows: u64,
    pub projection_ttl_days: u32,
    pub allowed_source_prefixes: Vec<String>,
    /// Hosts that may resolve to a private, loopback, link-local or metadata address, for every
    /// server-side fetch (`GEO_ALLOW_PRIVATE_SOURCES`). Empty by default; the prefix list grants nothing.
    pub allow_private_sources: geo_net::PrivateSources,
    /// Exact origins allowed to call geo-server from a browser. Empty means none.
    pub cors_origins: Vec<String>,
    /// Seconds between expiry runs; 0 turns the job off.
    pub expiry_interval_secs: u64,
    /// Largest projection file accepted, in bytes (`GEO_PROJECTION_MAX_BYTES`).
    pub projection_max_bytes: u64,
    /// Most rows in a projection file (`GEO_PROJECTION_MAX_ROWS`).
    pub projection_max_rows: usize,
    /// Longest `ttl_days` a request may ask for (`GEO_PROJECTION_TTL_MAX_DAYS`).
    pub projection_ttl_max_days: u32,
    /// Root for local geometry_ref files (`GEO_LOCAL_DATA_DIR`). Unset: no local reads.
    pub local_data_dir: Option<PathBuf>,
    /// Uploads larger than this are converted as a background job (`202`).
    pub async_threshold_bytes: u64,
    /// Largest upload, and largest remote object read for registration by URL.
    pub max_upload_bytes: u64,
    /// Each GDAL process is killed after this many seconds.
    pub gdal_timeout_secs: u64,
    /// HMAC key for signed tile URLs. A secret: `Debug` never prints it.
    pub tile_signing_secret: String,
    /// How long a signed tile URL stays valid.
    pub tile_sig_ttl_secs: u64,
    /// Zonal statistics: the most zones one run may cover (`GEO_RASTER_STATS_MAX_ZONES`).
    pub raster_stats_max_zones: u64,
    /// Zonal statistics: seconds one run may take (`GEO_RASTER_STATS_TIMEOUT_SECS`). The sidecar
    /// stops at the same limit; geo-server waits a few seconds longer for its answer.
    pub raster_stats_timeout_secs: u64,
    /// Directory with the pre-installed DuckDB spatial extension (`GEO_DUCKDB_EXTENSION_DIR`).
    pub duckdb_extension_dir: Option<String>,
    /// Where materialized query results are written (`GEO_QUERY_DERIVED_DIR`).
    pub query_derived_dir: String,
    /// Days a materialized result lives unless pinned.
    pub query_derived_ttl_days: u32,
    /// Where `s3://` dataset files are copied so a query can read them (`GEO_QUERY_CACHE_DIR`).
    pub query_cache_dir: String,
    /// Largest file copied into the query cache, in bytes (`GEO_QUERY_CACHE_MAX_FILE_BYTES`).
    pub query_cache_max_file_bytes: u64,
    /// Most the query cache holds, in bytes; the oldest copies go first (`GEO_QUERY_CACHE_MAX_BYTES`).
    pub query_cache_max_bytes: u64,
    /// Seconds a cached copy is used before the file is read again (`GEO_QUERY_CACHE_TTL_SECS`).
    pub query_cache_ttl_secs: u64,
    /// Work directory for uploads and fetched files; each request gets its own folder under it.
    pub scratch_dir: PathBuf,
    /// Largest boundary file accepted, in bytes.
    pub boundary_max_bytes: u64,
    /// Seconds allowed for one boundary fetch, GDAL run or upload.
    pub ingest_timeout_secs: u64,
    /// The GDAL program that reads and writes boundary files (`GEO_OGR2OGR`).
    pub ogr2ogr: String,
    /// Local directory for boundary GeoParquet copies, read by spatial joins
    /// (`GEO_BOUNDARY_GEOMETRY_DIR`). Must be on storage that survives a restart.
    pub boundary_geometry_dir: PathBuf,
    /// Named PostGIS connections for live sources, from `GEO_PG_CONNECTIONS`. Clients name one;
    /// they never pass a URL.
    pub pg_connections: BTreeMap<String, PgConnectionConfig>,
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("bind", &self.bind)
            .field("tokens", &self.tokens)
            .field("database_url", &redact_url(&self.database_url))
            .field("s3", &self.s3)
            .field("raster_url", &self.raster_url)
            .field("public_url", &self.public_url)
            .field("query_max_rows", &self.query_max_rows)
            .field("query_timeout_ms", &self.query_timeout_ms)
            .field("query_max_estimated_rows", &self.query_max_estimated_rows)
            .field("rate_limit_rpm", &self.rate_limit_rpm)
            .field("rate_limit_tile_rpm", &self.rate_limit_tile_rpm)
            .field("rate_limit_query_seconds", &self.rate_limit_query_seconds)
            .field("projection_ttl_days", &self.projection_ttl_days)
            .field("allowed_source_prefixes", &self.allowed_source_prefixes)
            .field("allow_private_sources", &self.allow_private_sources)
            .field("cors_origins", &self.cors_origins)
            .field("expiry_interval_secs", &self.expiry_interval_secs)
            .field("projection_max_bytes", &self.projection_max_bytes)
            .field("projection_max_rows", &self.projection_max_rows)
            .field("projection_ttl_max_days", &self.projection_ttl_max_days)
            .field("local_data_dir", &self.local_data_dir)
            .field("async_threshold_bytes", &self.async_threshold_bytes)
            .field("max_upload_bytes", &self.max_upload_bytes)
            .field("gdal_timeout_secs", &self.gdal_timeout_secs)
            .field("tile_signing_secret", &"<redacted>")
            .field("tile_sig_ttl_secs", &self.tile_sig_ttl_secs)
            .field("raster_stats_max_zones", &self.raster_stats_max_zones)
            .field("raster_stats_timeout_secs", &self.raster_stats_timeout_secs)
            .field("duckdb_extension_dir", &self.duckdb_extension_dir)
            .field("query_derived_dir", &self.query_derived_dir)
            .field("query_derived_ttl_days", &self.query_derived_ttl_days)
            .field("query_cache_dir", &self.query_cache_dir)
            .field(
                "query_cache_max_file_bytes",
                &self.query_cache_max_file_bytes,
            )
            .field("query_cache_max_bytes", &self.query_cache_max_bytes)
            .field("query_cache_ttl_secs", &self.query_cache_ttl_secs)
            .field("scratch_dir", &self.scratch_dir)
            .field("boundary_max_bytes", &self.boundary_max_bytes)
            .field("ingest_timeout_secs", &self.ingest_timeout_secs)
            .field("boundary_geometry_dir", &self.boundary_geometry_dir)
            .field("pg_connections", &self.pg_connections)
            .finish()
    }
}

/// Replace the password in `scheme://user:password@host/db` with `<redacted>`.
fn redact_url(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return "<redacted>".to_string();
    };
    let Some((auth, host)) = rest.rsplit_once('@') else {
        return url.to_string();
    };
    match auth.split_once(':') {
        Some((user, _)) => format!("{scheme}://{user}:<redacted>@{host}"),
        None => url.to_string(),
    }
}

/// Every problem found in the environment, reported together.
#[derive(Debug, thiserror::Error)]
#[error("invalid configuration:\n{}", .problems.iter().map(|p| format!("  - {p}")).collect::<Vec<_>>().join("\n"))]
pub struct ConfigError {
    pub problems: Vec<String>,
}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    /// Whether a live-source dataset owned by `owner_host` on `connection` may still be served
    /// (OUG-47). Checked on every read, so a scope tightened later covers earlier registrations.
    /// It reads the config, not the pool map: a connection's pool exists whatever its scope.
    pub fn connection_serves(&self, connection: &str, owner_host: &str) -> bool {
        self.pg_connections
            .get(connection)
            .is_some_and(|c| c.allows_host(owner_host))
    }

    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let mut problems = Vec::new();
        let get = |k: &str| {
            get(k)
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };

        let mut required = |name: &str| {
            let v = get(name);
            if v.is_none() {
                problems.push(format!("{name} is required but not set"));
            }
            v
        };
        let bind_raw = required("GEO_SERVER_BIND");
        let token_raw = required("GEO_SERVER_TOKEN");
        let database_url = required("GEO_DATABASE_URL");
        let tile_signing_secret = required("GEO_TILE_SIGNING_SECRET");

        let bind = bind_raw.and_then(|v| match v.parse::<SocketAddr>() {
            Ok(a) => Some(a),
            Err(_) => {
                problems.push(format!(
                    "GEO_SERVER_BIND must look like 0.0.0.0:8080, got {v:?}"
                ));
                None
            }
        });
        let tokens = token_raw
            .map(|v| match parse_tokens(&v) {
                Ok(t) => t,
                Err(e) => {
                    problems.push(format!("GEO_SERVER_TOKEN: {e}"));
                    Vec::new()
                }
            })
            .unwrap_or_default();

        let mut number = |name: &str, default: u64| -> u64 {
            match get(name) {
                None => default,
                Some(v) => match v.parse::<u64>() {
                    Ok(n) if n > 0 => n,
                    _ => {
                        problems.push(format!("{name} must be a positive whole number, got {v:?}"));
                        default
                    }
                },
            }
        };
        let query_max_rows = number("GEO_QUERY_MAX_ROWS", 5000).min(u32::MAX as u64) as u32;
        let query_timeout_ms = number("GEO_QUERY_TIMEOUT_MS", 10_000);
        let query_max_estimated_rows = number("GEO_QUERY_MAX_ESTIMATED_ROWS", 100_000_000);
        let rate_limit_rpm = number("GEO_RATE_LIMIT_RPM", 0).min(u32::MAX as u64) as u32;
        let rate_limit_tile_rpm = number("GEO_RATE_LIMIT_TILE_RPM", 0).min(u32::MAX as u64) as u32;
        let rate_limit_query_seconds =
            number("GEO_RATE_LIMIT_QUERY_SECONDS", 0).min(u32::MAX as u64) as u32;
        let projection_ttl_days = number("GEO_PROJECTION_TTL_DAYS", 7).min(u32::MAX as u64) as u32;
        let projection_ttl_max_days =
            number("GEO_PROJECTION_TTL_MAX_DAYS", 365).min(u32::MAX as u64) as u32;
        let projection_max_bytes = number("GEO_PROJECTION_MAX_BYTES", 64 * 1024 * 1024);
        let projection_max_rows = number("GEO_PROJECTION_MAX_ROWS", 1_000_000) as usize;
        let async_threshold_bytes = number("GEO_ASYNC_THRESHOLD_BYTES", 52_428_800);
        let max_upload_bytes = number("GEO_MAX_UPLOAD_BYTES", 524_288_000);
        let gdal_timeout_secs = number("GEO_GDAL_TIMEOUT_SECS", 300);
        let tile_sig_ttl_secs = number("GEO_TILE_SIG_TTL_SECS", 3600);
        let raster_stats_max_zones = number("GEO_RASTER_STATS_MAX_ZONES", 5000);
        let raster_stats_timeout_secs = number("GEO_RASTER_STATS_TIMEOUT_SECS", 60);
        let query_derived_ttl_days =
            number("GEO_QUERY_DERIVED_TTL_DAYS", 7).min(u32::MAX as u64) as u32;
        let query_cache_max_file_bytes = number("GEO_QUERY_CACHE_MAX_FILE_BYTES", 536_870_912);
        let query_cache_max_bytes = number("GEO_QUERY_CACHE_MAX_BYTES", 2_147_483_648);
        let query_cache_ttl_secs = number("GEO_QUERY_CACHE_TTL_SECS", 3600);
        let boundary_max_bytes = number("GEO_BOUNDARY_MAX_BYTES", DEFAULT_BOUNDARY_MAX_BYTES);
        let ingest_timeout_secs = number("GEO_INGEST_TIMEOUT", 600);
        if projection_ttl_days > projection_ttl_max_days {
            problems.push(format!(
                "GEO_PROJECTION_TTL_DAYS ({projection_ttl_days}) is above GEO_PROJECTION_TTL_MAX_DAYS ({projection_ttl_max_days})"
            ));
        }
        let local_data_dir = match get("GEO_LOCAL_DATA_DIR") {
            None => None,
            Some(v) if std::path::Path::new(&v).is_absolute() => Some(PathBuf::from(v)),
            Some(v) => {
                problems.push(format!(
                    "GEO_LOCAL_DATA_DIR must be an absolute path, got {v:?}"
                ));
                None
            }
        };
        if async_threshold_bytes > max_upload_bytes {
            problems.push(format!(
                "GEO_ASYNC_THRESHOLD_BYTES ({async_threshold_bytes}) must not be greater than GEO_MAX_UPLOAD_BYTES ({max_upload_bytes})"
            ));
        }
        if query_cache_max_file_bytes > query_cache_max_bytes {
            problems.push(format!(
                "GEO_QUERY_CACHE_MAX_FILE_BYTES ({query_cache_max_file_bytes}) must not be greater than GEO_QUERY_CACHE_MAX_BYTES ({query_cache_max_bytes})"
            ));
        }
        let scratch_dir = get("GEO_SCRATCH_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("geo-server"));

        let expiry_interval_secs = match get("GEO_EXPIRY_INTERVAL_SECS") {
            None => 300,
            Some(v) => v.parse::<u64>().unwrap_or_else(|_| {
                problems.push(format!(
                    "GEO_EXPIRY_INTERVAL_SECS must be a whole number (0 turns it off), got {v:?}"
                ));
                300
            }),
        };

        let list = |name: &str| -> Vec<String> {
            get(name)
                .map(|v| {
                    v.split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default()
        };
        let allowed_source_prefixes: Vec<String> = list("GEO_ALLOWED_SOURCE_PREFIXES")
            .into_iter()
            .filter_map(|p| match validate_prefix(&p) {
                Ok(normalised) => Some(normalised),
                Err(e) => {
                    problems.push(format!("GEO_ALLOWED_SOURCE_PREFIXES: {e}"));
                    None
                }
            })
            .collect();
        let allow_private_sources =
            match geo_net::PrivateSources::parse(list("GEO_ALLOW_PRIVATE_SOURCES")) {
                Ok(p) => p,
                Err(e) => {
                    problems.push(format!("GEO_ALLOW_PRIVATE_SOURCES: {e}"));
                    geo_net::PrivateSources::default()
                }
            };
        let s3_bucket = get("GEO_S3_BUCKET");
        let s3_keys = (get("AWS_ACCESS_KEY_ID"), get("AWS_SECRET_ACCESS_KEY"));
        if s3_bucket.is_some() && (s3_keys.0.is_none() || s3_keys.1.is_none()) {
            problems.push(
                "GEO_S3_BUCKET is set, so AWS_ACCESS_KEY_ID and AWS_SECRET_ACCESS_KEY are required"
                    .into(),
            );
        }
        if s3_bucket.is_none()
            && let Some(p) = allowed_source_prefixes
                .iter()
                .find(|p| p.starts_with("s3://"))
        {
            problems.push(format!(
                "GEO_ALLOWED_SOURCE_PREFIXES: {p} is an s3:// prefix, so GEO_S3_BUCKET and the \
                 AWS keys are required to read it"
            ));
        }
        let cors_origins = list("GEO_CORS_ORIGINS");
        for o in &cors_origins {
            if let Err(e) = validate_origin(o) {
                problems.push(format!("GEO_CORS_ORIGINS: {e}"));
            }
        }

        let public_url = get("GEO_PUBLIC_URL");
        if let Some(Err(e)) = public_url.as_deref().map(validate_public_url) {
            problems.push(format!("GEO_PUBLIC_URL: {e}"));
        }

        let pg_connections = match get("GEO_PG_CONNECTIONS") {
            None => BTreeMap::new(),
            Some(v) => parse_pg_connections(&v).unwrap_or_else(|e| {
                problems.push(format!("GEO_PG_CONNECTIONS {e}"));
                BTreeMap::new()
            }),
        };
        // Every host a connection lists must hold a token (a bare token's host is `default`). An
        // empty `tokens` means GEO_SERVER_TOKEN already failed, so there is nothing to check against.
        if !tokens.is_empty() {
            for (name, c) in &pg_connections {
                for host in c.hosts.iter().flatten() {
                    if !tokens.iter().any(|t| &t.host == host) {
                        problems.push(format!(
                            "GEO_PG_CONNECTIONS: connection {name:?} lists host {host:?}, which has no token in GEO_SERVER_TOKEN"
                        ));
                    }
                }
            }
        }

        if !problems.is_empty() {
            return Err(ConfigError { problems });
        }
        Ok(Config {
            bind: bind.expect("checked above"),
            tokens,
            database_url: database_url.expect("checked above"),
            s3: S3Config {
                endpoint_url: get("GEO_S3_ENDPOINT_URL"),
                bucket: s3_bucket,
                region: get("GEO_S3_REGION"),
                access_key_id: s3_keys.0,
                secret_access_key: s3_keys.1,
            },
            raster_url: get("GEO_RASTER_URL"),
            public_url: public_url.map(|u| u.trim_end_matches('/').to_string()),
            query_max_rows,
            query_timeout_ms,
            query_max_estimated_rows,
            rate_limit_rpm,
            rate_limit_tile_rpm,
            rate_limit_query_seconds,
            projection_ttl_days,
            allowed_source_prefixes,
            allow_private_sources,
            cors_origins,
            expiry_interval_secs,
            projection_max_bytes,
            projection_max_rows,
            projection_ttl_max_days,
            local_data_dir,
            async_threshold_bytes,
            max_upload_bytes,
            gdal_timeout_secs,
            tile_signing_secret: tile_signing_secret.expect("checked above"),
            tile_sig_ttl_secs,
            raster_stats_max_zones,
            raster_stats_timeout_secs,
            duckdb_extension_dir: get("GEO_DUCKDB_EXTENSION_DIR"),
            query_derived_dir: get("GEO_QUERY_DERIVED_DIR")
                .unwrap_or_else(|| "./data/derived".into()),
            query_derived_ttl_days,
            query_cache_dir: get("GEO_QUERY_CACHE_DIR")
                .unwrap_or_else(|| "./data/query-cache".into()),
            query_cache_max_file_bytes,
            query_cache_max_bytes,
            query_cache_ttl_secs,
            scratch_dir,
            boundary_max_bytes,
            ingest_timeout_secs,
            ogr2ogr: get("GEO_OGR2OGR").unwrap_or_else(|| "ogr2ogr".into()),
            boundary_geometry_dir: get("GEO_BOUNDARY_GEOMETRY_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("./data/boundary-geometry")),
            pg_connections,
        })
    }

    /// Managed storage for tiles, when the bucket and both keys are set. Otherwise `None`, and
    /// registrations that need storage answer 503.
    pub fn managed_storage(&self) -> Option<geo_registry::S3Settings> {
        Some(geo_registry::S3Settings {
            endpoint_url: self.s3.endpoint_url.clone(),
            bucket: self.s3.bucket.clone()?,
            region: self.s3.region.clone().unwrap_or_else(|| "us-east-1".into()),
            access_key_id: self.s3.access_key_id.clone()?,
            secret_access_key: self.s3.secret_access_key.clone()?,
        })
    }

    /// What a boundary registration needs: the database, GDAL and the fetch rules.
    pub fn register_config(&self) -> geo_registry::boundary_register::RegisterConfig {
        use geo_registry::boundary_fetch::FetchConfig;
        use geo_registry::boundary_ingest::IngestConfig;
        let timeout = std::time::Duration::from_secs(self.ingest_timeout_secs);
        geo_registry::boundary_register::RegisterConfig {
            ingest: IngestConfig {
                database_url: self.database_url.clone(),
                ogr2ogr: self.ogr2ogr.clone(),
                timeout,
            },
            fetch: FetchConfig {
                allowed_prefixes: self.allowed_source_prefixes.clone(),
                allow_private: self.allow_private_sources.clone(),
                s3: self.managed_storage(),
                max_bytes: self.boundary_max_bytes,
                timeout,
            },
            geometry_dir: self.boundary_geometry_dir.clone(),
        }
    }
}

/// Check one `GEO_ALLOWED_SOURCE_PREFIXES` entry and return it normalised to end in `/`.
/// An absolute local directory (for PMTiles tile sources) is accepted without dot segments.
/// `s3://`, `https://` and `http://` are accepted (boundary registration may read an `http://`
/// prefix; dataset registration by URL refuses `http://` URLs whatever the allowlist says). The
/// host (or bucket) must be exact and may not carry userinfo; the prefix may not carry a query,
/// a fragment, dot segments or characters a URL parser rewrites. The result is the prefix as the
/// WHATWG URL parser serialises it, the same form the URL guard matches against.
pub fn validate_prefix(raw: &str) -> Result<String, String> {
    if raw
        .chars()
        .any(|c| c == '\\' || c.is_whitespace() || c.is_control())
    {
        return Err(format!(
            "{raw:?} may not contain backslashes, spaces or control characters"
        ));
    }
    // An absolute local directory, for PMTiles tile sources on the server's disk. Registration
    // by URL and boundary registration parse a URL scheme first, so they never match it.
    if raw.starts_with('/') {
        if raw.split('/').any(|seg| seg == "." || seg == "..") {
            return Err(format!("{raw:?} may not contain dot segments"));
        }
        return Ok(raw.trim_end_matches('/').to_string() + "/");
    }
    let (scheme, rest) = if let Some(r) = raw.strip_prefix("s3://") {
        ("s3", r)
    } else if let Some(r) = raw.strip_prefix("https://") {
        ("https", r)
    } else if let Some(r) = raw.strip_prefix("http://") {
        ("http", r)
    } else {
        return Err(format!(
            "{raw:?} must be an absolute path or start with s3://, https:// or http://"
        ));
    };
    if raw.contains('?') || raw.contains('#') {
        return Err(format!("{raw:?} may not contain a query or a fragment"));
    }
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    if authority.is_empty() {
        return Err(format!("{raw:?} has no host or bucket"));
    }
    if authority.contains('@') {
        return Err(format!("{raw:?} may not contain userinfo"));
    }
    if path.split('/').any(|seg| {
        let lower = seg.to_ascii_lowercase();
        seg == "." || seg == ".." || ["%2e", "%2f", "%5c"].iter().any(|e| lower.contains(e))
    }) {
        return Err(format!("{raw:?} may not contain dot segments"));
    }
    // Hosts compare case-insensitively; the URL guard matches the parsed, lower-cased form.
    let authority = if scheme == "s3" {
        authority.to_string()
    } else {
        authority.to_ascii_lowercase()
    };
    let expected = format!("{scheme}://{authority}/{path}")
        .trim_end_matches('/')
        .to_string()
        + "/";
    match reqwest::Url::parse(&expected) {
        Ok(u) if u.as_str() == expected => Ok(expected),
        _ => Err(format!(
            "{raw:?} is not a canonical URL prefix (no default port, encoded host or rewritten characters)"
        )),
    }
}

/// An http or https base URL, optionally with a path, with no query or fragment.
fn validate_public_url(u: &str) -> Result<(), String> {
    let ok = (u.starts_with("http://") || u.starts_with("https://"))
        && u.split_once("://")
            .is_some_and(|(_, rest)| !rest.is_empty() && !rest.starts_with('/'))
        && !u.contains(['?', '#', ' ']);
    if ok {
        Ok(())
    } else {
        Err(format!(
            "{u:?} is not a base URL (expected http:// or https:// with a host, for example https://geo.example.com)"
        ))
    }
}

fn validate_origin(o: &str) -> Result<(), String> {
    if o == "*" {
        return Err(
            "'*' is not allowed; list exact origins such as https://app.example.com".into(),
        );
    }
    let ok = (o.starts_with("http://") || o.starts_with("https://"))
        && !o.ends_with('/')
        && o.split_once("://")
            .is_some_and(|(_, h)| !h.is_empty() && !h.contains('/'));
    if ok {
        Ok(())
    } else {
        Err(format!(
            "{o:?} is not an origin (expected scheme://host[:port] without a path)"
        ))
    }
}

/// Parse `host=token,other=token2` or a bare token (host `default`).
/// Splits on the first `=` only; tokens must not contain commas.
pub fn parse_tokens(raw: &str) -> Result<Vec<TokenEntry>, String> {
    let mut out: Vec<TokenEntry> = Vec::new();
    for part in raw.split(',') {
        let part = part.trim();
        if part.is_empty() {
            return Err("empty entry (check for a stray comma)".into());
        }
        let (host, token) = match part.split_once('=') {
            Some((h, t)) => (h.trim(), t.trim()),
            None => ("default", part),
        };
        if host.is_empty() {
            return Err("an entry has an empty host name before '='".into());
        }
        if token.is_empty() {
            return Err(format!("host {host:?} has an empty token"));
        }
        if out.iter().any(|e| e.host == host) {
            return Err(format!("host {host:?} appears twice"));
        }
        if out.iter().any(|e| e.token == token) {
            return Err("the same token is used for two hosts".into());
        }
        out.push(TokenEntry {
            host: host.to_string(),
            token: token.to_string(),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn lookup(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let m: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |k| m.get(k).cloned()
    }

    const BASE: &[(&str, &str)] = &[
        ("GEO_SERVER_BIND", "127.0.0.1:8080"),
        ("GEO_SERVER_TOKEN", "secret-one"),
        ("GEO_DATABASE_URL", "postgres://geo:hunter2@db:5432/geo"),
        ("GEO_TILE_SIGNING_SECRET", "sign-secret-value"),
    ];

    #[test]
    fn config_lists_every_missing_value() {
        let err = Config::from_lookup(lookup(&[])).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("GEO_SERVER_BIND"));
        assert!(msg.contains("GEO_SERVER_TOKEN"));
        assert!(msg.contains("GEO_DATABASE_URL"));
        assert!(msg.contains("GEO_TILE_SIGNING_SECRET"));
        assert_eq!(err.problems.len(), 4);
    }

    #[test]
    fn config_applies_defaults() {
        let c = Config::from_lookup(lookup(BASE)).unwrap();
        assert_eq!(c.query_max_rows, 5000);
        assert_eq!(c.query_timeout_ms, 10_000);
        assert_eq!(c.query_max_estimated_rows, 100_000_000);
        assert_eq!(
            (
                c.rate_limit_rpm,
                c.rate_limit_tile_rpm,
                c.rate_limit_query_seconds
            ),
            (0, 0, 0)
        );
        assert_eq!(c.projection_ttl_days, 7);
        assert!(c.allowed_source_prefixes.is_empty());
        assert!(c.cors_origins.is_empty());
        assert_eq!(c.tokens[0].host, "default");
        assert_eq!(c.expiry_interval_secs, 300);
        assert_eq!(c.tile_sig_ttl_secs, 3600);
        assert!(!format!("{c:?}").contains("sign-secret-value"));
    }

    #[test]
    fn config_reads_boundary_ingest_settings() {
        let c = Config::from_lookup(lookup(BASE)).unwrap();
        assert_eq!(c.boundary_max_bytes, 256 * 1024 * 1024);
        assert_eq!(c.ingest_timeout_secs, 600);
        assert!(c.scratch_dir.ends_with("geo-server"));
        assert!(c.managed_storage().is_none(), "no bucket or keys set");

        let mut pairs = BASE.to_vec();
        pairs.push(("GEO_BOUNDARY_MAX_BYTES", "4194304"));
        pairs.push(("GEO_INGEST_TIMEOUT", "30"));
        pairs.push(("GEO_SCRATCH_DIR", "/srv/scratch"));
        pairs.push(("GEO_S3_BUCKET", "openui-geo"));
        pairs.push(("AWS_ACCESS_KEY_ID", "k"));
        pairs.push(("AWS_SECRET_ACCESS_KEY", "s"));
        let c = Config::from_lookup(lookup(&pairs)).unwrap();
        assert_eq!(c.boundary_max_bytes, 4 * 1024 * 1024);
        assert_eq!(c.ingest_timeout_secs, 30);
        assert_eq!(c.scratch_dir, std::path::PathBuf::from("/srv/scratch"));
        let s = c.managed_storage().expect("bucket and keys set");
        assert_eq!(
            (s.bucket.as_str(), s.region.as_str()),
            ("openui-geo", "us-east-1")
        );
    }

    #[test]
    fn config_rejects_a_zero_boundary_limit() {
        let mut pairs = BASE.to_vec();
        pairs.push(("GEO_BOUNDARY_MAX_BYTES", "0"));
        let err = Config::from_lookup(lookup(&pairs)).unwrap_err();
        assert!(err.to_string().contains("GEO_BOUNDARY_MAX_BYTES"));
    }

    #[test]
    fn private_sources_are_empty_by_default_and_validated() {
        let c = Config::from_lookup(lookup(BASE)).unwrap();
        assert!(c.allow_private_sources.is_empty());
        let mut pairs = BASE.to_vec();
        pairs.push(("GEO_ALLOW_PRIVATE_SOURCES", "rustfs:9000,[::1]:8080"));
        let c = Config::from_lookup(lookup(&pairs)).unwrap();
        assert!(c.allow_private_sources.allows("rustfs", Some(9000)));
        // The prefix list grants nothing: only this list does.
        assert!(!c.allow_private_sources.allows("169.254.169.254", None));
        let mut pairs = BASE.to_vec();
        pairs.push(("GEO_ALLOW_PRIVATE_SOURCES", "http://rustfs:9000"));
        let err = Config::from_lookup(lookup(&pairs)).unwrap_err();
        assert!(
            err.to_string().contains("GEO_ALLOW_PRIVATE_SOURCES"),
            "{err}"
        );
    }

    #[test]
    fn query_cost_guard_has_a_high_default() {
        let c = Config::from_lookup(lookup(BASE)).unwrap();
        assert_eq!(c.query_max_estimated_rows, 100_000_000);
        let mut pairs = BASE.to_vec();
        pairs.push(("GEO_QUERY_MAX_ESTIMATED_ROWS", "5000"));
        assert_eq!(
            Config::from_lookup(lookup(&pairs))
                .unwrap()
                .query_max_estimated_rows,
            5000
        );
    }

    #[test]
    fn config_parses_expiry_interval() {
        let mut pairs = BASE.to_vec();
        pairs.push(("GEO_EXPIRY_INTERVAL_SECS", "0"));
        assert_eq!(
            Config::from_lookup(lookup(&pairs))
                .unwrap()
                .expiry_interval_secs,
            0
        );
        let mut pairs = BASE.to_vec();
        pairs.push(("GEO_EXPIRY_INTERVAL_SECS", "soon"));
        assert!(Config::from_lookup(lookup(&pairs)).is_err());
    }

    #[test]
    fn config_rejects_bad_values() {
        let mut pairs = BASE.to_vec();
        pairs.push(("GEO_QUERY_MAX_ROWS", "lots"));
        pairs.push(("GEO_CORS_ORIGINS", "*"));
        let err = Config::from_lookup(lookup(&pairs)).unwrap_err();
        assert_eq!(err.problems.len(), 2, "{err}");
    }

    #[test]
    fn config_parses_cors_and_prefixes() {
        let mut pairs = BASE.to_vec();
        pairs.push((
            "GEO_CORS_ORIGINS",
            "https://a.example, http://localhost:5173",
        ));
        pairs.push((
            "GEO_ALLOWED_SOURCE_PREFIXES",
            "s3://b/,https://x/,/srv/tiles",
        ));
        pairs.push(("GEO_S3_BUCKET", "openui-geo"));
        pairs.push(("AWS_ACCESS_KEY_ID", "k"));
        pairs.push(("AWS_SECRET_ACCESS_KEY", "s"));
        let c = Config::from_lookup(lookup(&pairs)).unwrap();
        assert_eq!(
            c.cors_origins,
            ["https://a.example", "http://localhost:5173"]
        );
        assert_eq!(
            c.allowed_source_prefixes,
            ["s3://b/", "https://x/", "/srv/tiles/"]
        );
    }

    #[test]
    fn tokens_bare_and_named() {
        let t = parse_tokens("abc").unwrap();
        assert_eq!(
            (t[0].host.as_str(), t[0].token.as_str()),
            ("default", "abc")
        );
        let t = parse_tokens("levdex=abc, other=def").unwrap();
        assert_eq!(t.len(), 2);
        assert_eq!(t[1].host, "other");
    }

    #[test]
    fn tokens_split_on_first_equals() {
        let t = parse_tokens("levdex=ab=cd==").unwrap();
        assert_eq!(t[0].token, "ab=cd==");
    }

    #[test]
    fn tokens_reject_duplicates_and_empties() {
        assert!(parse_tokens("a=x,a=y").is_err());
        assert!(parse_tokens("a=x,b=x").is_err());
        assert!(parse_tokens("a=").is_err());
        assert!(parse_tokens("=x").is_err());
        assert!(parse_tokens("a=x,,b=y").is_err());
    }

    #[test]
    fn config_applies_projection_limits_and_defaults() {
        let c = Config::from_lookup(lookup(BASE)).unwrap();
        assert_eq!(c.projection_max_bytes, 64 * 1024 * 1024);
        assert_eq!(c.projection_max_rows, 1_000_000);
        assert_eq!(c.projection_ttl_max_days, 365);
        assert!(c.local_data_dir.is_none());
    }

    #[test]
    fn config_reads_projection_limits_and_local_root() {
        let mut pairs = BASE.to_vec();
        pairs.push(("GEO_PROJECTION_MAX_BYTES", "1024"));
        pairs.push(("GEO_PROJECTION_MAX_ROWS", "50"));
        pairs.push(("GEO_PROJECTION_TTL_MAX_DAYS", "30"));
        pairs.push(("GEO_LOCAL_DATA_DIR", "/srv/geo"));
        let c = Config::from_lookup(lookup(&pairs)).unwrap();
        assert_eq!(c.projection_max_bytes, 1024);
        assert_eq!(c.projection_max_rows, 50);
        assert_eq!(c.projection_ttl_max_days, 30);
        assert_eq!(c.local_data_dir, Some(PathBuf::from("/srv/geo")));
    }

    #[test]
    fn config_rejects_relative_local_root_and_default_ttl_above_max() {
        let mut pairs = BASE.to_vec();
        pairs.push(("GEO_LOCAL_DATA_DIR", "testdata"));
        pairs.push(("GEO_PROJECTION_TTL_DAYS", "400"));
        let err = Config::from_lookup(lookup(&pairs)).unwrap_err();
        assert_eq!(err.problems.len(), 2, "{err}");
        assert!(
            err.to_string()
                .contains("GEO_LOCAL_DATA_DIR must be an absolute path")
        );
        assert!(
            err.to_string()
                .contains("above GEO_PROJECTION_TTL_MAX_DAYS")
        );
    }

    #[test]
    fn prefixes_must_be_s3_https_or_http_without_userinfo() {
        for bad in [
            "https://x/a\\..\\b/",
            "https://x/a\tb/",
            "https://x:443/data/",
            "ftp://x/",
            "https://u:p@host/data/",
            "https://host/data/?x=1",
            "https://host/data/#frag",
            "https://host/../etc/",
            "https:///nohost/",
            "relative/dir/",
            "/srv/tiles/../etc/",
            "/srv/./tiles/",
        ] {
            let mut pairs = BASE.to_vec();
            pairs.push(("GEO_ALLOWED_SOURCE_PREFIXES", bad));
            let err = Config::from_lookup(lookup(&pairs)).unwrap_err();
            assert!(
                err.to_string().contains("GEO_ALLOWED_SOURCE_PREFIXES"),
                "{bad}"
            );
        }
    }

    #[test]
    fn raster_url_without_public_url_loads_cleanly() {
        let mut pairs = BASE.to_vec();
        pairs.push(("GEO_RASTER_URL", "http://localhost:8081"));
        let c = Config::from_lookup(lookup(&pairs)).unwrap();
        assert_eq!(c.raster_url.as_deref(), Some("http://localhost:8081"));
        assert_eq!(c.public_url, None);
    }

    #[test]
    fn public_url_alone_loads_cleanly() {
        let mut pairs = BASE.to_vec();
        pairs.push(("GEO_PUBLIC_URL", "http://localhost:8080"));
        let c = Config::from_lookup(lookup(&pairs)).unwrap();
        assert_eq!(c.public_url.as_deref(), Some("http://localhost:8080"));
        assert_eq!(c.raster_url, None);
    }

    #[test]
    fn public_url_must_be_a_base_url() {
        for bad in [
            "localhost:8080",
            "ftp://x",
            "http://",
            "https://h/?q=1",
            "http:///path",
        ] {
            let mut pairs = BASE.to_vec();
            pairs.push(("GEO_PUBLIC_URL", bad));
            assert!(Config::from_lookup(lookup(&pairs)).is_err(), "{bad}");
        }
    }

    #[test]
    fn prefixes_are_normalised_to_a_segment_boundary() {
        assert_eq!(validate_prefix("https://x").unwrap(), "https://x/");
        assert_eq!(
            validate_prefix("https://x/data").unwrap(),
            "https://x/data/"
        );
        assert_eq!(
            validate_prefix("https://x/data/").unwrap(),
            "https://x/data/"
        );
        assert_eq!(
            validate_prefix("s3://openui-geo/tests/").unwrap(),
            "s3://openui-geo/tests/"
        );
    }

    #[test]
    fn http_prefixes_are_accepted_for_boundary_sources() {
        assert_eq!(
            validate_prefix("http://rustfs:9000").unwrap(),
            "http://rustfs:9000/"
        );
    }

    #[test]
    fn https_prefix_hosts_are_lower_cased() {
        assert_eq!(
            validate_prefix("https://Data.Example.com/X/").unwrap(),
            "https://data.example.com/X/"
        );
    }

    #[test]
    fn s3_prefix_needs_a_configured_s3_store() {
        let mut pairs = BASE.to_vec();
        pairs.push(("GEO_ALLOWED_SOURCE_PREFIXES", "s3://levdex-outputs/maps/"));
        let err = Config::from_lookup(lookup(&pairs)).unwrap_err();
        assert!(err.to_string().contains("GEO_S3_BUCKET"), "{err}");
        // An https-only allowlist needs no S3.
        let mut pairs = BASE.to_vec();
        pairs.push((
            "GEO_ALLOWED_SOURCE_PREFIXES",
            "https://data.example.com/maps/",
        ));
        assert!(Config::from_lookup(lookup(&pairs)).is_ok());
    }

    #[test]
    fn upload_threshold_may_not_exceed_upload_limit() {
        let mut pairs = BASE.to_vec();
        pairs.push(("GEO_ASYNC_THRESHOLD_BYTES", "600"));
        pairs.push(("GEO_MAX_UPLOAD_BYTES", "500"));
        let err = Config::from_lookup(lookup(&pairs)).unwrap_err();
        assert!(err.to_string().contains("GEO_ASYNC_THRESHOLD_BYTES"));
    }

    #[test]
    fn upload_and_gdal_limits_have_defaults() {
        let c = Config::from_lookup(lookup(BASE)).unwrap();
        assert_eq!(c.async_threshold_bytes, 52_428_800);
        assert_eq!(c.max_upload_bytes, 524_288_000);
        assert_eq!(c.gdal_timeout_secs, 300);
    }

    #[test]
    fn s3_bucket_needs_credentials() {
        let mut pairs = BASE.to_vec();
        pairs.push(("GEO_S3_BUCKET", "openui-geo"));
        assert!(Config::from_lookup(lookup(&pairs)).is_err());
    }

    #[test]
    fn pg_connections_parse_and_default() {
        let mut pairs = BASE.to_vec();
        pairs.push((
            "GEO_PG_CONNECTIONS",
            r#"{"levdex_ro": {"url": "postgres://geo_ro:pw-one@postgis:5432/app", "max_age": 30}, "other": {"url": "postgresql://ro:pw-two@db/x"}}"#,
        ));
        let c = Config::from_lookup(lookup(&pairs)).unwrap();
        assert_eq!(c.pg_connections.len(), 2);
        assert_eq!(c.pg_connections["levdex_ro"].max_age, Some(30));
        assert_eq!(c.pg_connections["other"].max_age, None);
        assert!(
            Config::from_lookup(lookup(BASE))
                .unwrap()
                .pg_connections
                .is_empty()
        );
    }

    #[test]
    fn pg_connections_reject_bad_values() {
        let bad = [
            "not json",
            r#"["a"]"#,
            r#"{"Bad-Name": {"url": "postgres://a@b/c"}}"#,
            r#"{"": {"url": "postgres://a@b/c"}}"#,
            r#"{"ok": {"url": "mysql://a@b/c"}}"#,
            r#"{"ok": {"url": "postgres://a@b/c d"}}"#,
            r#"{"ok": {"url": "postgres://a@b/c", "max_age": 0}}"#,
            r#"{"ok": {"url": "postgres://a@b/c", "max_age": 90000}}"#,
            r#"{"ok": {"url": "postgres://a@b/c", "dsn": "x"}}"#,
        ];
        for raw in bad {
            let mut pairs = BASE.to_vec();
            pairs.push(("GEO_PG_CONNECTIONS", raw));
            let err = Config::from_lookup(lookup(&pairs)).unwrap_err();
            assert!(err.to_string().contains("GEO_PG_CONNECTIONS"), "{raw}");
            assert!(!err.to_string().contains("postgres://a@b"), "{raw}");
        }
    }

    #[test]
    fn pg_connections_scope_to_hosts() {
        let mut pairs = BASE.to_vec();
        pairs.push(("GEO_SERVER_TOKEN", "levdex=tok-a,other=tok-b"));
        pairs.push((
            "GEO_PG_CONNECTIONS",
            r#"{"scoped": {"url": "postgres://ro:pw@db/x", "hosts": ["levdex"]}, "open": {"url": "postgres://ro:pw@db/y"}}"#,
        ));
        let c = Config::from_lookup(lookup(&pairs)).unwrap();
        let scoped = c.pg_connections["scoped"].hosts.as_ref().unwrap();
        assert!(scoped.contains("levdex") && scoped.len() == 1);
        assert!(c.pg_connections["open"].hosts.is_none());
    }

    #[test]
    fn pg_connections_reject_bad_hosts() {
        let bad = [
            (
                r#"{"ok": {"url": "postgres://a@b/c", "hosts": []}}"#,
                "empty",
            ),
            (
                r#"{"ok": {"url": "postgres://a@b/c", "hosts": ["levdex", "levdex"]}}"#,
                "twice",
            ),
        ];
        for (raw, why) in bad {
            let mut pairs = BASE.to_vec();
            pairs.push(("GEO_PG_CONNECTIONS", raw));
            let err = Config::from_lookup(lookup(&pairs)).unwrap_err().to_string();
            assert!(err.contains("GEO_PG_CONNECTIONS"), "{why}: {err}");
            assert!(err.contains(why), "{why}: {err}");
            assert!(!err.contains("postgres://a@b"), "{why}: {err}");
        }

        // A host with no token is refused, and the message names the host and the connection only.
        let mut pairs = BASE.to_vec();
        pairs.push((
            "GEO_PG_CONNECTIONS",
            r#"{"ok": {"url": "postgres://geo_ro:pw-secret@db/c", "hosts": ["levdx"]}}"#,
        ));
        let err = Config::from_lookup(lookup(&pairs)).unwrap_err().to_string();
        assert!(err.contains("\"levdx\"") && err.contains("\"ok\""), "{err}");
        assert!(
            !err.contains("pw-secret") && !err.contains("postgres://"),
            "{err}"
        );
    }

    #[test]
    fn pg_connections_accept_default_host_with_bare_token() {
        // BASE sets a bare GEO_SERVER_TOKEN, which is host `default`.
        let mut pairs = BASE.to_vec();
        pairs.push((
            "GEO_PG_CONNECTIONS",
            r#"{"ok": {"url": "postgres://a@b/c", "hosts": ["default"]}}"#,
        ));
        let c = Config::from_lookup(lookup(&pairs)).unwrap();
        assert!(
            c.pg_connections["ok"]
                .hosts
                .as_ref()
                .unwrap()
                .contains("default")
        );
    }

    #[test]
    fn debug_redacts_pg_connection_passwords() {
        let mut pairs = BASE.to_vec();
        pairs.push((
            "GEO_PG_CONNECTIONS",
            r#"{"ro": {"url": "postgres://geo_ro:pg-conn-secret@postgis:5432/app"}}"#,
        ));
        let c = Config::from_lookup(lookup(&pairs)).unwrap();
        let d = format!("{c:?}");
        assert!(!d.contains("pg-conn-secret"), "{d}");
        assert!(d.contains("geo_ro:<redacted>@postgis"), "{d}");
        assert!(!format!("{:?}", c.pg_connections["ro"]).contains("pg-conn-secret"));
    }

    #[test]
    fn pg_connection_hosts_scope_use() {
        // Absent: every host may use it. Listed: only those hosts.
        let with_conns = |raw: &str| -> Vec<(String, String)> {
            let mut p: Vec<(String, String)> = BASE
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .filter(|(k, _)| k != "GEO_SERVER_TOKEN")
                .collect();
            p.push(("GEO_SERVER_TOKEN".into(), "levdex=tok-a,other=tok-b".into()));
            p.push(("GEO_PG_CONNECTIONS".into(), raw.into()));
            p
        };
        let load = |raw: &str| {
            let p = with_conns(raw);
            Config::from_lookup(|k| p.iter().find(|(pk, _)| pk == k).map(|(_, v)| v.clone()))
        };

        let c = load(
            r#"{"open": {"url": "postgres://a@b/c"}, "levdex_only": {"url": "postgres://ro:scope-pw@b/c", "hosts": ["levdex"]}}"#,
        )
        .unwrap();
        assert_eq!(c.pg_connections["open"].hosts, None);
        assert!(c.pg_connections["open"].allows_host("other"));
        assert_eq!(
            c.pg_connections["levdex_only"].hosts,
            Some(BTreeSet::from(["levdex".to_string()]))
        );
        assert!(c.pg_connections["levdex_only"].allows_host("levdex"));
        assert!(!c.pg_connections["levdex_only"].allows_host("other"));
        let d = format!("{:?}", c.pg_connections["levdex_only"]);
        assert!(d.contains("hosts"), "{d}");
        assert!(!d.contains("scope-pw"), "Debug still redacts the URL: {d}");

        // A bare token's host is `default`, and it may be listed.
        let mut p = BASE.to_vec();
        p.push((
            "GEO_PG_CONNECTIONS",
            r#"{"bare": {"url": "postgres://a@b/c", "hosts": ["default"]}}"#,
        ));
        let c = Config::from_lookup(lookup(&p)).unwrap();
        assert!(c.pg_connections["bare"].allows_host("default"));

        // Empty list, blank host name: refused.
        for raw in [
            r#"{"ok": {"url": "postgres://a@b/c", "hosts": []}}"#,
            r#"{"ok": {"url": "postgres://a@b/c", "hosts": [" "]}}"#,
        ] {
            let err = load(raw).unwrap_err().to_string();
            assert!(err.contains("GEO_PG_CONNECTIONS"), "{raw}: {err}");
        }

        // A listed host with no token fails startup, naming the connection and host but not the URL.
        let err = load(r#"{"ro": {"url": "postgres://a@b/c", "hosts": ["levdex", "gone"]}}"#)
            .unwrap_err()
            .to_string();
        assert!(err.contains("\"ro\"") && err.contains("\"gone\""), "{err}");
        assert!(!err.contains("postgres://a@b"), "{err}");

        // `default` is not a host unless a bare token exists (this BASE-less setup has none).
        assert!(load(r#"{"ro": {"url": "postgres://a@b/c", "hosts": ["default"]}}"#).is_err());
    }

    #[test]
    fn debug_redacts_secrets() {
        let mut pairs = BASE.to_vec();
        pairs.push(("AWS_SECRET_ACCESS_KEY", "s3-secret-value"));
        let c = Config::from_lookup(lookup(&pairs)).unwrap();
        let d = format!("{c:?}");
        assert!(!d.contains("secret-one"));
        assert!(!d.contains("hunter2"));
        assert!(!d.contains("s3-secret-value"));
        assert!(d.contains("redacted"));
    }
}
