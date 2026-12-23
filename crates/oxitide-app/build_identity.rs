// The build switch's guard (spec V2-D4), shared by `build.rs`, which refuses a
// half-switched build, and `identity.rs`, whose tests check it.
//
// The release identity has two halves: the `release-identity` feature (the data
// folder, the keyring entry, the updater) and `tauri.identity-release.conf.json`
// (the product name, the installer, the `tidal://` scheme). One without the
// other would install as OxiTide and run on the preview's data, or the other way
// round.

/// The release's bundle identifier, as `identity.rs` and the overlay have it.
pub const RELEASE_IDENTIFIER: &str = "org.codeberg.zephulbr.oxitide";

/// Why this build must not go on, or `None`. `tauri_config` is `TAURI_CONFIG`:
/// the `--config` files merged, which only the Tauri CLI sets. A debug build
/// with the feature alone is fine (the tests and Clippy run that way, with no
/// CLI); a release-profile one is not, since that is what gets installed.
pub fn mismatch(feature: bool, profile: &str, tauri_config: Option<&str>) -> Option<String> {
    let overlay = tauri_config
        .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok())
        .is_some_and(|config| config["identifier"] == RELEASE_IDENTIFIER);
    match (feature, overlay) {
        (false, true) => Some(
            "tauri.identity-release.conf.json without `--features oxitide-app/release-identity`: \
             this would install as OxiTide and run as OxiTide Preview"
                .to_string(),
        ),
        (true, false) if profile == "release" => Some(
            "`release-identity` without `--config crates/oxitide-app/tauri.identity-release.conf.json`: \
             this would install as OxiTide Preview and run on OxiTide's data"
                .to_string(),
        ),
        _ => None,
    }
}
