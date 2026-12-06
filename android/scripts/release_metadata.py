#!/usr/bin/env python3
"""Writes android-release.json and SHA256SUMS for an Android release (android-release.yml).

The in-app updater (android/rust/moviebox-android/src/update.rs) reads android-release.json
from a published GitHub release; this script is the single producer of that format.

    release_metadata.py --application-id io.github.movieboxtui.android --version-name 0.1.0 \
        --version-code 1000 --min-sdk 26 --cert-sha256 <hex> \
        --apk arm64-v8a=dist/MovieBox-Tui-android-0.1.0-arm64-v8a.apk [--apk ...] \
        [--upstream-version-file android/upstream-version.json] --out-dir dist
"""
from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
from pathlib import Path

SCHEMA = 1
ABIS = {"arm64-v8a", "armeabi-v7a", "x86_64", "x86", "universal"}


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def build(args: argparse.Namespace) -> dict:
    certs = [c.replace(":", "").lower() for c in args.cert_sha256]
    for cert in certs:
        if not re.fullmatch(r"[0-9a-f]{64}", cert):
            raise SystemExit(f"invalid certificate digest: {cert}")
    apks = []
    for spec in args.apk:
        abi, _, path = spec.partition("=")
        if abi not in ABIS or not path:
            raise SystemExit(f"--apk must be <abi>=<path> with abi in {sorted(ABIS)}: {spec}")
        file = Path(path)
        apks.append({"abi": abi, "name": file.name, "sha256": sha256(file), "size": file.stat().st_size})
    if len({a["abi"] for a in apks}) != len(apks):
        raise SystemExit("duplicate ABI")
    metadata = {
        "schema": SCHEMA,
        "applicationId": args.application_id,
        "versionName": args.version_name,
        "versionCode": args.version_code,
        "minSdk": args.min_sdk,
        "signingCertSha256": certs,
        "apks": sorted(apks, key=lambda a: a["abi"]),
    }
    if args.upstream_version_file:
        upstream = json.loads(Path(args.upstream_version_file).read_text(encoding="utf-8"))
        metadata["upstream"] = {
            "version": upstream.get("upstreamVersion"),
            "commit": upstream.get("upstreamCommit"),
            "androidApiVersion": upstream.get("androidApiVersion"),
        }
    return metadata


def main(argv: list[str] | None = None) -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--application-id", required=True)
    p.add_argument("--version-name", required=True)
    p.add_argument("--version-code", type=int, required=True)
    p.add_argument("--min-sdk", type=int, required=True)
    p.add_argument("--cert-sha256", action="append", required=True)
    p.add_argument("--apk", action="append", required=True)
    p.add_argument("--upstream-version-file")
    p.add_argument("--out-dir", required=True)
    args = p.parse_args(argv)
    metadata = build(args)
    out = Path(args.out_dir)
    out.mkdir(parents=True, exist_ok=True)
    meta_path = out / "android-release.json"
    meta_path.write_text(json.dumps(metadata, indent=2) + "\n", encoding="utf-8")
    sums = [f"{a['sha256']}  {a['name']}" for a in metadata["apks"]]
    sums.append(f"{sha256(meta_path)}  {meta_path.name}")
    (out / "SHA256SUMS").write_text("\n".join(sums) + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main())
