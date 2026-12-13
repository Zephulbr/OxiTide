//! AutoMix2 lab (AM2-D15): offline analysis, rendering and scoring of
//! transitions. Dev-only; writes to the folders it is given, never to the app.
//!
//! ```text
//! cargo run -p oxitide-audio --release --example automix2_lab -- analyze \
//!     --models models/beat-this [--model small|full] --out lab-out/maps \
//!     <file|folder|@list.txt>...
//! ```

mod audio;
mod render;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use oxitide_audio::automix2::plan::{reference_out_db, Recipe};
use oxitide_audio::automix2::score::{score, ScoreInput, Scorecard};
use oxitide_audio::automix2::structure::{analyse, Structure};
use oxitide_audio::automix2::{analyze_path, BeatModel, ModelSize, TrackMap};

use audio::{decode_window, Keep};
use render::{intensity_of, render_am2, render_cut, render_v1, Render};

const AUDIO_EXTS: [&str; 9] = [
    "flac", "mp3", "m4a", "ogg", "opus", "wav", "aiff", "aif", "fmp4",
];

fn usage() -> ExitCode {
    eprintln!(
        "usage: automix2_lab analyze --models <dir> [--model small|full] --out <dir> <inputs>...\n\
         inputs: audio files, folders (recursed), or @list.txt (one path per line)"
    );
    ExitCode::from(2)
}

struct Args {
    flags: Vec<(String, String)>,
    rest: Vec<String>,
}

impl Args {
    fn parse(raw: impl Iterator<Item = String>) -> Self {
        let mut flags = Vec::new();
        let mut rest = Vec::new();
        let mut it = raw.peekable();
        while let Some(a) = it.next() {
            if let Some(name) = a.strip_prefix("--") {
                let value = it.next().unwrap_or_default();
                flags.push((name.to_string(), value));
            } else {
                rest.push(a);
            }
        }
        Self { flags, rest }
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.flags
            .iter()
            .rev()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
}

fn collect_inputs(inputs: &[String]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for input in inputs {
        if let Some(list) = input.strip_prefix('@') {
            match std::fs::read_to_string(list) {
                Ok(text) => out.extend(
                    text.trim_start_matches('\u{feff}')
                        .lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty() && !l.starts_with('#'))
                        .map(PathBuf::from),
                ),
                Err(e) => eprintln!("{list}: {e}"),
            }
            continue;
        }
        let path = PathBuf::from(input);
        if path.is_dir() {
            walk(&path, &mut out);
        } else {
            out.push(path);
        }
    }
    out
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for p in paths {
        if p.is_dir() {
            walk(&p, out);
        } else if p
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| AUDIO_EXTS.contains(&e.to_ascii_lowercase().as_str()))
        {
            out.push(p);
        }
    }
}

/// A stable cache name for a path: its stem plus a short hash of the path.
fn map_name(path: &Path) -> String {
    let stem: String = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("track")
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(60)
        .collect();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in path.to_string_lossy().bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    format!("{stem}-{:08x}.map.json", h as u32)
}

fn analyze(args: &Args) -> ExitCode {
    let (Some(models), Some(out)) = (args.get("models"), args.get("out")) else {
        return usage();
    };
    let size = match args.get("model").unwrap_or("small") {
        "full" => ModelSize::Full,
        _ => ModelSize::Small,
    };
    let inputs = collect_inputs(&args.rest);
    if inputs.is_empty() {
        return usage();
    }
    let out = PathBuf::from(out);
    if let Err(e) = std::fs::create_dir_all(&out) {
        eprintln!("{}: {e}", out.display());
        return ExitCode::FAILURE;
    }
    let t0 = Instant::now();
    let mut model = match BeatModel::load(Path::new(models), size) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    eprintln!("model {} loaded in {:.2?}", size.label(), t0.elapsed());
    let cancel = AtomicBool::new(false);
    let (mut done, mut skipped, mut failed) = (0usize, 0usize, 0usize);
    let mut index = Vec::new();
    for (i, path) in inputs.iter().enumerate() {
        let target = out.join(map_name(path));
        if target.exists() && args.get("force").is_none() {
            skipped += 1;
            index.push(format!("{}\t{}", target.display(), path.display()));
            continue;
        }
        let t = Instant::now();
        match analyze_path(path, &mut model, &cancel) {
            Ok(map) => {
                let real = map.units.iter().filter(|u| u.real).count();
                eprintln!(
                    "[{}/{}] {:.1} s audio, {:.0} BPM, steady {:.2}, conf {:.2}, {} beats ({} units) in {:.2?}: {}",
                    i + 1,
                    inputs.len(),
                    map.duration_s,
                    map.tempo_bpm,
                    map.steadiness,
                    map.beat_confidence,
                    real,
                    map.units.len(),
                    t.elapsed(),
                    path.display()
                );
                if let Err(e) = std::fs::write(&target, map_json(&map)) {
                    eprintln!("{}: {e}", target.display());
                    failed += 1;
                    continue;
                }
                index.push(format!("{}\t{}", target.display(), path.display()));
                done += 1;
            }
            Err(e) => {
                eprintln!(
                    "[{}/{}] FAILED {}: {e}",
                    i + 1,
                    inputs.len(),
                    path.display()
                );
                failed += 1;
            }
        }
    }
    let _ = std::fs::write(out.join("index.tsv"), index.join("\n"));
    eprintln!(
        "{done} mapped, {skipped} already there, {failed} failed, in {:.1?}",
        t0.elapsed()
    );
    if failed > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn map_json(map: &TrackMap) -> String {
    map.to_json()
}

/// The map of `path` from any of the map folders.
fn load_map(dirs: &[PathBuf], path: &Path) -> Option<TrackMap> {
    let name = map_name(path);
    dirs.iter()
        .map(|d| d.join(&name))
        .find(|p| p.exists())
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|j| TrackMap::from_json(&j))
}

fn percentile(mut v: Vec<f32>, q: f64) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let i = ((v.len() - 1) as f64 * q).round() as usize;
    Some(v[i] as f64)
}

/// The incoming track's body loudness near its start (its first minute).
fn body_start(map: &TrackMap) -> Option<f64> {
    let from = map.first_audible_s + 2.0;
    let to = from + 58.0;
    let v: Vec<f32> = (0..map.loudness_db.len())
        .filter(|&k| {
            let t = k as f64 * oxitide_audio::automix2::map::LOUDNESS_STEP_S;
            t >= from && t <= to
        })
        .map(|k| map.loudness_db[k])
        .collect();
    percentile(v, 0.75)
}

fn read_pairs(path: &str) -> Vec<(PathBuf, PathBuf)> {
    let Ok(text) = std::fs::read_to_string(path) else {
        eprintln!("{path}: cannot read");
        return Vec::new();
    };
    text.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let mut it = l.split('\t');
            Some((PathBuf::from(it.next()?), PathBuf::from(it.next()?)))
        })
        .collect()
}

/// Seconds of each track decoded for rendering, and context kept around the
/// transition in a render.
const WINDOW_S: f64 = 150.0;
const CONTEXT_S: f64 = 20.0;

fn render_cmd(args: &Args) -> ExitCode {
    let (Some(pairs), Some(out)) = (args.get("pairs"), args.get("out")) else {
        eprintln!(
            "usage: automix2_lab render --pairs pairs.tsv --out <dir> --maps <dir>[,<dir>] \
             [--systems cut,v1-classic,v1-auto,v1-owner,am2-subtle,am2-balanced,am2-bold] \
             [--wav 1] [--verify 3] [--only <recipe>] [--as <name>] [--vocal-score all|final|none]"
        );
        return ExitCode::from(2);
    };
    let maps: Vec<PathBuf> = args
        .get("maps")
        .unwrap_or("")
        .split(',')
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .collect();
    let systems: Vec<String> = args
        .get("systems")
        .unwrap_or("cut,v1-classic,v1-auto,v1-owner")
        .split(',')
        .map(str::to_string)
        .collect();
    let write_wav = args.get("wav").is_some();
    let verify: usize = args.get("verify").and_then(|v| v.parse().ok()).unwrap_or(3);
    let only = args.get("only");
    let shown_as = args.get("as");
    if shown_as.is_some() && systems.len() != 1 {
        eprintln!("--as names one system: give exactly one in --systems");
        return ExitCode::from(2);
    }
    // Where vocal clashes are measured: `all` (default), `final` (the verify
    // step is blind to them, as before vocals existed: reproduces older runs'
    // choices while their final scores measure vocals), `none`.
    let vocal_score = args.get("vocal-score").unwrap_or("all");
    let verify_vocals = vocal_score == "all";
    let final_vocals = vocal_score != "none";
    let out = PathBuf::from(out);
    let _ = std::fs::create_dir_all(&out);
    let pairs = read_pairs(pairs);
    let mut csv = vec![score_header()];
    let mut json = Vec::new();
    // Each AutoMix2 system remembers its recent recipes across pairs, as in
    // a queue (variety, AM2-D11).
    let mut recents: std::collections::HashMap<String, Vec<Recipe>> = Default::default();
    for (i, (a_path, b_path)) in pairs.iter().enumerate() {
        let t = Instant::now();
        let a = match decode_window(a_path, Keep::Tail(WINDOW_S)) {
            Ok(w) => w,
            Err(e) => {
                eprintln!("pair {i}: {e}");
                continue;
            }
        };
        let b = match decode_window(b_path, Keep::Head(WINDOW_S)) {
            Ok(w) => w,
            Err(e) => {
                eprintln!("pair {i}: {e}");
                continue;
            }
        };
        let map_a = load_map(&maps, a_path);
        let map_b = load_map(&maps, b_path);
        for system in &systems {
            let render = match system.as_str() {
                "cut" => Some(render_cut(&a, &b, CONTEXT_S)),
                s if intensity_of(s).is_some() => {
                    let (Some(ma), Some(mb)) = (map_a.as_ref(), map_b.as_ref()) else {
                        eprintln!("pair {i}: {system} needs both maps; skipped");
                        continue;
                    };
                    let recent = recents.entry(system.clone()).or_default();
                    let scorer = |r: &Render, _: &TrackMap, _: &Structure| {
                        score_render(r, Some(ma), Some(mb), verify_vocals).composite
                    };
                    render_am2(&a, &b, ma, mb, s, CONTEXT_S, verify, recent, only, &scorer).map(
                        |(r, recipe)| {
                            recent.insert(0, recipe);
                            recent.truncate(3);
                            r
                        },
                    )
                }
                s => render_v1(&a, &b, s, CONTEXT_S),
            };
            let Some(mut render) = render else {
                eprintln!("pair {i}: {system} produced nothing");
                continue;
            };
            // `--as`: the one system under another name (forced recipes kept
            // apart from the planner's own choice in a listening session).
            if let Some(name) = shown_as {
                render.system = name.to_string();
            }
            let system = render.system.clone();
            let card = score_render(&render, map_a.as_ref(), map_b.as_ref(), final_vocals);
            let row = score_row(i, a_path, b_path, &render, &card);
            eprintln!(
                "pair {i} {:<11} score {:5.1}  dip {:4.1} bump {:4.1} hole {:4.1}s bass {:4.1}s flam {} rough {:+.3} nov {:+.1} jerk {:.2} clip {:.4} cut {:.1}s  {}",
                system,
                card.composite,
                card.loud_dip_lu,
                card.loud_bump_lu,
                card.energy_hole_s,
                card.low_clash_s,
                card.flam.map_or("  - ".into(), |f| format!("{f:.2}")),
                card.roughness_x,
                card.novelty_ratio,
                card.jerk_ratio,
                card.clip_share,
                card.cut_s,
                render.note
            );
            csv.push(row);
            json.push(serde_json::json!({
                "pair": i,
                "a": a_path.display().to_string(),
                "b": b_path.display().to_string(),
                "system": system,
                "overlap": [render.overlap.0, render.overlap.1],
                "out_exit_s": render.out_exit_s,
                "in_entry_s": render.in_entry_s,
                "note": render.note,
                "score": card,
            }));
            if write_wav {
                let name = format!("p{i:03}-{system}.wav");
                if let Err(e) = write_wav_file(&out.join(name), &render) {
                    eprintln!("wav: {e}");
                }
            }
        }
        eprintln!("pair {i} done in {:.1?}", t.elapsed());
        // After every pair, so a run that is stopped part way still leaves
        // the scores of the pairs it finished.
        write_scores(&out, &csv, &json);
    }
    write_scores(&out, &csv, &json);
    ExitCode::SUCCESS
}

fn write_scores(out: &Path, csv: &[String], json: &[serde_json::Value]) {
    let _ = std::fs::write(out.join("scores.csv"), csv.join("\n"));
    let _ = std::fs::write(
        out.join("scores.json"),
        serde_json::to_string_pretty(json).unwrap_or_default(),
    );
}

fn write_wav_file(path: &Path, render: &Render) -> std::io::Result<()> {
    audio::write_wav(path, &render.mix, render.channels, render.rate)
}

/// The built-in vocal network, loaded once (None if it fails: vocals unknown).
fn vocal_model() -> Option<&'static oxitide_audio::automix2::vocal::VocalModel> {
    static MODEL: std::sync::OnceLock<Option<oxitide_audio::automix2::vocal::VocalModel>> =
        std::sync::OnceLock::new();
    MODEL
        .get_or_init(|| {
            oxitide_audio::automix2::vocal::VocalModel::embedded()
                .map_err(|e| eprintln!("vocal network: {e}"))
                .ok()
        })
        .as_ref()
}

fn score_render(
    render: &Render,
    map_a: Option<&TrackMap>,
    map_b: Option<&TrackMap>,
    vocals: bool,
) -> Scorecard {
    // Vocals as heard, from the rendered decks themselves: the same measure
    // for every system, whatever its maps knew.
    let heard = vocal_model().filter(|_| vocals).and_then(|model| {
        oxitide_audio::automix2::vocal::heard(
            model,
            &render.out_deck,
            &render.in_deck,
            render.channels,
            render.rate,
        )
        .map_err(|e| eprintln!("vocals: {e}"))
        .ok()
    });
    let fallback = |deck: &[f32], from_s: f64, to_s: f64| -> f64 {
        // Without a map: the deck's own 75th-percentile momentary level in a
        // context window of the render.
        let ch = render.channels;
        let r = render.rate as f64;
        let a = ((from_s * r) as usize * ch).min(deck.len());
        let b = ((to_s * r) as usize * ch).min(deck.len());
        let ms =
            deck[a..b].iter().map(|&s| (s as f64).powi(2)).sum::<f64>() / (b - a).max(1) as f64;
        -0.691 + 10.0 * (2.0 * ms).max(1e-12).log10()
    };
    // Every system is held to the same reference: the outgoing level just
    // before its own exit, floored at the body − 6 dB (AutoMix2's planner
    // uses the same rule).
    let out_body = map_a
        .map(|m| reference_out_db(m, &analyse(m), render.out_exit_s))
        .unwrap_or_else(|| fallback(&render.out_deck, 0.0, render.overlap.0));
    let in_body = map_b.and_then(body_start).unwrap_or_else(|| {
        fallback(
            &render.in_deck,
            render.overlap.1,
            render.frames() as f64 / render.rate as f64,
        )
    });
    score(&ScoreInput {
        rate: render.rate,
        channels: render.channels,
        out_deck: &render.out_deck,
        in_deck: &render.in_deck,
        mix: &render.mix,
        overlap: render.overlap,
        out_body_db: out_body,
        in_body_db: in_body,
        vocals: heard.as_ref().map(|(a, b)| (a.as_slice(), b.as_slice())),
        cut_s: render.cut_s,
        stretch_cost: render.stretch_cost,
    })
}

fn score_header() -> String {
    "pair,system,composite,loud_dip_lu,loud_bump_lu,energy_hole_s,low_clash_s,beat_phase_ms,flam,\
     roughness_x,vocal_clash_s,novelty_ratio,jerk_ratio,clip_share,cut_s,stretch_cost,overlap_s,a,b,note"
        .to_string()
}

fn score_row(i: usize, a: &Path, b: &Path, r: &Render, c: &Scorecard) -> String {
    let opt = |v: Option<f64>| v.map_or(String::new(), |x| format!("{x:.4}"));
    let quote = |s: &str| format!("\"{}\"", s.replace('"', "'"));
    format!(
        "{i},{},{:.2},{:.3},{:.3},{:.2},{:.2},{},{},{:.4},{:.2},{:.3},{:.3},{:.5},{:.2},{:.3},{:.2},{},{},{}",
        r.system,
        c.composite,
        c.loud_dip_lu,
        c.loud_bump_lu,
        c.energy_hole_s,
        c.low_clash_s,
        opt(c.beat_phase_ms),
        opt(c.flam),
        c.roughness_x,
        c.vocal_clash_s,
        c.novelty_ratio,
        c.jerk_ratio,
        c.clip_share,
        c.cut_s,
        c.stretch_cost,
        r.overlap.1 - r.overlap.0,
        quote(&a.display().to_string()),
        quote(&b.display().to_string()),
        quote(&r.note),
    )
}

/// Why the planner picks what it picks: per pair, the tempos at the seam and
/// the best candidate of every recipe with its predicted terms.
fn explain_cmd(args: &Args) -> ExitCode {
    use oxitide_audio::automix2::plan::{candidates, Intensity, PlanInput};
    let Some(pairs) = args.get("pairs") else {
        eprintln!("usage: automix2_lab explain --pairs pairs.tsv --maps <dir>[,<dir>] [--intensity balanced]");
        return ExitCode::from(2);
    };
    let maps: Vec<PathBuf> = args
        .get("maps")
        .unwrap_or("")
        .split(',')
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .collect();
    let intensity = match args.get("intensity").unwrap_or("balanced") {
        "subtle" => Intensity::Subtle,
        "bold" => Intensity::Bold,
        _ => Intensity::Balanced,
    };
    for (i, (a_path, b_path)) in read_pairs(pairs).iter().enumerate() {
        let (Some(ma), Some(mb)) = (load_map(&maps, a_path), load_map(&maps, b_path)) else {
            continue;
        };
        let (sa, sb) = (analyse(&ma), analyse(&mb));
        let tempo = |m: &TrackMap, from: f64, to: f64| -> (f64, f64) {
            let beats: Vec<f64> = m
                .units
                .iter()
                .filter(|u| u.real && u.t >= from && u.t < to)
                .map(|u| u.t)
                .collect();
            let mut ibis: Vec<f64> = beats.windows(2).map(|w| w[1] - w[0]).collect();
            ibis.sort_by(|a, b| a.total_cmp(b));
            let steady = m
                .units
                .iter()
                .filter(|u| u.t >= from && u.t < to)
                .filter(|u| u.real && u.conf >= 0.6)
                .count() as f64
                / m.units
                    .iter()
                    .filter(|u| u.t >= from && u.t < to)
                    .count()
                    .max(1) as f64;
            (ibis.get(ibis.len() / 2).map_or(0.0, |p| 60.0 / p), steady)
        };
        let (ta, st_a) = tempo(&ma, sa.ending.body_end_s - 40.0, sa.ending.body_end_s);
        let (tb, st_b) = tempo(
            &mb,
            sb.opening.first_audible_s,
            sb.opening.first_audible_s + 40.0,
        );
        println!(
            "p{i:02} A {:.0} BPM steady {:.2} end {:?} | B {:.0} BPM steady {:.2} open {:?} | ratio {:.3} | {} bars / {} bars",
            ta,
            st_a,
            sa.ending.kind,
            tb,
            st_b,
            sb.opening.kind,
            if tb > 0.0 { ta / tb } else { 0.0 },
            sa.bars.len(),
            sb.bars.len()
        );
        let inp = PlanInput {
            a: &ma,
            sa: &sa,
            b: &mb,
            sb: &sb,
            intensity,
            a_earliest_s: ma.duration_s - 150.0,
            b_latest_entry_s: 110.0,
            recent: &[],
        };
        let cands = candidates(&inp);
        let mut seen = Vec::new();
        for c in &cands {
            if seen.contains(&c.script.recipe) {
                continue;
            }
            seen.push(c.script.recipe);
            let terms: Vec<String> = c
                .script
                .report
                .terms
                .iter()
                .filter(|t| t.1.abs() > 0.005)
                .map(|(n, v)| format!("{n}={v:.2}"))
                .collect();
            println!(
                "     {:<15} {:.3}  {}",
                c.script.report.recipe,
                c.cost,
                terms.join(" ")
            );
        }
        let blends = cands
            .iter()
            .filter(|c| c.script.report.recipe == "phrase_blend")
            .count();
        println!(
            "     ({} candidates, {} phrase blends)",
            cands.len(),
            blends
        );
    }
    ExitCode::SUCCESS
}

/// Beat alignment of one pair's best Phrase Blend, beat by beat: the lag the
/// maps' pairing leaves on the input audio, then what is heard in the render
/// with and without the alignment step.
fn align_cmd(args: &Args) -> ExitCode {
    use oxitide_audio::automix2::align::{attack_offset, paired_beats, Attack};
    use oxitide_audio::automix2::plan::{candidates, PlanInput};
    use oxitide_audio::automix2::render::{render_script_with, DeckAudio};
    let (Some(pairs), Some(index)) = (
        args.get("pairs"),
        args.get("pair").and_then(|p| p.parse::<usize>().ok()),
    ) else {
        eprintln!("usage: automix2_lab align --pairs pairs.tsv --maps <dir>[,<dir>] --pair N [--intensity bold]");
        return ExitCode::from(2);
    };
    let maps: Vec<PathBuf> = args
        .get("maps")
        .unwrap_or("")
        .split(',')
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .collect();
    let Some((a_path, b_path)) = read_pairs(pairs).into_iter().nth(index) else {
        eprintln!("no pair {index}");
        return ExitCode::FAILURE;
    };
    let (Some(ma), Some(mb)) = (load_map(&maps, &a_path), load_map(&maps, &b_path)) else {
        eprintln!("pair {index}: needs both maps");
        return ExitCode::FAILURE;
    };
    let (Ok(a), Ok(b)) = (
        decode_window(&a_path, Keep::Tail(WINDOW_S)),
        decode_window(&b_path, Keep::Head(WINDOW_S)),
    ) else {
        eprintln!("pair {index}: decode failed");
        return ExitCode::FAILURE;
    };
    let (sa, sb) = (analyse(&ma), analyse(&mb));
    let intensity = intensity_of(&format!("am2-{}", args.get("intensity").unwrap_or("bold")))
        .unwrap_or_default();
    let inp = PlanInput {
        a: &ma,
        sa: &sa,
        b: &mb,
        sb: &sb,
        intensity,
        a_earliest_s: a.start_s + 2.0,
        b_latest_entry_s: (b.frames() as f64 / b.rate as f64 - CONTEXT_S - 10.0).max(0.0),
        recent: &[],
    };
    let Some(cand) = candidates(&inp)
        .into_iter()
        .find(|c| c.script.report.recipe == "phrase_blend")
    else {
        eprintln!("pair {index}: no phrase blend");
        return ExitCode::FAILURE;
    };
    let s = &cand.script;
    println!(
        "pair {index}: {} bars {} glide {:+.1}% exit {:.2}s entry {:.2}s overlap {:.1}s",
        s.report.bars.unwrap_or(0),
        s.report.why,
        s.report.glide_pct,
        s.report.exit_s,
        s.report.entry_s,
        s.report.overlap_s
    );
    fn deck(w: &audio::Window) -> DeckAudio<'_> {
        DeckAudio {
            samples: &w.samples,
            channels: w.channels,
            rate: w.rate,
            start_s: w.start_s,
        }
    }
    let renders: Vec<_> = [false, true]
        .iter()
        .map(|&on| render_script_with(s, deck(&a), deck(&b), CONTEXT_S, CONTEXT_S, on))
        .collect();
    let pairs = paired_beats(s);
    let fmt = |v: Option<Attack>| {
        v.map_or("-".to_string(), |a| {
            format!("{:+.1}ms (clarity {:.1})", a.offset_s * 1000.0, a.clarity)
        })
    };
    let a_beats: Vec<f64> = pairs.iter().map(|p| p.1).collect();
    let b_beats: Vec<f64> = pairs.iter().map(|p| p.2).collect();
    println!(
        "attacks vs beats on the tracks: outgoing {}, incoming {}",
        fmt(attack_offset(&deck(&a), &a_beats)),
        fmt(attack_offset(&deck(&b), &b_beats))
    );
    // As heard: both rendered decks at the pairs' output times, in runs of
    // 8 beats; the offset is outgoing minus incoming.
    let out_times: Vec<f64> = pairs
        .iter()
        .map(|p| s.b_start_t + (p.2 - s.b_entry_s))
        .collect();
    fn rendered(x: &[f32], channels: usize, rate: u32) -> DeckAudio<'_> {
        DeckAudio {
            samples: x,
            channels,
            rate,
            start_s: -CONTEXT_S,
        }
    }
    let heard = |k: usize, times: &[f64]| -> Option<f64> {
        let r = &renders[k];
        let o = attack_offset(&rendered(&r.out_deck, r.channels, r.rate), times)?;
        let i = attack_offset(&rendered(&r.in_deck, r.channels, r.rate), times)?;
        (o.clarity >= 1.6 && i.clarity >= 1.6).then_some((o.offset_s - i.offset_s) * 1000.0)
    };
    let f = |v: Option<f64>| v.map_or("-".to_string(), |v| format!("{v:+.1}"));
    let mut line = format!(
        "heard offset (ms), whole overlap: {} → {}; per 8 beats:",
        f(heard(0, &out_times)),
        f(heard(1, &out_times))
    );
    for chunk in out_times.chunks(8).filter(|c| c.len() >= 6) {
        line += &format!("  {} → {}", f(heard(0, chunk)), f(heard(1, chunk)));
    }
    println!("{line}");
    // Beat by beat as heard: each rendered deck's own attack at each pair,
    // outgoing minus incoming, where both are clear.
    let per_beat = |k: usize| -> Option<(f64, f64, f64, usize)> {
        use oxitide_audio::automix2::align::beat_attacks;
        let r = &renders[k];
        let o = beat_attacks(&rendered(&r.out_deck, r.channels, r.rate), &out_times);
        let i = beat_attacks(&rendered(&r.in_deck, r.channels, r.rate), &out_times);
        let mut d: Vec<f64> = o
            .iter()
            .zip(&i)
            .filter_map(|(o, i)| Some(((*o)? - (*i)?).abs() * 1000.0))
            .collect();
        if d.len() < 4 {
            return None;
        }
        d.sort_by(f64::total_cmp);
        let within = d.iter().filter(|&&x| x <= 10.0).count() as f64 / d.len() as f64;
        Some((d[d.len() / 2], d[(d.len() - 1) * 9 / 10], within, d.len()))
    };
    let g = |v: Option<(f64, f64, f64, usize)>| {
        v.map_or("-".to_string(), |(m, p, w, n)| {
            format!(
                "median {m:.1} p90 {p:.1} ms, {:.0}% within 10 ms ({n} beats)",
                w * 100.0
            )
        })
    };
    println!(
        "per beat |offset|: off {} | on {}",
        g(per_beat(0)),
        g(per_beat(1))
    );
    println!(
        "{}",
        renders[1]
            .alignment
            .as_ref()
            .map(|al| al.summary())
            .unwrap_or_default()
    );
    ExitCode::SUCCESS
}

/// Where a track's attacks sit relative to its mapped beats, run by run of
/// 16 beats through the whole track (a check of the beat times themselves).
fn attacks_cmd(args: &Args) -> ExitCode {
    use oxitide_audio::automix2::align::attack_offset;
    use oxitide_audio::automix2::render::DeckAudio;
    let maps: Vec<PathBuf> = args
        .get("maps")
        .unwrap_or("")
        .split(',')
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .collect();
    for path in args.rest.iter().map(PathBuf::from) {
        let Some(map) = load_map(&maps, &path) else {
            eprintln!("{}: no map", path.display());
            continue;
        };
        let Ok(w) = decode_window(&path, Keep::Head(1e9)) else {
            eprintln!("{}: decode failed", path.display());
            continue;
        };
        let d = DeckAudio {
            samples: &w.samples,
            channels: w.channels,
            rate: w.rate,
            start_s: w.start_s,
        };
        let beats: Vec<f64> = map.units.iter().filter(|u| u.real).map(|u| u.t).collect();
        let mut line = format!(
            "{} ({:.0} BPM, {} beats):",
            path.file_name().unwrap_or_default().to_string_lossy(),
            map.tempo_bpm,
            beats.len()
        );
        for run in beats.chunks(16).filter(|r| r.len() >= 12) {
            match attack_offset(&d, run) {
                Some(a) if a.clarity >= 1.6 => line += &format!(" {:+.0}", a.offset_s * 1000.0),
                _ => line += " .",
            }
        }
        println!("{line}");
    }
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let mut raw = std::env::args().skip(1);
    let Some(cmd) = raw.next() else {
        return usage();
    };
    let args = Args::parse(raw);
    match cmd.as_str() {
        "analyze" => analyze(&args),
        "render" => render_cmd(&args),
        "explain" => explain_cmd(&args),
        "align" => align_cmd(&args),
        "attacks" => attacks_cmd(&args),
        "vfeatures" => vfeatures_cmd(&args),
        "vocals" => vocals_cmd(&args),
        "beatdev" => beatdev_cmd(&args),
        _ => usage(),
    }
}

/// How closely beat times follow the drums, beat by beat (E1): each beat's
/// own attack (`align::beat_attacks`) against the tracker's refined beats and
/// against the maps' smoothed beats. Per grid: the median offset (what the
/// alignment step removes) and the spread around it (what it cannot):
/// median and 90th percentile of |offset − median|, ms.
/// `beatdev --models <dir> [--model full|small] <inputs>...`
fn beatdev_cmd(args: &Args) -> ExitCode {
    use oxitide_audio::automix2::{align::beat_attacks, map::smooth_beats, render::DeckAudio};
    let Some(models) = args.get("models") else {
        eprintln!("usage: automix2_lab beatdev --models <dir> [--model full|small] <inputs>...");
        return ExitCode::from(2);
    };
    let size = match args.get("model").unwrap_or("full") {
        "small" => ModelSize::Small,
        _ => ModelSize::Full,
    };
    let mut model = match BeatModel::load(Path::new(models), size) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let median = |mut v: Vec<f64>| -> f64 {
        v.sort_by(f64::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(f64::NAN)
    };
    let spread = |devs: &[f64]| -> (f64, f64, f64) {
        let centre = median(devs.to_vec());
        let mut abs: Vec<f64> = devs.iter().map(|d| (d - centre).abs()).collect();
        abs.sort_by(f64::total_cmp);
        let p = |q: f64| abs[((abs.len() - 1) as f64 * q).round() as usize];
        (centre * 1000.0, p(0.5) * 1000.0, p(0.9) * 1000.0)
    };
    println!(
        "track\tbeats\tclear\traw_offset\traw_mad\traw_p90\tsmooth_offset\tsmooth_mad\tsmooth_p90"
    );
    let mut totals = Vec::new();
    for path in collect_inputs(&args.rest) {
        let (mono, rate, _) = match oxitide_audio::automix2::decode_mono(&path) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("{}: {e}", path.display());
                continue;
            }
        };
        let raw = match model.track(&mono, rate) {
            Ok(t) => t.beats,
            Err(e) => {
                eprintln!("{}: {e}", path.display());
                continue;
            }
        };
        let smoothed = smooth_beats(&raw);
        let deck = DeckAudio {
            samples: &mono,
            channels: 1,
            rate,
            start_s: 0.0,
        };
        let attacks = beat_attacks(&deck, &raw);
        let devs = |grid: &[f64]| -> Vec<f64> {
            attacks
                .iter()
                .zip(grid)
                .filter_map(|(a, b)| a.map(|t| t - b))
                .collect()
        };
        let (dr, ds) = (devs(&raw), devs(&smoothed));
        if dr.len() < 16 {
            eprintln!("{}: too few clear attacks ({})", path.display(), dr.len());
            continue;
        }
        let (r, s) = (spread(&dr), spread(&ds));
        let name: String = path
            .file_stem()
            .map(|s| s.to_string_lossy().chars().take(40).collect())
            .unwrap_or_default();
        println!(
            "{name}\t{}\t{}\t{:+.1}\t{:.1}\t{:.1}\t{:+.1}\t{:.1}\t{:.1}",
            raw.len(),
            dr.len(),
            r.0,
            r.1,
            r.2,
            s.0,
            s.1,
            s.2
        );
        totals.push((r, s));
    }
    if !totals.is_empty() {
        let n = totals.len() as f64;
        let mean = |v: Vec<f64>| v.iter().sum::<f64>() / n;
        let raw_better = totals.iter().filter(|(r, s)| r.1 < s.1).count();
        eprintln!(
            "{} tracks: spread around the attacks, mean of medians raw {:.1} ms vs smoothed {:.1} ms; \
             p90 raw {:.1} vs smoothed {:.1}; raw tighter on {raw_better} of {}",
            totals.len(),
            mean(totals.iter().map(|t| t.0 .1).collect()),
            mean(totals.iter().map(|t| t.1 .1).collect()),
            mean(totals.iter().map(|t| t.0 .2).collect()),
            mean(totals.iter().map(|t| t.1 .2).collect()),
            totals.len()
        );
    }
    ExitCode::SUCCESS
}

/// Adds vocal activity to maps made before it existed (version 1), from each
/// track's audio, without tracking its beats again (nothing else in a map
/// changed with version 2): `vocals --maps <dir> [--blank 1] <inputs>...`.
/// `--blank 1` (no inputs) brings every map in the folder to the current
/// version with its vocals unknown: copies of older maps that plan exactly as
/// they did (the lab's re-scoring of earlier runs).
fn vocals_cmd(args: &Args) -> ExitCode {
    use oxitide_audio::automix2::{vocal, MAP_VERSION};
    let Some(dir) = args.get("maps") else {
        eprintln!("usage: automix2_lab vocals --maps <dir> (--blank 1 | <inputs>...)");
        return ExitCode::from(2);
    };
    let dir = PathBuf::from(dir);
    let read = |file: &Path| -> Option<TrackMap> {
        let json = std::fs::read_to_string(file).ok()?;
        serde_json::from_str(&json)
            .map_err(|e| eprintln!("{}: {e}", file.display()))
            .ok()
    };
    if args.get("blank").is_some() {
        let mut done = 0;
        let files = std::fs::read_dir(&dir).into_iter().flatten().flatten();
        for file in files.map(|e| e.path()) {
            if !file.to_string_lossy().ends_with(".map.json") {
                continue;
            }
            let Some(mut map) = read(&file) else {
                continue;
            };
            map.version = MAP_VERSION;
            map.vocals = false;
            map.units.iter_mut().for_each(|u| u.vocal = 0.0);
            if map.is_valid() && std::fs::write(&file, map.to_json()).is_ok() {
                done += 1;
            }
        }
        eprintln!("{done} maps blanked");
        return ExitCode::SUCCESS;
    }
    let Some(model) = vocal_model() else {
        return ExitCode::FAILURE;
    };
    let (mut done, mut skipped) = (0, 0);
    for path in collect_inputs(&args.rest) {
        let file = dir.join(map_name(&path));
        let Some(mut map) = read(&file) else {
            continue;
        };
        if map.version == MAP_VERSION && map.vocals {
            skipped += 1;
            continue;
        }
        let t = Instant::now();
        let probs = oxitide_audio::automix2::decode_mono(&path)
            .map_err(|e| e.to_string())
            .and_then(|(mono, rate, _)| model.frame_probs(&vocal::features(&mono, rate as f64)));
        let probs = match probs {
            Ok(p) => p,
            Err(e) => {
                eprintln!("{}: {e}", path.display());
                continue;
            }
        };
        for u in &mut map.units {
            u.vocal = vocal::mean_over(&probs, u.t, u.dur).clamp(0.0, 1.0);
        }
        map.vocals = true;
        map.version = MAP_VERSION;
        if !map.is_valid() {
            eprintln!("{}: invalid after the update", file.display());
            continue;
        }
        if let Err(e) = std::fs::write(&file, map.to_json()) {
            eprintln!("{}: {e}", file.display());
            continue;
        }
        let sung = map.units.iter().filter(|u| u.vocal > 0.5).count();
        eprintln!(
            "{}: {sung} of {} beats sung, in {:.1?}",
            file.display(),
            map.units.len(),
            t.elapsed()
        );
        done += 1;
    }
    eprintln!("{done} maps updated, {skipped} already had vocals");
    ExitCode::SUCCESS
}

/// The vocal model's input features for each file, as `<name>.vfeat.npy`
/// (`frames × MEL` float32), with `index.tsv` (name, path, seconds, frames,
/// analysis rate): what `scripts/automix2/vocal_teacher.py` labels and
/// `train_vocal.py` trains on. The same code computes them in the maps.
fn vfeatures_cmd(args: &Args) -> ExitCode {
    use oxitide_audio::automix2::vocal;
    let Some(out) = args.get("out") else {
        eprintln!("usage: automix2_lab vfeatures --out <dir> <inputs>...");
        return ExitCode::from(2);
    };
    let out = PathBuf::from(out);
    let _ = std::fs::create_dir_all(&out);
    let mut index = Vec::new();
    for path in collect_inputs(&args.rest) {
        let t = Instant::now();
        let (mono, rate, duration_s) = match oxitide_audio::automix2::decode_mono(&path) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("{}: {e}", path.display());
                continue;
            }
        };
        let feats = vocal::features(&mono, rate as f64);
        let name = map_name(&path).trim_end_matches(".map.json").to_string();
        let file = out.join(format!("{name}.vfeat.npy"));
        if let Err(e) = write_npy(&file, feats.frames, vocal::MEL, &feats.data) {
            eprintln!("{}: {e}", file.display());
            continue;
        }
        index.push(format!(
            "{name}\t{}\t{duration_s:.3}\t{}\t{rate}",
            path.display(),
            feats.frames
        ));
        eprintln!("{name}: {} frames in {:.1?}", feats.frames, t.elapsed());
    }
    let _ = std::fs::write(out.join("index.tsv"), index.join("\n") + "\n");
    ExitCode::SUCCESS
}

/// A float32 `.npy` (format 1.0) of `rows × cols`, row-major.
fn write_npy(path: &Path, rows: usize, cols: usize, data: &[f32]) -> std::io::Result<()> {
    let dict = format!("{{'descr': '<f4', 'fortran_order': False, 'shape': ({rows}, {cols}), }}");
    // Magic, version and length (10 bytes), the dict, padding and a newline:
    // a multiple of 64 bytes in all.
    let pad = (64 - (10 + dict.len() + 1) % 64) % 64;
    let header = format!("{dict}{}\n", " ".repeat(pad));
    let mut bytes = Vec::with_capacity(10 + header.len() + data.len() * 4);
    bytes.extend_from_slice(b"\x93NUMPY\x01\x00");
    bytes.extend_from_slice(&(header.len() as u16).to_le_bytes());
    bytes.extend_from_slice(header.as_bytes());
    for v in data {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(path, bytes)
}
