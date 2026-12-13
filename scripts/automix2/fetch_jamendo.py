"""A genre-varied sample of CC music from MTG-Jamendo (Bogdanov et al. 2019)
for AutoMix2's vocal detector (plan C3): the owner's library is mostly rock.

Streams the start of one `raw_30s/audio-low` archive (full tracks, low-bitrate
MP3, Creative Commons licences) and keeps the complete tracks it holds, up to
--max-mb; the dataset's genre tags (GitHub) say what each one is. Nothing is
sent but the two requests. Picks at most --per-genre tracks per main genre and
one per artist, and writes them under --out with tracks.tsv (path, artist,
genres).

  py -I scripts/automix2/fetch_jamendo.py --out lab-out/jamendo [--max-mb 400]
"""

import argparse
import collections
import csv
import io
import os
import random
import tarfile
import urllib.request

TAGS = ("https://raw.githubusercontent.com/MTG/mtg-jamendo-dataset/master/data/"
        "autotagging_genre.tsv")
TAR = "https://cdn.freesound.org/mtg-jamendo/raw_30s/audio-low/raw_30s_audio-low-{:02d}.tar"
UA = {"User-Agent": "research-client"}


class Capped(io.RawIOBase):
    """A response read up to `cap` bytes, then end of stream."""

    def __init__(self, resp, cap):
        self.resp, self.left = resp, cap

    def readable(self):
        return True

    def readinto(self, b):
        if self.left <= 0:
            return 0
        n = self.resp.readinto(memoryview(b)[: min(len(b), self.left)])
        self.left -= n or 0
        return n


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    ap.add_argument("--archive", type=int, default=0)
    ap.add_argument("--max-mb", type=int, default=400)
    ap.add_argument("--per-genre", type=int, default=8)
    ap.add_argument("--seed", type=int, default=5)
    args = ap.parse_args()
    os.makedirs(args.out, exist_ok=True)

    tags = {}
    with urllib.request.urlopen(urllib.request.Request(TAGS, headers=UA), timeout=60) as r:
        lines = r.read().decode("utf-8").splitlines()
    for line in lines[1:]:
        parts = line.split("\t")
        if len(parts) < 6:
            continue
        _track, artist, _album, path = parts[:4]
        genres = [t.split("---", 1)[1] for t in parts[5:] if t.startswith("genre---")]
        tags[path] = (artist, genres)

    audio_dir = os.path.join(args.out, "audio")
    got = []
    req = urllib.request.Request(TAR.format(args.archive), headers=UA)
    with urllib.request.urlopen(req, timeout=60) as resp:
        stream = io.BufferedReader(Capped(resp, args.max_mb * 1024 * 1024), 1 << 20)
        with tarfile.open(fileobj=stream, mode="r|") as tar:
            try:
                for member in tar:
                    if not member.isfile() or not member.name.endswith(".mp3"):
                        continue
                    # "00/1415500.low.mp3" in the archive is "00/1415500.mp3"
                    # in the tags.
                    key = "/".join(member.name.replace("\\", "/").split("/")[-2:])
                    key = key.replace(".low.mp3", ".mp3")
                    data = tar.extractfile(member).read()
                    if len(data) != member.size or key not in tags:
                        continue
                    dest = os.path.join(audio_dir, *key.split("/"))
                    os.makedirs(os.path.dirname(dest), exist_ok=True)
                    with open(dest, "wb") as fh:
                        fh.write(data)
                    got.append(key)
            except (tarfile.ReadError, EOFError, OSError):
                pass  # the cap cut the last member short
    print(f"{len(got)} complete tracks with genre tags")

    rng = random.Random(args.seed)
    rng.shuffle(got)
    per_genre, artists, chosen = collections.Counter(), set(), []
    for key in got:
        artist, genres = tags[key]
        main_genre = genres[0] if genres else "?"
        if artist in artists or per_genre[main_genre] >= args.per_genre:
            continue
        artists.add(artist)
        per_genre[main_genre] += 1
        chosen.append((key, artist, genres))
    keep = {k for k, _, _ in chosen}
    for key in got:
        if key not in keep:
            os.remove(os.path.join(audio_dir, *key.split("/")))
    with open(os.path.join(args.out, "tracks.tsv"), "w", encoding="utf-8", newline="") as fh:
        w = csv.writer(fh, delimiter="\t")
        for key, artist, genres in chosen:
            w.writerow([os.path.abspath(os.path.join(audio_dir, *key.split("/"))), artist,
                        ",".join(genres)])
    print(f"kept {len(chosen)}: {dict(per_genre.most_common())}")


if __name__ == "__main__":
    main()
