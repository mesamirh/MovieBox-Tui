"""Tests for upstream_sync_report.py: python3 -m unittest discover -s android/scripts"""
from __future__ import annotations

import json
import subprocess
import sys
import tempfile
import textwrap
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import upstream_sync_report as r  # noqa: E402

ADAPTER = """
use moviebox_tui::service::{MovieBoxService, helper};
use moviebox_tui::providers::{Kind, Item};
use moviebox_tui::tui::text::sanitize;

fn go(s: &MovieBoxService, i: Item) -> String {
    let k = Kind::Movie;
    let _ = moviebox_tui::config::load();
    s.search(&i.title);
    helper(1)
}
"""

BASE = {
    "Cargo.toml": '[package]\nname = "moviebox-tui"\nversion = "0.1.30"\n\n[dependencies]\ntokio = "1"\n',
    "src/lib.rs": "pub mod service;\npub mod providers;\npub mod tui;\npub mod config;\n",
    "src/service.rs": textwrap.dedent("""
        pub struct MovieBoxService;
        impl MovieBoxService {
            pub async fn search(&self, query: &str) -> Vec<String> {
                vec![query.to_string()]
            }
            pub fn unused(&self) {}
        }
        pub fn helper(n: u32) -> String {
            format!("{n}")
        }
    """),
    "src/providers/mod.rs": textwrap.dedent("""
        pub enum Kind {
            Movie,
            Series,
        }
        pub struct Item {
            pub title: String,
        }
    """),
    "src/config.rs": "pub fn load() -> u32 {\n    1\n}\n",
    "src/tui/mod.rs": "pub mod text;\npub mod app;\n",
    "src/tui/text.rs": "pub fn sanitize(s: &str) -> String {\n    s.trim().to_string()\n}\n",
    "src/tui/app.rs": "pub fn draw() {}\n",
    "docs/README.md": "docs\n",
    "android/rust/moviebox-android/src/lib.rs": ADAPTER,
}


def run(repo: Path, *args: str) -> str:
    return subprocess.run(["git", "-C", str(repo), *args], check=True, capture_output=True, text=True).stdout


class ReportTest(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.repo = Path(self.tmp.name)
        run(self.repo, "init", "-q", "-b", "main")
        run(self.repo, "config", "user.email", "test@example.invalid")
        run(self.repo, "config", "user.name", "test")
        run(self.repo, "config", "commit.gpgsign", "false")
        self.write(BASE)
        self.base = self.commit("base")

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def write(self, files: dict[str, str]) -> None:
        for path, text in files.items():
            target = self.repo / path
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(text)

    def commit(self, message: str) -> str:
        run(self.repo, "add", "-A")
        run(self.repo, "commit", "-q", "--no-verify", "-m", message)
        return run(self.repo, "rev-parse", "HEAD").strip()

    def classify(self) -> dict[str, r.FileReport]:
        head = run(self.repo, "rev-parse", "HEAD").strip()
        refs = r.adapter_refs(self.repo)
        return {f.path: f for f in r.classify(self.repo, self.base, head, refs)}

    def test_adapter_references_are_collected(self) -> None:
        refs = r.adapter_refs(self.repo)
        for name in ("MovieBoxService", "helper", "Kind", "Item", "sanitize", "load"):
            self.assertIn(name, refs.names)
        self.assertTrue(refs.module_used("tui::text"))
        self.assertFalse(refs.module_used("tui::app"))
        self.assertTrue(refs.module_used("service"))

    def test_categories(self) -> None:
        self.write({
            # C: signature of a referenced function changed.
            "src/service.rs": BASE["src/service.rs"].replace("pub fn helper(n: u32)", "pub fn helper(n: u64, extra: bool)"),
            # B: enum the adapter uses gained a variant.
            "src/providers/mod.rs": BASE["src/providers/mod.rs"].replace("    Series,\n", "    Series,\n    Anime,\n"),
            # B: persisted format code changed (body only).
            "src/config.rs": "pub fn load() -> u32 {\n    2\n}\n",
            # A: referenced module, implementation-only change.
            "src/tui/text.rs": "pub fn sanitize(s: &str) -> String {\n    s.trim().to_lowercase()\n}\n",
            # D: desktop-only module the adapter does not use, and docs.
            "src/tui/app.rs": "pub fn draw() {\n    let _ = 1;\n}\npub fn redraw() {}\n",
            "docs/README.md": "more docs\n",
        })
        self.commit("change")
        files = self.classify()
        self.assertEqual("C", files["src/service.rs"].category, files["src/service.rs"].reasons)
        self.assertIn("helper", " ".join(files["src/service.rs"].reasons))
        self.assertEqual("B", files["src/providers/mod.rs"].category, files["src/providers/mod.rs"].reasons)
        self.assertEqual("B", files["src/config.rs"].category)
        self.assertEqual("A", files["src/tui/text.rs"].category, files["src/tui/text.rs"].reasons)
        self.assertEqual("D", files["src/tui/app.rs"].category)
        self.assertEqual("D", files["docs/README.md"].category)
        self.assertIn("Providers", files["src/providers/mod.rs"].areas)
        self.assertIn("Configuration", files["src/config.rs"].areas)

    def test_removed_variant_and_method_are_breaking(self) -> None:
        self.write({
            "src/providers/mod.rs": BASE["src/providers/mod.rs"].replace("    Movie,\n", ""),
            "src/service.rs": BASE["src/service.rs"].replace("search(&self", "find(&self"),
        })
        self.commit("break")
        files = self.classify()
        self.assertEqual("C", files["src/providers/mod.rs"].category)
        self.assertEqual("C", files["src/service.rs"].category)
        self.assertIn("MovieBoxService::search", " ".join(files["src/service.rs"].reasons))

    def test_unreferenced_public_api_change_needs_review_only(self) -> None:
        self.write({"src/service.rs": BASE["src/service.rs"].replace("    pub fn unused(&self) {}\n", "")})
        self.commit("drop unused")
        files = self.classify()
        self.assertEqual("B", files["src/service.rs"].category, files["src/service.rs"].reasons)

    def test_dependency_and_version_changes(self) -> None:
        self.write({"Cargo.toml": BASE["Cargo.toml"].replace("0.1.30", "0.1.31").replace('tokio = "1"', 'tokio = "1.50"\nserde = "1"')})
        self.commit("deps")
        cargo = self.classify()["Cargo.toml"]
        self.assertEqual("B", cargo.category)
        text = " ".join(cargo.reasons)
        self.assertIn("serde", text)
        self.assertIn("0.1.30 -> 0.1.31", text)

    def test_signature_parsing(self) -> None:
        items = r.public_items(textwrap.dedent("""
            pub struct Relay {
                pub port: u16,
                secret: String,
            }
            impl Relay {
                pub fn start(
                    url: &str, // "{"
                    headers: Vec<(String, String)>,
                ) -> Result<Self, String> {
                    let s = "}{";
                    Ok(Relay { port: 1, secret: s.into() })
                }
            }
            impl Drop for Relay {
                fn drop(&mut self) {}
            }
            pub fn free<T>(t: T) -> Option<T>
            where
                T: Clone,
            {
                Some(t)
            }
        """))
        self.assertIn("Relay", items)
        self.assertIn("Relay.port", items)
        self.assertNotIn("Relay.secret", items)
        self.assertEqual("pub fn start( url: &str, headers: Vec<(String, String)>, ) -> Result<Self, String>", items["Relay::start"])
        self.assertIn("free", items)
        self.assertNotIn("Relay::drop", items)

    def test_markdown_and_record(self) -> None:
        self.write({"src/tui/app.rs": "pub fn draw() {}\n// tweak\n"})
        (self.repo / "android").mkdir(exist_ok=True)
        (self.repo / r.VERSION_FILE).write_text(json.dumps({"upstreamCommit": self.base, "upstreamVersion": "0.1.30"}))
        head = self.commit("tweak")
        out = self.repo / "report.md"
        r.main(["analyze", "--repo", str(self.repo), "--base", self.base, "--head", head, "--markdown", str(out),
                "--merge", "clean", "--check", "Rust tests=pass", "--check", "Android build=fail"])
        report = out.read_text()
        self.assertIn("## Overall: C", report)  # a failing check makes the sync breaking
        self.assertIn("| Android build | ❌ fail |", report)
        r.main(["record", "--repo", str(self.repo), "--head", head, "--status", "needs-review"])
        data = json.loads((self.repo / r.VERSION_FILE).read_text())
        self.assertEqual(head, data["upstreamCommit"])
        self.assertEqual("needs-review", data["compatibilityStatus"])
        self.assertNotIn("lastSuccessfulSync", data)


if __name__ == "__main__":
    unittest.main()
