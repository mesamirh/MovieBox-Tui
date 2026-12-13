#!/usr/bin/env python3
"""Create a deterministic .tar.gz archive of a directory.

Usage: scripts/archive.py <output.tar.gz> <src_dir>

Determinism: entries sorted, mtime pinned to 1700000000, uid/gid 0,
uname/gname empty, gzip header name empty with mtime=0. Two runs over
identical inputs produce byte-identical archives. (bsdtar on macOS
lacks --sort/--mtime, hence the inline implementation.)
"""
import gzip
import os
import sys
import tarfile


def main() -> int:
    if len(sys.argv) != 3:
        print(__doc__, file=sys.stderr)
        return 2
    out, src = sys.argv[1], sys.argv[2]
    with open(out, "wb") as raw:
        with gzip.GzipFile(filename="", mode="wb", fileobj=raw, mtime=0) as gz:
            with tarfile.open(fileobj=gz, mode="w") as tf:
                for root, dirs, files in os.walk(src):
                    dirs.sort()
                    for name in sorted(files):
                        path = os.path.join(root, name)
                        arc = "./" + os.path.relpath(path, src).replace(os.sep, "/")
                        info = tf.gettarinfo(path, arcname=arc)
                        info.mtime = 1700000000
                        info.uid = info.gid = 0
                        info.uname = info.gname = ""
                        with open(path, "rb") as fh:
                            tf.addfile(info, fh)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
