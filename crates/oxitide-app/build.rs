mod build_identity;

fn main() {
    println!("cargo:rerun-if-changed=build_identity.rs");
    println!("cargo:rerun-if-env-changed=TAURI_CONFIG");
    let feature = std::env::var_os("CARGO_FEATURE_RELEASE_IDENTITY").is_some();
    let profile = std::env::var("PROFILE").unwrap_or_default();
    let config = std::env::var("TAURI_CONFIG").ok();
    if let Some(problem) = build_identity::mismatch(feature, &profile, config.as_deref()) {
        panic!("half-switched identity: {problem}");
    }
    tauri_build::build()
}
