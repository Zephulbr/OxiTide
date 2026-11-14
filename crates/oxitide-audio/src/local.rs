//! Local files (V2-D9, V2-D35): the engine's decode path for
//! `StreamSource::File`.
//!
//! The file is read through `readahead::ReadAhead`, probed by symphonia and
//! positioned with the format reader's own accurate seek. Every local file
//! decodes gapless: the decoder trims the delay and padding the container
//! records (MP3 LAME/Xing; Ogg granule positions). A seek is placed by the
//! timestamps of the packets that decode, not by the seek's own report, so the
//! first sample is the target frame whatever the packet boundaries are.
//!
//! There is no disk cache, no download-ahead and no `AheadGate` here: the
//! engine opens the file and reads it as it plays.

use std::path::{Path, PathBuf};

use symphonia::core::codecs::audio::{well_known::CODEC_ID_AAC, AudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::CodecParameters;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Time, TimeBase};

use oxitide_core::{AudioFormat, ReplayGain, StreamPlan};

use crate::decode::{self, PcmBuffer, PcmFormat, PcmSink, ProbedFormat, StreamInfo};
use crate::error::{Error, Result};
use crate::readahead::{ReadAhead, ReadAheadControl, Source};
use crate::seek::Discarder;

/// A local file as a track resolved it: where it is and what the source knew
/// about its loudness and format.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalFile {
    pub path: PathBuf,
    pub replay_gain: ReplayGain,
    pub format: Option<AudioFormat>,
}

/// A local file opened for playback, at its start or at a seek target.
pub struct LocalTrack {
    name: String,
    reader: Box<dyn FormatReader>,
    track_id: u32,
    timebase: TimeBase,
    bits: Option<u32>,
    decoder: Decoder,
    seek_ms: Option<u64>,
    control: ReadAheadControl,
    len: u64,
    probed: ProbedFormat,
}

enum Decoder {
    /// Symphonia's own decoder, gapless.
    Symphonia(Box<dyn AudioDecoder>),
    /// HE-AAC (SBR/PS) from the AudioSpecificConfig: symphonia's AAC decoder
    /// has no SBR synthesis, so the TIDAL path's `rusty_aac` decodes it too.
    HeAac(Box<rusty_aac::AacDecoder>),
}

/// Probe, seek and set up the decoder for `path`, which is read through the
/// read-ahead reader. A missing or unreadable file is `Error::File`: the
/// engine skips the track with an error event. `published` gets the reader's
/// control as soon as the reader exists: the probe can wait on a slow drive,
/// and buffering must show then.
pub fn open(
    path: &Path,
    seek_ms: Option<u64>,
    published: impl FnOnce(ReadAheadControl),
) -> Result<LocalTrack> {
    let name = file_name(path);
    let file = std::fs::File::open(path).map_err(|e| file_error(&name, &e))?;
    let len = file.metadata().map_err(|e| file_error(&name, &e))?.len();
    let (source, control) =
        ReadAhead::spawn(source_for(path, file), len).map_err(|e| file_error(&name, &e))?;
    #[cfg(test)]
    test_hooks::record(path, &control);
    published(control.clone());
    let mss = MediaSourceStream::new(Box::new(source), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|ext| ext.to_str()) {
        hint.with_extension(ext);
    }
    let mut reader = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|e| Error::File(format!("{name}: {e}")))?;
    let (track_id, timebase, bits, params) = {
        let track = reader
            .default_track(TrackType::Audio)
            .ok_or_else(|| Error::File(format!("{name}: no audio track")))?;
        let Some(CodecParameters::Audio(params)) = track.codec_params.as_ref() else {
            return Err(Error::File(format!("{name}: unsupported codec parameters")));
        };
        let timebase = track
            .time_base
            .or_else(|| params.sample_rate.and_then(TimeBase::try_from_recip))
            .ok_or_else(|| Error::File(format!("{name}: no sample rate")))?;
        (track.id, timebase, params.bits_per_sample, params.clone())
    };
    if let Some(ms) = seek_ms {
        reader
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time: Time::from_millis_u64(ms),
                    track_id: Some(track_id),
                },
            )
            .map_err(|e| Error::File(format!("{name}: seek to {ms} ms failed ({e})")))?;
    }
    let decoder = if params.codec == CODEC_ID_AAC
        && decode::use_he_aac(false, params.extra_data.as_deref())
    {
        let asc = params
            .extra_data
            .as_deref()
            .ok_or_else(|| Error::File(format!("{name}: AAC without an AudioSpecificConfig")))?;
        let decoder = rusty_aac::AacDecoder::with_config_bytes(asc)
            .map_err(|e| Error::File(format!("{name}: {e}")))?;
        Decoder::HeAac(Box::new(decoder))
    } else {
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(&params, &AudioDecoderOptions::default().gapless(true))
            .map_err(|e| Error::File(format!("{name}: {e}")))?;
        Decoder::Symphonia(decoder)
    };
    Ok(LocalTrack {
        name,
        reader,
        track_id,
        timebase,
        bits,
        decoder,
        seek_ms,
        control,
        len,
        probed: decode::probed_format(&params),
    })
}

impl LocalTrack {
    /// The file's length when it was opened (the `total_bytes` of a local
    /// stream).
    pub fn file_len(&self) -> u64 {
        self.len
    }

    /// The plan the engine plays this file with: the source's format fields,
    /// falling back to what the file's own headers say, and the source's
    /// ReplayGain. A whole file has no segments or timing.
    pub fn stream_plan(&self, format: Option<&AudioFormat>, replay_gain: ReplayGain) -> StreamPlan {
        StreamPlan {
            init_url: None,
            segments: Vec::new(),
            timescale: 0,
            codec: format
                .and_then(|format| format.codec.clone())
                .or_else(|| self.probed.codec.clone()),
            sample_rate: format
                .and_then(|format| format.sample_rate)
                .or(self.probed.sample_rate),
            bit_depth: format
                .and_then(|format| format.bit_depth)
                .or(self.probed.bit_depth),
            bitrate_kbps: format.and_then(|format| format.bitrate_kbps),
            quality: None,
            manifest_hash: None,
            replay_gain,
        }
    }

    /// Decode into `sink`. Sink errors (a superseded session, a closed
    /// stream) pass through unchanged; anything the file does is `Error::File`.
    pub fn decode(self, sink: &mut dyn PcmSink) -> Result<()> {
        let LocalTrack {
            name,
            mut reader,
            track_id,
            timebase,
            bits,
            mut decoder,
            seek_ms,
            control,
            ..
        } = self;
        let mut output = Output {
            sink,
            seek_ms,
            timebase,
            info: None,
            format: PcmFormat::F32,
            discarder: Discarder::default(),
        };
        let result = match &mut decoder {
            Decoder::Symphonia(decoder) => decode_symphonia(
                reader.as_mut(),
                track_id,
                decoder.as_mut(),
                bits,
                &mut output,
            ),
            Decoder::HeAac(decoder) => {
                decode_aac(reader.as_mut(), track_id, decoder.as_mut(), &mut output)
            }
        };
        result.map_err(|e| match e {
            Error::File(message) => Error::File(format!("{name}: {message}")),
            other => other,
        })?;
        if output.info.is_none() {
            return Err(Error::File(format!("{name}: no audio")));
        }
        // The format reader ends a cut-short MP3 cleanly; only the reader
        // knows the file was shorter than when it was opened.
        if control.truncated() {
            return Err(Error::File(format!(
                "{name}: ended before its declared length (truncated?)"
            )));
        }
        Ok(())
    }
}

/// The decoded stream as the sink receives it: announced once, placed on the
/// track timeline, and trimmed to a seek's target.
struct Output<'a> {
    sink: &'a mut dyn PcmSink,
    seek_ms: Option<u64>,
    timebase: TimeBase,
    /// Set once the stream is announced to the sink.
    info: Option<StreamInfo>,
    /// The sample representation the sink asked for.
    format: PcmFormat,
    /// Frames still to drop from the front of the stream.
    discarder: Discarder,
}

impl Output<'_> {
    /// Announce the stream. `origin` is the timestamp (in the track's
    /// timebase) of the first frame the decoder outputs, after its own trim.
    /// Frames before time zero are dropped; a seek drops every frame before
    /// its target, and the stream starts at the target.
    fn start(&mut self, info: StreamInfo, origin: i64) -> Result<PcmFormat> {
        let rate = info.sample_rate;
        let origin = ticks_to_frames(origin, self.timebase, rate);
        let before_zero = (-origin).max(0) as u64;
        let first = origin.max(0) as u64;
        let (skip, start) = match self.seek_ms {
            Some(ms) => {
                let target = ms.saturating_mul(u64::from(rate)) / 1000;
                (
                    before_zero + target.saturating_sub(first),
                    target.max(first),
                )
            }
            None => (before_zero, first),
        };
        self.discarder = Discarder::new(skip);
        self.sink.on_start_frame(start);
        self.sink.on_stream_info(&info)?;
        self.format = self.sink.preferred_format();
        self.info = Some(info);
        Ok(self.format)
    }

    fn send(&mut self, buf: PcmBuffer) -> Result<()> {
        let channels = self.info.map_or(1, |info| info.channels);
        let (offset, len) = self.discarder.apply(buf.len(), channels);
        if len == 0 {
            return Ok(());
        }
        let buf = if offset == 0 && len == buf.len() {
            buf
        } else {
            trim_front(buf, offset, len)
        };
        self.sink.on_samples(buf)
    }
}

fn decode_symphonia(
    reader: &mut dyn FormatReader,
    track_id: u32,
    decoder: &mut dyn AudioDecoder,
    bits: Option<u32>,
    output: &mut Output<'_>,
) -> Result<()> {
    loop {
        let packet = match reader.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => return Ok(()),
            Err(e) => return Err(Error::File(e.to_string())),
        };
        if packet.track_id != track_id {
            continue;
        }
        // The decoder drops this packet's trim (encoder delay, and padding at
        // the end), so its output starts at pts + trim_start.
        let origin = packet.pts.get() + packet.trim_start.get() as i64;
        match decoder.decode(&packet) {
            Ok(decoded) => {
                // A block the decoder trimmed to nothing (encoder delay) places
                // no audio: the stream starts at the first frame that survives.
                if decoded.samples_interleaved() == 0 {
                    continue;
                }
                if output.info.is_none() {
                    let spec = decoded.spec();
                    let info = StreamInfo {
                        sample_rate: spec.rate(),
                        channels: spec.channels().count().max(1) as u16,
                        bits_per_sample: decode::normalize_bits(bits),
                        format: decode::source_format(&decoded, bits),
                    };
                    output.start(info, origin)?;
                }
                let n = decoded.samples_interleaved();
                let buf = match output.format {
                    PcmFormat::F32 => {
                        let mut buf = vec![0f32; n];
                        decoded.copy_to_slice_interleaved(&mut buf);
                        PcmBuffer::F32(buf)
                    }
                    PcmFormat::I32 { .. } => {
                        let mut buf = vec![0i32; n];
                        decoded.copy_to_slice_interleaved(&mut buf);
                        PcmBuffer::I32(buf)
                    }
                };
                output.send(buf)?;
            }
            Err(SymError::DecodeError(msg)) => {
                tracing::warn!("decode error: {msg}");
            }
            Err(SymError::IoError(_)) => return Ok(()),
            Err(e) => return Err(Error::File(e.to_string())),
        }
    }
}

fn decode_aac(
    reader: &mut dyn FormatReader,
    track_id: u32,
    decoder: &mut rusty_aac::AacDecoder,
    output: &mut Output<'_>,
) -> Result<()> {
    loop {
        let packet = match reader.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => return Ok(()),
            Err(e) => return Err(Error::File(e.to_string())),
        };
        if packet.track_id != track_id {
            continue;
        }
        let decoded = decoder
            .decode(&packet.data, Some(packet.pts.get()))
            .map_err(|e| Error::File(e.to_string()))?;
        if decoded.sample_rate == 0
            || decoded.channels == 0
            || decoded.samples.len() % decoded.channels as usize != 0
            || decoded.samples.iter().any(|sample| !sample.is_finite())
        {
            return Err(Error::File("AAC decoder returned invalid PCM".into()));
        }
        if decoded.samples.is_empty() {
            continue;
        }
        let info = StreamInfo {
            sample_rate: decoded.sample_rate,
            channels: decoded.channels,
            bits_per_sample: 16,
            format: PcmFormat::F32,
        };
        match output.info {
            None => {
                output.start(info, packet.pts.get())?;
            }
            Some(previous) if previous != info => {
                return Err(Error::File("AAC format changed during playback".into()));
            }
            Some(_) => {}
        }
        let buf = match output.format {
            PcmFormat::F32 => PcmBuffer::F32(decoded.samples),
            PcmFormat::I32 { .. } => PcmBuffer::I32(
                decoded
                    .samples
                    .iter()
                    .map(|sample| (sample * 2_147_483_648.0) as i32)
                    .collect(),
            ),
        };
        output.send(buf)?;
    }
}

/// Frames at `rate` for a timestamp in `timebase` (floor, exact in integers).
fn ticks_to_frames(ticks: i64, timebase: TimeBase, rate: u32) -> i64 {
    let scaled = i128::from(ticks) * i128::from(timebase.numer.get()) * i128::from(rate);
    let frames = scaled.div_euclid(i128::from(timebase.denom.get()));
    frames.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
}

/// `buf` without its first `offset` samples, keeping `len` samples after them.
fn trim_front(buf: PcmBuffer, offset: usize, len: usize) -> PcmBuffer {
    match buf {
        PcmBuffer::F32(mut v) => {
            v.truncate(offset + len);
            v.drain(..offset);
            PcmBuffer::F32(v)
        }
        PcmBuffer::I32(mut v) => {
            v.truncate(offset + len);
            v.drain(..offset);
            PcmBuffer::I32(v)
        }
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

fn file_error(name: &str, error: &std::io::Error) -> Error {
    Error::File(format!("{name}: {error}"))
}

fn source_for(path: &Path, file: std::fs::File) -> Source {
    #[cfg(test)]
    let file = match test_hooks::wrap(path, file) {
        Ok(source) => return source,
        Err(file) => file,
    };
    #[cfg(not(test))]
    let _ = path;
    Box::new(file)
}

/// Test-only stand-ins for a file: a source that blocks, fails or ends early,
/// and the controls of the readers opened on a path.
#[cfg(test)]
pub(crate) mod test_hooks {
    use std::fs::File;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    use super::{ReadAheadControl, Source};

    type Wrap = Arc<dyn Fn(File) -> Source + Send + Sync>;

    static WRAPS: Mutex<Vec<(PathBuf, Wrap)>> = Mutex::new(Vec::new());
    static CONTROLS: Mutex<Vec<(PathBuf, ReadAheadControl)>> = Mutex::new(Vec::new());

    /// Open `path` through `wrap` instead of directly.
    pub(crate) fn install(path: &Path, wrap: impl Fn(File) -> Source + Send + Sync + 'static) {
        let wrap: Wrap = Arc::new(wrap);
        WRAPS.lock().unwrap().push((path.to_path_buf(), wrap));
    }

    pub(crate) fn uninstall(path: &Path) {
        WRAPS.lock().unwrap().retain(|(p, _)| p != path);
    }

    pub(super) fn wrap(path: &Path, file: File) -> Result<Source, File> {
        let wrap = WRAPS
            .lock()
            .unwrap()
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, wrap)| wrap.clone());
        match wrap {
            Some(wrap) => Ok((*wrap)(file)),
            None => Err(file),
        }
    }

    pub(super) fn record(path: &Path, control: &ReadAheadControl) {
        CONTROLS
            .lock()
            .unwrap()
            .push((path.to_path_buf(), control.clone()));
    }

    /// Every control opened on `path` so far.
    pub(crate) fn controls(path: &Path) -> Vec<ReadAheadControl> {
        CONTROLS
            .lock()
            .unwrap()
            .iter()
            .filter(|(p, _)| p == path)
            .map(|(_, control)| control.clone())
            .collect()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::{Read, Seek, SeekFrom};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;
    use crate::decode::CollectSink;

    fn fixture_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../oxitide-local/tests/fixtures")
    }

    /// A private copy of a committed fixture, so tests never touch the source
    /// files and a copy can be truncated.
    pub(crate) fn copy_of(name: &str) -> PathBuf {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "oxitide-local-audio-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let copy = dir.join(name);
        std::fs::copy(fixture_dir().join(name), &copy).unwrap();
        copy
    }

    fn decode(path: &Path, seek_ms: Option<u64>) -> Result<CollectSink> {
        let mut sink = CollectSink::new();
        open(path, seek_ms, |_| {})?.decode(&mut sink)?;
        Ok(sink)
    }

    /// Frames a sink with `channels` interleaved channels received.
    fn frames(sink: &CollectSink) -> usize {
        sink.samples.len() / sink.info.unwrap().channels as usize
    }

    /// Every decoded frame of the 1 s fixtures: 8 kHz mono.
    const SOURCE_FRAMES: usize = 8000;

    #[test]
    fn plays_each_local_format_from_its_copy() {
        let mut report = Vec::new();
        for name in [
            "tone-a.wav",
            "tone-a.aiff",
            "tone-a.flac",
            "tone-a-no-md5.flac",
            "tone-a.mp3",
            "tone-a.ogg",
            "tone-a-alac.m4a",
            "tone-a-aac.m4a",
        ] {
            let sink = decode(&copy_of(name), None).unwrap();
            let info = sink.info.unwrap();
            assert_eq!(info.sample_rate, 8000, "{name}");
            assert_eq!(info.channels, 1, "{name}");
            report.push(format!("{name}: {} frames", frames(&sink)));
        }
        eprintln!("local decode frames (source: {SOURCE_FRAMES}): {report:?}");
        for name in [
            "tone-a.wav",
            "tone-a.aiff",
            "tone-a.flac",
            "tone-a-no-md5.flac",
            "tone-a.mp3",
            "tone-a.ogg",
            "tone-a-alac.m4a",
        ] {
            assert_eq!(
                frames(&decode(&copy_of(name), None).unwrap()),
                SOURCE_FRAMES,
                "{name}"
            );
        }
        // symphonia 0.6.1's isomp4 parses the edit list but never applies it,
        // so the AAC encoder's priming and padding play (9 AAC frames of 1024).
        assert_eq!(
            frames(&decode(&copy_of("tone-a-aac.m4a"), None).unwrap()),
            9216
        );
    }

    #[test]
    fn a_seek_lands_on_the_target_frame_of_a_flac_exactly() {
        let path = copy_of("tone-a.flac");
        let whole = decode(&path, None).unwrap();
        for ms in [125u64, 500, 750, 999] {
            let target = (ms * 8) as usize;
            let seeked = decode(&path, Some(ms)).unwrap();
            assert_eq!(seeked.samples, whole.samples[target..], "seek to {ms} ms");
        }
    }

    #[test]
    fn a_seek_past_the_end_is_an_error_for_the_track() {
        let path = copy_of("tone-a.flac");
        let error = decode(&path, Some(5_000)).err().unwrap();
        assert!(matches!(error, Error::File(_)), "{error:?}");
    }

    /// HE-AAC (SBR and PS, from the AudioSpecificConfig) takes the `rusty_aac`
    /// branch, which symphonia's AAC decoder cannot replace, at its output rate.
    #[test]
    fn he_aac_plays_at_its_output_rate() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/he_aac_v1_96k_hierarchical.mp4");
        let sink = decode(&path, None).unwrap();
        let info = sink.info.unwrap();
        assert_eq!((info.sample_rate, info.channels), (48000, 2));
        assert_eq!(sink.samples.len(), 149_504 * 2);
    }

    /// V2-D9's open check, answered by measurement: the LAME/Xing header of
    /// the committed MP3 carries its encoder delay and padding. Decoded with
    /// gapless on (the engine's setting) it must give exactly the source's
    /// frames; with gapless off it shows what the trim removes.
    #[test]
    fn mp3_gapless_trims_the_lame_delay_and_padding() {
        let path = copy_of("tone-a.mp3");
        let gapless = frames(&decode(&path, None).unwrap());
        let raw = raw_symphonia_frames(&path, false);
        eprintln!("mp3 frames: source {SOURCE_FRAMES}, gapless {gapless}, raw {raw}");
        assert_eq!(gapless, SOURCE_FRAMES, "gapless decode of tone-a.mp3");
        assert!(
            raw > SOURCE_FRAMES,
            "the raw decode carries delay and padding ({raw})"
        );
    }

    /// Symphonia's decode of `path` with the gapless flag set as given, outside
    /// the engine: the reference for what the trim removes.
    fn raw_symphonia_frames(path: &Path, gapless: bool) -> usize {
        let source = crate::demux::FileSource::open(path).unwrap();
        let mss = MediaSourceStream::new(Box::new(source), Default::default());
        let mut hint = Hint::new();
        hint.with_extension("mp3");
        let mut reader = symphonia::default::get_probe()
            .probe(
                &hint,
                mss,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .unwrap();
        let track = reader.default_track(TrackType::Audio).unwrap();
        let track_id = track.id;
        let Some(CodecParameters::Audio(params)) = track.codec_params.clone() else {
            panic!("no audio parameters");
        };
        let mut decoder = symphonia::default::get_codecs()
            .make_audio_decoder(&params, &AudioDecoderOptions::default().gapless(gapless))
            .unwrap();
        let mut total = 0usize;
        while let Some(packet) = reader.next_packet().unwrap() {
            if packet.track_id != track_id {
                continue;
            }
            let decoded = decoder.decode(&packet).unwrap();
            total += decoded.samples_interleaved() / decoded.spec().channels().count();
        }
        total
    }

    /// A 12.5 s, 8 kHz mono WAV of 200 KB: more than one read chunk, so a
    /// fault after the probe lands in the middle of the track.
    pub(crate) fn long_wav() -> PathBuf {
        const FRAMES: u32 = 100_000;
        let data_len = FRAMES * 2;
        let mut bytes = Vec::with_capacity(44 + data_len as usize);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&8000u32.to_le_bytes());
        bytes.extend_from_slice(&16_000u32.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        for i in 0..FRAMES {
            let sample = ((i as f32 * 0.05).sin() * 8000.0) as i16;
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        let path = copy_of("tone-a.wav");
        std::fs::write(&path, bytes).unwrap();
        path
    }

    /// A file that stops at `from`, by ending early or by failing, while its
    /// last 4 KB stay readable: the probe reads the end of a file.
    struct Faulty {
        file: std::fs::File,
        pos: u64,
        from: u64,
        len: u64,
        fail: bool,
    }

    impl Read for Faulty {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            let tail = self.len.saturating_sub(4096);
            if self.pos >= self.from && self.pos < tail {
                return if self.fail {
                    Err(std::io::Error::other("disk gone"))
                } else {
                    Ok(0)
                };
            }
            let take = if self.pos < self.from {
                out.len().min((self.from - self.pos) as usize)
            } else {
                out.len()
            };
            let n = self.file.read(&mut out[..take])?;
            self.pos += n as u64;
            Ok(n)
        }
    }

    impl Seek for Faulty {
        fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
            self.pos = self.file.seek(pos)?;
            Ok(self.pos)
        }
    }

    /// `file` as a source that goes bad at byte `from` (see `Faulty`).
    pub(crate) fn fault_source(file: std::fs::File, len: u64, from: u64, fail: bool) -> Source {
        Box::new(Faulty {
            file,
            pos: 0,
            from,
            len,
            fail,
        })
    }

    /// Plays a file that goes bad at byte 140 000: the audio read before it
    /// plays, then the track ends with one file error.
    fn play_faulty(fail: bool) -> (Result<()>, usize) {
        let path = long_wav();
        let len = std::fs::metadata(&path).unwrap().len();
        test_hooks::install(&path, move |file| {
            Box::new(Faulty {
                file,
                pos: 0,
                from: 140_000,
                len,
                fail,
            })
        });
        let mut sink = CollectSink::new();
        let result = open(&path, None, |_| {}).and_then(|track| track.decode(&mut sink));
        test_hooks::uninstall(&path);
        (result, frames(&sink))
    }

    #[test]
    fn a_file_truncated_while_it_plays_ends_its_track_with_a_file_error() {
        let (result, played) = play_faulty(false);
        assert!(
            matches!(result, Err(Error::File(ref m)) if m.contains("ended")),
            "{result:?}"
        );
        assert!(played > 0 && played < 100_000, "{played}");
    }

    #[test]
    fn a_read_error_while_it_plays_ends_its_track_with_a_file_error() {
        let (result, played) = play_faulty(true);
        assert!(
            matches!(result, Err(Error::File(ref m)) if m.contains("disk gone")),
            "{result:?}"
        );
        assert!(played > 0 && played < 100_000, "{played}");
    }

    #[test]
    fn a_truncated_wav_is_a_file_error() {
        let path = fixture_dir().join("truncated.wav");
        let error = decode(&path, None).err().unwrap();
        assert!(matches!(error, Error::File(_)), "{error:?}");
    }

    #[test]
    fn a_missing_file_is_a_file_error_at_open() {
        let path = std::env::temp_dir().join("oxitide-local-audio-no-such-file.flac");
        let _ = std::fs::remove_file(&path);
        let error = open(&path, None, |_| {}).err().unwrap();
        assert!(matches!(error, Error::File(_)), "{error:?}");
        assert!(error.is_track_unavailable());
        assert!(!error.is_transient());
    }

    #[test]
    fn stream_plan_takes_the_resolved_format_and_falls_back_to_the_probe() {
        let path = copy_of("tone-a.flac");
        let gain = ReplayGain {
            track_gain_db: Some(-3.5),
            track_peak: Some(0.9),
            album_gain_db: None,
            album_peak: None,
        };
        let track = open(&path, None, |_| {}).unwrap();
        let plan = track.stream_plan(None, gain);
        assert_eq!(plan.codec.as_deref(), Some("flac"));
        assert_eq!(plan.sample_rate, Some(8000));
        assert_eq!(plan.replay_gain, gain);
        assert!(plan.segments.is_empty());
        let known = AudioFormat {
            codec: Some("alac".into()),
            sample_rate: Some(44100),
            bit_depth: Some(24),
            channels: None,
            bitrate_kbps: Some(320),
        };
        let plan = open(&path, None, |_| {})
            .unwrap()
            .stream_plan(Some(&known), gain);
        assert_eq!(plan.codec.as_deref(), Some("alac"));
        assert_eq!(plan.sample_rate, Some(44100));
        assert_eq!(plan.bit_depth, Some(24));
        assert_eq!(plan.bitrate_kbps, Some(320));
    }

    #[test]
    fn the_reader_thread_of_a_finished_track_has_exited() {
        let path = copy_of("tone-a.wav");
        let _ = decode(&path, None).unwrap();
        let controls = test_hooks::controls(&path);
        assert!(!controls.is_empty());
        for control in controls {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !control.has_exited() {
                assert!(
                    std::time::Instant::now() < deadline,
                    "reader thread still running"
                );
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
    }
}
