//! Retiming the outgoing deck (AM2-D7): a phase vocoder driven by a time map.
//!
//! The map gives, for every output instant, the input instant to play, so the
//! outgoing track can glide toward the incoming tempo and then follow the
//! incoming track beat by beat (its beats warped onto the other's, drift and
//! all). Identity phase locking around spectral peaks (Laroche & Dolson)
//! keeps tones clean, a phase reset at transients keeps attacks sharp, and the
//! stereo image is kept by giving every channel the reference channel's phase
//! advance plus its own analysis phase offset. An identity map is a plain
//! copy, bit for bit; a constant ratio of 1 through the vocoder reconstructs
//! the input. Roberts & Paliwal (JASA 2021) rate the identity-phase-locking
//! vocoder best overall on music.

use std::f64::consts::PI;
use std::sync::Arc;

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};
use serde::{Deserialize, Serialize};

/// A monotone, piecewise-linear map from output seconds to input seconds.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TimeMap {
    /// `(output s, input s)`, both increasing.
    pub points: Vec<(f64, f64)>,
}

impl TimeMap {
    /// Input = output + `offset` (no retiming).
    pub fn shift(offset: f64) -> Self {
        Self {
            points: vec![(0.0, offset), (1.0, 1.0 + offset)],
        }
    }

    /// Input position at output time `t` (extrapolated linearly at the ends).
    pub fn at(&self, t: f64) -> f64 {
        let p = &self.points;
        match p.len() {
            0 => t,
            1 => p[0].1 + (t - p[0].0),
            _ => {
                let i = p.partition_point(|q| q.0 <= t).clamp(1, p.len() - 1);
                let (t0, x0) = p[i - 1];
                let (t1, x1) = p[i];
                if t1 <= t0 {
                    return x1;
                }
                x0 + (x1 - x0) * (t - t0) / (t1 - t0)
            }
        }
    }

    /// Local rate (input seconds per output second) at `t`.
    pub fn rate_at(&self, t: f64) -> f64 {
        let p = &self.points;
        if p.len() < 2 {
            return 1.0;
        }
        let i = p.partition_point(|q| q.0 <= t).clamp(1, p.len() - 1);
        let (t0, x0) = p[i - 1];
        let (t1, x1) = p[i];
        if t1 <= t0 {
            1.0
        } else {
            (x1 - x0) / (t1 - t0)
        }
    }

    /// Every segment runs at rate 1 (within 1e-9).
    pub fn is_unit_rate(&self) -> bool {
        self.first_retimed().is_none()
    }

    /// Output time where the first segment off rate 1 starts, if any.
    pub fn first_retimed(&self) -> Option<f64> {
        self.points
            .windows(2)
            .find(|w| {
                ((w[1].1 - w[0].1) - (w[1].0 - w[0].0)).abs() >= 1e-9 * (w[1].0 - w[0].0).max(1.0)
            })
            .map(|w| w[0].0)
    }

    /// Ishizaki-style discomfort of the retiming, integrated over output
    /// time: 0.765·(r − 1) when faster, (1/r − 1) when slower (ISMIR 2009).
    pub fn discomfort_s(&self) -> f64 {
        self.points
            .windows(2)
            .map(|w| {
                let dt = w[1].0 - w[0].0;
                if dt <= 0.0 {
                    return 0.0;
                }
                let r = (w[1].1 - w[0].1) / dt;
                let d = if r >= 1.0 {
                    0.765 * (r - 1.0)
                } else {
                    1.0 / r.max(1e-3) - 1.0
                };
                d * dt
            })
            .sum()
    }
}

/// FFT size for a sample rate (~85–93 ms windows).
fn fft_size(rate: u32) -> usize {
    if rate <= 50_000 {
        4096
    } else if rate <= 100_000 {
        8192
    } else {
        16384
    }
}

fn princarg(x: f64) -> f64 {
    let y = (x + PI).rem_euclid(2.0 * PI) - PI;
    if y <= -PI {
        y + 2.0 * PI
    } else {
        y
    }
}

/// Render `out_frames` frames of `input` (interleaved, normalized, input
/// frame 0 at `input_start_s` on the input track's timeline) following `map`,
/// output frame 0 at `out_start_s` on the output timeline. Input positions
/// outside the window read as silence.
pub fn stretch(
    input: &[f32],
    channels: usize,
    rate: u32,
    input_start_s: f64,
    map: &TimeMap,
    out_start_s: f64,
    out_frames: usize,
) -> Vec<f32> {
    let ch = channels.max(1);
    let in_frames = input.len() / ch;
    let copy = |offset_s: f64, frames: usize| -> Vec<f32> {
        let offset = ((offset_s - input_start_s) * rate as f64).round() as isize;
        let mut out = vec![0f32; frames * ch];
        for f in 0..frames {
            let src = f as isize + offset;
            if src >= 0 && (src as usize) < in_frames {
                let s = src as usize * ch;
                out[f * ch..f * ch + ch].copy_from_slice(&input[s..s + ch]);
            }
        }
        out
    };
    let Some(retimed_from) = map.first_retimed() else {
        // A plain copy, bit for bit.
        return copy(map.at(out_start_s), out_frames);
    };
    // Up to the first retimed segment the audio is copied bit for bit; the
    // vocoder takes over from there through a short crossfade (its output at
    // rate ≈ 1 matches the input, so the seam is inaudible).
    let copied = ((retimed_from - out_start_s) * rate as f64)
        .floor()
        .max(0.0) as usize;
    if copied >= out_frames {
        return copy(map.at(out_start_s), out_frames);
    }
    let mut out = Vocoder::new(rate, ch).run(input, input_start_s, map, out_start_s, out_frames);
    if copied > 0 {
        let xf = (CROSSFADE_S * rate as f64) as usize;
        let plain = copy(map.at(out_start_s), (copied + xf).min(out_frames));
        let plain_frames = plain.len() / ch;
        for f in 0..plain_frames {
            let w = if f < copied {
                1.0
            } else {
                1.0 - (f - copied) as f32 / xf.max(1) as f32
            };
            for c in 0..ch {
                let i = f * ch + c;
                out[i] = plain[i] * w + out[i] * (1.0 - w);
            }
        }
    }
    out
}

/// The seam from the copied prefix into the vocoder.
const CROSSFADE_S: f64 = 0.012;

struct Vocoder {
    rate: f64,
    ch: usize,
    n: usize,
    hop: usize,
    window: Vec<f64>,
    fwd: Arc<dyn Fft<f64>>,
    inv: Arc<dyn Fft<f64>>,
}

impl Vocoder {
    fn new(rate: u32, ch: usize) -> Self {
        let n = fft_size(rate);
        let mut planner = FftPlanner::new();
        Self {
            rate: rate as f64,
            ch,
            n,
            hop: n / 4,
            window: (0..n)
                .map(|i| 0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos())
                .collect(),
            fwd: planner.plan_fft_forward(n),
            inv: planner.plan_fft_inverse(n),
        }
    }

    fn run(
        &self,
        input: &[f32],
        input_start_s: f64,
        map: &TimeMap,
        out_start_s: f64,
        out_frames: usize,
    ) -> Vec<f32> {
        let (n, hop, ch) = (self.n, self.hop, self.ch);
        let bins = n / 2 + 1;
        let in_frames = input.len() / ch;
        let half = n / 2;
        // Synthesis frame m is centred on output sample m·hop.
        let frames = out_frames / hop + 3;
        let mut out = vec![0f64; (frames * hop + n) * ch];
        let mut spec: Vec<Vec<Complex<f64>>> = vec![vec![Complex::default(); n]; ch];
        let mut scratch = vec![
            Complex::default();
            self.fwd
                .get_inplace_scratch_len()
                .max(self.inv.get_inplace_scratch_len())
        ];
        let mut prev_phase = vec![0f64; bins];
        let mut synth_phase = vec![0f64; bins];
        let mut prev_centre: Option<isize> = None;
        let mut prev_logmag: Vec<f64> = vec![0.0; bins];
        let mut flux_hist: Vec<f64> = Vec::new();
        let mut mag = vec![0f64; bins];
        let mut phase = vec![0f64; bins];
        let mut peak_of = vec![0usize; bins];
        for m in 0..frames {
            let t_out = out_start_s + (m * hop) as f64 / self.rate;
            let centre = ((map.at(t_out) - input_start_s) * self.rate).round() as isize;
            // Analysis: every channel.
            for (c, buf) in spec.iter_mut().enumerate() {
                for (k, slot) in buf.iter_mut().enumerate() {
                    let i = centre - half as isize + k as isize;
                    let s = if i >= 0 && (i as usize) < in_frames {
                        input[i as usize * ch + c] as f64
                    } else {
                        0.0
                    };
                    *slot = Complex::new(s * self.window[k], 0.0);
                }
                self.fwd.process_with_scratch(buf, &mut scratch);
            }
            // Reference: the mid channel (the mean of the channel spectra).
            for k in 0..bins {
                let mid: Complex<f64> = spec.iter().map(|s| s[k]).sum::<Complex<f64>>() / ch as f64;
                mag[k] = mid.norm();
                phase[k] = mid.arg();
            }
            // Transient: a jump in log-spectral flux resets the phases.
            let mut flux = 0.0;
            for k in 0..bins {
                let lm = (1e-9 + mag[k]).ln();
                flux += (lm - prev_logmag[k]).max(0.0);
                prev_logmag[k] = lm;
            }
            let median = {
                let mut h = flux_hist.clone();
                h.sort_by(|a, b| a.total_cmp(b));
                h.get(h.len() / 2).copied().unwrap_or(f64::INFINITY)
            };
            flux_hist.push(flux);
            if flux_hist.len() > 16 {
                flux_hist.remove(0);
            }
            let transient = prev_centre.is_some() && flux > 2.5 * median && median.is_finite();
            let ha = prev_centre.map(|p| (centre - p) as f64);
            match ha {
                Some(ha) if !transient && ha > 0.0 => {
                    // Peaks and their regions (identity phase locking).
                    let max = mag.iter().cloned().fold(0.0, f64::max);
                    let floor = max * 1e-5;
                    let mut peaks = Vec::new();
                    for k in 1..bins - 1 {
                        if mag[k] > floor && mag[k] >= mag[k - 1] && mag[k] > mag[k + 1] {
                            peaks.push(k);
                        }
                    }
                    if peaks.is_empty() {
                        peaks.push(0);
                    }
                    // Region boundaries: halfway between peaks.
                    let mut pi = 0;
                    for (k, slot) in peak_of.iter_mut().enumerate() {
                        while pi + 1 < peaks.len() && k >= (peaks[pi] + peaks[pi + 1]).div_ceil(2) {
                            pi += 1;
                        }
                        *slot = peaks[pi];
                    }
                    let mut peak_synth = vec![0f64; 0];
                    peak_synth.reserve(peaks.len());
                    for &p in &peaks {
                        let omega = 2.0 * PI * p as f64 / n as f64;
                        let delta = princarg(phase[p] - prev_phase[p] - omega * ha);
                        let inst = omega + delta / ha;
                        peak_synth.push(synth_phase[p] + inst * hop as f64);
                    }
                    let mut new_phase = vec![0f64; bins];
                    let mut pi = 0;
                    for k in 0..bins {
                        let p = peak_of[k];
                        while peaks[pi] != p {
                            pi += 1;
                        }
                        new_phase[k] = peak_synth[pi] + (phase[k] - phase[p]);
                    }
                    synth_phase = new_phase;
                }
                _ => {
                    // First frame, a stall, or a transient: take the analysis
                    // phases as they are.
                    synth_phase.copy_from_slice(&phase);
                }
            }
            prev_phase.copy_from_slice(&phase);
            prev_centre = Some(centre);
            // Synthesis per channel: the reference advance plus the channel's
            // own offset from the reference.
            let base = m * hop; // output index of the frame start (centre − half + half)
            for (c, buf) in spec.iter_mut().enumerate() {
                for k in 0..bins {
                    let own = buf[k].arg() - phase[k];
                    let v = Complex::from_polar(buf[k].norm(), synth_phase[k] + own);
                    buf[k] = v;
                    if k > 0 && k < n - k {
                        buf[n - k] = v.conj();
                    }
                }
                buf[0].im = 0.0;
                buf[n / 2].im = 0.0;
                self.inv.process_with_scratch(buf, &mut scratch);
                for (k, (v, w)) in buf.iter().zip(&self.window).enumerate() {
                    out[(base + k) * ch + c] += v.re * w / n as f64;
                }
            }
        }
        // Hann analysis × Hann synthesis at hop n/4 sums to 1.5.
        let norm = 1.0 / 1.5;
        // Output sample s sits at `out` index s + half (frames start half early).
        (0..out_frames * ch)
            .map(|i| (out[i + half * ch] * norm) as f32)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 44_100;

    fn sine(freq: f64, secs: f64) -> Vec<f32> {
        (0..(RATE as f64 * secs) as usize)
            .flat_map(|i| {
                let s = (0.5 * (2.0 * PI * freq * i as f64 / RATE as f64).sin()) as f32;
                [s, s]
            })
            .collect()
    }

    /// Frequency from zero crossings of channel 0 over a slice.
    fn freq(x: &[f32], from: usize, to: usize) -> f64 {
        let mono: Vec<f32> = x.chunks(2).map(|f| f[0]).collect();
        let s = &mono[from..to];
        let crossings = s.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        crossings as f64 * RATE as f64 / s.len() as f64
    }

    #[test]
    fn a_unit_rate_map_copies_bit_for_bit() {
        let x = sine(440.0, 2.0);
        let y = stretch(&x, 2, RATE, 0.0, &TimeMap::shift(0.5), 0.0, 22_050);
        assert_eq!(&y[..], &x[22_050 * 2..44_100 * 2]);
    }

    #[test]
    fn a_ratio_of_one_through_the_vocoder_reconstructs_the_input() {
        let x = sine(440.0, 3.0);
        // Rate 1 but through the vocoder (a kink at 1.5 s keeps it off the
        // copy path: same slope on both sides, different offsets).
        let map = TimeMap {
            points: vec![
                (0.0, 0.0),
                (1.0, 1.0),
                (1.0 + 1e-6, 1.0 + 2e-6),
                (3.0, 3.0 + 1e-6),
            ],
        };
        assert!(!map.is_unit_rate());
        let y = stretch(&x, 2, RATE, 0.0, &map, 0.0, 3 * RATE as usize);
        let (a, b) = (RATE as usize / 4, RATE as usize * 3 / 4);
        let err: f64 = (a..b)
            .map(|i| ((y[2 * i] - x[2 * i]) as f64).powi(2))
            .sum::<f64>()
            / (b - a) as f64;
        let sig: f64 = (a..b).map(|i| (x[2 * i] as f64).powi(2)).sum::<f64>() / (b - a) as f64;
        let snr = 10.0 * (sig / err.max(1e-20)).log10();
        assert!(snr > 40.0, "snr {snr} dB");
    }

    #[test]
    fn stretching_keeps_the_pitch() {
        let x = sine(440.0, 6.0);
        for r in [0.94, 1.06] {
            // Input advances r seconds per output second.
            let map = TimeMap {
                points: vec![(0.0, 0.0), (5.0, 5.0 * r)],
            };
            let y = stretch(&x, 2, RATE, 0.0, &map, 0.0, 4 * RATE as usize);
            let f = freq(&y, RATE as usize, 3 * RATE as usize);
            assert!((f - 440.0).abs() < 2.0, "ratio {r}: {f} Hz");
        }
    }

    #[test]
    fn stretched_clicks_land_on_the_new_grid() {
        // Clicks every 0.5 s; play at rate 0.95 (slower): every 0.5263 s.
        let n = RATE as usize * 8;
        let mut x = vec![0f32; n * 2];
        let mut t = 0.25;
        while t < 8.0 {
            let i = (t * RATE as f64) as usize;
            for k in 0..40usize {
                let v = 0.8 * (-(k as f32) / 8.0).exp();
                if i + k < n {
                    x[(i + k) * 2] = v;
                    x[(i + k) * 2 + 1] = v;
                }
            }
            t += 0.5;
        }
        let r = 0.95;
        let map = TimeMap {
            points: vec![(0.0, 0.0), (8.0, 8.0 * r)],
        };
        let y = stretch(&x, 2, RATE, 0.0, &map, 0.0, 7 * RATE as usize);
        // Expected click k at output (0.25 + 0.5k) / r.
        for k in 2..10 {
            let expect = (0.25 + 0.5 * k as f64) / r;
            let lo = ((expect - 0.03) * RATE as f64) as usize;
            let hi = ((expect + 0.03) * RATE as f64) as usize;
            let (peak, _) = (lo..hi)
                .map(|i| (i, y[2 * i].abs()))
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap();
            let err = (peak as f64 / RATE as f64 - expect).abs();
            assert!(err < 0.004, "click {k}: {:.1} ms off", err * 1000.0);
        }
    }

    #[test]
    fn discomfort_is_zero_at_rate_one_and_asymmetric() {
        assert_eq!(TimeMap::shift(3.0).discomfort_s(), 0.0);
        let faster = TimeMap {
            points: vec![(0.0, 0.0), (10.0, 10.5)],
        };
        let slower = TimeMap {
            points: vec![(0.0, 0.0), (10.0, 9.5)],
        };
        assert!(slower.discomfort_s() > faster.discomfort_s());
    }
}
