//! The renderer (AM2-D8, spec §7): plays a `TransitionScript` on the two
//! tracks' audio and returns each deck as heard plus the mix. Shared by the
//! lab and the engine, so what is scored is what is played.
//!
//! The outgoing deck runs through the time-map stretcher (a plain copy where
//! the map is rate 1), then the engine's converter to the output rate, then
//! isolator → high-pass → low-pass → gain; its echo is fed before the gain
//! (pre-fader, as on a DJ mixer) and rings on after the cut. The incoming deck
//! runs through the same chain until `end_t`, then crossfades in 50 ms to its
//! raw samples: from there on it is bit-exact. The sum is soft-clipped only
//! while both decks sound. A Phrase Blend's paired beats are first lined up
//! on the audio (`align`).

use super::align::{self, Alignment};
use super::dsp::{gain, soft_clip, Echo, Isolator, Lane, Svf, SvfMode, HP_OFF_HZ, LP_OFF_HZ};
use super::plan::{DeckLanes, Recipe, TransitionScript};
use super::stretch::stretch;

/// Lanes are evaluated once per block of this many frames.
const BLOCK: usize = 32;
/// The incoming deck hands back to its raw samples over this long.
const HANDBACK_S: f64 = 0.05;

/// One track's decoded audio window.
#[derive(Debug, Clone, Copy)]
pub struct DeckAudio<'a> {
    /// Interleaved, normalized.
    pub samples: &'a [f32],
    pub channels: usize,
    pub rate: u32,
    /// Where the window starts on the track's own timeline, seconds.
    pub start_s: f64,
}

/// A rendered script: output frame `t0_frame` is script time 0.
#[derive(Debug, Clone)]
pub struct Rendered {
    pub rate: u32,
    pub channels: usize,
    pub out_deck: Vec<f32>,
    pub in_deck: Vec<f32>,
    pub mix: Vec<f32>,
    pub t0_frame: usize,
    /// What the beat alignment did (Phrase Blends only).
    pub alignment: Option<Alignment>,
}

impl Rendered {
    /// Script time `t` as a time on the render's own timeline.
    pub fn render_time(&self, t: f64) -> f64 {
        t + self.t0_frame as f64 / self.rate as f64
    }
}

fn convert(samples: Vec<f32>, from: (u32, usize), to: (u32, usize)) -> Vec<f32> {
    if from == to {
        return samples;
    }
    let f64s: Vec<f64> = samples.iter().map(|&s| s as f64).collect();
    crate::dsp::Tail::from_normalized(f64s, from.1, false)
        .converted(from.0, to.0, to.1)
        .remaining()
        .iter()
        .map(|&s| s as f32)
        .collect()
}

fn is_flat(lane: &Lane, value: f64) -> bool {
    lane.points.iter().all(|p| (p.1 - value).abs() < 1e-9)
}

/// Per-channel processing state of one deck.
struct Chain {
    iso: Vec<Isolator>,
    hp: Vec<Svf>,
    lp: Vec<Svf>,
    use_iso: bool,
    use_hp: bool,
    use_lp: bool,
}

impl Chain {
    fn new(lanes: &DeckLanes, rate: f64, ch: usize) -> Self {
        Self {
            iso: vec![Isolator::new(rate); ch],
            hp: vec![Svf::default(); ch],
            lp: vec![Svf::default(); ch],
            use_iso: !(is_flat(&lanes.low_db, 0.0)
                && is_flat(&lanes.mid_db, 0.0)
                && is_flat(&lanes.high_db, 0.0)),
            use_hp: !is_flat(&lanes.hp_hz, HP_OFF_HZ),
            use_lp: !is_flat(&lanes.lp_hz, LP_OFF_HZ),
        }
    }
}

/// Lane values for one block.
struct Gains {
    low: f64,
    mid: f64,
    high: f64,
    hp: f64,
    lp: f64,
    gain: f64,
}

fn gains_at(lanes: &DeckLanes, t: f64) -> Gains {
    Gains {
        low: gain(lanes.low_db.at(t)),
        mid: gain(lanes.mid_db.at(t)),
        high: gain(lanes.high_db.at(t)),
        hp: lanes.hp_hz.at_hz(t),
        lp: lanes.lp_hz.at_hz(t),
        gain: gain(lanes.gain_db.at(t)),
    }
}

/// Where a deck's automation first moves (its chain is a no-op before), or
/// `None` when it never does.
fn first_change(lanes: &DeckLanes, echo: Option<&super::plan::EchoSpec>) -> Option<f64> {
    [
        lanes.gain_db.first_change(),
        lanes.low_db.first_change(),
        lanes.mid_db.first_change(),
        lanes.high_db.first_change(),
        lanes.hp_hz.first_change(),
        lanes.lp_hz.first_change(),
        echo.and_then(|e| e.send.first_change()),
    ]
    .into_iter()
    .flatten()
    .reduce(f64::min)
}

/// Seconds a deck's chain runs before its first change (filter state), and
/// the crossfade from the untouched signal into it.
const WARMUP_S: f64 = 0.5;
const INTO_CHAIN_S: f64 = 0.03;

/// Run one deck's chain over `x` (interleaved at `rate`), output frame `f`
/// at script time `t_from + f / rate`. Before the deck's first automation
/// change the samples stay untouched (an isolator at unity is still an
/// all-pass); the chain warms up just before and fades in. Script time 0 is
/// where AutoMix2 first touches a deck, so that fade never starts earlier,
/// even when the automation moves at 0 (its first 30 ms barely move). `echo`
/// (outgoing deck only) gets the pre-fader signal and adds its repeats.
fn process(
    x: &mut [f32],
    ch: usize,
    rate: f64,
    t_from: f64,
    lanes: &DeckLanes,
    echo: Option<(&mut Vec<Echo>, &super::plan::EchoSpec)>,
) {
    let Some(first) = first_change(lanes, echo.as_ref().map(|e| e.1)) else {
        // Automation that never moves still applies its constant gain.
        let g = gain(lanes.gain_db.at(0.0)) as f32;
        if g != 1.0 {
            x.iter_mut().for_each(|s| *s *= g);
        }
        return;
    };
    let frame_at = |t: f64| (((t - t_from) * rate).round().max(0.0) as usize).min(x.len() / ch);
    let fade_start = (first - INTO_CHAIN_S).max(0.0);
    let warm = frame_at(fade_start - WARMUP_S);
    let fade_from = frame_at(fade_start);
    let fade_to = frame_at(fade_start + INTO_CHAIN_S);
    let raw: Vec<f32> = x[warm * ch..fade_to * ch].to_vec();
    run_chain(
        &mut x[warm * ch..],
        ch,
        rate,
        t_from + warm as f64 / rate,
        lanes,
        echo,
    );
    for f in warm..fade_to {
        let w = if f < fade_from {
            0.0
        } else {
            (f - fade_from) as f32 / (fade_to - fade_from).max(1) as f32
        };
        for c in 0..ch {
            let i = f * ch + c;
            x[i] = raw[i - warm * ch] * (1.0 - w) + x[i] * w;
        }
    }
}

fn run_chain(
    x: &mut [f32],
    ch: usize,
    rate: f64,
    t_from: f64,
    lanes: &DeckLanes,
    mut echo: Option<(&mut Vec<Echo>, &super::plan::EchoSpec)>,
) {
    let mut chain = Chain::new(lanes, rate, ch);
    let frames = x.len() / ch;
    let mut f = 0;
    while f < frames {
        let end = (f + BLOCK).min(frames);
        let t = t_from + f as f64 / rate;
        let g = gains_at(lanes, t);
        let echo_now = echo
            .as_ref()
            .map(|(_, spec)| (spec.send.at(t), spec.hp_hz.at_hz(t)));
        for frame in f..end {
            for c in 0..ch {
                let i = frame * ch + c;
                let mut v = x[i] as f64;
                if chain.use_iso {
                    v = chain.iso[c].process(v, g.low, g.mid, g.high);
                }
                if chain.use_hp {
                    v = chain.hp[c].process(v, rate, g.hp, 0.707, SvfMode::High);
                }
                if chain.use_lp {
                    v = chain.lp[c].process(v, rate, g.lp, 0.707, SvfMode::Low);
                }
                let mut out = v * g.gain;
                if let (Some((lines, spec)), Some((send, hp))) = (echo.as_mut(), echo_now) {
                    out += lines[c].process(v, send, spec.feedback, hp, rate);
                }
                x[i] = out as f32;
            }
        }
        f = end;
    }
}

/// Render `script` with `before_s` of plain outgoing audio before script
/// time 0 and `after_s` of the incoming track after `end_t`. The output is at
/// the incoming track's rate and channel count.
pub fn render_script(
    script: &TransitionScript,
    a: DeckAudio,
    b: DeckAudio,
    before_s: f64,
    after_s: f64,
) -> Rendered {
    render_script_with(script, a, b, before_s, after_s, true)
}

/// The longest an echo may ring after the dry outgoing signal ends, and the
/// level under which the outgoing deck counts as silent.
const ECHO_MAX_S: f64 = 16.0;
const SILENT: f32 = 1e-5;

/// The outgoing deck as heard, from script time `from_t` until it falls
/// silent (its echo included).
#[derive(Debug, Clone)]
pub struct Outgoing {
    /// Interleaved, at `rate` with `channels`.
    pub samples: Vec<f32>,
    pub rate: u32,
    pub channels: usize,
    pub from_t: f64,
    /// What the beat alignment did (Phrase Blends only).
    pub alignment: Option<Alignment>,
}

impl Outgoing {
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1)
    }

    /// The frame index of script time `t` (clamped to the deck).
    pub fn frame_at(&self, t: f64) -> usize {
        (((t - self.from_t) * self.rate as f64).round().max(0.0) as usize).min(self.frames())
    }
}

/// Render the outgoing deck of `script` from script time `from_t` (≤ 0): the
/// time map (beats lined up on the audio first when `b` is given and the
/// script is a Phrase Blend), conversion to `rate` / `channels`, the chain
/// and the echo. It ends where it falls silent after its dry end.
pub fn render_outgoing(
    script: &TransitionScript,
    a: DeckAudio,
    b: Option<DeckAudio>,
    rate: u32,
    channels: usize,
    from_t: f64,
) -> Outgoing {
    let ch = channels.max(1);
    let r = rate as f64;
    let (a_map, alignment) = match b {
        Some(b) if script.recipe == Recipe::PhraseBlend => {
            let (map, al) = align::refine(script, &a, &b);
            (map, Some(al))
        }
        _ => (script.a_map.clone(), None),
    };
    // Retimed at its own rate, converted, then its chain.
    let a_secs = (script.a_end_t - from_t).max(0.0) + 0.05;
    let a_frames = (a_secs * a.rate as f64).round() as usize;
    let a_raw = stretch(
        a.samples, a.channels, a.rate, a.start_s, &a_map, from_t, a_frames,
    );
    let mut out = convert(a_raw, (a.rate, a.channels), (rate, ch));
    let tail_s = if script.echo.is_some() {
        ECHO_MAX_S
    } else {
        0.0
    };
    let frames = (((script.a_end_t + tail_s) - from_t) * r).round().max(0.0) as usize;
    out.resize(frames * ch, 0.0);
    // Past the dry end only the echo may sound: feed it silence.
    let a_end_frame = (((script.a_end_t - from_t) * r).round().max(0.0) as usize).min(frames);
    for s in out.iter_mut().skip(a_end_frame * ch) {
        *s = 0.0;
    }
    let mut lines: Option<Vec<Echo>> = script
        .echo
        .as_ref()
        .map(|e| vec![Echo::new((e.delay_s * r).round().max(1.0) as usize); ch]);
    match (lines.as_mut(), script.echo.as_ref()) {
        (Some(l), Some(spec)) => process(&mut out, ch, r, from_t, &script.a, Some((l, spec))),
        _ => process(&mut out, ch, r, from_t, &script.a, None),
    }
    // Ends where it falls silent (never before the dry end).
    let last_heard = out
        .chunks_exact(ch)
        .rposition(|f| f.iter().any(|s| s.abs() > SILENT))
        .map_or(0, |i| i + 1);
    out.truncate(last_heard.max(a_end_frame.min(frames)) * ch);
    Outgoing {
        samples: out,
        rate,
        channels: ch,
        from_t,
        alignment,
    }
}

/// The incoming deck's automation, run block by block as its audio arrives
/// (the engine's playback worker; the lab feeds it the whole deck). Frame 0
/// is the incoming track's first frame, at script time `b_start_t`. The
/// chain runs from there (its filters warm on the deck's own start); it is
/// faded in over the `INTO_CHAIN_S` before the first lane change, and from
/// `end_t − HANDBACK_S` it hands back to the raw samples. Done after `end_t`:
/// from there every sample passes untouched.
pub struct IncomingChain {
    lanes: DeckLanes,
    chain: Chain,
    rate: f64,
    ch: usize,
    b_start_t: f64,
    /// Script times of the fade into the chain, and of the hand-back.
    into: (f64, f64),
    back: (f64, f64),
    frame: u64,
    done: bool,
}

impl IncomingChain {
    pub fn new(script: &TransitionScript, rate: u32, channels: usize) -> Self {
        let r = rate as f64;
        let ch = channels.max(1);
        // The fade into the chain ends on the first change; one that would
        // end at or before the deck's first frame means the chain is on from
        // there (the deck enters through its automation).
        let first = first_change(&script.b, None).unwrap_or(script.b_start_t);
        Self {
            lanes: script.b.clone(),
            chain: Chain::new(&script.b, r, ch),
            rate: r,
            ch,
            b_start_t: script.b_start_t,
            into: (first - INTO_CHAIN_S, first),
            back: (script.end_t - HANDBACK_S, script.end_t),
            frame: 0,
            done: false,
        }
    }

    /// True once every later sample passes untouched.
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// Process the next frames of the deck (interleaved) in place.
    pub fn process(&mut self, x: &mut [f32]) {
        if self.done {
            return;
        }
        let ch = self.ch;
        let frames = x.len() / ch;
        let weight = |t: f64, (from, to): (f64, f64)| -> f64 {
            if t <= from {
                0.0
            } else if t >= to {
                1.0
            } else {
                (t - from) / (to - from).max(1e-9)
            }
        };
        // Lanes are read once per block of the deck's own frame grid, so the
        // result does not depend on how the audio arrives.
        let mut f = 0;
        while f < frames {
            let abs = self.frame + f as u64;
            let block_start = abs - abs % BLOCK as u64;
            let end = (f + (block_start + BLOCK as u64 - abs) as usize).min(frames);
            let t_block = self.b_start_t + block_start as f64 / self.rate;
            let g = gains_at(&self.lanes, t_block);
            for frame in f..end {
                let t = self.b_start_t + (self.frame + frame as u64) as f64 / self.rate;
                // Wet share: faded in, then handed back.
                let wet = weight(t, self.into) * (1.0 - weight(t, self.back));
                for c in 0..ch {
                    let i = frame * ch + c;
                    let raw = x[i] as f64;
                    let mut v = raw;
                    if self.chain.use_iso {
                        v = self.chain.iso[c].process(v, g.low, g.mid, g.high);
                    }
                    if self.chain.use_hp {
                        v = self.chain.hp[c].process(v, self.rate, g.hp, 0.707, SvfMode::High);
                    }
                    if self.chain.use_lp {
                        v = self.chain.lp[c].process(v, self.rate, g.lp, 0.707, SvfMode::Low);
                    }
                    v *= g.gain;
                    x[i] = (raw * (1.0 - wet) + v * wet) as f32;
                }
            }
            f = end;
        }
        self.frame += frames as u64;
        let t_next = self.b_start_t + self.frame as f64 / self.rate;
        if t_next >= self.back.1 {
            self.done = true;
        }
    }
}

/// One mixed sample while both decks sound.
#[inline]
pub fn mix_sample(outgoing: f32, incoming: f32) -> f32 {
    soft_clip(outgoing as f64 + incoming as f64) as f32
}

/// `render_script`, with the beat alignment optional (the lab compares).
pub fn render_script_with(
    script: &TransitionScript,
    a: DeckAudio,
    b: DeckAudio,
    before_s: f64,
    after_s: f64,
    align_beats: bool,
) -> Rendered {
    let (rate, ch) = (b.rate, b.channels.max(1));
    let r = rate as f64;
    let t_from = -before_s;
    let outgoing = render_outgoing(script, a, align_beats.then_some(b), rate, ch, t_from);
    let t_to = (script.end_t + after_s).max(t_from + outgoing.frames() as f64 / r);
    let frames = ((t_to - t_from) * r).round().max(0.0) as usize;
    let t0_frame = (before_s * r).round() as usize;
    let mut out_deck = outgoing.samples.clone();
    out_deck.resize(frames * ch, 0.0);

    // Incoming deck: raw from its entry, through its chain.
    let b_start_frame = ((script.b_start_t - t_from) * r).round().max(0.0) as usize;
    let b_first = ((script.b_entry_s - b.start_s) * b.rate as f64)
        .round()
        .max(0.0) as usize;
    let b_frames = b.samples.len() / b.channels.max(1);
    let b_ch = b.channels.max(1);
    let mut in_deck = vec![0f32; frames * ch];
    for f in b_start_frame..frames {
        let src = b_first + (f - b_start_frame);
        if src >= b_frames {
            break;
        }
        for c in 0..ch {
            in_deck[f * ch + c] = b.samples[src * b_ch + c.min(b_ch - 1)];
        }
    }
    let mut chain = IncomingChain::new(script, rate, ch);
    chain.process(&mut in_deck[b_start_frame.min(frames) * ch..]);

    // The mix: soft-clipped while both decks sound, i.e. from the incoming
    // start until the outgoing deck has fallen silent.
    let both = b_start_frame..outgoing.frames();
    let mix: Vec<f32> = (0..frames * ch)
        .map(|i| {
            if both.contains(&(i / ch)) {
                mix_sample(out_deck[i], in_deck[i])
            } else {
                out_deck[i] + in_deck[i]
            }
        })
        .collect();
    Rendered {
        rate,
        channels: ch,
        out_deck,
        in_deck,
        mix,
        t0_frame,
        alignment: outgoing.alignment,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automix2::plan::{candidates, plan, Intensity, PlanInput};
    use crate::automix2::structure::{analyse, tests::synthetic_map};

    fn noise(seed: u32, frames: usize) -> Vec<f32> {
        let mut s = seed;
        (0..frames * 2)
            .map(|_| {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                ((s >> 9) as f32 / (1u32 << 23) as f32 - 0.5) * 0.4
            })
            .collect()
    }

    /// The engine feeds the incoming chain buffer by buffer; the lab feeds
    /// it the whole deck. Both must hear the same samples.
    #[test]
    fn the_incoming_chain_does_not_depend_on_how_audio_arrives() {
        let a = synthetic_map(200.0, 124.0, 8, |t| if t < 170.0 { -10.0 } else { -14.0 });
        let b = synthetic_map(200.0, 126.0, 8, |_| -11.0);
        let (sa, sb) = (analyse(&a), analyse(&b));
        let inp = PlanInput {
            a: &a,
            sa: &sa,
            b: &b,
            sb: &sb,
            intensity: Intensity::Bold,
            a_earliest_s: 0.0,
            b_latest_entry_s: 120.0,
            recent: &[],
        };
        let mut seen = Vec::new();
        for cand in candidates(&inp) {
            if seen.contains(&cand.script.recipe) {
                continue;
            }
            seen.push(cand.script.recipe);
            let rate = 22_050u32;
            let span = ((cand.script.end_t - cand.script.b_start_t + 0.5) * rate as f64) as usize;
            let raw = noise(3, span);
            let mut whole = raw.clone();
            IncomingChain::new(&cand.script, rate, 2).process(&mut whole);
            let mut parts = raw.clone();
            let mut chain = IncomingChain::new(&cand.script, rate, 2);
            let mut at = 0;
            for (k, size) in [1usize, 31, 33, 1000, 4096, 7].iter().cycle().enumerate() {
                if at >= span || k > 100_000 {
                    break;
                }
                let n = (*size).min(span - at);
                chain.process(&mut parts[at * 2..(at + n) * 2]);
                at += n;
            }
            assert_eq!(whole, parts, "{:?}", cand.script.recipe);
            assert!(chain.is_done(), "{:?}", cand.script.recipe);
            // After `end_t` the deck is untouched.
            let from =
                ((cand.script.end_t - cand.script.b_start_t) * rate as f64).ceil() as usize + 1;
            assert_eq!(
                &whole[from * 2..],
                &raw[from * 2..],
                "{:?}",
                cand.script.recipe
            );
        }
        assert!(seen.len() >= 3, "{seen:?}");
    }

    #[test]
    fn the_incoming_track_is_bit_exact_after_the_transition() {
        let a = synthetic_map(200.0, 124.0, 8, |t| if t < 170.0 { -10.0 } else { -14.0 });
        let b = synthetic_map(200.0, 126.0, 8, |_| -11.0);
        let (sa, sb) = (analyse(&a), analyse(&b));
        let script = plan(&PlanInput {
            a: &a,
            sa: &sa,
            b: &b,
            sb: &sb,
            intensity: Intensity::Balanced,
            a_earliest_s: 0.0,
            b_latest_entry_s: 120.0,
            recent: &[],
        })
        .expect("plan");
        // Noise for both tracks (stereo, 22.05 kHz to keep the test quick).
        let rate = 22_050u32;
        let noise = |seed: u32, secs: f64| -> Vec<f32> {
            let mut s = seed;
            (0..(secs * rate as f64) as usize * 2)
                .map(|_| {
                    s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    ((s >> 9) as f32 / (1u32 << 23) as f32 - 0.5) * 0.4
                })
                .collect()
        };
        let a_audio = noise(1, 200.0);
        let b_audio = noise(2, 200.0);
        let out = render_script(
            &script,
            DeckAudio {
                samples: &a_audio,
                channels: 2,
                rate,
                start_s: 0.0,
            },
            DeckAudio {
                samples: &b_audio,
                channels: 2,
                rate,
                start_s: 0.0,
            },
            4.0,
            6.0,
        );
        let r = rate as f64;
        // After end_t (plus a little): the mix is the incoming track's raw
        // samples, sample for sample.
        let from = out.t0_frame + ((script.end_t + 0.01) * r) as usize;
        for f in from..out.mix.len() / 2 {
            let src = ((script.b_entry_s * r).round() as usize)
                + (f - out.t0_frame - (script.b_start_t * r).round() as usize);
            for c in 0..2 {
                assert_eq!(out.mix[f * 2 + c], b_audio[src * 2 + c], "frame {f}");
            }
        }
        // Before script time 0 the mix is the outgoing track as it is.
        for f in 0..out.t0_frame {
            let src = ((script.a_start_s - 4.0) * r).round() as usize + f;
            assert_eq!(out.mix[f * 2], a_audio[src * 2]);
        }
    }
}
