#!/usr/bin/env python3
"""Writes oxide-lang-rust's lint catalogues (src/lints.tsv and its tooling's
src/tooling/rust/clippy-lints.tsv, D-710) from the
toolchain's own lists:

    rustc -W help > rustc.txt
    clippy-driver rustc -W help > clippy.txt
    python3 tools/rust-lints.py rustc.txt clippy.txt \
        crates/oxide-lang-rust/src/lints.tsv \
        crates/oxide-lang-rust/src/tooling/rust/clippy-lints.tsv

Each line: tool, name (as diagnostics name it: underscores), default level,
group, meaning.
"""
import re
import sys

RUSTC_GROUPS = [
    "unused", "nonstandard-style", "future-incompatible", "let-underscore",
    "rust-2018-idioms", "rust-2018-compatibility", "rust-2021-compatibility",
    "rust-2024-compatibility", "keyword-idents", "refining-impl-trait",
    "deprecated-safe", "unknown-or-malformed-diagnostic-attributes",
]
CLIPPY_GROUPS = [
    "correctness", "suspicious", "style", "complexity", "perf", "pedantic",
    "restriction", "nursery", "cargo",
]
LINT = re.compile(r"^\s+(\S+)\s+(allow|warn|deny|forbid)\s+(.*)$")


def parse(text):
    lints, groups, section = [], {}, None
    for line in text.splitlines():
        if line.startswith("Lint checks provided by") or line.startswith("Lint checks loaded by"):
            section = "lints"
            continue
        if line.startswith("Lint groups"):
            section = "groups"
            continue
        if line.startswith("Lint tools"):
            section = None
            continue
        if section == "lints":
            m = LINT.match(line)
            if m and m.group(1) != "name":
                lints.append((m.group(1), m.group(2), m.group(3).strip()))
        elif section == "groups":
            parts = line.strip().split(None, 1)
            if len(parts) == 2 and parts[0] not in ("name", "----"):
                groups[parts[0]] = [s.strip() for s in parts[1].split(",")]
    return lints, groups


def main():
    rustc_lints, rustc_groups = parse(open(sys.argv[1]).read())
    clippy_lints, clippy_groups = parse(open(sys.argv[2]).read())
    out = []
    for name, level, meaning in rustc_lints:
        group = next((g for g in RUSTC_GROUPS if name in rustc_groups.get(g, [])), "other")
        out.append(("rustc", name.replace("-", "_"), level, group, meaning))
    for name, level, meaning in clippy_lints:
        if not name.startswith("clippy::"):
            continue
        group = next(
            (g for g in CLIPPY_GROUPS if name in clippy_groups.get("clippy::" + g, [])),
            "other",
        )
        out.append(("clippy", name.replace("-", "_"), level, group, meaning))
    # rustc's for the language, Clippy's for its tooling (ADR 0021).
    with open(sys.argv[3], "w") as rustc, open(sys.argv[4], "w") as clippy:
        for row in out:
            f = clippy if row[0] == "clippy" else rustc
            f.write("\t".join(s.replace("\t", " ") for s in row) + "\n")


main()
