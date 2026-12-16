use std::process::Command;

fn main() {
    let sha = std::env::var("GEO_GIT_SHA")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            Command::new("git")
                .args(["rev-parse", "--short", "HEAD"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .map(|s| s.trim().to_string())
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_string());
    println!("cargo:rustc-env=GEO_BUILD_SHA={sha}");
    println!("cargo:rerun-if-env-changed=GEO_GIT_SHA");
    println!("cargo:rerun-if-changed=../../migrations");
}
