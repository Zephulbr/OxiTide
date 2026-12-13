"""Analyse a blind listening session and fit the scorecard's weights (research
tool, plan task C2).

Usage:
  python -I analyze_ratings.py <session dir> [--out report.md] [--weights weights.json]
  python -I analyze_ratings.py <session dir> --simulate [--seed 1]
      (dry run: writes ratings.jsonl from a simulated listener first)

Reads key.json and ratings.jsonl (the last record per clip counts). Reports:
per-system ratings and wins, the hidden repeats' consistency, when the change
was noticed ("mark the change", first listens only), how mixed each version
sounded (per system and per AutoMix2 recipe), ticked faults, how well
the hand-set composite ranks the versions on each page, and a fit of the
composite's term weights to the ratings: a pairwise logistic model on the
versions of each page, non-negative and pulled toward the hand weights,
checked page by page (leave one page out). Standard library only.
"""
import argparse
import json
import math
import os
import random
import statistics as st
from collections import defaultdict

# Mirrors score.rs: (name, weight, "clearly bad" level), in SCALE order.
SCALE = [
    ("loud_dip_lu", 1.0, 6.0),
    ("loud_bump_lu", 0.8, 4.0),
    ("energy_hole_s", 1.0, 1.0),
    ("low_clash_s", 0.8, 4.0),
    ("flam", 0.8, 0.5),
    ("roughness_x", 0.6, 0.15),
    ("vocal_clash_s", 1.0, 2.0),
    ("novelty_ratio", 0.8, 2.0),
    ("jerk_ratio", 0.4, 1.0),
    ("clip_share", 0.6, 0.01),
    ("cut_s", 0.5, 20.0),
    ("stretch_cost", 0.4, 4.0),
]
HAND = [w for _, w, _ in SCALE]


def penalties(score):
    """Capped relative penalties in SCALE order (as Scorecard::penalties)."""
    raw = {
        "loud_dip_lu": score.get("loud_dip_lu", 0.0),
        "loud_bump_lu": score.get("loud_bump_lu", 0.0),
        "energy_hole_s": score.get("energy_hole_s", 0.0),
        "low_clash_s": score.get("low_clash_s", 0.0),
        "flam": score.get("flam") or 0.0,
        "roughness_x": max(score.get("roughness_x", 0.0), 0.0),
        "vocal_clash_s": score.get("vocal_clash_s", 0.0),
        "novelty_ratio": max(score.get("novelty_ratio", 1.0) - 1.0, 0.0),
        "jerk_ratio": max(score.get("jerk_ratio", 1.0) - 1.0, 0.0),
        "clip_share": score.get("clip_share", 0.0),
        "cut_s": score.get("cut_s", 0.0),
        "stretch_cost": score.get("stretch_cost", 0.0),
    }
    return [min(raw[name] / bad, 2.0) for name, _, bad in SCALE]


def weighted_p(pens, weights):
    total = sum(weights) or 1.0
    return sum(w * p for w, p in zip(weights, pens)) / total


def composite(pens, weights):
    return 100.0 * math.exp(-1.5 * weighted_p(pens, weights))


def kendall(xs, ys):
    """Kendall's tau-b of two equal-length lists."""
    conc = disc = tx = ty = 0
    n = len(xs)
    for i in range(n):
        for j in range(i + 1, n):
            dx = (xs[i] > xs[j]) - (xs[i] < xs[j])
            dy = (ys[i] > ys[j]) - (ys[i] < ys[j])
            if dx == 0 and dy == 0:
                continue
            if dx == 0:
                tx += 1
            elif dy == 0:
                ty += 1
            elif dx == dy:
                conc += 1
            else:
                disc += 1
    denom = math.sqrt((conc + disc + tx) * (conc + disc + ty))
    return (conc - disc) / denom if denom else float("nan")


def ranks(v):
    order = sorted(range(len(v)), key=lambda i: v[i])
    r = [0.0] * len(v)
    i = 0
    while i < len(order):
        j = i
        while j + 1 < len(order) and v[order[j + 1]] == v[order[i]]:
            j += 1
        for k in range(i, j + 1):
            r[order[k]] = (i + j) / 2.0
        i = j + 1
    return r


def pearson(x, y):
    if len(x) < 3:
        return float("nan")
    mx, my = st.mean(x), st.mean(y)
    sx = math.sqrt(sum((a - mx) ** 2 for a in x))
    sy = math.sqrt(sum((b - my) ** 2 for b in y))
    return sum((a - mx) * (b - my) for a, b in zip(x, y)) / (sx * sy) if sx and sy else float("nan")


def spearman(x, y):
    return pearson(ranks(x), ranks(y))


def load(session):
    key = json.load(open(os.path.join(session, "key.json"), encoding="utf-8"))
    latest = {}
    path = os.path.join(session, "ratings.jsonl")
    if os.path.exists(path):
        for line in open(path, encoding="utf-8"):
            line = line.strip()
            if not line:
                continue
            r = json.loads(line)
            if r.get("kind") == "clip":
                latest[(r["page"], r["clip"])] = r
    rows = []
    for clip_id, k in key["clips"].items():
        r = latest.get((k["page"], clip_id))
        if not r or r.get("rating") is None:
            continue
        rows.append({
            "page": k["page"], "pair": k["pair"], "clip": clip_id, "systems": k["systems"],
            "repeat_of": key["pages"][k["page"]]["repeat_of"], "rating": float(r["rating"]),
            "feel": r.get("feel"), "recipe": recipe_of(k.get("note", "")),
            "faults": r.get("faults", []), "marks": r.get("marks", []), "touch_s": k["touch_s"],
            "overlap": k["overlap"], "pens": penalties(k["score"]),
            "composite": k["score"].get("composite", 0.0),
        })
    return key, rows


# "How mixed did it sound?" (the page's second question), as a number.
FEEL = {"fade": 0, "part": 1, "mixed": 2}
RECIPES = ("phrase_blend", "cut_on_the_one", "echo_out", "filter_handoff", "beat_segue", "long_fade")


def recipe_of(note):
    """An AutoMix2 render's recipe (its note starts with it), else "-"."""
    word = note.split(" ", 1)[0] if note else ""
    return word if word in RECIPES else "-"


def simulate(session, seed):
    """A listener who follows the scorecard with two biases (flams and dips
    hurt twice as much, cuts not at all) and some noise; marks the change a
    little after the overlap starts."""
    key = json.load(open(os.path.join(session, "key.json"), encoding="utf-8"))
    rng = random.Random(seed)
    taste = list(HAND)
    taste[0] *= 2.0   # dips
    taste[4] *= 2.0   # flams
    taste[10] = 0.0   # cuts
    with open(os.path.join(session, "ratings.jsonl"), "w", encoding="utf-8") as f:
        for clip_id, k in key["clips"].items():
            rating = composite(penalties(k["score"]), taste) + rng.gauss(0, 6)
            mark = k["overlap"][0] + rng.uniform(0.5, 4.0)
            recipe = recipe_of(k.get("note", ""))
            feel = ("mixed" if recipe == "phrase_blend"
                    else "part" if k["overlap"][1] - k["overlap"][0] > 6.0 else "fade")
            f.write(json.dumps({"kind": "clip", "page": k["page"], "clip": clip_id,
                                "rating": int(max(0, min(100, round(rating)))), "feel": feel,
                                "faults": ["dip"] if k["score"].get("loud_dip_lu", 0) > 6 else [],
                                "marks": [{"t": round(mark, 2), "first": True}], "plays": 1,
                                "heard_to_end": True, "listened_s": 40}) + "\n")


def page_pairs(rows, pages):
    """Within-page comparisons (i better than j): (pens_i, pens_j, weight)."""
    out = []
    by_page = defaultdict(list)
    for r in rows:
        if r["page"] in pages:
            by_page[r["page"]].append(r)
    for clips in by_page.values():
        for a in clips:
            for b in clips:
                d = a["rating"] - b["rating"]
                if d >= 3:
                    out.append((a["pens"], b["pens"], min(d / 20.0, 1.0)))
    return out


def fit(pairs, prior, lam=2.0, steps=3000, lr=0.05):
    """Non-negative pairwise logistic weights, pulled toward `prior` times a
    fitted scale. P(a better than b) = sigmoid(sum_k beta_k (pen_b - pen_a))."""
    if not pairs:
        return list(prior)
    # Scale of the prior first (one parameter).
    def loss_grad(beta):
        g = [0.0] * len(beta)
        loss = 0.0
        for pa, pb, w in pairs:
            z = sum(bk * (b - a) for bk, a, b in zip(beta, pa, pb))
            p = 1.0 / (1.0 + math.exp(-max(min(z, 30), -30)))
            loss -= w * math.log(max(p, 1e-12))
            for k in range(len(beta)):
                g[k] -= w * (1.0 - p) * (pb[k] - pa[k])
        return loss, g
    c = 1.0
    for _ in range(200):
        _, g = loss_grad([c * x for x in prior])
        c = max(0.01, c - 0.05 * sum(gk * x for gk, x in zip(g, prior)) / len(pairs))
    base = [c * x for x in prior]
    beta = list(base)
    n = len(pairs)
    for _ in range(steps):
        _, g = loss_grad(beta)
        beta = [max(0.0, bk - lr * (gk / n + lam * (bk - b0) / n)) for bk, gk, b0 in zip(beta, g, base)]
    # Back on the hand weights' scale.
    s = sum(HAND) / (sum(beta) or 1.0)
    return [b * s for b in beta]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("session")
    ap.add_argument("--out")
    ap.add_argument("--weights")
    ap.add_argument("--simulate", action="store_true")
    ap.add_argument("--seed", type=int, default=1)
    args = ap.parse_args()
    if args.simulate:
        simulate(args.session, args.seed)
    key, rows = load(args.session)
    lines = []
    say = lines.append
    say(f"# Listening session {key['id']}\n")
    pages_total = len(key["pages"])
    rated_pages = sorted({r["page"] for r in rows})
    say(f"{len(rows)} versions rated on {len(rated_pages)} of {pages_total} pages."
        + (" (simulated listener)" if args.simulate else "") + "\n")

    # Per system (a deduplicated clip counts for each of its systems).
    first_pages = {p for p in rated_pages if key["pages"][p]["repeat_of"] is None}
    by_sys = defaultdict(list)
    for r in rows:
        if r["page"] in first_pages:
            for s in r["systems"]:
                by_sys[s].append(r)
    say("## Ratings per system (first showings)\n")
    say("| system | n | mean | median | best on page | mean rank |")
    say("|---|---|---|---|---|---|")
    best = defaultdict(float)
    rank_sum = defaultdict(list)
    for p in first_pages:
        clips = [r for r in rows if r["page"] == p]
        top = max(r["rating"] for r in clips)
        winners = [r for r in clips if r["rating"] == top]
        for r in winners:
            for s in r["systems"]:
                best[s] += 1.0 / len(winners)
        rk = ranks([-r["rating"] for r in clips])
        for r, k in zip(clips, rk):
            for s in r["systems"]:
                rank_sum[s].append(k + 1)
    for s in key["systems"]:
        v = [r["rating"] for r in by_sys.get(s, [])]
        if not v:
            continue
        say(f"| {s} | {len(v)} | {st.mean(v):.1f} | {st.median(v):.1f} | {best[s]:.1f} | "
            f"{st.mean(rank_sum[s]):.2f} |")
    say("")
    say("Row beats column (share of pages):\n")
    systems = [s for s in key["systems"] if by_sys.get(s)]
    say("| | " + " | ".join(systems) + " |")
    say("|---" * (len(systems) + 1) + "|")
    for a in systems:
        cells = []
        for b in systems:
            if a == b:
                cells.append("-")
                continue
            wins = total = 0
            for p in first_pages:
                ra = [r["rating"] for r in rows if r["page"] == p and a in r["systems"]]
                rb = [r["rating"] for r in rows if r["page"] == p and b in r["systems"]]
                if ra and rb and ra[0] != rb[0]:
                    total += 1
                    wins += ra[0] > rb[0]
            cells.append(f"{wins / total:.2f}" if total else "-")
        say(f"| {a} | " + " | ".join(cells) + " |")
    say("")

    # Hidden repeats.
    say("## Consistency (hidden repeats)\n")
    rep = []
    for r in rows:
        if r["repeat_of"] is not None:
            for o in rows:
                if o["page"] == r["repeat_of"] and set(o["systems"]) == set(r["systems"]):
                    rep.append((o["rating"], r["rating"]))
    if rep:
        x, y = [a for a, _ in rep], [b for _, b in rep]
        say(f"{len(rep)} versions heard twice: mean |difference| "
            f"{st.mean(abs(a - b) for a, b in rep):.1f} points, Pearson {pearson(x, y):.2f}, "
            f"Spearman {spearman(x, y):.2f}.\n")
    else:
        say("No repeated page rated yet.\n")

    # Mark the change.
    say("## When the change was noticed (first listens)\n")
    say("Delay is the first mark after the overlap starts (negative: during the run-up).\n")
    say("| system | clips | noticed | false alarm | median delay (s) |")
    say("|---|---|---|---|---|")
    for s in systems:
        n = noticed = early = 0
        delays = []
        for r in by_sys[s]:
            first = [m["t"] for m in r["marks"] if m.get("first")]
            n += 1
            if not first:
                continue
            noticed += 1
            if min(first) < r["touch_s"] - 1.0:
                early += 1
            within = [t for t in first if t >= r["touch_s"] - 1.0]
            if within:
                delays.append(min(within) - r["overlap"][0])
        say(f"| {s} | {n} | {noticed / n:.0%} | {early / n:.0%} | "
            f"{(st.median(delays) if delays else float('nan')):.1f} |")
    say("")

    # How mixed it sounded (the owner's target: mixing, not fading).
    say("## How mixed it sounded (first showings)\n")
    say("| system | answered | not mixed | partly | mixed like a DJ | mean (0–2) |")
    say("|---|---|---|---|---|---|")
    for s in systems:
        v = [FEEL[r["feel"]] for r in by_sys[s] if r["feel"] in FEEL]
        if v:
            say(f"| {s} | {len(v)} | {v.count(0) / len(v):.0%} | {v.count(1) / len(v):.0%} | "
                f"{v.count(2) / len(v):.0%} | {st.mean(v):.2f} |")
    say("")
    flat_feel = [r for r in rows if r["page"] in first_pages and r["feel"] in FEEL]
    if flat_feel:
        say("Smoothness by how mixed it sounded:\n")
        say("| sounded | versions | mean rating |")
        say("|---|---|---|")
        for name, k in FEEL.items():
            v = [r["rating"] for r in flat_feel if FEEL[r["feel"]] == k]
            if v:
                say(f"| {name} | {len(v)} | {st.mean(v):.1f} |")
        say("")
        say("AutoMix2 versions by recipe:\n")
        say("| recipe | versions | mean rating | mean mixed (0–2) |")
        say("|---|---|---|---|")
        for recipe in RECIPES:
            v = [r for r in flat_feel if r["recipe"] == recipe]
            if v:
                say(f"| {recipe} | {len(v)} | {st.mean(r['rating'] for r in v):.1f} | "
                    f"{st.mean(FEEL[r['feel']] for r in v):.2f} |")
        say("")

    # Faults.
    say("## Faults ticked (share of versions)\n")
    faults = sorted({f for r in rows for f in r["faults"]})
    if faults:
        say("| system | " + " | ".join(faults) + " |")
        say("|---" * (len(faults) + 1) + "|")
        for s in systems:
            n = len(by_sys[s])
            say(f"| {s} | " + " | ".join(
                f"{sum(f in r['faults'] for r in by_sys[s]) / n:.0%}" for f in faults) + " |")
    else:
        say("None.")
    say("")

    # The composite against the ratings.
    say("## The scorecard against the ratings\n")
    pages = sorted(first_pages)
    def page_tau(weights, p):
        clips = [r for r in rows if r["page"] == p]
        if len(clips) < 2:
            return None
        return kendall([composite(r["pens"], weights) for r in clips], [r["rating"] for r in clips])
    hand_taus = [t for t in (page_tau(HAND, p) for p in pages) if t is not None and not math.isnan(t)]
    flat = [r for r in rows if r["page"] in first_pages]
    say(f"Hand weights: Spearman {spearman([r['composite'] for r in flat], [r['rating'] for r in flat]):.2f} "
        f"over all versions; mean Kendall tau within pages {st.mean(hand_taus) if hand_taus else float('nan'):.2f}.\n")
    # Leave one page out.
    cv_taus = []
    for p in pages:
        w = fit(page_pairs(rows, set(pages) - {p}), HAND)
        t = page_tau(w, p)
        if t is not None and not math.isnan(t):
            cv_taus.append(t)
    weights = fit(page_pairs(rows, set(pages)), HAND)
    say(f"Fitted weights, each page predicted by a fit on the others: mean Kendall tau "
        f"{st.mean(cv_taus) if cv_taus else float('nan'):.2f} (hand: "
        f"{st.mean(hand_taus) if hand_taus else float('nan'):.2f}).\n")
    say("| term | hand | fitted |")
    say("|---|---|---|")
    for (name, w, _), f in zip(SCALE, weights):
        say(f"| {name} | {w:.2f} | {f:.2f} |")
    say("")
    say("Per term (all versions): Spearman of the penalty with the rating (negative = the term hurts).\n")
    say("| term | Spearman |")
    say("|---|---|")
    for k, (name, _, _) in enumerate(SCALE):
        x = [r["pens"][k] for r in flat]
        if len(set(x)) > 1:
            say(f"| {name} | {spearman(x, [r['rating'] for r in flat]):.2f} |")
    text = "\n".join(lines)
    print(text)
    if args.out:
        open(args.out, "w", encoding="utf-8").write(text + "\n")
    if args.weights:
        json.dump({name: round(f, 4) for (name, _, _), f in zip(SCALE, weights)},
                  open(args.weights, "w", encoding="utf-8"), indent=1)


if __name__ == "__main__":
    main()
