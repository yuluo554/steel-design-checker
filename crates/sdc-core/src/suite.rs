//! One-click benchmark suite (mirrors sdc.suite): cases pass rate /
//! determinism regression / parse F1 / audit detection + metric table.
//!
//! Legacy Python spawned subprocesses (K39) for the two parse passes and the
//! report runs. Rust calls the same functions in-process: IR bytes, stdout
//! bytes and exit codes are identical, which is the 40-100x architectural win.

use crate::bench;
use crate::checklist;
use crate::engine::run_case;
use crate::kb::{all_module_gates, KB};
use crate::parse::{build_ir, load_ir, py_os_error_str};
use crate::report::{check_body, checklist_body, docx_bytes, find_external_refs, result_body};
use crate::rules::run_rules;
use crate::selfcheck;
use crate::synth::compare_corpus;
use crate::util::*;
use organ_core::json::JsonValue;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

pub const RC_OK: i32 = 0;
pub const RC_DEGRADED: i32 = 1;
pub const RC_BAD_INPUT: i32 = 2;

pub const PARSE_GATE: f64 = bench::PARSE_F1_GATE;
pub const DETECTION_GATE: f64 = bench::DETECTION_GATE;
pub const DEFAULT_WORKDIR: &str = ".tmp_parse/suite";
pub const STATUS_ORDER: &[&str] = &["pass", "unmeasurable", "fail", "unavailable"];

pub fn status_label(status: &str) -> &'static str {
    match status {
        "pass" => "达标",
        "fail" => "未达标",
        "unmeasurable" => "不可判",
        "unavailable" => "不可用",
        _ => "",
    }
}

fn sha_hex(payload: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(payload);
    format!("{:x}", h.finalize())
}

fn reset_ir_dir(directory: &str) -> bool {
    let dir = Path::new(directory);
    if !dir.is_dir() {
        return fs::create_dir_all(dir).is_ok();
    }
    let mut ok = true;
    if let Ok(entries) = fs::read_dir(dir) {
        let mut names: Vec<String> = entries
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        for name in names {
            if name.ends_with(".ir.json") && fs::remove_file(dir.join(&name)).is_err() {
                ok = false;
            }
        }
    }
    ok
}

pub fn diff_digests(a: &BTreeMap<String, String>, b: &BTreeMap<String, String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut names: BTreeSet<String> = BTreeSet::new();
    for k in a.keys() {
        if !b.contains_key(k) {
            out.push(format!("{} 只在一侧产出", k));
        }
        names.insert(k.clone());
    }
    for k in b.keys() {
        if !a.contains_key(k) {
            out.push(format!("{} 只在一侧产出", k));
        }
        names.insert(k.clone());
    }
    for k in &names {
        if let (Some(va), Some(vb)) = (a.get(k), b.get(k)) {
            if va != vb {
                out.push(format!("{} 两次字节不一致", k));
            }
        }
    }
    out.sort();
    out
}

struct ParseTarget {
    name: String,
    path: String,
}

fn parse_targets(doc_dir: &str) -> Option<Vec<ParseTarget>> {
    let dir = Path::new(doc_dir);
    if !dir.is_dir() {
        return None;
    }
    let mut names: Vec<String> = fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    let targets: Vec<ParseTarget> = names
        .into_iter()
        .filter(|n| {
            let lower = n.to_lowercase();
            lower.ends_with(".docx") || lower.ends_with(".txt") || lower.ends_with(".md")
        })
        .map(|n| {
            let full = dir.join(&n).to_string_lossy().into_owned();
            ParseTarget {
                name: n,
                path: full,
            }
        })
        .collect();
    if targets.is_empty() {
        None
    } else {
        Some(targets)
    }
}

// One parse pass: parse each document (parallel; documents are independent)
// and return {ir filename: bytes}. When out_dir is given the same bytes are
// also written to disk. Per-file bytes are identical to the sequential order.
fn parse_pass(targets: &[ParseTarget], out_dir: Option<&str>) -> BTreeMap<String, Vec<u8>> {
    if let Some(out) = out_dir {
        let _ = fs::create_dir_all(out);
    }
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, 12)
        .min(targets.len());
    let chunk = targets.len().div_ceil(threads);
    let mut rows: Vec<Vec<(String, Vec<u8>)>> = Vec::new();
    std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for t in 0..threads {
            let start = t * chunk;
            if start >= targets.len() {
                break;
            }
            let end = (start + chunk).min(targets.len());
            let slice = &targets[start..end];
            let out = out_dir.map(|s| s.to_string());
            handles.push(scope.spawn(move || {
                let mut out_rows: Vec<(String, Vec<u8>)> = Vec::with_capacity(slice.len());
                for target in slice {
                    let ir = match build_ir(&target.path) {
                        Ok(ir) => ir,
                        Err(_) => continue,
                    };
                    let stem = Path::new(&target.name)
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let filename = format!("{}.ir.json", stem);
                    let payload = dumps_sorted_line(&ir).into_bytes();
                    if let Some(dir) = &out {
                        let dest = Path::new(dir).join(&filename);
                        if fs::write(&dest, &payload).is_err() {
                            continue;
                        }
                    }
                    out_rows.push((filename, payload));
                }
                out_rows
            }));
        }
        for h in handles {
            if let Ok(part) = h.join() {
                rows.push(part);
            }
        }
    });
    let mut digest: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for part in rows {
        for (filename, payload) in part {
            digest.insert(filename, payload);
        }
    }
    digest
}

fn pass_exit_code(produced: usize, total: usize) -> i32 {
    if produced == total {
        RC_OK
    } else if produced == 0 {
        RC_BAD_INPUT
    } else {
        RC_DEGRADED
    }
}

pub fn parse_corpus_twice(data_dir: &str, workdir: &str) -> JsonValue {
    let doc_dir = Path::new(data_dir)
        .join("synth")
        .join("docx")
        .to_string_lossy()
        .into_owned();
    let dirs: Vec<(&str, String)> = vec![
        (
            "ir-a",
            Path::new(workdir)
                .join("ir-a")
                .to_string_lossy()
                .into_owned(),
        ),
        (
            "ir-b",
            Path::new(workdir)
                .join("ir-b")
                .to_string_lossy()
                .into_owned(),
        ),
    ];
    for (_, d) in &dirs {
        reset_ir_dir(d);
    }
    let targets = match parse_targets(&doc_dir) {
        Some(t) => t,
        None => {
            return JsonValue::obj(vec![
                ("status", JsonValue::str("unavailable")),
                ("files", JsonValue::int(0)),
                ("diffs", JsonValue::arr(vec![])),
                ("note", JsonValue::str("两次解析都没有产出 IR")),
                ("ir_dir", JsonValue::str("")),
            ])
        }
    };
    // Two independent parses of the whole corpus (K39 legacy ran them as two
    // subprocesses): run them concurrently. Only pass A writes its IR files to
    // disk (ir-b gets cleaned); pass B compares in memory so the second pass
    // does not pay duplicate write + AV scan cost. Bytes compared are the same.
    let out_a = dirs[0].1.clone();
    let (pass_a, pass_b) = std::thread::scope(|scope| {
        let h0 = scope.spawn(|| parse_pass(&targets, Some(&out_a)));
        let h1 = scope.spawn(|| parse_pass(&targets, None));
        let a = h0.join().unwrap_or_default();
        let b = h1.join().unwrap_or_default();
        (a, b)
    });
    let code_a = pass_exit_code(pass_a.len(), targets.len());
    let code_b = pass_exit_code(pass_b.len(), targets.len());
    if code_a != code_b {
        return JsonValue::obj(vec![
            ("status", JsonValue::str("unavailable")),
            ("files", JsonValue::int(0)),
            ("diffs", JsonValue::arr(vec![])),
            (
                "note",
                JsonValue::str(format!("两次解析退出码不同：{} / {}", code_a, code_b)),
            ),
            ("ir_dir", JsonValue::str("")),
        ]);
    }
    let mut diffs: Vec<String> = Vec::new();
    let mut names: BTreeSet<&String> = BTreeSet::new();
    for k in pass_a.keys() {
        names.insert(k);
    }
    for k in pass_b.keys() {
        names.insert(k);
    }
    for name in &names {
        match (pass_a.get(*name), pass_b.get(*name)) {
            (Some(a), Some(b)) => {
                if a != b {
                    diffs.push(format!("{} 两次字节不一致", name));
                }
            }
            _ => diffs.push(format!("{} 只在一侧产出", name)),
        }
    }
    diffs.sort();
    if pass_a.is_empty() {
        return JsonValue::obj(vec![
            ("status", JsonValue::str("unavailable")),
            ("files", JsonValue::int(0)),
            ("diffs", JsonValue::arr(vec![])),
            ("note", JsonValue::str("两次解析都没有产出 IR")),
            ("ir_dir", JsonValue::str("")),
        ]);
    }
    JsonValue::obj(vec![
        (
            "status",
            JsonValue::str(if diffs.is_empty() { "pass" } else { "fail" }),
        ),
        ("files", JsonValue::int(pass_a.len() as i64)),
        (
            "diffs",
            JsonValue::arr(diffs.into_iter().map(JsonValue::str).collect()),
        ),
        ("note", JsonValue::str("")),
        ("ir_dir", JsonValue::str(dirs[0].1.clone())),
    ])
}

fn first_ir(ir_dir: &str) -> Option<String> {
    let dir = Path::new(ir_dir);
    if !dir.is_dir() {
        return None;
    }
    let mut names: Vec<String> = fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
        .into_iter()
        .find(|n| n.ends_with(".ir.json"))
        .map(|n| dir.join(n).to_string_lossy().into_owned())
}

fn first_example(data_dir: &str) -> Option<String> {
    let dir = Path::new(data_dir).join("examples");
    if !dir.is_dir() {
        return None;
    }
    let mut names: Vec<String> = fs::read_dir(&dir)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
        .into_iter()
        .find(|n| n.ends_with(".json"))
        .map(|n| dir.join(n).to_string_lossy().into_owned())
}

fn run_check_once(kb: &KB, sample: &str) -> (i32, String) {
    match load_ir(sample).and_then(|ir| run_rules(kb, &ir)) {
        Ok(report) => {
            let conclusion = report
                .get("conclusion")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let code = if conclusion == "pass" { 0 } else { 1 };
            (code, dumps_sorted_line(&report))
        }
        Err(e) => (e.code, e.message),
    }
}

fn run_checklist_once(kb: &KB, sample: &str) -> (i32, String) {
    match load_ir(sample).and_then(|ir| checklist::build_report(kb, Some(&ir), None)) {
        Ok(report) => {
            let ir_used = matches!(report.get("ir_used"), Some(JsonValue::Bool(true)));
            let chapters_missing = report
                .get("summary")
                .and_then(|s| s.get("chapters_missing"))
                .and_then(|v| v.as_array())
                .map(|a| !a.is_empty())
                .unwrap_or(false);
            let code = if !ir_used || chapters_missing { 1 } else { 0 };
            (code, dumps_sorted_line(&report))
        }
        Err(e) => (e.code, e.message),
    }
}

pub fn reports_twice(kb: &KB, ir_dir: &str) -> JsonValue {
    let sample = match first_ir(ir_dir) {
        Some(s) => s,
        None => {
            return JsonValue::obj(vec![
                ("status", JsonValue::str("unavailable")),
                ("checks", JsonValue::arr(vec![])),
                ("note", JsonValue::str("IR 目录里没有 .ir.json")),
            ])
        }
    };
    let mut checks: Vec<JsonValue> = Vec::new();
    for (name, kind) in [("sdc check", "check"), ("sdc checklist", "checklist")] {
        let run = |_| {
            if kind == "check" {
                run_check_once(kb, &sample)
            } else {
                run_checklist_once(kb, &sample)
            }
        };
        let (first_rc, first) = run(());
        let (second_rc, second) = run(());
        let same = first_rc == second_rc && first == second;
        let note = if same {
            String::new()
        } else {
            format!("两次输出或退出码不同（{} / {}）", first_rc, second_rc)
        };
        checks.push(JsonValue::obj(vec![
            ("name", JsonValue::str(name)),
            ("ok", JsonValue::Bool(same)),
            ("note", JsonValue::str(note)),
        ]));
    }
    let bad: Vec<&JsonValue> = checks
        .iter()
        .filter(|c| !matches!(c.get("ok"), Some(JsonValue::Bool(true))))
        .collect();
    let note = bad
        .iter()
        .map(|item| {
            format!(
                "{}：{}",
                item.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                item.get("note").and_then(|v| v.as_str()).unwrap_or("")
            )
        })
        .collect::<Vec<_>>()
        .join("；");
    JsonValue::obj(vec![
        (
            "status",
            JsonValue::str(if bad.is_empty() { "pass" } else { "fail" }),
        ),
        ("note", JsonValue::str(note)),
        ("checks", JsonValue::arr(checks)),
    ])
}

pub fn exports_twice(kb: &KB, data_dir: &str, ir_dir: &str) -> Res<JsonValue> {
    let sample = match first_ir(ir_dir) {
        Some(s) => s,
        None => {
            return Ok(JsonValue::obj(vec![
                ("status", JsonValue::str("unavailable")),
                ("items", JsonValue::arr(vec![])),
                ("note", JsonValue::str("IR 目录里没有 .ir.json")),
            ]))
        }
    };
    let ir = load_ir(&sample)?;
    let mut sets: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let report = run_rules(kb, &ir)?;
    sets.insert("核查清单".to_string(), check_body(&report));
    let cl = checklist::build_report(kb, Some(&ir), None)?;
    sets.insert("检查单".to_string(), checklist_body(&cl, &sample));
    let card_path = first_example(data_dir);
    if let Some(cp) = &card_path {
        let raw = fs::read(cp)
            .map_err(|e| SdcError::input(format!("参数卡读取失败：{}", py_os_error_str(&e, cp))))?;
        let text = String::from_utf8_lossy(&raw).into_owned();
        let card = organ_core::json::parse(&text)
            .map_err(|e| SdcError::input(format!("参数卡不是合法 JSON：{}（{}）", cp, e)))?;
        let result = run_case(kb, &card)?;
        sets.insert("验算书".to_string(), result_body(&result, cp));
    }
    let mut items: Vec<JsonValue> = Vec::new();
    for (name, body) in &sets {
        let payload = docx_bytes(body);
        let payload2 = docx_bytes(body);
        let violations = find_external_refs(&payload)?;
        items.push(JsonValue::obj(vec![
            ("name", JsonValue::str(name.clone())),
            ("stable", JsonValue::Bool(payload == payload2)),
            (
                "link_violations",
                JsonValue::arr(violations.iter().cloned().map(JsonValue::str).collect()),
            ),
            ("bytes", JsonValue::int(payload.len() as i64)),
            ("sha256", JsonValue::str(sha_hex(&payload))),
        ]));
    }
    let bad: Vec<&JsonValue> = items
        .iter()
        .filter(|item| {
            let stable = matches!(item.get("stable"), Some(JsonValue::Bool(true)));
            let clean = item
                .get("link_violations")
                .and_then(|v| v.as_array())
                .map(|a| a.is_empty())
                .unwrap_or(true);
            !stable || !clean
        })
        .collect();
    let note = bad
        .iter()
        .map(|item| {
            let viol: Vec<String> = item
                .get("link_violations")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().map(py_str_value).collect())
                .unwrap_or_default();
            let detail = if viol.is_empty() {
                "两次导出不一致".to_string()
            } else {
                viol.join("；")
            };
            format!(
                "{}：{}",
                item.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                detail
            )
        })
        .collect::<Vec<_>>()
        .join("；");
    Ok(JsonValue::obj(vec![
        (
            "status",
            JsonValue::str(if bad.is_empty() { "pass" } else { "fail" }),
        ),
        ("note", JsonValue::str(note)),
        (
            "cards_skipped",
            JsonValue::str(if card_path.is_some() {
                ""
            } else {
                "无 examples/*.json，验算书一栏未导出"
            }),
        ),
        ("items", JsonValue::arr(items)),
    ]))
}

// ---------------------------------------------------------------------------
// gate probe
// ---------------------------------------------------------------------------

pub fn count_leaks(kb: &KB, runs: &[(String, JsonValue)]) -> Vec<String> {
    let mut unready: BTreeMap<String, bool> = BTreeMap::new();
    for gate in all_module_gates(kb) {
        let module = gate
            .get("module")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let blocked = gate.get("status").and_then(|v| v.as_str()) != Some("ready");
        unready.insert(module, blocked);
    }
    let mut leaks: BTreeSet<String> = BTreeSet::new();
    for (module, result) in runs {
        if !*unready.get(module).unwrap_or(&false) {
            continue;
        }
        let ratio_non_null = result.get("ratio").map(|v| !v.is_null()).unwrap_or(false);
        let steps = result
            .get("steps")
            .and_then(|v| v.as_array())
            .map(|a| !a.is_empty())
            .unwrap_or(false);
        let limits = result
            .get("limits")
            .and_then(|v| v.as_array())
            .map(|a| !a.is_empty())
            .unwrap_or(false);
        if ratio_non_null || steps || limits {
            leaks.insert(module.clone());
        }
    }
    leaks.into_iter().collect()
}

pub fn gate_probe(kb: &KB, data_dir: &str) -> JsonValue {
    let dir = Path::new(data_dir).join("examples");
    let mut names: Vec<String> = Vec::new();
    if dir.is_dir() {
        if let Ok(entries) = fs::read_dir(&dir) {
            names = entries
                .filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.ends_with(".json"))
                .collect();
            names.sort();
        }
    }
    let mut runs: Vec<(String, JsonValue)> = Vec::new();
    let mut rows: Vec<JsonValue> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    for name in names {
        let path = dir.join(&name);
        let raw = fs::read(&path).unwrap_or_default();
        let text = String::from_utf8_lossy(&raw).into_owned();
        let card = match organ_core::json::parse(&text) {
            Ok(v) => v,
            Err(e) => {
                errors.push(format!("{} 参数卡不可用：{}", name, e));
                continue;
            }
        };
        let module = card.get("module").map(py_str_value).unwrap_or_default();
        match run_case(kb, &card) {
            Err(e) => {
                if e.code == 2 {
                    errors.push(format!("{} 参数卡不可用：{}", name, e.message));
                } else {
                    errors.push(format!("{} 引擎失败：{}", name, e.message));
                }
            }
            Ok(result) => {
                let conclusion = result
                    .get("conclusion")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let blocked_items = result
                    .get("blocked")
                    .and_then(|v| v.as_array())
                    .map(|a| a.len())
                    .unwrap_or(0);
                rows.push(JsonValue::obj(vec![
                    ("card", JsonValue::str(name)),
                    ("module", JsonValue::str(module.clone())),
                    ("conclusion", JsonValue::str(conclusion)),
                    ("blocked_items", JsonValue::int(blocked_items as i64)),
                ]));
                runs.push((module, result));
            }
        }
    }
    let leaks = count_leaks(kb, &runs);
    let blocked_modules: BTreeSet<String> = rows
        .iter()
        .filter(|r| r.get("conclusion").and_then(|v| v.as_str()) == Some("blocked"))
        .map(|r| r.get("module").map(py_str_value).unwrap_or_default())
        .collect();
    JsonValue::obj(vec![
        ("cards", JsonValue::arr(rows)),
        ("runs", JsonValue::int(runs.len() as i64)),
        (
            "leaks",
            JsonValue::arr(leaks.into_iter().map(JsonValue::str).collect()),
        ),
        (
            "errors",
            JsonValue::arr(errors.into_iter().map(JsonValue::str).collect()),
        ),
        (
            "blocked_modules",
            JsonValue::arr(blocked_modules.into_iter().map(JsonValue::str).collect()),
        ),
    ])
}

// ---------------------------------------------------------------------------
// metrics
// ---------------------------------------------------------------------------

fn slim(report: Option<&JsonValue>) -> JsonValue {
    match report {
        None => JsonValue::obj(vec![]),
        Some(r) => match r.as_object() {
            Some(pairs) => {
                let mut kept: Vec<(String, JsonValue)> = pairs
                    .iter()
                    .filter(|(k, _)| k != "rows")
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                kept.sort_by(|a, b| a.0.cmp(&b.0));
                JsonValue::obj_owned(kept)
            }
            None => JsonValue::obj(vec![]),
        },
    }
}

fn metric_row(
    name: &str,
    gate: &str,
    measured: &str,
    status: &str,
    source: &str,
    definition: &str,
) -> JsonValue {
    JsonValue::obj(vec![
        ("name", JsonValue::str(name)),
        ("gate", JsonValue::str(gate)),
        ("measured", JsonValue::str(measured)),
        ("status", JsonValue::str(status)),
        ("source", JsonValue::str(source)),
        ("definition", JsonValue::str(definition)),
    ])
}

fn fmt2(v: f64) -> String {
    py_format("%.2f", &[&v as &dyn PyFmt])
}

fn fmt4(v: f64) -> String {
    py_format("%.4f", &[&v as &dyn PyFmt])
}

fn get_i64(v: &JsonValue, key: &str) -> i64 {
    v.get(key).and_then(|x| x.as_i64()).unwrap_or(0)
}

fn build_metrics(
    cases: &JsonValue,
    determinism: &JsonValue,
    parse_eval: Option<&JsonValue>,
    audit_eval: Option<&JsonValue>,
    gate: &JsonValue,
    trace: &JsonValue,
    notes: &[String],
) -> Vec<JsonValue> {
    let mut rows: Vec<JsonValue> = Vec::new();
    let why = |label: &str| -> String {
        let matched: Vec<String> = notes
            .iter()
            .filter(|n| n.starts_with(label))
            .cloned()
            .collect();
        if matched.is_empty() {
            "两步解析都没产出 IR（见确定性回归明细）".to_string()
        } else {
            matched.join("；")
        }
    };

    let definition_cases = "容差内算例数 / 已核对真值算例数（分母只含 status=verified，口径 K6）";
    let denominator = get_i64(cases, "denominator");
    let passed = get_i64(cases, "passed");
    if denominator == 0 {
        rows.push(metric_row(
            "算例通过率",
            "100%",
            "分母 0，样本待补",
            "unmeasurable",
            "sdc bench --cases",
            definition_cases,
        ));
    } else {
        let measured = format!("{} / {}", passed, denominator);
        rows.push(metric_row(
            "算例通过率",
            "100%",
            &measured,
            if passed == denominator {
                "pass"
            } else {
                "fail"
            },
            "sdc bench --cases",
            definition_cases,
        ));
    }

    let engine: Vec<JsonValue> = determinism
        .get("engine")
        .and_then(|v| v.as_array())
        .map(|a| a.to_vec())
        .unwrap_or_default();
    let engine_bad = engine
        .iter()
        .filter(|r| r.get("status").and_then(|v| v.as_str()) != Some("ok"))
        .count();
    let corpus_bad: Vec<JsonValue> = determinism
        .get("corpus")
        .and_then(|v| v.as_array())
        .map(|a| a.to_vec())
        .unwrap_or_default();
    let ir: JsonValue = determinism
        .get("ir")
        .cloned()
        .unwrap_or(JsonValue::obj(vec![]));
    let mut unstable: Vec<&str> = Vec::new();
    for (label, key) in [("报告", "reports"), ("交付物", "exports")] {
        if determinism
            .get(key)
            .and_then(|x| x.get("status"))
            .and_then(|v| v.as_str())
            == Some("fail")
        {
            unstable.push(label);
        }
    }
    let ir_status = ir.get("status").and_then(|v| v.as_str()).unwrap_or("");
    let ir_files = get_i64(&ir, "files");
    let ir_diffs = ir
        .get("diffs")
        .and_then(|v| v.as_array())
        .map(|a| a.len())
        .unwrap_or(0);
    let det_status = if ir_status == "unavailable" {
        "unavailable"
    } else if engine_bad > 0 || !corpus_bad.is_empty() || !unstable.is_empty() || ir_diffs > 0 {
        "fail"
    } else {
        "pass"
    };
    let det_measured = if det_status == "pass" {
        format!("{} 份 IR 两次一致", ir_files)
    } else {
        format!(
            "IR {} 份，差异 {} 项；引擎异常 {} 项；语料差异 {} 项；不稳定 {}",
            ir_files,
            ir_diffs,
            engine_bad,
            corpus_bad.len(),
            if unstable.is_empty() {
                "-".to_string()
            } else {
                unstable.join(", ")
            }
        )
    };
    rows.push(metric_row(
        "确定性回归",
        "100%，违反即未达标",
        &det_measured,
        det_status,
        "sdc bench --sweep",
        "同输入两次运行一致 + 整批 IR 与三类交付物两次字节一致（口径 K8/K39）",
    ));

    match parse_eval {
        None => {
            let gate_s = format!("≥ {}", fmt2(PARSE_GATE));
            rows.push(metric_row(
                "解析 F1",
                &gate_s,
                "无 IR",
                "unavailable",
                "sdc bench --parse",
                &why("解析 F1"),
            ));
        }
        Some(pe) => {
            let gate_s = format!("≥ {}", fmt2(PARSE_GATE));
            let f1 = pe.get("f1").and_then(|v| v.as_f64());
            let measured = match f1 {
                Some(v) => fmt4(v),
                None => "n/a".to_string(),
            };
            let ok = matches!(pe.get("ok"), Some(JsonValue::Bool(true)));
            let totals = pe.get("totals").cloned().unwrap_or(JsonValue::obj(vec![]));
            let definition = format!(
                "TP {} / FP {} / FN {}，语料 {} 份参与对账",
                get_i64(&totals, "tp"),
                get_i64(&totals, "fp"),
                get_i64(&totals, "fn"),
                get_i64(pe, "doc_evaluated")
            );
            rows.push(metric_row(
                "解析 F1",
                &gate_s,
                &measured,
                if ok { "pass" } else { "fail" },
                "sdc bench --parse",
                &definition,
            ));
        }
    }

    match audit_eval {
        None => {
            let gate_s = format!("≥ {}", fmt2(DETECTION_GATE));
            rows.push(metric_row(
                "缺陷检出率",
                &gate_s,
                "无 IR",
                "unavailable",
                "sdc bench --audit",
                &why("核查检出率"),
            ));
            rows.push(metric_row(
                "误报",
                "0（硬门）",
                "无 IR",
                "unavailable",
                "sdc bench --audit",
                "非注入项被判非 pass 的处数",
            ));
        }
        Some(ae) => {
            let gate_s = format!("≥ {}", fmt2(DETECTION_GATE));
            let rate = ae.get("detection_rate").and_then(|v| v.as_f64());
            let measured = match rate {
                Some(v) => fmt4(v),
                None => "n/a".to_string(),
            };
            let missed_empty = ae
                .get("missed")
                .and_then(|v| v.as_array())
                .map(|a| a.is_empty())
                .unwrap_or(true);
            let det_ok = matches!(rate, Some(r) if r >= DETECTION_GATE) && missed_empty;
            let definition = format!(
                "注入 {} 处，检出 {} 处；suspicious 同样计为检出（口径 K4）",
                get_i64(ae, "injection_total"),
                get_i64(ae, "injection_detected")
            );
            rows.push(metric_row(
                "缺陷检出率",
                &gate_s,
                &measured,
                if det_ok { "pass" } else { "fail" },
                "sdc bench --audit",
                &definition,
            ));
            let fp_len = ae
                .get("false_positives")
                .and_then(|v| v.as_array())
                .map(|a| a.len())
                .unwrap_or(0);
            rows.push(metric_row(
                "误报",
                "0（硬门）",
                &format!("{} 处", fp_len),
                if fp_len == 0 { "pass" } else { "fail" },
                "sdc bench --audit",
                "非注入项被判非 pass 的处数",
            ));
            let fwc = get_i64(ae, "findings_with_clause");
            let ft = get_i64(ae, "findings_total");
            let trace_definition = format!(
                "输出侧：finding 挂 clause_id；数据侧渠道完整率 {} / {}",
                get_i64(trace, "checked_with_channel"),
                get_i64(trace, "checked_total")
            );
            rows.push(metric_row(
                "条款可溯源率",
                "100%",
                &format!("{} / {} 条 finding 带条款", fwc, ft),
                if fwc == ft { "pass" } else { "fail" },
                "sdc selfcheck",
                &trace_definition,
            ));
        }
    }

    let gate_runs = get_i64(gate, "runs");
    if gate_runs == 0 {
        rows.push(metric_row(
            "待核对闸门",
            "0 例（必须 blocked）",
            "无演示参数卡",
            "unavailable",
            "sdc run / sdc selfcheck",
            "数据目录没有 examples/*.json，闸门探针无从跑起",
        ));
    } else {
        let leaks_len = gate
            .get("leaks")
            .and_then(|v| v.as_array())
            .map(|a| a.len())
            .unwrap_or(0);
        let blocked_modules = gate
            .get("blocked_modules")
            .and_then(|v| v.as_array())
            .map(|a| a.len())
            .unwrap_or(0);
        let errors: Vec<String> = gate
            .get("errors")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().map(py_str_value).collect())
            .unwrap_or_default();
        let mut definition = format!(
            "演示参数卡 {} 张跑过，blocked 模块 {} 个",
            gate_runs, blocked_modules
        );
        if !errors.is_empty() {
            definition.push_str(&format!("；{}", errors.join("；")));
        }
        rows.push(metric_row(
            "待核对闸门",
            "0 例（必须 blocked）",
            &format!("{} 例漏出数值", leaks_len),
            if leaks_len == 0 { "pass" } else { "fail" },
            "sdc run / sdc selfcheck",
            &definition,
        ));
    }

    let export_items: Vec<JsonValue> = determinism
        .get("exports")
        .and_then(|e| e.get("items"))
        .and_then(|v| v.as_array())
        .map(|a| a.to_vec())
        .unwrap_or_default();
    if export_items.is_empty() {
        let note = determinism
            .get("exports")
            .and_then(|e| e.get("note"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        rows.push(metric_row(
            "0 外链",
            "0（硬门）",
            "未导出",
            "unavailable",
            "sdc report",
            &format!("{}；部件白名单 + 关系目标 + 正文地址扫描（口径 K40）", note),
        ));
    } else {
        let violations: usize = export_items
            .iter()
            .map(|item| {
                item.get("link_violations")
                    .and_then(|v| v.as_array())
                    .map(|a| a.len())
                    .unwrap_or(0)
            })
            .sum();
        rows.push(metric_row(
            "0 外链",
            "0（硬门）",
            &format!("{} 处（{} 份交付物）", violations, export_items.len()),
            if violations == 0 { "pass" } else { "fail" },
            "sdc report / check --out / checklist --out",
            "部件白名单 + 关系目标 + 正文地址与绝对路径扫描（口径 K40）",
        ));
    }

    if let Some(ae) = audit_eval {
        rows.push(metric_row(
            "可硬判 abnormal 的规则分母",
            "—",
            &format!("{} 条规则", get_i64(ae, "hard_judge_denominator")),
            "unmeasurable",
            "sdc bench --audit",
            ae.get("hard_judge_note")
                .and_then(|v| v.as_str())
                .unwrap_or(""),
        ));
    }
    rows
}

pub fn exit_code_for(metrics: &[JsonValue], allow_indeterminate: bool) -> i32 {
    if metrics
        .iter()
        .any(|r| r.get("status").and_then(|v| v.as_str()) == Some("unavailable"))
    {
        return RC_BAD_INPUT;
    }
    let acceptable = |s: &str| {
        if allow_indeterminate {
            s == "pass" || s == "unmeasurable"
        } else {
            s == "pass"
        }
    };
    if metrics.iter().all(|r| {
        r.get("status")
            .and_then(|v| v.as_str())
            .map(acceptable)
            .unwrap_or(false)
    }) {
        RC_OK
    } else {
        RC_DEGRADED
    }
}

pub fn sweep_exit_code(report: &JsonValue) -> i32 {
    let det = report
        .get("detail")
        .and_then(|d| d.get("determinism"))
        .cloned()
        .unwrap_or(JsonValue::obj(vec![]));
    let mut statuses: Vec<String> = Vec::new();
    for key in ["ir", "reports", "exports"] {
        statuses.push(
            det.get(key)
                .and_then(|x| x.get("status"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
        );
    }
    if statuses.iter().any(|s| s == "unavailable") {
        return RC_BAD_INPUT;
    }
    if statuses.iter().any(|s| s == "fail") {
        return RC_DEGRADED;
    }
    let engine_bad = det
        .get("engine")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .any(|r| r.get("status").and_then(|v| v.as_str()) != Some("ok"))
        })
        .unwrap_or(false);
    let corpus_bad = det
        .get("corpus")
        .and_then(|v| v.as_array())
        .map(|a| !a.is_empty())
        .unwrap_or(false);
    if engine_bad || corpus_bad {
        RC_DEGRADED
    } else {
        RC_OK
    }
}

pub fn build_report(
    kb: &KB,
    data_dir: &str,
    workdir: Option<&str>,
    allow_indeterminate: bool,
) -> Res<JsonValue> {
    let workdir_raw = workdir
        .map(|s| s.to_string())
        .unwrap_or_else(|| DEFAULT_WORKDIR.to_string());
    let workdir_abs = crate::paths::abspath(&workdir_raw);

    // Independent blocks (cases, engine samples, corpus replay, parse passes,
    // gate probe) run concurrently; the assembled report is byte-identical to
    // the sequential order because every block is a pure function of inputs.
    let (cases, engine_rows, corpus_rows, gate, ir) = std::thread::scope(|scope| {
        let h_cases = scope.spawn(|| bench::run_cases(kb));
        let h_engine = scope.spawn(|| bench::run_selfcheck_samples(kb));
        let h_corpus = scope.spawn(|| compare_corpus(data_dir, Some(crate::synth::DEFAULT_SEED)));
        let h_gate = scope.spawn(|| gate_probe(kb, data_dir));
        let h_ir = scope.spawn(|| parse_corpus_twice(data_dir, &workdir_abs));
        let cases = h_cases.join().unwrap_or_else(|_| JsonValue::obj(vec![]));
        let engine_rows = h_engine.join().unwrap_or_default();
        let corpus_rows = h_corpus.join().unwrap_or_default();
        let gate = h_gate.join().unwrap_or_else(|_| JsonValue::obj(vec![]));
        let ir = h_ir.join().unwrap_or_else(|_| JsonValue::obj(vec![]));
        (cases, engine_rows, corpus_rows, gate, ir)
    });
    let eval_dir = ir
        .get("ir_dir")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let have_ir = !eval_dir.is_empty();

    let mut notes: Vec<String> = Vec::new();
    let (parse_eval, audit_eval, reports, exports): (
        Option<JsonValue>,
        Option<JsonValue>,
        JsonValue,
        JsonValue,
    ) = if have_ir {
        let eval_dir_ref = &eval_dir;
        std::thread::scope(|scope| {
            let h_pe = scope.spawn(|| bench::run_parse_eval(data_dir, eval_dir_ref));
            let h_ae = scope.spawn(|| bench::run_audit_eval(kb, data_dir, eval_dir_ref));
            let h_rep = scope.spawn(|| reports_twice(kb, eval_dir_ref));
            let h_exp = scope.spawn(|| exports_twice(kb, data_dir, eval_dir_ref));
            let pe = h_pe
                .join()
                .unwrap_or_else(|_| Err(SdcError::input("parse_eval thread panicked")));
            let ae = h_ae
                .join()
                .unwrap_or_else(|_| Err(SdcError::input("audit_eval thread panicked")));
            let rep = h_rep.join().unwrap_or_else(|_| JsonValue::obj(vec![]));
            let exp = h_exp
                .join()
                .unwrap_or_else(|_| Err(SdcError::input("exports thread panicked")));
            (
                pe.ok(),
                ae.ok(),
                rep,
                exp.unwrap_or_else(|_| {
                    JsonValue::obj(vec![
                        ("status", JsonValue::str("unavailable")),
                        ("items", JsonValue::arr(vec![])),
                        ("note", JsonValue::str("导出步骤失败")),
                    ])
                }),
            )
        })
    } else {
        (
            None,
            None,
            JsonValue::obj(vec![
                ("status", JsonValue::str("unavailable")),
                ("checks", JsonValue::arr(vec![])),
                ("note", JsonValue::str("没有可复用的 IR")),
            ]),
            JsonValue::obj(vec![
                ("status", JsonValue::str("unavailable")),
                ("items", JsonValue::arr(vec![])),
                ("note", JsonValue::str("没有可复用的 IR")),
            ]),
        )
    };
    if have_ir && parse_eval.is_none() {
        notes.push("解析 F1 的前置数据不可用：解析 F1 thread failed".to_string());
    }
    if have_ir && audit_eval.is_none() {
        notes.push("核查检出率 的前置数据不可用：核查检出率 thread failed".to_string());
    }

    let determinism = JsonValue::obj(vec![
        ("engine", JsonValue::arr(engine_rows)),
        (
            "corpus",
            JsonValue::arr(corpus_rows.into_iter().map(JsonValue::str).collect()),
        ),
        ("ir", ir),
        ("reports", reports),
        ("exports", exports),
    ]);

    let trace = selfcheck::traceability(kb);
    let metrics = build_metrics(
        &cases,
        &determinism,
        parse_eval.as_ref(),
        audit_eval.as_ref(),
        &gate,
        &trace,
        &notes,
    );
    let exit_code = exit_code_for(&metrics, allow_indeterminate);

    Ok(JsonValue::obj(vec![
        ("data_dir", JsonValue::str(crate::paths::abspath(data_dir))),
        ("data_fingerprint", JsonValue::str(kb.fingerprint())),
        ("engine_version", JsonValue::str(crate::VERSION)),
        ("ir_dir", JsonValue::str(eval_dir)),
        ("workdir", JsonValue::str(workdir_abs)),
        ("metrics", JsonValue::arr(metrics)),
        (
            "notes",
            JsonValue::arr(notes.into_iter().map(JsonValue::str).collect()),
        ),
        ("allow_indeterminate", JsonValue::Bool(allow_indeterminate)),
        ("exit_code", JsonValue::int(exit_code as i64)),
        ("ok", JsonValue::Bool(exit_code == RC_OK)),
        (
            "detail",
            JsonValue::obj(vec![
                ("cases", cases),
                ("determinism", determinism),
                ("parse", slim(parse_eval.as_ref())),
                ("audit", slim(audit_eval.as_ref())),
                ("gate", gate),
                ("traceability", trace),
            ]),
        ),
    ]))
}

// ---------------------------------------------------------------------------
// rendering
// ---------------------------------------------------------------------------

pub fn display_width(text: &str) -> usize {
    text.chars()
        .map(|c| if (c as u32) > 0x2E7F { 2 } else { 1 })
        .sum()
}

pub fn pad_display(text: &str, width: usize) -> String {
    let w = display_width(text);
    format!("{}{}", text, " ".repeat(width.saturating_sub(w)))
}

pub fn render_metrics(report: &JsonValue) -> String {
    let rows: Vec<JsonValue> = report
        .get("metrics")
        .and_then(|v| v.as_array())
        .map(|a| a.to_vec())
        .unwrap_or_default();
    let cols = ["指标", "门槛", "实测", "结论", "来源命令"];
    let fields = ["name", "gate", "measured", "status"];
    let mut widths = [0usize; 4];
    for i in 0..4 {
        let mut w = display_width(cols[i]);
        for row in &rows {
            let v = row.get(fields[i]).and_then(|x| x.as_str()).unwrap_or("");
            w = w.max(display_width(v));
        }
        widths[i] = w;
    }
    let line = |values: &[&str; 5]| -> String {
        let cells: Vec<String> = (0..4).map(|i| pad_display(values[i], widths[i])).collect();
        format!("{} {}", cells.join(" "), values[4])
    };
    let mut out: Vec<String> = vec![line(&[cols[0], cols[1], cols[2], cols[3], cols[4]])];
    for row in &rows {
        let status = row.get("status").and_then(|v| v.as_str()).unwrap_or("");
        let vals: [&str; 5] = [
            row.get("name").and_then(|v| v.as_str()).unwrap_or(""),
            row.get("gate").and_then(|v| v.as_str()).unwrap_or(""),
            row.get("measured").and_then(|v| v.as_str()).unwrap_or(""),
            status_label(status),
            row.get("source").and_then(|v| v.as_str()).unwrap_or(""),
        ];
        out.push(line(&vals));
    }
    out.join("\n")
}

pub fn render_determinism(det: &JsonValue) -> String {
    let mut out: Vec<String> = Vec::new();
    let engine: Vec<JsonValue> = det
        .get("engine")
        .and_then(|v| v.as_array())
        .map(|a| a.to_vec())
        .unwrap_or_default();
    let bad: Vec<&JsonValue> = engine
        .iter()
        .filter(|r| r.get("status").and_then(|v| v.as_str()) != Some("ok"))
        .collect();
    out.push(format!(
        "  引擎两次运行 + 单位不变性：{} 项，异常 {} 项",
        engine.len(),
        bad.len()
    ));
    for row in bad.iter().take(5) {
        let details: Vec<String> = row
            .get("details")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().map(py_str_value).collect())
            .unwrap_or_default();
        out.push(format!(
            "    ！ {}：{}",
            row.get("case_id").and_then(|v| v.as_str()).unwrap_or(""),
            details.join("；")
        ));
    }
    let corpus: Vec<String> = det
        .get("corpus")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().map(py_str_value).collect())
        .unwrap_or_default();
    let corpus_s = if corpus.is_empty() {
        "一致".to_string()
    } else {
        format!(
            "差异 {} 项：{}",
            corpus.len(),
            corpus
                .iter()
                .take(5)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    out.push(format!(
        "  合成语料位级一致（seed={}）：{}",
        crate::synth::DEFAULT_SEED,
        corpus_s
    ));
    let ir = det.get("ir").cloned().unwrap_or(JsonValue::obj(vec![]));
    let ir_status = ir.get("status").and_then(|v| v.as_str()).unwrap_or("");
    let ir_diffs: Vec<String> = ir
        .get("diffs")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().map(py_str_value).collect())
        .unwrap_or_default();
    let ir_note = ir.get("note").and_then(|v| v.as_str()).unwrap_or("");
    out.push(format!(
        "  整批 IR 两次字节一致：[{}] {} 份，差异 {} 项{}",
        status_label(ir_status),
        get_i64(&ir, "files"),
        ir_diffs.len(),
        if ir_note.is_empty() {
            String::new()
        } else {
            format!("（{}）", ir_note)
        }
    ));
    for name in ir_diffs.iter().take(5) {
        out.push(format!("    ！ {}", name));
    }
    if let Some(JsonValue::Array(checks)) = det.get("reports").and_then(|r| r.get("checks")) {
        for item in checks {
            let ok = matches!(item.get("ok"), Some(JsonValue::Bool(true)));
            let note = item.get("note").and_then(|v| v.as_str()).unwrap_or("");
            out.push(format!(
                "  {} 两次输出一致：[{}]{}",
                item.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                if ok { "达标" } else { "未达标" },
                if note.is_empty() {
                    String::new()
                } else {
                    format!("（{}）", note)
                }
            ));
        }
    }
    let exports = det
        .get("exports")
        .cloned()
        .unwrap_or(JsonValue::obj(vec![]));
    if let Some(JsonValue::Array(items)) = exports.get("items") {
        for item in items {
            let stable = matches!(item.get("stable"), Some(JsonValue::Bool(true)));
            let violations = item
                .get("link_violations")
                .and_then(|v| v.as_array())
                .map(|a| a.len())
                .unwrap_or(0);
            let sha = item.get("sha256").and_then(|v| v.as_str()).unwrap_or("");
            let sha12: String = sha.chars().take(12).collect();
            out.push(format!(
                "  {} docx：两次导出字节一致 {}，外链违规 {} 处（{} 字节，sha256={}）",
                item.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                if stable { "是" } else { "否" },
                violations,
                get_i64(item, "bytes"),
                sha12
            ));
        }
    }
    let skipped = exports
        .get("cards_skipped")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if !skipped.is_empty() {
        out.push(format!("    · {}", skipped));
    }
    let note = exports.get("note").and_then(|v| v.as_str()).unwrap_or("");
    if !note.is_empty() {
        out.push(format!("    ！ {}", note));
    }
    out.join("\n")
}

pub fn render_text(report: &JsonValue, sweep_only: bool, exit_code: Option<i32>) -> String {
    let rule = "=".repeat(72);
    let mut out: Vec<String> = vec![
        rule.clone(),
        format!(
            "sdc bench {}",
            if sweep_only {
                "--sweep（确定性回归）"
            } else {
                "--all（四基准合一，门槛见 plan/05 §六）"
            }
        ),
        rule,
        format!(
            "数据目录：{}",
            report
                .get("data_dir")
                .and_then(|v| v.as_str())
                .unwrap_or("")
        ),
        format!(
            "data_fingerprint：{}",
            report
                .get("data_fingerprint")
                .and_then(|v| v.as_str())
                .unwrap_or("")
        ),
        format!(
            "IR 目录：{}",
            match report.get("ir_dir").and_then(|v| v.as_str()).unwrap_or("") {
                "" => "（无，解析步骤不可用）",
                other => other,
            }
        ),
        format!(
            "套件工作目录：{}",
            report.get("workdir").and_then(|v| v.as_str()).unwrap_or("")
        ),
        String::new(),
    ];
    if !sweep_only {
        out.push("[1] 指标表".to_string());
        out.push(render_metrics(report));
        if let Some(JsonValue::Array(notes)) = report.get("notes") {
            for note in notes {
                out.push(format!("  ！ {}", py_str_value(note)));
            }
        }
        out.push(String::new());
    }
    out.push(format!(
        "[{}] 确定性回归明细",
        if sweep_only { "1" } else { "2" }
    ));
    let det = report
        .get("detail")
        .and_then(|d| d.get("determinism"))
        .cloned()
        .unwrap_or(JsonValue::obj(vec![]));
    out.push(render_determinism(&det));

    if !sweep_only {
        out.push(String::new());
        out.push("[3] 待核对闸门".to_string());
        let gate = report
            .get("detail")
            .and_then(|d| d.get("gate"))
            .cloned()
            .unwrap_or(JsonValue::obj(vec![]));
        let leaks = gate
            .get("leaks")
            .and_then(|v| v.as_array())
            .map(|a| a.len())
            .unwrap_or(0);
        out.push(format!(
            "  演示参数卡 {} 张跑过，漏出数值 {} 例",
            get_i64(&gate, "runs"),
            leaks
        ));
        if let Some(JsonValue::Array(cards)) = gate.get("cards") {
            for row in cards {
                out.push(format!(
                    "    - {} {} → {}（拒算项 {}）",
                    pad_display(row.get("card").and_then(|v| v.as_str()).unwrap_or(""), 34),
                    row.get("module").and_then(|v| v.as_str()).unwrap_or(""),
                    row.get("conclusion").and_then(|v| v.as_str()).unwrap_or(""),
                    get_i64(row, "blocked_items")
                ));
            }
        }
        if let Some(JsonValue::Array(errors)) = gate.get("errors") {
            for line in errors {
                out.push(format!("    ！ {}", py_str_value(line)));
            }
        }
        out.push(String::new());
        let mut tally: BTreeMap<String, i64> = BTreeMap::new();
        if let Some(JsonValue::Array(metrics)) = report.get("metrics") {
            for row in metrics {
                let status = row
                    .get("status")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                *tally.entry(status).or_insert(0) += 1;
            }
        }
        let summary: Vec<String> = STATUS_ORDER
            .iter()
            .filter(|k| tally.contains_key(**k))
            .map(|k| format!("{} {} 项", status_label(k), tally[*k]))
            .collect();
        out.push(format!("汇总：{}", summary.join("，")));
        let unmeasurable: Vec<String> = report
            .get("metrics")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter(|r| r.get("status").and_then(|v| v.as_str()) == Some("unmeasurable"))
                    .map(|r| {
                        r.get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string()
                    })
                    .collect()
            })
            .unwrap_or_default();
        if !unmeasurable.is_empty() {
            out.push(format!(
                "不可判的指标（是诚实的分母 0，不是通过）：{}",
                unmeasurable.join("、")
            ));
        }
    }
    let code = match exit_code {
        Some(c) => c,
        None => report
            .get("exit_code")
            .and_then(|v| v.as_i64())
            .unwrap_or(1) as i32,
    };
    out.push(String::new());
    if matches!(
        report.get("allow_indeterminate"),
        Some(JsonValue::Bool(true))
    ) {
        out.push(format!(
            "退出码：{}（口径 K43 + --allow-indeterminate：全达标 0 / 有未达标 1 / 不可用 2；不可判按 0 放行，但仍逐项列在上面的指标表里，不写成达标）",
            code
        ));
    } else {
        out.push(format!(
            "退出码：{}（口径 K43：全达标 0 / 有未达标或不可判 1 / 不可用 2）",
            code
        ));
    }
    out.push(String::new());
    out.push(format!("免责声明：{}", crate::DISCLAIMER));
    out.join("\n")
}

pub fn metrics_markdown(report: &JsonValue) -> String {
    let mut out: Vec<String> = vec![
        "| 指标 | 门槛 | 实测 | 结论 | 来源命令 |".to_string(),
        "|---|---|---|---|---|".to_string(),
    ];
    if let Some(JsonValue::Array(metrics)) = report.get("metrics") {
        for row in metrics {
            let status = row.get("status").and_then(|v| v.as_str()).unwrap_or("");
            out.push(format!(
                "| {} | {} | {} | {} | `{}` |",
                row.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                row.get("gate").and_then(|v| v.as_str()).unwrap_or(""),
                row.get("measured").and_then(|v| v.as_str()).unwrap_or(""),
                status_label(status),
                row.get("source").and_then(|v| v.as_str()).unwrap_or("")
            ));
        }
    }
    out.join("\n")
}
