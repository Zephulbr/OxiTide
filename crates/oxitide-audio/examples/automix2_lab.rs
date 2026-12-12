//! AutoMix2 lab (AM2-D15): offline analysis, rendering and scoring of
//! transitions. Dev-only; writes to the folders it is given, never to the app.
//!
//! ```text
//! cargo run -p oxitide-audio --release --example automix2_lab -- analyze \
//!     --models models/beat-this [--model small|full] --out lab-out/maps \
//!     <file|folder|@list.txt>...
//! ```

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use oxitide_audio::automix2::{analyze_path, BeatModel, ModelSize, TrackMap};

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

fn main() -> ExitCode {
    let mut raw = std::env::args().skip(1);
    let Some(cmd) = raw.next() else {
        return usage();
    };
    let args = Args::parse(raw);
    match cmd.as_str() {
        "analyze" => analyze(&args),
        _ => usage(),
    }
}
