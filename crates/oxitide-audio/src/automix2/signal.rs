//! Signal primitives shared by AutoMix2's analysis and scorecard: decimation to
//! the analysis rate, a short-time Fourier transform, mel/MFCC and chroma maps,
//! spectral peaks, and ITU-R BS.1770 K-weighting.
//!
//! Everything here is pure and allocation-light; times are seconds.

use std::f64::consts::PI;
use std::sync::Arc;

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

/// STFT size and hop at the analysis rate (~22–24 kHz): ~90 ms windows every
/// ~11 ms.
pub const FFT_SIZE: usize = 2048;
pub const HOP: usize = 256;
/// Mel bands behind the MFCCs, and the MFCCs kept (c1..c13; c0 is loudness).
pub const MEL_BANDS: usize = 40;
pub const MFCC: usize = 13;
/// Spectral peaks kept per beat for roughness.
pub const PEAKS: usize = 16;
/// Band edges, Hz: sub < 60 ≤ low < 200 ≤ low-mid < 800 ≤ mid < 2500 ≤ high.
pub const BAND_EDGES_HZ: [f64; 4] = [60.0, 200.0, 800.0, 2500.0];
pub const BANDS: usize = 5;

/// The integer decimation factor for a source rate: the largest factor that
/// divides `rate` and keeps the analysis rate at or above 20 kHz (44.1 and
/// 48 kHz families land on 22.05 / 24 kHz; 32 kHz and below stay as they are).
pub fn decimation_factor(rate: u32) -> u32 {
    let mut m = (rate / 20_000).max(1);
    while m > 1 && !rate.is_multiple_of(m) {
        m -= 1;
    }
    m
}

/// Streaming anti-aliased integer decimator for one channel: a Kaiser-windowed
/// sinc low-pass evaluated only at the kept samples. Output sample `n` is
/// centred on input sample `n · factor`, so there is no delay to compensate.
pub struct Decimator {
    factor: usize,
    taps: Vec<f32>,
    half: usize,
    /// Input samples from global index `base` on.
    input: Vec<f32>,
    base: usize,
    /// Next output index to produce.
    next: usize,
}

impl Decimator {
    pub fn new(factor: u32) -> Self {
        let factor = factor.max(1) as usize;
        if factor == 1 {
            return Self {
                factor,
                taps: vec![1.0],
                half: 0,
                input: Vec::new(),
                base: 0,
                next: 0,
            };
        }
        // Pass to 0.40 of the output rate, stop by 0.5 (~60 dB): the content
        // above ~9 kHz matters to none of the features.
        let half = 18 * factor;
        let n = 2 * half + 1;
        let cutoff = 0.45 / factor as f64; // cycles per input sample
        let beta = 5.65; // Kaiser, ~60 dB
        let i0_beta = bessel_i0(beta);
        let mut taps: Vec<f64> = (0..n)
            .map(|i| {
                let j = i as f64 - half as f64;
                let sinc = if j == 0.0 {
                    2.0 * cutoff
                } else {
                    (2.0 * PI * cutoff * j).sin() / (PI * j)
                };
                let r = j / half as f64;
                let w = bessel_i0(beta * (1.0 - r * r).max(0.0).sqrt()) / i0_beta;
                sinc * w
            })
            .collect();
        let sum: f64 = taps.iter().sum();
        for t in &mut taps {
            *t /= sum;
        }
        Self {
            factor,
            taps: taps.into_iter().map(|t| t as f32).collect(),
            half,
            input: Vec::new(),
            base: 0,
            next: 0,
        }
    }

    /// Feed input samples; decimated output is appended to `out`.
    pub fn push(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        if self.factor == 1 {
            out.extend_from_slice(samples);
            return;
        }
        self.input.extend_from_slice(samples);
        self.drain(out, false);
    }

    /// Flush the tail (zero padding past the end).
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        if self.factor == 1 {
            return;
        }
        self.drain(out, true);
    }

    fn drain(&mut self, out: &mut Vec<f32>, flush: bool) {
        let end = self.base + self.input.len(); // one past the last input
        loop {
            let centre = self.next * self.factor;
            if centre >= end {
                break;
            }
            if !flush && centre + self.half >= end {
                break;
            }
            let mut acc = 0.0f32;
            let lo = centre as isize - self.half as isize;
            for (k, &tap) in self.taps.iter().enumerate() {
                let i = lo + k as isize;
                if i < self.base as isize {
                    continue; // before the start: zero
                }
                let i = i as usize;
                if i >= end {
                    break; // past the end: zero
                }
                acc += tap * self.input[i - self.base];
            }
            out.push(acc);
            self.next += 1;
        }
        // Drop input no future output needs.
        let keep_from = (self.next * self.factor).saturating_sub(self.half);
        if keep_from > self.base {
            let drop = (keep_from - self.base).min(self.input.len());
            self.input.drain(..drop);
            self.base += drop;
        }
    }
}

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let half = x / 2.0;
    for k in 1..50 {
        term *= (half / k as f64) * (half / k as f64);
        sum += term;
        if term < 1e-12 * sum {
            break;
        }
    }
    sum
}

/// A centred, zero-padded STFT over a mono signal: frame `f` is centred on
/// sample `f · HOP`. Returns power spectra (`FFT_SIZE / 2 + 1` bins each).
pub struct Stft {
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    scratch: Vec<Complex<f32>>,
    buf: Vec<Complex<f32>>,
}

impl Default for Stft {
    fn default() -> Self {
        Self::new()
    }
}

impl Stft {
    pub fn new() -> Self {
        let fft = FftPlanner::new().plan_fft_forward(FFT_SIZE);
        let window = (0..FFT_SIZE)
            .map(|i| (0.5 - 0.5 * (2.0 * PI * i as f64 / FFT_SIZE as f64).cos()) as f32)
            .collect();
        let scratch = vec![Complex::default(); fft.get_inplace_scratch_len()];
        Self {
            fft,
            window,
            scratch,
            buf: vec![Complex::default(); FFT_SIZE],
        }
    }

    /// Number of frames for `len` samples.
    pub fn frames(len: usize) -> usize {
        if len == 0 {
            0
        } else {
            len.div_ceil(HOP)
        }
    }

    /// Power spectrum of frame `f` into `out` (resized to the bin count).
    pub fn power(&mut self, signal: &[f32], f: usize, out: &mut Vec<f32>) {
        let centre = (f * HOP) as isize;
        let start = centre - (FFT_SIZE / 2) as isize;
        for (k, slot) in self.buf.iter_mut().enumerate() {
            let i = start + k as isize;
            let s = if i >= 0 && (i as usize) < signal.len() {
                signal[i as usize]
            } else {
                0.0
            };
            *slot = Complex::new(s * self.window[k], 0.0);
        }
        self.fft
            .process_with_scratch(&mut self.buf, &mut self.scratch);
        let bins = FFT_SIZE / 2 + 1;
        out.clear();
        out.extend(self.buf[..bins].iter().map(|c| c.norm_sqr()));
    }
}

/// Frequency of bin `k` at `rate`.
pub fn bin_hz(k: usize, rate: f64) -> f64 {
    k as f64 * rate / FFT_SIZE as f64
}

/// Precomputed spectral maps at one analysis rate: band ranges, the mel
/// filterbank, the DCT, chroma weights.
pub struct SpectralMaps {
    pub rate: f64,
    band_bins: [(usize, usize); BANDS],
    mel: Vec<Vec<(usize, f32)>>,
    dct: Vec<[f32; MEL_BANDS]>,
    chroma: Vec<(usize, [f32; 2], [usize; 2])>,
}

fn hz_to_mel(f: f64) -> f64 {
    2595.0 * (1.0 + f / 700.0).log10()
}

fn mel_to_hz(m: f64) -> f64 {
    700.0 * (10f64.powf(m / 2595.0) - 1.0)
}

impl SpectralMaps {
    pub fn new(rate: f64) -> Self {
        let bins = FFT_SIZE / 2 + 1;
        let nyq = rate / 2.0;
        let to_bin = |hz: f64| ((hz / rate * FFT_SIZE as f64).round() as usize).min(bins - 1);
        let mut band_bins = [(0, 0); BANDS];
        let mut lo = 1; // skip DC
        for (b, slot) in band_bins.iter_mut().enumerate() {
            let hi = if b < BAND_EDGES_HZ.len() {
                to_bin(BAND_EDGES_HZ[b]).max(lo)
            } else {
                bins
            };
            *slot = (lo, hi);
            lo = hi;
        }
        // Triangular HTK mel filterbank, 30 Hz .. min(11 kHz, Nyquist).
        let (m_lo, m_hi) = (hz_to_mel(30.0), hz_to_mel(11_000.0f64.min(nyq * 0.98)));
        let points: Vec<f64> = (0..MEL_BANDS + 2)
            .map(|i| mel_to_hz(m_lo + (m_hi - m_lo) * i as f64 / (MEL_BANDS + 1) as f64))
            .collect();
        let mel = (0..MEL_BANDS)
            .map(|m| {
                let (f0, f1, f2) = (points[m], points[m + 1], points[m + 2]);
                (0..bins)
                    .filter_map(|k| {
                        let f = bin_hz(k, rate);
                        let w = if f > f0 && f <= f1 {
                            (f - f0) / (f1 - f0)
                        } else if f > f1 && f < f2 {
                            (f2 - f) / (f2 - f1)
                        } else {
                            0.0
                        };
                        (w > 0.0).then_some((k, w as f32))
                    })
                    .collect()
            })
            .collect();
        // Orthonormal DCT-II rows 1..=MFCC.
        let dct = (1..=MFCC)
            .map(|c| {
                let mut row = [0f32; MEL_BANDS];
                for (m, slot) in row.iter_mut().enumerate() {
                    *slot = ((2.0 / MEL_BANDS as f64).sqrt()
                        * (PI * c as f64 * (m as f64 + 0.5) / MEL_BANDS as f64).cos())
                        as f32;
                }
                row
            })
            .collect();
        // Chroma: bins 65 Hz .. 2.1 kHz, each split between its two nearest
        // pitch classes by a cosine-squared weight.
        let chroma = (0..bins)
            .filter_map(|k| {
                let f = bin_hz(k, rate);
                if !(65.0..=2100.0).contains(&f) {
                    return None;
                }
                let pitch = 69.0 + 12.0 * (f / 440.0).log2();
                let low = pitch.floor();
                let frac = pitch - low;
                let w_low = (frac * PI / 2.0).cos().powi(2) as f32;
                let pc_low = (low as i64).rem_euclid(12) as usize;
                Some((k, [w_low, 1.0 - w_low], [pc_low, (pc_low + 1) % 12]))
            })
            .collect();
        Self {
            rate,
            band_bins,
            mel,
            dct,
            chroma,
        }
    }

    /// Energy per band (sum of power).
    pub fn bands(&self, power: &[f32]) -> [f32; BANDS] {
        let mut out = [0f32; BANDS];
        for (b, &(lo, hi)) in self.band_bins.iter().enumerate() {
            out[b] = power[lo.min(power.len())..hi.min(power.len())].iter().sum();
        }
        out
    }

    /// MFCC c1..c13 of a power spectrum.
    pub fn mfcc(&self, power: &[f32]) -> [f32; MFCC] {
        let mut log_mel = [0f32; MEL_BANDS];
        for (m, filt) in self.mel.iter().enumerate() {
            let e: f32 = filt.iter().map(|&(k, w)| power[k] * w).sum();
            log_mel[m] = (e + 1e-10).ln();
        }
        let mut out = [0f32; MFCC];
        for (c, row) in self.dct.iter().enumerate() {
            out[c] = row.iter().zip(log_mel.iter()).map(|(a, b)| a * b).sum();
        }
        out
    }

    /// Chroma of a power spectrum (magnitude-weighted), summing to 1 (all
    /// zeros for silence).
    pub fn chroma(&self, power: &[f32]) -> [f32; 12] {
        let mut out = [0f32; 12];
        for &(k, w, pc) in &self.chroma {
            let mag = power[k].sqrt();
            out[pc[0]] += w[0] * mag;
            out[pc[1]] += w[1] * mag;
        }
        let sum: f32 = out.iter().sum();
        if sum > 1e-12 {
            for v in &mut out {
                *v /= sum;
            }
        }
        out
    }

    /// The strongest spectral peaks of a power spectrum between 40 Hz and
    /// 5 kHz: `(Hz, linear magnitude)`, strongest first, at most `PEAKS`,
    /// none weaker than 50 dB under the strongest.
    pub fn peaks(&self, power: &[f32]) -> Vec<(f32, f32)> {
        let lo = ((40.0 / self.rate) * FFT_SIZE as f64).ceil() as usize;
        let hi =
            (((5000.0 / self.rate) * FFT_SIZE as f64) as usize).min(power.len().saturating_sub(2));
        let mut found: Vec<(f32, f32)> = Vec::new();
        let mut strongest = 0f32;
        for k in lo.max(1)..=hi {
            let (a, b, c) = (power[k - 1], power[k], power[k + 1]);
            if b > a && b >= c && b > 0.0 {
                // Parabolic interpolation in dB.
                let (da, db, dc) = (
                    10.0 * (a + 1e-20).log10(),
                    10.0 * (b + 1e-20).log10(),
                    10.0 * (c + 1e-20).log10(),
                );
                let denom = da - 2.0 * db + dc;
                let shift = if denom.abs() > 1e-9 {
                    (0.5 * (da - dc) / denom).clamp(-0.5, 0.5)
                } else {
                    0.0
                };
                let peak_db = db - 0.25 * (da - dc) * shift;
                let hz = bin_hz(k, self.rate) as f32 + shift * (self.rate / FFT_SIZE as f64) as f32;
                let mag = 10f32.powf(peak_db / 20.0);
                strongest = strongest.max(mag);
                found.push((hz, mag));
            }
        }
        let floor = strongest * 10f32.powf(-50.0 / 20.0);
        found.retain(|&(_, m)| m >= floor);
        found.sort_by(|a, b| b.1.total_cmp(&a.1));
        found.truncate(PEAKS);
        found
    }
}

/// Log-compressed magnitude for spectral flux.
pub fn log_mag(power: &[f32], out: &mut Vec<f32>) {
    out.clear();
    out.extend(power.iter().map(|&p| (1.0 + 100.0 * p.sqrt()).ln()));
}

/// Half-wave rectified spectral flux between two log-magnitude frames.
pub fn flux(prev: &[f32], cur: &[f32]) -> f32 {
    prev.iter().zip(cur).map(|(a, b)| (b - a).max(0.0)).sum()
}

/// A direct-form-I biquad (f64 state).
#[derive(Debug, Clone, Copy, Default)]
pub struct Biquad {
    pub b: [f64; 3],
    pub a: [f64; 2],
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

impl Biquad {
    pub fn new(b: [f64; 3], a: [f64; 2]) -> Self {
        Self {
            b,
            a,
            ..Default::default()
        }
    }

    #[inline]
    pub fn process(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.b[1] * self.x1 + self.b[2] * self.x2
            - self.a[0] * self.y1
            - self.a[1] * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// ITU-R BS.1770 K-weighting (pre-filter shelf + RLB high-pass) at any rate,
/// designed from the standard's analog prototypes (as libebur128 does).
#[derive(Debug, Clone, Copy)]
pub struct KWeighting {
    shelf: Biquad,
    highpass: Biquad,
}

impl KWeighting {
    pub fn new(rate: f64) -> Self {
        let db = 3.999_843_853_973_347;
        let f0 = 1_681.974_450_955_533;
        let q = 0.707_175_236_955_419_6;
        let k = (PI * f0 / rate).tan();
        let vh = 10f64.powf(db / 20.0);
        let vb = vh.powf(0.499_666_774_154_541_6);
        let a0 = 1.0 + k / q + k * k;
        let shelf = Biquad::new(
            [
                (vh + vb * k / q + k * k) / a0,
                2.0 * (k * k - vh) / a0,
                (vh - vb * k / q + k * k) / a0,
            ],
            [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
        );
        let f0 = 38.135_470_876_024_44;
        let q = 0.500_327_037_323_877_3;
        let k = (PI * f0 / rate).tan();
        let a0 = 1.0 + k / q + k * k;
        let highpass = Biquad::new(
            [1.0, -2.0, 1.0],
            [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
        );
        Self { shelf, highpass }
    }

    #[inline]
    pub fn process(&mut self, x: f64) -> f64 {
        self.highpass.process(self.shelf.process(x))
    }
}

/// Loudness in LUFS-style dB from a K-weighted mean square (summed over
/// channels, BS.1770 weights 1.0 for L/R/C).
pub fn lufs(mean_square: f64) -> f64 {
    -0.691 + 10.0 * mean_square.max(1e-12).log10()
}

/// Power in dB (floored at −120).
pub fn db(power: f64) -> f64 {
    10.0 * power.max(1e-12).log10()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f64, rate: f64, secs: f64) -> Vec<f32> {
        (0..(rate * secs) as usize)
            .map(|i| (2.0 * PI * freq * i as f64 / rate).sin() as f32)
            .collect()
    }

    #[test]
    fn decimation_factors_land_near_22_or_24_khz() {
        assert_eq!(decimation_factor(44_100), 2);
        assert_eq!(decimation_factor(48_000), 2);
        assert_eq!(decimation_factor(88_200), 4);
        assert_eq!(decimation_factor(96_000), 4);
        assert_eq!(decimation_factor(176_400), 8);
        assert_eq!(decimation_factor(192_000), 8);
        assert_eq!(decimation_factor(32_000), 1);
        assert_eq!(decimation_factor(8_000), 1);
    }

    #[test]
    fn decimator_keeps_a_passband_tone_and_rejects_an_aliasing_one() {
        let rate = 96_000.0;
        for (freq, expect_kept) in [(1_000.0, true), (5_000.0, true), (20_000.0, false)] {
            let x = sine(freq, rate, 0.5);
            let mut d = Decimator::new(4);
            let mut y = Vec::new();
            for chunk in x.chunks(1000) {
                d.push(chunk, &mut y);
            }
            d.finish(&mut y);
            assert_eq!(y.len(), x.len().div_ceil(4));
            // RMS away from the edges.
            let mid = &y[2000..y.len() - 2000];
            let rms = (mid.iter().map(|v| (v * v) as f64).sum::<f64>() / mid.len() as f64).sqrt();
            if expect_kept {
                assert!(
                    (rms - std::f64::consts::FRAC_1_SQRT_2).abs() < 0.01,
                    "{freq} Hz rms {rms}"
                );
            } else {
                assert!(rms < 0.002, "{freq} Hz leaked rms {rms}");
            }
        }
    }

    #[test]
    fn decimator_has_no_delay() {
        // A click at input sample 4000 lands on output sample 1000 (factor 4).
        let mut x = vec![0f32; 8000];
        x[4000] = 1.0;
        let mut d = Decimator::new(4);
        let mut y = Vec::new();
        d.push(&x, &mut y);
        d.finish(&mut y);
        let peak = y
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
            .unwrap()
            .0;
        assert_eq!(peak, 1000);
    }

    #[test]
    fn k_weighting_matches_the_48k_coefficients_of_the_standard() {
        // BS.1770-4 table 1 (48 kHz): shelf b0 = 1.53512485958697, RLB a1 = −1.99004745483398.
        let k = KWeighting::new(48_000.0);
        assert!((k.shelf.b[0] - 1.535_124_859_586_97).abs() < 1e-9);
        assert!((k.highpass.a[0] + 1.990_047_454_833_98).abs() < 1e-9);
    }

    #[test]
    fn a_full_scale_1k_sine_reads_about_minus_3_lufs() {
        let rate = 48_000.0;
        let x = sine(997.0, rate, 2.0);
        let mut k = KWeighting::new(rate);
        let ms = x
            .iter()
            .skip(4800)
            .map(|&s| k.process(s as f64).powi(2))
            .sum::<f64>()
            / (x.len() - 4800) as f64;
        // One channel at 0 dBFS sine: −3.01 dB mean square, ~+0.7 K-gain at 1 kHz.
        let l = lufs(ms);
        assert!((l - (-3.01)).abs() < 0.3, "{l}");
    }

    #[test]
    fn chroma_of_an_a440_tone_peaks_on_a() {
        let rate = 22_050.0;
        let x = sine(440.0, rate, 0.5);
        let mut stft = Stft::new();
        let mut p = Vec::new();
        stft.power(&x, 20, &mut p);
        let maps = SpectralMaps::new(rate);
        let c = maps.chroma(&p);
        let best = c
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        assert_eq!(best, 9); // A
        let peaks = maps.peaks(&p);
        assert!((peaks[0].0 - 440.0).abs() < 2.0, "{:?}", peaks[0]);
    }
}
