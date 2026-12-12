"""Serve a listening session's rating page on this machine only (research tool).

Usage: python -I rate_server.py <session dir> [--port 8765]

Serves the page (scripts/automix2/rate/index.html), the session's
session.json and clips/, and appends every rating the page sends to
<session dir>/ratings.jsonl (one JSON object per line, newest last; the
analysis keeps the last record per clip). key.json is never served. Binds
127.0.0.1 only. Stop it with Ctrl+C; reopening the page resumes the session.
"""
import argparse
import json
import os
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import unquote, urlparse

PAGE_DIR = os.path.join(os.path.dirname(os.path.abspath(__file__)), "rate")
MAX_BODY = 64 * 1024
LOCK = threading.Lock()


def read_records(session_dir):
    path = os.path.join(session_dir, "ratings.jsonl")
    if not os.path.exists(path):
        return []
    out = []
    with open(path, encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if line:
                try:
                    out.append(json.loads(line))
                except json.JSONDecodeError:
                    pass
    return out


def state(session_dir):
    """The latest record per clip and per page note, and the last position."""
    clips, notes, position = {}, {}, 0
    for r in read_records(session_dir):
        kind = r.get("kind")
        if kind == "clip":
            clips[f"{r['page']}:{r['clip']}"] = r
        elif kind == "note":
            notes[str(r["page"])] = r.get("text", "")
        elif kind == "position":
            position = r.get("page", 0)
    return {"clips": clips, "notes": notes, "position": position}


def valid(rec):
    if not isinstance(rec, dict) or not isinstance(rec.get("page"), int):
        return False
    kind = rec.get("kind")
    if kind == "clip":
        return isinstance(rec.get("clip"), str) and len(rec["clip"]) <= 32
    return kind in ("note", "position")


class Handler(BaseHTTPRequestHandler):
    session_dir = "."

    def log_message(self, fmt, *args):
        pass

    def send(self, code, body, ctype):
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(body)

    def file(self, path, ctype):
        try:
            with open(path, "rb") as f:
                body = f.read()
        except OSError:
            return self.send(404, b"not found", "text/plain")
        self.send(200, body, ctype)

    def do_GET(self):
        path = unquote(urlparse(self.path).path)
        if path in ("/", "/index.html"):
            return self.file(os.path.join(PAGE_DIR, "index.html"), "text/html; charset=utf-8")
        if path == "/session.json":
            return self.file(os.path.join(self.session_dir, "session.json"), "application/json")
        if path == "/api/state":
            body = json.dumps(state(self.session_dir)).encode("utf-8")
            return self.send(200, body, "application/json")
        if path.startswith("/clips/"):
            name = path[len("/clips/"):]
            if not name.endswith(".flac") or any(c in name for c in "/\\:") or ".." in name:
                return self.send(404, b"not found", "text/plain")
            return self.file(os.path.join(self.session_dir, "clips", name), "audio/flac")
        self.send(404, b"not found", "text/plain")

    def do_POST(self):
        if urlparse(self.path).path != "/api/rate":
            return self.send(404, b"not found", "text/plain")
        length = int(self.headers.get("Content-Length") or 0)
        if length <= 0 or length > MAX_BODY:
            return self.send(413, b"too large", "text/plain")
        try:
            rec = json.loads(self.rfile.read(length).decode("utf-8"))
        except (UnicodeDecodeError, json.JSONDecodeError):
            return self.send(400, b"bad json", "text/plain")
        if not valid(rec):
            return self.send(400, b"bad record", "text/plain")
        rec["t_server"] = time.time()
        line = json.dumps(rec, ensure_ascii=False)
        with LOCK:
            with open(os.path.join(self.session_dir, "ratings.jsonl"), "a", encoding="utf-8") as f:
                f.write(line + "\n")
        self.send(200, b'{"ok":true}', "application/json")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("session")
    ap.add_argument("--port", type=int, default=8765)
    args = ap.parse_args()
    if not os.path.exists(os.path.join(args.session, "session.json")):
        raise SystemExit(f"{args.session}: no session.json")
    Handler.session_dir = os.path.abspath(args.session)
    server = ThreadingHTTPServer(("127.0.0.1", args.port), Handler)
    print(f"Listening session: http://127.0.0.1:{args.port}/  (Ctrl+C to stop)")
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main()
