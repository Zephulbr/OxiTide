"""Print what each system did per pair in an AutoMix2 lab run (research tool).

Usage: python -I notes.py <scores.json> [system-prefix]
"""
import json
import sys


def main():
    rows = json.load(open(sys.argv[1], encoding="utf-8"))
    prefix = sys.argv[2] if len(sys.argv) > 2 else ""
    for r in rows:
        if not r["system"].startswith(prefix):
            continue
        s = r["score"]
        flam = "-" if s.get("flam") is None else f"{s['flam']:.2f}"
        phase = "-" if s.get("beat_phase_ms") is None else f"{s['beat_phase_ms']:.0f}ms"
        print(f"p{r['pair']:02d} {r['system']:<12} {s['composite']:5.1f} "
              f"dip {s['loud_dip_lu']:4.1f} bass {s['low_clash_s']:4.1f} flam {flam:>4} {phase:>5} "
              f"nov {s['novelty_ratio']:4.1f} | {r['note']}")


if __name__ == "__main__":
    main()
