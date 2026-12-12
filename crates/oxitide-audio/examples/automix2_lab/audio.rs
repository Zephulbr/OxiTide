//! Decoding windows of tracks and writing WAV files for the lab.

use std::path::Path;

use oxitide_audio::automix2::decode_path;
use oxitide_audio::decode::{PcmBuffer, PcmFormat, PcmSink, StreamInfo};

/// Part of a decoded track: interleaved, normalized `f32`.
#[derive(Debug, Clone)]
pub struct Window {
    pub samples: Vec<f32>,
    pub channels: usize,
    pub rate: u32,
    /// Where the window starts on the track's timeline, seconds.
    pub start_s: f64,
    /// The whole track's decoded length, seconds.
    pub total_s: f64,
}

impl Window {
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1)
    }

    /// Frames `[from, to)`, as `f64`.
    pub fn slice_f64(&self, from: usize, to: usize) -> Vec<f64> {
        let ch = self.channels;
        let to = to.min(self.frames());
        let from = from.min(to);
        self.samples[from * ch..to * ch]
            .iter()
            .map(|&s| s as f64)
            .collect()
    }
}

pub enum Keep {
    /// The first `n` seconds.
    Head(f64),
    /// The last `n` seconds.
    Tail(f64),
}

struct WindowSink {
    keep: Keep,
    info: Option<StreamInfo>,
    samples: Vec<f32>,
    /// Frames dropped from the front (tail mode).
    dropped: u64,
    total: u64,
    enough: bool,
}

impl PcmSink for WindowSink {
    fn preferred_format(&self) -> PcmFormat {
        PcmFormat::F32
    }

    fn on_stream_info(&mut self, info: &StreamInfo) -> oxitide_audio::Result<()> {
        self.info = Some(*info);
        Ok(())
    }

    fn on_samples(&mut self, buf: PcmBuffer) -> oxitide_audio::Result<()> {
        let Some(info) = self.info else {
            return Ok(());
        };
        let ch = info.channels.max(1) as usize;
        match buf {
            PcmBuffer::F32(v) => self.samples.extend_from_slice(&v),
            PcmBuffer::I32(v) => self
                .samples
                .extend(v.iter().map(|&s| s as f32 / 2_147_483_648.0)),
        }
        let frames = (self.samples.len() / ch) as u64;
        match self.keep {
            Keep::Head(secs) => {
                self.total = frames;
                if frames as f64 >= secs * info.sample_rate as f64 {
                    self.enough = true;
                    // Stop the decoder: enough audio.
                    return Err(oxitide_audio::Error::Decode("window full".into()));
                }
            }
            Keep::Tail(secs) => {
                let keep = (secs * info.sample_rate as f64) as usize;
                let have = self.samples.len() / ch;
                // Drain in big steps so this stays linear.
                if have > keep * 2 {
                    let drop = have - keep;
                    self.samples.drain(..drop * ch);
                    self.dropped += drop as u64;
                }
                self.total = self.dropped + (self.samples.len() / ch) as u64;
            }
        }
        Ok(())
    }
}

/// Decode a window of `path`.
pub fn decode_window(path: &Path, keep: Keep) -> Result<Window, String> {
    let mut sink = WindowSink {
        keep,
        info: None,
        samples: Vec::new(),
        dropped: 0,
        total: 0,
        enough: false,
    };
    let result = decode_path(path, &mut sink);
    if let Err(e) = result {
        if !sink.enough {
            return Err(format!("{}: {e}", path.display()));
        }
    }
    let info = sink
        .info
        .ok_or_else(|| format!("{}: no audio", path.display()))?;
    let ch = info.channels.max(1) as usize;
    let rate = info.sample_rate;
    if let Keep::Tail(secs) = sink.keep {
        let keep = (secs * rate as f64) as usize;
        let have = sink.samples.len() / ch;
        if have > keep {
            let drop = have - keep;
            sink.samples.drain(..drop * ch);
            sink.dropped += drop as u64;
        }
    }
    let start_s = sink.dropped as f64 / rate as f64;
    let total_s = sink.total as f64 / rate as f64;
    Ok(Window {
        samples: sink.samples,
        channels: ch,
        rate,
        start_s,
        total_s,
    })
}

/// Write interleaved `f32` as a 32-bit float WAV.
pub fn write_wav(path: &Path, samples: &[f32], channels: usize, rate: u32) -> std::io::Result<()> {
    let data_len = (samples.len() * 4) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&3u16.to_le_bytes()); // IEEE float
    out.extend_from_slice(&(channels as u16).to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * channels as u32 * 4).to_le_bytes());
    out.extend_from_slice(&((channels * 4) as u16).to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(path, out)
}
