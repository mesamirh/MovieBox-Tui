#!/usr/bin/env python3
"""Single entry point for release-distribution chores.

Usage:
  scripts/dist.py archive <out.tar.gz|out.zip> <src_dir>
      Deterministic archive: sorted entries, fixed timestamps/owners.
      Two runs over identical inputs produce byte-identical outputs.
  scripts/dist.py list-assets
      Print every archive name from dist/targets.toml, one per line.
  scripts/dist.py sums <dir> <version>
      Write <dir>/SHA256SUMS over all MovieBox_* archives under <dir>
      (recursive), plus the "# release <version>" binding line.
  scripts/dist.py check
      Fail if any channel file (installers, updater, workflows,
      Formula, Scoop) is missing an archive name from
      dist/targets.toml, or if the release public key copies drift
      from dist/pubkey.pem.
"""
import base64
import gzip
import hashlib
import os
import re
import sys
import tarfile
import zipfile

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
TARGETS_FILE = os.path.join(ROOT, "dist", "targets.toml")
PUBKEY_FILE = os.path.join(ROOT, "dist", "pubkey.pem")
PINNED_MTIME = 1700000000  # 2023-11-14, matches historical archives
ZIP_DATE = (2023, 11, 14, 22, 13, 20)

CHANNEL_FILES = {
    "installer-sh": "install.sh",
    "installer-ps1": "install.ps1",
    "updater": os.path.join("src", "updater", "artifact.rs"),
    "release": os.path.join(".github", "workflows", "release.yml"),
    "formula": os.path.join("Formula", "moviebox-tui.rb"),
    "scoop": os.path.join("bucket", "moviebox-tui.json"),
}


def read_targets():
    """Parse the simple TOML subset used in dist/targets.toml."""
    targets = []
    current = None
    with open(TARGETS_FILE) as fh:
        for line in fh:
            line = line.strip()
            if line == "[[targets]]":
                current = {}
                targets.append(current)
            elif current is not None and "=" in line and not line.startswith("#"):
                key, _, value = line.partition("=")
                value = value.strip()
                if value.startswith("["):
                    current[key.strip()] = re.findall(r'"([^"]*)"', value)
                else:
                    current[key.strip()] = value.strip('"')
    return targets


def make_tar_gz(out, src):
    with open(out, "wb") as raw:
        with gzip.GzipFile(filename="", mode="wb", fileobj=raw, mtime=0) as gz:
            with tarfile.open(fileobj=gz, mode="w") as tf:
                for root, dirs, files in os.walk(src):
                    dirs.sort()
                    for name in sorted(files):
                        path = os.path.join(root, name)
                        arc = "./" + os.path.relpath(path, src).replace(os.sep, "/")
                        info = tf.gettarinfo(path, arcname=arc)
                        info.mtime = PINNED_MTIME
                        info.uid = info.gid = 0
                        info.uname = info.gname = ""
                        with open(path, "rb") as fh:
                            tf.addfile(info, fh)


def make_zip(out, src):
    entries = []
    for root, dirs, files in os.walk(src):
        dirs.sort()
        for name in sorted(files):
            path = os.path.join(root, name)
            arc = os.path.relpath(path, src).replace(os.sep, "/")
            entries.append((arc, path))
    with zipfile.ZipFile(out, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
        for arc, path in entries:
            info = zipfile.ZipInfo(arc, date_time=ZIP_DATE)
            info.compress_type = zipfile.ZIP_DEFLATED
            info.external_attr = 0o755 << 16 if arc.endswith(".exe") else 0o644 << 16
            with open(path, "rb") as fh:
                zf.writestr(info, fh.read())


def sha256_of(path):
    h = hashlib.sha256()
    with open(path, "rb") as fh:
        for chunk in iter(lambda: fh.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def cmd_sums(directory, version, out_path=None):
    found = []
    for root, _dirs, files in os.walk(directory):
        for name in files:
            if name.startswith("MovieBox_") and name.endswith((".tar.gz", ".zip")):
                found.append(os.path.join(root, name))
    found.sort(key=os.path.basename)
    lines = [f"{sha256_of(p)}  {os.path.basename(p)}" for p in found]
    lines.append(f"# release {version}")
    out_path = out_path or os.path.join(directory, "SHA256SUMS")
    with open(out_path, "w") as fh:
        fh.write("\n".join(lines) + "\n")
    print(f"Wrote {out_path} with {len(lines) - 1} assets for {version}")


def cmd_check():
    errors = []
    targets = read_targets()
    if not targets:
        errors.append("dist/targets.toml: no [[targets]] entries parsed")

    cache = {}

    def text_of(rel):
        if rel not in cache:
            path = os.path.join(ROOT, rel)
            cache[rel] = open(path).read() if os.path.exists(path) else None
        return cache[rel]

    for t in targets:
        archive = t.get("archive", "")
        for channel in t.get("channels", []):
            rel = CHANNEL_FILES.get(channel)
            if rel is None:
                errors.append(f"{archive}: unknown channel {channel!r} in targets.toml")
                continue
            text = text_of(rel)
            if text is None:
                errors.append(f"{archive}: channel file missing: {rel}")
            elif archive not in text:
                errors.append(f"{archive}: not mentioned in {rel} (channel {channel})")

    pem = open(PUBKEY_FILE).read()
    body = "".join(l.strip() for l in pem.splitlines() if l.strip() and "-----" not in l)
    raw = base64.b64decode(body)[-32:]
    for rel in ("install.sh", "install.ps1", "README.md"):
        text = text_of(rel)
        if text is None or body not in text:
            errors.append(f"pubkey: dist/pubkey.pem body not found in {rel}")
    verify_rs = text_of(os.path.join("src", "updater", "verify.rs")) or ""
    block = re.search(r"UPDATE_SIGNING_PUBKEY.*?=\s*\[(.*?)\];", verify_rs, re.S)
    if not block:
        errors.append("pubkey: UPDATE_SIGNING_PUBKEY not found in src/updater/verify.rs")
    else:
        bytes_in_code = bytes(int(h, 16) for h in re.findall(r"0x([0-9a-fA-F]{2})", block.group(1)))
        if bytes_in_code != raw:
            errors.append("pubkey: src/updater/verify.rs key bytes differ from dist/pubkey.pem")
    for rel in (os.path.join("scripts", "verify-sums.sh"), os.path.join(".github", "workflows", "release.yml")):
        text = text_of(rel) or ""
        if "dist/pubkey.pem" not in text:
            errors.append(f"pubkey: {rel} does not reference dist/pubkey.pem")

    if errors:
        for e in errors:
            print(f"dist check: {e}", file=sys.stderr)
        return 1
    print(f"dist check ok ({len(targets)} targets, pubkey in sync)")
    return 0


def main():
    args = sys.argv[1:]
    if not args:
        print(__doc__, file=sys.stderr)
        return 2
    cmd, rest = args[0], args[1:]
    if cmd == "archive":
        if len(rest) != 2:
            print("usage: dist.py archive <out> <src_dir>", file=sys.stderr)
            return 2
        out, src = rest
        if out.endswith(".zip"):
            make_zip(out, src)
        else:
            make_tar_gz(out, src)
        return 0
    if cmd == "list-assets":
        for t in read_targets():
            print(t["archive"])
        return 0
    if cmd == "sums":
        if len(rest) not in (2, 3):
            print("usage: dist.py sums <dir> <version> [out_file]", file=sys.stderr)
            return 2
        cmd_sums(rest[0], rest[1], rest[2] if len(rest) == 3 else None)
        return 0
    if cmd == "check":
        return cmd_check()
    print(f"unknown command: {cmd}", file=sys.stderr)
    return 2


if __name__ == "__main__":
    raise SystemExit(main())
