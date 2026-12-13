"""Teacher labels for AutoMix2's vocal detector (plan C3).

For each track in a lab `vfeatures` index, decodes it with ffmpeg (44.1 kHz
stereo float), separates the vocals with HTDemucs (Rouard, Massa, Défossez
2023; MIT; runs on this machine's CPU) and writes, per 20 ms frame aligned
with the Rust features (frame k is centred on k / 50 s), the level of the
vocal stem and of the mix in dBFS (40 ms windows). Only excerpts are
separated, the start, middle and end of the track (where transitions happen
and a sample of the rest), to save time; frames outside them are NaN.

Run with the research venv (torch, demucs):
  scripts/automix2/.venv/Scripts/python.exe -I scripts/automix2/vocal_teacher.py \
      --index lab-out/vocal/feat/index.tsv --out lab-out/vocal/teacher [--limit N]

Writes <out>/<name>.teacher.npz (vocal_db, mix_db) per track; skips tracks
already done, so it can be stopped and restarted.
"""

import argparse
import os
import subprocess
import sys
import time

os.environ.setdefault("HF_HUB_DISABLE_TELEMETRY", "1")
os.environ.setdefault("HF_HUB_DISABLE_IMPLICIT_TOKEN", "1")

import numpy as np
import torch
from demucs.apply import apply_model
from demucs.pretrained import get_model

RATE = 44_100
FPS = 50
WIN_S = 0.04
EXCERPT_S = 50.0
MARGIN_S = 2.0


def decode(path):
    """The whole file as float32 (n, 2) at 44.1 kHz, through ffmpeg."""
    out = subprocess.run(
        ["ffmpeg", "-v", "error", "-nostdin", "-i", path, "-f", "f32le", "-ac", "2",
         "-ar", str(RATE), "-"],
        capture_output=True, check=True)
    return np.frombuffer(out.stdout, dtype=np.float32).reshape(-1, 2)


def excerpts(duration, length=EXCERPT_S):
    """(start, end) seconds of the excerpts to separate."""
    if duration <= 3 * length:
        return [(0.0, duration)]
    mid = duration / 2
    return [(0.0, length), (mid - length / 2, mid + length / 2), (duration - length, duration)]


def separate_vocals(model, wav):
    """The vocal stem of `wav` (n, 2)."""
    x = torch.from_numpy(np.ascontiguousarray(wav.T))
    ref = x.mean(0)
    mean, std = ref.mean(), ref.std() + 1e-8
    x = (x - mean) / std
    with torch.no_grad():
        sources = apply_model(model, x[None], shifts=0, split=True, overlap=0.25,
                              progress=False, device="cpu")[0]
    sources = sources * std + mean
    return sources[model.sources.index("vocals")].numpy().T


def frame_db(wav, frames, offset_s):
    """Level (dBFS, mean of the channels' power) in 40 ms windows centred on
    each frame time k / FPS, for `wav` starting at `offset_s`."""
    power = (wav.astype(np.float64) ** 2).mean(axis=1)
    csum = np.concatenate([[0.0], np.cumsum(power)])
    half = int(WIN_S * RATE / 2)
    out = np.full(len(frames), np.nan, dtype=np.float32)
    for i, k in enumerate(frames):
        c = int(round((k / FPS - offset_s) * RATE))
        a, b = max(0, c - half), min(len(power), c + half)
        if b > a:
            out[i] = 10 * np.log10(csum[b] - csum[a] + 1e-20) - 10 * np.log10(b - a)
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--index", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--limit", type=int, default=0)
    ap.add_argument("--threads", type=int, default=0)
    ap.add_argument("--shard", default="0/1", help="i/n: every n-th track from the i-th")
    ap.add_argument("--excerpt-s", type=float, default=EXCERPT_S)
    args = ap.parse_args()
    # Logs are usually redirected to files, whose default Windows code page
    # cannot print every track name (a Japanese title once killed a worker).
    for stream in (sys.stdout, sys.stderr):
        stream.reconfigure(encoding="utf-8", errors="replace")
    if args.threads:
        torch.set_num_threads(args.threads)
    shard, shards = (int(v) for v in args.shard.split("/"))
    os.makedirs(args.out, exist_ok=True)
    rows = [line.rstrip("\n").split("\t") for line in open(args.index, encoding="utf-8")
            if line.strip()][shard::shards]
    model = get_model("htdemucs")
    model.eval()
    done = 0
    for name, path, duration, frames, _rate in rows:
        target = os.path.join(args.out, f"{name}.teacher.npz")
        if os.path.exists(target):
            continue
        if args.limit and done >= args.limit:
            break
        t0 = time.time()
        try:
            wav = decode(path)
        except subprocess.CalledProcessError as e:
            print(f"{name}: ffmpeg failed: {e.stderr[:200]!r}", file=sys.stderr)
            continue
        n_frames = int(frames)
        vocal_db = np.full(n_frames, np.nan, dtype=np.float32)
        mix_db = np.full(n_frames, np.nan, dtype=np.float32)
        audio_s = 0.0
        for start, end in excerpts(len(wav) / RATE, args.excerpt_s):
            a = max(0.0, start - MARGIN_S)
            b = min(len(wav) / RATE, end + MARGIN_S)
            seg = wav[int(a * RATE):int(b * RATE)]
            if len(seg) < RATE:
                continue
            vocals = separate_vocals(model, seg)
            audio_s += len(seg) / RATE
            ks = np.arange(int(np.ceil(start * FPS)), min(n_frames, int(end * FPS) + 1))
            vocal_db[ks] = frame_db(vocals, ks, a)
            mix_db[ks] = frame_db(seg, ks, a)
        # Written aside and renamed, so a stop mid-write leaves no file that
        # a restart would take as done.
        part = os.path.join(args.out, f"{name}.part.npz")
        np.savez_compressed(part, vocal_db=vocal_db, mix_db=mix_db)
        os.replace(part, target)
        done += 1
        took = time.time() - t0
        print(f"{name}: {audio_s:.0f}s of audio in {took:.1f}s "
              f"({audio_s / max(took, 1e-3):.1f}x)", flush=True)


if __name__ == "__main__":
    main()
