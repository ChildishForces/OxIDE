#!/usr/bin/env python3
"""Rust's intentions catalogue (S23): rust-analyzer's assists, each with
its description and its before/after example, read from the doc comments
of `ra_ap_ide_assists`'s handlers (`// Assist: id`). Writes assists.json
beside this script. Usage: generate.py <ra_ap_ide_assists source folder>.
The text is rust-analyzer's (MIT OR Apache-2.0; LICENSE-rust-analyzer)."""
import json, os, re, sys

src = os.path.join(sys.argv[1], "src", "handlers")
out = []
for name in sorted(os.listdir(src)):
    if not name.endswith(".rs"):
        continue
    lines = open(os.path.join(src, name), encoding="utf-8").read().split("\n")
    i = 0
    while i < len(lines):
        m = re.match(r"^// Assist: (\w+)\s*$", lines[i])
        if not m:
            i += 1
            continue
        aid = m.group(1)
        i += 1
        block = []
        while i < len(lines) and lines[i].startswith("//"):
            block.append(lines[i][3:] if lines[i].startswith("// ") else lines[i][2:])
            i += 1
        text = "\n".join(block)
        fences = [k for k, l in enumerate(block) if l.startswith("```")]
        desc = "\n".join(block[: fences[0]] if fences else block).strip()
        def code(a, b):
            body = "\n".join(block[a + 1 : b])
            return body.replace("$0", "").replace("┃", "")
        before = code(fences[0], fences[1]) if len(fences) >= 2 else ""
        after = code(fences[2], fences[3]) if len(fences) >= 4 else ""
        out.append({"id": aid, "description": desc, "before": before, "after": after})
assert len(out) > 100, len(out)
here = os.path.dirname(os.path.abspath(__file__))
with open(os.path.join(here, "assists.json"), "w", encoding="utf-8") as f:
    json.dump(out, f, ensure_ascii=False, indent=1)
    f.write("\n")
print(len(out), "assists")
