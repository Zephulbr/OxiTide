//! The background analysis of the Local library (V2-D14, V2-D28, V2-D42; M6 T43), and the
//! stored measures AutoMix plans with.
//!
//! # Threads
//!
//! - **`oxitide-analysis`** (the job), one plain thread at the lowest OS priority
//!   (`background::lower_priority`). One track at a time: [`rules::decide`] says whether to
//!   run now, `oxitide_local::analysis::candidates` names the next track (the upcoming
//!   queue's local tracks first, then the newest, then the rest), and
//!   `oxitide_audio::analysis::analyze_file` decodes it exactly as playback does. The
//!   result (or a failure) goes through the index's writer, one short transaction. The job
//!   holds the index only for those reads and writes, never while it decodes. Memory is
//!   one track's analyser state.
//! - **`oxitide-analysis-helper`**, at normal priority: loads the stored measures the
//!   engine may ask for into [`MeasureCache`], abandons the file in flight when playback
//!   now clashes with it ([`rules::interrupts`]), reads the counts and sends the status
//!   event at most once a second ([`LOCAL_ANALYSIS_CHANGED_EVENT`]), the last change
//!   never held back.
//!
//! Both read the index on connections of their own (`oxitide_local::analysis`), so the
//! library views and the engine's track lookup are never held. The engine never waits on
//! either: its [`MeasureCache`] answers from memory.
//!
//! # What the job yields to
//!
//! See [`rules`]: a scan (and 5 s after it), a track start, resume or seek (10 s), the
//! AutoMix tail (the last 30 s with AutoMix on), battery, *Pause analysis while playing*,
//! and a perf scenario other than S16. While a local file plays from a drive that is
//! neither built into the computer nor an external disk with no seek penalty (an SSD), nor
//! an external disk the user marked to be read beside playback (`[local]
//! read_beside_playback`, read with the other settings on every decision), the files on
//! that drive are left for later ([`rules::same_drive_yields`]). Only a stop, *Analyse
//! library* turned off, Local going, *Pause analysis while playing* or a same-drive clash
//! (a mark cleared included) abandons the file in flight; the rest wait for it to finish.
//!
//! # Missing files
//!
//! A file that fails and is then not there, on a drive that is, has its location marked
//! unavailable (as playback does, V2-D35): it is not picked again, and the status counts
//! it as `missing` until a rescan finds the file again (or removes it) or *Forget missing*
//! does.
//!
//! # The event
//!
//! While the main window is hidden to the tray the status is kept and not sent; the
//! latest one goes out when the window shows (`window::main_hidden`).
//!
//! Nothing here logs a tag value or a path.

pub mod cache;
pub mod power;
pub mod rules;
mod service;
pub mod watch;

#[cfg(test)]
mod e2e;
#[cfg(test)]
pub(crate) mod testing;

use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use oxitide_core::SourceActivity;
use oxitide_local::audio_key::LOCAL_SOURCE_KEY;
use oxitide_local::index::Index;
use oxitide_local::volume::{VolumeId, VolumeLookup};
use serde::Serialize;
use tauri::{AppHandle, Manager};

pub use cache::MeasureCache;
pub use service::{AnalysisHost, AnalysisService, HostInputs, Timing};
pub use watch::PlaybackWatch;

use crate::sources::local::LocalSource;
use crate::state::AppState;
use rules::{PauseReason, PerfMode};

/// The status event (`AnalysisStatus` as its payload), sent at most once a second when
/// the status changed. Not forwarded to the phone.
pub const LOCAL_ANALYSIS_CHANGED_EVENT: &str = "local_analysis_changed";

/// How long a battery reading is reused.
const POWER_READ_EVERY: Duration = Duration::from_secs(10);

/// What `local_analysis_status` answers and the event carries.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct AnalysisStatus {
    /// Tracks with an analysis of this build's version.
    pub analysed: u64,
    /// Tracks without one whose last try failed (the progress line counts them as done).
    pub failed: u64,
    /// Tracks in the Local library.
    pub total: u64,
    /// Tracks still to analyse whose file is on a drive that is away.
    pub away: u64,
    /// Tracks neither analysed nor failed whose file is gone although its drive is there
    /// (the index marks the location unavailable), or that have no location: they wait for
    /// a rescan or *Forget missing* (`oxitide_local::analysis::missing`). Never counted in
    /// `away`.
    pub missing: u64,
    /// A track is being analysed now.
    pub running: bool,
    /// Why nothing is analysed now; `null` while running, and when everything is done.
    pub paused_reason: Option<PauseReason>,
}

/// The status with Local off or not open yet.
pub fn unavailable() -> AnalysisStatus {
    AnalysisStatus {
        paused_reason: Some(PauseReason::Unavailable),
        ..AnalysisStatus::default()
    }
}

/// The service as the app runs it.
pub struct LocalAnalysisHost {
    pub source: Weak<LocalSource>,
    pub app: AppHandle,
    pub perf: PerfMode,
    power: Mutex<Option<(Instant, bool)>>,
}

impl LocalAnalysisHost {
    pub fn new(source: Weak<LocalSource>, app: AppHandle) -> Self {
        let scenario = std::env::var(crate::perf::SCENARIO_ENV).ok();
        Self {
            source,
            app,
            perf: PerfMode::of(scenario.as_deref()),
            power: Mutex::new(None),
        }
    }

    fn on_battery(&self, now: Instant) -> bool {
        let mut last = self
            .power
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((at, value)) = *last {
            if now.saturating_duration_since(at) < POWER_READ_EVERY {
                return value;
            }
        }
        let value = power::on_battery().unwrap_or(false);
        *last = Some((now, value));
        value
    }
}

impl AnalysisHost for LocalAnalysisHost {
    /// Upgraded for one call and dropped before it returns, so removing Local can delete
    /// `local.db`.
    fn index(&self) -> Option<Arc<Index>> {
        self.source.upgrade()?.host()?.index()
    }

    fn lookup(&self) -> Arc<dyn VolumeLookup + Send + Sync> {
        match self.source.upgrade() {
            Some(source) => source.lookup(),
            None => Arc::new(oxitide_local::volume::OsVolumeLookup),
        }
    }

    fn inputs(&self, now: Instant) -> HostInputs {
        let Some(source) = self.source.upgrade() else {
            return HostInputs::default();
        };
        let state = self.app.state::<AppState>();
        let (enabled, pause_while_playing, automix, marked_drives, tracks_at_once) = {
            let config = state.config.lock().unwrap_or_else(|p| p.into_inner());
            let crossfade = &config.dsp.crossfade;
            (
                config.local.analysis,
                config.local.analysis_pause_while_playing,
                crossfade.duration_ms > 0 && oxitide_audio::automix::active(crossfade),
                // Under the same lock: no read of its own (an empty list allocates nothing).
                config.local.read_beside_playback.clone(),
                config.local.tracks_at_once(),
            )
        };
        let local_ready = source.host().is_some()
            && state.sources.info(LOCAL_SOURCE_KEY).is_some_and(|info| {
                matches!(
                    info.state,
                    oxitide_core::SourceState::Ready | oxitide_core::SourceState::Unavailable
                )
            });
        HostInputs {
            enabled,
            pause_while_playing,
            perf: Some(self.perf),
            local_ready,
            scan_running: !matches!(
                oxitide_core::Source::activity(&*source),
                SourceActivity::None
            ),
            on_battery: self.on_battery(now),
            automix,
            marked_drives,
            tracks_at_once,
            seen: source.watch().seen(now),
        }
    }

    fn changed(&self, status: &AnalysisStatus) {
        use tauri::Emitter;
        let _ = self.app.emit(LOCAL_ANALYSIS_CHANGED_EVENT, status);
    }

    fn away_volumes(&self) -> Vec<VolumeId> {
        self.source
            .upgrade()
            .map(|source| source.away_volumes())
            .unwrap_or_default()
    }

    fn window_hidden(&self) -> bool {
        crate::window::main_hidden()
    }
}

/// `local_analysis_status`: memory only.
pub fn status(state: &AppState) -> AnalysisStatus {
    state
        .sources
        .local()
        .and_then(|source| source.analysis().map(AnalysisService::status))
        .unwrap_or_else(unavailable)
}
