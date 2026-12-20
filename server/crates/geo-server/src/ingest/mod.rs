//! Dataset ingest: format detection by magic bytes, GDAL conversion, storage and registration.
//!
//! Uploads are streamed to a temp directory of ours, converted there and stored under
//! `datasets/<id>/`. URLs are read into the same kind of temp directory, validated and registered
//! without a copy. GDAL only ever reads local files.

pub mod fetch;
pub mod gdal;
pub mod url;

use std::path::{Path, PathBuf};
use std::time::Duration;

use geo_registry::{Dataset, Kind, MANAGED_PREFIX, NewDataset, Source};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use crate::app::AppState;
use crate::error::ApiError;
use gdal::LayerInfo;

const MAX_ZIP_ENTRIES: usize = 1000;

/// A temp directory with our own name. It is removed when dropped, whatever happened.
pub struct WorkDir(PathBuf);

impl WorkDir {
    pub async fn new() -> Result<Self, ApiError> {
        let path = std::env::temp_dir()
            .join("geo-server")
            .join(uuid::Uuid::new_v4().simple().to_string());
        tokio::fs::create_dir_all(&path).await.map_err(|e| {
            tracing::error!(error = %e, "cannot create a temp directory");
            ApiError::internal()
        })?;
        Ok(Self(path))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What the caller asked for, after the request is parsed.
#[derive(Debug, Clone)]
pub struct RegisterRequest {
    pub host: String,
    /// Declared kind. Required for URLs; for uploads it must match the inferred kind when given.
    pub kind: Option<Kind>,
    pub metadata: Value,
    pub ttl_days: Option<u32>,
    pub pinned: bool,
}

/// Parse a declared kind. `projection` and `boundary` have their own routes.
pub fn parse_declared(raw: &str) -> Result<Kind, ApiError> {
    match Kind::parse(raw.trim()) {
        Some(Kind::Projection) | Some(Kind::Boundary) => Err(ApiError::unprocessable(
            "unsupported_kind",
            "Projections are registered with POST /v1/projections and boundaries come from the boundary catalog.",
        )),
        Some(k) => Ok(k),
        None => Err(ApiError::bad_request(
            "kind must be one of vector, points, raster, table.",
        )),
    }
}

/// The format of a local file, from its first and last bytes. The extension is never used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Parquet,
    PMTiles,
    Tiff,
    Zip,
    GeoPackage,
    GeoJson,
    Csv,
    Other,
}

pub fn detect(head: &[u8], tail: &[u8]) -> Format {
    if head.starts_with(b"PAR1") && tail.ends_with(b"PAR1") {
        Format::Parquet
    } else if head.starts_with(b"PMTiles") && head.get(7) == Some(&3) {
        Format::PMTiles
    } else if [b"II*\0".as_slice(), b"MM\0*", b"II+\0", b"MM\0+"]
        .iter()
        .any(|m| head.starts_with(m))
    {
        Format::Tiff
    } else if head.starts_with(b"PK\x03\x04") {
        Format::Zip
    } else if head.starts_with(b"SQLite format 3\0") {
        Format::GeoPackage
    } else {
        match head.iter().find(|b| !b.is_ascii_whitespace()) {
            Some(b'{') => Format::GeoJson,
            _ if head.contains(&b',')
                && head.iter().all(|b| {
                    *b == b'\n' || *b == b'\r' || *b == b'\t' || !b.is_ascii_control()
                }) =>
            {
                Format::Csv
            }
            _ => Format::Other,
        }
    }
}

async fn sniff(path: &Path) -> Result<(Vec<u8>, Vec<u8>), ApiError> {
    let io = |_| ApiError::internal();
    let mut f = tokio::fs::File::open(path).await.map_err(io)?;
    let mut head = vec![0u8; 512];
    let n = f.read(&mut head).await.map_err(io)?;
    head.truncate(n);
    let len = f.seek(std::io::SeekFrom::End(0)).await.map_err(io)?;
    let mut tail = vec![0u8; 4.min(len as usize)];
    f.seek(std::io::SeekFrom::End(-(tail.len() as i64)))
        .await
        .map_err(io)?;
    f.read_exact(&mut tail).await.map_err(io)?;
    Ok((head, tail))
}

/// The kind a vector layer has, from its geometry type.
pub fn kind_of(info: &LayerInfo) -> Kind {
    match info.geometry_type.as_deref() {
        None => Kind::Table,
        Some("Point") | Some("MultiPoint") => Kind::Points,
        Some(_) => Kind::Vector,
    }
}

fn check_declared(declared: Option<Kind>, inferred: Kind) -> Result<(), ApiError> {
    match declared {
        Some(d) if d != inferred => Err(ApiError::unprocessable(
            "kind_mismatch",
            format!(
                "The data is {} but kind {} was declared.",
                inferred.as_str(),
                d.as_str()
            ),
        )),
        _ => Ok(()),
    }
}

fn sql_type(gdal: &str) -> &'static str {
    match gdal {
        "Integer" => "integer",
        "Integer64" => "bigint",
        "Real" => "double",
        "Date" => "date",
        "DateTime" => "timestamp",
        _ => "string",
    }
}

fn schema_of(info: &LayerInfo) -> Value {
    let columns: Vec<Value> = info
        .fields
        .iter()
        .map(|(name, ty)| json!({ "name": name, "type": sql_type(ty) }))
        .collect();
    json!({ "columns": columns })
}

/// A GeoParquet input must already be in EPSG:4326; geo-server does not reproject stored data.
async fn geoparquet_crs(info: &LayerInfo, timeout: Duration) -> Result<Option<String>, ApiError> {
    let Some(wkt) = info.crs_wkt.as_deref() else {
        return Ok(None);
    };
    let code = gdal::epsg_of_wkt(wkt, timeout).await;
    if info.geometry_type.is_some() && code.as_deref() != Some("EPSG:4326") {
        return Err(ApiError::conversion_failed(
            "GeoParquet must be in EPSG:4326. Reproject it on the host and register it again.",
        ));
    }
    Ok(code)
}

/// The CSV open options that tell GDAL which columns hold geometry. `None` when neither a
/// lat/lon pair nor a WKT column is present.
pub fn csv_open_options(text: &str) -> Option<Vec<String>> {
    let header = text.lines().next()?;
    let cols: Vec<String> = header
        .split(',')
        .map(|c| c.trim().trim_matches('"').to_ascii_lowercase())
        .collect();
    let find = |names: &[&str]| {
        names
            .iter()
            .find_map(|n| cols.iter().find(|c| c == n).cloned())
    };
    if let (Some(x), Some(y)) = (
        find(&["lon", "longitude", "x"]),
        find(&["lat", "latitude", "y"]),
    ) {
        return Some(vec![
            format!("X_POSSIBLE_NAMES={x}"),
            format!("Y_POSSIBLE_NAMES={y}"),
        ]);
    }
    find(&["wkt", "geometry", "geom"]).map(|g| vec![format!("GEOM_POSSIBLE_NAMES={g}")])
}

/// The only files a Shapefile zip may hold. Anything else (an OGR VRT, another format) could make
/// GDAL read files or URLs the upload names, so it is refused before GDAL opens the archive.
const SHAPEFILE_PARTS: &[&str] = &[
    "shp", "shx", "dbf", "prj", "cpg", "qix", "sbn", "sbx", "xml",
];

/// Reject a zip that would be unsafe to read: too many entries, unsafe names, symlinks, files
/// that are not Shapefile parts, or more unpacked bytes than allowed. Sizes are the ones the
/// archive declares.
fn zip_guard(path: &Path, max_unpacked: u64) -> Result<(), ApiError> {
    let fail = |m: &str| ApiError::conversion_failed(m);
    let file = std::fs::File::open(path).map_err(|_| ApiError::internal())?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| fail(&format!("The zip archive cannot be read: {e}")))?;
    if archive.len() > MAX_ZIP_ENTRIES {
        return Err(fail("The zip archive has too many entries."));
    }
    let mut total: u64 = 0;
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| fail(&format!("The zip archive cannot be read: {e}")))?;
        if entry.enclosed_name().is_none() {
            return Err(fail("The zip archive has an unsafe entry path."));
        }
        if entry.unix_mode().is_some_and(|m| m & 0o170000 == 0o120000) {
            return Err(fail("The zip archive contains a symbolic link."));
        }
        if !entry.is_dir() {
            // A name that is not UTF-8 cannot be checked against the allow-list, so it is refused.
            let name = entry
                .name()
                .map_err(|_| fail("The zip archive has an entry name that is not valid UTF-8."))?;
            let ext = Path::new(name.as_ref())
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase);
            if !ext.is_some_and(|e| SHAPEFILE_PARTS.contains(&e.as_str())) {
                return Err(fail(
                    "The zip archive may only hold Shapefile parts (.shp, .shx, .dbf, .prj, .cpg, .qix, .sbn, .sbx, .xml).",
                ));
            }
        }
        total = total.saturating_add(entry.size());
        if total > max_unpacked {
            return Err(fail(
                "The zip archive unpacks to more than GEO_MAX_UPLOAD_BYTES.",
            ));
        }
    }
    Ok(())
}

/// A converted or validated file, ready to store or to register.
pub struct Prepared {
    pub kind: Kind,
    pub source: Source,
    /// The file to store (managed uploads only).
    pub data: PathBuf,
    pub data_ext: &'static str,
    pub tiles: Option<PathBuf>,
    pub crs_source: Option<String>,
    pub extent: Option<Vec<f64>>,
    pub row_count: Option<i64>,
    pub schema: Value,
    pub provenance: Value,
}

fn vector_prepared(
    kind: Kind,
    data: PathBuf,
    tiles: Option<PathBuf>,
    info: &LayerInfo,
    crs: Option<String>,
    input: &str,
) -> Prepared {
    Prepared {
        kind,
        source: Source::Duckdb,
        data,
        data_ext: "parquet",
        tiles,
        crs_source: crs,
        extent: info.extent.map(|e| e.to_vec()),
        row_count: info.feature_count,
        schema: schema_of(info),
        provenance: json!({ "input": input }),
    }
}

/// Convert or validate an uploaded file in `work`.
pub async fn prepare_upload(
    state: &AppState,
    work: &Path,
    input: &Path,
    declared: Option<Kind>,
) -> Result<Prepared, ApiError> {
    let t = Duration::from_secs(state.config.gdal_timeout_secs);
    let (head, tail) = sniff(input).await?;
    let fmt = detect(&head, &tail);
    // GDAL picks drivers partly by file name (a GeoPackage without .gpkg reads differently), so
    // the staged file gets the extension its detected format has. Renamed within the temp dir.
    let ext = match fmt {
        Format::Parquet => Some("parquet"),
        Format::PMTiles => Some("pmtiles"),
        Format::Tiff => Some("tif"),
        Format::Zip => Some("zip"),
        Format::GeoPackage => Some("gpkg"),
        Format::GeoJson => Some("geojson"),
        Format::Csv => Some("csv"),
        Format::Other => None,
    };
    let renamed: PathBuf;
    let input: &Path = match ext {
        Some(ext) => {
            renamed = work.join(format!("upload.{ext}"));
            tokio::fs::rename(input, &renamed)
                .await
                .map_err(|_| ApiError::internal())?;
            &renamed
        }
        None => input,
    };
    match fmt {
        Format::Parquet => {
            let path = input.to_string_lossy().to_string();
            let info = gdal::ogrinfo(&path, gdal::PARQUET, &[], t)
                .await
                .map_err(ApiError::conversion_failed)?;
            let kind = kind_of(&info);
            check_declared(declared, kind)?;
            let crs = geoparquet_crs(&info, t).await?;
            Ok(vector_prepared(
                kind,
                input.to_path_buf(),
                None,
                &info,
                crs,
                "geoparquet",
            ))
        }
        Format::PMTiles => {
            check_declared(declared, Kind::Vector)?;
            Ok(Prepared {
                kind: Kind::Vector,
                source: Source::Pmtiles,
                data: input.to_path_buf(),
                data_ext: "pmtiles",
                tiles: None,
                crs_source: Some("EPSG:3857".into()),
                extent: None,
                row_count: None,
                schema: json!({ "columns": [] }),
                provenance: json!({ "input": "pmtiles" }),
            })
        }
        Format::Tiff => {
            let info = gdal::gdalinfo(input, t)
                .await
                .map_err(ApiError::conversion_failed)?;
            check_declared(declared, Kind::Raster)?;
            let data = if info.is_cog {
                input.to_path_buf()
            } else {
                let out = work.join("cog.tif");
                gdal::to_cog(input, &out, t)
                    .await
                    .map_err(ApiError::conversion_failed)?;
                out
            };
            let crs = match info.crs_wkt.as_deref() {
                Some(wkt) => gdal::epsg_of_wkt(wkt, t).await,
                None => None,
            };
            Ok(Prepared {
                kind: Kind::Raster,
                source: Source::Titiler,
                data,
                data_ext: "tif",
                tiles: None,
                crs_source: crs,
                extent: info.extent.map(|e| e.to_vec()),
                row_count: None,
                schema: json!({ "columns": [] }),
                provenance: json!({ "input": if info.is_cog { "cog" } else { "geotiff" }, "bands": info.bands }),
            })
        }
        Format::Zip => {
            zip_guard(input, state.config.max_upload_bytes)?;
            let path = gdal::zip_path(input);
            convert_vector(state, work, &path, &[], false, declared, "shapefile_zip").await
        }
        Format::GeoPackage => {
            convert_vector(
                state,
                work,
                &input.to_string_lossy(),
                &[],
                false,
                declared,
                "geopackage",
            )
            .await
        }
        Format::GeoJson => {
            convert_vector(
                state,
                work,
                &input.to_string_lossy(),
                &[],
                false,
                declared,
                "geojson",
            )
            .await
        }
        Format::Csv => {
            let text = String::from_utf8_lossy(&head).to_string();
            let opts = csv_open_options(&text).ok_or_else(|| {
                ApiError::conversion_failed(
                    "The CSV needs a lat and lon column pair, or a wkt column.",
                )
            })?;
            convert_vector(
                state,
                work,
                &input.to_string_lossy(),
                &opts,
                true,
                declared,
                "csv",
            )
            .await
        }
        Format::Other => Err(ApiError::conversion_failed(
            "The file is not a format geo-server can convert (Shapefile zip, GeoJSON, GeoPackage, CSV, GeoTIFF, GeoParquet, PMTiles or COG).",
        )),
    }
}

async fn convert_vector(
    state: &AppState,
    work: &Path,
    input: &str,
    open_options: &[String],
    assign_wgs84: bool,
    declared: Option<Kind>,
    format: &str,
) -> Result<Prepared, ApiError> {
    // The only driver GDAL may open the input with: an upload never picks its own reader.
    let driver = match format {
        "shapefile_zip" => gdal::SHAPEFILE,
        "geopackage" => gdal::GPKG,
        "geojson" => gdal::GEOJSON,
        "csv" => gdal::CSV,
        _ => return Err(ApiError::internal()),
    };
    let t = Duration::from_secs(state.config.gdal_timeout_secs);
    let input_info = gdal::ogrinfo(input, driver, open_options, t)
        .await
        .map_err(ApiError::conversion_failed)?;
    let crs = if assign_wgs84 {
        Some("EPSG:4326".to_string())
    } else {
        match input_info.crs_wkt.as_deref() {
            Some(wkt) => gdal::epsg_of_wkt(wkt, t).await,
            None => None,
        }
    };
    if crs.is_none() {
        return Err(ApiError::conversion_failed(
            "The data has no coordinate reference system, so it cannot be reprojected to EPSG:4326.",
        ));
    }
    let out = work.join("data.parquet");
    gdal::to_geoparquet(input, driver, &out, open_options, assign_wgs84, t)
        .await
        .map_err(ApiError::conversion_failed)?;
    let info = gdal::ogrinfo(&out.to_string_lossy(), gdal::PARQUET, &[], t)
        .await
        .map_err(ApiError::conversion_failed)?;
    let kind = kind_of(&info);
    check_declared(declared, kind)?;
    let tiles = if kind == Kind::Table {
        None
    } else {
        let pm = work.join("tiles.pmtiles");
        gdal::to_pmtiles(&out, &pm, t)
            .await
            .map_err(ApiError::conversion_failed)?;
        Some(pm)
    };
    Ok(vector_prepared(kind, out, tiles, &info, crs, format))
}

/// Read and validate a registered URL's local copy. Only GeoParquet, PMTiles and COG are accepted.
async fn prepare_registered(
    state: &AppState,
    local: &Path,
    declared: Kind,
) -> Result<
    (
        Kind,
        Source,
        Option<String>,
        Option<Vec<f64>>,
        Option<i64>,
        Value,
    ),
    ApiError,
> {
    let t = Duration::from_secs(state.config.gdal_timeout_secs);
    let (head, tail) = sniff(local).await?;
    let mismatch = || {
        ApiError::unprocessable(
            "format_mismatch",
            "Only GeoParquet, PMTiles and COG files can be registered by URL.",
        )
    };
    match detect(&head, &tail) {
        Format::Parquet => {
            let info = gdal::ogrinfo(&local.to_string_lossy(), gdal::PARQUET, &[], t)
                .await
                .map_err(|_| mismatch())?;
            let kind = kind_of(&info);
            check_declared(Some(declared), kind)?;
            let crs = geoparquet_crs(&info, t).await?;
            Ok((
                kind,
                Source::Duckdb,
                crs,
                info.extent.map(|e| e.to_vec()),
                info.feature_count,
                schema_of(&info),
            ))
        }
        Format::PMTiles => {
            check_declared(Some(declared), Kind::Vector)?;
            Ok((
                Kind::Vector,
                Source::Pmtiles,
                None,
                None,
                None,
                json!({ "columns": [] }),
            ))
        }
        Format::Tiff => {
            let info = gdal::gdalinfo(local, t).await.map_err(|_| mismatch())?;
            if !info.is_cog {
                return Err(mismatch());
            }
            check_declared(Some(declared), Kind::Raster)?;
            let crs = match info.crs_wkt.as_deref() {
                Some(wkt) => gdal::epsg_of_wkt(wkt, t).await,
                None => None,
            };
            Ok((
                Kind::Raster,
                Source::Titiler,
                crs,
                info.extent.map(|e| e.to_vec()),
                None,
                json!({ "columns": [] }),
            ))
        }
        _ => Err(mismatch()),
    }
}

fn name_for(req: &RegisterRequest, fallback: &str) -> String {
    let from_meta = req
        .metadata
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let raw = from_meta.unwrap_or(fallback).trim();
    let name: String = raw.chars().take(200).collect();
    if name.is_empty() {
        "Dataset".into()
    } else {
        name
    }
}

/// Store the files (managed) and insert the record. A failure removes what was already stored.
async fn persist(
    state: &AppState,
    req: &RegisterRequest,
    p: Prepared,
    name: String,
    registered_url: Option<String>,
) -> Result<Dataset, ApiError> {
    let id = format!("{}{}", p.kind.id_prefix(), uuid::Uuid::new_v4().simple());
    let managed = registered_url.is_none();
    let mut written: Vec<String> = Vec::new();
    let location = match registered_url {
        Some(url) => url,
        None => {
            let key = format!("{MANAGED_PREFIX}{id}/data.{}", p.data_ext);
            match state.store.put_file(&key, &p.data).await {
                Ok(loc) => {
                    written.push(loc.clone());
                    loc
                }
                Err(e) => {
                    tracing::error!(error = %e, "could not store the dataset file");
                    return Err(ApiError::internal());
                }
            }
        }
    };
    let mut tiles_path = None;
    if managed && let Some(tiles) = &p.tiles {
        let key = format!("{MANAGED_PREFIX}{id}/tiles.pmtiles");
        match state.store.put_file(&key, tiles).await {
            Ok(loc) => {
                written.push(loc.clone());
                tiles_path = Some(loc);
            }
            Err(e) => {
                tracing::error!(error = %e, "could not store the tiles file");
                let _ = state.store.remove_locations(&written).await;
                return Err(ApiError::internal());
            }
        }
    }
    let expires_at = match req.ttl_days {
        Some(days) => match geo_registry::expires_in_days(&state.pool, days).await {
            Ok(ts) => Some(ts),
            Err(e) => {
                tracing::error!(error = %e, "registry error");
                let _ = state.store.remove_locations(&written).await;
                return Err(ApiError::internal());
            }
        },
        None => None,
    };
    let mut provenance = p.provenance;
    provenance["metadata"] = req.metadata.clone();
    provenance["managed"] = json!(managed);
    let new = NewDataset {
        id: id.clone(),
        kind: p.kind,
        source: p.source,
        name,
        location,
        tiles_path,
        geometry_ref: None,
        crs_source: p.crs_source,
        schema: p.schema,
        provenance,
        owner_host: req.host.clone(),
        expires_at,
        pinned: req.pinned,
        managed,
        row_count: p.row_count,
        extent: p.extent,
        stats: None,
    };
    match geo_registry::insert(&state.pool, &new).await {
        Ok(d) => Ok(d),
        Err(e) => {
            tracing::error!(error = %e, "registry error");
            let _ = state.store.remove_locations(&written).await;
            Err(ApiError::internal())
        }
    }
}

/// Register an uploaded file. Converted or validated, then stored under `datasets/<id>/`.
pub async fn register_upload(
    state: &AppState,
    req: &RegisterRequest,
    work: &WorkDir,
    input: &Path,
    file_name: &str,
) -> Result<Dataset, ApiError> {
    let prepared = prepare_upload(state, work.path(), input, req.kind).await?;
    let name = name_for(req, file_name);
    persist(state, req, prepared, name, None).await
}

/// Register a URL. The source is read into `work` for validation only; nothing is copied to storage.
pub async fn register_url(
    state: &AppState,
    req: &RegisterRequest,
    work: &WorkDir,
    url: &str,
    declared: Kind,
) -> Result<Dataset, ApiError> {
    let local = work.path().join("source");
    fetch::download(
        url,
        &local,
        state.config.max_upload_bytes,
        state.store.as_ref(),
        &state.config.allow_private_sources,
    )
    .await?;
    let (kind, source, crs, extent, row_count, schema) =
        prepare_registered(state, &local, declared).await?;
    let prepared = Prepared {
        kind,
        source,
        data: local.clone(),
        data_ext: "",
        tiles: None,
        crs_source: crs,
        extent,
        row_count,
        schema,
        provenance: json!({ "url": url }),
    };
    let fallback = url.rsplit('/').next().unwrap_or("Dataset").to_string();
    let name = name_for(req, &fallback);
    persist(state, req, prepared, name, Some(url.to_string())).await
}
