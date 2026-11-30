use std::env;

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-env-changed=CORSAIR_BUILD_ID");

    let release = env::var("CARGO_PKG_VERSION").expect("Cargo supplies the package version");
    let build = env::var("CORSAIR_BUILD_ID").unwrap_or_else(|_| "dev".into());
    assert!(
        build.split('.').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        }),
        "CORSAIR_BUILD_ID must be valid SemVer build metadata"
    );
    println!("cargo::rustc-env=CORSAIR_APP_VERSION={release}+{build}");
}
