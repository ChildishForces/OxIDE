#!/usr/bin/env python3
"""OxIDE's GitHub releases that have no notes for users yet, with their pull requests.

  releases.py                 the missing releases, newest first
  releases.py --all           every release, with notes or not
  releases.py --pr 212 213    those pull requests' descriptions, in full

Needs `gh`, signed in. Reads only: it changes nothing.
"""
import argparse, json, pathlib, re, subprocess, sys
from concurrent.futures import ThreadPoolExecutor

REPO = "ChildishForces/OxIDE"
SITE = pathlib.Path(__file__).resolve().parents[4]
INTERNAL = re.compile(r"^(test|ci|build|chore|refactor|style|docs)\b", re.I)


def gh(*args):
    p = subprocess.run(["gh", *args], capture_output=True, text=True)
    if p.returncode:
        sys.exit(f"gh {' '.join(args[:3])}: {p.stderr.strip()}")
    return p.stdout


def pulls(numbers):
    """Each pull request's title, body and files, 40 to a request."""
    owner, name = REPO.split("/")

    def some(batch):
        fields = " ".join(
            f"p{n}: pullRequest(number:{n}) {{ number title body files(first:100) {{ totalCount nodes {{ path }} }} }}"
            for n in batch
        )
        q = f'query {{ repository(owner:"{owner}", name:"{name}") {{ {fields} }} }}'
        return json.loads(gh("api", "graphql", "-f", f"query={q}"))["data"]["repository"].values()

    with ThreadPoolExecutor(4) as pool:
        batches = pool.map(some, [numbers[i : i + 40] for i in range(0, len(numbers), 40)])
        return {p["number"]: p for batch in batches for p in batch if p}


def docs(pr):
    """The documentation pages it changed."""
    paths = [f["path"] for f in pr["files"]["nodes"]]
    pages = [p for p in paths if re.match(r"crates/.*/docs/.*\.md$|docs/plugins\.md$", p)]
    if pages:
        return ", ".join(sorted({pathlib.Path(p).stem for p in pages}))
    return "none (over 100 files: check)" if pr["files"]["totalCount"] > 100 else "none"


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--all", action="store_true")
    ap.add_argument("--pr", nargs="+", type=int)
    a = ap.parse_args()

    if a.pr:
        for n, p in pulls(a.pr).items():
            print(f"\n##### #{n} {p['title']}\n\n{p['body'].strip()}")
        return

    have = set(re.findall(r"version: '([^']+)'", (SITE / "src/lib/changelog.ts").read_text()))
    rels = json.loads(gh("api", f"repos/{REPO}/releases?per_page=100", "--paginate"))
    rels = [r for r in rels if not r["draft"] and (a.all or not (r["tag_name"].lstrip("v") in have or "<!-- /changelog -->" in (r["body"] or "")))]
    rels.sort(key=lambda r: r["published_at"], reverse=True)
    if not rels:
        print("Every release has its notes.")
        return

    for r in rels:
        r["body"] = r["body"] or ""
        r["prs"] = list(dict.fromkeys(int(n) for n in re.findall(rf"{REPO}/pull/(\d+)", r["body"])))
    prs = pulls(sorted({n for r in rels for n in r["prs"]}))

    for r in rels:
        dmg = any(x["name"].endswith(".dmg") for x in r["assets"])
        pre = ", prerelease" if r["prerelease"] else ""
        print(f"\n=== {r['tag_name'].lstrip('v')}  {r['published_at'][:10]}{pre}{'' if dmg else '  (no disk image attached)'}")
        for n in r["prs"]:
            if p := prs.get(n):
                kind = "internal?" if INTERNAL.match(p["title"]) else f"docs: {docs(p)}"
                print(f"  #{n} {p['title']}  [{kind}]")
        if not r["prs"]:
            print("  No pull requests listed. Its notes:\n" + r["body"])


main()
