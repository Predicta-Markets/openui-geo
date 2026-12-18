//! The committed contract copy must match the package contract byte for byte, and the embedded
//! version must match the package version. Both files live in the repository checkout.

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
fn embedded_version_matches_the_package_version() {
    let raw = std::fs::read_to_string(package_file("package.json"))
        .expect("packages/openui-geo/package.json is in the checkout");
    let pkg: serde_json::Value = serde_json::from_str(&raw).expect("package.json parses");
    assert_eq!(
        pkg["version"].as_str(),
        Some(CONTRACT_VERSION),
        "geo-llm CONTRACT_VERSION must equal packages/openui-geo/package.json version"
    );
}
