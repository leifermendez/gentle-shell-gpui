#!/usr/bin/env python3
"""Build a searchable file index from source comments and docs/file-map.md."""

import argparse
from collections import defaultdict
from fnmatch import fnmatchcase
from pathlib import Path
import re
import subprocess
import sys
from urllib.parse import quote


def header(path: Path) -> str:
    """Read only the opening comment, not the whole source or any binary."""
    if path.suffix not in {
        ".rs", ".js", ".ts", ".mjs", ".css", ".html", ".py", ".swift",
        ".ps1", ".sh", ".cmd", ".iss",
    }:
        return ""
    with path.open("rb") as source:
        lines = source.read(4096).decode("utf-8-sig", errors="replace").splitlines()
    words = []
    for line in lines:
        if not words and (not line.strip() or line.startswith(("#!", "@echo", "<!doctype"))):
            continue
        match = re.match(r'^(?://! |// |# |/\* |<!-- |; |"""|rem )(.+)', line)
        if not match:
            break
        words.append(match[1].removesuffix('"""').removesuffix("-->").removesuffix("*/").strip())
    # Keep short introductory sentences with the explanation that follows.
    text = " ".join(words)
    for end in re.finditer(r"\.(?=\s+[A-Z])", text):
        if end.end() >= 48:
            return text[:end.end()]
    return text


def read_rules(guide: Path) -> dict[str, list[tuple[str, str]]]:
    rules = defaultdict(list)
    table = guide.read_text(encoding="utf-8").partition("## Purposes outside source headers\n")[2]
    for path, purpose in re.findall(r"^\| `([^`]+)` \| ([^|\n]+) \|$", table, re.M):
        folder, _, pattern = path.rpartition("/")
        rules[folder].append((pattern, purpose))
    if not rules:
        raise SystemExit(f"No purpose table found in {guide}")
    return rules


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--untracked", action="store_true", help="include new, non-ignored files")
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    rules = read_rules(root / "docs/file-map.md")
    flags = ["--others", "--exclude-standard"] if args.untracked else []
    files = subprocess.check_output(["git", "ls-files", "-z", "--cached", *flags], cwd=root)
    paths = set(files.decode("utf-8").split("\0")) - {"", "target/file-map.md"}
    output = root / "target/file-map.md"
    output.parent.mkdir(exist_ok=True)
    missing = count = 0
    with output.open("w", encoding="utf-8", newline="\n") as index:
        index.write("# File index\n\n[Scope and review findings](../docs/file-map.md)\n")
        group = None
        for name in sorted(paths, key=lambda name: name.rpartition("/")):
            path = root / name
            if not path.is_file() or path.is_symlink():
                continue
            count += 1
            folder, _, filename = name.rpartition("/")
            purpose = next(
                (why for pattern, why in rules.get(folder, []) if fnmatchcase(filename, pattern)),
                "",
            ) or header(path)
            if not purpose:
                print(f"Missing purpose: {name}", file=sys.stderr)
                missing += 1
            if folder != group:
                index.write(f"\n## {folder or 'Root'}\n\n")
                group = folder
            # Rustdoc cross-references and HTML examples belong to the source.
            text = re.sub(r"\[(`[^`]+`)\]", r"\1", purpose).replace("<", "&lt;")
            index.write(f"- [`{name}`](../{quote(name)}) — {text}\n")
    print(f"{output}: {count} files, {missing} missing purposes")
    return int(missing != 0)


if __name__ == "__main__":
    sys.exit(main())
