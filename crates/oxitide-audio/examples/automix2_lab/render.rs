//! Rendering transitions for the lab: each deck as heard plus the mix, on one
//! timeline, so the scorecard can measure what each side contributed.

use oxitide_audio::automix::{self, Clip};
use oxitide_audio::automix2::plan::{candidates, Intensity, PlanInput, Recipe};
use oxitide_audio::automix2::render::{render_script, DeckAudio};
use oxitide_audio::automix2::structure::{analyse, Structure};
use oxitide_audio::automix2::TrackMap;
use oxitide_audio::decode::PcmBuffer;
use oxitide_audio::dsp::{CrossfadeSettings, GainRide, Tail, TransitionStyle};

use crate::audio::Window;

/// A rendered transition with context on either side.
#[derive(Debug, Clone)]
pub struct Render {
    pub system: String,
    pub rate: u32,
    pub channels: usize,
    pub out_deck: Vec<f32>,
    pub in_deck: Vec<f32>,
    pub mix: Vec<f32>,
    /// Overlap start and end on the render's timeline, seconds.
    pub overlap: (f64, f64),
    /// Body seconds dropped (outgoing after its exit, incoming before entry).
    pub cut_s: f64,
    /// Ishizaki discomfort of the outgoing track's retiming, seconds.
    pub stretch_cost: f64,
    /// Where the outgoing track's exit and the incoming's entry are on their
    /// own timelines (seconds), for reports.
    pub out_exit_s: f64,
    pub in_entry_s: f64,
    pub note: String,
}

impl Render {
    pub fn frames(&self) -> usize {
        self.mix.len() / self.channels.max(1)
    }
}

/// Convert interleaved `f64` audio to another rate / channel count with the
/// engine's own tail converter (rubato FFT), so rate changes sound as they do
/// in the app.
fn convert(samples: Vec<f64>, from: (u32, usize), to: (u32, usize)) -> Vec<f64> {
    if from == to {
        return samples;
    }
    Tail::from_normalized(samples, from.1, false)
        .converted(from.0, to.0, to.1)
        .remaining()
        .to_vec()
}

fn push(out: &mut Vec<f32>, buf: &PcmBuffer) {
    match buf {
        PcmBuffer::F32(v) => out.extend_from_slice(v),
        PcmBuffer::I32(v) => out.extend(v.iter().map(|&s| s as f32 / 2_147_483_648.0)),
    }
}

fn to_f32(v: &[f64]) -> Vec<f32> {
    v.iter().map(|&s| s as f32).collect()
}

/// No transition: the outgoing track plays to its end (its trailing silence
/// included), then the incoming one from its start, as with crossfade off.
pub fn render_cut(a: &Window, b: &Window, ctx_s: f64) -> Render {
    let (rate, ch) = (b.rate, b.channels);
    let from = a.frames().saturating_sub((ctx_s * a.rate as f64) as usize);
    let before = convert(
        a.slice_f64(from, a.frames()),
        (a.rate, a.channels),
        (rate, ch),
    );
    let after = b.slice_f64(0, (ctx_s * rate as f64) as usize);
    let n_before = before.len();
    let mut out_deck = to_f32(&before);
    out_deck.resize(n_before + after.len(), 0.0);
    let mut in_deck = vec![0.0f32; n_before];
    in_deck.extend(after.iter().map(|&s| s as f32));
    let mix: Vec<f32> = out_deck.iter().zip(&in_deck).map(|(x, y)| x + y).collect();
    let junction = (n_before / ch) as f64 / rate as f64;
    Render {
        system: "cut".into(),
        rate,
        channels: ch,
        out_deck,
        in_deck,
        mix,
        overlap: (junction - 0.25, junction + 0.25),
        cut_s: 0.0,
        stretch_cost: 0.0,
        out_exit_s: a.total_s,
        in_entry_s: 0.0,
        note: "no crossfade".into(),
    }
}

/// The settings each AutoMix baseline uses.
pub fn v1_settings(system: &str) -> Option<CrossfadeSettings> {
    let base = CrossfadeSettings {
        duration_ms: 6000,
        skip_same_album: false,
        trim_silence: false,
        resample: true,
        beat_match: false,
        style: TransitionStyle::Classic,
        ..CrossfadeSettings::default()
    };
    Some(match system {
        // Track 7's plain equal-power crossfade, 6 s.
        "v1-classic" => base,
        // AutoMix Auto with every option on.
        "v1-auto" => CrossfadeSettings {
            trim_silence: true,
            beat_match: true,
            style: TransitionStyle::Auto,
            ..base
        },
        // The owner's current settings (config.toml, 2026-12-12).
        "v1-owner" => CrossfadeSettings {
            duration_ms: 5000,
            beat_match: true,
            style: TransitionStyle::Blend,
            ..base
        },
        _ => return None,
    })
}

/// AutoMix (v1) as the engine would play it: the tail held back
/// (crossfade + AutoMix's extra hold), the incoming opening pre-read when
/// AutoMix is active, planned by `automix::plan_from_measures`, mixed by the
/// engine's `Tail`. Three tails advance in lockstep (the real one, one with
/// silent incoming audio, one silent itself), which gives each deck exactly
/// as v1 renders it (the mix keeps v1's per-sample clamp).
pub fn render_v1(a: &Window, b: &Window, system: &str, ctx_s: f64) -> Option<Render> {
    let settings = v1_settings(system)?;
    let (ch_a, rate, ch) = (a.channels, b.rate, b.channels);
    let tail_frames = ((settings.duration_ms + automix::extra_hold_ms(&settings)) as u64
        * a.rate as u64
        / 1000) as usize;
    let tail_frames = tail_frames.min(a.frames());
    let tail_from = a.frames() - tail_frames;
    let tail = a.slice_f64(tail_from, a.frames());
    let head_s = automix::head_seconds(&settings);
    let head = (head_s > 0.0).then(|| b.slice_f64(0, (head_s * b.rate as f64) as usize));
    let tail_clip = Clip {
        samples: &tail,
        channels: ch_a,
        rate: a.rate,
    };
    let head_clip = head.as_ref().map(|h| Clip {
        samples: h,
        channels: ch,
        rate: b.rate,
    });
    let plan = automix::plan_from_measures(None, None, &tail_clip, head_clip.as_ref(), &settings);

    let preroll = plan.preroll_frames.min(tail_frames);
    let mix_end = (preroll + plan.mix_frames).min(tail_frames);
    let exit_a = tail_from + preroll;
    let ctx_a = ((ctx_s * a.rate as f64) as usize).min(exit_a);
    let before = convert(
        a.slice_f64(exit_a - ctx_a, exit_a),
        (a.rate, ch_a),
        (rate, ch),
    );
    let overlap = convert(
        a.slice_f64(exit_a, tail_from + mix_end),
        (a.rate, ch_a),
        (rate, ch),
    );
    let make = |samples: Vec<f64>| {
        let mut t = Tail::from_normalized(samples, ch, false);
        t.set_shape(plan.shape, rate);
        t
    };
    let mut t_mix = make(overlap.clone());
    let mut t_out = make(overlap.clone());
    let mut t_in = make(vec![0.0; overlap.len()]);
    let overlap_frames = t_mix.frames();

    let mut mix = to_f32(&before);
    let mut out_deck = mix.clone();
    let mut in_deck = vec![0.0f32; mix.len()];
    let before_frames = before.len() / ch;
    let stop = before_frames + overlap_frames + (ctx_s * rate as f64) as usize;
    let mut pos = plan.incoming_skip_frames.min(b.frames());
    let entry_frame = pos;
    let mut ride = GainRide::new(plan.ride_db, plan.ride_frames, ch);
    while pos < b.frames() && mix.len() / ch < stop {
        let next = (pos + 4096).min(b.frames());
        let mut chunk = PcmBuffer::F32(b.samples[pos * ch..next * ch].to_vec());
        if let Some(r) = ride.as_mut() {
            chunk = r.apply(chunk);
        }
        let zeros = PcmBuffer::F32(vec![0.0; (next - pos) * ch]);
        push(&mut mix, &t_mix.mix_into(chunk.clone()));
        push(&mut in_deck, &t_in.mix_into(chunk));
        push(&mut out_deck, &t_out.mix_into(zeros));
        pos = next;
    }
    if !t_mix.is_done() {
        // The incoming window ran out mid-overlap: the tail fades on its own.
        let rest = t_mix.fade_out_remaining();
        push(&mut mix, &rest);
        push(&mut out_deck, &t_out.fade_out_remaining());
        in_deck.resize(mix.len(), 0.0);
    }
    let n = mix.len().min(out_deck.len()).min(in_deck.len());
    mix.truncate(n);
    out_deck.truncate(n);
    in_deck.truncate(n);

    let r = &plan.report;
    let note = format!(
        "{:?}/{:?}{}{}",
        r.style,
        r.kind,
        r.auto_reason
            .as_ref()
            .map(|s| format!(" auto: {s}"))
            .unwrap_or_default(),
        r.note
            .as_ref()
            .map(|s| format!(" note: {s}"))
            .unwrap_or_default()
    );
    let t0 = before_frames as f64 / rate as f64;
    Some(Render {
        system: system.to_string(),
        rate,
        channels: ch,
        out_deck,
        in_deck,
        mix,
        overlap: (t0, t0 + overlap_frames as f64 / rate as f64),
        cut_s: (r.cut_out_ms + r.cut_in_ms) as f64 / 1000.0,
        stretch_cost: 0.0,
        out_exit_s: a.start_s + exit_a as f64 / a.rate as f64,
        in_entry_s: entry_frame as f64 / b.rate as f64,
        note,
    })
}

pub fn intensity_of(system: &str) -> Option<Intensity> {
    match system {
        "am2-subtle" => Some(Intensity::Subtle),
        "am2-balanced" => Some(Intensity::Balanced),
        "am2-bold" => Some(Intensity::Bold),
        _ => None,
    }
}

/// AutoMix2: plan from the two maps, render the best `verify` candidates and
/// keep the one the scorecard likes best (the verify step). `score` measures
/// a render; `recent` carries the variety memory between pairs.
#[allow(clippy::too_many_arguments)]
pub fn render_am2(
    a: &Window,
    b: &Window,
    map_a: &TrackMap,
    map_b: &TrackMap,
    system: &str,
    ctx_s: f64,
    verify: usize,
    recent: &[Recipe],
    only: Option<&str>,
    score: &dyn Fn(&Render, &TrackMap, &Structure) -> f64,
) -> Option<(Render, Recipe)> {
    let intensity = intensity_of(system)?;
    let (sa, sb) = (analyse(map_a), analyse(map_b));
    let inp = PlanInput {
        a: map_a,
        sa: &sa,
        b: map_b,
        sb: &sb,
        intensity,
        // The decoded windows bound what can be touched (the engine's
        // hold-back plays the same role).
        a_earliest_s: a.start_s + 2.0,
        b_latest_entry_s: (b.frames() as f64 / b.rate as f64 - ctx_s - 10.0).max(0.0),
        recent,
    };
    // `only` restricts the plan to one recipe (diagnostics).
    let cands: Vec<_> = candidates(&inp)
        .into_iter()
        .filter(|c| only.is_none_or(|o| c.script.report.recipe == o))
        .collect();
    let mut best: Option<(Render, Recipe, f64)> = None;
    for cand in cands.iter().take(verify.max(1)) {
        let s = &cand.script;
        let out = render_script(
            s,
            DeckAudio {
                samples: &a.samples,
                channels: a.channels,
                rate: a.rate,
                start_s: a.start_s,
            },
            DeckAudio {
                samples: &b.samples,
                channels: b.channels,
                rate: b.rate,
                start_s: b.start_s,
            },
            ctx_s,
            ctx_s,
        );
        let r = &s.report;
        let note = format!(
            "{} exit {:.1}s entry {:.1}s overlap {:.1}s{}{}{} cost {:.2} (of {})",
            r.recipe,
            r.exit_s,
            r.entry_s,
            r.overlap_s,
            r.bars
                .map(|n| format!(" {n} bars {}", r.why))
                .unwrap_or_default(),
            if r.glide_pct.abs() > 0.05 {
                format!(" glide {:+.1}%", r.glide_pct)
            } else {
                String::new()
            },
            out.alignment
                .as_ref()
                .map(|al| format!(" {}", al.summary()))
                .unwrap_or_default(),
            r.cost,
            r.candidates
        );
        let cut = r
            .terms
            .iter()
            .find(|(n, _)| n == "cut")
            .map_or(0.0, |(_, v)| *v);
        let render = Render {
            system: system.to_string(),
            rate: out.rate,
            channels: out.channels,
            overlap: (out.render_time(s.overlap.0), out.render_time(s.overlap.1)),
            out_deck: out.out_deck,
            in_deck: out.in_deck,
            mix: out.mix,
            cut_s: cut,
            stretch_cost: s.a_map.discomfort_s(),
            out_exit_s: s.a_map.at(s.overlap.0),
            in_entry_s: s.b_entry_s,
            note,
        };
        let composite = score(&render, map_a, &sa);
        if best.as_ref().is_none_or(|(_, _, c)| composite > *c) {
            best = Some((render, s.recipe, composite));
        }
    }
    best.map(|(r, recipe, _)| (r, recipe))
}
