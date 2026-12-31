//! CLI contract tests: spawn the built sdc binary and check stdout / stderr /
//! exit codes (0 ok / 1 degraded / 2 bad input).

use organ_core::json::JsonValue;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("sdc-cli-{}-{}-{}", std::process::id(), tag, n));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn run(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_sdc"))
        .args(args)
        .current_dir(repo_root())
        .output()
        .expect("spawn sdc");
    let code = out.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    (code, stdout, stderr)
}

fn parse_out(stdout: &str) -> JsonValue {
    organ_core::json::parse(stdout.trim_end()).expect("stdout must be JSON")
}

#[test]
fn version_and_argparse_errors() {
    let (code, out, err) = run(&["--version"]);
    assert_eq!(code, 0);
    assert_eq!(out.trim(), "sdc 0.1.1");
    assert!(err.is_empty());

    let (code, out, err) = run(&["--help"]);
    assert_eq!(code, 0);
    assert!(out.contains("usage: sdc"), "{}", out);
    assert!(err.is_empty());

    let (code, out, err) = run(&[]);
    assert_eq!(code, 2);
    assert!(out.contains("usage: sdc"));
    assert!(err.is_empty());

    let (code, out, err) = run(&["bogus"]);
    assert_eq!(code, 2);
    assert!(out.is_empty());
    assert!(err.contains("invalid choice: 'bogus'"), "{}", err);

    let (code, out, err) = run(&["--data-dir", "data", "run"]);
    assert_eq!(code, 2);
    assert!(out.is_empty());
    assert!(
        err.contains("the following arguments are required: --case"),
        "{}",
        err
    );

    let (code, out, _err) = run(&["--data-dir", "data", "run", "--nope"]);
    assert_eq!(code, 2);
    assert!(out.is_empty());
}

#[test]
fn selfcheck_json_on_repo_data() {
    let (code, out, err) = run(&["--data-dir", "data", "selfcheck", "--json"]);
    assert_eq!(code, 0, "{} {}", out, err);
    let payload = parse_out(&out);
    assert!(matches!(payload.get("ok"), Some(JsonValue::Bool(true))));
    assert!(payload
        .get("data_fingerprint")
        .and_then(|v| v.as_str())
        .unwrap()
        .starts_with("235a0c1453ad"));
    assert_eq!(
        payload
            .get("counts")
            .unwrap()
            .get("clause")
            .unwrap()
            .get("total")
            .and_then(|v| v.as_i64()),
        Some(161)
    );
}

#[test]
fn run_repo_example_is_blocked_with_exit_code_1() {
    let (code, out, err) = run(&[
        "--data-dir",
        "data",
        "run",
        "--case",
        "data/examples/A2-fillet-weld.json",
    ]);
    assert_eq!(code, 1);
    assert!(err.is_empty());
    assert!(out.contains("结论：blocked"), "{}", out);
    assert!(out.contains("拒算依据"));
    assert!(out.contains("status=located"));
    assert!(out.contains("免责声明"));
}

#[test]
fn run_fixture_fillet_weld_produces_ratio() {
    let (code, out, err) = run(&[
        "--data-dir",
        "fixtures/kb",
        "run",
        "--module",
        "fillet_weld",
        "--case",
        "harness/cases/cards/ok_fillet_weld.json",
        "--json",
    ]);
    assert_eq!(code, 0, "{} {}", out, err);
    let result = parse_out(&out);
    assert_eq!(
        result.get("conclusion").and_then(|v| v.as_str()),
        Some("satisfied")
    );
    let ratio = result.get("ratio").and_then(|v| v.as_f64()).unwrap();
    assert!((ratio - 0.7142857142857143).abs() < 1e-9, "{}", ratio);
}

#[test]
fn run_error_paths_use_exit_codes_2_and_1() {
    let (code, _o, err) = run(&[
        "--data-dir",
        "fixtures/kb",
        "run",
        "--case",
        "nope/missing.json",
    ]);
    assert_eq!(code, 2);
    assert!(err.contains("参数卡读取失败"), "{}", err);

    let (code, _o, err) = run(&[
        "--data-dir",
        "data",
        "run",
        "--case",
        "data/examples/A2-fillet-weld.json",
        "--module",
        "butt_weld",
    ]);
    assert_eq!(code, 2);
    assert!(err.contains("不一致"), "{}", err);

    let (code, _o, err) = run(&[
        "--data-dir",
        "fixtures/kb",
        "run",
        "--case",
        "harness/cases/cards/a5_out_of_range.json",
    ]);
    assert_eq!(code, 1);
    assert!(err.contains("禁止外推"), "{}", err);
    assert!(err.contains("免责声明"), "{}", err);

    let (code, _o, err) = run(&[
        "--data-dir",
        "fixtures/kb",
        "run",
        "--case",
        "harness/cases/cards/broken_grade.json",
    ]);
    assert_eq!(code, 2);
    assert!(err.contains("输入词表"), "{}", err);
}

#[test]
fn parse_then_check_exit_codes() {
    let dir = temp_dir("parse-check");
    let ir13 = dir
        .join("SYNTH-0013.ir.json")
        .to_string_lossy()
        .into_owned();
    let (code, out, err) = run(&[
        "--data-dir",
        "data",
        "parse",
        "--doc",
        "data/synth/docx/SYNTH-0013.docx",
        "--out",
        &ir13,
    ]);
    assert_eq!(code, 0, "{} {}", out, err);
    assert!(Path::new(&ir13).exists());
    let (code, out, _err) = run(&["--data-dir", "data", "check", "--ir", &ir13]);
    assert_eq!(code, 1);
    assert!(out.contains("文档级结论：abnormal"), "{}", out);

    let ir00 = dir
        .join("SYNTH-0000.ir.json")
        .to_string_lossy()
        .into_owned();
    let (code, _o, _e) = run(&[
        "--data-dir",
        "data",
        "parse",
        "--doc",
        "data/synth/docx/SYNTH-0000.docx",
        "--out",
        &ir00,
    ]);
    assert_eq!(code, 0);
    let (code, out, _err) = run(&["--data-dir", "data", "check", "--ir", &ir00]);
    assert_eq!(code, 0);
    assert!(out.contains("未发现非 pass 项"), "{}", out);
    assert!(out.contains("这不等于合规"));
}

#[test]
fn checklist_exit_codes_and_docx() {
    let (code, out, _) = run(&["--data-dir", "data", "checklist"]);
    assert_eq!(code, 1);
    assert!(
        out.contains("未接入 —— 全部条目只能标为待人工确认"),
        "{}",
        out
    );

    let dir = temp_dir("checklist");
    let ir = dir
        .join("SYNTH-0013.ir.json")
        .to_string_lossy()
        .into_owned();
    let (code, _o, _e) = run(&[
        "--data-dir",
        "data",
        "parse",
        "--doc",
        "data/synth/docx/SYNTH-0013.docx",
        "--out",
        &ir,
    ]);
    assert_eq!(code, 0);
    let (code, out, _) = run(&["--data-dir", "data", "checklist", "--ir", &ir]);
    assert_eq!(code, 0);
    assert!(out.contains("条目 107 条，覆盖 8 章"), "{}", out);

    let docx = dir.join("checklist.docx").to_string_lossy().into_owned();
    let (code, out, _) = run(&[
        "--data-dir",
        "data",
        "checklist",
        "--ir",
        &ir,
        "--out",
        &docx,
    ]);
    assert_eq!(code, 0);
    assert!(out.contains("docx 已导出"), "{}", out);
    let payload = std::fs::read(&docx).expect("checklist docx written");
    assert!(payload.starts_with(b"PK"));
}

#[test]
fn report_docx_is_deterministic() {
    let dir = temp_dir("report");
    let a = dir.join("r1.docx").to_string_lossy().into_owned();
    let b = dir.join("r2.docx").to_string_lossy().into_owned();
    let (c1, out1, _e1) = run(&[
        "--data-dir",
        "data",
        "report",
        "--case",
        "data/examples/A2-fillet-weld.json",
        "--out",
        &a,
    ]);
    let (c2, out2, _e2) = run(&[
        "--data-dir",
        "data",
        "report",
        "--case",
        "data/examples/A2-fillet-weld.json",
        "--out",
        &b,
    ]);
    assert_eq!(c1, 1);
    assert_eq!(c2, 1);
    assert!(out1.contains("验算书已导出"), "{}", out1);
    assert!(out2.contains("依据条款 0 条"), "{}", out2);
    assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
}

#[test]
fn bench_cli_exit_codes() {
    let (code, out, _) = run(&["--data-dir", "data", "bench", "--cases"]);
    assert_eq!(code, 1);
    assert!(out.contains("分母 0，样本待补"), "{}", out);

    let (code, _o, _e) = run(&[
        "--data-dir",
        "data",
        "bench",
        "--cases",
        "--allow-indeterminate",
    ]);
    assert_eq!(code, 0);

    let (code, _o, _e) = run(&["--data-dir", "fixtures/kb", "bench", "--cases"]);
    assert_eq!(code, 0);

    let dir = temp_dir("sweep");
    let wd = dir.join("suite").to_string_lossy().into_owned();
    let (code, out, _) = run(&["--data-dir", "data", "bench", "--sweep", "--workdir", &wd]);
    assert_eq!(code, 0, "{}", out);
    assert!(
        out.contains("整批 IR 两次字节一致：[达标] 24 份"),
        "{}",
        out
    );
}

#[test]
fn synth_check_reports_byte_identical_corpus() {
    let (code, out, _) = run(&["--data-dir", "data", "synth", "--check"]);
    assert_eq!(code, 0);
    assert!(out.contains("合成语料位级一致"), "{}", out);
}
