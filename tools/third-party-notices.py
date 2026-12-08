#!/usr/bin/env python3
"""Write THIRD-PARTY-NOTICES.txt: the licenses of everything OxIDE ships that
isn't its own (D-1102).

    python3 tools/third-party-notices.py

It covers:
- the Rust crates the `oxide` binary links, on every platform (the normal
  dependencies of `oxide-app`, followed through the workspace), from
  `cargo metadata`, with each crate's own license and notice files;
- the crates in the HTTP Client's script engine (`oxide-lang-http/scripts`,
  a WASM component built into the binary), from its own lock file;
- the files OxIDE bundles from other projects (grammars, highlight queries,
  icons, keymaps, schemas, fonts): every LICENSE*, NOTICE* and COPYING* file
  under `crates/`, with the folder it covers.

Identical texts are written once, with the packages they apply to. A crate
without a license file of its own gets its license's standard text, taken
from another crate's file (one named for it, as LICENSE-MIT, or the only
file of a crate under that license alone; Cargo's `license` field names it).

The file starts with the SHA-256 of its inputs (both lock files and the
bundled license files, as `inputs_sha256` in oxide-app's
`tests/third_party_notices.rs` computes it); that test fails when they've
changed and the file wasn't written again. `tools/make-app.sh` copies the file
into the app and the DMG.
"""

import hashlib
import json
import os
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "THIRD-PARTY-NOTICES.txt")
SCRIPTS = os.path.join(ROOT, "crates", "oxide-lang-http", "scripts")
LICENSE_NAME = re.compile(r"^(LICEN[CS]E|NOTICE|COPYING|COPYRIGHT|UNLICENSE)", re.I)
SKIP_DIRS = {"target", "node_modules", ".git"}


def bundled_license_files():
    """Every license or notice file under crates/, as sorted relative paths
    (forward slashes), skipping build output. Must match the test's walk."""
    found = []
    for dirpath, dirnames, filenames in os.walk(os.path.join(ROOT, "crates")):
        dirnames[:] = [d for d in dirnames if d not in SKIP_DIRS]
        for f in filenames:
            if LICENSE_NAME.match(f):
                rel = os.path.relpath(os.path.join(dirpath, f), ROOT)
                found.append(rel.replace(os.sep, "/"))
    return sorted(found, key=lambda p: p.encode())


def inputs_sha256():
    h = hashlib.sha256()
    for rel in ["Cargo.lock", "crates/oxide-lang-http/scripts/Cargo.lock"]:
        h.update(rel.encode() + b"\n")
        h.update(open(os.path.join(ROOT, rel), "rb").read())
    for rel in bundled_license_files():
        h.update(rel.encode() + b"\n")
        h.update(open(os.path.join(ROOT, rel), "rb").read())
    return h.hexdigest()


def metadata(cwd):
    out = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked"],
        cwd=cwd, check=True, capture_output=True,
    ).stdout
    return json.loads(out)


def shipped_packages(meta, roots):
    """Packages reached from `roots` through normal dependencies (any
    platform), excluding the workspace's own."""
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    pkgs = {p["id"]: p for p in meta["packages"]}
    members = set(meta["workspace_members"])
    seen, stack = set(), list(roots)
    while stack:
        i = stack.pop()
        if i in seen:
            continue
        seen.add(i)
        for d in nodes[i]["deps"]:
            if any(k["kind"] is None for k in d["dep_kinds"]):
                stack.append(d["pkg"])
    return [pkgs[i] for i in seen if i not in members]


def read(path):
    with open(path, "rb") as f:
        return f.read().decode("utf-8", "replace").replace("\r\n", "\n").strip("\n")


def crate_texts(pkg):
    d = os.path.dirname(pkg["manifest_path"])
    files = []
    if pkg.get("license_file"):
        files.append(os.path.join(d, pkg["license_file"]))
    for f in sorted(os.listdir(d)):
        p = os.path.join(d, f)
        if LICENSE_NAME.match(f) and os.path.isfile(p) and p not in files:
            files.append(p)
    return [(os.path.basename(p), read(p)) for p in files]


def spdx_ids(expr):
    return sorted(set(re.findall(r"[A-Za-z0-9.\-+]+", expr or "")) - {"OR", "AND", "WITH"})


# A license file's name says which license it holds (LICENSE-MIT,
# LICENSE-APACHE); the standard texts for crates without one come from those.
STANDARD_FILE = {
    "MIT": re.compile(r"^LICEN[CS]E[-_.]?MIT", re.I),
    "Apache-2.0": re.compile(r"^LICEN[CS]E[-_.]?APACHE", re.I),
    "Zlib": re.compile(r"^LICEN[CS]E[-_.]?ZLIB", re.I),
    "Unlicense": re.compile(r"^UNLICENSE", re.I),
    "BSD-3-Clause": re.compile(r"^LICEN[CS]E[-_.]?BSD", re.I),
}


def main():
    sha = inputs_sha256()
    groups = []  # (title, [(package label, expr, [(file, text)])])
    meta = metadata(ROOT)
    app = [p["id"] for p in meta["packages"] if p["name"] == "oxide-app"]
    groups.append(("Rust crates in the oxide binary", shipped_packages(meta, app)))
    smeta = metadata(SCRIPTS)
    groups.append((
        "Rust crates in the HTTP Client's script engine",
        shipped_packages(smeta, smeta["workspace_members"]),
    ))

    entries = []  # (section, label, expr, [(file, text)])
    standard = {}
    for title, pkgs in groups:
        for p in sorted(pkgs, key=lambda p: (p["name"], p["version"])):
            texts = crate_texts(p)
            ids = spdx_ids(p.get("license"))
            if len(ids) == 1 and len(texts) == 1 and ids[0] not in standard:
                standard[ids[0]] = texts[0][1]
            for f, t in texts:
                for id_, pat in STANDARD_FILE.items():
                    if pat.match(f) and id_ not in standard:
                        standard[id_] = t
            entries.append((title, f"{p['name']} {p['version']}", p.get("license") or "", texts, p))
    missing = []
    for i, (title, label, expr, texts, p) in enumerate(entries):
        if texts:
            continue
        ids = [x for x in spdx_ids(expr) if x in standard]
        if not ids:
            missing.append(f"{label} ({expr or 'no license'})")
            continue
        entries[i] = (title, label, expr, [(f"{x} (standard text)", standard[x]) for x in ids], p)
    if missing:
        sys.exit("no license text for: " + ", ".join(missing))

    bundled = {}
    for rel in bundled_license_files():
        bundled.setdefault(os.path.dirname(rel), []).append(
            (os.path.basename(rel), read(os.path.join(ROOT, rel))))

    # Each distinct text once, with what it covers.
    texts, order = {}, []
    def cover(text, who):
        k = hashlib.sha256(text.encode()).hexdigest()
        if k not in texts:
            texts[k] = (text, [])
            order.append(k)
        texts[k][1].append(who)
        return order.index(k) + 1

    lines = [
        "OxIDE: third-party notices",
        f"inputs_sha256: {sha}",
        "",
        "OxIDE is licensed under the Apache License, Version 2.0 (LICENSE, NOTICE).",
        "It includes the third-party software listed below, under the licenses",
        "that follow. Written by tools/third-party-notices.py; don't edit by hand.",
        "",
    ]
    section = None
    for title, label, expr, ts, p in entries:
        if title != section:
            section = title
            lines += ["", "=" * 78, title, "=" * 78, ""]
        refs = [cover(t, f"{label} ({f})") for f, t in ts]
        repo = p.get("repository") or ""
        lines.append(f"{label}  {expr}  {repo}".rstrip() + "  [" + ", ".join(f"#{r}" for r in refs) + "]")
    lines += ["", "=" * 78, "Files bundled from other projects (in OxIDE's source tree)", "=" * 78, ""]
    for folder in sorted(bundled):
        refs = [cover(t, f"{folder}/{f}") for f, t in bundled[folder]]
        lines.append(f"{folder}/  [" + ", ".join(f"#{r}" for r in refs) + "]")
    lines += ["", "=" * 78, "License texts", "=" * 78]
    for n, k in enumerate(order, 1):
        text, who = texts[k]
        lines += ["", "-" * 78, f"#{n}, for:"] + [f"  {w}" for w in who] + ["-" * 78, "", text]
    with open(OUT, "w", newline="\n") as f:
        f.write("\n".join(lines) + "\n")
    print(f"wrote {os.path.relpath(OUT, ROOT)}: {len(entries)} crates, "
          f"{len(bundled)} bundled folders, {len(order)} distinct texts, "
          f"{os.path.getsize(OUT) // 1024} KiB")


if __name__ == "__main__":
    main()
