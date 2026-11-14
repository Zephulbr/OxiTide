//! The engine's one resolver (V2-D24): dispatch a track to the source its ref
//! names.
//!
//! The engine calls [`Router::resolve`] from its worker thread for the current
//! track, the prefetch and the refresh closure at once. The registry lock is
//! therefore released before a source resolves.

use std::sync::Arc;

use oxitide_core::{Playback, Quality, Resolved, SourceError, TrackRef};

use crate::sources::SourceRegistry;

pub struct Router {
    registry: Arc<SourceRegistry>,
}

impl Router {
    pub fn new(registry: Arc<SourceRegistry>) -> Self {
        Self { registry }
    }
}

impl Playback for Router {
    fn resolve(&self, track: &TrackRef, quality: Quality) -> Result<Resolved, SourceError> {
        // `lookup` clones the handle and drops the lock before returning, so a
        // blocked source (a slow network, a stalled disk) never blocks the UI
        // or another resolve.
        let (source, enabled) = self.registry.lookup(track.source()).ok_or_else(|| {
            SourceError::Unavailable(format!(
                "no source named {:?} is built in: {track}",
                track.source()
            ))
        })?;
        if !enabled {
            return Err(SourceError::Unavailable(format!(
                "source {:?} is disabled: {track}",
                track.source()
            )));
        }
        source.playback().resolve(track, quality)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::sync::Mutex;
    use std::time::Duration;

    use async_trait::async_trait;
    use oxitide_core::{
        Metadata, Source, SourceKey, SourceKind, SourceState, SourceStatus, TrackSummary,
    };

    use super::*;
    use crate::config::SourcesConfig;

    struct Tagged {
        key: SourceKey,
    }

    impl Tagged {
        fn new(key: &str) -> Self {
            Self {
                key: SourceKey::new(key).unwrap(),
            }
        }
    }

    impl Playback for Tagged {
        fn resolve(&self, _track: &TrackRef, _quality: Quality) -> Result<Resolved, SourceError> {
            Err(SourceError::Other(self.key.as_str().into()))
        }
    }

    #[async_trait]
    impl Metadata for Tagged {
        async fn track_summaries(
            &self,
            tracks: &[TrackRef],
        ) -> Result<Vec<Option<TrackSummary>>, SourceError> {
            Ok(vec![None; tracks.len()])
        }
    }

    impl Source for Tagged {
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

    /// Blocks inside `resolve` until the test releases it.
    struct Blocking {
        key: SourceKey,
        entered: Mutex<Option<Sender<()>>>,
        release: Mutex<Option<Receiver<()>>>,
    }

    impl Blocking {
        fn new(key: &str, entered: Sender<()>, release: Receiver<()>) -> Self {
            Self {
                key: SourceKey::new(key).unwrap(),
                entered: Mutex::new(Some(entered)),
                release: Mutex::new(Some(release)),
            }
        }
    }

    impl Playback for Blocking {
        fn resolve(&self, _track: &TrackRef, _quality: Quality) -> Result<Resolved, SourceError> {
            if let Some(entered) = self.entered.lock().unwrap().take() {
                let _ = entered.send(());
            }
            if let Some(release) = self.release.lock().unwrap().take() {
                let _ = release.recv();
            }
            Err(SourceError::Other("slow".into()))
        }
    }

    #[async_trait]
    impl Metadata for Blocking {
        async fn track_summaries(
            &self,
            tracks: &[TrackRef],
        ) -> Result<Vec<Option<TrackSummary>>, SourceError> {
            Ok(vec![None; tracks.len()])
        }
    }

    impl Source for Blocking {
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

    fn section(order: &[&str], disabled: &[&str]) -> SourcesConfig {
        SourcesConfig {
            order: order.iter().map(|key| (*key).to_string()).collect(),
            disabled: disabled.iter().map(|key| (*key).to_string()).collect(),
            default: order.first().copied().unwrap_or("tidal").to_string(),
        }
    }

    fn registry(sources: Vec<Arc<dyn Source>>, section: &SourcesConfig) -> Arc<SourceRegistry> {
        Arc::new(SourceRegistry::with_sources(sources, None, section))
    }

    fn track(source: &str) -> TrackRef {
        TrackRef::new(source, "1").unwrap()
    }

    #[test]
    fn dispatch_follows_the_refs_source() {
        let registry = registry(
            vec![Arc::new(Tagged::new("a")), Arc::new(Tagged::new("b"))],
            &section(&["a", "b"], &[]),
        );
        let router = Router::new(registry);
        assert_eq!(
            router.resolve(&track("a"), Quality::High).unwrap_err(),
            SourceError::Other("a".into())
        );
        assert_eq!(
            router.resolve(&track("b"), Quality::High).unwrap_err(),
            SourceError::Other("b".into())
        );
    }

    #[test]
    fn an_unknown_source_is_unavailable_and_names_it() {
        let registry = registry(vec![Arc::new(Tagged::new("a"))], &section(&["a"], &[]));
        let router = Router::new(registry);
        let error = router
            .resolve(&track("jellyfin"), Quality::High)
            .unwrap_err();
        assert!(
            error.is_track_unavailable(),
            "the engine skips the track: {error:?}"
        );
        let SourceError::Unavailable(message) = &error else {
            panic!("expected Unavailable, got {error:?}");
        };
        assert!(message.contains("jellyfin"), "{message}");
    }

    #[test]
    fn a_disabled_source_is_unavailable_and_names_it() {
        let registry = registry(
            vec![Arc::new(Tagged::new("a")), Arc::new(Tagged::new("b"))],
            &section(&["a", "b"], &["b"]),
        );
        let router = Router::new(registry);
        let error = router.resolve(&track("b"), Quality::High).unwrap_err();
        assert!(error.is_track_unavailable());
        let SourceError::Unavailable(message) = &error else {
            panic!("expected Unavailable, got {error:?}");
        };
        assert!(
            message.contains('b') && message.contains("disabled"),
            "{message}"
        );
        assert_eq!(
            router.resolve(&track("a"), Quality::High).unwrap_err(),
            SourceError::Other("a".into()),
            "the enabled source still resolves"
        );
    }

    #[test]
    fn a_resolve_does_not_hold_the_registry_lock() {
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let registry = registry(
            vec![
                Arc::new(Blocking::new("slow", entered_tx, release_rx)),
                Arc::new(Tagged::new("other")),
            ],
            &section(&["slow", "other"], &[]),
        );

        let worker = {
            let router = Router::new(Arc::clone(&registry));
            std::thread::spawn(move || router.resolve(&track("slow"), Quality::High))
        };
        entered_rx
            .recv_timeout(Duration::from_secs(10))
            .expect("the blocking source started");

        // A user setting needs the registry's write lock while the resolve is
        // still blocked inside the source.
        let (done_tx, done_rx) = mpsc::channel();
        let writer = {
            let registry = Arc::clone(&registry);
            std::thread::spawn(move || {
                let disabled = section(&["slow", "other"], &["slow"]);
                let _ = done_tx.send(!registry.set_section(&disabled).is_empty());
            })
        };
        assert_eq!(
            done_rx.recv_timeout(Duration::from_secs(10)),
            Ok(true),
            "the registry lock was held across resolve"
        );

        release_tx.send(()).unwrap();
        assert_eq!(
            worker.join().unwrap().unwrap_err(),
            SourceError::Other("slow".into())
        );
        writer.join().unwrap();
    }

    #[test]
    fn a_local_ref_reaches_the_local_catalog() {
        use oxitide_local::index::{Index, OpenStatus};
        use oxitide_local::volume::VolumeLookup;

        use crate::sources::local::testing::{temp_dir, FakeLookup};
        use crate::sources::local::{LocalLibrary, LocalSource};

        let dir = temp_dir("router");
        let lookup = FakeLookup::with(Vec::new());
        let index = Arc::new(Index::open(dir.join("local.db")).unwrap().index);
        let catalog = oxitide_local::catalog::LocalCatalog::new(
            index,
            lookup.clone() as Arc<dyn VolumeLookup + Send + Sync>,
            Vec::new(),
        )
        .unwrap();
        let local = Arc::new(LocalSource::new(lookup));
        local.attach(LocalLibrary { catalog }, OpenStatus::Ready);
        let registry = registry(
            vec![local.clone() as Arc<dyn Source>],
            &section(&["local"], &[]),
        );
        let router = Router::new(registry);

        let error = router
            .resolve(&TrackRef::parse("local:f3k9a").unwrap(), Quality::High)
            .unwrap_err();
        assert!(
            error.is_track_unavailable(),
            "the engine skips it: {error:?}"
        );
        assert!(
            error.to_string().contains("not in the local library"),
            "the catalog answered: {error}"
        );
        drop(router);
        drop(local);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
