"""Freeze / verify the sha256 of every file under data/ (口径 K8 data pack).

Usage:
  python tools/check_data_sha256.py --write
  python tools/check_data_sha256.py [--legacy-src DIR]
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
MANIFEST = os.path.join(REPO, "harness", "reference", "data_pack.sha256.json")


def data_files(root: str) -> list[str]:
    out = []
    for current, dirs, files in os.walk(root):
        dirs[:] = sorted(dirs)
        for name in sorted(files):
            rel = os.path.relpath(os.path.join(current, name), root).replace(os.sep, "/")
            out.append(rel)
    return sorted(out)


def sha256(path: str) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 16), b""):
            h.update(chunk)
    return h.hexdigest()


def pack(prefix: str) -> dict:
    root = os.path.join(prefix, "data")
    if not os.path.isdir(root):
        raise SystemExit("data directory not found: " + root)
    return {rel: sha256(os.path.join(root, *rel.split("/"))) for rel in data_files(root)}


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description="data pack sha256 freeze")
    ap.add_argument("--write", action="store_true", help="write the manifest from data/")
    ap.add_argument("--legacy-src", help="also verify legacy-src/data matches the manifest")
    args = ap.parse_args(argv)
    current = pack(REPO)
    if args.write:
        os.makedirs(os.path.dirname(MANIFEST), exist_ok=True)
        with open(MANIFEST, "w", encoding="utf-8", newline="\n") as fh:
            json.dump(current, fh, ensure_ascii=False, indent=2, sort_keys=True)
            fh.write("\n")
        print("wrote manifest: %d files -> %s" % (len(current), MANIFEST))
        return 0
    with open(MANIFEST, "r", encoding="utf-8") as fh:
        expected = json.load(fh)
    problems = []
    if current != expected:
        for rel in sorted(set(current) | set(expected)):
            if current.get(rel) != expected.get(rel):
                problems.append("data/" + rel)
    if args.legacy_src:
        legacy = pack(os.path.abspath(args.legacy_src))
        if legacy != expected:
            for rel in sorted(set(legacy) | set(expected)):
                if legacy.get(rel) != expected.get(rel):
                    problems.append("legacy/data/" + rel)
    if problems:
        print("data pack sha256 mismatch (%d):" % len(problems))
        for item in problems[:20]:
            print("  - " + item)
        return 1
    print("data pack sha256 frozen: %d files match" % len(expected))
    return 0


if __name__ == "__main__":
    sys.exit(main())
