//! Build-time identity (spec `2026-10-17-oxitide-v2-modular-sources-design.md`,
//! V2-D3/V2-D4). Every name, path, keyring entry, port, scheme and OS media
//! identity the app uses comes from here.
//!
//! The default build is **OxiTide Preview** and must never read or write the
//! owner's daily 1.x install. The `release-identity` feature selects the
//! release values, which are exactly what 1.x used. `tauri.conf.json` carries
//! the preview identity and `tauri.identity-release.conf.json` the release
//! one; a test at the bottom keeps the JSON files and these tables in
//! agreement.

/// One complete identity. Both tables are compiled in so the test can check
/// the JSON files against each other whichever feature is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Identity {
    /// Program name in window titles, the tray, media sessions and reports.
    pub product_name: &'static str,
    /// Tauri bundle identifier (also the single-instance lock and AUMID).
    pub identifier: &'static str,
    /// `directories::ProjectDirs` application name; the data root's leaf.
    pub project_dirs_name: &'static str,
    /// OS keyring service for TIDAL tokens and scrobble credentials.
    pub keyring_service: &'static str,
    /// First phone-remote port tried.
    pub remote_port: u16,
    /// Whether the build registers itself as the `tidal://` handler.
    pub registers_tidal_scheme: bool,
    /// Daily log file prefix.
    pub log_prefix: &'static str,
    /// MPRIS bus name suffix (`org.mpris.MediaPlayer2.<suffix>`); D-Bus
    /// names cannot hold spaces.
    pub mpris_bus_suffix: &'static str,
    /// `.desktop` ids MPRIS `DesktopEntry` may name, most specific first.
    pub desktop_entries: &'static [&'static str],
    /// Why self-update is off, or `None` when it is offered.
    pub updates_disabled_reason: Option<&'static str>,
    /// Whether the first run imports a copy of the release data.
    pub imports_release_data: bool,
    /// Whether the TIDAL Connect cast log is kept while `[connect] cast_log` is
    /// unset (spec `2026-11-25-oxitide-tidal-connect-design.md` §8: on in a
    /// preview build, off in a release build unless the user turns it on).
    pub cast_log_default: bool,
    /// Whether the build keeps the field log (`field_log.rs`): the preview's
    /// local record of how the backend and the UI behave in daily use.
    pub field_log: bool,
    /// Daily text logs kept. A preview keeps two weeks, so a problem noticed
    /// days later still has its log.
    pub log_files_kept: usize,
}

const PREVIEW_DESKTOP_ENTRIES: &[&str] =
    &["OxiTide Preview", "oxitide-preview", "oxitide-app-handler"];
const RELEASE_DESKTOP_ENTRIES: &[&str] = &["OxiTide", "oxitide", "oxitide-app-handler"];

// Both tables stay compiled so the JSON agreement test can compare them;
// each is unused in the build that did not select it.
#[cfg_attr(feature = "release-identity", allow(dead_code))]
pub const PREVIEW: Identity = Identity {
    product_name: "OxiTide Preview",
    identifier: "org.codeberg.zephulbr.oxitide.preview",
    project_dirs_name: "OxiTide Preview",
    keyring_service: "oxitide-preview",
    remote_port: 47821,
    registers_tidal_scheme: false,
    log_prefix: "oxitide-preview",
    mpris_bus_suffix: "OxiTidePreview",
    desktop_entries: PREVIEW_DESKTOP_ENTRIES,
    updates_disabled_reason: Some(
        "Preview builds do not update themselves; updates arrive with the 2.0 release.",
    ),
    imports_release_data: true,
    cast_log_default: true,
    field_log: true,
    log_files_kept: 14,
};

#[cfg_attr(not(feature = "release-identity"), allow(dead_code))]
pub const RELEASE: Identity = Identity {
    product_name: "OxiTide",
    identifier: "org.codeberg.zephulbr.oxitide",
    project_dirs_name: "OxiTide",
    keyring_service: "oxitide",
    remote_port: 47820,
    registers_tidal_scheme: true,
    log_prefix: "oxitide",
    mpris_bus_suffix: "OxiTide",
    desktop_entries: RELEASE_DESKTOP_ENTRIES,
    updates_disabled_reason: None,
    imports_release_data: false,
    cast_log_default: false,
    field_log: false,
    log_files_kept: 5,
};

#[cfg(feature = "release-identity")]
pub const SELECTED: &Identity = &RELEASE;
#[cfg(not(feature = "release-identity"))]
pub const SELECTED: &Identity = &PREVIEW;

/// Name of the 1.x data root, which the preview imports a copy of. Always the
/// release name, whatever this build is.
pub const RELEASE_PROJECT_DIRS_NAME: &str = RELEASE.project_dirs_name;
/// Name of the preview's data root, which the release build's first run looks
/// for (V2-D4 carry-over). Always the preview name, whatever this build is.
pub const PREVIEW_PROJECT_DIRS_NAME: &str = PREVIEW.project_dirs_name;

pub const PRODUCT_NAME: &str = SELECTED.product_name;
pub const IDENTIFIER: &str = SELECTED.identifier;
pub const PROJECT_DIRS_NAME: &str = SELECTED.project_dirs_name;
pub const KEYRING_SERVICE: &str = SELECTED.keyring_service;
pub const REMOTE_DEFAULT_PORT: u16 = SELECTED.remote_port;
pub const REGISTERS_TIDAL_SCHEME: bool = SELECTED.registers_tidal_scheme;
pub const LOG_PREFIX: &str = SELECTED.log_prefix;
#[cfg(target_os = "linux")]
pub const MPRIS_BUS_SUFFIX: &str = SELECTED.mpris_bus_suffix;
#[cfg(any(target_os = "linux", test))]
pub const DESKTOP_ENTRIES: &[&str] = SELECTED.desktop_entries;
pub const UPDATES_DISABLED_REASON: Option<&str> = SELECTED.updates_disabled_reason;
pub const IMPORTS_RELEASE_DATA: bool = SELECTED.imports_release_data;
pub const CAST_LOG_DEFAULT: bool = SELECTED.cast_log_default;
pub const FIELD_LOG: bool = SELECTED.field_log;
pub const LOG_FILES_KEPT: usize = SELECTED.log_files_kept;

/// `build.rs`'s guard against passing one half of the switch without the other.
#[cfg(test)]
#[path = "../build_identity.rs"]
mod build_identity;

#[cfg(test)]
mod tests {
    use super::build_identity::{mismatch, RELEASE_IDENTIFIER};
    use super::*;
    use std::path::Path;

    #[test]
    fn a_half_switched_build_is_refused() {
        assert_eq!(RELEASE_IDENTIFIER, RELEASE.identifier);
        let overlay = json("tauri.identity-release.conf.json").to_string();
        let overlay = Some(overlay.as_str());
        let updater_only = Some(r#"{"bundle":{"createUpdaterArtifacts":true}}"#);
        // Whole switches: the release, and the preview with or without other
        // `--config` files.
        assert_eq!(mismatch(true, "release", overlay), None);
        assert_eq!(mismatch(true, "debug", overlay), None);
        assert_eq!(mismatch(false, "release", None), None);
        assert_eq!(mismatch(false, "release", updater_only), None);
        // The tests and Clippy build the feature without the Tauri CLI.
        assert_eq!(mismatch(true, "debug", None), None);
        // Half switches.
        for config in [None, updater_only, Some("not json")] {
            let problem = mismatch(true, "release", config).expect("refused");
            assert!(problem.contains("run on OxiTide's data"), "{problem}");
        }
        for profile in ["release", "debug"] {
            let problem = mismatch(false, profile, overlay).expect("refused");
            assert!(problem.contains("run as OxiTide Preview"), "{problem}");
        }
    }

    fn json(file: &str) -> serde_json::Value {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
        serde_json::from_str(&text)
            .unwrap_or_else(|e| panic!("{} is not valid JSON: {e}", path.display()))
    }

    #[test]
    fn the_feature_selects_its_identity_table() {
        #[cfg(feature = "release-identity")]
        assert_eq!(SELECTED, &RELEASE);
        #[cfg(not(feature = "release-identity"))]
        assert_eq!(SELECTED, &PREVIEW);
    }

    #[test]
    fn the_preview_never_shares_state_with_the_release() {
        assert_ne!(PREVIEW.project_dirs_name, RELEASE.project_dirs_name);
        assert_ne!(PREVIEW.keyring_service, RELEASE.keyring_service);
        assert_ne!(PREVIEW.remote_port, RELEASE.remote_port);
        assert_eq!(
            (PREVIEW.registers_tidal_scheme, PREVIEW.imports_release_data),
            (false, true)
        );
        assert!(PREVIEW.updates_disabled_reason.is_some());
        // The preview keeps a cast log (spec §8).
        const { assert!(PREVIEW.cast_log_default) };
        // The preview is the field-test build, and keeps its logs longer.
        const { assert!(PREVIEW.field_log) };
        const { assert!(PREVIEW.log_files_kept >= RELEASE.log_files_kept) };
        assert!(!PREVIEW.product_name.is_empty());
        assert!(PREVIEW.identifier.ends_with(".preview"));
        assert!(!PREVIEW.mpris_bus_suffix.contains(' '));
        for entries in [PREVIEW.desktop_entries, RELEASE.desktop_entries] {
            assert!(entries.iter().any(|name| name.ends_with("-handler")));
        }
    }

    #[test]
    fn the_release_identity_keeps_the_1x_values() {
        assert_eq!(RELEASE.product_name, "OxiTide");
        assert_eq!(RELEASE.identifier, "org.codeberg.zephulbr.oxitide");
        assert_eq!(RELEASE.project_dirs_name, "OxiTide");
        assert_eq!(RELEASE.keyring_service, "oxitide");
        assert_eq!(RELEASE.remote_port, 47820);
        assert_eq!(RELEASE.log_prefix, "oxitide");
        assert_eq!(RELEASE.mpris_bus_suffix, "OxiTide");
        assert_eq!(
            (RELEASE.registers_tidal_scheme, RELEASE.imports_release_data),
            (true, false)
        );
        assert!(RELEASE.updates_disabled_reason.is_none());
        // A release build keeps no cast log unless the user turns it on.
        const { assert!(!RELEASE.cast_log_default) };
        // Release builds keep no field log.
        const { assert!(!RELEASE.field_log) };
        assert_eq!(RELEASE.log_files_kept, 5);
    }

    /// The build switch has two halves: the Rust constants and the Tauri
    /// config files. Drift between them would ship a preview binary with the
    /// release identifier (or the other way round). The overlay must also
    /// carry nothing but the identity: Tauri replaces arrays when it merges,
    /// so the window entry is duplicated on purpose and must stay equal in
    /// every key but the title.
    #[test]
    fn the_tauri_configs_match_the_identity_tables() {
        let base = json("tauri.conf.json");
        assert_eq!(base["productName"], PREVIEW.product_name);
        assert_eq!(base["identifier"], PREVIEW.identifier);
        assert_eq!(base["app"]["windows"][0]["title"], PREVIEW.product_name);
        assert!(
            base["plugins"].get("deep-link").is_none(),
            "the preview must not declare the tidal:// scheme"
        );

        let overlay = json("tauri.identity-release.conf.json");
        assert_eq!(overlay["productName"], RELEASE.product_name);
        assert_eq!(overlay["identifier"], RELEASE.identifier);
        assert_eq!(overlay["app"]["windows"][0]["title"], RELEASE.product_name);
        assert_eq!(
            overlay["plugins"]["deep-link"]["desktop"]["schemes"],
            serde_json::json!(["tidal"])
        );

        // Only the identity keys may appear; anything else belongs in the base
        // config, or release builds silently stop receiving it.
        let object = overlay.as_object().expect("overlay is an object");
        let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            ["app", "bundle", "identifier", "plugins", "productName"]
        );
        assert_eq!(
            object["app"]
                .as_object()
                .expect("app is an object")
                .keys()
                .collect::<Vec<_>>(),
            ["windows"]
        );
        assert_eq!(
            object["plugins"]
                .as_object()
                .expect("plugins is an object")
                .keys()
                .collect::<Vec<_>>(),
            ["deep-link"]
        );
        assert_eq!(
            object["plugins"]["deep-link"]
                .as_object()
                .expect("deep-link is an object")
                .keys()
                .collect::<Vec<_>>(),
            ["desktop"]
        );
        assert_eq!(
            object["plugins"]["deep-link"]["desktop"]
                .as_object()
                .expect("desktop is an object")
                .keys()
                .collect::<Vec<_>>(),
            ["schemes"]
        );
        assert_eq!(
            object["bundle"]
                .as_object()
                .expect("bundle is an object")
                .keys()
                .collect::<Vec<_>>(),
            ["icon", "linux", "longDescription"]
        );
        // Release only on purpose: its .deb updates through apt and replaces
        // the preview's (spec 2026-12-27, LP-D1 and LP-D5). None of these may
        // also be in the base, whose value the overlay would hide.
        let linux = object["bundle"]["linux"]
            .as_object()
            .expect("linux is an object");
        assert_eq!(linux.keys().collect::<Vec<_>>(), ["deb"]);
        let deb = linux["deb"].as_object().expect("deb is an object");
        assert_eq!(
            deb.keys().collect::<Vec<_>>(),
            [
                "conflicts",
                "files",
                "postInstallScript",
                "postRemoveScript",
                "replaces"
            ]
        );
        let shared = json("tauri.linux.conf.json");
        for key in deb.keys() {
            assert!(shared["bundle"]["linux"]["deb"].get(key).is_none(), "{key}");
        }

        // The preview has its own mark (colours swapped, built by
        // scripts/icons/build-icons.mjs); the overlay lists the release set,
        // file for file.
        let base_icons = base["bundle"]["icon"].as_array().expect("base icons");
        let overlay_icons = overlay["bundle"]["icon"].as_array().expect("overlay icons");
        assert_eq!(overlay_icons.len(), base_icons.len());
        for (base_icon, overlay_icon) in base_icons.iter().zip(overlay_icons) {
            let base_icon = base_icon.as_str().expect("icon path");
            let file = base_icon
                .strip_prefix("icons/preview/")
                .unwrap_or_else(|| panic!("preview icon outside icons/preview/: {base_icon}"));
            assert_eq!(
                overlay_icon.as_str(),
                Some(format!("icons/{file}").as_str())
            );
        }

        let base_windows = base["app"]["windows"].as_array().expect("windows");
        let overlay_windows = overlay["app"]["windows"].as_array().expect("windows");
        assert_eq!(overlay_windows.len(), base_windows.len());
        for (base_window, overlay_window) in base_windows.iter().zip(overlay_windows) {
            let base_window = base_window.as_object().expect("window is an object");
            let overlay_window = overlay_window.as_object().expect("window is an object");
            assert_eq!(
                base_window.keys().collect::<Vec<_>>(),
                overlay_window.keys().collect::<Vec<_>>()
            );
            for (key, value) in base_window {
                if key == "title" {
                    continue;
                }
                assert_eq!(
                    overlay_window.get(key),
                    Some(value),
                    "the overlay's window entry differs in `{key}`"
                );
            }
        }
    }
}
