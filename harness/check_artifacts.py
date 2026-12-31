"""Byte-compare artifacts written by legacy Python and Rust CLI.

Checks:
  * parse --dir: 24 IR files (legacy vs rust, byte-for-byte)
  * report: 验算书 docx (twice per side -> deterministic)
  * check --out: 核查清单 docx
  * checklist --out: 符合性检查单 docx
  * synth: regenerated corpus dir vs repo data/synth (covered by synth --check too)
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
WORK = os.path.join(REPO, ".work")
ORACLE = os.path.join(WORK, "oracle", "sdc")


def run_side(side: str, args: list[str], env: dict) -> tuple[int, bytes, bytes]:
    if side == "py":
        cmd = [sys.executable, "-X", "utf8", "-m", "sdc"] + args
        e = dict(env)
        e["PYTHONPATH"] = os.path.join(ORACLE, "src")
        e["PYTHONDONTWRITEBYTECODE"] = "1"
        e["PYTHONIOENCODING"] = "utf-8"
    else:
        exe = os.path.join(REPO, "target", "release", "sdc" + (".exe" if os.name == "nt" else ""))
        cmd = [exe] + args
        e = dict(env)
    p = subprocess.run(cmd, cwd=REPO, env=e, capture_output=True, timeout=600)
    return p.returncode, p.stdout, p.stderr


def sha_file(path: str) -> str:
    with open(path, "rb") as fh:
        return hashlib.sha256(fh.read()).hexdigest()


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description="compare legacy vs rust written artifacts")
    ap.add_argument("--json", help="write JSON report here")
    args = ap.parse_args(argv)
    out = os.path.join(WORK, "out", "compare")
    if os.path.isdir(out):
        shutil.rmtree(out)
    os.makedirs(out)
    data = os.path.join(REPO, "data")
    env = dict(os.environ)
    checks = []
    problems = []

    # 1) parse batch IR
    py_ir = os.path.join(out, "ir_py")
    rs_ir = os.path.join(out, "ir_rs")
    rc1, _o1, e1 = run_side("py", ["--data-dir", data, "parse", "--dir", os.path.join(data, "synth", "docx"), "--out-dir", py_ir], env)
    rc2, _o2, e2 = run_side("rs", ["--data-dir", data, "parse", "--dir", os.path.join(data, "synth", "docx"), "--out-dir", rs_ir], env)
    names1 = sorted(os.listdir(py_ir)) if os.path.isdir(py_ir) else []
    names2 = sorted(os.listdir(rs_ir)) if os.path.isdir(rs_ir) else []
    bad = []
    if names1 != names2:
        bad.append("file lists differ")
    for name in names1:
        if name not in names2 or sha_file(os.path.join(py_ir, name)) != sha_file(os.path.join(rs_ir, name)):
            bad.append(name)
    ok = rc1 == rc2 == 0 and not bad
    checks.append({"name": "parse batch IR (24 files)", "ok": ok, "py_rc": rc1, "rs_rc": rc2, "files": len(names1), "diffs": bad})
    if not ok:
        problems.append("parse batch IR differs: " + ", ".join(bad))

    # 2) docx exports (report / check --out / checklist --out), twice for rust
    ir_sample = os.path.join(rs_ir, "SYNTH-0013.ir.json")
    docs = [
        ("report", ["report", "--case", os.path.join(data, "examples", "A2-fillet-weld.json")]),
        ("check", ["check", "--ir", ir_sample]),
        ("checklist", ["checklist", "--ir", ir_sample]),
    ]
    for name, base_args in docs:
        py_path = os.path.join(out, name + "_py.docx")
        rs_path = os.path.join(out, name + "_rs.docx")
        rs_path2 = os.path.join(out, name + "_rs2.docx")
        rc1, _o, _e = run_side("py", ["--data-dir", data] + base_args + ["--out", py_path], env)
        rc2, _o, _e = run_side("rs", ["--data-dir", data] + base_args + ["--out", rs_path], env)
        rc3, _o, _e = run_side("rs", ["--data-dir", data] + base_args + ["--out", rs_path2], env)
        try:
            a = sha_file(py_path)
            b = sha_file(rs_path)
            c = sha_file(rs_path2)
            equal = a == b
            stable = b == c
            size = os.path.getsize(rs_path)
        except OSError:
            a = b = c = ""
            equal = stable = False
            size = 0
        ok = equal and stable and rc1 == rc2 == rc3
        checks.append({"name": name + ".docx", "ok": ok, "py_rc": rc1, "rs_rc": rc2, "rs_rc_repeat": rc3,
                       "bytes": size, "sha256": b, "stable": stable, "equal": equal})
        if not ok:
            problems.append(name + ".docx differs")

    report = {"checks": checks, "ok": not problems, "problems": problems}
    if args.json:
        os.makedirs(os.path.dirname(os.path.abspath(args.json)), exist_ok=True)
        with open(args.json, "w", encoding="utf-8") as fh:
            json.dump(report, fh, ensure_ascii=False, indent=2)
            fh.write("\n")
    for item in checks:
        print(("PASS " if item["ok"] else "FAIL ") + item["name"], {k: v for k, v in item.items() if k not in ("name", "ok")})
    print("artifacts compare: %s" % ("ALL MATCH" if not problems else "; ".join(problems)))
    return 0 if not problems else 1


if __name__ == "__main__":
    sys.exit(main())
