"""Profile a music folder with ffprobe: tags, duration, rate, bit depth -> CSV.

Usage: python -I profile_library.py <folder> <out.csv>
Read-only: only runs ffprobe on each file.
"""
import csv
import json
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

EXTS = {".flac", ".mp3", ".m4a", ".ogg", ".opus", ".wav", ".aiff", ".aif", ".alac"}


def probe(path: Path) -> dict:
    cmd = [
        "ffprobe", "-v", "error", "-print_format", "json",
        "-show_format", "-show_streams", "-select_streams", "a:0", str(path),
    ]
    try:
        out = subprocess.run(cmd, capture_output=True, timeout=60, check=False)
        data = json.loads(out.stdout.decode("utf-8", "replace") or "{}")
    except Exception as exc:  # keep going on a bad file
        return {"path": str(path), "error": str(exc)}
    fmt = data.get("format", {})
    tags = {k.lower(): v for k, v in (fmt.get("tags") or {}).items()}
    stream = (data.get("streams") or [{}])[0]
    stags = {k.lower(): v for k, v in (stream.get("tags") or {}).items()}
    tags = {**stags, **tags}
    return {
        "path": str(path),
        "artist": tags.get("artist", ""),
        "album": tags.get("album", ""),
        "title": tags.get("title", ""),
        "genre": tags.get("genre", ""),
        "date": tags.get("date", tags.get("year", "")),
        "duration_s": round(float(fmt.get("duration") or 0.0), 2),
        "sample_rate": stream.get("sample_rate", ""),
        "bits": stream.get("bits_per_raw_sample", stream.get("bits_per_sample", "")),
        "channels": stream.get("channels", ""),
        "bpm": tags.get("bpm", tags.get("tbpm", "")),
        "key": tags.get("initialkey", tags.get("key", "")),
    }


def main() -> None:
    root, out = Path(sys.argv[1]), Path(sys.argv[2])
    files = sorted(p for p in root.rglob("*") if p.suffix.lower() in EXTS)
    with ThreadPoolExecutor(max_workers=8) as pool:
        rows = list(pool.map(probe, files))
    fields = ["path", "artist", "album", "title", "genre", "date", "duration_s",
              "sample_rate", "bits", "channels", "bpm", "key", "error"]
    with out.open("w", newline="", encoding="utf-8") as fh:
        w = csv.DictWriter(fh, fieldnames=fields)
        w.writeheader()
        for r in rows:
            w.writerow(r)
    print(f"{len(rows)} files -> {out}")


if __name__ == "__main__":
    main()
