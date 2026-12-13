"""Summarise an AutoMix2 lab run (scores.csv) per system (research tool).

Usage: python -I summarize.py [--common] <scores.csv> [more.csv ...]

--common keeps only the pairs every system rendered.

Prints, per system: mean and median composite, how often it is the pair's
best, and the mean of every scorecard term; then a pairwise win table.
"""
import csv
import statistics as st
import sys
from collections import defaultdict

TERMS = ["loud_dip_lu", "loud_bump_lu", "energy_hole_s", "low_clash_s", "flam",
         "beat_phase_ms", "roughness_x", "vocal_clash_s", "novelty_ratio", "jerk_ratio",
         "clip_share", "cut_s", "stretch_cost", "overlap_s"]


def num(v):
    try:
        return float(v)
    except (TypeError, ValueError):
        return None


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    common = "--common" in sys.argv[1:]
    rows = []
    for path in args:
        rows += list(csv.DictReader(open(path, encoding="utf-8")))
    if common:
        # Only the pairs every system rendered, so the means compare alike.
        every = {r["system"] for r in rows}
        have = defaultdict(set)
        for r in rows:
            have[(r["a"], r["b"])].add(r["system"])
        rows = [r for r in rows if have[(r["a"], r["b"])] == every]
    by_sys = defaultdict(list)
    by_pair = defaultdict(dict)
    for r in rows:
        by_sys[r["system"]].append(r)
        by_pair[(r["a"], r["b"])][r["system"]] = num(r["composite"])
    systems = sorted(by_sys)
    best = defaultdict(int)
    for scores in by_pair.values():
        if scores:
            best[max(scores, key=lambda s: scores[s])] += 1
    print(f"{len(by_pair)} pairs, systems: {', '.join(systems)}\n")
    head = f"{'system':<14}{'mean':>7}{'median':>8}{'best':>6}"
    print(head + "".join(f"{t[:11]:>12}" for t in TERMS))
    for s in systems:
        rs = by_sys[s]
        comp = [num(r["composite"]) for r in rs]
        line = f"{s:<14}{st.mean(comp):7.1f}{st.median(comp):8.1f}{best[s]:6d}"
        for t in TERMS:
            vals = [num(r.get(t)) for r in rs if num(r.get(t)) is not None]
            line += f"{(st.mean(vals) if vals else float('nan')):12.3f}"
        print(line)
    print("\npairwise: row beats column (share of pairs)")
    print(f"{'':<14}" + "".join(f"{s[:12]:>13}" for s in systems))
    for a in systems:
        line = f"{a:<14}"
        for b in systems:
            if a == b:
                line += f"{'-':>13}"
                continue
            both = [(p[a], p[b]) for p in by_pair.values() if a in p and b in p]
            wins = sum(1 for x, y in both if x > y)
            line += f"{(wins / len(both) if both else 0):13.2f}"
        print(line)


if __name__ == "__main__":
    main()
