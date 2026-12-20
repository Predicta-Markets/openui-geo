//! The committed contract copy must match the package contract byte for byte, and the embedded
//! version must match the major.minor of the package version. Both files live in the repository checkout.

use std::path::PathBuf;

use geo_llm::{CONTRACT_JSON, CONTRACT_VERSION};

fn package_file(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../packages/openui-geo")
        .join(rel)
}

#[test]
fn committed_copy_matches_the_package_contract_byte_for_byte() {
    let package = std::fs::read_to_string(package_file("contract/components.schema.json"))
        .expect("packages/openui-geo/contract/components.schema.json is in the checkout");
    assert!(
        package == CONTRACT_JSON,
        "server/crates/geo-llm/contract.json differs from the package contract. \
         Copy packages/openui-geo/contract/components.schema.json over it."
    );
}

#[test]
fn embedded_version_matches_the_package_major_minor() {
    let raw = std::fs::read_to_string(package_file("package.json"))
        .expect("packages/openui-geo/package.json is in the checkout");
    let pkg: serde_json::Value = serde_json::from_str(&raw).expect("package.json parses");
    let version = pkg["version"].as_str().expect("package.json has a version");
    let major_minor: Vec<&str> = version.split('.').take(2).collect();
    assert_eq!(
        major_minor.join("."),
        CONTRACT_VERSION,
        "geo-llm CONTRACT_VERSION must equal the major.minor of packages/openui-geo/package.json \
         version ({version}). Run `node scripts/sync-contract-version.mjs`."
    );
}
