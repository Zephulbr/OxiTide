"""Train AutoMix2's vocal detector (plan C3) from the teacher's labels.

Inputs: the lab's `vfeatures` output (<name>.vfeat.npy, index.tsv), the
teacher's <name>.teacher.npz (vocal_db, mix_db per 20 ms frame) and the split
from vocal_set.py (set.tsv: path, group, split; by artist).

A frame is "vocal" when the vocal stem is within --rel-db of the mix and above
--abs-db dBFS (soft labels around both). The network is small and fully
convolutional over time (a 2-D front end over the mel bands, then dilated 1-D
convolutions; about ±0.7 s of context), so the maps run it over a whole track
in one pass on rten. It trains on 5 s crops with context either side, scored
on the crop only, as the maps run it.

  scripts/automix2/.venv/Scripts/python.exe -I scripts/automix2/train_vocal.py \
      --feat lab-out/vocal/feat --teacher lab-out/vocal/teacher \
      --set lab-out/vocal/set.tsv --out lab-out/vocal/model

Writes vocal.onnx, vocal.pt (the PyTorch weights), reference.json (a fixed
input and the network's logits, for the Rust test that checks rten reads the
model as PyTorch does) and report.md (frame and half-second accuracy on the
validation and test artists, against the teacher).
"""

import argparse
import json
import os
import time

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F

MEL = 64
FPS = 50
CROP = 256
CONTEXT = 48


class VocalNet(nn.Module):
    def __init__(self, width=48):
        super().__init__()

        def block2d(cin, cout):
            return nn.Sequential(nn.Conv2d(cin, cout, 3, padding=1), nn.BatchNorm2d(cout),
                                 nn.ReLU(), nn.MaxPool2d((2, 1)))

        def block1d(cin, cout, dilation):
            return nn.Sequential(
                nn.Conv1d(cin, cout, 5, padding=2 * dilation, dilation=dilation),
                nn.BatchNorm1d(cout), nn.ReLU())

        self.front = nn.Sequential(block2d(1, 8), block2d(8, 16), block2d(16, 16))
        self.time = nn.Sequential(block1d(16 * (MEL // 8), width, 1), block1d(width, width, 2),
                                  block1d(width, width, 4), block1d(width, width, 8),
                                  nn.Conv1d(width, 1, 1))

    def forward(self, x):
        # x: [batch, 1, MEL, frames] -> logits [batch, frames]
        h = self.front(x)
        h = torch.flatten(h, 1, 2)
        return self.time(h)[:, 0, :]


def labels(vocal_db, mix_db, rel_db, abs_db):
    """Soft vocal labels and the frames that have one."""
    valid = ~(np.isnan(vocal_db) | np.isnan(mix_db))
    v = np.nan_to_num(vocal_db, nan=-120.0)
    m = np.nan_to_num(mix_db, nan=-120.0)
    rel = 1 / (1 + np.exp(-(v - m - rel_db) / 1.5))
    loud = 1 / (1 + np.exp(-(v - abs_db) / 2.0))
    return (rel * loud).astype(np.float32), valid


def load(args):
    split_of = {}
    for line in open(args.set, encoding="utf-8"):
        if line.strip():
            path, _group, split = line.rstrip("\n").split("\t")
            split_of[os.path.normcase(os.path.abspath(path))] = split
    tracks = {"train": [], "val": [], "test": []}
    for feat in args.feat.split(","):
        for line in open(os.path.join(feat, "index.tsv"), encoding="utf-8"):
            if not line.strip():
                continue
            name, path, _dur, _frames, _rate = line.rstrip("\n").split("\t")
            teacher = os.path.join(args.teacher, f"{name}.teacher.npz")
            split = split_of.get(os.path.normcase(os.path.abspath(path)))
            if split is None or not os.path.exists(teacher):
                continue
            x = np.load(os.path.join(feat, f"{name}.vfeat.npy"))
            t = np.load(teacher)
            n = min(len(x), len(t["vocal_db"]))
            y, valid = labels(t["vocal_db"][:n], t["mix_db"][:n], args.rel_db, args.abs_db)
            source = "cc" if "jamendo" in path.lower() else "owner"
            tracks[split].append({"name": name, "x": x[:n].T.copy(), "y": y, "valid": valid,
                                  "source": source})
    return tracks


def crops(track_list, rng, batch):
    """A batch of crops (with context) inside labelled frames."""
    xs, ys, ms = [], [], []
    while len(xs) < batch:
        tr = track_list[rng.integers(len(track_list))]
        idx = np.flatnonzero(tr["valid"])
        if len(idx) < CROP:
            continue
        s = int(idx[rng.integers(len(idx))]) - CROP // 2
        s = max(0, min(s, tr["x"].shape[1] - CROP))
        a, b = s - CONTEXT, s + CROP + CONTEXT
        x = np.zeros((MEL, b - a), dtype=np.float32)
        x[:] = (-80 + 40) / 20  # the feature floor, as silence would read
        lo, hi = max(a, 0), min(b, tr["x"].shape[1])
        x[:, lo - a:hi - a] = tr["x"][:, lo:hi]
        shift = int(rng.integers(-2, 3))
        if shift:
            x = np.roll(x, shift, axis=0)
            if shift > 0:
                x[:shift] = x[shift]
            else:
                x[shift:] = x[shift - 1]
        xs.append(x)
        ys.append(tr["y"][s:s + CROP])
        ms.append(tr["valid"][s:s + CROP].astype(np.float32))
    return (torch.from_numpy(np.stack(xs))[:, None], torch.from_numpy(np.stack(ys)),
            torch.from_numpy(np.stack(ms)))


def predict(model, x):
    """Probabilities for a whole track's features [MEL, frames]."""
    with torch.no_grad():
        return torch.sigmoid(model(torch.from_numpy(x)[None, None]))[0].numpy()


def evaluate(model, track_list):
    """Frame and half-second accuracy against the teacher (labels > 0.5)."""
    model.eval()
    hits = total = seg_hits = seg_total = 0
    tp = fp = fn = 0
    for tr in track_list:
        p = predict(model, tr["x"])
        v = tr["valid"]
        y = tr["y"] > 0.5
        q = p > 0.5
        hits += int(((q == y) & v).sum())
        total += int(v.sum())
        tp += int((q & y & v).sum())
        fp += int((q & ~y & v).sum())
        fn += int((~q & y & v).sum())
        for k in range(0, len(p) - 25, 25):
            if v[k:k + 25].all():
                seg_hits += int((p[k:k + 25].mean() > 0.5) == (tr["y"][k:k + 25].mean() > 0.5))
                seg_total += 1
    model.train()
    prec = tp / max(tp + fp, 1)
    rec = tp / max(tp + fn, 1)
    return {"frames": total, "frame_acc": hits / max(total, 1),
            "half_s_acc": seg_hits / max(seg_total, 1),
            "precision": prec, "recall": rec, "f1": 2 * prec * rec / max(prec + rec, 1e-9),
            "vocal_share": (tp + fn) / max(total, 1)}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--feat", required=True)
    ap.add_argument("--teacher", required=True)
    ap.add_argument("--set", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--rel-db", type=float, default=-12.0)
    ap.add_argument("--abs-db", type=float, default=-50.0)
    ap.add_argument("--steps", type=int, default=4000)
    ap.add_argument("--batch", type=int, default=32)
    ap.add_argument("--width", type=int, default=48)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--threads", type=int, default=0)
    args = ap.parse_args()
    if args.threads:
        torch.set_num_threads(args.threads)
    torch.manual_seed(args.seed)
    rng = np.random.default_rng(args.seed)
    os.makedirs(args.out, exist_ok=True)

    tracks = load(args)
    print({k: len(v) for k, v in tracks.items()}, flush=True)
    model = VocalNet(args.width)
    params = sum(p.numel() for p in model.parameters())
    opt = torch.optim.AdamW(model.parameters(), lr=2e-3, weight_decay=1e-4)
    sched = torch.optim.lr_scheduler.OneCycleLR(opt, max_lr=2e-3, total_steps=args.steps)
    best, best_state, history = -1.0, None, []
    t0 = time.time()
    for step in range(1, args.steps + 1):
        x, y, m = crops(tracks["train"], rng, args.batch)
        logits = model(x)[:, CONTEXT:CONTEXT + CROP]
        loss = (F.binary_cross_entropy_with_logits(logits, y, reduction="none") * m).sum() \
            / m.sum().clamp(min=1)
        opt.zero_grad()
        loss.backward()
        opt.step()
        sched.step()
        if step % 250 == 0 or step == args.steps:
            val = evaluate(model, tracks["val"])
            history.append({"step": step, "loss": float(loss), **val})
            print(f"step {step} loss {float(loss):.4f} val frame {val['frame_acc']:.3f} "
                  f"half-s {val['half_s_acc']:.3f} f1 {val['f1']:.3f} "
                  f"({time.time() - t0:.0f}s)", flush=True)
            if val["frame_acc"] > best:
                best = val["frame_acc"]
                best_state = {k: v.clone() for k, v in model.state_dict().items()}
    model.load_state_dict(best_state)
    model.eval()
    results = {}
    for split in ("train", "val", "test"):
        results[split] = evaluate(model, tracks[split])
        for source in ("owner", "cc"):
            subset = [t for t in tracks[split] if t["source"] == source]
            if split != "train" and subset:
                results[f"{split}, {source} ({len(subset)})"] = evaluate(model, subset)

    # Export, and a fixed input with its logits for the Rust test. In eval
    # mode: `evaluate` leaves the model training, and a training-mode forward
    # pass normalises with the batch's own statistics (the first trained
    # network's reference was computed so and missed rten by up to 6 logits).
    model.eval()
    torch.save(model.state_dict(), os.path.join(args.out, "vocal.pt"))
    onnx_path = os.path.join(args.out, "vocal.onnx")
    dummy = torch.zeros(1, 1, MEL, 200)
    torch.onnx.export(model, dummy, onnx_path, input_names=["mel"], output_names=["logits"],
                      dynamic_axes={"mel": {3: "frames"}, "logits": {1: "frames"}},
                      opset_version=17, dynamo=False)
    k = np.arange(MEL)[:, None]
    f = np.arange(120)[None, :]
    ref_x = (np.sin(0.37 * k + 0.11 * f) * np.cos(0.05 * f) * 1.5).astype(np.float32)
    with torch.no_grad():
        ref_y = model(torch.from_numpy(ref_x)[None, None])[0].numpy()
    with open(os.path.join(args.out, "reference.json"), "w") as fh:
        json.dump({"frames": 120, "logits": [round(float(v), 6) for v in ref_y]}, fh)

    with open(os.path.join(args.out, "report.md"), "w", encoding="utf-8") as fh:
        fh.write("# Vocal detector (C3): training report\n\n")
        fh.write(f"- Tracks: train {len(tracks['train'])}, val {len(tracks['val'])}, "
                 f"test {len(tracks['test'])} (split by artist)\n")
        fh.write(f"- Labels: vocal stem within {args.rel_db} dB of the mix and above "
                 f"{args.abs_db} dBFS (HTDemucs)\n")
        fh.write(f"- Network: {params} parameters; {args.steps} steps of {args.batch} crops; "
                 f"{time.time() - t0:.0f} s\n\n")
        fh.write("| split | frames | vocal share | frame acc | half-s acc | precision | "
                 "recall | F1 |\n|---|---|---|---|---|---|---|---|\n")
        for split, r in results.items():
            fh.write(f"| {split} | {r['frames']} | {r['vocal_share']:.2f} | "
                     f"{r['frame_acc']:.3f} | {r['half_s_acc']:.3f} | {r['precision']:.3f} | "
                     f"{r['recall']:.3f} | {r['f1']:.3f} |\n")
        fh.write("\n## Validation during training\n\n| step | loss | frame acc | F1 |\n"
                 "|---|---|---|---|\n")
        for h in history:
            fh.write(f"| {h['step']} | {h['loss']:.4f} | {h['frame_acc']:.3f} | "
                     f"{h['f1']:.3f} |\n")
    print(json.dumps(results, indent=1))


if __name__ == "__main__":
    main()
