//! Sources (V2-D24 / V2-D25): the process-wide registry, the engine's router,
//! TIDAL, and the Local library with its scan host.

pub mod local;
pub mod playlist_transfer;
mod registry;
mod router;
pub mod scan_host;
pub mod tag_edit;
pub mod tag_health;
mod tidal;

pub use oxitide_core::SourceInfo;
pub use registry::SourceRegistry;
pub use router::Router;
pub use tidal::{TidalSource, TIDAL_KEY};

/// The event carrying one [`SourceInfo`] (V2-D25).
pub const SOURCE_CHANGED_EVENT: &str = "source_changed";

/// The one path a `source_changed` takes: one event per info, in order.
///
/// `emit` is Tauri's emitter in the app; tests pass a recorder, so the event's
/// count and order are checked without Tauri.
pub fn emit_source_changed(
    infos: impl IntoIterator<Item = SourceInfo>,
    mut emit: impl FnMut(SourceInfo),
) {
    for info in infos {
        emit(info);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxitide_core::{Capabilities, SourceActivity, SourceKey, SourceKind, SourceState};

    fn info(key: &str) -> SourceInfo {
        SourceInfo {
            key: SourceKey::new(key).unwrap(),
            kind: SourceKind::Tidal,
            name: "TIDAL".into(),
            state: SourceState::Ready,
            message: None,
            activity: SourceActivity::None,
            caps: Capabilities::none(),
        }
    }

    #[test]
    fn one_source_changed_is_emitted_per_info_in_order() {
        let mut seen = Vec::new();
        emit_source_changed([info("tidal"), info("local")], |event| {
            seen.push(event.key.as_str().to_string());
        });
        assert_eq!(seen, ["tidal", "local"]);
    }

    #[test]
    fn an_empty_change_set_emits_nothing() {
        let mut seen = 0;
        emit_source_changed(Vec::new(), |_| seen += 1);
        assert_eq!(seen, 0);
    }

    #[test]
    fn the_payload_matches_cores_pinned_shape() {
        let source = info("tidal");
        let value = serde_json::to_value(&source).unwrap();
        assert_eq!(
            value,
            serde_json::json!({
                "key": "tidal",
                "kind": "tidal",
                "name": "TIDAL",
                "state": "ready",
                "activity": { "kind": "none" },
                "caps": {
                    "search": false,
                    "library": false,
                    "favorites": false,
                    "lyrics": false,
                    "artwork": false,
                    "tag_editing": false,
                },
            })
        );
    }
}
