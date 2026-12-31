//! sdc bench: cases / selfcheck samples / parse eval / audit eval (mirrors sdc.bench).

use crate::engine::run_case;
use crate::kb::KB;
use crate::parse::{canonical_value, py_os_error_str};
use crate::rules::{effective_status, findings_tokens, run_rules};
use crate::util::*;
use organ_core::json::JsonValue;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

pub const PARSE_F1_GATE: f64 = 0.95;
pub const DETECTION_GATE: f64 = 0.95;

fn card_of(record: &JsonValue) -> JsonValue {
    let mut raw = match record.get("inputs") {
        Some(v @ JsonValue::Object(_)) => v.clone(),
        _ => JsonValue::obj(vec![]),
    };
    raw.set(
        "case_id",
        JsonValue::str(record.get("case_id").map(py_str_value).unwrap_or_default()),
    );
    let module = record.get("module").cloned().unwrap_or(JsonValue::Null);
    raw.set("module", module);
    raw
}

fn is_number(v: &JsonValue) -> bool {
    matches!(
        v,
        JsonValue::Int(_) | JsonValue::BigInt(_) | JsonValue::Float(_)
    )
}

fn compare(expected: &JsonValue, tolerance: &JsonValue, result: &JsonValue) -> (bool, Vec<String>) {
    let mut details = Vec::new();
    let mut ok = true;
    let pairs = match expected.as_object() {
        Some(p) => p,
        None => return (true, details),
    };
    let mut keys: Vec<&String> = pairs.iter().map(|(k, _)| k).collect();
    keys.sort();
    for field in keys {
        let want = expected.get(field).unwrap();
        let got = result.get(field).cloned().unwrap_or(JsonValue::Null);
        if field == "conclusion" || matches!(want, JsonValue::Str(_)) {
            if !py_eq(&got, want) {
                ok = false;
                details.push(format!(
                    "conclusion 期望 {}，实际 {}",
                    py_str_value(want),
                    py_str_value(&got)
                ));
            }
            continue;
        }
        if is_number(want) {
            let tol = tolerance.get(field).cloned().unwrap_or(JsonValue::Null);
            if !is_number(&tol) {
                ok = false;
                details.push(format!(
                    "{} 未登记容差（口径 K3：真值比对容差逐算例登记）",
                    field
                ));
                continue;
            }
            if !is_number(&got) {
                ok = false;
                details.push(format!(
                    "{} 期望 {}，实际 {}（引擎未产出该量）",
                    field,
                    py_str_value(want),
                    py_repr_value(&got)
                ));
                continue;
            }
            let diff = (got.as_f64().unwrap_or(f64::NAN) - want.as_f64().unwrap_or(f64::NAN)).abs();
            if diff > tol.as_f64().unwrap_or(f64::NAN) {
                ok = false;
                details.push(format!(
                    "{} 期望 {}±{}，实际 {}",
                    field,
                    py_str_value(want),
                    py_str_value(&tol),
                    py_str_value(&got)
                ));
            }
            continue;
        }
        if !py_eq(&got, want) {
            ok = false;
            details.push(format!(
                "{} 期望 {}，实际 {}",
                field,
                py_repr_value(want),
                py_repr_value(&got)
            ));
        }
    }
    (ok, details)
}

fn unit_variant(card: &JsonValue) -> (JsonValue, String) {
    let cur = card
        .get("units")
        .and_then(|u| u.get("force"))
        .and_then(|v| v.as_str())
        .unwrap_or("N")
        .to_string();
    if cur != "N" && cur != "kN" {
        return (card.clone(), "skip".to_string());
    }
    let other = if cur == "N" { "kN" } else { "N" };
    let factor = if cur == "N" { 0.001 } else { 1000.0 };
    let mut variant = card.clone();
    if !matches!(variant.get("units"), Some(JsonValue::Object(_))) {
        variant.set("units", JsonValue::obj(vec![]));
    }
    if let Some(u) = variant.get("units").cloned() {
        let mut u = u;
        u.set("force", JsonValue::str(other));
        variant.set("units", u);
    }
    if let Some(forces) = card.get("forces").cloned() {
        let mut names: Vec<String> = forces
            .as_object()
            .map(|p| p.iter().map(|(k, _)| k.clone()).collect())
            .unwrap_or_default();
        names.sort();
        let mut new_forces = forces.clone();
        for name in names {
            if name == "N" || name == "V" || name == "T" {
                let v = forces.get(&name).and_then(|x| x.as_f64()).unwrap_or(0.0);
                new_forces.set(&name, JsonValue::float(v * factor));
            }
        }
        variant.set("forces", new_forces);
    }
    (variant, other.to_string())
}

fn digest(result: &JsonValue) -> String {
    let text = dumps_sorted_oneline(result);
    let mut h = Sha256::new();
    h.update(text.as_bytes());
    format!("{:x}", h.finalize())
}

fn row_base(case_id: &str, module: &JsonValue) -> JsonValue {
    JsonValue::obj(vec![
        ("case_id", JsonValue::str(case_id)),
        ("module", module.clone()),
        ("status", JsonValue::str("error")),
        ("details", JsonValue::arr(vec![])),
    ])
}

pub fn run_cases(kb: &KB) -> JsonValue {
    let records: Vec<&JsonValue> = kb
        .records
        .get("case")
        .map(|v| v.iter().collect())
        .unwrap_or_default();
    let mut verified: Vec<&JsonValue> = records
        .iter()
        .copied()
        .filter(|r| {
            r.as_object().is_some() && r.get("status").and_then(|v| v.as_str()) == Some("verified")
        })
        .collect();
    verified.sort_by_key(|a| a.get("case_id").map(py_str_value).unwrap_or_default());
    let pending: BTreeSet<String> = records
        .iter()
        .filter(|r| {
            r.as_object().is_some() && r.get("status").and_then(|v| v.as_str()) != Some("verified")
        })
        .map(|r| r.get("case_id").map(py_str_value).unwrap_or_default())
        .collect();
    let mut rows: Vec<JsonValue> = Vec::new();
    let mut passed = 0i64;
    for record in &verified {
        let case_id = record.get("case_id").map(py_str_value).unwrap_or_default();
        let mut row = row_base(&case_id, record.get("module").unwrap_or(&JsonValue::Null));
        let card = card_of(record);
        match run_case(kb, &card) {
            Err(err) => {
                if err.code == 2 {
                    row.set("status", JsonValue::str("input_error"));
                    row.set(
                        "details",
                        JsonValue::arr(vec![JsonValue::str(format!(
                            "参数卡不可用：{}",
                            err.message
                        ))]),
                    );
                } else {
                    row.set("status", JsonValue::str("engine_error"));
                    row.set(
                        "details",
                        JsonValue::arr(vec![JsonValue::str(format!(
                            "数据/引擎失败：{}",
                            err.message
                        ))]),
                    );
                }
                rows.push(row);
                continue;
            }
            Ok(result) => {
                if result.get("conclusion").and_then(|v| v.as_str()) == Some("blocked") {
                    let blocked = result
                        .get("blocked")
                        .and_then(|v| v.as_array())
                        .map(|a| a.to_vec())
                        .unwrap_or_default();
                    let first_kind = blocked
                        .first()
                        .and_then(|b| b.get("kind"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("-");
                    let first_id = blocked
                        .first()
                        .and_then(|b| b.get("id"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("-");
                    row.set("status", JsonValue::str("blocked_skip"));
                    row.set(
                        "details",
                        JsonValue::arr(vec![JsonValue::str(format!(
                            "依赖未核对，未对账（不静默通过，口径 K6）；缺 {} 项，首项 {}/{}",
                            blocked.len(),
                            first_kind,
                            first_id
                        ))]),
                    );
                    rows.push(row);
                    continue;
                }
                let tolerance = match record.get("tolerance") {
                    Some(v @ JsonValue::Object(_)) => v.clone(),
                    _ => JsonValue::obj(vec![]),
                };
                let expected = match record.get("expected") {
                    Some(v @ JsonValue::Object(_)) => v.clone(),
                    _ => JsonValue::obj(vec![]),
                };
                let (ok, details) = compare(&expected, &tolerance, &result);
                row.set("status", JsonValue::str(if ok { "pass" } else { "fail" }));
                row.set(
                    "details",
                    JsonValue::arr(details.into_iter().map(JsonValue::str).collect()),
                );
                row.set(
                    "ratio",
                    result.get("ratio").cloned().unwrap_or(JsonValue::Null),
                );
                row.set(
                    "conclusion",
                    result
                        .get("conclusion")
                        .cloned()
                        .unwrap_or(JsonValue::str("")),
                );
                if ok {
                    passed += 1;
                }
                rows.push(row);
            }
        }
    }
    let denominator = verified.len() as i64;
    JsonValue::obj(vec![
        ("denominator", JsonValue::int(denominator)),
        ("passed", JsonValue::int(passed)),
        (
            "pass_rate",
            if denominator > 0 {
                JsonValue::float(passed as f64 / denominator as f64)
            } else {
                JsonValue::Null
            },
        ),
        ("rows", JsonValue::arr(rows)),
        (
            "pending_case_ids",
            JsonValue::arr(pending.into_iter().map(JsonValue::str).collect()),
        ),
    ])
}

pub fn run_selfcheck_samples(kb: &KB) -> Vec<JsonValue> {
    let mut recs: Vec<JsonValue> = kb
        .records
        .get("selfcheck")
        .map(|v| {
            v.iter()
                .filter(|r| r.as_object().is_some())
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    recs.sort_by_key(|a| a.get("case_id").map(py_str_value).unwrap_or_default());
    let mut out = Vec::new();
    for record in &recs {
        let case_id = record.get("case_id").map(py_str_value).unwrap_or_default();
        let mut row = row_base(&case_id, record.get("module").unwrap_or(&JsonValue::Null));
        let wants_rejection = matches!(
            record.get("expect_input_error"),
            Some(JsonValue::Bool(true))
        );
        let card = card_of(record);
        let first = match run_case(kb, &card) {
            Err(err) => {
                if err.code == 2 {
                    if wants_rejection {
                        row.set("status", JsonValue::str("ok"));
                        row.set(
                            "details",
                            JsonValue::arr(vec![JsonValue::str(format!(
                                "按要求判输入不可用（退出码 2 语义）：{}",
                                err.message
                            ))]),
                        );
                    } else {
                        row.set("status", JsonValue::str("input_error"));
                        row.set(
                            "details",
                            JsonValue::arr(vec![JsonValue::str(format!(
                                "自校验样例的参数卡不合法（应作为缺陷修数据）：{}",
                                err.message
                            ))]),
                        );
                    }
                } else {
                    row.set("status", JsonValue::str("engine_error"));
                    row.set(
                        "details",
                        JsonValue::arr(vec![JsonValue::str(err.message.clone())]),
                    );
                }
                out.push(row);
                continue;
            }
            Ok(r) => r,
        };
        if wants_rejection {
            row.set("status", JsonValue::str("fail"));
            row.set(
                "details",
                JsonValue::arr(vec![JsonValue::str(
                    "样例要求判输入不可用，但引擎接受了该参数卡（范围纪律失效）",
                )]),
            );
            out.push(row);
            continue;
        }
        let again = run_case(kb, &card);
        let (variant, toggled) = unit_variant(&card);
        let third = run_case(kb, &variant);
        match (again, third) {
            (Err(e), _) | (_, Err(e)) => {
                row.set("status", JsonValue::str("engine_error"));
                row.set(
                    "details",
                    JsonValue::arr(vec![JsonValue::str(format!(
                        "重复运行或单位换算变体失败：{}",
                        e.message
                    ))]),
                );
                out.push(row);
                continue;
            }
            (Ok(again), Ok(third)) => {
                let mut problems: Vec<String> = Vec::new();
                if digest(&first) != digest(&again) {
                    problems.push("同输入两次运行的 Result 不一致（口径 K8）".to_string());
                }
                if toggled != "skip" {
                    let first_ratio = first.get("ratio").cloned().unwrap_or(JsonValue::Null);
                    let third_ratio = third.get("ratio").cloned().unwrap_or(JsonValue::Null);
                    if first_ratio.is_null() != third_ratio.is_null() {
                        problems.push("换算力单位后 blocked/出数值状态翻转（口径 K1）".to_string());
                    } else if !first_ratio.is_null() && !py_eq(&first_ratio, &third_ratio) {
                        let cur = card
                            .get("units")
                            .and_then(|u| u.get("force"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("N")
                            .to_string();
                        problems.push(format!(
                            "力单位从 {} 换成 {} 后 ratio 变化（口径 K1：换算只在入口层）",
                            cur, toggled
                        ));
                    }
                }
                row.set(
                    "status",
                    JsonValue::str(if problems.is_empty() { "ok" } else { "fail" }),
                );
                let details = if problems.is_empty() {
                    vec!["确定性一致；单位不变性成立".to_string()]
                } else {
                    problems
                };
                row.set(
                    "details",
                    JsonValue::arr(details.into_iter().map(JsonValue::str).collect()),
                );
                row.set(
                    "conclusion",
                    first
                        .get("conclusion")
                        .cloned()
                        .unwrap_or(JsonValue::str("")),
                );
                row.set(
                    "blocked_count",
                    JsonValue::int(
                        first
                            .get("blocked")
                            .and_then(|v| v.as_array())
                            .map(|a| a.len() as i64)
                            .unwrap_or(0),
                    ),
                );
                out.push(row);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// --parse / --audit
// ---------------------------------------------------------------------------

pub const TRUTH_SLOT_ALIASES: &[(&str, &str)] = &[("grade_alt", "grade")];

fn fact(slot: &str, raw: &JsonValue) -> (String, String) {
    let raw_s = py_str_value(raw);
    let canon = canonical_value(slot, &raw_s);
    let val = match canon {
        Some(c) => py_format("%.10g", &[&c as &dyn PyFmt]),
        None => raw_s,
    };
    (slot.to_string(), val)
}

fn truth_facts(doc: &JsonValue) -> Vec<(String, String)> {
    let mut set: BTreeSet<(String, String)> = BTreeSet::new();
    if let Some(pairs) = doc.get("slots").and_then(|v| v.as_object()) {
        for (slot, value) in pairs {
            let aliased = TRUTH_SLOT_ALIASES
                .iter()
                .find(|(a, _)| a == slot)
                .map(|(_, b)| *b)
                .unwrap_or(slot.as_str());
            set.insert(fact(aliased, value));
        }
    }
    set.into_iter().collect()
}

fn ir_facts(ir: &JsonValue) -> Vec<(String, String)> {
    let mut set: BTreeSet<(String, String)> = BTreeSet::new();
    if let Some(JsonValue::Array(items)) = ir.get("slot_evidence") {
        for item in items {
            let slot = item.get("slot").and_then(|v| v.as_str()).unwrap_or("");
            let value = item.get("value").cloned().unwrap_or(JsonValue::str(""));
            set.insert(fact(slot, &value));
        }
    }
    set.into_iter().collect()
}

pub fn ir_files_by_doc(ir_dir: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let dir = Path::new(ir_dir);
    if !dir.is_dir() {
        return out;
    }
    if let Ok(entries) = fs::read_dir(dir) {
        let mut names: Vec<String> = entries
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        for name in names {
            if name.ends_with(".ir.json") {
                let id = name[..name.len() - ".ir.json".len()].to_string();
                out.insert(id, dir.join(&name).to_string_lossy().into_owned());
            }
        }
    }
    out
}

pub fn groundtruth_documents(data_dir: &str) -> Res<Vec<JsonValue>> {
    let path = Path::new(data_dir).join("synth").join("groundtruth.json");
    let raw = fs::read(&path).map_err(|e| {
        SdcError::input(format!(
            "合成语料真值读取失败：{}",
            py_os_error_str(&e, &path.to_string_lossy())
        ))
    })?;
    let text = String::from_utf8_lossy(&raw).into_owned();
    let payload = organ_core::json::parse(&text).map_err(|e| {
        SdcError::input(format!(
            "合成语料真值不是合法 JSON：{}（{}）",
            path.to_string_lossy(),
            e
        ))
    })?;
    match payload.get("documents") {
        Some(JsonValue::Array(docs)) if !docs.is_empty() => Ok(docs.clone()),
        _ => Err(SdcError::input(
            "合成语料真值缺少 documents（先跑 `sdc synth`）",
        )),
    }
}

fn prf(tp: i64, fp: i64, fn_: i64) -> (Option<f64>, Option<f64>, Option<f64>) {
    let precision = if tp + fp > 0 {
        Some(tp as f64 / (tp + fp) as f64)
    } else {
        None
    };
    let recall = if tp + fn_ > 0 {
        Some(tp as f64 / (tp + fn_) as f64)
    } else {
        None
    };
    let denom = 2 * tp + fp + fn_;
    let f1 = if denom > 0 {
        Some(2.0 * tp as f64 / denom as f64)
    } else {
        None
    };
    (precision, recall, f1)
}

fn opt_f(v: Option<f64>) -> JsonValue {
    match v {
        Some(x) => JsonValue::float(x),
        None => JsonValue::Null,
    }
}

pub fn run_parse_eval(data_dir: &str, ir_dir: &str) -> Res<JsonValue> {
    let documents = groundtruth_documents(data_dir)?;
    let available = ir_files_by_doc(ir_dir);
    let mut docs: Vec<JsonValue> = documents;
    docs.sort_by_key(|a| a.get("doc_id").map(py_str_value).unwrap_or_default());
    let mut rows: Vec<JsonValue> = Vec::new();
    let mut tp_total = 0i64;
    let mut fp_total = 0i64;
    let mut fn_total = 0i64;
    let mut per_slot: BTreeMap<String, (i64, i64, i64)> = BTreeMap::new();
    let mut missing: Vec<String> = Vec::new();
    for doc in &docs {
        let doc_id = doc.get("doc_id").map(py_str_value).unwrap_or_default();
        let path = match available.get(&doc_id) {
            Some(p) => p.clone(),
            None => {
                missing.push(doc_id);
                continue;
            }
        };
        let raw = fs::read(&path)
            .map_err(|e| SdcError::input(format!("IR 读取失败：{}", py_os_error_str(&e, &path))))?;
        let ir_text = String::from_utf8_lossy(&raw).into_owned();
        let ir = organ_core::json::parse(&ir_text)
            .map_err(|e| SdcError::input(format!("IR 不是合法 JSON：{}（{}）", path, e)))?;
        let want: Vec<(String, String)> = truth_facts(doc);
        let got: Vec<(String, String)> = ir_facts(&ir);
        let want_set: BTreeSet<(String, String)> = want.iter().cloned().collect();
        let got_set: BTreeSet<(String, String)> = got.iter().cloned().collect();
        let tp = want_set.intersection(&got_set).count() as i64;
        let fp = got_set.difference(&want_set).count() as i64;
        let fn_ = want_set.difference(&got_set).count() as i64;
        tp_total += tp;
        fp_total += fp;
        fn_total += fn_;
        for (slot, _) in want_set.intersection(&got_set) {
            per_slot.entry(slot.clone()).or_default().0 += 1;
        }
        for (slot, _) in got_set.difference(&want_set) {
            per_slot.entry(slot.clone()).or_default().1 += 1;
        }
        for (slot, _) in want_set.difference(&got_set) {
            per_slot.entry(slot.clone()).or_default().2 += 1;
        }
        let missed: Vec<String> = want_set
            .difference(&got_set)
            .map(|(s, v)| format!("{}={}", s, v))
            .collect();
        let extra: Vec<String> = got_set
            .difference(&want_set)
            .map(|(s, v)| format!("{}={}", s, v))
            .collect();
        rows.push(JsonValue::obj(vec![
            ("doc_id", JsonValue::str(doc_id)),
            (
                "ir",
                JsonValue::str(
                    Path::new(&path)
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                ),
            ),
            ("tp", JsonValue::int(tp)),
            ("fp", JsonValue::int(fp)),
            ("fn", JsonValue::int(fn_)),
            (
                "missed",
                JsonValue::arr(missed.into_iter().map(JsonValue::str).collect()),
            ),
            (
                "extra",
                JsonValue::arr(extra.into_iter().map(JsonValue::str).collect()),
            ),
        ]));
    }
    let (precision, recall, f1) = prf(tp_total, fp_total, fn_total);
    let mut slot_rows: Vec<(String, JsonValue)> = Vec::new();
    for (slot, counts) in &per_slot {
        let (p, r, s) = prf(counts.0, counts.1, counts.2);
        slot_rows.push((
            slot.clone(),
            JsonValue::obj(vec![
                ("tp", JsonValue::int(counts.0)),
                ("fp", JsonValue::int(counts.1)),
                ("fn", JsonValue::int(counts.2)),
                ("precision", opt_f(p)),
                ("recall", opt_f(r)),
                ("f1", opt_f(s)),
            ]),
        ));
    }
    let ok = missing.is_empty() && !rows.is_empty() && matches!(f1, Some(x) if x >= PARSE_F1_GATE);
    Ok(JsonValue::obj(vec![
        ("ir_dir", JsonValue::str(ir_dir)),
        ("doc_total", JsonValue::int(docs.len() as i64)),
        ("doc_evaluated", JsonValue::int(rows.len() as i64)),
        (
            "missing_ir",
            JsonValue::arr(missing.into_iter().map(JsonValue::str).collect()),
        ),
        (
            "totals",
            JsonValue::obj(vec![
                ("tp", JsonValue::int(tp_total)),
                ("fp", JsonValue::int(fp_total)),
                ("fn", JsonValue::int(fn_total)),
            ]),
        ),
        ("precision", opt_f(precision)),
        ("recall", opt_f(recall)),
        ("f1", opt_f(f1)),
        ("gate", JsonValue::float(PARSE_F1_GATE)),
        ("per_slot", JsonValue::obj_owned(slot_rows)),
        ("rows", JsonValue::arr(rows)),
        ("ok", JsonValue::Bool(ok)),
    ]))
}

pub fn run_audit_eval(kb: &KB, data_dir: &str, ir_dir: &str) -> Res<JsonValue> {
    let mut documents = groundtruth_documents(data_dir)?;
    documents.sort_by_key(|a| a.get("doc_id").map(py_str_value).unwrap_or_default());
    let available = ir_files_by_doc(ir_dir);
    let rules: Vec<&JsonValue> = kb
        .records
        .get("rule")
        .map(|v| v.iter().filter(|r| r.as_object().is_some()).collect())
        .unwrap_or_default();
    let verified_rules: Vec<&&JsonValue> = rules
        .iter()
        .filter(|r| effective_status(kb, r).0 == "verified")
        .collect();

    let mut injections_total = 0i64;
    let mut injections_detected = 0i64;
    let mut by_type: BTreeMap<String, (i64, i64, i64, i64)> = BTreeMap::new();
    let mut false_positives: Vec<JsonValue> = Vec::new();
    let mut missed: Vec<JsonValue> = Vec::new();
    let mut uncovered: Vec<JsonValue> = Vec::new();
    let mut abnormal_tally = 0i64;
    let mut suspicious_tally = 0i64;
    let mut findings_total = 0i64;
    let mut findings_with_clause = 0i64;
    let mut rows: Vec<JsonValue> = Vec::new();
    let mut missing: Vec<String> = Vec::new();

    for doc in &documents {
        let doc_id = doc.get("doc_id").map(py_str_value).unwrap_or_default();
        let path = match available.get(&doc_id) {
            Some(p) => p.clone(),
            None => {
                missing.push(doc_id);
                continue;
            }
        };
        let raw = fs::read(&path)
            .map_err(|e| SdcError::input(format!("IR 读取失败：{}", py_os_error_str(&e, &path))))?;
        let ir_text = String::from_utf8_lossy(&raw).into_owned();
        let ir = organ_core::json::parse(&ir_text)
            .map_err(|e| SdcError::input(format!("IR 不是合法 JSON：{}（{}）", path, e)))?;
        let report = run_rules(kb, &ir)?;
        let got = findings_tokens(&report);
        let expected: Vec<String> = doc
            .get("expected_non_pass")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().map(py_str_value).collect())
            .unwrap_or_default();
        let got_set: BTreeSet<String> = got.iter().cloned().collect();
        let expected_set: BTreeSet<String> = expected.iter().cloned().collect();
        let findings = report
            .get("findings")
            .and_then(|v| v.as_array())
            .map(|a| a.to_vec())
            .unwrap_or_default();
        for finding in &findings {
            let level = finding.get("level").and_then(|v| v.as_str()).unwrap_or("");
            if level == "abnormal" {
                abnormal_tally += 1;
            }
            if level == "suspicious" {
                suspicious_tally += 1;
            }
            findings_total += 1;
            let has_clause = finding
                .get("clause_ids")
                .and_then(|v| v.as_array())
                .map(|a| !a.is_empty())
                .unwrap_or(false);
            if has_clause {
                findings_with_clause += 1;
            }
        }
        for token in got_set.difference(&expected_set) {
            false_positives.push(JsonValue::obj(vec![
                ("doc_id", JsonValue::str(doc_id.clone())),
                ("token", JsonValue::str(token.clone())),
            ]));
        }
        for token in expected_set.difference(&got_set) {
            uncovered.push(JsonValue::obj(vec![
                ("doc_id", JsonValue::str(doc_id.clone())),
                ("token", JsonValue::str(token.clone())),
            ]));
        }
        if let Some(JsonValue::Array(marks)) = doc.get("injections") {
            for mark in marks {
                let primary = mark
                    .get("primary")
                    .cloned()
                    .unwrap_or(JsonValue::obj(vec![]));
                let rule_id = primary.get("rule").map(py_str_value).unwrap_or_default();
                let kind = mark.get("type").map(py_str_value).unwrap_or_default();
                let bucket = by_type.entry(kind.clone()).or_default();
                bucket.0 += 1;
                injections_total += 1;
                if got_set.contains(&rule_id) {
                    bucket.1 += 1;
                    injections_detected += 1;
                    for finding in &findings {
                        if finding.get("rule_id").and_then(|v| v.as_str()) == Some(rule_id.as_str())
                        {
                            let level = finding.get("level").and_then(|v| v.as_str()).unwrap_or("");
                            if level == "abnormal" {
                                bucket.2 += 1;
                            }
                            if level == "suspicious" {
                                bucket.3 += 1;
                            }
                        }
                    }
                } else {
                    missed.push(JsonValue::obj(vec![
                        ("doc_id", JsonValue::str(doc_id.clone())),
                        ("type", JsonValue::str(kind)),
                        ("rule_id", JsonValue::str(rule_id)),
                        ("note", JsonValue::str("注入项未被检出")),
                    ]));
                }
            }
        }
        let finding_ids: Vec<JsonValue> = findings
            .iter()
            .map(|f| f.get("rule_id").cloned().unwrap_or(JsonValue::str("")))
            .collect();
        rows.push(JsonValue::obj(vec![
            ("doc_id", JsonValue::str(doc_id)),
            (
                "clean",
                JsonValue::Bool(matches!(doc.get("clean"), Some(JsonValue::Bool(true)))),
            ),
            (
                "conclusion",
                report
                    .get("conclusion")
                    .cloned()
                    .unwrap_or(JsonValue::str("")),
            ),
            ("findings", JsonValue::arr(finding_ids)),
            (
                "not_activated",
                JsonValue::int(
                    report
                        .get("not_activated")
                        .and_then(|v| v.as_array())
                        .map(|a| a.len() as i64)
                        .unwrap_or(0),
                ),
            ),
        ]));
    }
    let rate = if injections_total > 0 {
        Some(injections_detected as f64 / injections_total as f64)
    } else {
        None
    };
    let hard_note = if !verified_rules.is_empty() {
        format!(
            "有效档位 verified 的规则 {} 条，可判 abnormal 的检出上限另有分母",
            verified_rules.len()
        )
    } else {
        "分母 0：全部规则的依据只到 located/pending，最高只能判 suspicious（plan/04 §四），语料真值里的 expect=abnormal 是规则升 verified 后的档位".to_string()
    };
    let ok = missing.is_empty()
        && false_positives.is_empty()
        && matches!(rate, Some(r) if r >= DETECTION_GATE);
    let mut by_type_obj: Vec<(String, JsonValue)> = Vec::new();
    for (k, v) in &by_type {
        by_type_obj.push((
            k.clone(),
            JsonValue::obj(vec![
                ("total", JsonValue::int(v.0)),
                ("detected", JsonValue::int(v.1)),
                ("abnormal", JsonValue::int(v.2)),
                ("suspicious", JsonValue::int(v.3)),
            ]),
        ));
    }
    Ok(JsonValue::obj(vec![
        ("ir_dir", JsonValue::str(ir_dir)),
        ("doc_total", JsonValue::int(documents.len() as i64)),
        ("doc_evaluated", JsonValue::int(rows.len() as i64)),
        (
            "missing_ir",
            JsonValue::arr(missing.into_iter().map(JsonValue::str).collect()),
        ),
        ("rules_total", JsonValue::int(rules.len() as i64)),
        (
            "hard_judge_denominator",
            JsonValue::int(verified_rules.len() as i64),
        ),
        ("hard_judge_note", JsonValue::str(hard_note)),
        ("injection_total", JsonValue::int(injections_total)),
        ("injection_detected", JsonValue::int(injections_detected)),
        ("detection_rate", opt_f(rate)),
        ("detection_gate", JsonValue::float(DETECTION_GATE)),
        ("by_type", JsonValue::obj_owned(by_type_obj)),
        ("false_positives", JsonValue::arr(false_positives)),
        ("missed", JsonValue::arr(missed)),
        ("uncovered_expected", JsonValue::arr(uncovered)),
        (
            "level_tally",
            JsonValue::obj(vec![
                ("abnormal", JsonValue::int(abnormal_tally)),
                ("suspicious", JsonValue::int(suspicious_tally)),
            ]),
        ),
        ("findings_total", JsonValue::int(findings_total)),
        ("findings_with_clause", JsonValue::int(findings_with_clause)),
        ("rows", JsonValue::arr(rows)),
        ("ok", JsonValue::Bool(ok)),
    ]))
}

pub fn build_report(kb: &KB, only_cases: bool, allow_indeterminate: bool) -> JsonValue {
    let cases = run_cases(kb);
    let samples = if only_cases {
        Vec::new()
    } else {
        run_selfcheck_samples(kb)
    };
    let denominator = cases
        .get("denominator")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let passed = cases.get("passed").and_then(|v| v.as_i64()).unwrap_or(0);
    let samples_ok = samples
        .iter()
        .all(|r| r.get("status").and_then(|v| v.as_str()) == Some("ok"));
    let ok = (denominator > 0 || allow_indeterminate) && passed == denominator && samples_ok;
    JsonValue::obj(vec![
        ("data_dir", JsonValue::str(kb.data_dir.clone())),
        ("data_fingerprint", JsonValue::str(kb.fingerprint())),
        ("cases", cases),
        ("selfcheck_samples", JsonValue::arr(samples)),
        ("allow_indeterminate", JsonValue::Bool(allow_indeterminate)),
        ("ok", JsonValue::Bool(ok)),
    ])
}

fn line_eq() -> String {
    "=".repeat(72)
}

pub fn render_parse(report: &JsonValue) -> String {
    let mut out: Vec<String> = vec![
        line_eq(),
        "sdc bench --parse（字段级 P/R/F1，对账 data/synth 真值）".to_string(),
        line_eq(),
    ];
    out.push(format!(
        "IR 目录：{}",
        report.get("ir_dir").and_then(|v| v.as_str()).unwrap_or("")
    ));
    out.push(format!(
        "语料 {} 份，参与对账 {} 份",
        report
            .get("doc_total")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        report
            .get("doc_evaluated")
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
    ));
    let missing: Vec<String> = report
        .get("missing_ir")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().map(py_str_value).collect())
        .unwrap_or_default();
    if !missing.is_empty() {
        out.push(py_format(
            "缺少 IR：%s（先跑 `sdc parse --dir … --out-dir …`）",
            &[&missing.join(", ").as_str()],
        ));
    }
    let totals = report
        .get("totals")
        .cloned()
        .unwrap_or(JsonValue::obj(vec![]));
    out.push(format!(
        "事实计数：TP {} / FP {} / FN {}",
        totals.get("tp").and_then(|v| v.as_i64()).unwrap_or(0),
        totals.get("fp").and_then(|v| v.as_i64()).unwrap_or(0),
        totals.get("fn").and_then(|v| v.as_i64()).unwrap_or(0)
    ));
    for (name, key) in [("精确率", "precision"), ("召回率", "recall"), ("F1", "f1")] {
        let value = report.get(key).and_then(|v| v.as_f64());
        let shown = match value {
            Some(v) => py_format("%.4f", &[&v as &dyn PyFmt]),
            None => "n/a".to_string(),
        };
        out.push(format!(
            "{}：{}（门槛 {}）",
            pad_right_chars(name, 6),
            shown,
            py_format("%.2f", &[&PARSE_F1_GATE as &dyn PyFmt])
        ));
    }
    out.push(String::new());
    out.push("分槽位：".to_string());
    out.push(format!(
        "{:<12} {:>5} {:>5} {:>5} {:>8}",
        "slot", "TP", "FP", "FN", "F1"
    ));
    if let Some(pairs) = report.get("per_slot").and_then(|v| v.as_object()) {
        let mut keys: Vec<&String> = pairs.iter().map(|(k, _)| k).collect();
        keys.sort();
        for slot in keys {
            let row = pairs.iter().find(|(k, _)| k == slot).unwrap().1.clone();
            let f1 = row.get("f1").and_then(|v| v.as_f64());
            let shown = match f1 {
                Some(v) => py_format("%.4f", &[&v as &dyn PyFmt]),
                None => "n/a".to_string(),
            };
            out.push(format!(
                "{:<12} {:>5} {:>5} {:>5} {:>8}",
                slot,
                row.get("tp").and_then(|v| v.as_i64()).unwrap_or(0),
                row.get("fp").and_then(|v| v.as_i64()).unwrap_or(0),
                row.get("fn").and_then(|v| v.as_i64()).unwrap_or(0),
                shown
            ));
        }
    }
    let bad: Vec<JsonValue> = report
        .get("rows")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter(|r| {
                    r.get("fp").and_then(|v| v.as_i64()).unwrap_or(0) != 0
                        || r.get("fn").and_then(|v| v.as_i64()).unwrap_or(0) != 0
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    if !bad.is_empty() {
        out.push(String::new());
        out.push("不一致清单（最多 20 条）：".to_string());
        for row in bad.iter().take(20) {
            let missed: Vec<String> = row
                .get("missed")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().map(py_str_value).collect())
                .unwrap_or_default();
            let extra: Vec<String> = row
                .get("extra")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().map(py_str_value).collect())
                .unwrap_or_default();
            let missed_s = if missed.is_empty() {
                "-".to_string()
            } else {
                py_repr_list_str(&missed.iter().map(|s| s.as_str()).collect::<Vec<_>>())
            };
            let extra_s = if extra.is_empty() {
                "-".to_string()
            } else {
                py_repr_list_str(&extra.iter().map(|s| s.as_str()).collect::<Vec<_>>())
            };
            out.push(format!(
                "  {} 漏 {} / 多 {}",
                row.get("doc_id").and_then(|v| v.as_str()).unwrap_or(""),
                missed_s,
                extra_s
            ));
        }
    }
    out.push(String::new());
    let ok = matches!(report.get("ok"), Some(JsonValue::Bool(true)));
    out.push(format!(
        "结论：{}",
        if ok {
            "达标"
        } else {
            "未达标（见上）"
        }
    ));
    out.push(format!("免责声明：{}", crate::DISCLAIMER));
    out.join("\n")
}

fn pad_right_chars(s: &str, width: usize) -> String {
    let n = s.chars().count();
    if n >= width {
        s.to_string()
    } else {
        format!("{}{}", s, " ".repeat(width - n))
    }
}

pub fn render_audit(report: &JsonValue) -> String {
    let mut out: Vec<String> = vec![
        line_eq(),
        "sdc bench --audit（缺陷检出率 / 误报，按 K4 非 pass 集合对账）".to_string(),
        line_eq(),
    ];
    out.push(format!(
        "IR 目录：{}；规则 {} 条",
        report.get("ir_dir").and_then(|v| v.as_str()).unwrap_or(""),
        report
            .get("rules_total")
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
    ));
    out.push(format!(
        "语料 {} 份，参与对账 {} 份",
        report
            .get("doc_total")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        report
            .get("doc_evaluated")
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
    ));
    let missing: Vec<String> = report
        .get("missing_ir")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().map(py_str_value).collect())
        .unwrap_or_default();
    if !missing.is_empty() {
        out.push(format!("缺少 IR：{}", missing.join(", ")));
    }
    let rate = report.get("detection_rate").and_then(|v| v.as_f64());
    let rate_s = match rate {
        Some(r) => py_format("%.4f", &[&r as &dyn PyFmt]),
        None => "n/a".to_string(),
    };
    out.push(format!(
        "注入项 {} 处，检出 {} 处，检出率 {}（门槛 {}；suspicious 同样计为检出）",
        report
            .get("injection_total")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        report
            .get("injection_detected")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        rate_s,
        py_format("%.2f", &[&DETECTION_GATE as &dyn PyFmt])
    ));
    out.push(format!(
        "误报（非注入项被判非 pass）：{} 处（硬门 0）",
        report
            .get("false_positives")
            .and_then(|v| v.as_array())
            .map(|a| a.len())
            .unwrap_or(0)
    ));
    let tally = report
        .get("level_tally")
        .cloned()
        .unwrap_or(JsonValue::obj(vec![]));
    out.push(format!(
        "等级分布：abnormal {} / suspicious {}",
        tally.get("abnormal").and_then(|v| v.as_i64()).unwrap_or(0),
        tally
            .get("suspicious")
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
    ));
    out.push(String::new());
    out.push("分类计数：".to_string());
    if let Some(pairs) = report.get("by_type").and_then(|v| v.as_object()) {
        let mut keys: Vec<&String> = pairs.iter().map(|(k, _)| k).collect();
        keys.sort();
        for kind in keys {
            let row = &pairs.iter().find(|(k, _)| k == kind).unwrap().1;
            out.push(format!(
                "  {} 注入 {}，检出 {}（abnormal {} / suspicious {}）",
                pad_right_chars(kind, 28),
                row.get("total").and_then(|v| v.as_i64()).unwrap_or(0),
                row.get("detected").and_then(|v| v.as_i64()).unwrap_or(0),
                row.get("abnormal").and_then(|v| v.as_i64()).unwrap_or(0),
                row.get("suspicious").and_then(|v| v.as_i64()).unwrap_or(0)
            ));
        }
    }
    out.push(String::new());
    out.push(format!(
        "[可硬判分母] {} —— {}",
        report
            .get("hard_judge_denominator")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        report
            .get("hard_judge_note")
            .and_then(|v| v.as_str())
            .unwrap_or("")
    ));
    if let Some(JsonValue::Array(items)) = report.get("missed") {
        if !items.is_empty() {
            out.push(String::new());
            out.push("漏检：".to_string());
            for item in items {
                out.push(format!(
                    "  - {} {}（{}）：{}",
                    item.get("doc_id").and_then(|v| v.as_str()).unwrap_or(""),
                    item.get("rule_id").and_then(|v| v.as_str()).unwrap_or(""),
                    item.get("type").and_then(|v| v.as_str()).unwrap_or(""),
                    item.get("note").and_then(|v| v.as_str()).unwrap_or("")
                ));
            }
        }
    }
    if let Some(JsonValue::Array(items)) = report.get("false_positives") {
        if !items.is_empty() {
            out.push(String::new());
            out.push("误报明细：".to_string());
            for item in items {
                out.push(format!(
                    "  - {} → {}",
                    item.get("doc_id").and_then(|v| v.as_str()).unwrap_or(""),
                    item.get("token").and_then(|v| v.as_str()).unwrap_or("")
                ));
            }
        }
    }
    if let Some(JsonValue::Array(items)) = report.get("uncovered_expected") {
        if !items.is_empty() {
            out.push(String::new());
            out.push("期望集中未出现的连带结论（不计误报，但要说清差在哪）：".to_string());
            for item in items {
                out.push(format!(
                    "  - {} ← {}",
                    item.get("doc_id").and_then(|v| v.as_str()).unwrap_or(""),
                    item.get("token").and_then(|v| v.as_str()).unwrap_or("")
                ));
            }
        }
    }
    out.push(String::new());
    let ok = matches!(report.get("ok"), Some(JsonValue::Bool(true)));
    out.push(format!(
        "结论：{}",
        if ok {
            "达标"
        } else {
            "未达标（见上）"
        }
    ));
    out.push(format!("免责声明：{}", crate::DISCLAIMER));
    out.join("\n")
}

pub fn render_text(report: &JsonValue) -> String {
    let cases = report
        .get("cases")
        .cloned()
        .unwrap_or(JsonValue::obj(vec![]));
    let mut out: Vec<String> = vec![
        line_eq(),
        "sdc bench（算例真值库对账）".to_string(),
        line_eq(),
    ];
    out.push(format!(
        "数据目录：{}",
        report
            .get("data_dir")
            .and_then(|v| v.as_str())
            .unwrap_or("")
    ));
    out.push(format!(
        "data_fingerprint：{}",
        report
            .get("data_fingerprint")
            .and_then(|v| v.as_str())
            .unwrap_or("")
    ));
    out.push(String::new());
    out.push("[1] 通过率（分母只含 status=verified 算例，口径 K6）".to_string());
    let denom = cases
        .get("denominator")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    if denom == 0 {
        out.push(
            "  分母 0，样本待补 —— 无来源可确证的算例一律不作真值（口径 K7/D07）。".to_string(),
        );
        out.push("  这是诚实结果，不是通过；不得用编造来源换取通过率数字。".to_string());
        if matches!(
            report.get("allow_indeterminate"),
            Some(JsonValue::Bool(true))
        ) {
            out.push("  本次带 --allow-indeterminate：这一项按「不可判」放行（不计失败），「未达标」仍判失败。".to_string());
        }
    } else {
        let passed = cases.get("passed").and_then(|v| v.as_i64()).unwrap_or(0);
        let rate = cases
            .get("pass_rate")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        out.push(py_format(
            "  %d / %d 通过，通过率 %.1f%%",
            &[&passed, &denom, &(100.0f64 * rate)],
        ));
    }
    if let Some(JsonValue::Array(rows)) = cases.get("rows") {
        for row in rows {
            let status = row.get("status").and_then(|v| v.as_str()).unwrap_or("");
            let mark = match status {
                "pass" => "OK  ",
                "fail" => "FAIL",
                "blocked_skip" => "SKIP",
                "input_error" => "IN  ",
                "engine_error" => "ERR ",
                other => other,
            };
            out.push(format!(
                "  [{}] {} ({})",
                mark,
                row.get("case_id").and_then(|v| v.as_str()).unwrap_or(""),
                row.get("module").and_then(|v| v.as_str()).unwrap_or("")
            ));
            if let Some(JsonValue::Array(details)) = row.get("details") {
                for d in details {
                    out.push(format!("        · {}", py_str_value(d)));
                }
            }
        }
    }
    let pending: Vec<String> = cases
        .get("pending_case_ids")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().map(py_str_value).collect())
        .unwrap_or_default();
    if !pending.is_empty() {
        out.push(format!("  未计入分母的算例：{}", pending.join(", ")));
    }
    out.push(String::new());
    let samples = report
        .get("selfcheck_samples")
        .and_then(|v| v.as_array())
        .map(|a| a.to_vec())
        .unwrap_or_default();
    if !samples.is_empty() {
        out.push("[2] 引擎自校验样例（不进通过率分母，口径 D07）".to_string());
        for row in &samples {
            let status = row.get("status").and_then(|v| v.as_str()).unwrap_or("");
            let extra = if status == "ok" {
                format!(
                    "（结论 {}，blocked 项 {}）",
                    row.get("conclusion")
                        .and_then(|v| v.as_str())
                        .unwrap_or("-"),
                    row.get("blocked_count")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0)
                )
            } else {
                String::new()
            };
            out.push(format!(
                "  [{}] {} ({}){}",
                if status == "ok" { "OK  " } else { status },
                row.get("case_id").and_then(|v| v.as_str()).unwrap_or(""),
                row.get("module").and_then(|v| v.as_str()).unwrap_or(""),
                extra
            ));
            if let Some(JsonValue::Array(details)) = row.get("details") {
                for d in details {
                    out.push(format!("        · {}", py_str_value(d)));
                }
            }
        }
        out.push(String::new());
    }
    out.push(format!("免责声明：{}", crate::DISCLAIMER));
    out.join("\n")
}
