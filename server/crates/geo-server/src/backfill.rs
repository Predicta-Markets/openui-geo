//! `geo-server backfill-boundary-geometry`: builds the joinable GeoParquet copy (`code`, `geometry`)
//! for boundaries registered before the copy existed, from each boundary's zones file.
//!
//! The copy is a local file that spatial joins read, so this must run where `serve` runs, with the
//! same `GEO_BOUNDARY_GEOMETRY_DIR`. Boundaries with no zones file are reported and stay on the
//! `boundary_no_geometry` answer until they are registered again.

use geo_registry::boundary_register::{Outcome, backfill_all};
use geo_registry::S3FileStore;

use crate::config::Config;
use crate::db;

/// Runs the backfill. Exits with an error when any boundary fails; `NoZones` is not a failure.
pub async fn run(config: Config) -> Result<(), String> {
    // Checked before any boundary is read, so a bad setup changes nothing.
    let settings = config
        .managed_storage()
        .ok_or_else(|| geo_registry::NOT_CONFIGURED.to_string())?;
    let dir = config.boundary_geometry_dir.clone();
    if !dir.is_absolute() {
        return Err(format!(
            "GEO_BOUNDARY_GEOMETRY_DIR must be an absolute path, got {}: serve reads the copies from its own working directory",
            dir.display()
        ));
    }
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    println!("geometry directory: {}", dir.display());

    let store = S3FileStore::new(settings).map_err(|e| e.to_string())?;
    let pool = db::connect(&config.database_url)
        .await
        .map_err(|e| format!("cannot connect to the database: {e}"))?;
    let report = backfill_all(&pool, &store, &config.register_config())
        .await
        .map_err(|e| format!("cannot list boundaries without a geometry copy: {e}"))?;

    let (mut filled, mut had, mut no_zones, mut gone, mut failed) = (0, 0, 0, 0, 0);
    for (id, outcome) in &report {
        let line = match outcome {
            Outcome::Filled => {
                filled += 1;
                "filled".to_string()
            }
            Outcome::AlreadyHad => {
                had += 1;
                "already had a copy".to_string()
            }
            Outcome::NoZones => {
                no_zones += 1;
                "no zones file; register it again to join it".to_string()
            }
            Outcome::Gone => {
                gone += 1;
                "deleted while the copy was built".to_string()
            }
            Outcome::Failed(reason) => {
                failed += 1;
                format!("failed: {reason}")
            }
        };
        println!("{id}\t{line}");
    }
    println!(
        "{} boundaries: {filled} filled, {had} already had a copy, {no_zones} without a zones file, {gone} deleted, {failed} failed",
        report.len()
    );
    if failed > 0 {
        return Err(format!("{failed} boundaries could not be backfilled"));
    }
    Ok(())
}
