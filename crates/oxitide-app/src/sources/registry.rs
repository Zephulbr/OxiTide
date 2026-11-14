//! The process-wide source registry (V2-D2 / V2-D24): the shipped sources in
//! `[sources]` order, which are enabled and the default, plus the TIDAL handle
//! its own pages keep needing (core's `Source` has no downcast on purpose).
//!
//! The registry owns no I/O: reading it clones what a caller needs under the
//! lock, and source code runs only after the lock is released.

use std::sync::{Arc, RwLock};

use oxitide_core::{Source, SourceInfo, SourceKey, SourceState};
use oxitide_local::volume::OsVolumeLookup;
use oxitide_tidal::client::TidalClient;
use thiserror::Error;

use crate::config::SourcesConfig;
use crate::sources::local::LocalSource;
use crate::sources::TidalSource;

/// Why a `[sources]` change is refused (V2-D2 / V2-D11).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SourceRegistryError {
    /// This build has no source with that key.
    #[error("unknown source: {0}")]
    Unknown(String),
    /// At least one source must stay enabled, or the app has nothing to play.
    #[error("at least one source must stay enabled")]
    LastEnabled,
    /// An order must name each source of this build exactly once.
    #[error("the order must name each source exactly once ({detail})")]
    OrderMismatch { detail: String },
    /// The start-up default must be a source that can actually run.
    #[error("the default source must be enabled: {0}")]
    DefaultNotEnabled(String),
}

struct Entry {
    source: Arc<dyn Source>,
    enabled: bool,
}

impl Clone for Entry {
    fn clone(&self) -> Self {
        Self {
            source: Arc::clone(&self.source),
            enabled: self.enabled,
        }
    }
}

struct Inner {
    /// Display order. Only sources this build has; unknown config keys live in
    /// `SourcesConfig`, not here.
    entries: Vec<Entry>,
    default: Option<SourceKey>,
}

/// What a registry state reports, computed from copies of its entries. The
/// sources are asked here, outside the registry's lock: a source's own state
/// never runs while the registry is locked.
fn snapshot_of(entries: &[Entry], default: &Option<SourceKey>) -> Snapshot {
    Snapshot {
        order: entries
            .iter()
            .map(|entry| entry.source.key().clone())
            .collect(),
        default: default.clone(),
        infos: entries.iter().map(info_of).collect(),
    }
}

struct Snapshot {
    order: Vec<SourceKey>,
    default: Option<SourceKey>,
    infos: Vec<SourceInfo>,
}

/// One source for the UI, with the registry-level state applied: a disabled
/// source reports `disabled` whatever its own state says (V2-D36).
fn info_of(entry: &Entry) -> SourceInfo {
    let mut info = entry.source.info();
    if !entry.enabled {
        info.state = SourceState::Disabled;
        info.message = None;
    }
    info
}

/// The infos a section change has to announce: the ones whose payload moved,
/// every source on a reorder, and both ends of a moved default flag.
fn changed(before: &Snapshot, after: &Snapshot) -> Vec<SourceInfo> {
    let mut keys: Vec<SourceKey> = Vec::new();
    if before.order == after.order {
        for info in &after.infos {
            if before.infos.iter().find(|old| old.key == info.key) != Some(info) {
                keys.push(info.key.clone());
            }
        }
    } else {
        keys.extend(after.order.iter().cloned());
    }
    if before.default != after.default {
        for key in before.default.iter().chain(after.default.iter()) {
            if !keys.contains(key) {
                keys.push(key.clone());
            }
        }
    }
    keys.iter()
        .filter_map(|key| after.infos.iter().find(|info| &info.key == key).cloned())
        .collect()
}

/// Indices of `entries` in the section's order; keys this build does not know
/// are skipped and known sources missing from the list come last.
fn effective_order(entries: &[Entry], section: &SourcesConfig) -> Vec<usize> {
    let mut order = Vec::with_capacity(entries.len());
    for key in &section.order {
        if let Some(index) = entries
            .iter()
            .position(|entry| entry.source.key().as_str() == key)
        {
            if !order.contains(&index) {
                order.push(index);
            }
        }
    }
    for index in 0..entries.len() {
        if !order.contains(&index) {
            order.push(index);
        }
    }
    order
}

/// The requested default when it can run, else the first enabled source, else
/// the first source (`None` only for an empty registry, which cannot happen).
fn pick_default(entries: &[Entry], requested: &str) -> Option<SourceKey> {
    entries
        .iter()
        .find(|entry| entry.enabled && entry.source.key().as_str() == requested)
        .or_else(|| entries.iter().find(|entry| entry.enabled))
        .or_else(|| entries.first())
        .map(|entry| entry.source.key().clone())
}

fn brief_keys(keys: &[&str]) -> String {
    keys.join(", ")
}

/// The app's sources (V2-D2 / V2-D24). Lives for the whole process.
pub struct SourceRegistry {
    inner: RwLock<Inner>,
    /// The concrete TIDAL handle beside the erased entry, for TIDAL's own
    /// commands and for the session signals (`set_client` and friends).
    tidal: Option<Arc<TidalSource>>,
    /// The concrete Local handle: the startup opens its library and the Local
    /// commands reach its folders and scan host.
    local: Option<Arc<LocalSource>>,
}

impl SourceRegistry {
    /// A registry with this build's sources, in `[sources]` order: TIDAL, then
    /// Local (always registered; a config that predates it gets it appended).
    pub fn new() -> Self {
        let tidal = Arc::new(TidalSource::new());
        let local = Arc::new(LocalSource::new(Arc::new(OsVolumeLookup)));
        let sources: Vec<Arc<dyn Source>> = vec![tidal.clone(), local.clone()];
        Self::with_handles(sources, Some(tidal), Some(local), &SourcesConfig::default())
    }

    /// Build a registry from `sources` (registration order) and apply
    /// `section`. Tests register fakes; production goes through [`Self::new`].
    #[cfg(test)]
    pub(crate) fn with_sources(
        sources: Vec<Arc<dyn Source>>,
        tidal: Option<Arc<TidalSource>>,
        section: &SourcesConfig,
    ) -> Self {
        Self::with_handles(sources, tidal, None, section)
    }

    fn with_handles(
        sources: Vec<Arc<dyn Source>>,
        tidal: Option<Arc<TidalSource>>,
        local: Option<Arc<LocalSource>>,
        section: &SourcesConfig,
    ) -> Self {
        let entries = sources
            .into_iter()
            .map(|source| Entry {
                source,
                enabled: true,
            })
            .collect();
        let registry = Self {
            inner: RwLock::new(Inner {
                entries,
                default: None,
            }),
            tidal,
            local,
        };
        registry.set_section(section);
        registry
    }

    /// Apply a `[sources]` section: order, enablement and default.
    ///
    /// Lenient about entries this build does not know (they stay in the config
    /// and are reordered by the setters), so it doubles as the startup read.
    /// Returns the infos the change has to announce (one `source_changed`
    /// each), in the new order.
    pub fn set_section(&self, section: &SourcesConfig) -> Vec<SourceInfo> {
        let (entries, default) = {
            let inner = self.inner.read().unwrap();
            (inner.entries.clone(), inner.default.clone())
        };
        let before = snapshot_of(&entries, &default);
        let (entries, default) = {
            let mut inner = self.inner.write().unwrap();
            let order = effective_order(&inner.entries, section);
            let mut old: Vec<Option<Entry>> = std::mem::take(&mut inner.entries)
                .into_iter()
                .map(Some)
                .collect();
            for index in order {
                if let Some(entry) = old[index].take() {
                    inner.entries.push(entry);
                }
            }
            for entry in &mut inner.entries {
                entry.enabled = !section
                    .disabled
                    .iter()
                    .any(|key| key == entry.source.key().as_str());
            }
            inner.default = pick_default(&inner.entries, &section.default);
            (inner.entries.clone(), inner.default.clone())
        };
        let after = snapshot_of(&entries, &default);
        changed(&before, &after)
    }

    /// The sources in order, each with its registry-level state.
    pub fn infos(&self) -> Vec<SourceInfo> {
        self.entries().iter().map(info_of).collect()
    }

    /// One source by key, with its registry-level state.
    // Tests read one source; the UI's surface is `infos()`.
    #[allow(dead_code)]
    pub fn info(&self, key: &str) -> Option<SourceInfo> {
        self.entries()
            .iter()
            .find(|entry| entry.source.key().as_str() == key)
            .map(info_of)
    }

    /// The source itself, enabled or not (`None` for a key this build lacks).
    // The router and the generic commands use `lookup`; this is for a caller
    // that needs only the handle.
    #[allow(dead_code)]
    pub fn get(&self, key: &str) -> Option<Arc<dyn Source>> {
        self.inner
            .read()
            .unwrap()
            .entries
            .iter()
            .find(|entry| entry.source.key().as_str() == key)
            .map(|entry| Arc::clone(&entry.source))
    }

    /// The source and whether it is enabled, from one snapshot; the router's
    /// lookup, so enablement cannot change between the two answers.
    pub fn lookup(&self, key: &str) -> Option<(Arc<dyn Source>, bool)> {
        self.inner
            .read()
            .unwrap()
            .entries
            .iter()
            .find(|entry| entry.source.key().as_str() == key)
            .map(|entry| (Arc::clone(&entry.source), entry.enabled))
    }

    // Tests and the M4 UI read enablement; T15 only applies it.
    #[allow(dead_code)]
    pub fn is_enabled(&self, key: &str) -> bool {
        self.inner
            .read()
            .unwrap()
            .entries
            .iter()
            .any(|entry| entry.enabled && entry.source.key().as_str() == key)
    }

    /// The keys in display order.
    pub fn keys(&self) -> Vec<SourceKey> {
        self.inner
            .read()
            .unwrap()
            .entries
            .iter()
            .map(|entry| entry.source.key().clone())
            .collect()
    }

    // The default source is an M4 start-up choice (V2-D11).
    #[allow(dead_code)]
    pub fn default_key(&self) -> Option<SourceKey> {
        self.inner.read().unwrap().default.clone()
    }

    /// The concrete TIDAL source, for TIDAL's own commands and tests.
    #[allow(dead_code)]
    pub fn tidal(&self) -> Option<Arc<TidalSource>> {
        self.tidal.clone()
    }

    /// The concrete Local source, for the startup, the Local commands and the
    /// scan host.
    pub fn local(&self) -> Option<Arc<LocalSource>> {
        self.local.clone()
    }

    /// Enable or disable `key`, returning the section to save.
    ///
    /// The last enabled source cannot be disabled (V2-D2); disabling the
    /// default moves the default to the first other enabled source.
    pub fn enable(
        &self,
        previous: &SourcesConfig,
        key: &str,
        enabled: bool,
    ) -> Result<SourcesConfig, SourceRegistryError> {
        let entries = self.entries();
        let entry = entries
            .iter()
            .find(|entry| entry.source.key().as_str() == key)
            .ok_or_else(|| SourceRegistryError::Unknown(key.to_string()))?;
        if entry.enabled == enabled {
            return Ok(previous.clone());
        }
        if !enabled && entries.iter().filter(|entry| entry.enabled).count() <= 1 {
            return Err(SourceRegistryError::LastEnabled);
        }
        let mut next = previous.clone();
        next.disabled.retain(|disabled| disabled != key);
        if !enabled {
            next.disabled.push(key.to_string());
            if next.default == key {
                next.default = entries
                    .iter()
                    .find(|entry| entry.enabled && entry.source.key().as_str() != key)
                    .map(|entry| entry.source.key().to_string())
                    .unwrap_or_default();
            }
        }
        Ok(next)
    }

    /// Reorder the known sources, returning the section to save. `keys` must
    /// name each source of this build exactly once; unknown keys of a later
    /// build keep their positions in the stored order.
    pub fn reorder(
        &self,
        previous: &SourcesConfig,
        keys: &[String],
    ) -> Result<SourcesConfig, SourceRegistryError> {
        let entries = self.entries();
        let known: Vec<&str> = entries
            .iter()
            .map(|entry| entry.source.key().as_str())
            .collect();
        let mut missing = Vec::new();
        let mut duplicated = Vec::new();
        for key in &known {
            match keys.iter().filter(|requested| requested == key).count() {
                1 => {}
                0 => missing.push(*key),
                _ => duplicated.push(*key),
            }
        }
        let unknown: Vec<&str> = keys
            .iter()
            .map(String::as_str)
            .filter(|key| !known.contains(key))
            .collect();
        if !missing.is_empty() || !duplicated.is_empty() || !unknown.is_empty() {
            let mut parts = Vec::new();
            if !missing.is_empty() {
                parts.push(format!("missing: {}", brief_keys(&missing)));
            }
            if !duplicated.is_empty() {
                parts.push(format!("duplicated: {}", brief_keys(&duplicated)));
            }
            if !unknown.is_empty() {
                parts.push(format!("unknown: {}", brief_keys(&unknown)));
            }
            return Err(SourceRegistryError::OrderMismatch {
                detail: parts.join("; "),
            });
        }

        let mut next = previous.clone();
        let mut requested = keys.iter();
        let mut seen: Vec<&str> = Vec::new();
        let mut order = Vec::with_capacity(previous.order.len().max(keys.len()));
        for stored in &previous.order {
            if !known.contains(&stored.as_str()) {
                order.push(stored.clone());
            } else if !seen.contains(&stored.as_str()) {
                seen.push(stored.as_str());
                if let Some(key) = requested.next() {
                    order.push(key.clone());
                }
            }
        }
        order.extend(requested.cloned());
        next.order = order;
        Ok(next)
    }

    /// Make `key` the start-up default, returning the section to save. The
    /// default must name an enabled source (V2-D11).
    pub fn set_default(
        &self,
        previous: &SourcesConfig,
        key: &str,
    ) -> Result<SourcesConfig, SourceRegistryError> {
        let entries = self.entries();
        let entry = entries
            .iter()
            .find(|entry| entry.source.key().as_str() == key)
            .ok_or_else(|| SourceRegistryError::Unknown(key.to_string()))?;
        if !entry.enabled {
            return Err(SourceRegistryError::DefaultNotEnabled(key.to_string()));
        }
        let mut next = previous.clone();
        next.default = key.to_string();
        Ok(next)
    }

    /// TIDAL signed in: build its resolver and announce the visible change.
    pub fn tidal_signed_in(&self, client: TidalClient) -> Result<Option<SourceInfo>, String> {
        match self.tidal.as_ref() {
            Some(tidal) => tidal.sign_in(client),
            None => Ok(None),
        }
    }

    /// TIDAL signed out: drop its client and resolver.
    pub fn tidal_signed_out(&self) -> Option<SourceInfo> {
        self.tidal.as_ref().and_then(|tidal| tidal.sign_out())
    }

    /// TIDAL's session expired: it now reports `signed_out`.
    pub fn tidal_session_expired(&self) -> Option<SourceInfo> {
        self.tidal.as_ref().and_then(|tidal| tidal.mark_expired())
    }

    /// A new login cleared the app's expiry: TIDAL's source follows.
    pub fn tidal_session_restored(&self) {
        if let Some(tidal) = self.tidal.as_ref() {
            tidal.clear_expired();
        }
    }

    fn entries(&self) -> Vec<Entry> {
        self.inner.read().unwrap().entries.clone()
    }
}

impl Default for SourceRegistry {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use async_trait::async_trait;
    use oxitide_core::{
        Capabilities, Metadata, Playback, Quality, Resolved, SourceError, SourceKind, SourceStatus,
        TrackRef, TrackSummary,
    };

    use super::*;

    struct Fake {
        key: SourceKey,
    }

    impl Fake {
        fn new(key: &str) -> Self {
            Self {
                key: SourceKey::new(key).unwrap(),
            }
        }
    }

    impl Playback for Fake {
        fn resolve(&self, track: &TrackRef, _quality: Quality) -> Result<Resolved, SourceError> {
            Err(SourceError::Unsupported(format!("{track}")))
        }
    }

    #[async_trait]
    impl Metadata for Fake {
        async fn track_summaries(
            &self,
            tracks: &[TrackRef],
        ) -> Result<Vec<Option<TrackSummary>>, SourceError> {
            Ok(vec![None; tracks.len()])
        }
    }

    impl Source for Fake {
        fn key(&self) -> &SourceKey {
            &self.key
        }

        fn kind(&self) -> SourceKind {
            SourceKind::Local
        }

        fn name(&self) -> String {
            self.key.as_str().to_uppercase()
        }

        fn status(&self) -> SourceStatus {
            SourceStatus {
                state: SourceState::Ready,
                message: None,
            }
        }

        fn playback(&self) -> &dyn Playback {
            self
        }

        fn metadata(&self) -> &dyn Metadata {
            self
        }
    }

    fn section(order: &[&str], disabled: &[&str], default: &str) -> SourcesConfig {
        SourcesConfig {
            order: order.iter().map(|key| (*key).to_string()).collect(),
            disabled: disabled.iter().map(|key| (*key).to_string()).collect(),
            default: default.to_string(),
        }
    }

    fn registry(keys: &[&str], section: &SourcesConfig) -> Arc<SourceRegistry> {
        let sources: Vec<Arc<dyn Source>> = keys
            .iter()
            .map(|key| Arc::new(Fake::new(key)) as Arc<dyn Source>)
            .collect();
        Arc::new(SourceRegistry::with_sources(sources, None, section))
    }

    fn keys(registry: &SourceRegistry) -> Vec<String> {
        registry
            .keys()
            .iter()
            .map(|key| key.as_str().to_string())
            .collect()
    }

    fn info_keys(infos: &[SourceInfo]) -> Vec<&str> {
        infos.iter().map(|info| info.key.as_str()).collect()
    }

    #[test]
    fn the_shipped_registry_is_tidal_only_and_enabled() {
        let registry = SourceRegistry::new();
        let infos = registry.infos();
        assert_eq!(infos.len(), 2, "TIDAL, then Local");
        assert_eq!(infos[0].key.as_str(), "tidal");
        assert_eq!(infos[0].kind, SourceKind::Tidal);
        assert_eq!(infos[0].name, "TIDAL");
        assert_eq!(
            infos[0].state,
            SourceState::SignedOut,
            "no client yet, so the session is not ready"
        );
        let mut caps = Capabilities::none();
        caps.search = true;
        caps.favorites = true;
        assert_eq!(infos[0].caps, caps);
        assert!(registry.is_enabled("tidal"));
        assert_eq!(
            registry.default_key().as_ref().map(SourceKey::as_str),
            Some("tidal")
        );
        assert!(registry.tidal().is_some());
        assert!(registry.get("tidal").is_some());
        assert!(registry.lookup("tidal").is_some());
        assert!(registry.get("local").is_some());
        assert!(registry.is_enabled("local"));
        assert!(registry.local().is_some());
    }

    #[test]
    fn the_shipped_registry_registers_local_after_tidal() {
        let registry = SourceRegistry::new();
        let keys: Vec<String> = registry.keys().iter().map(|k| k.as_str().into()).collect();
        assert_eq!(keys, ["tidal", "local"]);
        let local = registry.info("local").unwrap();
        assert_eq!(local.kind, SourceKind::Local);
        assert_eq!(local.name, "Local files");
        assert_eq!(
            local.state,
            SourceState::NeedsSetup,
            "no library folder is configured yet"
        );
        assert!(local.caps.search && local.caps.library && !local.caps.favorites);
    }

    #[test]
    fn the_section_sets_order_enablement_and_the_default() {
        let registry = registry(&["a", "b"], &section(&["b", "a"], &["a"], "b"));
        assert_eq!(keys(&registry), ["b", "a"]);
        assert_eq!(
            registry.info("a").unwrap().state,
            SourceState::Disabled,
            "the registry state overrides the source's own"
        );
        assert!(!registry.is_enabled("a"));
        assert_eq!(registry.info("b").unwrap().state, SourceState::Ready);
        assert_eq!(registry.default_key().unwrap().as_str(), "b");
        assert!(!registry.lookup("a").unwrap().1);
    }

    #[test]
    fn a_source_missing_from_the_order_is_appended() {
        let registry = registry(&["a", "b"], &section(&["b"], &[], "b"));
        assert_eq!(keys(&registry), ["b", "a"]);
        assert!(registry.is_enabled("a"));
    }

    #[test]
    fn a_default_that_cannot_run_falls_back_to_the_first_enabled_source() {
        let first = registry(&["a", "b"], &section(&["a", "b"], &["a"], "a"));
        assert_eq!(first.default_key().unwrap().as_str(), "b");
        let nothing_enabled = registry(&["a", "b"], &section(&["a", "b"], &["a", "b"], "a"));
        assert_eq!(
            nothing_enabled.default_key().unwrap().as_str(),
            "a",
            "a hand-edited config with nothing enabled still names a source"
        );
    }

    #[test]
    fn disabling_the_last_enabled_source_is_refused() {
        let initial = section(&["a", "b"], &[], "a");
        let registry = registry(&["a", "b"], &initial);
        let disabled = registry.enable(&initial, "a", false).unwrap();
        assert_eq!(
            disabled.default, "b",
            "disabling the default moves it to the other enabled source"
        );
        registry.set_section(&disabled);
        assert_eq!(
            registry.enable(&disabled, "b", false).unwrap_err(),
            SourceRegistryError::LastEnabled
        );
    }

    #[test]
    fn enabling_an_enabled_source_and_unknown_keys() {
        let initial = section(&["a", "b"], &[], "a");
        let registry = registry(&["a", "b"], &initial);
        assert_eq!(registry.enable(&initial, "a", true).unwrap(), initial);
        assert_eq!(
            registry.enable(&initial, "jellyfin", false).unwrap_err(),
            SourceRegistryError::Unknown("jellyfin".into())
        );
    }

    #[test]
    fn the_default_must_be_an_enabled_source() {
        let initial = section(&["a", "b"], &["a"], "b");
        let registry = registry(&["a", "b"], &initial);
        assert_eq!(
            registry.set_default(&initial, "a").unwrap_err(),
            SourceRegistryError::DefaultNotEnabled("a".into())
        );
        assert_eq!(
            registry.set_default(&initial, "jellyfin").unwrap_err(),
            SourceRegistryError::Unknown("jellyfin".into())
        );
        let next = registry.set_default(&initial, "b").unwrap();
        assert_eq!(next.default, "b");
    }

    #[test]
    fn the_order_must_name_each_known_source_once() {
        let initial = section(&["a", "b"], &[], "a");
        let registry = registry(&["a", "b"], &initial);
        for keys in [
            vec!["a".to_string()],
            vec!["a".to_string(), "b".to_string(), "b".to_string()],
            vec!["a".to_string(), "jellyfin".to_string()],
        ] {
            assert!(
                matches!(
                    registry.reorder(&initial, &keys),
                    Err(SourceRegistryError::OrderMismatch { .. })
                ),
                "{keys:?} was accepted"
            );
        }
        let next = registry
            .reorder(&initial, &["b".to_string(), "a".to_string()])
            .unwrap();
        assert_eq!(next.order, ["b", "a"]);
    }

    #[test]
    fn unknown_source_keys_keep_their_place_when_the_order_changes() {
        let initial = section(&["jellyfin", "a", "b"], &["jellyfin"], "a");
        let registry = registry(&["a", "b"], &initial);
        assert_eq!(keys(&registry), ["a", "b"], "unknown keys do not reorder");
        assert_eq!(registry.default_key().unwrap().as_str(), "a");

        let next = registry
            .reorder(&initial, &["b".to_string(), "a".to_string()])
            .unwrap();
        assert_eq!(next.order, ["jellyfin", "b", "a"]);
        assert_eq!(
            next.disabled,
            ["jellyfin"],
            "a later build's source stays disabled"
        );
        registry.set_section(&next);
        assert_eq!(keys(&registry), ["b", "a"]);
    }

    #[test]
    fn a_reorder_only_permutes_the_known_slots() {
        let initial = section(&["a", "jellyfin", "b", "c"], &[], "a");
        let registry = registry(&["a", "b", "c"], &initial);
        let next = registry
            .reorder(
                &initial,
                &["c".to_string(), "a".to_string(), "b".to_string()],
            )
            .unwrap();
        assert_eq!(next.order, ["c", "jellyfin", "a", "b"]);
    }

    #[test]
    fn set_section_reports_one_event_per_visible_change() {
        let initial = section(&["a", "b"], &[], "b");
        let registry = registry(&["a", "b"], &initial);
        assert!(
            registry.set_section(&initial).is_empty(),
            "an unchanged section announces nothing"
        );

        let disabled = registry.enable(&initial, "a", false).unwrap();
        let changed = registry.set_section(&disabled);
        assert_eq!(changed.len(), 1);
        assert_eq!(changed[0].key.as_str(), "a");
        assert_eq!(changed[0].state, SourceState::Disabled);
    }

    #[test]
    fn a_reorder_reports_every_source_in_the_new_order() {
        let initial = section(&["a", "b", "c"], &[], "a");
        let registry = registry(&["a", "b", "c"], &initial);
        let next = registry
            .reorder(
                &initial,
                &["c".to_string(), "b".to_string(), "a".to_string()],
            )
            .unwrap();
        assert_eq!(info_keys(&registry.set_section(&next)), ["c", "b", "a"]);
    }

    #[test]
    fn a_default_move_reports_both_ends() {
        let initial = section(&["a", "b"], &[], "a");
        let registry = registry(&["a", "b"], &initial);
        let next = registry.set_default(&initial, "b").unwrap();
        assert_eq!(
            info_keys(&registry.set_section(&next)),
            ["a", "b"],
            "the old default lost the flag and the new one gained it"
        );
    }

    #[test]
    fn a_source_keeps_its_own_state_beside_enablement() {
        let initial = section(&["a", "b"], &["b"], "a");
        let registry = registry(&["a", "b"], &initial);
        assert_eq!(registry.info("a").unwrap().state, SourceState::Ready);
        assert_eq!(registry.info("b").unwrap().state, SourceState::Disabled);
        assert_eq!(registry.info("b").unwrap().message, None);
    }

    #[test]
    fn the_registry_is_shared_across_threads() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<SourceRegistry>();
        assert_send_sync::<Arc<SourceRegistry>>();
        assert_send_sync::<SourceRegistryError>();
    }
}
