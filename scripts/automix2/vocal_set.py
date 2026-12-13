"""Choose the tracks AutoMix2's vocal detector learns from (plan C3).

From the library profile (`profile_library.py`), at most --per-artist tracks
of each artist; every TIDAL cache entry present; and any extra folders (CC
music). Splits by group (the artist; a TIDAL entry or an extra file is its
own group), so a voice is never both learned and tested on.

  py -I scripts/automix2/vocal_set.py --profile lab-out/library_profile.csv \
      --tidal "<cache dir>" [--extra <folder>...] --out lab-out/vocal/set.tsv

Writes set.tsv (path, group, split) and, beside it, list.txt for the lab's
`vfeatures` (@list.txt).
"""

import argparse
import csv
import hashlib
import os
import random

AUDIO = (".flac", ".mp3", ".m4a", ".ogg", ".opus", ".wav", ".aiff", ".aif")


def split_of(group, val=0.15, test=0.15):
    """A stable split for a group name."""
    h = int(hashlib.sha1(group.encode("utf-8")).hexdigest()[:8], 16) / 0xFFFFFFFF
    return "test" if h < test else "val" if h < test + val else "train"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--profile", required=True)
    ap.add_argument("--tidal", default="")
    ap.add_argument("--extra", nargs="*", default=[])
    ap.add_argument("--per-artist", type=int, default=5)
    ap.add_argument("--min-s", type=float, default=60.0)
    ap.add_argument("--seed", type=int, default=7)
    ap.add_argument("--out", required=True)
    args = ap.parse_args()
    rng = random.Random(args.seed)

    by_artist = {}
    with open(args.profile, encoding="utf-8") as f:
        for row in csv.DictReader(f):
            if row.get("error") or not row.get("duration_s"):
                continue
            if float(row["duration_s"]) < args.min_s:
                continue
            by_artist.setdefault(row["artist"] or "?", []).append(row["path"])
    rows = []
    for artist, paths in sorted(by_artist.items()):
        for p in rng.sample(paths, min(args.per_artist, len(paths))):
            rows.append((p, f"artist:{artist}"))
    if args.tidal and os.path.isdir(args.tidal):
        for name in sorted(os.listdir(args.tidal)):
            if name.endswith(".fmp4"):
                rows.append((os.path.join(args.tidal, name), f"tidal:{name.split('-')[0]}"))
    for folder in args.extra:
        for root, _, files in os.walk(folder):
            for name in sorted(files):
                if name.lower().endswith(AUDIO):
                    path = os.path.join(root, name)
                    rows.append((path, f"extra:{os.path.relpath(path, folder)}"))

    os.makedirs(os.path.dirname(os.path.abspath(args.out)), exist_ok=True)
    with open(args.out, "w", encoding="utf-8", newline="") as f:
        for path, group in rows:
            f.write(f"{path}\t{group}\t{split_of(group)}\n")
    with open(os.path.join(os.path.dirname(os.path.abspath(args.out)), "list.txt"), "w",
              encoding="utf-8", newline="") as f:
        for path, _ in rows:
            f.write(path + "\n")
    counts = {}
    for _, group in rows:
        counts[split_of(group)] = counts.get(split_of(group), 0) + 1
    print(f"{len(rows)} tracks: {counts}")


if __name__ == "__main__":
    main()
