//! GDAL subprocesses: `ogrinfo`, `gdalinfo`, `gdalsrsinfo`, `ogr2ogr` and `gdal_translate`.
//!
//! Arguments are passed as a list and never through a shell. GDAL only ever reads local files
//! that this server wrote: it is never given a URL (`ingest::fetch` is the only network path).
//! Each process is killed when it runs past the timeout.
//!
//! An uploaded file could still name other files or URLs from inside (an OGR VRT, a GeoPackage
//! view on an attached database). So every run gets `GDAL_ENV` (no VRT drivers, no network reads,
//! no external SQLite access), the server's own secrets are removed from its environment, and
//! each read pins the input driver for the detected format.

use std::ffi::OsString;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use geo_registry::boundary_ingest::GDAL_ENV;
use serde_json::Value;
use tokio::process::Command;

const MESSAGE_MAX_CHARS: usize = 2000;

/// True for a variable of the server's environment that GDAL must not see: database and S3
/// credentials and the server's own settings and tokens.
fn secret_var(name: &str) -> bool {
    name.starts_with("GEO_")
        || name.starts_with("AWS_")
        || name.starts_with("PG")
        || name == "DATABASE_URL"
}

/// Driver names for `-if`, one per detected input format.
pub const SHAPEFILE: &str = "ESRI Shapefile";
pub const GEOJSON: &str = "GeoJSON";
pub const GPKG: &str = "GPKG";
pub const CSV: &str = "CSV";
pub const PARQUET: &str = "Parquet";
pub const GTIFF: &str = "GTiff";

/// Run one GDAL tool and return its stdout. A failure carries GDAL's own message (stderr).
pub async fn run(tool: &str, args: Vec<OsString>, timeout: Duration) -> Result<Vec<u8>, String> {
    let mut cmd = Command::new(tool);
    for (name, _) in std::env::vars_os() {
        if name.to_str().is_none_or(secret_var) {
            cmd.env_remove(&name);
        }
    }
    cmd.args(&args)
        .envs(GDAL_ENV.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let child = cmd
        .spawn()
        .map_err(|e| format!("cannot start {tool}: {e}"))?;
    match tokio::time::timeout(timeout, child.wait_with_output()).await {
        // Dropping the future drops the child, and kill_on_drop stops the process.
        Err(_) => Err(format!(
            "{tool} did not finish within {} seconds and was stopped.",
            timeout.as_secs()
        )),
        Ok(Err(e)) => Err(format!("{tool} failed: {e}")),
        Ok(Ok(out)) if out.status.success() => Ok(out.stdout),
        Ok(Ok(out)) => {
            let text = String::from_utf8_lossy(&out.stderr).trim().to_string();
            let text = if text.is_empty() {
                format!("{tool} exited with {}", out.status)
            } else {
                text
            };
            Err(text.chars().take(MESSAGE_MAX_CHARS).collect())
        }
    }
}

fn os(s: impl AsRef<std::ffi::OsStr>) -> OsString {
    s.as_ref().to_os_string()
}

/// GDAL's path for a zip file: the archive is read as a virtual directory.
pub fn zip_path(path: &Path) -> String {
    format!("/vsizip/{}", path.display())
}

/// What `ogrinfo` reports about the first layer of a vector dataset.
#[derive(Debug, Clone, PartialEq)]
pub struct LayerInfo {
    pub feature_count: Option<i64>,
    /// The first geometry field's type as GDAL names it (`Point`, `Polygon`, ...). `None` without geometry.
    pub geometry_type: Option<String>,
    /// The layer's CRS as WKT, when it has one.
    pub crs_wkt: Option<String>,
    /// `[minx, miny, maxx, maxy]` in the layer's own CRS.
    pub extent: Option<[f64; 4]>,
    /// (name, GDAL field type) for each non-geometry field.
    pub fields: Vec<(String, String)>,
}

/// `driver` is the only driver GDAL may open the input with (`-if`).
pub async fn ogrinfo(
    gdal_path: &str,
    driver: &str,
    open_options: &[String],
    timeout: Duration,
) -> Result<LayerInfo, String> {
    let mut args: Vec<OsString> = vec![os("-json"), os("-so"), os("-al"), os("-if"), os(driver)];
    for opt in open_options {
        args.push(os("-oo"));
        args.push(os(opt));
    }
    args.push(os(gdal_path));
    let out = run("ogrinfo", args, timeout).await?;
    let v: Value = serde_json::from_slice(&out).map_err(|e| format!("ogrinfo output: {e}"))?;
    let layer = v["layers"]
        .as_array()
        .and_then(|l| l.first())
        .ok_or_else(|| "The file has no vector layer.".to_string())?;
    let geom = layer["geometryFields"].as_array().and_then(|g| g.first());
    let extent = geom
        .and_then(|g| g["extent"].as_array())
        .filter(|e| e.len() == 4)
        .and_then(|e| {
            let v: Vec<f64> = e.iter().filter_map(Value::as_f64).collect();
            (v.len() == 4).then(|| [v[0], v[1], v[2], v[3]])
        });
    let fields = layer["fields"]
        .as_array()
        .map(|fs| {
            fs.iter()
                .filter_map(|f| {
                    Some((
                        f["name"].as_str()?.to_string(),
                        f["type"].as_str()?.to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(LayerInfo {
        feature_count: layer["featureCount"].as_i64(),
        geometry_type: geom.and_then(|g| g["type"].as_str()).map(str::to_string),
        crs_wkt: geom
            .and_then(|g| g["coordinateSystem"]["wkt"].as_str())
            .map(str::to_string),
        extent,
        fields,
    })
}

/// What `gdalinfo` reports about a raster.
#[derive(Debug, Clone, PartialEq)]
pub struct RasterInfo {
    /// True when GDAL reports `LAYOUT=COG` in the IMAGE_STRUCTURE domain.
    pub is_cog: bool,
    pub bands: usize,
    /// `[west, south, east, north]` in EPSG:4326 (GDAL's wgs84Extent).
    pub extent: Option<[f64; 4]>,
    pub crs_wkt: Option<String>,
}

pub async fn gdalinfo(path: &Path, timeout: Duration) -> Result<RasterInfo, String> {
    let args = vec![os("-json"), os("-if"), os(GTIFF), os(path)];
    let out = run("gdalinfo", args, timeout).await?;
    let v: Value = serde_json::from_slice(&out).map_err(|e| format!("gdalinfo output: {e}"))?;
    let is_cog = v["metadata"]["IMAGE_STRUCTURE"]["LAYOUT"].as_str() == Some("COG");
    let bands = v["bands"].as_array().map(Vec::len).unwrap_or(0);
    let extent = v["wgs84Extent"]["coordinates"][0]
        .as_array()
        .and_then(|ring| {
            let pts: Vec<(f64, f64)> = ring
                .iter()
                .filter_map(|p| Some((p[0].as_f64()?, p[1].as_f64()?)))
                .collect();
            if pts.is_empty() {
                return None;
            }
            let xs = pts.iter().map(|p| p.0);
            let ys = pts.iter().map(|p| p.1);
            Some([
                xs.clone().fold(f64::INFINITY, f64::min),
                ys.clone().fold(f64::INFINITY, f64::min),
                xs.fold(f64::NEG_INFINITY, f64::max),
                ys.fold(f64::NEG_INFINITY, f64::max),
            ])
        });
    let crs_wkt = v["coordinateSystem"]["wkt"].as_str().map(str::to_string);
    Ok(RasterInfo {
        is_cog,
        bands,
        extent,
        crs_wkt,
    })
}

/// The EPSG code of a WKT CRS (`EPSG:32737`), or `None` when GDAL has no code for it.
/// `OGC:CRS84` (GeoJSON's longitude-latitude WGS 84) is reported as `EPSG:4326`.
pub async fn epsg_of_wkt(wkt: &str, timeout: Duration) -> Option<String> {
    let out = run("gdalsrsinfo", vec![os("-o"), os("epsg"), os(wkt)], timeout)
        .await
        .ok()?;
    let code = String::from_utf8_lossy(&out).trim().to_string();
    match code.as_str() {
        "OGC:CRS84" => Some("EPSG:4326".into()),
        c if c.starts_with("EPSG:") => Some(c.to_string()),
        _ => None,
    }
}

/// Convert a vector dataset to GeoParquet in EPSG:4326 (`-t_srs`). `assign_wgs84` sets the CRS
/// first, for inputs that carry none (CSV). `open_options` are GDAL open options for the input.
pub async fn to_geoparquet(
    input: &str,
    driver: &str,
    output: &Path,
    open_options: &[String],
    assign_wgs84: bool,
    timeout: Duration,
) -> Result<(), String> {
    // -unsetFid: a GeoPackage's fid must not become a column; the PMTiles step then fails on it.
    let mut args: Vec<OsString> = vec![
        os("-if"),
        os(driver),
        os("-f"),
        os("Parquet"),
        os("-t_srs"),
        os("EPSG:4326"),
        os("-unsetFid"),
        os("-nln"),
        os("data"),
    ];
    if assign_wgs84 {
        // -s_srs assumes the source CRS and may be combined with -t_srs (-a_srs may not).
        args.push(os("-s_srs"));
        args.push(os("EPSG:4326"));
    }
    for opt in open_options {
        args.push(os("-oo"));
        args.push(os(opt));
    }
    args.push(os(output));
    args.push(os(input));
    run("ogr2ogr", args, timeout).await.map(|_| ())
}

/// Drawing tiles for a GeoParquet file: PMTiles, zoom up to 12.
pub async fn to_pmtiles(input: &Path, output: &Path, timeout: Duration) -> Result<(), String> {
    let args = vec![
        os("-if"),
        os(PARQUET),
        os("-f"),
        os("PMTiles"),
        os("-dsco"),
        os("MAXZOOM=12"),
        os("-nln"),
        os("data"),
        os(output),
        os(input),
    ];
    run("ogr2ogr", args, timeout).await.map(|_| ())
}

/// A plain GeoTIFF as a Cloud-Optimized GeoTIFF.
pub async fn to_cog(input: &Path, output: &Path, timeout: Duration) -> Result<(), String> {
    let args = vec![
        os("-if"),
        os(GTIFF),
        os("-of"),
        os("COG"),
        os("-co"),
        os("COMPRESS=DEFLATE"),
        os(input),
        os(output),
    ];
    run("gdal_translate", args, timeout).await.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const T: Duration = Duration::from_secs(120);

    fn testdata(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../testdata")
            .join(name)
    }

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "geo-gdal-test-{tag}-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[tokio::test]
    async fn ingest_utm_shapefile_is_reprojected_and_keeps_its_crs() {
        let zip = testdata("parcels_utm37s.zip");
        let info = ogrinfo(&zip_path(&zip), SHAPEFILE, &[], T).await.unwrap();
        assert_eq!(info.feature_count, Some(3));
        assert_eq!(info.geometry_type.as_deref(), Some("Polygon"));
        let crs = epsg_of_wkt(info.crs_wkt.as_deref().unwrap(), T).await;
        assert_eq!(crs.as_deref(), Some("EPSG:32737"));

        let dir = scratch("utm");
        let out = dir.join("out.parquet");
        to_geoparquet(&zip_path(&zip), SHAPEFILE, &out, &[], false, T)
            .await
            .unwrap();
        let converted = ogrinfo(out.to_str().unwrap(), PARQUET, &[], T)
            .await
            .unwrap();
        let e = converted.extent.unwrap();
        // Parcels are near 39.2 E, 6.8 S: degrees, not UTM metres.
        assert!(e[0] > 39.1 && e[2] < 39.4, "{e:?}");
        assert!(e[1] > -6.95 && e[3] < -6.7, "{e:?}");
        assert_eq!(converted.feature_count, Some(3));
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn ingest_corrupt_file_returns_gdal_message() {
        let dir = scratch("corrupt");
        let bad = dir.join("bad.geojson");
        std::fs::write(&bad, b"{\"type\": \"FeatureCollection\", \"features\": [").unwrap();
        let err = to_geoparquet(
            bad.to_str().unwrap(),
            GEOJSON,
            &dir.join("x.parquet"),
            &[],
            false,
            T,
        )
        .await
        .unwrap_err();
        assert!(err.contains("ERROR"), "{err}");
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn vrt_drivers_are_off_for_every_run() {
        let dir = scratch("vrt");
        let vrt = dir.join("layer.vrt");
        let src = testdata("parcels_sample.geojson").canonicalize().unwrap();
        std::fs::write(
            &vrt,
            format!(
                "<OGRVRTDataSource><OGRVRTLayer name=\"x\"><SrcDataSource>{}</SrcDataSource></OGRVRTLayer></OGRVRTDataSource>",
                src.display()
            ),
        )
        .unwrap();
        // No -if: only GDAL_ENV stands between the VRT and the file it names.
        let res = run("ogrinfo", vec![os("-so"), os("-al"), os(&vrt)], T).await;
        assert!(res.is_err(), "a VRT must not open: {res:?}");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn server_secrets_are_not_passed_to_gdal() {
        for name in [
            "GEO_DATABASE_URL",
            "GEO_SERVER_TOKEN",
            "AWS_SECRET_ACCESS_KEY",
            "PGPASSWORD",
        ] {
            assert!(secret_var(name), "{name}");
        }
        for name in ["PATH", "HOME", "PROJ_DATA", "GDAL_DATA"] {
            assert!(!secret_var(name), "{name}");
        }
    }

    #[tokio::test]
    async fn ingest_timeout_kills_the_child() {
        let dir = scratch("timeout");
        let pidfile = dir.join("pid");
        // `exec` keeps the shell's pid for `sleep`, so the pid is the process we must find dead.
        let script = format!("echo $$ > {}; exec sleep 30", pidfile.display());
        let err = run("sh", vec![os("-c"), os(script)], Duration::from_secs(1))
            .await
            .unwrap_err();
        assert!(err.contains("stopped"), "{err}");
        let pid: u32 = std::fs::read_to_string(&pidfile)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let mut gone = false;
        for _ in 0..20 {
            if !Path::new(&format!("/proc/{pid}")).exists() {
                gone = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(gone, "child {pid} is still running");
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn ingest_raster_reports_cog_layout_and_extent() {
        let info = gdalinfo(&testdata("rainfall_sample.tif"), T).await.unwrap();
        assert!(info.is_cog);
        let plain = gdalinfo(&testdata("rainfall_plain.tif"), T).await.unwrap();
        assert!(!plain.is_cog);
        assert_eq!(plain.bands, 1);
        let e = plain.extent.unwrap();
        assert!(e[0] > 39.1 && e[2] < 39.3, "{e:?}");
    }
}
