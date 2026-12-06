//! What the analysis tests share: audio files written at test time (WAV and a verbatim
//! FLAC, so no encoder and no large fixture is needed), a host whose inputs a test sets,
//! and a scanned library in a temp folder. Never the app's data folders.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use oxitide_core::{Source, SourceActivity, TrackRef};
use oxitide_local::index::Index;
use oxitide_local::volume::{VolumeId, VolumeKind, VolumeLookup};

use super::service::{AnalysisHost, HostInputs, Timing};
use super::AnalysisStatus;
use crate::sources::local::testing::{drive, folder, temp_dir, FakeLookup, USB};
use crate::sources::local::LocalSource;
use crate::sources::scan_host::FilesystemScan;

/// `frames` frames of a tone at `rate` with `channels`, in −1..1: a short fade in, a
/// steady middle and a fade out over the last 1.5 s (so the stored end has something to
/// measure), `hz` apart for each file.
pub fn tone(rate: u32, channels: usize, seconds: f64, hz: f64) -> Vec<f32> {
    let frames = (f64::from(rate) * seconds) as usize;
    let fade_in = f64::from(rate) * 0.2;
    let fade_out = f64::from(rate) * 1.5;
    let mut samples = Vec::with_capacity(frames * channels);
    for i in 0..frames {
        let t = i as f64 / f64::from(rate);
        let left = (frames - i) as f64;
        let gain = (i as f64 / fade_in).min(1.0) * (left / fade_out).min(1.0);
        // A little beat on top, so the analysis has onsets to work with.
        let pulse = if (t * 2.0).fract() < 0.05 { 0.2 } else { 0.0 };
        let value = gain * (0.35 * (std::f64::consts::TAU * hz * t).sin() + pulse);
        for _ in 0..channels {
            samples.push(value as f32);
        }
    }
    samples
}

fn pcm16(sample: f32) -> i16 {
    (sample.clamp(-1.0, 1.0) * 32_767.0).round() as i16
}

/// A 16-bit PCM WAV.
pub fn write_wav(path: &Path, rate: u32, channels: u16, samples: &[f32]) {
    let data_len = u32::try_from(samples.len() * 2).unwrap();
    let mut bytes = Vec::with_capacity(44 + samples.len() * 2);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&channels.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
    bytes.extend_from_slice(&(channels * 2).to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for &sample in samples {
        bytes.extend_from_slice(&pcm16(sample).to_le_bytes());
    }
    std::fs::write(path, bytes).unwrap();
}

/// A 16-bit FLAC of verbatim subframes (no prediction: larger than an encoder's file, but
/// a real FLAC stream with its STREAMINFO, frame headers and CRCs; the MD5 is zero, which
/// FLAC allows). 44.1 and 48 kHz are coded in the frame header.
pub fn write_flac(path: &Path, rate: u32, channels: u8, samples: &[f32]) {
    const BLOCK: usize = 4096;
    let channels_usize = usize::from(channels);
    let frames = samples.len() / channels_usize;
    let mut out = Vec::new();
    out.extend_from_slice(b"fLaC");
    // The last metadata block, type 0 (STREAMINFO), 34 bytes.
    out.extend_from_slice(&[0x80, 0, 0, 34]);
    let mut info = Bits::default();
    info.put(BLOCK as u64, 16);
    info.put(BLOCK as u64, 16);
    info.put(0, 24);
    info.put(0, 24);
    info.put(u64::from(rate), 20);
    info.put(u64::from(channels - 1), 3);
    info.put(15, 5);
    info.put(frames as u64, 36);
    out.extend_from_slice(&info.bytes);
    out.extend_from_slice(&[0; 16]);

    let rate_code = match rate {
        44_100 => 0b1001,
        48_000 => 0b1010,
        _ => panic!("write_flac codes 44.1 and 48 kHz only"),
    };
    for (number, start) in (0..frames).step_by(BLOCK).enumerate() {
        let len = BLOCK.min(frames - start);
        let mut header = vec![0xFF, 0xF8];
        // Block size from the 16 bits after the frame number; the sample rate code.
        header.push((0b0111 << 4) | rate_code);
        // Independent channels, 16 bits a sample.
        header.push(((channels - 1) << 4) | (0b100 << 1));
        header.extend_from_slice(&utf8_number(number as u32));
        header.extend_from_slice(&((len - 1) as u16).to_be_bytes());
        header.push(crc8(&header));
        let mut frame = header;
        for channel in 0..channels_usize {
            // Verbatim subframe, no wasted bits.
            frame.push(0b0000_0010);
            for i in start..start + len {
                frame
                    .extend_from_slice(&pcm16(samples[i * channels_usize + channel]).to_be_bytes());
            }
        }
        let crc = crc16(&frame);
        frame.extend_from_slice(&crc.to_be_bytes());
        out.extend_from_slice(&frame);
    }
    std::fs::write(path, out).unwrap();
}

#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    used: u32,
}

impl Bits {
    fn put(&mut self, value: u64, bits: u32) {
        for bit in (0..bits).rev() {
            if self.used.is_multiple_of(8) {
                self.bytes.push(0);
            }
            let set = (value >> bit) & 1 == 1;
            if set {
                let last = self.bytes.len() - 1;
                self.bytes[last] |= 0x80 >> (self.used % 8);
            }
            self.used += 1;
        }
    }
}

/// FLAC's UTF-8-like frame number.
fn utf8_number(value: u32) -> Vec<u8> {
    char::from_u32(value)
        .map(|c| c.to_string().into_bytes())
        .expect("a frame number below the surrogates")
}

fn crc8(bytes: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &byte in bytes {
        crc ^= byte;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 {
                (crc << 1) ^ 0x07
            } else {
                crc << 1
            };
        }
    }
    crc
}

fn crc16(bytes: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &byte in bytes {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x8005
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// A host whose inputs the test sets, over a real Local source.
pub struct TestHost {
    pub source: Weak<LocalSource>,
    pub inputs: Mutex<HostInputs>,
    pub statuses: Mutex<Vec<(Instant, AnalysisStatus)>>,
    /// Inputs read so far (each decision reads them once).
    pub reads: std::sync::atomic::AtomicUsize,
    pub index_gone: AtomicBool,
    /// The main window is hidden to the tray.
    pub hidden: AtomicBool,
}

impl TestHost {
    pub fn new(source: &Arc<LocalSource>) -> Arc<Self> {
        Arc::new(Self {
            source: Arc::downgrade(source),
            inputs: Mutex::new(HostInputs {
                enabled: true,
                local_ready: true,
                ..HostInputs::default()
            }),
            statuses: Mutex::new(Vec::new()),
            reads: std::sync::atomic::AtomicUsize::new(0),
            index_gone: AtomicBool::new(false),
            hidden: AtomicBool::new(false),
        })
    }

    pub fn set(&self, change: impl FnOnce(&mut HostInputs)) {
        change(&mut self.inputs.lock().unwrap());
    }

    pub fn last(&self) -> Option<AnalysisStatus> {
        self.statuses.lock().unwrap().last().map(|(_, s)| s.clone())
    }
}

impl AnalysisHost for TestHost {
    fn index(&self) -> Option<Arc<Index>> {
        if self.index_gone.load(Ordering::SeqCst) {
            return None;
        }
        self.source.upgrade()?.host()?.index()
    }

    fn lookup(&self) -> Arc<dyn VolumeLookup + Send + Sync> {
        self.source.upgrade().expect("the source").lookup()
    }

    fn inputs(&self, now: Instant) -> HostInputs {
        self.reads.fetch_add(1, Ordering::SeqCst);
        let mut inputs = self.inputs.lock().unwrap().clone();
        if let Some(source) = self.source.upgrade() {
            inputs.scan_running |= !matches!(source.activity(), SourceActivity::None);
            let seen = source.watch().seen(now);
            if inputs.seen.current.is_none() {
                inputs.seen = seen;
            }
        }
        inputs
    }

    fn changed(&self, status: &AnalysisStatus) {
        self.statuses
            .lock()
            .unwrap()
            .push((Instant::now(), status.clone()));
    }

    fn away_volumes(&self) -> Vec<VolumeId> {
        self.source
            .upgrade()
            .map(|source| source.away_volumes())
            .unwrap_or_default()
    }

    fn window_hidden(&self) -> bool {
        self.hidden.load(Ordering::SeqCst)
    }
}

/// Fast clocks for tests, at normal priority.
pub fn quick() -> Timing {
    Timing {
        tick: Duration::from_millis(50),
        emit_gap: Duration::from_millis(200),
        idle: Duration::from_millis(200),
        defer: Duration::from_secs(600),
        lower_priority: false,
        cores: Some(8),
    }
}

/// Waits up to `limit` for `condition`.
pub fn wait_until(limit: Duration, what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + limit;
    while !condition() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// One file of a test library: its name and what writes it.
pub type FileWriter<'a> = (&'a str, &'a dyn Fn(&Path));

/// A Local source over a temp library: `files` (name, writer) are written under
/// `<dir>/drive/Music` and scanned for real, on a USB drive mounted at `<dir>/drive`.
pub struct Library {
    pub dir: PathBuf,
    pub source: Arc<LocalSource>,
    pub lookup: Arc<FakeLookup>,
    kind: VolumeKind,
}

impl Library {
    pub fn new(name: &str, files: &[FileWriter<'_>]) -> Self {
        Self::on_drive(name, VolumeKind::Removable, files)
    }

    /// [`new`](Self::new) with the drive's kind (and so its class).
    pub fn on_drive(name: &str, kind: VolumeKind, files: &[FileWriter<'_>]) -> Self {
        let dir = temp_dir(&format!("analysis-{name}"));
        let mount = dir.join("drive");
        let music = mount.join("Music");
        std::fs::create_dir_all(&music).unwrap();
        for (file, write) in files {
            write(&music.join(file));
        }
        let lookup = FakeLookup::with(vec![drive(USB, &mount.display().to_string(), kind)]);
        let source = Arc::new(LocalSource::new(lookup.clone()));
        source.set_roots(vec![folder(USB, "Music")]);
        crate::sources::local::open_library(
            &source,
            &dir.join("local.db"),
            Arc::new(FilesystemScan),
            Arc::new(|| {}),
            false,
        );
        let library = Self {
            dir,
            source,
            lookup,
            kind,
        };
        let names: Vec<String> = files.iter().map(|(name, _)| (*name).to_owned()).collect();
        wait_until(Duration::from_secs(60), "the first scan", || {
            matches!(library.source.activity(), SourceActivity::None)
                && library.tracks(&names).iter().all(Option::is_some)
        });
        library
    }

    pub fn index(&self) -> Arc<Index> {
        self.source.host().unwrap().index().unwrap()
    }

    /// Unplugs the library's drive (the index is not told: its poll has not run yet).
    pub fn unplug(&self) {
        self.lookup.detach(USB);
    }

    /// Plugs it back in at the same place.
    pub fn plug(&self) {
        self.lookup.attach(drive(
            USB,
            &self.dir.join("drive").display().to_string(),
            self.kind,
        ));
    }

    /// The track ref of each named file, `None` while it is not keyed yet.
    pub fn tracks(&self, names: &[String]) -> Vec<Option<TrackRef>> {
        let Some(index) = self.source.host().and_then(|host| host.index()) else {
            return vec![None; names.len()];
        };
        let keys: Vec<oxitide_local::index::LocationKey> = names
            .iter()
            .map(|name| oxitide_local::index::LocationKey {
                root: folder(USB, "Music"),
                relative_path: name.clone(),
            })
            .collect();
        index
            .location_tracks(&keys)
            .unwrap_or_else(|_| vec![None; names.len()])
    }

    /// The track ref of one named file.
    pub fn track(&self, name: &str) -> TrackRef {
        self.tracks(&[name.to_owned()])[0]
            .clone()
            .expect("the file is indexed")
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        self.source.shutdown();
    }
}
