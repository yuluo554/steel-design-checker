"""Prepare .work/ for the steel-design-checker differential and bench harnesses.

Steps:
  1. .work/oracle/sdc <- legacy branch (git archive legacy, or --legacy-src DIR).
  2. .work/{py,rs,out,suite,bench-py,bench-rs} writable scratch dirs.
  3. .work/ir <- batch IR produced by the legacy Python CLI (shared read-only input
     for bench --parse/--audit on both sides).
"""
from __future__ import annotations

import argparse
import io
import os
import shutil
import subprocess
import sys
import tarfile

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
WORK = os.path.join(REPO, ".work")
ORACLE = os.path.join(WORK, "oracle", "sdc")


def extract_legacy(legacy_src: str | None) -> None:
    if os.path.isdir(ORACLE):
        shutil.rmtree(ORACLE)
    os.makedirs(ORACLE, exist_ok=True)
    if legacy_src:
        shutil.copytree(legacy_src, ORACLE, dirs_exist_ok=True)
        return
    proc = subprocess.run(["git", "-C", REPO, "archive", "--format=tar", "legacy"], capture_output=True)
    if proc.returncode != 0:
        raise SystemExit(
            "git archive legacy failed: "
            + proc.stderr.decode("utf-8", "replace")
            + "\n(hint: pass --legacy-src <dir> pointing to a legacy checkout)"
        )
    with tarfile.open(fileobj=io.BytesIO(proc.stdout)) as tf:
        try:
            tf.extractall(ORACLE, filter="data")
        except TypeError:  # Python < 3.12
            tf.extractall(ORACLE)


def seed_dirs() -> None:
    for name in ("py", "rs", "out", "suite", "bench-py", "bench-rs", "ir"):
        d = os.path.join(WORK, name)
        if os.path.isdir(d):
            shutil.rmtree(d)
        os.makedirs(d)


def build_ir() -> None:
    env = dict(os.environ)
    env["PYTHONPATH"] = os.path.join(ORACLE, "src")
    env["PYTHONDONTWRITEBYTECODE"] = "1"
    env["PYTHONIOENCODING"] = "utf-8"
    data = os.path.join(REPO, "data")
    ir_dir = os.path.join(WORK, "ir")
    proc = subprocess.run(
        [sys.executable, "-X", "utf8", "-m", "sdc", "--data-dir", data,
         "parse", "--dir", os.path.join(data, "synth", "docx"), "--out-dir", ir_dir],
        cwd=REPO, env=env, capture_output=True, timeout=300,
    )
    if proc.returncode != 0:
        raise SystemExit("legacy parse failed: " + proc.stderr.decode("utf-8", "replace")[:500])
    count = len([n for n in os.listdir(ir_dir) if n.endswith(".ir.json")])
    print("legacy IR files:", count)


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description="prepare .work/ for sdc diff/bench harnesses")
    ap.add_argument("--legacy-src", help="existing legacy checkout to use as the oracle")
    ap.add_argument("--skip-ir", action="store_true")
    args = ap.parse_args(argv)
    os.makedirs(WORK, exist_ok=True)
    extract_legacy(args.legacy_src)
    seed_dirs()
    if not args.skip_ir:
        build_ir()
    print("prepared:", WORK)
    return 0


if __name__ == "__main__":
    sys.exit(main())
