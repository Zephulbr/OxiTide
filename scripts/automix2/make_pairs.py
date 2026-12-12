"""Make transition pairs for the AutoMix2 lab (research tool, never shipped).

Pairs mimic a shuffled queue: A and B from different albums (same-album
pairs play gapless anyway), drawn so every genre of the library shows up.

Usage:
  python -I make_pairs.py <library_profile.csv> <out.tsv> [--count 40] [--seed 1]
      [--cache <tidal cache dir>] [--cache-count 10]

library_profile.csv comes from profile_library.py.
"""
import argparse
import csv
import random
from collections import defaultdict
from pathlib import Path


def genre_bucket(genre: str) -> str:
    g = (genre or "").lower()
    for key, bucket in [
        ("metal", "metal"),
        ("punk", "punk"),
        ("psych", "psych"),
        ("progressive", "prog"),
        ("space", "prog"),
        ("hard rock", "hard rock"),
        ("rock", "rock"),
        ("pop", "pop"),
        ("dance", "dance"),
        ("film", "film"),
    ]:
        if key in g:
            return bucket
    return "other"


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("profile")
    ap.add_argument("out")
    ap.add_argument("--count", type=int, default=40)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--cache")
    ap.add_argument("--cache-count", type=int, default=10)
    args = ap.parse_args()

    rng = random.Random(args.seed)
    rows = [r for r in csv.DictReader(open(args.profile, encoding="utf-8"))
            if float(r.get("duration_s") or 0) >= 60]
    by_bucket = defaultdict(list)
    for r in rows:
        by_bucket[genre_bucket(r["genre"])].append(r)
    buckets = sorted(by_bucket)
    pairs = []
    seen = set()
    attempts = 0
    while len(pairs) < args.count and attempts < args.count * 50:
        attempts += 1
        # Round-robin over genres for A; B from anywhere (a shuffled queue).
        bucket = buckets[len(pairs) % len(buckets)]
        a = rng.choice(by_bucket[bucket])
        b = rng.choice(rows)
        if a["album"] == b["album"] or a["path"] == b["path"]:
            continue
        key = (a["path"], b["path"])
        if key in seen:
            continue
        seen.add(key)
        pairs.append((a["path"], b["path"],
                      f"{genre_bucket(a['genre'])} -> {genre_bucket(b['genre'])}"))
    if args.cache:
        files = sorted(Path(args.cache).glob("*.fmp4"))
        for _ in range(min(args.cache_count, len(files) // 2)):
            a, b = rng.sample(files, 2)
            pairs.append((str(a), str(b), "tidal -> tidal"))
    with open(args.out, "w", encoding="utf-8", newline="\n") as fh:
        fh.write("# a\tb\t(genres)\n")
        for a, b, note in pairs:
            fh.write(f"{a}\t{b}\t{note}\n")
    print(f"{len(pairs)} pairs -> {args.out}")


if __name__ == "__main__":
    main()
