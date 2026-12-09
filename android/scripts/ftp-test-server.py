#!/usr/bin/env python3
"""Local FTP + FTPS test server for the Android port's FTP source (docs/android/testing.md).

Serves a throwaway media tree from <root> on 127.0.0.1:
  - plain FTP on --port (default 2121), explicit FTPS (AUTH TLS) on --tls-port (default 2122)
  - users: anonymous (read-only) and tester / s3cret (read-only)
  - passive data ports 30000-30100, self-signed certificate generated into <root>/../ftp-cert.pem

The tree contains a real H.264/AAC MP4 (when ffmpeg is available) and a large pseudo-random
file for streaming/seek/resume checks. Nothing is exposed beyond loopback.

Usage: ftp-test-server.py <root> [--big-mb 256] [--port 2121] [--tls-port 2122]
"""
import argparse
import os
import random
import shutil
import subprocess
import sys

from pyftpdlib.authorizers import DummyAuthorizer
from pyftpdlib.handlers import FTPHandler, TLS_FTPHandler
from pyftpdlib.servers import FTPServer


def build_tree(root: str, big_mb: int) -> None:
    movies = os.path.join(root, "Movies", "Test Pattern (2024)")
    season = os.path.join(root, "TV", "Sample Show", "Season 1")
    os.makedirs(movies, exist_ok=True)
    os.makedirs(season, exist_ok=True)
    clip = os.path.join(movies, "Test.Pattern.2024.720p.x264.mp4")
    if shutil.which("ffmpeg") and not os.path.exists(clip):
        subprocess.run(
            ["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc=duration=30:size=1280x720:rate=24",
             "-f", "lavfi", "-i", "sine=frequency=440:duration=30", "-c:v", "libx264", "-preset", "veryfast",
             "-c:a", "aac", "-movflags", "+faststart", "-shortest", clip],
            check=True,
        )
    big = os.path.join(root, "Movies", "Large.Clip.2023.1080p.HEVC.mkv")
    if not os.path.exists(big) or os.path.getsize(big) != big_mb * 1024 * 1024:
        rng = random.Random(42)
        with open(big, "wb") as f:
            for _ in range(big_mb):
                f.write(rng.randbytes(1024 * 1024))
    for ep in (1, 2):
        path = os.path.join(season, f"Sample.Show.S01E0{ep}.480p.mkv")
        if not os.path.exists(path):
            with open(path, "wb") as f:
                f.write(os.urandom(256 * 1024))
    with open(os.path.join(season, "readme.txt"), "w") as f:
        f.write("not media\n")


def ensure_cert(path: str) -> None:
    if os.path.exists(path):
        return
    subprocess.run(
        ["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "30", "-subj", "/CN=moviebox-ftp-test",
         "-keyout", path, "-out", path],
        check=True, capture_output=True,
    )


def main() -> None:
    p = argparse.ArgumentParser()
    p.add_argument("root")
    p.add_argument("--big-mb", type=int, default=256)
    p.add_argument("--port", type=int, default=2121)
    p.add_argument("--tls-port", type=int, default=2122)
    a = p.parse_args()
    root = os.path.abspath(a.root)
    os.makedirs(root, exist_ok=True)
    build_tree(root, a.big_mb)
    cert = os.path.join(os.path.dirname(root), "ftp-cert.pem")
    ensure_cert(cert)

    auth = DummyAuthorizer()
    auth.add_anonymous(root, perm="elr")
    auth.add_user("tester", "s3cret", root, perm="elr")

    plain = type("Plain", (FTPHandler,), {"authorizer": auth, "passive_ports": range(30000, 30051), "banner": "MovieBox test FTP"})
    tls = type("Tls", (TLS_FTPHandler,), {
        "authorizer": auth, "passive_ports": range(30051, 30101), "certfile": cert,
        "tls_control_required": True, "tls_data_required": True, "banner": "MovieBox test FTPS",
    })
    # Both servers register with pyftpdlib's shared IOLoop singleton, so one loop serves both.
    # (Running serve_forever from two threads polls the same loop concurrently and corrupts
    # pyOpenSSL connection state.)
    plain_server = FTPServer(("127.0.0.1", a.port), plain)
    tls_server = FTPServer(("127.0.0.1", a.tls_port), tls)
    assert plain_server.ioloop is tls_server.ioloop
    print(f"READY plain={a.port} tls={a.tls_port} cert={cert}", flush=True)
    plain_server.serve_forever()


if __name__ == "__main__":
    sys.exit(main())
