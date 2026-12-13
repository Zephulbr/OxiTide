"""Bring a built session's scores up to date (plan C2/C3): when the scorecard
gains a measure (vocal clashes, 2026-12-13), the clips the owner rates need it
too. Re-render the session's runs with the same plans (the lab's
`render --vocal-score final`, over maps whose vocals are blank, writes the same
audio and measures vocals on it), then:

  py -I scripts/automix2/rescore_session.py lab-out/session-1 \
      --old lab-out/run-baseline,lab-out/run-am2-c --new lab-out/run-s1-rescore

For each clip, the new run must hold a render of the same pair and system whose
audio is identical to the old one (same WAV hash); its scores then replace the
clip's in key.json (the old key is kept as key.before-rescore.json). Clips
whose audio differs keep their scores and are listed.
"""

import argparse
import hashlib
import json
import os
import shutil


def wav_hash(path):
    h = hashlib.sha1()
    with open(path, "rb") as fh:
        for block in iter(lambda: fh.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def load_scores(run):
    rows = json.load(open(os.path.join(run, "scores.json"), encoding="utf-8"))
    return {(r["pair"], r["system"]): r for r in rows}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("session")
    ap.add_argument("--old", required=True)
    ap.add_argument("--new", required=True)
    args = ap.parse_args()
    key_path = os.path.join(args.session, "key.json")
    key = json.load(open(key_path, encoding="utf-8"))
    old_runs = args.old.split(",")
    new_runs = args.new.split(",")
    new_scores = {}
    for run in new_runs:
        new_scores.update({k: (run, v) for k, v in load_scores(run).items()})

    def find_wav(runs, pair, system):
        for run in runs:
            p = os.path.join(run, f"p{pair:03d}-{system}.wav")
            if os.path.exists(p):
                return p
        return None

    updated, differs, missing = 0, [], []
    for clip_id, clip in key["clips"].items():
        pair, system = clip["pair"], clip["systems"][0]
        found = new_scores.get((pair, system))
        old_wav = find_wav(old_runs, pair, system)
        new_wav = find_wav(new_runs, pair, system)
        if not found or not old_wav or not new_wav:
            missing.append((clip_id, pair, system))
            continue
        if wav_hash(old_wav) != wav_hash(new_wav):
            differs.append((clip_id, pair, system))
            continue
        clip["score"] = found[1]["score"]
        updated += 1
    if updated:
        backup = os.path.join(args.session, "key.before-rescore.json")
        if not os.path.exists(backup):
            shutil.copyfile(key_path, backup)
        with open(key_path, "w", encoding="utf-8") as fh:
            json.dump(key, fh, indent=1)
    print(f"{updated} clips rescored; {len(differs)} differ; {len(missing)} missing")
    for c in differs:
        print("differs:", c)
    for c in missing:
        print("missing:", c)


if __name__ == "__main__":
    main()
