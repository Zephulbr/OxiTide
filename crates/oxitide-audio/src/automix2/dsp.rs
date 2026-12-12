//! AutoMix2's mixer DSP (AM2-D8): automation lanes, a DJ-style 3-band
//! isolator, state-variable filters, a tempo-synced echo and a soft clipper.
//! All of it runs per deck on interleaved `f64` blocks; nothing allocates per
//! sample.

use serde::{Deserialize, Serialize};

use super::signal::Biquad;

/// A band at this gain is killed (and rendered as silence).
pub const KILL_DB: f64 = -60.0;
/// Isolator crossovers, Hz.
pub const LOW_MID_HZ: f64 = 200.0;
pub const MID_HIGH_HZ: f64 = 2500.0;
/// Filters at these cutoffs are transparent and skipped.
pub const HP_OFF_HZ: f64 = 12.0;
pub const LP_OFF_HZ: f64 = 21_000.0;

/// An automation lane: piecewise-linear breakpoints `(seconds, value)`,
/// sorted by time; held flat before the first and after the last.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Lane {
    pub points: Vec<(f64, f64)>,
}

impl Lane {
    pub fn constant(v: f64) -> Self {
        Self {
            points: vec![(0.0, v)],
        }
    }

    pub fn from(points: &[(f64, f64)]) -> Self {
        let mut points = points.to_vec();
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        Self { points }
    }

    pub fn at(&self, t: f64) -> f64 {
        let p = &self.points;
        match p.len() {
            0 => 0.0,
            1 => p[0].1,
            _ => {
                if t <= p[0].0 {
                    return p[0].1;
                }
                let i = p.partition_point(|q| q.0 <= t);
                if i >= p.len() {
                    return p[p.len() - 1].1;
                }
                let (t0, v0) = p[i - 1];
                let (t1, v1) = p[i];
                if t1 <= t0 {
                    v1
                } else {
                    v0 + (v1 - v0) * (t - t0) / (t1 - t0)
                }
            }
        }
    }

    /// Log-frequency interpolation (for cutoffs).
    pub fn at_hz(&self, t: f64) -> f64 {
        let p = &self.points;
        if p.len() < 2 {
            return p.first().map_or(0.0, |q| q.1);
        }
        if t <= p[0].0 {
            return p[0].1;
        }
        let i = p.partition_point(|q| q.0 <= t);
        if i >= p.len() {
            return p[p.len() - 1].1;
        }
        let (t0, v0) = p[i - 1];
        let (t1, v1) = p[i];
        if t1 <= t0 || v0 <= 0.0 || v1 <= 0.0 {
            return v1;
        }
        let f = (t - t0) / (t1 - t0);
        (v0.ln() + (v1.ln() - v0.ln()) * f).exp()
    }

    /// Where the lane first starts to move away from its opening value
    /// (`None` when it never does).
    pub fn first_change(&self) -> Option<f64> {
        let v0 = self.points.first()?.1;
        let i = self.points.iter().position(|p| (p.1 - v0).abs() > 1e-9)?;
        Some(self.points[i.saturating_sub(1)].0)
    }

    /// The last time the lane changes value.
    pub fn last_change(&self) -> f64 {
        self.points
            .windows(2)
            .filter(|w| (w[1].1 - w[0].1).abs() > 1e-9)
            .map(|w| w[1].0)
            .fold(self.points.first().map_or(0.0, |p| p.0), f64::max)
    }
}

/// dB to linear, with `KILL_DB` and below as silence.
pub fn gain(db: f64) -> f64 {
    if db <= KILL_DB {
        0.0
    } else {
        10f64.powf(db / 20.0)
    }
}

fn butterworth_lp(rate: f64, f: f64) -> Biquad {
    let w = std::f64::consts::PI * f / rate;
    let k = w.tan();
    let q = std::f64::consts::FRAC_1_SQRT_2;
    let norm = 1.0 / (1.0 + k / q + k * k);
    let b0 = k * k * norm;
    Biquad::new(
        [b0, 2.0 * b0, b0],
        [2.0 * (k * k - 1.0) * norm, (1.0 - k / q + k * k) * norm],
    )
}

fn butterworth_hp(rate: f64, f: f64) -> Biquad {
    let w = std::f64::consts::PI * f / rate;
    let k = w.tan();
    let q = std::f64::consts::FRAC_1_SQRT_2;
    let norm = 1.0 / (1.0 + k / q + k * k);
    Biquad::new(
        [norm, -2.0 * norm, norm],
        [2.0 * (k * k - 1.0) * norm, (1.0 - k / q + k * k) * norm],
    )
}

/// A Linkwitz–Riley 4th-order crossover (two Butterworth stages each side)
/// for one channel: low + high is an all-pass of the input.
#[derive(Debug, Clone)]
struct Lr4Split {
    lp: [Biquad; 2],
    hp: [Biquad; 2],
}

impl Lr4Split {
    fn new(rate: f64, f: f64) -> Self {
        let f = f.min(rate * 0.45);
        Self {
            lp: [butterworth_lp(rate, f), butterworth_lp(rate, f)],
            hp: [butterworth_hp(rate, f), butterworth_hp(rate, f)],
        }
    }

    #[inline]
    fn split(&mut self, x: f64) -> (f64, f64) {
        let lo1 = self.lp[0].process(x);
        let lo = self.lp[1].process(lo1);
        let hi1 = self.hp[0].process(x);
        let hi = self.hp[1].process(hi1);
        (lo, hi)
    }
}

/// DJ-style 3-band isolator for one channel: low / mid / high with the low
/// band passed through the upper crossover's all-pass, so the three bands at
/// unity sum to a flat all-pass of the input.
#[derive(Debug, Clone)]
pub struct Isolator {
    low_split: Lr4Split,
    high_split: Lr4Split,
    /// The upper crossover again, as the low band's phase match.
    low_phase: Lr4Split,
}

impl Isolator {
    pub fn new(rate: f64) -> Self {
        Self {
            low_split: Lr4Split::new(rate, LOW_MID_HZ),
            high_split: Lr4Split::new(rate, MID_HIGH_HZ),
            low_phase: Lr4Split::new(rate, MID_HIGH_HZ),
        }
    }

    /// One sample through the bands, each scaled (linear gains).
    #[inline]
    pub fn process(&mut self, x: f64, g_low: f64, g_mid: f64, g_high: f64) -> f64 {
        let (low, rest) = self.low_split.split(x);
        let (mid, high) = self.high_split.split(rest);
        let (a, b) = self.low_phase.split(low);
        (a + b) * g_low + mid * g_mid + high * g_high
    }
}

/// Topology-preserving state-variable filter (Simper), stable under fast
/// cutoff changes; 12 dB/octave.
#[derive(Debug, Clone, Default)]
pub struct Svf {
    ic1: f64,
    ic2: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SvfMode {
    Low,
    High,
}

impl Svf {
    #[inline]
    pub fn process(&mut self, x: f64, rate: f64, cutoff: f64, q: f64, mode: SvfMode) -> f64 {
        let fc = cutoff.clamp(5.0, rate * 0.49);
        let g = (std::f64::consts::PI * fc / rate).tan();
        let k = 1.0 / q.max(0.1);
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        match mode {
            SvfMode::Low => v2,
            SvfMode::High => x - k * v1 - v2,
        }
    }
}

/// A tempo-synced feedback echo for one channel, with a one-pole high-pass in
/// the loop (each repeat thinner, as a DJ echo-out).
#[derive(Debug, Clone)]
pub struct Echo {
    line: Vec<f64>,
    pos: usize,
    hp_state: f64,
    hp_prev_in: f64,
}

impl Echo {
    pub fn new(delay_samples: usize) -> Self {
        Self {
            line: vec![0.0; delay_samples.max(1)],
            pos: 0,
            hp_state: 0.0,
            hp_prev_in: 0.0,
        }
    }

    /// Feed `x · send`; returns the wet signal.
    #[inline]
    pub fn process(&mut self, x: f64, send: f64, feedback: f64, hp_hz: f64, rate: f64) -> f64 {
        let wet = self.line[self.pos];
        // One-pole high-pass on the repeat.
        let rc = 1.0 / (2.0 * std::f64::consts::PI * hp_hz.max(1.0));
        let dt = 1.0 / rate;
        let alpha = rc / (rc + dt);
        let hp = alpha * (self.hp_state + wet - self.hp_prev_in);
        self.hp_prev_in = wet;
        self.hp_state = hp;
        self.line[self.pos] = x * send + hp * feedback.clamp(0.0, 0.95);
        self.pos = (self.pos + 1) % self.line.len();
        wet
    }
}

/// Zero-latency soft clip, identity up to `KNEE`: used on the sum only while
/// both decks sound, so a valid signal on its own is never touched.
pub const KNEE: f64 = 0.95;

#[inline]
pub fn soft_clip(x: f64) -> f64 {
    let a = x.abs();
    if a <= KNEE {
        x
    } else {
        let room = 1.0 - KNEE;
        x.signum() * (KNEE + room * ((a - KNEE) / room).tanh())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    #[test]
    fn lanes_interpolate_and_hold() {
        let l = Lane::from(&[(1.0, 0.0), (3.0, -20.0)]);
        assert_eq!(l.at(0.0), 0.0);
        assert!((l.at(2.0) + 10.0).abs() < 1e-12);
        assert_eq!(l.at(9.0), -20.0);
        let hz = Lane::from(&[(0.0, 100.0), (1.0, 10_000.0)]);
        assert!((hz.at_hz(0.5) - 1000.0).abs() < 1e-6);
        assert_eq!(l.last_change(), 3.0);
    }

    fn rms(v: &[f64]) -> f64 {
        (v.iter().map(|x| x * x).sum::<f64>() / v.len() as f64).sqrt()
    }

    #[test]
    fn the_isolator_at_unity_keeps_the_level_of_every_frequency() {
        let rate = 44_100.0;
        for f in [50.0, 200.0, 800.0, 2500.0, 8000.0] {
            let mut iso = Isolator::new(rate);
            let x: Vec<f64> = (0..44_100)
                .map(|i| (2.0 * PI * f * i as f64 / rate).sin())
                .collect();
            let y: Vec<f64> = x.iter().map(|&s| iso.process(s, 1.0, 1.0, 1.0)).collect();
            let r = rms(&y[22_050..]) / rms(&x[22_050..]);
            assert!((r - 1.0).abs() < 0.01, "{f} Hz: {r}");
        }
    }

    #[test]
    fn killing_the_low_band_removes_bass_but_keeps_mids() {
        let rate = 44_100.0;
        let mut iso = Isolator::new(rate);
        let bass: Vec<f64> = (0..44_100)
            .map(|i| (2.0 * PI * 50.0 * i as f64 / rate).sin())
            .collect();
        let y: Vec<f64> = bass
            .iter()
            .map(|&s| iso.process(s, 0.0, 1.0, 1.0))
            .collect();
        assert!(rms(&y[22_050..]) < 0.03, "{}", rms(&y[22_050..]));
        let mut iso = Isolator::new(rate);
        let mid: Vec<f64> = (0..44_100)
            .map(|i| (2.0 * PI * 1000.0 * i as f64 / rate).sin())
            .collect();
        let y: Vec<f64> = mid.iter().map(|&s| iso.process(s, 0.0, 1.0, 1.0)).collect();
        assert!((rms(&y[22_050..]) / rms(&mid[22_050..]) - 1.0).abs() < 0.05);
    }

    #[test]
    fn a_low_pass_svf_attenuates_above_its_cutoff() {
        let rate = 44_100.0;
        let mut f = Svf::default();
        let x: Vec<f64> = (0..44_100)
            .map(|i| (2.0 * PI * 5000.0 * i as f64 / rate).sin())
            .collect();
        let y: Vec<f64> = x
            .iter()
            .map(|&s| f.process(s, rate, 500.0, 0.707, SvfMode::Low))
            .collect();
        // Two octaves+ above the cutoff at 12 dB/oct: under −35 dB.
        assert!(rms(&y[22_050..]) < 0.02, "{}", rms(&y[22_050..]));
    }

    #[test]
    fn the_echo_repeats_a_click_after_its_delay_and_decays() {
        let rate = 44_100.0;
        let mut e = Echo::new(1000);
        let mut out = Vec::new();
        for i in 0..5000 {
            let x = if i == 0 { 1.0 } else { 0.0 };
            out.push(e.process(x, 1.0, 0.5, 20.0, rate));
        }
        assert!(out[1000].abs() > 0.9);
        assert!(
            out[2000].abs() > 0.4 && out[2000].abs() < 0.55,
            "{}",
            out[2000]
        );
        assert!(out[500].abs() < 1e-9);
    }

    #[test]
    fn soft_clip_is_identity_below_the_knee_and_bounded_above() {
        assert_eq!(soft_clip(0.5), 0.5);
        assert_eq!(soft_clip(-0.94), -0.94);
        assert!(soft_clip(3.0) <= 1.0 && soft_clip(3.0) > 0.99);
        assert!(soft_clip(0.97) > 0.95 && soft_clip(0.97) < 0.97);
    }
}
