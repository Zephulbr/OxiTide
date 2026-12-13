"""Plan A3: AutoMix2's beats (the Rust port of Beat This! on rten, as stored in
the lab's maps) against the official PyTorch Beat This! (Foscarin, Schlüter,
Widmer 2024; checkpoint final0, minimal post-processing, no DBN).

For each track: beat and downbeat F-measure at ±70 ms (the usual tolerance),
and, for the beats matched within it, the offset of the map's beat from the
reference's (median and 95th percentile of |offset|, in ms). The maps' beats
are refined between frames and smoothed inside regular runs (map.rs), so a few
ms of difference are by design; large ones would be a porting error.

  scripts/automix2/.venv/Scripts/python.exe -I scripts/automix2/compare_beats.py \
      --maps lab-out/maps-lib,lab-out/maps-tidal --list lab-out/vocal/list.txt \
      --limit 40 --out lab-out/beats-a3.md
"""

import argparse
import json
import os
import random
import subprocess

import numpy as np
from beat_this.inference import Audio2Beats

TOL = 0.07


def map_name(path):
    """The lab's map file name for a path (main.rs `map_name`)."""
    stem = os.path.splitext(os.path.basename(path))[0]
    stem = "".join(c if (c.isalnum() or c == "-") else "_" for c in stem)[:60]
    h = 0xCBF29CE484222325
    for b in path.encode("utf-8"):
        h ^= b
        h = (h * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return f"{stem}-{h & 0xFFFFFFFF:08x}.map.json"


def decode(path, rate=44_100):
    out = subprocess.run(["ffmpeg", "-v", "error", "-nostdin", "-i", path, "-f", "f32le",
                          "-ac", "1", "-ar", str(rate), "-"], capture_output=True, check=True)
    return np.frombuffer(out.stdout, dtype=np.float32)


def match(est, ref):
    """Greedy one-to-one matching within TOL: (F-measure, offsets est − ref)."""
    est, ref = np.asarray(est), np.asarray(ref)
    if len(est) == 0 or len(ref) == 0:
        return 0.0, np.array([])
    used = np.zeros(len(est), dtype=bool)
    offsets = []
    for r in ref:
        i = int(np.searchsorted(est, r))
        best, best_d = None, TOL
        for j in (i - 1, i):
            if 0 <= j < len(est) and not used[j] and abs(est[j] - r) <= best_d:
                best, best_d = j, abs(est[j] - r)
        if best is not None:
            used[best] = True
            offsets.append(est[best] - r)
    tp = len(offsets)
    p, rcl = tp / len(est), tp / len(ref)
    return (2 * p * rcl / (p + rcl) if tp else 0.0), np.array(offsets)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--maps", required=True)
    ap.add_argument("--list", required=True)
    ap.add_argument("--limit", type=int, default=40)
    ap.add_argument("--seed", type=int, default=3)
    ap.add_argument("--out", required=True)
    args = ap.parse_args()
    dirs = args.maps.split(",")
    paths = [line.strip() for line in open(args.list, encoding="utf-8-sig") if line.strip()]
    found = []
    for p in paths:
        for d in dirs:
            f = os.path.join(d, map_name(p))
            if os.path.exists(f) and os.path.exists(p):
                found.append((p, f))
                break
    random.Random(args.seed).shuffle(found)
    found = found[: args.limit]
    a2b = Audio2Beats(checkpoint_path="final0", device="cpu", dbn=False)
    rows = []
    for path, mapfile in found:
        m = json.load(open(mapfile, encoding="utf-8"))
        units = [u for u in m["units"] if u["real"]]
        est_b = [u["t"] for u in units]
        est_d = [u["t"] for u in units if u["downbeat"]]
        ref_b, ref_d = a2b(decode(path), 44_100)
        fb, off = match(est_b, ref_b)
        fd, _ = match(est_d, ref_d)
        a = np.abs(off) * 1000
        rows.append((os.path.basename(path), m["tempo_bpm"], len(ref_b), fb, fd,
                     float(np.median(off) * 1000) if len(off) else float("nan"),
                     float(np.median(a)) if len(a) else float("nan"),
                     float(np.percentile(a, 95)) if len(a) else float("nan")))
        print(f"{rows[-1][0][:40]:40s} F {fb:.3f} dF {fd:.3f} med {rows[-1][5]:+.1f} ms "
              f"|med| {rows[-1][6]:.1f} p95 {rows[-1][7]:.1f}", flush=True)
    fb = np.array([r[3] for r in rows])
    fd = np.array([r[4] for r in rows])
    med = np.array([r[6] for r in rows])
    p95 = np.array([r[7] for r in rows])
    with open(args.out, "w", encoding="utf-8") as fh:
        fh.write("# A3: map beats vs the official Beat This! (final0, PyTorch)\n\n")
        fh.write(f"{len(rows)} tracks. Beat F (±70 ms): mean {fb.mean():.3f}, min {fb.min():.3f}; "
                 f"downbeat F: mean {fd.mean():.3f}, min {fd.min():.3f}. Matched beats' "
                 f"|offset|: median of medians {np.median(med):.1f} ms, worst track p95 "
                 f"{p95.max():.1f} ms.\n\n")
        fh.write("| track | BPM | ref beats | beat F | downbeat F | median offset ms | "
                 "median abs ms | p95 abs ms |\n|---|---|---|---|---|---|---|---|\n")
        for r in sorted(rows, key=lambda r: r[3]):
            fh.write(f"| {r[0]} | {r[1]:.0f} | {r[2]} | {r[3]:.3f} | {r[4]:.3f} | {r[5]:+.1f} | "
                     f"{r[6]:.1f} | {r[7]:.1f} |\n")
    print(f"beat F mean {fb.mean():.3f} min {fb.min():.3f}; downbeat F mean {fd.mean():.3f}")


if __name__ == "__main__":
    main()
