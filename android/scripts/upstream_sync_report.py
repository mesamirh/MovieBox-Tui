#!/usr/bin/env python3
"""Classifies upstream MovieBox-Tui changes for the Android port.

Used by .github/workflows/upstream-sync.yml (see docs/android/upstream-sync.md); it can also be
run locally. Standard library only.

    upstream_sync_report.py analyze --base <sha> --head <ref> [--repo .]
        [--check "Name=pass|fail|skipped|<text>" ...] [--merge clean|conflicts]
        [--conflict <path> ...] [--markdown report.md] [--json report.json]
    upstream_sync_report.py record --head <ref> --status <status> [--synced] [--repo .]

Categories (per changed file; the overall category is the most severe one):

  C  Breaking: a public item the Android adapter references was removed or its signature
     changed, or the adapter/app no longer builds or passes its tests after the merge.
  B  Needs Android adapter review/update: dependency changes, new providers, persisted data
     formats (config, history, favorites, cache), public API added/removed in modules the
     adapter uses, or upstream edits under android/.
  A  Safe compatible: implementation changes in shared code that keep every referenced
     public item intact (still verified by the tests the workflow runs).
  D  Irrelevant to Android: TUI screens, desktop players and updater, installers, CI,
     documentation — unless the adapter references that exact module.

The static analysis is a heuristic that points reviewers at the right places; the build and
test results recorded with --check are authoritative.
"""
from __future__ import annotations

import argparse
import datetime as dt
import fnmatch
import json
import re
import subprocess
import sys
from dataclasses import dataclass, field
from pathlib import Path

ADAPTER_DIR = "android/rust/moviebox-android/src"
VERSION_FILE = "android/upstream-version.json"
SEVERITY = {"D": 0, "A": 1, "B": 2, "C": 3}
CATEGORY_TITLES = {
    "C": "Breaking changes",
    "B": "Changes requiring Android adapter updates",
    "A": "Safe compatible changes",
    "D": "Changes irrelevant to Android",
}

# Path patterns -> functional areas (Phase 5.3 list plus a few supporting areas).
AREA_RULES: list[tuple[str, str]] = [
    ("src/providers/*/auth*", "Authentication"),
    ("*auth*.rs", "Authentication"),
    ("*token*.rs", "Authentication"),
    ("src/models.rs", "Provider models"),
    ("src/providers/*/models*.rs", "Provider models"),
    ("src/providers/*/types*.rs", "Provider models"),
    ("src/providers/*/adapt*.rs", "Provider models"),
    ("src/providers/*", "Providers"),
    ("*search*", "Search"),
    ("*stream*", "Stream resolution"),
    ("*resolve*", "Stream resolution"),
    ("src/service.rs", "Search"),
    ("src/service.rs", "Stream resolution"),
    ("src/service.rs", "Rust API"),
    ("src/lib.rs", "Rust API"),
    ("src/proxy.rs", "Proxy"),
    ("src/download.rs", "Downloads"),
    ("src/download/*", "Downloads"),
    ("*subtitle*", "Subtitles"),
    ("src/cache.rs", "Cache"),
    ("src/config.rs", "Configuration"),
    ("src/history.rs", "History"),
    ("src/favorites.rs", "Favorites"),
    ("Cargo.toml", "Dependencies"),
    ("Cargo.lock", "Dependencies"),
    ("src/net.rs", "Networking"),
    ("src/logging.rs", "Logging"),
    ("src/tui/*", "TUI"),
    ("src/main.rs", "TUI"),
    ("src/player.rs", "Desktop players"),
    ("src/player/*", "Desktop players"),
    ("src/updater/*", "Desktop updater"),
    ("docs/*", "Documentation"),
    ("*.md", "Documentation"),
    (".github/*", "CI and packaging"),
    ("install.sh", "CI and packaging"),
    ("install.ps1", "CI and packaging"),
    ("packaging/*", "CI and packaging"),
    ("Formula/*", "CI and packaging"),
    ("bucket/*", "CI and packaging"),
    (".cargo/*", "Build configuration"),
    ("tests/*", "Upstream tests"),
    ("android/*", "Android port"),
]

# Desktop-only paths: irrelevant unless the adapter references that module directly.
DESKTOP_ONLY = ["src/tui/*", "src/main.rs", "src/player.rs", "src/player/*", "src/updater/*"]
NON_CODE = [
    "docs/*", "*.md", ".github/*", "install.sh", "install.ps1", "packaging/*", "book.toml",
    "Formula/*", "bucket/*", ".cargo/audit.toml",
    "assets/*", "LICENSE*", ".gitignore", ".gitattributes", "scripts/*", "*.png", "*.jpg",
    "*.gif", "*.svg", "rustfmt.toml", "clippy.toml", "deny.toml", ".githooks/*",
]
# Shared files whose on-disk formats the Android app persists or migrates.
PERSISTED_FORMATS = ["src/config.rs", "src/history.rs", "src/favorites.rs", "src/cache.rs"]


def matches(path: str, patterns: list[str]) -> bool:
    return any(fnmatch.fnmatch(path, p) for p in patterns)


def areas_for(path: str) -> list[str]:
    seen: list[str] = []
    for pattern, area in AREA_RULES:
        if fnmatch.fnmatch(path, pattern) and area not in seen:
            seen.append(area)
    return seen or ["Other"]


# --------------------------------------------------------------------------- git helpers

def git(repo: Path, *args: str, check: bool = True) -> str:
    result = subprocess.run(["git", "-C", str(repo), *args], capture_output=True, text=True)
    if check and result.returncode != 0:
        raise SystemExit(f"git {' '.join(args)} failed: {result.stderr.strip()}")
    return result.stdout


def show(repo: Path, ref: str, path: str) -> str | None:
    result = subprocess.run(["git", "-C", str(repo), "show", f"{ref}:{path}"], capture_output=True, text=True)
    return result.stdout if result.returncode == 0 else None


def changed_files(repo: Path, base: str, head: str) -> list[tuple[str, str, str | None]]:
    """(status letter, path, old path for renames)."""
    out = git(repo, "diff", "--name-status", "-M", f"{base}", f"{head}")
    files = []
    for line in out.splitlines():
        parts = line.split("\t")
        status = parts[0][0]
        if status == "R" and len(parts) == 3:
            files.append(("R", parts[2], parts[1]))
        elif len(parts) >= 2:
            files.append((status, parts[1], None))
    return files


def cargo_version(text: str | None) -> str | None:
    if not text:
        return None
    in_package = False
    for line in text.splitlines():
        stripped = line.strip()
        if stripped.startswith("["):
            in_package = stripped == "[package]"
        elif in_package:
            m = re.match(r'version\s*=\s*"([^"]+)"', stripped)
            if m:
                return m.group(1)
    return None


def dependency_table(text: str | None) -> dict[str, str]:
    """Dependency name -> normalised spec, across all *dependencies tables."""
    deps: dict[str, str] = {}
    if not text:
        return deps
    section = ""
    for raw in text.splitlines():
        line = raw.split("#", 1)[0].strip()
        if line.startswith("["):
            section = line.strip("[]").strip()
            continue
        if section.endswith("dependencies") and "=" in line:
            name, spec = line.split("=", 1)
            deps[f"{section}:{name.strip()}"] = re.sub(r"\s+", "", spec)
    return deps


# --------------------------------------------------------------------------- Rust scanning

_STRING = re.compile(r'"(?:\\.|[^"\\])*"')
_CHAR = re.compile(r"'(?:\\.|[^'\\])'")
_LINE_COMMENT = re.compile(r"//.*")
_BLOCK_COMMENT = re.compile(r"/\*.*?\*/", re.S)
_ITEM = re.compile(
    r"^\s*pub(?:\([^)]*\))?\s+(?:(?:async|const|unsafe|extern\s+\"[^\"]*\")\s+)*"
    r"(fn|struct|enum|trait|type|const|static|mod)\s+([A-Za-z_][A-Za-z0-9_]*)"
)
_FIELD = re.compile(r"^\s*pub\s+([a-z_][a-z0-9_]*)\s*:")
_IMPL = re.compile(r"^\s*impl\b(?:<[^{]*?>)?\s*(?:[A-Za-z0-9_:<>, ]+\s+for\s+)?([A-Za-z_][A-Za-z0-9_]*)")


def strip_code(source: str) -> str:
    source = _BLOCK_COMMENT.sub(lambda m: "\n" * m.group(0).count("\n"), source)
    lines = []
    for line in source.splitlines():
        line = _STRING.sub('""', line)
        line = _CHAR.sub("''", line)
        lines.append(_LINE_COMMENT.sub("", line))
    return "\n".join(lines)


def public_items(source: str | None) -> dict[str, str]:
    """Public items -> whitespace-normalised signature (fn header, struct/enum body, ...).

    Methods are keyed `Type::name`; struct fields `Type.field`.
    """
    if not source:
        return {}
    lines = strip_code(source).splitlines()
    items: dict[str, str] = {}
    depth = 0
    impl_stack: list[tuple[int, str]] = []  # (depth inside the impl block, type name)
    struct_stack: list[tuple[int, str]] = []
    i = 0
    while i < len(lines):
        line = lines[i]
        while impl_stack and depth < impl_stack[-1][0]:
            impl_stack.pop()
        while struct_stack and depth < struct_stack[-1][0]:
            struct_stack.pop()
        item = _ITEM.match(line)
        impl = _IMPL.match(line) if not item else None
        if item:
            kind, name = item.groups()
            owner = impl_stack[-1][1] if impl_stack and kind == "fn" else None
            key = f"{owner}::{name}" if owner else name
            # Collect the signature up to the body/terminator at the item's own depth.
            text, j, local = [], i, 0
            while j < len(lines):
                segment = lines[j]
                text.append(segment)
                arrowless = segment.replace("->", "").replace("=>", "")
                local += arrowless.count("(") + arrowless.count("<") - arrowless.count(")") - arrowless.count(">")
                if kind == "fn" and ("{" in segment or segment.rstrip().endswith(";")) and local <= 0:
                    break
                if kind in ("struct", "enum", "trait") and ("{" in segment or segment.rstrip().endswith(";")):
                    break
                if kind not in ("fn", "struct", "enum", "trait") and segment.rstrip().endswith(";"):
                    break
                j += 1
            signature = " ".join(" ".join(text).split())
            if kind == "fn":
                signature = signature.split("{", 1)[0].strip()
            elif kind in ("struct", "enum"):
                body, k, level = [], j, 0
                for k in range(j, len(lines)):
                    level += lines[k].count("{") - lines[k].count("}")
                    body.append(lines[k])
                    if level <= 0 and "{" in "".join(body):
                        break
                    if level <= 0 and lines[k].rstrip().endswith(";"):
                        break
                signature = " ".join(" ".join(body).split()) if kind == "enum" else signature.split("{", 1)[0].strip()
                if kind == "struct":
                    for field_line in body[1:]:
                        f = _FIELD.match(field_line)
                        if f:
                            items[f"{name}.{f.group(1)}"] = " ".join(field_line.split()).rstrip(",")
            items[key] = signature
        elif impl and line.rstrip().endswith("{"):
            impl_stack.append((depth + 1, impl.group(1)))
        depth += line.count("{") - line.count("}")
        i += 1
    return items


@dataclass
class AdapterRefs:
    modules: set[str]
    names: set[str]
    text: str

    def module_used(self, module: str) -> bool:
        return any(m == module or m.startswith(module + "::") for m in self.modules)

    def item_used(self, key: str) -> bool:
        if "." in key:  # struct field: the owner must be used and the field mentioned
            owner, name = key.split(".", 1)
            return owner in self.names and re.search(rf"\b{re.escape(name)}\b", self.text) is not None
        if "::" in key:
            owner, name = key.split("::", 1)
            return owner in self.names and re.search(rf"(\.|::){re.escape(name)}\s*[(<:]", self.text) is not None
        return key in self.names


def adapter_refs(repo: Path) -> AdapterRefs:
    text = ""
    for path in sorted((repo / ADAPTER_DIR).rglob("*.rs")):
        text += path.read_text(encoding="utf-8", errors="replace") + "\n"
    modules: set[str] = set()
    names: set[str] = set()
    for use in re.finditer(r"\buse\s+moviebox_tui::([^;]+);", text):
        expand_use("", use.group(1), modules, names)
    for path in re.finditer(r"\bmoviebox_tui::((?:[A-Za-z_][A-Za-z0-9_]*::)*[A-Za-z_][A-Za-z0-9_]*)", text):
        segments = path.group(1).split("::")
        names.update(segments)
        for n in range(1, len(segments) + 1):
            if segments[n - 1][:1].islower():
                modules.add("::".join(segments[:n]))
    return AdapterRefs(modules, names, text)


def expand_use(prefix: str, tree: str, modules: set[str], names: set[str]) -> None:
    tree = " ".join(tree.split())
    if "{" in tree:
        head, rest = tree.split("{", 1)
        head = head.strip().rstrip(":").strip()
        inner = rest.rsplit("}", 1)[0]
        base = "::".join(p for p in (prefix, head) if p)
        if base:
            for n, segment in enumerate(base.split("::"), start=1):
                names.add(segment)
                modules.add("::".join(base.split("::")[:n]))
        depth, current = 0, ""
        for ch in inner + ",":
            if ch == "," and depth == 0:
                if current.strip():
                    expand_use(base, current.strip(), modules, names)
                current = ""
                continue
            depth += ch == "{"
            depth -= ch == "}"
            current += ch
        return
    path = tree.split(" as ")[0].strip()
    full = "::".join(p for p in (prefix, path) if p and p != "self")
    segments = full.split("::")
    names.update(segments)
    for n in range(1, len(segments) + 1):
        if segments[n - 1][:1].islower():
            modules.add("::".join(segments[:n]))


def enum_variants(signature: str) -> list[str] | None:
    if " enum " not in f" {signature}" or "{" not in signature:
        return None
    body = signature.split("{", 1)[1].rsplit("}", 1)[0]
    variants, depth, current = [], 0, ""
    for ch in body + ",":
        if ch == "," and depth == 0:
            m = re.match(r"\s*(?:#\[[^\]]*\]\s*)*([A-Za-z_][A-Za-z0-9_]*)", current)
            if m:
                variants.append(" ".join(current.split()))
            current = ""
            continue
        depth += ch in "({<"
        depth -= ch in ")}>"
        current += ch
    return variants


def enum_only_grew(before: str, after: str) -> bool:
    """True when an enum kept every existing variant unchanged and only added new ones."""
    old, new = enum_variants(before), enum_variants(after)
    return old is not None and new is not None and set(old) < set(new)


def module_of(path: str) -> str | None:
    if not path.startswith("src/") or not path.endswith(".rs"):
        return None
    parts = path[len("src/"):-len(".rs")].split("/")
    if parts[-1] in ("mod", "lib", "main"):
        parts = parts[:-1]
    return "::".join(parts)


# --------------------------------------------------------------------------- classification

@dataclass
class FileReport:
    path: str
    status: str
    category: str
    areas: list[str]
    reasons: list[str] = field(default_factory=list)


def classify(repo: Path, base: str, head: str, refs: AdapterRefs) -> list[FileReport]:
    reports = []
    for status, path, old in changed_files(repo, base, head):
        areas = areas_for(path)
        module = module_of(path)
        old_module = module_of(old) if old else module
        directly_used = bool(module and refs.module_used(module)) or bool(old_module and refs.module_used(old_module))
        report = FileReport(path, status, "A", areas)

        if path.startswith("android/") or path.startswith(".github/workflows/android-") or path == ".github/workflows/upstream-sync.yml":
            report.category = "B"
            report.reasons.append("Upstream edited Android port files; merge with care.")
        elif path in (".cargo/config.toml", ".cargo/config", "rust-toolchain.toml", "rust-toolchain"):
            report.category = "B"
            report.reasons.append("Cargo/toolchain configuration also applies to the android/rust workspace.")
        elif path in ("Cargo.toml", "Cargo.lock"):
            before, after = show(repo, base, path), show(repo, head, path)
            if path == "Cargo.toml":
                old_deps, new_deps = dependency_table(before), dependency_table(after)
                changed = sorted(k for k in set(old_deps) | set(new_deps) if old_deps.get(k) != new_deps.get(k))
                if changed:
                    report.category = "B"
                    report.reasons.append("Dependencies changed: " + ", ".join(k.split(":", 1)[1] for k in changed[:12]))
                old_v, new_v = cargo_version(before), cargo_version(after)
                if old_v != new_v:
                    report.reasons.append(f"Upstream version {old_v} -> {new_v}.")
                if not changed and report.category == "A":
                    report.reasons.append("Manifest metadata only.")
            else:
                report.category = "B"
                report.reasons.append("Lockfile changed: android/rust/Cargo.lock must be refreshed.")
        elif matches(path, NON_CODE):
            report.category = "D"
        elif matches(path, DESKTOP_ONLY) and not directly_used:
            report.category = "D"
        elif path.endswith(".rs") and path.startswith("src/"):
            before = show(repo, base, old or path) if status != "A" else None
            after = show(repo, head, path) if status != "D" else None
            old_items, new_items = public_items(before), public_items(after)
            for key in sorted(set(old_items) | set(new_items)):
                was, now = old_items.get(key), new_items.get(key)
                if was == now:
                    continue
                used = refs.item_used(key)
                if was is not None and now is None:
                    change = "removed"
                elif was is None:
                    change = "added"
                else:
                    change = "changed"
                if change == "changed" and used and enum_only_grew(was, now):
                    report.category = max(report.category, "B", key=SEVERITY.get)
                    report.reasons.append(f"`{key}` gained variants (used by the Android adapter): check Android mappings.")
                    continue
                if used and change != "added":
                    report.category = "C"
                    report.reasons.append(f"`{key}` {change} (used by the Android adapter).")
                elif directly_used and change != "changed" and report.category == "A":
                    report.category = "B"
                    report.reasons.append(f"Public `{key}` {change} in a module the adapter uses.")
                elif used:
                    report.reasons.append(f"`{key}` {change}.")
            if status == "A" and fnmatch.fnmatch(path, "src/providers/*/mod.rs"):
                report.category = max(report.category, "B", key=SEVERITY.get)
                report.reasons.append("New provider: consider exposing it in the Android app.")
            if matches(path, PERSISTED_FORMATS) and report.category in ("A",):
                report.category = "B"
                report.reasons.append("Persisted data format code changed: check Android migrations and backups.")
            if status == "D" and directly_used:
                report.category = "C"
                report.reasons.append("File removed but its module is used by the Android adapter.")
            if not report.reasons:
                report.reasons.append("Implementation change; referenced public items unchanged.")
        elif matches(path, ["build.rs", "benches/*", "tests/*", "examples/*"]):
            report.category = "A"
            report.reasons.append("Upstream tests/build helpers; they run in the sync checks.")
        else:
            report.category = "D" if not path.endswith(".rs") else "A"
        reports.append(report)
    return reports


# --------------------------------------------------------------------------- output

def parse_checks(values: list[str]) -> list[tuple[str, str]]:
    checks = []
    for value in values:
        name, _, result = value.partition("=")
        checks.append((name.strip(), result.strip() or "skipped"))
    return checks


def overall_category(files: list[FileReport], checks: list[tuple[str, str]], merge: str) -> str:
    worst = max((f.category for f in files), key=SEVERITY.get, default="D")
    if merge == "conflicts" or any(result == "fail" for _, result in checks):
        return "C"
    return worst


def commit_log(repo: Path, base: str, head: str, limit: int = 40) -> list[str]:
    out = git(repo, "log", "--no-merges", "--format=%h %s", f"{base}..{head}", check=False)
    return out.splitlines()[:limit]


def new_tags(repo: Path, base: str, head: str) -> list[str]:
    out = git(repo, "tag", "--merged", head, "--no-merged", base, "--sort=-creatordate", check=False)
    return [t for t in out.split() if not t.startswith("android-")]


def render_markdown(ctx: dict) -> str:
    files: list[FileReport] = ctx["files"]
    lines = [
        f"# Upstream sync report — {ctx['date']}",
        "",
        f"- Upstream: `{ctx['upstream']}` at `{ctx['head_sha'][:12]}` (version {ctx['head_version'] or 'unknown'})",
        f"- Previously synced: `{ctx['base_sha'][:12]}` (version {ctx['base_version'] or 'unknown'})",
    ]
    if ctx["head_version"] != ctx["base_version"]:
        lines.append(f"- **New upstream release: {ctx['base_version']} → {ctx['head_version']}**")
    if ctx["tags"]:
        lines.append("- New upstream tags: " + ", ".join(f"`{t}`" for t in ctx["tags"][:10]))
    lines += [
        f"- Commits: {ctx['commit_count']}",
        "",
        f"## Overall: {ctx['overall']} — {CATEGORY_TITLES[ctx['overall']]}",
        "",
    ]
    if ctx["merge"] == "conflicts":
        lines += ["**The merge has conflicts that need a human.** Nothing was merged automatically; the "
                  "integration branch still has the last known working Android implementation.", ""]
        lines += [f"- `{p}`" for p in ctx["conflicts"]] + [""]
    if ctx["checks"]:
        lines += ["## Checks", "", "| Check | Result |", "| --- | --- |"]
        icon = {"pass": "✅ pass", "fail": "❌ fail", "skipped": "⏭️ skipped"}
        lines += [f"| {name} | {icon.get(result, result)} |" for name, result in ctx["checks"]]
        lines.append("")
    areas: dict[str, int] = {}
    for f in files:
        if f.category == "D":
            continue
        for area in f.areas:
            areas[area] = areas.get(area, 0) + 1
    if areas:
        lines += ["## Affected areas", "", ", ".join(f"{a} ({n})" for a, n in sorted(areas.items(), key=lambda x: -x[1])), ""]
    for category in ("C", "B", "A", "D"):
        group = [f for f in files if f.category == category]
        if not group:
            continue
        lines += [f"## {category}. {CATEGORY_TITLES[category]} ({len(group)})", ""]
        for f in group[:200]:
            reason = "" if category == "D" else " — " + " ".join(f.reasons[:6])
            lines.append(f"- `{f.path}` ({f.status}; {', '.join(f.areas)}){reason}")
        if len(group) > 200:
            lines.append(f"- … and {len(group) - 200} more")
        lines.append("")
    if ctx["commits"]:
        lines += ["## Upstream commits", ""] + [f"- {c}" for c in ctx["commits"]]
        if ctx["commit_count"] > len(ctx["commits"]):
            lines.append(f"- … and {ctx['commit_count'] - len(ctx['commits'])} more")
        lines.append("")
    lines += [
        "## Next steps",
        "",
        {
            "C": "Do not merge as is. Update the Android adapter (android/rust/moviebox-android) for the "
                 "breaking changes above, or resolve the conflicts, then re-run the checks.",
            "B": "Review the listed files against the adapter and the Android data migrations; merge once "
                 "the checks pass and the review is done.",
            "A": "Compatible. Review and merge once the checks pass.",
            "D": "Nothing affects Android. Review and merge to stay current.",
        }[ctx["overall"]],
        "",
        "_Static analysis is heuristic; build and test results are authoritative. "
        "See docs/android/upstream-sync.md._",
    ]
    return "\n".join(lines) + "\n"


def analyze(args: argparse.Namespace) -> int:
    repo = Path(args.repo).resolve()
    head_sha = git(repo, "rev-parse", args.head).strip()
    base_sha = git(repo, "rev-parse", args.base).strip()
    refs = adapter_refs(repo)
    files = classify(repo, base_sha, head_sha, refs)
    checks = parse_checks(args.check or [])
    commits = commit_log(repo, base_sha, head_sha)
    count = int(git(repo, "rev-list", "--count", "--no-merges", f"{base_sha}..{head_sha}", check=False).strip() or 0)
    ctx = {
        "date": dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%d"),
        "upstream": args.upstream,
        "head_sha": head_sha,
        "base_sha": base_sha,
        "head_version": cargo_version(show(repo, head_sha, "Cargo.toml")),
        "base_version": cargo_version(show(repo, base_sha, "Cargo.toml")),
        "tags": new_tags(repo, base_sha, head_sha),
        "commits": commits,
        "commit_count": count,
        "files": files,
        "checks": checks,
        "merge": args.merge,
        "conflicts": args.conflict or [],
    }
    ctx["overall"] = overall_category(files, checks, args.merge)
    markdown = render_markdown(ctx)
    if args.markdown:
        Path(args.markdown).write_text(markdown, encoding="utf-8")
    else:
        sys.stdout.write(markdown)
    if args.json:
        data = {k: v for k, v in ctx.items() if k != "files"}
        data["files"] = [f.__dict__ for f in files]
        Path(args.json).write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
    return 0


def record(args: argparse.Namespace) -> int:
    """Records the upstream commit the Android port is now based on."""
    repo = Path(args.repo).resolve()
    path = repo / VERSION_FILE
    data = json.loads(path.read_text(encoding="utf-8"))
    data["upstreamCommit"] = git(repo, "rev-parse", args.head).strip()
    data["upstreamVersion"] = cargo_version(show(repo, args.head, "Cargo.toml")) or data.get("upstreamVersion")
    data["compatibilityStatus"] = args.status
    if args.synced:
        data["lastSuccessfulSync"] = dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    path.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)
    a = sub.add_parser("analyze")
    a.add_argument("--repo", default=".")
    a.add_argument("--base", required=True)
    a.add_argument("--head", required=True)
    a.add_argument("--upstream", default="mesamirh/MovieBox-Tui main")
    a.add_argument("--check", action="append", help='"Name=pass|fail|skipped"')
    a.add_argument("--merge", choices=["clean", "conflicts", "not-attempted"], default="not-attempted")
    a.add_argument("--conflict", action="append")
    a.add_argument("--markdown")
    a.add_argument("--json")
    a.set_defaults(func=analyze)
    r = sub.add_parser("record")
    r.add_argument("--repo", default=".")
    r.add_argument("--head", required=True)
    r.add_argument("--status", required=True, choices=["compatible", "needs-review", "adapter-update-required", "broken"])
    r.add_argument("--synced", action="store_true", help="all checks passed: update lastSuccessfulSync")
    r.set_defaults(func=record)
    args = parser.parse_args(argv)
    return args.func(args)


if __name__ == "__main__":
    sys.exit(main())
