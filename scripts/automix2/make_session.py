"""Build a blind listening session from AutoMix2 lab runs (research tool).

Usage:
  python -I make_session.py --runs <run dir>[,<run dir>...] --out <session dir>
      [--systems cut,v1-owner,am2-subtle,am2-balanced,am2-bold]
      [--pages 16] [--repeats 3] [--seed 1] [--title "..."] [--only-pairs 3,7,12]

Each run dir holds a lab `render --wav 1` output (scores.json and
p<NNN>-<system>.wav). A page is one song pair: every listed system's version
of it, shuffled under letters. Systems whose renders are identical share one
clip. `--repeats` pages come back later in the session under new clip ids
(hidden repeats, to measure how consistent the ratings are).

Writes, under the session dir:
  session.json  what the rating page sees (pages and clip ids only)
  key.json      what each clip is (pair, systems, transition times, scores);
                never served
  clips/*.flac  48 kHz 24-bit excerpts: 8 s before the first touch of the
                outgoing track to 10 s after the overlap ends
"""
import argparse
import hashlib
import json
import os
import random
import secrets
import shutil
import subprocess
import sys

# Every lab render touches the outgoing track first at this render time.
CONTEXT_S = 20.0
LEAD_S = 8.0
TAIL_S = 10.0
FADE_IN_S = 0.3
FADE_OUT_S = 1.0


def load_runs(dirs):
    """(pair, system) -> (wav path, score row) over every run."""
    found = {}
    for d in dirs:
        rows = json.load(open(os.path.join(d, "scores.json"), encoding="utf-8"))
        for r in rows:
            wav = os.path.join(d, f"p{r['pair']:03d}-{r['system']}.wav")
            if os.path.exists(wav):
                found[(r["pair"], r["system"])] = (wav, r)
    return found


def file_hash(path):
    h = hashlib.sha1()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def wav_seconds(path):
    """Duration of a lab WAV (float32, plain RIFF header)."""
    with open(path, "rb") as f:
        head = f.read(64)
    channels = int.from_bytes(head[22:24], "little")
    rate = int.from_bytes(head[24:28], "little")
    bits = int.from_bytes(head[34:36], "little")
    data = os.path.getsize(path) - 44
    return data / (channels * rate * bits / 8)


def encode(src, dst, start, end):
    dur = end - start
    fade = f"afade=t=in:d={FADE_IN_S},afade=t=out:st={max(dur - FADE_OUT_S, 0):.3f}:d={FADE_OUT_S}"
    cmd = ["ffmpeg", "-v", "error", "-y", "-ss", f"{start:.3f}", "-to", f"{end:.3f}",
           "-i", src, "-af", fade, "-ar", "48000", "-c:a", "flac",
           "-sample_fmt", "s32", "-bits_per_raw_sample", "24", dst]
    subprocess.run(cmd, check=True)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--systems", default="cut,v1-owner,am2-subtle,am2-balanced,am2-bold")
    ap.add_argument("--pages", type=int, default=16)
    ap.add_argument("--repeats", type=int, default=3)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--title", default="AutoMix2 listening session")
    ap.add_argument("--only-pairs", default="",
                    help="comma-separated pair numbers to draw the pages from")
    args = ap.parse_args()

    systems = args.systems.split(",")
    found = load_runs(args.runs.split(","))
    pairs = sorted({p for (p, _) in found})
    if args.only_pairs:
        allowed = {int(p) for p in args.only_pairs.split(",")}
        pairs = [p for p in pairs if p in allowed]
    complete = [p for p in pairs if all((p, s) in found for s in systems)]
    if not complete:
        sys.exit("no pair has every system rendered")
    rng = random.Random(args.seed)
    chosen = rng.sample(complete, min(args.pages, len(complete)))

    if os.path.exists(args.out):
        sys.exit(f"{args.out} exists; pick a new session dir")
    clips_dir = os.path.join(args.out, "clips")
    os.makedirs(clips_dir)

    # Hidden repeats: copies of some pages, placed in the second half and at
    # least 5 pages after the original (skipped when the session is too short).
    order = list(chosen)
    # Only pages early enough to come back 5 or more pages later.
    placeable = chosen[: max(0, len(chosen) - 5)]
    for p in rng.sample(placeable, min(args.repeats, len(placeable))):
        for _ in range(100):
            at = rng.randint(len(order) // 2, len(order))
            if at - order.index(p) >= 5:
                order.insert(at, p)
                break

    session_pages, key_pages, key_clips = [], [], {}
    seen_first = {}
    for page_no, pair in enumerate(order):
        # Identical renders become one clip.
        by_hash = {}
        for s in systems:
            wav, row = found[(pair, s)]
            by_hash.setdefault(file_hash(wav), []).append((s, wav, row))
        versions = list(by_hash.values())
        rng.shuffle(versions)
        page_clips = []
        for group in versions:
            s0, wav, row = group[0]
            clip_id = secrets.token_hex(4)
            total = wav_seconds(wav)
            start = max(CONTEXT_S - LEAD_S, 0.0)
            end = min(row["overlap"][1] + TAIL_S, total)
            dst = os.path.join(clips_dir, f"{clip_id}.flac")
            encode(wav, dst, start, end)
            page_clips.append({"id": clip_id, "url": f"clips/{clip_id}.flac", "dur": round(end - start, 3)})
            key_clips[clip_id] = {
                "page": page_no,
                "pair": pair,
                "systems": [g[0] for g in group],
                "a": row["a"],
                "b": row["b"],
                # Clip time of the first touch and of the overlap.
                "touch_s": CONTEXT_S - start,
                "overlap": [row["overlap"][0] - start, row["overlap"][1] - start],
                "note": row["note"],
                "score": row["score"],
            }
        first = seen_first.setdefault(pair, page_no)
        session_pages.append({"clips": page_clips})
        key_pages.append({"pair": pair, "a": found[(pair, systems[0])][1]["a"],
                          "b": found[(pair, systems[0])][1]["b"],
                          "repeat_of": first if first != page_no else None})
        print(f"page {page_no + 1}/{len(order)}: pair {pair}, {len(page_clips)} clips"
              + (f" (repeat of page {first + 1})" if first != page_no else ""))

    sid = os.path.basename(os.path.normpath(args.out))
    with open(os.path.join(args.out, "session.json"), "w", encoding="utf-8") as f:
        json.dump({"id": sid, "title": args.title, "pages": session_pages}, f, indent=1)
    with open(os.path.join(args.out, "key.json"), "w", encoding="utf-8") as f:
        json.dump({"id": sid, "systems": systems, "runs": args.runs.split(","),
                   "pages": key_pages, "clips": key_clips}, f, indent=1)
    print(f"{len(order)} pages, {len(key_clips)} clips in {args.out}")


if __name__ == "__main__":
    if shutil.which("ffmpeg") is None:
        sys.exit("ffmpeg is not on PATH")
    main()
