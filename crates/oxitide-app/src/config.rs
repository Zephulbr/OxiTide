use std::fs;
use std::path::{Path, PathBuf};

use oxitide_audio::dsp::DspSettings;
use oxitide_audio::output::{ExclusiveFallback, OutputMode};
use oxitide_local::volume::{LibraryRoot, VolumeId};
use serde::{Deserialize, Serialize};

use crate::player::QualityDto;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub audio: AudioConfig,
    pub streaming: StreamingConfig,
    pub ui: UiConfig,
    pub cache: CacheConfig,
    pub integrations: IntegrationsConfig,
    pub scrobbling: ScrobblingConfig,
    pub history: HistoryConfig,
    pub content: ContentConfig,
    pub hotkeys: HotkeysConfig,
    /// The in-app keyboard shortcuts the user changed (UP-D2): action id → up to
    /// [`SHORTCUT_SLOTS`] accelerators, `""` for an empty slot. An action that is
    /// not here keeps the UI's default (`lib/shortcuts.ts`), so the table holds
    /// only changes. The UI owns the action list and the key format.
    pub shortcuts: std::collections::BTreeMap<String, Vec<String>>,
    /// Sound processing (Track 7): EQ, ReplayGain, crossfade. All off by default.
    pub dsp: DspSettings,
    /// Hi-Fi Rack mode options (Track 9.5).
    pub rack: RackConfig,
    /// Glass's window material and tint (2.1, TA-D3).
    pub glass: GlassConfig,
    /// Linux only (2.1).
    pub linux: LinuxConfig,
    /// Phone remote (Track 11). Off by default.
    pub remote: RemoteConfig,
    /// Update checks (Track 12). On by default.
    pub updates: UpdatesConfig,
    /// Queue behaviour (Autoplay).
    pub playback: PlaybackConfig,
    /// Sources (V2-D2): order, enablement and the start-up default.
    pub sources: SourcesConfig,
    /// Local library folders and folder art (V2-D7, V2-D30). A config without
    /// the section has none.
    pub local: LocalConfig,
    /// TIDAL Connect casting (M6b, TC-D3, TC-D9). A config without the section
    /// (every 1.x config) reads as the defaults.
    pub connect: ConnectConfig,
}

/// What *When I quit while casting* does (TC-D3, TC-D9).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectOnQuit {
    /// Ask with the quit dialog (the default).
    #[default]
    Ask,
    /// Stop the device (`endSession {stopCasting: true}`).
    Stop,
    /// Leave the device playing (no `endSession`, the cloud queue kept).
    Leave,
}

/// `[connect]`: TIDAL Connect casting (spec `2026-11-25-oxitide-tidal-connect-design.md`,
/// TC-D3, TC-D9, §8). Known devices live in `cast_devices.json` and a running cast in
/// `cast.json`, never here.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConnectConfig {
    pub on_quit: ConnectOnQuit,
    /// *Show Connect devices*: off by default (owner, 2026-11-28), and off opens no mDNS
    /// socket.
    pub show_devices: bool,
    /// *Keep a cast log*: `None` (the default) is the build's default, on in a preview
    /// build and off in a release build ([`crate::identity::CAST_LOG_DEFAULT`]); a choice
    /// in Settings stores `Some`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cast_log: Option<bool>,
}

impl ConnectConfig {
    /// Whether the cast log is kept: the stored choice, else the build's default.
    pub fn cast_log_enabled(&self) -> bool {
        self.cast_log_enabled_with(crate::identity::CAST_LOG_DEFAULT)
    }

    /// [`Self::cast_log_enabled`] for a given build default (tests check both builds).
    pub fn cast_log_enabled_with(&self, build_default: bool) -> bool {
        self.cast_log.unwrap_or(build_default)
    }
}

/// `[sources]`: which sources run, their order and the start-up default
/// (V2-D2 / V2-D11). A 1.x config has no section and reads as TIDAL enabled
/// and default.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SourcesConfig {
    /// Source keys in sidebar order. Keys this build does not know are kept on
    /// write, so a newer build's source is not dropped by an older one.
    pub order: Vec<String>,
    /// Source keys switched off (V2-D36: hidden, and their refs unavailable).
    pub disabled: Vec<String>,
    /// The source a fresh start opens; must name an enabled source.
    pub default: String,
}

impl Default for SourcesConfig {
    fn default() -> Self {
        Self {
            order: vec![crate::sources::TIDAL_KEY.to_string()],
            disabled: Vec::new(),
            default: crate::sources::TIDAL_KEY.to_string(),
        }
    }
}

/// `[local]`: the Local source's library folders (V2-D7), whether a folder
/// image is preferred over the embedded cover (V2-D30), and the background
/// analysis (V2-D28).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalConfig {
    /// Library folders, each stored as its volume identity and the path inside
    /// that volume, so a drive that returns under another letter still matches.
    pub roots: Vec<LibraryRoot>,
    pub prefer_folder_art: bool,
    /// *Analyse library*: the background analysis job runs (on by default; a
    /// config from before it reads as on). Off stops the job; stored analyses
    /// stay and AutoMix keeps using them.
    pub analysis: bool,
    /// *Pause analysis while playing* (off by default).
    pub analysis_pause_while_playing: bool,
    /// *Tracks analysed at once* while nothing plays (owner, 2026-12-05): 1 (the default,
    /// also for a `[local]` written before it), 2 or 4. While something plays the job
    /// analyses one track at a time whatever this says. Read through
    /// [`LocalConfig::tracks_at_once`], which keeps it in range.
    pub analysis_tracks_at_once: u32,
    /// The hour (0 to 23, local time) the local mixes' day starts at: they reshuffle
    /// then (V2-D15). 4 by default, also for a `[local]` written before it; a value past
    /// 23 reads as 23.
    pub mixes_day_start_hour: u32,
    /// The drives the user marked to be read beside playback (M6 T51): external disks
    /// that do not say they have no seek penalty, which the analysis would otherwise leave
    /// to playback while a file on them plays. Stored volume ids, one per drive (two
    /// folders on one drive share it), kept while the drive is away. Empty by default, also
    /// for a `[local]` written before it. A mark on a drive of another class changes
    /// nothing (`analysis::rules::same_drive_yields`).
    pub read_beside_playback: Vec<VolumeId>,
    /// *Artist pictures from TIDAL* (V2-D44): look up local artists' pictures on TIDAL
    /// with the signed-in account. Off by default, also for a `[local]` written before
    /// it: a lookup sends artist names and album titles to TIDAL.
    pub fetch_artist_pictures: bool,
    /// *Missing covers from MusicBrainz* (V2-D44): look up the covers of albums whose
    /// files have none on MusicBrainz and the Cover Art Archive. Off by default, also
    /// for a `[local]` written before it.
    pub fetch_missing_covers: bool,
}

impl Default for LocalConfig {
    fn default() -> Self {
        Self {
            roots: Vec::new(),
            prefer_folder_art: false,
            analysis: true,
            analysis_pause_while_playing: false,
            analysis_tracks_at_once: 1,
            mixes_day_start_hour: crate::mixes::rules::DEFAULT_DAY_START_HOUR,
            read_beside_playback: Vec::new(),
            fetch_artist_pictures: false,
            fetch_missing_covers: false,
        }
    }
}

impl LocalConfig {
    /// The values *Tracks analysed at once* offers.
    pub const TRACKS_AT_ONCE: [u32; 3] = [1, 2, 4];

    /// *Tracks analysed at once* as one of [`LocalConfig::TRACKS_AT_ONCE`]: a value a hand
    /// edit put between two is rounded down, 0 reads as 1 and anything past 4 as 4.
    pub fn tracks_at_once(&self) -> usize {
        Self::TRACKS_AT_ONCE
            .iter()
            .rev()
            .find(|&&offered| offered <= self.analysis_tracks_at_once)
            .copied()
            .unwrap_or(1) as usize
    }

    /// Stores *Tracks analysed at once* as the offered value at or below `count`.
    pub fn set_tracks_at_once(&mut self, count: u32) {
        self.analysis_tracks_at_once = count;
        self.analysis_tracks_at_once = self.tracks_at_once() as u32;
    }

    /// Sets or clears the mark of `volume` (one entry per drive, kept sorted).
    pub fn mark_read_beside_playback(&mut self, volume: &VolumeId, on: bool) {
        self.read_beside_playback.retain(|known| known != volume);
        if on {
            self.read_beside_playback.push(volume.clone());
            self.read_beside_playback.sort();
        }
    }

    /// Drops the marks of drives no library folder is on any more (a folder removed).
    pub fn keep_marks_of_folders(&mut self) {
        let roots = &self.roots;
        self.read_beside_playback
            .retain(|volume| roots.iter().any(|root| &root.volume == volume));
    }
}

/// `[playback]`: what happens around the queue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaybackConfig {
    /// Keep playing similar tracks when the queue ends (TIDAL parity: on).
    pub autoplay: bool,
}

impl Default for PlaybackConfig {
    fn default() -> Self {
        Self { autoplay: true }
    }
}

pub const REMOTE_DEFAULT_PORT: u16 = crate::identity::REMOTE_DEFAULT_PORT;

/// Phone remote preferences (`[remote]`, spec §5.3). Paired devices live in
/// `remote.json`, never here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RemoteConfig {
    pub enabled: bool,
    /// First port tried; the server falls back through `port + 9`.
    pub port: u16,
    /// Address for the pairing QR; empty picks automatically.
    pub interface: String,
    /// New phones need a click on the PC before they pair.
    pub approve_new_devices: bool,
}

impl Default for RemoteConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            port: REMOTE_DEFAULT_PORT,
            interface: String::new(),
            approve_new_devices: true,
        }
    }
}

/// Keep the port out of the privileged range and leave room for the
/// nine-port fallback.
pub fn clamp_remote_port(port: u16) -> u16 {
    port.clamp(1024, u16::MAX - 9)
}

/// One output device's picker settings (`[audio.devices."<id>"]`, spec
/// `2026-11-05-oxitide-output-device-picker-design.md` §6.3). Everything is
/// optional; an entry holding only defaults is not kept unless the device is
/// selected or pinned (it then remembers the device's last name).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DevicePrefs {
    /// The clean name last seen, for a "Not connected" row.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The system's full name last seen (id-drift matching).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub system_name: String,
    /// The connection last seen (`usb`, `hdmi`, …; id-drift matching).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub transport: String,
    /// Display-only name; empty shows the device's own name.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub nickname: String,
    /// `""` = from the device type, `"none"`, or a Lucide icon name.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub icon: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    #[serde(skip_serializing_if = "is_shared")]
    pub mode: OutputMode,
}

fn is_shared(mode: &OutputMode) -> bool {
    *mode == OutputMode::Shared
}

impl DevicePrefs {
    /// True when nothing the user chose is stored.
    pub fn is_default_choice(&self) -> bool {
        self.nickname.is_empty()
            && self.icon.is_empty()
            && !self.hidden
            && self.mode == OutputMode::Shared
    }
}

/// Icons a device can be given (`DevicePrefs::icon`).
pub const DEVICE_ICONS: &[&str] = &[
    "",
    "none",
    "speaker",
    "headphones",
    "radio-receiver",
    "monitor",
    "tv",
    "laptop",
    "usb",
    "bluetooth",
    "audio-lines",
    "cable",
    "radio",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    /// Empty string means the system default device.
    pub output_device: String,
    /// The old global exclusive switch. Read once and moved onto the selected
    /// device (`migrate_devices`); never written.
    #[serde(skip_serializing)]
    pub exclusive: bool,
    pub exclusive_fallback: ExclusiveFallback,
    /// Slider position; the engine applies the audio taper
    /// (`oxitide_audio::output::volume_gain`) when it scales samples.
    pub volume: f32,
    /// Set once `volume` is a tapered slider position. Older configs stored
    /// it as a linear gain; `Config::load_from` converts them so a saved
    /// level keeps its loudness. Missing from a file means old (`false`),
    /// a fresh config starts tapered.
    #[serde(default)]
    pub volume_tapered: bool,
    /// Ask before turning exclusive mode on: it sets the in-app volume to
    /// 100% and leaves the level to the device. Off once the user ticks
    /// "Don't show again".
    pub exclusive_volume_warning: bool,
    /// Devices in the quality menu, in pin order.
    pub pinned: Vec<String>,
    /// Per-device settings, by device id (`""` is System default). Last, so
    /// TOML writes it as sub-tables after the plain values.
    pub devices: std::collections::BTreeMap<String, DevicePrefs>,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            output_device: String::new(),
            exclusive: false,
            exclusive_fallback: ExclusiveFallback::Shared,
            volume: 1.0,
            volume_tapered: true,
            exclusive_volume_warning: true,
            pinned: Vec::new(),
            devices: std::collections::BTreeMap::new(),
        }
    }
}

impl AudioConfig {
    /// The mode `id` plays in. ASIO is always exclusive.
    pub fn mode_for(&self, id: &str) -> OutputMode {
        if oxitide_audio::output::is_asio_device(id) {
            return OutputMode::Exclusive;
        }
        self.devices
            .get(id)
            .map(|prefs| prefs.mode)
            .unwrap_or_default()
    }

    /// Drop entries that hold no choice and belong to no selected or pinned
    /// device.
    pub fn prune_devices(&mut self) {
        let keep: std::collections::HashSet<String> = self
            .pinned
            .iter()
            .cloned()
            .chain(std::iter::once(self.output_device.clone()))
            .collect();
        self.devices
            .retain(|id, prefs| !prefs.is_default_choice() || keep.contains(id));
    }

    /// The old global `exclusive = true` becomes the selected device's mode
    /// (spec DP-D3); every other device starts Shared.
    fn migrate_exclusive(&mut self) {
        if self.exclusive {
            let id = self.output_device.clone();
            let prefs = self.devices.entry(id).or_default();
            prefs.mode = OutputMode::Exclusive;
            self.exclusive = false;
        }
    }

    /// Saved ALSA routes (`sysdefault:`, `plughw:`, `default`, numeric `hw:`)
    /// become the one-row-per-PCM ids (spec §6.3), across the selection, the
    /// pins and the per-device settings.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn migrate_alsa_ids(&mut self, card_ids: &[String]) {
        use oxitide_audio::devices::migrate_alsa_id;
        self.output_device = migrate_alsa_id(&self.output_device, card_ids);
        let mut pinned = Vec::new();
        for id in self
            .pinned
            .drain(..)
            .map(|id| migrate_alsa_id(&id, card_ids))
        {
            if !id.is_empty() && !pinned.contains(&id) {
                pinned.push(id);
            }
        }
        self.pinned = pinned;
        let devices = std::mem::take(&mut self.devices);
        for (id, prefs) in devices {
            self.devices
                .entry(migrate_alsa_id(&id, card_ids))
                .or_insert(prefs);
        }
    }

    fn migrate_devices(&mut self) {
        #[cfg(target_os = "linux")]
        self.migrate_alsa_ids(&oxitide_audio::alsa_output::card_ids());
        self.migrate_exclusive();
    }

    /// A linear-gain volume from before the taper becomes the slider position
    /// with the same gain.
    fn migrate_volume(&mut self) {
        if !self.volume_tapered {
            self.volume = oxitide_audio::output::volume_position(self.volume);
            self.volume_tapered = true;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StreamingConfig {
    pub quality: QualityDto,
    /// Play the best available quality and report it instead of erroring.
    pub allow_fallback: bool,
}

impl Default for StreamingConfig {
    fn default() -> Self {
        Self {
            quality: QualityDto::Lossless,
            allow_fallback: true,
        }
    }
}

/// How the player bar renders the stream quality.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QualityDisplay {
    #[default]
    Compact,
    Detailed,
}

/// Visual mode. Plan 10 ships Instrument; Plan 11 adds `Atmosphere` and flips
/// the default. Instrument is labelled "Studio" in the UI; the stored id stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiMode {
    Instrument,
    #[default]
    Atmosphere,
    /// Hi-Fi Rack (Track 9.5): its own shell and custom units.
    Rack,
    /// Atmosphere over the desktop instead of the cover (2.1, TA-D1). The file
    /// never says `mode = "glass"`: see [`UiConfig::glass`].
    Glass,
}

/// What the compact Rack deck shows (RK-D5). The expanded deck is always the
/// turntable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeckFace {
    Transport,
    Cd,
    #[default]
    Display,
}

/// The amplifier's meter style (RK-D6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MeterStyle {
    #[default]
    Needles,
    Bars,
    Led,
    Spectrum,
}

/// The expanded deck's extra unit (between the amp and Now playing). `Auto`
/// shows the level recorder when the amp already shows a spectrum, otherwise
/// the spectrum, so the two never duplicate. Kept after the owner's live
/// comparison (2026-10-09): spectrum, recorder, tuner, eq.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnalyzerStyle {
    /// Briefly offered options that were dropped ("none", "cassette") load as Auto.
    #[default]
    #[serde(alias = "none", alias = "cassette")]
    Auto,
    Spectrum,
    /// Chart-recorder strip of L/R programme level. Briefly shipped as a
    /// waterfall, then a stereo scope; both values load as the recorder.
    #[serde(alias = "waterfall", alias = "scope")]
    Recorder,
    /// FM-tuner dial whose pointer travels the track's timeline.
    Tuner,
    /// The graphic EQ, reachable inside Now Playing.
    Eq,
}

/// Lamp colour (RK-D8): five presets or the cover's hue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LampColor {
    #[default]
    Amber,
    Blue,
    Green,
    Red,
    White,
    Cover,
}

pub const LAMP_BRIGHTNESS_MIN: u8 = 40;
pub const LAMP_BRIGHTNESS_MAX: u8 = 100;

pub fn clamp_lamp_brightness(value: u8) -> u8 {
    value.clamp(LAMP_BRIGHTNESS_MIN, LAMP_BRIGHTNESS_MAX)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RackConfig {
    pub deck_face: DeckFace,
    pub meters: MeterStyle,
    pub analyzer: AnalyzerStyle,
    pub lamp: LampColor,
    /// Show the optional graphic-EQ unit in the rack column.
    pub eq_unit: bool,
    /// Percent, 40–100: scales lamp lightness and glow.
    pub lamp_brightness: u8,
}

impl Default for RackConfig {
    fn default() -> Self {
        Self {
            deck_face: DeckFace::Display,
            meters: MeterStyle::Needles,
            analyzer: AnalyzerStyle::Auto,
            lamp: LampColor::Amber,
            eq_unit: true,
            lamp_brightness: LAMP_BRIGHTNESS_MAX,
        }
    }
}

impl RackConfig {
    pub fn clamped(mut self) -> Self {
        self.lamp_brightness = clamp_lamp_brightness(self.lamp_brightness);
        self
    }
}

/// What Windows draws behind the page in Glass: the blurred desktop and windows
/// (Acrylic), or the wallpaper alone (Mica).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GlassMaterial {
    #[default]
    Acrylic,
    Mica,
}

/// The colour laid over Glass's material: the cover's, held dark enough for the
/// text; the same with more of its colour; or the room's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TintColor {
    #[default]
    Cover,
    Vivid,
    Room,
}

/// `[glass]`. The tints are positions on the slider (0–100); the UI maps them to
/// an alpha of 0–80 %. Each material keeps its own: Acrylic shows more and needs
/// less.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GlassConfig {
    pub material: GlassMaterial,
    pub tint_color: TintColor,
    pub acrylic_tint: u8,
    pub mica_tint: u8,
    /// Linux: over the wallpaper.
    pub wallpaper_tint: u8,
}

impl Default for GlassConfig {
    fn default() -> Self {
        Self {
            material: GlassMaterial::Acrylic,
            tint_color: TintColor::Cover,
            acrylic_tint: 25,
            mica_tint: 55,
            wallpaper_tint: 40,
        }
    }
}

impl GlassConfig {
    pub fn clamped(mut self) -> Self {
        self.acrylic_tint = self.acrylic_tint.min(100);
        self.mica_tint = self.mica_tint.min(100);
        self.wallpaper_tint = self.wallpaper_tint.min(100);
        self
    }
}

/// Color theme. Orthogonal to `UiMode`; `System` follows the OS preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Dark,
    Light,
    System,
}

impl Theme {
    /// Whether this is the dark theme; `os_dark` answers for `System`.
    pub fn is_dark(self, os_dark: bool) -> bool {
        match self {
            Theme::Dark => true,
            Theme::Light => false,
            Theme::System => os_dark,
        }
    }
}

/// Studio (Instrument) surface colours in the dark theme: the warm brown
/// original, neutral greys, or pure black for OLED screens. Light keeps its
/// warm paper whatever this says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InstrumentTone {
    #[default]
    Warm,
    Neutral,
    Black,
    /// The desktop's own colours (Linux, LX-D14), light ones too. Never in the file, where it is
    /// [`UiConfig::desktop_tone`].
    Desktop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Typeface {
    /// Mode default: Manrope in Atmosphere, Inter in Instrument.
    #[default]
    Auto,
    Manrope,
    Inter,
    System,
    Custom,
}

/// Dynamic cover color (spec §5.4). Full by default in every mode (Rack ignores
/// it); the former per-mode `auto` reads back as Full.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DynamicColor {
    #[default]
    #[serde(alias = "auto")]
    Full,
    Accent,
    Off,
}

/// Where the accent colour comes from (TA-D4; plan P-9). A new key beside
/// `dynamic_color`, so an older version still reads its own. Unset, the older key decides,
/// in the UI (`resolveAccent`): off is the brand's accent, anything else the cover's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AccentSource {
    /// The playing cover; `dynamic_color` says how much of it.
    Cover,
    /// The desktop's own accent.
    System,
    /// `accent_custom`.
    Custom,
    /// The brand's.
    Oxitide,
}

/// The custom accent until the user picks one: an amber like the logo's, light enough to stay
/// as it is in the dark theme.
pub const DEFAULT_ACCENT: &str = "#e8a868";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Density {
    #[default]
    Comfortable,
    Compact,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CoverShape {
    #[default]
    Disc,
    Sleeve,
}

/// The record at the end of the sidebar's playing playlist row (2026-12-19):
/// its left half shows, centred on the row's edge. Large is the cover's height
/// (it follows the density); Medium is 30 px.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SidebarRecordSize {
    Medium,
    #[default]
    Large,
}

/// How much of the sidebar record's visible half fades out toward the row's
/// edge: Long fades all of it (Home's carousel edge), Medium keeps the first
/// third solid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SidebarRecordFade {
    #[default]
    Long,
    Medium,
}

/// How the player bar and the queue sit in the default shell (Atmosphere and
/// Instrument; Rack has its own shell): docked to the window edges, or
/// floating as inset cards over the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PanelStyle {
    #[default]
    Docked,
    Floating,
}

/// The jamming cat's coat (CatJam, CJ-D12); mirrors `COAT_IDS` in
/// `ui/src/lib/catjamSprite.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CatjamCoat {
    #[default]
    White,
    Black,
    Ginger,
    Grey,
    Tuxedo,
    Cream,
}

/// The jamming cat's size in percent of its 32 px sprite. Capped so it fits
/// the player bar.
pub fn clamp_catjam_scale(percent: u32) -> u32 {
    percent.clamp(100, 200)
}

/// `[ui] language` value that follows the operating system's language.
pub const SYSTEM_LANGUAGE: &str = "system";

/// A storable `[ui] language` value: `"system"` or a short BCP 47 code
/// (letters, digits, hyphens; at most 16 chars). Whether a catalog exists is
/// the UI's call; this only keeps junk out of the config.
pub fn valid_language(value: &str) -> bool {
    value == SYSTEM_LANGUAGE
        || (!value.is_empty()
            && value.len() <= 16
            && value.starts_with(|c: char| c.is_ascii_alphabetic())
            && value.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
}

/// Interface zoom bounds and step in percent (v1.1 spec §12, A-5).
pub const ZOOM_MIN: u32 = 80;
pub const ZOOM_MAX: u32 = 150;
pub const ZOOM_STEP: u32 = 10;
pub const ZOOM_DEFAULT: u32 = 100;

/// Rounds `percent` to the nearest step and clamps it to 80–150 %.
pub fn clamp_zoom(percent: u32) -> u32 {
    let rounded = (percent.saturating_add(ZOOM_STEP / 2) / ZOOM_STEP) * ZOOM_STEP;
    rounded.clamp(ZOOM_MIN, ZOOM_MAX)
}

/// Spec §7.1: the queue rail docks at 260–420px.
pub fn clamp_queue_width(px: u32) -> u32 {
    px.clamp(260, 420)
}

/// The floating panels' dim in percent (TA-D11). Under 10 the text over the
/// page gets hard to read.
pub fn clamp_panel_dim(percent: u32) -> u32 {
    percent.clamp(10, 90)
}

/// The glass's blur radius in px (TA-D11). With no blur the text behind a panel
/// would show through sharp.
pub fn clamp_panel_blur(px: u32) -> u32 {
    px.clamp(10, 60)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    pub quality_display: QualityDisplay,
    pub mode: UiMode,
    /// Only in the file, where Glass is `mode = "atmosphere"` with
    /// `glass = true`: 2.0 does not know a fourth mode, and a mode it does not know
    /// makes it drop every setting. It ignores this key and shows Atmosphere.
    /// [`Config::parse`] and [`Config::to_toml`] do the change; everywhere else
    /// this is false and `mode` says it all.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub glass: bool,
    pub theme: Theme,
    pub instrument_tone: InstrumentTone,
    /// Only in the file, as `glass` is and for its reason: the Desktop tone is
    /// `instrument_tone = "neutral"`, which an older version shows, with this.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub desktop_tone: bool,
    pub typeface: Typeface,
    /// Font family name used when `typeface == Custom`.
    pub custom_typeface: String,
    pub density: Density,
    pub cover_shape: CoverShape,
    pub dynamic_color: DynamicColor,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<AccentSource>,
    /// `#rrggbb`, used while `accent` is `custom`.
    pub accent_custom: String,
    pub queue_width: u32,
    pub player_bar_style: PanelStyle,
    pub queue_style: PanelStyle,
    /// Launch the window in the mini player (spec MP-D7); default off.
    pub start_in_mini: bool,
    pub oneko: bool,
    /// The jamming cat on the player bar cover (CatJam); default off.
    pub catjam: bool,
    pub catjam_coat: CatjamCoat,
    /// Percent of the sprite's 32 px (100–200).
    pub catjam_scale: u32,
    /// The collapsed sidebar and the closed queue expand as overlays on hover.
    pub hover_panels: bool,
    /// Hairlines between the rows of track lists; default on.
    pub row_separators: bool,
    /// The sidebar's playing record, one setting for every mode (not a look).
    pub sidebar_record_size: SidebarRecordSize,
    pub sidebar_record_fade: SidebarRecordFade,
    /// Film grain over the background, in the looks that have it; default on.
    /// One setting for all of them, as the two below (not a look).
    pub grain: bool,
    /// The floating panels' glass (the hover sidebar, the floating queue, the
    /// player bar; TA-D11): percent of room colour over the blurred page
    /// (10–90), and the blur radius of all glass in px (10–60).
    pub panel_dim: u32,
    pub panel_blur: u32,
    /// Close hides the window to the tray instead of exiting (QoL-D3).
    pub close_to_tray: bool,
    /// Icons on the output picker's rows and the quality menu; default on.
    pub device_icons: bool,
    /// UI language: `"system"` (follow the OS, resolved by the UI) or a
    /// catalog code (`de`, `zh-Hant`…). Unknown codes act as `"system"`.
    pub language: String,
    /// Interface zoom in percent (80–150, steps of 10; A-5). The mini player
    /// ignores it.
    pub zoom: u32,
    pub window_width: u32,
    pub window_height: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_x: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_y: Option<i32>,
    pub window_maximized: bool,
    /// Onboarding (V2-D37) is finished, or was never needed: a 1.x session that
    /// restores marks it. The start gate reads it, so it survives a restart.
    pub onboarded: bool,
    /// The search scope picked last (UP-D1): `"all"` or a source key. A key whose
    /// source no longer searches acts as `"all"`; the UI decides.
    pub search_scope: String,
    /// The look each mode had when it was last left (`[ui.looks.<mode>]`).
    /// The flat fields above are always the active mode's.
    pub looks: ModeLooks,
}

/// How many keys one in-app shortcut can have (UP-D2).
pub const SHORTCUT_SLOTS: usize = 2;

/// A storable in-app shortcut: an action id (lowercase letters, digits and
/// `-`, at most 48 chars) and at most [`SHORTCUT_SLOTS`] accelerators, each at
/// most 64 chars of letters, digits and `+` (`""` is an empty slot). The UI
/// decides what the ids and keys mean; this only keeps junk out of the config.
pub fn valid_shortcut(action: &str, keys: &[String]) -> bool {
    let id_ok = !action.is_empty()
        && action.len() <= 48
        && action
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    let keys_ok = keys.len() <= SHORTCUT_SLOTS
        && keys.iter().all(|key| {
            key.len() <= 64 && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '+')
        });
    id_ok && keys_ok
}

/// `[ui] search_scope` meaning every source that searches.
pub const SEARCH_SCOPE_ALL: &str = "all";

/// A storable search scope: `"all"` or a source-key shape (lowercase letters,
/// digits, `-` and `_`; at most 32 chars). Whether the source exists is the UI's
/// call; this only keeps junk out of the config.
pub fn valid_search_scope(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 32
        && value
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// One mode's text, layout and Dynamic color settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModeLook {
    pub typeface: Typeface,
    pub custom_typeface: String,
    pub density: Density,
    pub row_separators: bool,
    pub cover_shape: CoverShape,
    pub player_bar_style: PanelStyle,
    pub queue_style: PanelStyle,
    pub hover_panels: bool,
    pub dynamic_color: DynamicColor,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<AccentSource>,
    pub accent_custom: String,
}

impl Default for ModeLook {
    fn default() -> Self {
        UiConfig::default().look()
    }
}

/// A mode is `None` until it is first left, so its first visit keeps the
/// look it is switched in with.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModeLooks {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub atmosphere: Option<ModeLook>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instrument: Option<ModeLook>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rack: Option<ModeLook>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glass: Option<ModeLook>,
}

impl ModeLooks {
    fn slot(&mut self, mode: UiMode) -> &mut Option<ModeLook> {
        match mode {
            UiMode::Atmosphere => &mut self.atmosphere,
            UiMode::Instrument => &mut self.instrument,
            UiMode::Rack => &mut self.rack,
            UiMode::Glass => &mut self.glass,
        }
    }
}

impl UiConfig {
    pub fn look(&self) -> ModeLook {
        ModeLook {
            typeface: self.typeface,
            custom_typeface: self.custom_typeface.clone(),
            density: self.density,
            row_separators: self.row_separators,
            cover_shape: self.cover_shape,
            player_bar_style: self.player_bar_style,
            queue_style: self.queue_style,
            hover_panels: self.hover_panels,
            dynamic_color: self.dynamic_color,
            accent: self.accent,
            accent_custom: self.accent_custom.clone(),
        }
    }

    fn apply_look(&mut self, look: ModeLook) {
        self.typeface = look.typeface;
        self.custom_typeface = look.custom_typeface;
        self.density = look.density;
        self.row_separators = look.row_separators;
        self.cover_shape = look.cover_shape;
        self.player_bar_style = look.player_bar_style;
        self.queue_style = look.queue_style;
        self.hover_panels = look.hover_panels;
        self.dynamic_color = look.dynamic_color;
        self.accent = look.accent;
        self.accent_custom = look.accent_custom;
    }

    /// Chooses the accent's source. The cover needs a `dynamic_color` that uses it.
    pub fn set_accent(&mut self, source: AccentSource) {
        self.accent = Some(source);
        if source == AccentSource::Cover && self.dynamic_color == DynamicColor::Off {
            self.dynamic_color = DynamicColor::Full;
        }
    }

    /// The file's `glass = true` back into the mode. Beside another mode it means
    /// nothing: the mode was changed by a version that does not know Glass.
    fn read_glass(&mut self) {
        if std::mem::take(&mut self.glass) && self.mode == UiMode::Atmosphere {
            self.mode = UiMode::Glass;
        }
    }

    /// The file's `desktop_tone = true` back into the tone. Beside another tone it means
    /// nothing: the tone was changed by a version that does not know it.
    fn read_desktop_tone(&mut self) {
        if std::mem::take(&mut self.desktop_tone) && self.instrument_tone == InstrumentTone::Neutral
        {
            self.instrument_tone = InstrumentTone::Desktop;
        }
    }

    /// Stores the active look under the mode being left and restores the
    /// next mode's, if it was ever left before. Returns the look now active.
    pub fn switch_mode(&mut self, mode: UiMode) -> ModeLook {
        if mode != self.mode {
            let leaving = self.mode;
            *self.looks.slot(leaving) = Some(self.look());
            if let Some(look) = self.looks.slot(mode).clone() {
                self.apply_look(look);
            } else if mode == UiMode::Instrument {
                // Studio's disc never spins, so its first look is the sleeve.
                self.cover_shape = CoverShape::Sleeve;
            } else if mode == UiMode::Glass {
                // Glass is a kind of Atmosphere: it starts from that look, not from
                // Studio's sleeve or the Rack's panels.
                if let Some(look) = self.looks.atmosphere.clone() {
                    self.apply_look(look);
                }
            }
            self.mode = mode;
        }
        self.look()
    }
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            quality_display: QualityDisplay::Compact,
            mode: UiMode::Atmosphere,
            glass: false,
            theme: Theme::Dark,
            instrument_tone: InstrumentTone::Warm,
            desktop_tone: false,
            typeface: Typeface::Auto,
            custom_typeface: String::new(),
            density: Density::Comfortable,
            cover_shape: CoverShape::Disc,
            dynamic_color: DynamicColor::Full,
            accent: None,
            accent_custom: DEFAULT_ACCENT.into(),
            queue_width: 320,
            player_bar_style: PanelStyle::Docked,
            queue_style: PanelStyle::Docked,
            start_in_mini: false,
            oneko: false,
            catjam: false,
            catjam_coat: CatjamCoat::White,
            catjam_scale: 125,
            hover_panels: false,
            row_separators: true,
            sidebar_record_size: SidebarRecordSize::Large,
            sidebar_record_fade: SidebarRecordFade::Long,
            grain: true,
            panel_dim: 40,
            panel_blur: 28,
            close_to_tray: true,
            device_icons: true,
            language: SYSTEM_LANGUAGE.to_string(),
            zoom: ZOOM_DEFAULT,
            window_width: 1200,
            window_height: 800,
            window_x: None,
            window_y: None,
            window_maximized: false,
            onboarded: false,
            search_scope: SEARCH_SCOPE_ALL.to_string(),
            looks: ModeLooks::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CacheConfig {
    /// Empty string means the default cache directory (see `default_cache_dir`).
    pub dir: String,
    pub max_size_mb: u64,
    pub clear_on_exit: bool,
}

impl Default for CacheConfig {
    fn default() -> Self {
        Self {
            dir: String::new(),
            max_size_mb: 2048,
            clear_on_exit: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IntegrationsConfig {
    /// Windows System Media Transport Controls (media keys + now-playing).
    pub smtc: bool,
    /// Discord Rich Presence ("Listening to OxiTide" profile activity).
    pub discord: bool,
}

impl Default for IntegrationsConfig {
    fn default() -> Self {
        Self {
            smtc: true,
            discord: false,
        }
    }
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScrobblingConfig {
    pub lastfm_enabled: bool,
    pub listenbrainz_enabled: bool,
    pub lastfm_api_key: String,
    pub lastfm_api_secret: String,
}

impl std::fmt::Debug for ScrobblingConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScrobblingConfig")
            .field("lastfm_enabled", &self.lastfm_enabled)
            .field("listenbrainz_enabled", &self.listenbrainz_enabled)
            .field("lastfm_api_key", &self.lastfm_api_key)
            .field("lastfm_api_secret", &"<redacted>")
            .finish()
    }
}

impl ScrobblingConfig {
    /// Env wins over config (spec S-D3). Empty values never shadow a fallback.
    pub fn pick(env: Option<String>, config: &str) -> String {
        env.filter(|value| !value.is_empty())
            .unwrap_or_else(|| config.to_string())
    }

    pub fn lastfm_credentials(&self) -> (String, String) {
        Self::with_builtin(
            (
                Self::pick(
                    std::env::var("OXITIDE_LASTFM_API_KEY").ok(),
                    &self.lastfm_api_key,
                ),
                Self::pick(
                    std::env::var("OXITIDE_LASTFM_API_SECRET").ok(),
                    &self.lastfm_api_secret,
                ),
            ),
            (
                crate::scrobble::lastfm::LASTFM_API_KEY,
                crate::scrobble::lastfm::LASTFM_API_SECRET,
            ),
        )
    }

    /// A user's own key and secret win as a pair; a half-set pair falls back to
    /// the shipped app key (spec S-D3 amendment, 2026-10-29). A secret only
    /// signs requests for that key, so the two never mix.
    pub fn with_builtin(user: (String, String), builtin: (&str, &str)) -> (String, String) {
        if !user.0.is_empty() && !user.1.is_empty() {
            user
        } else {
            (builtin.0.to_string(), builtin.1.to_string())
        }
    }
}

/// Local playback history (spec §5.1, §6.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HistoryConfig {
    pub enabled: bool,
    pub max_entries: usize,
}

impl Default for HistoryConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_entries: crate::history::DEFAULT_MAX_ENTRIES,
        }
    }
}

/// Self-update (Track 12): whether to look for a newer release on startup.
/// Nothing is ever downloaded without an explicit click.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdatesConfig {
    pub check_on_start: bool,
}

impl Default for UpdatesConfig {
    fn default() -> Self {
        Self {
            check_on_start: true,
        }
    }
}

/// Content blocking (spec §6.5): client-side filters for explicit and
/// AI-labeled tracks. Both filters default off; content labels default on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ContentConfig {
    pub block_explicit: bool,
    pub block_ai: bool,
    /// Tag `E`/`AI` on known flagged tracks even when not blocking them.
    pub show_labels: bool,
}

impl Default for ContentConfig {
    fn default() -> Self {
        Self {
            block_explicit: false,
            block_ai: false,
            show_labels: true,
        }
    }
}

/// Global hotkeys (spec §6.6): one accelerator per action, empty means
/// unbound. Values are parsed by `tauri-plugin-global-shortcut`; the UI keeps
/// them in the plugin's format (`"Ctrl+Alt+KeyP"`, `"MediaPlayPause"`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeysConfig {
    pub play_pause: String,
    pub next: String,
    pub prev: String,
    pub volume_up: String,
    pub volume_down: String,
    pub show_hide: String,
    /// Linux, Wayland: what the user answered when the desktop's portal asked about the
    /// hotkeys (LX-D6). After a yes the app binds them again at every start, and the desktop
    /// keeps the keys; after a no it asks only when told to. Unset: not asked yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub portal: Option<bool>,
}

/// `[linux]`: how the app takes part in the desktop.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LinuxConfig {
    /// Where the desktop's colours come from (LX-D13).
    pub color_source: crate::desktop_tone::ColorSource,
    /// A picture for Glass in place of the desktop's wallpaper (LX-D18); empty for the desktop's.
    pub wallpaper: String,
}

/// Why the config file could not be read at startup (issue #24): the app runs
/// on defaults, so the UI tells the user instead of silently resetting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConfigProblem {
    /// The parser's short reason (no file excerpt).
    pub message: String,
    /// 1-based line of the error, when the parser names one.
    pub line: Option<u32>,
    /// Where the unreadable file was kept, when the move worked.
    pub backup: Option<String>,
}

/// Backups a run may keep before it overwrites the last one.
const MAX_BACKUPS: u32 = 9;

/// The first free backup name: `config.toml.bak`, then `config.toml.bak.2` …
/// `config.toml.bak.9` (overwritten once all are taken). An older backup can
/// hold the user's real settings, so a second failure must not replace it.
fn backup_path(path: &Path) -> PathBuf {
    let first = path.with_extension("toml.bak");
    if !first.exists() {
        return first;
    }
    let numbered = |n: u32| path.with_extension(format!("toml.bak.{n}"));
    (2..=MAX_BACKUPS)
        .map(numbered)
        .find(|candidate| !candidate.exists())
        .unwrap_or_else(|| numbered(MAX_BACKUPS))
}

/// 1-based line of a byte offset in `text`.
fn line_of(text: &str, offset: usize) -> u32 {
    let end = offset.min(text.len());
    let before = text.get(..end).unwrap_or(text);
    before.matches('\n').count() as u32 + 1
}

impl Config {
    /// Load `%APPDATA%\<identity>\config.toml`; a missing file yields defaults and
    /// a malformed file is backed up (`backup_path`) and replaced with
    /// defaults, with the reason returned for the UI. Never fails.
    pub fn load_reporting() -> (Self, Option<ConfigProblem>) {
        match config_path() {
            Some(path) => Self::load_reporting_from(&path),
            None => (Self::default(), None),
        }
    }

    #[cfg(test)]
    pub fn load_from(path: &Path) -> Self {
        Self::load_reporting_from(path).0
    }

    pub fn load_reporting_from(path: &Path) -> (Self, Option<ConfigProblem>) {
        let Ok(text) = fs::read_to_string(path) else {
            return (Self::default(), None);
        };
        match Self::parse(&text) {
            Ok(config) => (config, None),
            Err(e) => {
                tracing::warn!("malformed config at {}: {e}", path.display());
                let backup = backup_path(path);
                let backup = match fs::rename(path, &backup) {
                    Ok(()) => Some(backup.display().to_string()),
                    Err(err) => {
                        tracing::warn!("could not set the malformed config aside: {err}");
                        None
                    }
                };
                let problem = ConfigProblem {
                    message: e.message().trim().to_string(),
                    line: e.span().map(|span| line_of(&text, span.start)),
                    backup,
                };
                (Self::default(), Some(problem))
            }
        }
    }

    /// The tolerant reader without the file around it: the text parsed and the
    /// load-time migrations applied. `load_from` adds the `.bak` fallback; the
    /// release build's first run (`migrate.rs`) reads 1.x files through this
    /// and never renames them.
    pub fn parse(text: &str) -> Result<Self, toml::de::Error> {
        let mut config = toml::from_str::<Config>(text)?;
        config.audio.migrate_volume();
        config.audio.migrate_devices();
        config.ui.read_glass();
        config.ui.read_desktop_tone();
        Ok(config)
    }

    /// The text `save_to` writes.
    pub fn to_toml(&self) -> Result<String, String> {
        let desktop = self.ui.instrument_tone == InstrumentTone::Desktop;
        let text = if self.ui.mode == UiMode::Glass || desktop {
            let mut stored = self.clone();
            if self.ui.mode == UiMode::Glass {
                stored.ui.mode = UiMode::Atmosphere;
                stored.ui.glass = true;
            }
            if desktop {
                stored.ui.instrument_tone = InstrumentTone::Neutral;
                stored.ui.desktop_tone = true;
            }
            toml::to_string_pretty(&stored)
        } else {
            toml::to_string_pretty(self)
        };
        text.map_err(|e| e.to_string())
    }

    /// Atomic write (temp file + rename).
    pub fn save(&self) -> Result<(), String> {
        match config_path() {
            Some(path) => self.save_to(&path),
            None => Err("no config directory available".to_string()),
        }
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        let text = self.to_toml()?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let tmp = path.with_extension("toml.tmp");
        fs::write(&tmp, text).map_err(|e| e.to_string())?;
        fs::rename(&tmp, path).map_err(|e| e.to_string())?;
        Ok(())
    }
}

/// `%APPDATA%\<identity>\config\config.toml` (Linux: `~/.config/oxitide...`).
pub fn config_path() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join("config.toml"))
}

/// The folder of `config.toml` and the files beside it. A perf run can have a data root
/// of its own (`perf::data_root`).
fn config_dir() -> Option<PathBuf> {
    if let Some(root) = crate::perf::data_root() {
        return Some(crate::import::config_dir(root));
    }
    directories::ProjectDirs::from("", "", crate::identity::PROJECT_DIRS_NAME)
        .map(|dirs| dirs.config_dir().to_path_buf())
}

/// The audio and JSON caches, beside the config.
pub fn default_cache_dir() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join("cache"))
}

/// `library.db` (V2-D23), beside `config.toml` and `session.json`: the file
/// holding what cannot be rebuilt (OxiTide playlists and local favorites).
pub fn library_path() -> Option<PathBuf> {
    config_path().map(|path| path.with_file_name("library.db"))
}

/// `backups/` in the data root (V2-D31), beside the config directory and on the
/// same disk as the files it copies.
pub fn backups_dir() -> Option<PathBuf> {
    data_root().map(|root| root.join("backups"))
}

/// The app's data root: `%APPDATA%\OxiTide Preview` on Windows,
/// `~/.config/oxitidepreview` on Linux. The identity switch picks the name,
/// so a preview build and the 1.x install never share a folder.
pub fn data_root() -> Option<PathBuf> {
    match crate::perf::data_root() {
        Some(root) => Some(root.to_path_buf()),
        None => project_data_root(crate::identity::PROJECT_DIRS_NAME),
    }
}

/// The 1.x data root, read by the first-run import.
pub fn release_data_root() -> Option<PathBuf> {
    project_data_root(crate::identity::RELEASE_PROJECT_DIRS_NAME)
}

/// The preview build's data root, which the release build's first run looks
/// for (V2-D4 carry-over, `migrate.rs`). Only read, never written.
pub fn preview_data_root() -> Option<PathBuf> {
    project_data_root(crate::identity::PREVIEW_PROJECT_DIRS_NAME)
}

#[cfg(windows)]
fn project_data_root(name: &str) -> Option<PathBuf> {
    directories::BaseDirs::new().map(|dirs| dirs.config_dir().join(name))
}

#[cfg(not(windows))]
fn project_data_root(name: &str) -> Option<PathBuf> {
    directories::ProjectDirs::from("", "", name).map(|dirs| dirs.config_dir().to_path_buf())
}

/// `%APPDATA%\<identity>\logs` (the app root, not the config directory:
/// `ProjectDirs::config_dir()` appends `\config`).
#[cfg(windows)]
pub fn logs_dir() -> Option<PathBuf> {
    data_root().map(|root| root.join("logs"))
}

/// `~/.config/<identity>/logs`: next to the config, session, and cache, which
/// `ProjectDirs` puts in the lowercase project directory on Linux. Joining
/// the literal name here split the app across two directories.
#[cfg(not(windows))]
pub fn logs_dir() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join("logs"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "oxitide-config-test-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn missing_file_yields_defaults() {
        let dir = temp_dir();
        let config = Config::load_from(&dir.join("config.toml"));
        assert_eq!(config, Config::default());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        let config = Config {
            audio: AudioConfig {
                output_device: "{0.0.0.00000000}.{dev-1}".into(),
                exclusive: false,
                exclusive_fallback: ExclusiveFallback::WarnOnly,
                volume: 0.42,
                volume_tapered: true,
                exclusive_volume_warning: false,
                pinned: vec![
                    "{0.0.0.00000000}.{dev-1}".into(),
                    "asio:Focusrite USB ASIO".into(),
                ],
                devices: [(
                    "{0.0.0.00000000}.{dev-1}".to_string(),
                    DevicePrefs {
                        name: "DX5".into(),
                        nickname: "Desk DAC".into(),
                        icon: "headphones".into(),
                        mode: OutputMode::Exclusive,
                        ..DevicePrefs::default()
                    },
                )]
                .into_iter()
                .collect(),
            },
            streaming: StreamingConfig {
                quality: QualityDto::Max,
                allow_fallback: false,
            },
            ui: UiConfig {
                quality_display: QualityDisplay::Detailed,
                mode: UiMode::Instrument,
                glass: false,
                theme: Theme::Dark,
                instrument_tone: InstrumentTone::Black,
                desktop_tone: false,
                typeface: Typeface::Manrope,
                custom_typeface: String::new(),
                density: Density::Comfortable,
                cover_shape: CoverShape::Disc,
                dynamic_color: DynamicColor::Full,
                accent: Some(AccentSource::System),
                accent_custom: "#336699".into(),
                queue_width: 320,
                player_bar_style: PanelStyle::Floating,
                queue_style: PanelStyle::Floating,
                start_in_mini: false,
                oneko: true,
                catjam: true,
                catjam_coat: CatjamCoat::Tuxedo,
                catjam_scale: 150,
                hover_panels: true,
                row_separators: false,
                sidebar_record_size: SidebarRecordSize::Medium,
                sidebar_record_fade: SidebarRecordFade::Medium,
                grain: false,
                panel_dim: 70,
                panel_blur: 40,
                close_to_tray: true,
                device_icons: false,
                language: "el".into(),
                zoom: 120,
                window_width: 1280,
                window_height: 720,
                window_x: Some(40),
                window_y: Some(60),
                window_maximized: true,
                onboarded: true,
                search_scope: "local".into(),
                looks: ModeLooks {
                    rack: Some(ModeLook {
                        density: Density::Compact,
                        ..ModeLook::default()
                    }),
                    ..ModeLooks::default()
                },
            },
            cache: CacheConfig {
                dir: "D:\\cache".into(),
                max_size_mb: 512,
                clear_on_exit: true,
            },
            integrations: IntegrationsConfig {
                smtc: false,
                discord: true,
            },
            scrobbling: ScrobblingConfig::default(),
            history: HistoryConfig::default(),
            content: ContentConfig::default(),
            hotkeys: HotkeysConfig::default(),
            shortcuts: [(
                "toggle-queue".to_string(),
                vec!["Ctrl+KeyJ".to_string(), String::new()],
            )]
            .into_iter()
            .collect(),
            dsp: {
                let mut dsp = DspSettings::default();
                dsp.eq.enabled = true;
                dsp.eq.bands_db[0] = 4.5;
                dsp.replay_gain.mode = oxitide_audio::dsp::ReplayGainMode::Album;
                dsp.replay_gain.preamp_db = -2.0;
                dsp.crossfade.duration_ms = 6000;
                dsp
            },
            glass: GlassConfig {
                material: GlassMaterial::Mica,
                tint_color: TintColor::Vivid,
                acrylic_tint: 10,
                mica_tint: 90,
                wallpaper_tint: 35,
            },
            linux: LinuxConfig {
                color_source: crate::desktop_tone::ColorSource::File,
                wallpaper: "/home/me/hills.jpg".into(),
            },
            rack: RackConfig {
                deck_face: DeckFace::Cd,
                meters: MeterStyle::Led,
                analyzer: AnalyzerStyle::Recorder,
                lamp: LampColor::Cover,
                eq_unit: false,
                lamp_brightness: 70,
            },
            remote: RemoteConfig {
                enabled: true,
                port: 50000,
                interface: "192.168.1.5".into(),
                approve_new_devices: false,
            },
            updates: UpdatesConfig {
                check_on_start: false,
            },
            playback: PlaybackConfig { autoplay: false },
            sources: SourcesConfig::default(),
            local: LocalConfig {
                roots: vec![
                    LibraryRoot {
                        volume: oxitide_local::volume::VolumeId::from_stored(
                            "win-guid:Volume{00000000-0000-0000-0000-000000000001}",
                        ),
                        path_in_volume: "Music/Rock".into(),
                        label: Some("My Passport".into()),
                    },
                    LibraryRoot {
                        volume: oxitide_local::volume::VolumeId::from_stored(
                            "linux-uuid:0f8fad5b-d9cb-469f-a165-70867728950e",
                        ),
                        path_in_volume: String::new(),
                        label: None,
                    },
                ],
                prefer_folder_art: true,
                analysis: false,
                analysis_pause_while_playing: true,
                analysis_tracks_at_once: 4,
                mixes_day_start_hour: 7,
                read_beside_playback: vec![oxitide_local::volume::VolumeId::from_stored(
                    "win-guid:Volume{00000000-0000-0000-0000-000000000001}",
                )],
                fetch_artist_pictures: true,
                fetch_missing_covers: true,
            },
            connect: ConnectConfig {
                on_quit: ConnectOnQuit::Leave,
                show_devices: true,
                cast_log: Some(false),
            },
        };
        config.save_to(&path).unwrap();
        assert_eq!(Config::load_from(&path), config);
        assert!(
            !dir.join("config.toml.tmp").exists(),
            "temp file left behind"
        );
        let _ = fs::remove_dir_all(dir);
    }

    /// `[connect]` (M6b T57) is optional: a 1.x config reads as *Ask*, no device
    /// browsing and the build's own cast-log default; each value reads back by hand.
    #[test]
    fn connect_section_defaults_and_reads_by_hand() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        fs::write(&path, "[ui]\nzoom = 100\n").unwrap();
        let without = Config::load_from(&path);
        assert_eq!(without.connect, ConnectConfig::default());
        assert_eq!(without.connect.on_quit, ConnectOnQuit::Ask);
        assert!(!without.connect.show_devices, "off by default (TC-D9)");
        assert_eq!(without.connect.cast_log, None);
        // `None` is the build's default: on in a preview, off in a release build.
        assert!(without
            .connect
            .cast_log_enabled_with(crate::identity::PREVIEW.cast_log_default));
        assert!(!without
            .connect
            .cast_log_enabled_with(crate::identity::RELEASE.cast_log_default));
        assert_eq!(
            without.connect.cast_log_enabled(),
            crate::identity::CAST_LOG_DEFAULT
        );
        // An unset choice is not written, so it keeps following the build.
        without.save_to(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.contains("cast_log"), "{text}");

        for (on_quit, expected) in [
            ("ask", ConnectOnQuit::Ask),
            ("stop", ConnectOnQuit::Stop),
            ("leave", ConnectOnQuit::Leave),
        ] {
            fs::write(
                &path,
                format!(
                    "[connect]\non_quit = \"{on_quit}\"\nshow_devices = true\ncast_log = true\n"
                ),
            )
            .unwrap();
            let read = Config::load_from(&path).connect;
            assert_eq!(read.on_quit, expected);
            assert!(read.show_devices);
            assert_eq!(read.cast_log, Some(true));
            // A stored choice wins over either build's default.
            assert!(read.cast_log_enabled_with(false));
        }
        let off = ConnectConfig {
            cast_log: Some(false),
            ..ConnectConfig::default()
        };
        assert!(!off.cast_log_enabled_with(true));
        let _ = fs::remove_dir_all(dir);
    }

    /// *Tracks analysed at once* reads as one of the offered values whatever a hand edit
    /// wrote.
    #[test]
    fn tracks_at_once_reads_as_an_offered_value() {
        for (stored, read) in [(0, 1), (1, 1), (2, 2), (3, 2), (4, 4), (5, 4), (64, 4)] {
            let local = LocalConfig {
                analysis_tracks_at_once: stored,
                ..LocalConfig::default()
            };
            assert_eq!(local.tracks_at_once(), read, "{stored}");
        }
    }

    /// `[local]` is optional: a config without it has no folders, and the
    /// section written by hand reads back and is written in the same shape.
    #[test]
    fn local_section_defaults_to_no_folders_and_reads_by_hand() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        fs::write(&path, "[ui]\nzoom = 100\n").unwrap();
        let without = Config::load_from(&path);
        assert!(without.local.roots.is_empty());
        assert!(!without.local.prefer_folder_art);
        // The analysis (M6 T43) is on and does not pause while playing, also for a
        // `[local]` written before it.
        assert!(without.local.analysis);
        assert!(!without.local.analysis_pause_while_playing);
        // The mixes' day starts at 04:00 (M6 T46), also for a `[local]` written before it.
        assert_eq!(without.local.mixes_day_start_hour, 4);
        // No drive is marked to be read beside playback (M6 T51).
        assert!(without.local.read_beside_playback.is_empty());
        // One track at a time, also for a `[local]` written before the setting.
        assert_eq!(without.local.tracks_at_once(), 1);

        fs::write(
            &path,
            "[local]\nprefer_folder_art = true\n\n[[local.roots]]\n\
             volume = \"linux-uuid:0f8fad5b-d9cb-469f-a165-70867728950e\"\n\
             path_in_volume = \"Music\"\n",
        )
        .unwrap();
        let config = Config::load_from(&path);
        assert!(config.local.prefer_folder_art);
        assert!(
            config.local.analysis,
            "a [local] from before the analysis reads as on"
        );
        assert_eq!(
            config.local.mixes_day_start_hour, 4,
            "a [local] from before the day's start hour starts at 04:00"
        );
        assert!(
            config.local.read_beside_playback.is_empty(),
            "a [local] from before the drive marks marks none"
        );
        assert!(
            !config.local.fetch_artist_pictures && !config.local.fetch_missing_covers,
            "a [local] from before the lookups looks nothing up"
        );
        assert_eq!(config.local.roots.len(), 1);
        assert_eq!(config.local.roots[0].path_in_volume, "Music");
        assert_eq!(config.local.roots[0].label, None);

        config.save_to(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("[local]"), "{text}");
        assert!(text.contains("[[local.roots]]"), "{text}");
        assert_eq!(Config::load_from(&path), config);
        let _ = fs::remove_dir_all(dir);
    }

    /// One mark per drive; clearing one leaves the others; a removed folder's drive loses
    /// its mark only once no folder is on it.
    #[test]
    fn a_drive_mark_is_kept_once_per_drive_and_goes_with_its_last_folder() {
        let volume = |id: &str| VolumeId::from_stored(id);
        let root = |id: &str, path: &str| LibraryRoot {
            volume: volume(id),
            path_in_volume: path.into(),
            label: None,
        };
        let mut local = LocalConfig {
            roots: vec![root("b", "Music"), root("b", "Jazz"), root("a", "")],
            ..LocalConfig::default()
        };
        local.mark_read_beside_playback(&volume("b"), true);
        local.mark_read_beside_playback(&volume("b"), true);
        local.mark_read_beside_playback(&volume("a"), true);
        assert_eq!(local.read_beside_playback, [volume("a"), volume("b")]);
        local.mark_read_beside_playback(&volume("a"), false);
        assert_eq!(local.read_beside_playback, [volume("b")]);

        local.roots.retain(|r| r.path_in_volume != "Music");
        local.keep_marks_of_folders();
        assert_eq!(
            local.read_beside_playback,
            [volume("b")],
            "Jazz is still on it"
        );
        local.roots.retain(|r| r.path_in_volume != "Jazz");
        local.keep_marks_of_folders();
        assert!(local.read_beside_playback.is_empty());
    }

    /// Configs written before Autoplay get it on, like TIDAL.
    #[test]
    fn autoplay_defaults_on_for_older_configs() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        fs::write(&path, "[content]\nblock_explicit = true\n").unwrap();
        assert!(Config::load_from(&path).playback.autoplay);
        let _ = fs::remove_dir_all(dir);
    }

    /// Review Focus: a malformed config must never crash startup.
    #[test]
    fn malformed_file_is_backed_up_and_defaults_used() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        fs::write(&path, "not = [valid").unwrap();
        let config = Config::load_from(&path);
        assert_eq!(config, Config::default());
        assert!(!path.exists());
        assert!(dir.join("config.toml.bak").exists());
        let _ = fs::remove_dir_all(dir);
    }

    /// Issue #24: a Windows path in a basic (double-quoted) TOML string has
    /// invalid escapes. The load reports it with its line and the backup.
    #[test]
    fn malformed_file_reports_the_problem() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        fs::write(
            &path,
            "[cache]\nmax_size_mb = 4096\ndir = \"D:\\Music\\Cache\"\n",
        )
        .unwrap();
        let (config, problem) = Config::load_reporting_from(&path);
        assert_eq!(config, Config::default());
        let problem = problem.expect("a malformed file reports a problem");
        assert_eq!(problem.line, Some(3));
        assert!(!problem.message.is_empty());
        assert!(!problem.message.contains('\n'), "{:?}", problem.message);
        let backup = dir.join("config.toml.bak");
        assert_eq!(problem.backup, Some(backup.display().to_string()));
        assert!(fs::read_to_string(backup).unwrap().contains("4096"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_readable_or_missing_file_reports_no_problem() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        assert_eq!(Config::load_reporting_from(&path).1, None);
        fs::write(&path, "[cache]\ndir = 'D:\\Music\\Cache'\n").unwrap();
        let (config, problem) = Config::load_reporting_from(&path);
        assert_eq!(problem, None);
        assert_eq!(config.cache.dir, "D:\\Music\\Cache");
        let _ = fs::remove_dir_all(dir);
    }

    /// A second failure must not replace the first backup, which may be the
    /// only copy of the user's real settings.
    #[test]
    fn a_later_malformed_file_keeps_the_earlier_backup() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        fs::write(&path, "first = [").unwrap();
        Config::load_from(&path);
        fs::write(&path, "second = [").unwrap();
        let (_, problem) = Config::load_reporting_from(&path);
        let second = dir.join("config.toml.bak.2");
        assert_eq!(problem.unwrap().backup, Some(second.display().to_string()));
        assert!(fs::read_to_string(dir.join("config.toml.bak"))
            .unwrap()
            .contains("first"));
        assert!(fs::read_to_string(second).unwrap().contains("second"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn backups_stop_at_the_last_numbered_name() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        fs::write(dir.join("config.toml.bak"), "").unwrap();
        for n in 2..=MAX_BACKUPS {
            fs::write(dir.join(format!("config.toml.bak.{n}")), "").unwrap();
        }
        assert_eq!(
            backup_path(&path),
            dir.join(format!("config.toml.bak.{MAX_BACKUPS}"))
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn line_of_counts_from_one() {
        let text = "a\nb\nc";
        assert_eq!(line_of(text, 0), 1);
        assert_eq!(line_of(text, 2), 2);
        assert_eq!(line_of(text, 4), 3);
        assert_eq!(line_of(text, 99), 3);
    }

    #[test]
    fn partial_dsp_table_fills_defaults() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        fs::write(
            &path,
            "[dsp.replay_gain]
mode = \"track\"

[dsp.crossfade]
duration_ms = 4000
",
        )
        .unwrap();
        let config = Config::load_from(&path);
        assert_eq!(
            config.dsp.replay_gain.mode,
            oxitide_audio::dsp::ReplayGainMode::Track
        );
        assert!(config.dsp.replay_gain.prevent_clipping);
        assert_eq!(config.dsp.crossfade.duration_ms, 4000);
        assert!(config.dsp.crossfade.skip_same_album);
        assert!(!config.dsp.eq.enabled);
        assert_eq!(config.dsp.eq.bands_db.len(), 10);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_global_exclusive_switch_moves_onto_the_selected_device() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        fs::write(
            &path,
            "[audio]\noutput_device = \"dac\"\nexclusive = true\n",
        )
        .unwrap();
        let config = Config::load_from(&path);
        assert_eq!(config.audio.mode_for("dac"), OutputMode::Exclusive);
        assert_eq!(config.audio.mode_for("speakers"), OutputMode::Shared);
        assert_eq!(
            config.audio.mode_for("asio:Focusrite"),
            OutputMode::Exclusive,
            "ASIO always is"
        );
        config.save_to(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            !text.contains("exclusive = true"),
            "the old switch is not written back:\n{text}"
        );
        assert_eq!(
            Config::load_from(&path).audio.mode_for("dac"),
            OutputMode::Exclusive
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn exclusive_off_leaves_every_device_shared() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        fs::write(
            &path,
            "[audio]\noutput_device = \"dac\"\nexclusive = false\n",
        )
        .unwrap();
        let config = Config::load_from(&path);
        assert_eq!(config.audio.mode_for("dac"), OutputMode::Shared);
        assert!(config.audio.devices.is_empty());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn alsa_routes_migrate_to_row_ids() {
        let mut audio = AudioConfig {
            output_device: "sysdefault:CARD=Pro".into(),
            pinned: vec![
                "plughw:CARD=Pro,DEV=0".into(),
                "hw:0,3".into(),
                "default".into(),
            ],
            ..AudioConfig::default()
        };
        audio.devices.insert(
            "plughw:CARD=Pro,DEV=0".into(),
            DevicePrefs {
                nickname: "Desk DAC".into(),
                ..DevicePrefs::default()
            },
        );
        audio.migrate_alsa_ids(&["PCH".to_string(), "Pro".to_string()]);
        assert_eq!(audio.output_device, "hw:CARD=Pro,DEV=0");
        assert_eq!(
            audio.pinned,
            vec![
                "hw:CARD=Pro,DEV=0".to_string(),
                "hw:CARD=PCH,DEV=3".to_string()
            ]
        );
        assert_eq!(audio.devices["hw:CARD=Pro,DEV=0"].nickname, "Desk DAC");
    }

    #[test]
    fn prune_keeps_choices_and_selected_or_pinned_devices() {
        let mut audio = AudioConfig {
            output_device: "sel".into(),
            pinned: vec!["pin".into()],
            ..AudioConfig::default()
        };
        for id in ["sel", "pin", "gone"] {
            audio.devices.insert(
                id.into(),
                DevicePrefs {
                    name: id.into(),
                    ..DevicePrefs::default()
                },
            );
        }
        audio.devices.insert(
            "named".into(),
            DevicePrefs {
                nickname: "TV".into(),
                ..DevicePrefs::default()
            },
        );
        audio.prune_devices();
        let ids: Vec<&str> = audio.devices.keys().map(String::as_str).collect();
        assert_eq!(ids, vec!["named", "pin", "sel"]);
    }

    #[test]
    fn partial_file_fills_defaults() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        fs::write(&path, "[audio]\nexclusive = true\n").unwrap();
        let config = Config::load_from(&path);
        assert!(!config.audio.exclusive, "migrated onto System default");
        assert_eq!(config.audio.mode_for(""), OutputMode::Exclusive);
        assert!(config.ui.device_icons);
        assert_eq!(config.audio.output_device, "");
        assert_eq!(config.audio.exclusive_fallback, ExclusiveFallback::Shared);
        assert_eq!(config.audio.volume, 1.0);
        assert_eq!(config.streaming.quality, QualityDto::Lossless);
        assert!(config.streaming.allow_fallback);
        assert_eq!(config.ui.quality_display, QualityDisplay::Compact);
        assert_eq!(config.ui.window_width, 1200);
        assert_eq!(config.ui.window_height, 800);
        assert_eq!(config.ui.window_x, None);
        assert_eq!(config.ui.window_y, None);
        assert!(!config.ui.window_maximized);
        assert!(!config.ui.start_in_mini);
        assert!(!config.ui.oneko);
        assert_eq!(config.cache.dir, "");
        assert_eq!(config.cache.max_size_mb, 2048);
        assert!(!config.cache.clear_on_exit);
        assert!(config.integrations.smtc);
        assert!(!config.integrations.discord);
        assert!(!config.scrobbling.lastfm_enabled);
        assert_eq!(config.scrobbling.lastfm_api_key, "");
        assert!(!config.content.block_explicit);
        assert!(!config.content.block_ai);
        assert!(config.content.show_labels);
        assert!(config.ui.close_to_tray);
        assert_eq!(config.hotkeys.play_pause, "");
        assert_eq!(config.hotkeys.next, "");
        assert_eq!(config.hotkeys.prev, "");
        assert_eq!(config.hotkeys.volume_up, "");
        assert_eq!(config.hotkeys.volume_down, "");
        assert_eq!(config.hotkeys.show_hide, "");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn low_quality_round_trips() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        let mut config = Config::default();
        assert_eq!(config.streaming.quality, QualityDto::Lossless);
        config.streaming.quality = QualityDto::Low;
        config.save_to(&path).unwrap();
        assert_eq!(Config::load_from(&path), config);
        let _ = fs::remove_dir_all(dir);
    }

    /// Review Focus: `toml` serialization errors on `None` fields, so the
    /// window position must be omitted (not written as a null) before the
    /// first exit, and every other save must keep working.
    #[test]
    fn default_config_omits_window_position_before_the_first_save() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        Config::default().save_to(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            !text.contains("window_x"),
            "window_x written before the first save:\n{text}"
        );
        assert!(
            !text.contains("window_y"),
            "window_y written before the first save:\n{text}"
        );
        assert!(text.contains("window_width = 1200"));
        assert!(text.contains("window_maximized = false"));
        let loaded = Config::load_from(&path);
        assert_eq!(loaded.ui.window_x, None);
        assert!(!loaded.ui.window_maximized);
        let _ = fs::remove_dir_all(dir);
    }

    /// Review Focus: the logs directory must be `%APPDATA%\<identity>\logs`,
    /// not the config directory (`ProjectDirs::config_dir()` appends `\config`).
    #[cfg(windows)]
    #[test]
    fn logs_dir_is_under_the_oxitide_app_dir() {
        let dir = logs_dir().expect("no project directories available");
        assert!(
            dir.ends_with("logs"),
            "unexpected logs dir: {}",
            dir.display()
        );
        assert_eq!(
            dir.parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str()),
            Some(crate::identity::PROJECT_DIRS_NAME),
            "logs must live directly under the app dir: {}",
            dir.display()
        );
    }

    #[test]
    fn the_data_root_is_the_identity_directory() {
        let root = data_root().expect("no project directories available");
        let release = release_data_root().expect("no project directories available");
        #[cfg(windows)]
        {
            assert_eq!(
                root.file_name().and_then(|n| n.to_str()),
                Some(crate::identity::PROJECT_DIRS_NAME)
            );
            assert_eq!(
                release.file_name().and_then(|n| n.to_str()),
                Some(crate::identity::RELEASE_PROJECT_DIRS_NAME)
            );
        }
        #[cfg(not(windows))]
        {
            let expected =
                directories::ProjectDirs::from("", "", crate::identity::PROJECT_DIRS_NAME)
                    .expect("no project directories available");
            assert_eq!(root, expected.config_dir());
            let expected =
                directories::ProjectDirs::from("", "", crate::identity::RELEASE_PROJECT_DIRS_NAME)
                    .expect("no project directories available");
            assert_eq!(release, expected.config_dir());
        }
        assert_eq!(
            config_path().unwrap().parent(),
            default_cache_dir().unwrap().parent()
        );
    }

    /// `library.db` sits beside `session.json`, and the backup sets sit directly
    /// in the data root, which is the folder the config directory lives in.
    #[test]
    fn library_and_backups_follow_the_config_and_data_roots() {
        let library = library_path().expect("no project directories available");
        let backups = backups_dir().expect("no project directories available");
        assert_eq!(
            library.file_name().and_then(|n| n.to_str()),
            Some("library.db")
        );
        assert_eq!(
            library.parent(),
            config_path().expect("config path").parent()
        );
        assert_eq!(
            backups.file_name().and_then(|n| n.to_str()),
            Some("backups")
        );
        assert_eq!(
            backups.parent(),
            data_root().as_deref(),
            "backups must sit in the data root"
        );
    }

    /// Linux: logs share the config's directory instead of a second
    /// project directory beside it.
    #[cfg(not(windows))]
    #[test]
    fn logs_dir_shares_the_config_directory() {
        let logs = logs_dir().expect("no project directories available");
        let config = config_path().expect("no project directories available");
        assert_eq!(logs.parent(), config.parent(), "logs: {}", logs.display());
        assert!(logs.ends_with("logs"));
    }

    #[test]
    fn new_sections_round_trip_as_documented_toml() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        let mut config = Config::default();
        config.streaming.allow_fallback = false;
        config.ui.quality_display = QualityDisplay::Detailed;
        config.cache.max_size_mb = 1024;
        config.cache.clear_on_exit = true;
        config.save_to(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("[streaming]"));
        assert!(text.contains("allow_fallback = false"));
        assert!(text.contains("quality_display = \"detailed\""));
        assert!(text.contains("[cache]"));
        assert!(text.contains("max_size_mb = 1024"));
        assert_eq!(Config::load_from(&path), config);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn appearance_keys_round_trip() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        let mut config = Config::default();
        config.ui.typeface = Typeface::Inter;
        config.ui.custom_typeface = "Commit Mono".into();
        config.ui.density = Density::Compact;
        config.ui.cover_shape = CoverShape::Sleeve;
        config.ui.queue_width = 400;
        config.ui.sidebar_record_size = SidebarRecordSize::Medium;
        config.ui.sidebar_record_fade = SidebarRecordFade::Medium;
        config.save_to(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("typeface = \"inter\""), "{text}");
        assert!(text.contains("density = \"compact\""), "{text}");
        assert!(text.contains("cover_shape = \"sleeve\""), "{text}");
        assert!(text.contains("sidebar_record_size = \"medium\""), "{text}");
        assert!(text.contains("sidebar_record_fade = \"medium\""), "{text}");
        assert!(text.contains("queue_width = 400"), "{text}");
        assert_eq!(Config::load_from(&path), config);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn theme_round_trips_and_defaults_to_dark() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        let mut config = Config::default();
        assert_eq!(config.ui.theme, Theme::Dark);
        config.ui.theme = Theme::System;
        config.save_to(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("theme = \"system\""), "{text}");
        assert_eq!(Config::load_from(&path), config);
        let _ = fs::remove_dir_all(dir);
    }

    /// Review Focus: a config written before Plan 10 lacks every appearance
    /// key; serde defaults must fill them.
    #[test]
    fn appearance_defaults_fill_a_pre_plan10_file() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        fs::write(&path, "[ui]\nquality_display = \"detailed\"\n").unwrap();
        let config = Config::load_from(&path);
        assert_eq!(config.ui.quality_display, QualityDisplay::Detailed);
        assert_eq!(config.ui.mode, UiMode::Atmosphere);
        assert_eq!(config.ui.theme, Theme::Dark);
        assert_eq!(config.ui.typeface, Typeface::Auto);
        assert_eq!(config.ui.dynamic_color, DynamicColor::Full);
        assert_eq!(config.ui.instrument_tone, InstrumentTone::Warm);
        assert_eq!(config.ui.custom_typeface, "");
        assert_eq!(config.ui.density, Density::Comfortable);
        assert_eq!(config.ui.cover_shape, CoverShape::Disc);
        assert_eq!(config.ui.queue_width, 320);
        assert_eq!(config.ui.sidebar_record_size, SidebarRecordSize::Large);
        assert_eq!(config.ui.sidebar_record_fade, SidebarRecordFade::Long);
        assert!(config.ui.grain);
        assert_eq!((config.ui.panel_dim, config.ui.panel_blur), (40, 28));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn panel_glass_is_clamped() {
        assert_eq!(clamp_panel_dim(0), 10);
        assert_eq!(clamp_panel_dim(55), 55);
        assert_eq!(clamp_panel_dim(100), 90);
        assert_eq!(clamp_panel_blur(0), 10);
        assert_eq!(clamp_panel_blur(28), 28);
        assert_eq!(clamp_panel_blur(200), 60);
    }

    /// Grain and the panels' glass are one value for every mode, so a switch
    /// leaves them alone.
    #[test]
    fn a_mode_switch_keeps_grain_and_panel_glass() {
        let mut ui = UiConfig {
            grain: false,
            panel_dim: 30,
            panel_blur: 14,
            ..UiConfig::default()
        };
        ui.switch_mode(UiMode::Instrument);
        ui.switch_mode(UiMode::Atmosphere);
        assert_eq!((ui.grain, ui.panel_dim, ui.panel_blur), (false, 30, 14));
    }

    /// Glass is a mode in memory and a pair of keys in the file (plan P-2).
    #[test]
    fn glass_survives_the_file_as_atmosphere_with_a_flag() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        let mut config = Config::default();
        config.ui.switch_mode(UiMode::Glass);
        config.glass.material = GlassMaterial::Mica;
        config.save_to(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("mode = \"atmosphere\"\nglass = true"),
            "{text}"
        );
        assert!(!text.contains("mode = \"glass\""), "{text}");
        assert_eq!(Config::load_from(&path), config);
        // Leaving it leaves no trace of the flag.
        config.ui.switch_mode(UiMode::Atmosphere);
        config.save_to(&path).unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("glass = true"));
        assert_eq!(Config::load_from(&path).ui.mode, UiMode::Atmosphere);
        let _ = fs::remove_dir_all(dir);
    }

    /// 2.0's reader, cut down to the one field that fails on a value it does not know.
    #[test]
    fn a_glass_file_opens_in_2_0_as_atmosphere() {
        #[derive(Debug, PartialEq, Deserialize)]
        #[serde(rename_all = "lowercase")]
        enum Mode20 {
            Instrument,
            Atmosphere,
            Rack,
        }
        #[derive(Deserialize)]
        struct Ui20 {
            mode: Mode20,
        }
        #[derive(Deserialize)]
        struct Config20 {
            ui: Ui20,
        }
        let mut config = Config::default();
        config.ui.switch_mode(UiMode::Glass);
        let read: Config20 = toml::from_str(&config.to_toml().unwrap()).unwrap();
        assert_eq!(read.ui.mode, Mode20::Atmosphere);
        assert_ne!(read.ui.mode, Mode20::Instrument);
        assert_ne!(read.ui.mode, Mode20::Rack);
    }

    #[test]
    fn a_glass_flag_beside_another_mode_means_nothing() {
        let config = Config::parse("[ui]\nmode = \"instrument\"\nglass = true\n").unwrap();
        assert_eq!(config.ui.mode, UiMode::Instrument);
        assert!(!config.ui.glass);
    }

    /// The UI reads the mode from `get_config`, never the file's flag.
    #[test]
    fn the_ui_sees_glass_as_a_mode() {
        let mut config = Config::default();
        config.ui.switch_mode(UiMode::Glass);
        let json = serde_json::to_value(&config).unwrap();
        assert_eq!(json["ui"]["mode"], "glass");
        assert!(json["ui"].get("glass").is_none());
        assert_eq!(json["glass"]["material"], "acrylic");
        assert_eq!(json["glass"]["tint_color"], "cover");
    }

    #[test]
    fn a_first_visit_to_glass_starts_from_atmosphere() {
        let mut ui = UiConfig {
            density: Density::Compact,
            ..UiConfig::default()
        };
        ui.switch_mode(UiMode::Instrument);
        ui.density = Density::Comfortable;
        let glass = ui.switch_mode(UiMode::Glass);
        assert_eq!(glass.density, Density::Compact);
        assert_eq!(glass.cover_shape, CoverShape::Disc, "not Studio's sleeve");
        // From then on it has its own.
        ui.queue_style = PanelStyle::Floating;
        let atmosphere = ui.switch_mode(UiMode::Atmosphere);
        assert_eq!(atmosphere.queue_style, PanelStyle::Docked);
        assert_eq!(
            ui.switch_mode(UiMode::Glass).queue_style,
            PanelStyle::Floating
        );
    }

    #[test]
    fn glass_settings_default_and_clamp() {
        let glass = Config::default().glass;
        assert_eq!((glass.acrylic_tint, glass.mica_tint), (25, 55));
        let clamped = GlassConfig {
            acrylic_tint: 200,
            mica_tint: 101,
            wallpaper_tint: 200,
            ..glass
        }
        .clamped();
        assert_eq!((clamped.acrylic_tint, clamped.mica_tint), (100, 100));
        assert_eq!(clamped.wallpaper_tint, 100);
    }

    /// Review Focus: queue width is clamped to the spec range on both sides.
    #[test]
    fn queue_width_clamps_to_260_420() {
        assert_eq!(clamp_queue_width(0), 260);
        assert_eq!(clamp_queue_width(259), 260);
        assert_eq!(clamp_queue_width(260), 260);
        assert_eq!(clamp_queue_width(320), 320);
        assert_eq!(clamp_queue_width(420), 420);
        assert_eq!(clamp_queue_width(9999), 420);
    }

    #[test]
    fn atmosphere_defaults_for_fresh_configs() {
        let config = Config::default();
        assert_eq!(config.ui.mode, UiMode::Atmosphere);
        assert_eq!(config.ui.typeface, Typeface::Auto);
        assert_eq!(config.ui.dynamic_color, DynamicColor::Full);
    }

    /// Review Focus: Plan 10 wrote explicit values; they stay honored.
    #[test]
    fn plan10_configs_load_untouched() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        fs::write(
            &path,
            "[ui]\nmode = \"instrument\"\ntypeface = \"manrope\"\n",
        )
        .unwrap();
        let config = Config::load_from(&path);
        assert_eq!(config.ui.mode, UiMode::Instrument);
        assert_eq!(config.ui.typeface, Typeface::Manrope);
        assert_eq!(config.ui.dynamic_color, DynamicColor::Full);
        let _ = fs::remove_dir_all(dir);
    }

    /// The removed per-mode `auto` setting reads back as Full.
    #[test]
    fn legacy_auto_dynamic_color_loads_as_full() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        fs::write(&path, "[ui]\ndynamic_color = \"auto\"\n").unwrap();
        assert_eq!(
            Config::load_from(&path).ui.dynamic_color,
            DynamicColor::Full
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_accent_is_a_new_key_and_an_older_config_has_none() {
        let old = Config::parse("[ui]\ndynamic_color = \"off\"\n").unwrap();
        assert_eq!(old.ui.accent, None);
        assert_eq!(old.ui.accent_custom, DEFAULT_ACCENT);
        // Untouched, it stays out of the file, so an older version decides as before.
        assert!(!old.to_toml().unwrap().contains("accent = "));
    }

    #[test]
    fn the_desktop_tone_is_neutral_to_an_older_version() {
        let mut config = Config::default();
        config.ui.instrument_tone = InstrumentTone::Desktop;
        let text = config.to_toml().unwrap();
        assert!(
            text.contains("instrument_tone = \"neutral\"\ndesktop_tone = true"),
            "{text}"
        );
        assert!(!text.contains("\"desktop\""));
        assert_eq!(Config::parse(&text).unwrap(), config);
        // An older version that changed the tone has the last word.
        let changed = text.replace(
            "instrument_tone = \"neutral\"",
            "instrument_tone = \"black\"",
        );
        let back = Config::parse(&changed).unwrap();
        assert_eq!(back.ui.instrument_tone, InstrumentTone::Black);
        assert!(!back.to_toml().unwrap().contains("desktop_tone"));
    }

    #[test]
    fn each_mode_keeps_its_own_accent() {
        let mut ui = UiConfig::default();
        ui.set_accent(AccentSource::Custom);
        ui.accent_custom = "#336699".into();
        ui.switch_mode(UiMode::Instrument);
        ui.set_accent(AccentSource::Oxitide);
        let back = ui.switch_mode(UiMode::Atmosphere);
        assert_eq!(back.accent, Some(AccentSource::Custom));
        assert_eq!(back.accent_custom, "#336699");
        let studio = ui.switch_mode(UiMode::Instrument);
        assert_eq!(studio.accent, Some(AccentSource::Oxitide));
    }

    #[test]
    fn choosing_the_cover_uses_the_cover() {
        let mut ui = UiConfig {
            dynamic_color: DynamicColor::Off,
            ..UiConfig::default()
        };
        ui.set_accent(AccentSource::Oxitide);
        assert_eq!(ui.dynamic_color, DynamicColor::Off);
        ui.set_accent(AccentSource::Cover);
        assert_eq!(ui.dynamic_color, DynamicColor::Full);
        // Without the second colour it stays that way.
        ui.dynamic_color = DynamicColor::Accent;
        ui.set_accent(AccentSource::Cover);
        assert_eq!(ui.dynamic_color, DynamicColor::Accent);
    }

    #[test]
    fn dynamic_color_round_trips() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        let mut config = Config::default();
        config.ui.dynamic_color = DynamicColor::Accent;
        config.save_to(&path).unwrap();
        assert!(fs::read_to_string(&path)
            .unwrap()
            .contains("dynamic_color = \"accent\""));
        assert_eq!(Config::load_from(&path), config);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn instrument_tone_round_trips() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        let mut config = Config::default();
        config.ui.instrument_tone = InstrumentTone::Neutral;
        config.save_to(&path).unwrap();
        assert!(fs::read_to_string(&path)
            .unwrap()
            .contains("instrument_tone = \"neutral\""));
        assert_eq!(Config::load_from(&path), config);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn start_in_mini_defaults_false_and_round_trips() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        assert!(!Config::default().ui.start_in_mini);
        let mut config = Config::default();
        config.ui.start_in_mini = true;
        config.save_to(&path).unwrap();
        assert!(fs::read_to_string(&path)
            .unwrap()
            .contains("start_in_mini = true"));
        assert!(Config::load_from(&path).ui.start_in_mini);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn oneko_defaults_false_and_round_trips() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        assert!(!Config::default().ui.oneko);
        let mut config = Config::default();
        config.ui.oneko = true;
        config.save_to(&path).unwrap();
        assert!(fs::read_to_string(&path).unwrap().contains("oneko = true"));
        assert!(Config::load_from(&path).ui.oneko);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn catjam_defaults_off_and_white_and_round_trips() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        let defaults = Config::default();
        assert!(!defaults.ui.catjam);
        assert_eq!(defaults.ui.catjam_coat, CatjamCoat::White);
        let mut config = Config::default();
        config.ui.catjam = true;
        config.ui.catjam_coat = CatjamCoat::Ginger;
        config.save_to(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("catjam = true"), "{text}");
        assert!(text.contains("catjam_coat = \"ginger\""), "{text}");
        let loaded = Config::load_from(&path);
        assert!(loaded.ui.catjam);
        assert_eq!(loaded.ui.catjam_coat, CatjamCoat::Ginger);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn language_defaults_to_system_and_round_trips() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        assert_eq!(Config::default().ui.language, SYSTEM_LANGUAGE);
        let mut config = Config::default();
        config.ui.language = "zh-Hant".into();
        config.save_to(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("language = \"zh-Hant\""), "{text}");
        assert_eq!(Config::load_from(&path).ui.language, "zh-Hant");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn zoom_defaults_to_100_and_round_trips() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        assert_eq!(Config::default().ui.zoom, 100);
        let mut config = Config::default();
        config.ui.zoom = 130;
        config.save_to(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("zoom = 130"), "{text}");
        assert_eq!(Config::load_from(&path).ui.zoom, 130);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn zoom_is_clamped_to_steps_of_ten() {
        assert_eq!(clamp_zoom(0), 80);
        assert_eq!(clamp_zoom(79), 80);
        assert_eq!(clamp_zoom(100), 100);
        assert_eq!(clamp_zoom(104), 100);
        assert_eq!(clamp_zoom(105), 110);
        assert_eq!(clamp_zoom(150), 150);
        assert_eq!(clamp_zoom(u32::MAX), 150);
    }

    #[test]
    fn language_values_are_checked() {
        for ok in ["system", "en", "de", "pt-BR", "zh-Hans", "en-XA"] {
            assert!(valid_language(ok), "{ok}");
        }
        for bad in ["", "-de", "de_DE", "../x", "a very long language tag"] {
            assert!(!valid_language(bad), "{bad}");
        }
    }

    #[test]
    fn the_search_scope_defaults_to_all_round_trips_and_is_checked() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        assert_eq!(Config::default().ui.search_scope, SEARCH_SCOPE_ALL);
        let mut config = Config::default();
        config.ui.search_scope = "local".into();
        config.save_to(&path).unwrap();
        assert_eq!(Config::load_from(&path).ui.search_scope, "local");
        let _ = fs::remove_dir_all(dir);
        for ok in ["all", "tidal", "local", "jellyfin-2", "nas_1"] {
            assert!(valid_search_scope(ok), "{ok}");
        }
        for bad in ["", "Local", "../x", "a b", &"x".repeat(33)] {
            assert!(!valid_search_scope(bad), "{bad}");
        }
    }

    #[test]
    fn in_app_shortcuts_round_trip_as_a_table_of_changes_and_are_checked() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        assert!(Config::default().shortcuts.is_empty());
        let mut config = Config::default();
        config.shortcuts.insert(
            "search-scope-next".into(),
            vec!["Ctrl+Alt+KeyS".into(), String::new()],
        );
        config.save_to(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("[shortcuts]"), "{text}");
        assert_eq!(Config::load_from(&path).shortcuts, config.shortcuts);
        let _ = fs::remove_dir_all(dir);

        let keys = |list: &[&str]| list.iter().map(|k| (*k).to_owned()).collect::<Vec<_>>();
        assert!(valid_shortcut(
            "focus-search",
            &keys(&["Ctrl+KeyF", "Slash"])
        ));
        assert!(valid_shortcut("toggle-queue", &keys(&[""])));
        assert!(!valid_shortcut("", &keys(&["Space"])));
        assert!(!valid_shortcut("Focus", &keys(&["Space"])));
        assert!(!valid_shortcut("focus-search", &keys(&["a", "b", "c"])));
        assert!(!valid_shortcut("focus-search", &keys(&["Ctrl+F; rm"])));
    }

    #[test]
    fn catjam_scale_defaults_to_125_and_is_capped() {
        assert_eq!(Config::default().ui.catjam_scale, 125);
        assert_eq!(clamp_catjam_scale(50), 100);
        assert_eq!(clamp_catjam_scale(150), 150);
        assert_eq!(clamp_catjam_scale(400), 200);
    }

    #[test]
    fn catjam_coats_use_the_ui_ids() {
        let ids: Vec<String> = [
            CatjamCoat::White,
            CatjamCoat::Black,
            CatjamCoat::Ginger,
            CatjamCoat::Grey,
            CatjamCoat::Tuxedo,
            CatjamCoat::Cream,
        ]
        .iter()
        .map(|c| {
            serde_json::to_value(c)
                .unwrap()
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect();
        assert_eq!(ids, ["white", "black", "ginger", "grey", "tuxedo", "cream"]);
        assert!(serde_json::from_value::<CatjamCoat>(serde_json::json!("calico")).is_err());
    }

    #[test]
    fn hover_panels_defaults_false_and_round_trips() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        assert!(!Config::default().ui.hover_panels);
        let mut config = Config::default();
        config.ui.hover_panels = true;
        config.save_to(&path).unwrap();
        assert!(fs::read_to_string(&path)
            .unwrap()
            .contains("hover_panels = true"));
        assert!(Config::load_from(&path).ui.hover_panels);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn row_separators_default_on_and_round_trip() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        assert!(Config::default().ui.row_separators);
        let mut config = Config::default();
        config.ui.row_separators = false;
        config.save_to(&path).unwrap();
        assert!(fs::read_to_string(&path)
            .unwrap()
            .contains("row_separators = false"));
        assert!(!Config::load_from(&path).ui.row_separators);
        // A config written before the setting existed keeps the hairlines.
        fs::write(&path, "[ui]\nhover_panels = true\n").unwrap();
        assert!(Config::load_from(&path).ui.row_separators);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn each_mode_remembers_its_own_look() {
        let mut ui = UiConfig {
            density: Density::Compact,
            dynamic_color: DynamicColor::Accent,
            ..UiConfig::default()
        };
        // A first visit keeps the look it arrives with (Studio starts on the sleeve)...
        let first = ui.switch_mode(UiMode::Instrument);
        assert_eq!(first.density, Density::Compact);
        assert_eq!(first.cover_shape, CoverShape::Sleeve);
        ui.density = Density::Comfortable;
        ui.typeface = Typeface::System;
        ui.dynamic_color = DynamicColor::Off;
        // ...and leaving stores it for the mode being left.
        let back = ui.switch_mode(UiMode::Atmosphere);
        assert_eq!(back.density, Density::Compact);
        assert_eq!(back.typeface, Typeface::Auto);
        assert_eq!(back.dynamic_color, DynamicColor::Accent);
        assert_eq!(ui.density, Density::Compact);
        let studio = ui.switch_mode(UiMode::Instrument);
        assert_eq!(studio.typeface, Typeface::System);
        assert_eq!(studio.dynamic_color, DynamicColor::Off);
        // Switching to the active mode changes nothing.
        assert_eq!(ui.switch_mode(UiMode::Instrument), studio);
    }

    #[test]
    fn mode_looks_round_trip_and_older_files_have_none() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        fs::write(&path, "[ui]\nmode = \"rack\"\n").unwrap();
        assert_eq!(Config::load_from(&path).ui.looks, ModeLooks::default());
        let mut config = Config::default();
        config.ui.switch_mode(UiMode::Rack);
        config.save_to(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("[ui.looks.atmosphere]"), "{text}");
        assert!(!text.contains("[ui.looks.rack]"), "{text}");
        assert_eq!(Config::load_from(&path), config);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn panel_styles_default_docked_and_round_trip() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        assert_eq!(Config::default().ui.player_bar_style, PanelStyle::Docked);
        assert_eq!(Config::default().ui.queue_style, PanelStyle::Docked);
        let mut config = Config::default();
        config.ui.player_bar_style = PanelStyle::Floating;
        config.ui.queue_style = PanelStyle::Floating;
        config.save_to(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("player_bar_style = \"floating\""));
        assert!(text.contains("queue_style = \"floating\""));
        let loaded = Config::load_from(&path);
        assert_eq!(loaded.ui.player_bar_style, PanelStyle::Floating);
        assert_eq!(loaded.ui.queue_style, PanelStyle::Floating);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn scrobbling_defaults_and_round_trip() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        let fresh = Config::default();
        assert!(!fresh.scrobbling.lastfm_enabled);
        assert!(!fresh.scrobbling.listenbrainz_enabled);
        assert_eq!(fresh.scrobbling.lastfm_api_key, "");
        let mut config = Config::default();
        config.scrobbling.lastfm_enabled = true;
        config.scrobbling.lastfm_api_key = "key".into();
        config.scrobbling.lastfm_api_secret = "secret".into();
        config.save_to(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("[scrobbling]"), "{text}");
        assert!(text.contains("lastfm_enabled = true"));
        assert_eq!(Config::load_from(&path), config);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn pre_scrobbling_file_fills_defaults() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        fs::write(&path, "[ui]\nquality_display = \"detailed\"\n").unwrap();
        let config = Config::load_from(&path);
        assert!(!config.scrobbling.lastfm_enabled);
        assert_eq!(config.scrobbling.lastfm_api_key, "");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn scrobbling_debug_redacts_the_secret() {
        let config = ScrobblingConfig {
            lastfm_api_secret: "super-secret".into(),
            ..ScrobblingConfig::default()
        };
        let text = format!("{config:?}");
        assert!(!text.contains("super-secret"), "{text}");
        assert!(text.contains("<redacted>"), "{text}");
    }

    #[test]
    fn credential_pick_prefers_non_empty_env() {
        assert_eq!(ScrobblingConfig::pick(Some("env".into()), "cfg"), "env");
        assert_eq!(ScrobblingConfig::pick(Some(String::new()), "cfg"), "cfg");
        assert_eq!(ScrobblingConfig::pick(None, "cfg"), "cfg");
    }

    #[test]
    fn user_lastfm_pair_wins_over_the_builtin_key() {
        let pair = |k: &str, s: &str| (k.to_string(), s.to_string());
        assert_eq!(
            ScrobblingConfig::with_builtin(pair("k", "s"), ("bk", "bs")),
            pair("k", "s")
        );
        assert_eq!(
            ScrobblingConfig::with_builtin(pair("k", ""), ("bk", "bs")),
            pair("bk", "bs")
        );
        assert_eq!(
            ScrobblingConfig::with_builtin(pair("", "s"), ("bk", "bs")),
            pair("bk", "bs")
        );
        assert_eq!(
            ScrobblingConfig::with_builtin(pair("", ""), ("bk", "bs")),
            pair("bk", "bs")
        );
    }

    #[test]
    fn smtc_defaults_true_and_round_trips() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        assert!(Config::default().integrations.smtc);
        let mut config = Config::default();
        config.integrations.smtc = false;
        config.save_to(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("[integrations]"), "{text}");
        assert!(text.contains("smtc = false"), "{text}");
        assert!(!Config::load_from(&path).integrations.smtc);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn discord_defaults_false_and_round_trips() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        assert!(!Config::default().integrations.discord);
        let mut config = Config::default();
        config.integrations.discord = true;
        config.save_to(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("[integrations]"), "{text}");
        assert!(text.contains("discord = true"), "{text}");
        assert!(Config::load_from(&path).integrations.discord);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn history_defaults_and_round_trip() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        let config = Config {
            history: HistoryConfig {
                enabled: false,
                max_entries: 500,
            },
            ..Config::default()
        };
        config.save_to(&path).unwrap();
        let loaded = Config::load_from(&path);
        assert!(!loaded.history.enabled);
        assert_eq!(loaded.history.max_entries, 500);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn pre_history_file_fills_defaults() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        fs::write(&path, "[audio]\nvolume = 0.5\n").unwrap();
        let loaded = Config::load_from(&path);
        assert!(loaded.history.enabled);
        assert_eq!(loaded.history.max_entries, 10_000);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_linear_volume_from_an_old_config_keeps_its_loudness() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        fs::write(&path, "[audio]\nvolume = 0.316\n").unwrap();
        let loaded = Config::load_from(&path);
        // A linear 0.316 is -10 dB, which is 50% on the taper.
        assert!(
            (loaded.audio.volume - 0.5).abs() < 1e-3,
            "{}",
            loaded.audio.volume
        );
        assert!(loaded.audio.volume_tapered);

        // Once saved, the position loads unchanged.
        loaded.save_to(&path).unwrap();
        assert_eq!(Config::load_from(&path).audio, loaded.audio);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn content_defaults_are_off() {
        let config = Config::default();
        assert!(!config.content.block_explicit);
        assert!(!config.content.block_ai);
        assert!(config.content.show_labels, "labels default on");
    }

    #[test]
    fn content_round_trips_as_documented_toml() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        let mut config = Config::default();
        config.content.block_explicit = true;
        config.content.block_ai = true;
        config.content.show_labels = false;
        config.save_to(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("[content]"));
        assert!(text.contains("show_labels = false"));
        assert_eq!(Config::load_from(&path), config);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn update_checks_default_on_and_round_trip() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        assert!(Config::default().updates.check_on_start);
        let mut config = Config::default();
        config.updates.check_on_start = false;
        config.save_to(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("[updates]"));
        assert!(text.contains("check_on_start = false"));
        assert_eq!(Config::load_from(&path), config);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn onboarded_defaults_false_reads_back_and_is_missing_in_older_configs() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        assert!(!Config::default().ui.onboarded);
        fs::write(&path, "[ui]\nclose_to_tray = true\n").unwrap();
        assert!(
            !Config::load_from(&path).ui.onboarded,
            "a config from before the marker is not onboarded"
        );
        let mut config = Config::default();
        config.ui.onboarded = true;
        config.save_to(&path).unwrap();
        assert!(fs::read_to_string(&path)
            .unwrap()
            .contains("onboarded = true"));
        assert!(Config::load_from(&path).ui.onboarded);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn close_to_tray_defaults_true_and_round_trips() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        assert!(Config::default().ui.close_to_tray);
        let mut config = Config::default();
        config.ui.close_to_tray = false;
        config.save_to(&path).unwrap();
        assert!(fs::read_to_string(&path)
            .unwrap()
            .contains("close_to_tray = false"));
        assert!(!Config::load_from(&path).ui.close_to_tray);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn hotkeys_default_to_empty_and_round_trip() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        let fresh = Config::default();
        assert_eq!(fresh.hotkeys.play_pause, "");
        assert_eq!(fresh.hotkeys.show_hide, "");
        let mut config = Config::default();
        config.hotkeys.play_pause = "Ctrl+Alt+Space".into();
        config.hotkeys.volume_up = "VolumeUp".into();
        config.save_to(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("[hotkeys]"), "{text}");
        assert_eq!(Config::load_from(&path), config);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn rack_defaults_and_mode_parse() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        fs::write(
            &path,
            "[ui]
mode = \"rack\"
",
        )
        .unwrap();
        let config = Config::load_from(&path);
        assert_eq!(config.ui.mode, UiMode::Rack);
        assert_eq!(config.rack, RackConfig::default());
        assert_eq!(config.rack.deck_face, DeckFace::Display);
        assert_eq!(config.rack.meters, MeterStyle::Needles);
        assert_eq!(config.rack.analyzer, AnalyzerStyle::Auto);
        assert_eq!(config.rack.lamp, LampColor::Amber);
        assert!(config.rack.eq_unit);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn rack_section_parses_partial_values() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        fs::write(
            &path,
            "[rack]
deck_face = \"transport\"
lamp = \"blue\"
analyzer = \"waterfall\"
",
        )
        .unwrap();
        let config = Config::load_from(&path);
        assert_eq!(config.rack.deck_face, DeckFace::Transport);
        assert_eq!(
            config.rack.analyzer,
            AnalyzerStyle::Recorder,
            "retired analyzer values map to the recorder"
        );
        for (text, style) in [
            ("cassette", AnalyzerStyle::Auto),
            ("tuner", AnalyzerStyle::Tuner),
            ("eq", AnalyzerStyle::Eq),
            ("none", AnalyzerStyle::Auto),
        ] {
            let rack: RackConfig = toml::from_str(&format!("analyzer = \"{text}\"")).unwrap();
            assert_eq!(rack.analyzer, style);
        }
        assert_eq!(config.rack.lamp, LampColor::Blue);
        assert_eq!(config.rack.meters, MeterStyle::Needles);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn remote_defaults_off_and_round_trips() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        let fresh = Config::default();
        assert!(!fresh.remote.enabled, "the phone remote is opt-in");
        assert_eq!(fresh.remote.port, REMOTE_DEFAULT_PORT);
        assert_eq!(fresh.remote.interface, "");
        assert!(fresh.remote.approve_new_devices);
        fs::write(&path, "[remote]\nenabled = true\n").unwrap();
        let partial = Config::load_from(&path);
        assert!(partial.remote.enabled);
        assert_eq!(partial.remote.port, REMOTE_DEFAULT_PORT);
        assert!(partial.remote.approve_new_devices);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn remote_port_is_clamped() {
        assert_eq!(clamp_remote_port(80), 1024);
        assert_eq!(clamp_remote_port(47820), 47820);
        assert_eq!(clamp_remote_port(u16::MAX), u16::MAX - 9);
    }

    #[test]
    fn lamp_brightness_is_clamped() {
        assert_eq!(clamp_lamp_brightness(0), LAMP_BRIGHTNESS_MIN);
        assert_eq!(clamp_lamp_brightness(255), LAMP_BRIGHTNESS_MAX);
        assert_eq!(clamp_lamp_brightness(70), 70);
        let rack = RackConfig {
            lamp_brightness: 5,
            ..RackConfig::default()
        }
        .clamped();
        assert_eq!(rack.lamp_brightness, LAMP_BRIGHTNESS_MIN);
    }

    #[test]
    fn a_config_without_sources_reads_as_tidal_only() {
        let default = SourcesConfig::default();
        assert_eq!(default.order, ["tidal"]);
        assert_eq!(default.disabled, Vec::<String>::new());
        assert_eq!(default.default, "tidal");

        let empty: Config = toml::from_str("").unwrap();
        assert_eq!(empty.sources, default);
        let one_x: Config = toml::from_str("[ui]\ndensity = \"compact\"\n").unwrap();
        assert_eq!(one_x.sources, default, "every 1.x config has no section");
    }

    #[test]
    fn a_fresh_config_writes_the_sources_section() {
        let text = toml::to_string_pretty(&Config::default()).unwrap();
        let start = text.find("[sources]").expect("a [sources] section");
        let rest = &text[start + "[sources]".len()..];
        let section = rest
            .lines()
            .take_while(|line| !line.trim_start().starts_with('['))
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(
            section, "order = [\"tidal\"]\ndisabled = []\ndefault = \"tidal\"",
            "the documented shape: {text}"
        );
        let read: Config = toml::from_str(&text).unwrap();
        assert_eq!(read.sources, SourcesConfig::default());
    }

    #[test]
    fn unknown_source_keys_survive_a_save() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        let mut config = Config::default();
        config.sources.order = vec!["jellyfin".into(), "tidal".into()];
        config.sources.disabled = vec!["jellyfin".into()];
        config.save_to(&path).unwrap();

        let read = Config::load_from(&path);
        assert_eq!(read.sources.order, ["jellyfin", "tidal"]);
        assert_eq!(read.sources.disabled, ["jellyfin"]);
        assert_eq!(read.sources.default, "tidal");

        // A partial section: a missing default still names TIDAL.
        fs::write(&path, "[sources]\ndisabled = [\"jellyfin\"]\n").unwrap();
        let partial = Config::load_from(&path);
        assert_eq!(partial.sources.order, ["tidal"]);
        assert_eq!(partial.sources.default, "tidal");
        let _ = fs::remove_dir_all(dir);
    }
}
