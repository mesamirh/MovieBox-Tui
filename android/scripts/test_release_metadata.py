"""Tests for release_metadata.py: python3 -m unittest discover -s android/scripts"""
from __future__ import annotations

import hashlib
import json
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import release_metadata as m  # noqa: E402

# Shared with the Rust updater test (moviebox-android/src/update.rs), so producer and consumer
# agree on one format.
SAMPLE = HERE / "testdata" / "android-release.sample.json"
CERT = "AB:" * 31 + "AB"


class ReleaseMetadataTest(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)
        self.arm = self.dir / "MovieBox-Tui-android-0.2.0-arm64-v8a.apk"
        self.arm.write_bytes(b"arm64 apk bytes")
        self.x86 = self.dir / "MovieBox-Tui-android-0.2.0-x86_64.apk"
        self.x86.write_bytes(b"x86_64 apk bytes")
        self.upstream = self.dir / "upstream-version.json"
        self.upstream.write_text(json.dumps({
            "upstreamVersion": "0.1.30",
            "upstreamCommit": "b93f4fc25f1beff202f46aa26c5f7900a4cac756",
            "androidApiVersion": "1.0.0",
        }))

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def generate(self, *extra: str) -> Path:
        out = self.dir / "dist"
        m.main([
            "--application-id", "io.github.movieboxtui.android",
            "--version-name", "0.2.0", "--version-code", "2000", "--min-sdk", "26",
            "--cert-sha256", CERT,
            "--apk", f"x86_64={self.x86}", "--apk", f"arm64-v8a={self.arm}",
            "--upstream-version-file", str(self.upstream),
            "--out-dir", str(out), *extra,
        ])
        return out

    def test_matches_the_shared_sample(self) -> None:
        out = self.generate()
        self.assertEqual(SAMPLE.read_text(), (out / "android-release.json").read_text())

    def test_sha256sums_cover_apks_and_metadata(self) -> None:
        out = self.generate()
        lines = (out / "SHA256SUMS").read_text().splitlines()
        self.assertIn(f"{hashlib.sha256(b'arm64 apk bytes').hexdigest()}  {self.arm.name}", lines)
        meta_digest = hashlib.sha256((out / "android-release.json").read_bytes()).hexdigest()
        self.assertIn(f"{meta_digest}  android-release.json", lines)
        self.assertEqual(3, len(lines))

    def test_rejects_bad_input(self) -> None:
        with self.assertRaises(SystemExit):
            self.generate("--cert-sha256", "nothex")
        with self.assertRaises(SystemExit):
            self.generate("--apk", f"mips={self.arm}")
        with self.assertRaises(SystemExit):
            self.generate("--apk", f"arm64-v8a={self.arm}")


if __name__ == "__main__":
    unittest.main()
