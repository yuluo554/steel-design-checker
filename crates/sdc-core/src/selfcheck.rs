//! sdc selfcheck: data integrity audit + three-tier status board + gate view
//! + progress board + verification queue + data fingerprint (mirrors sdc.selfcheck).

use crate::kb::{
    all_module_gates, load_kb_cached, KB, KINDS, THRESHOLD_FIELDS, THRESHOLD_KINDS,
    VERIFIED_BY_REQUIRED,
};
use crate::parse::SLOT_NAMES;
use crate::rules::{effective_status, level_for};
use crate::util::*;
use organ_core::json::JsonValue;
use std::collections::{BTreeMap, BTreeSet};

const KB_KINDS: &[&str] = &["clause", "table", "formula", "symbol"];
const PROGRESS_KINDS: &[&str] = &["clause", "table", "formula", "symbol", "rule", "checklist"];
pub const REASON_ORDER: &[&str] = &[
    "slot_unsupported",
    "threshold_unverified",
    "matrix_silent",
    "active",
];

pub fn reason_label(reason: &str) -> &'static str {
    match reason {
        "slot_unsupported" => "解析层没有这个槽位（与核对无关，先补抽取）",
        "threshold_unverified" => "阈值未核对（一律写 null，判定层不启用）",
        "matrix_silent" => "闸门表在该档位不出结论（plan/04 §四）",
        "active" => "已启用（依据档位内的结论可判）",
        _ => "",
    }
}

fn pad_left(s: &str, width: usize) -> String {
    let n = s.chars().count();
    if n >= width {
        s.to_string()
    } else {
        format!("{}{}", " ".repeat(width - n), s)
    }
}
fn pad_right(s: &str, width: usize) -> String {
    let n = s.chars().count();
    if n >= width {
        s.to_string()
    } else {
        format!("{}{}", s, " ".repeat(width - n))
    }
}

fn counts_of(kb: &KB) -> JsonValue {
    let mut out = Vec::new();
    for kind in KINDS {
        let recs: Vec<&JsonValue> = kb
            .records
            .get(*kind)
            .map(|v| v.iter().filter(|r| r.as_object().is_some()).collect())
            .unwrap_or_default();
        let statuses: Vec<Option<String>> = recs
            .iter()
            .map(|r| {
                r.get("status")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
            })
            .collect();
        let count = |want: &str| {
            statuses
                .iter()
                .filter(|s| s.as_deref() == Some(want))
                .count() as i64
        };
        let known = ["verified", "located", "pending", "selfcheck"];
        let no_status = statuses
            .iter()
            .filter(|s| match s {
                Some(v) => !known.contains(&v.as_str()),
                None => true,
            })
            .count() as i64;
        out.push((
            kind.to_string(),
            JsonValue::obj(vec![
                ("total", JsonValue::int(recs.len() as i64)),
                ("verified", JsonValue::int(count("verified"))),
                ("located", JsonValue::int(count("located"))),
                ("pending", JsonValue::int(count("pending"))),
                ("selfcheck_only", JsonValue::int(count("selfcheck"))),
                ("no_status", JsonValue::int(no_status)),
            ]),
        ));
    }
    JsonValue::obj_owned(out)
}

pub fn traceability(kb: &KB) -> JsonValue {
    let mut checked = 0i64;
    let mut complete = 0i64;
    for kind in KB_KINDS {
        if let Some(recs) = kb.records.get(*kind) {
            for rec in recs {
                if rec.as_object().is_none() {
                    continue;
                }
                let status = rec.get("status").and_then(|v| v.as_str()).unwrap_or("");
                if status != "located" && status != "verified" {
                    continue;
                }
                checked += 1;
                if let Some(vb @ JsonValue::Object(_)) = rec.get("verified_by") {
                    let ok = VERIFIED_BY_REQUIRED.iter().all(|f| match vb.get(f) {
                        Some(JsonValue::Str(s)) => !s.is_empty() && s != "待补",
                        Some(JsonValue::Bool(b)) => *b,
                        Some(JsonValue::Int(i)) => *i != 0,
                        Some(JsonValue::Float(x)) => *x != 0.0,
                        Some(JsonValue::Null) | None => false,
                        Some(_) => true,
                    });
                    if ok {
                        complete += 1;
                    }
                }
            }
        }
    }
    JsonValue::obj(vec![
        ("checked_total", JsonValue::int(checked)),
        ("checked_with_channel", JsonValue::int(complete)),
    ])
}

fn status_board(kb: &KB) -> JsonValue {
    let mut board: Vec<(String, JsonValue)> = Vec::new();
    for kind in KB_KINDS {
        let mut buckets: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for b in ["pending", "located", "verified"] {
            buckets.insert(b.to_string(), Vec::new());
        }
        if let Some(recs) = kb.records.get(*kind) {
            for rec in recs {
                if rec.as_object().is_none() {
                    continue;
                }
                let status = rec.get("status").and_then(|v| v.as_str()).unwrap_or("");
                if let Some(list) = buckets.get_mut(status) {
                    list.push(kb.id_of(kind, rec));
                }
            }
        }
        let mut obj = Vec::new();
        for (k, mut v) in buckets {
            v.sort();
            obj.push((
                k,
                JsonValue::arr(v.into_iter().map(JsonValue::str).collect()),
            ));
        }
        board.push(((*kind).to_string(), JsonValue::obj_owned(obj)));
    }
    let mut cases: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for b in ["pending", "selfcheck", "verified"] {
        cases.insert(b.to_string(), Vec::new());
    }
    if let Some(recs) = kb.records.get("case") {
        for rec in recs {
            if rec.as_object().is_none() {
                continue;
            }
            let status = rec.get("status").and_then(|v| v.as_str()).unwrap_or("");
            if let Some(list) = cases.get_mut(status) {
                list.push(rec.get("case_id").map(py_str_value).unwrap_or_default());
            }
        }
    }
    let mut obj = Vec::new();
    for (k, mut v) in cases {
        v.sort();
        obj.push((
            k,
            JsonValue::arr(v.into_iter().map(JsonValue::str).collect()),
        ));
    }
    board.push(("case".to_string(), JsonValue::obj_owned(obj)));
    JsonValue::obj_owned(board)
}

fn condition_slots(condition: &JsonValue, out: &mut Vec<String>) {
    let pairs = match condition.as_object() {
        Some(p) if p.len() == 1 => p,
        _ => return,
    };
    let (op, value) = &pairs[0];
    match op.as_str() {
        "slot_present" | "slot_absent" => {
            if let Some(s) = value.as_str() {
                if !s.is_empty() {
                    out.push(s.to_string());
                }
            }
        }
        "slot_in" => {
            if let Some(JsonValue::Object(o)) = Some(value) {
                if let Some(JsonValue::Str(s)) = o.iter().find(|(k, _)| k == "slot").map(|(_, v)| v)
                {
                    if !s.is_empty() {
                        out.push(s.clone());
                    }
                }
            }
        }
        "all_of" | "any_of" => {
            if let Some(JsonValue::Array(items)) = Some(value) {
                for sub in items {
                    condition_slots(sub, out);
                }
            }
        }
        "not" => condition_slots(value, out),
        _ => {}
    }
}

fn assert_slots(assert_spec: &JsonValue) -> Vec<String> {
    let mut out = Vec::new();
    if assert_spec.as_object().is_none() {
        return out;
    }
    if let Some(v) = assert_spec.get("slot") {
        if v.truthy() {
            out.push(py_str_value(v));
        }
    }
    for field in ["slots", "require_any_slots"] {
        if let Some(JsonValue::Array(items)) = assert_spec.get(field) {
            for it in items {
                out.push(py_str_value(it));
            }
        }
    }
    out
}

fn unverified_basis(kb: &KB, basis: Option<&JsonValue>) -> Vec<String> {
    let mut blockers: BTreeSet<String> = BTreeSet::new();
    if let Some(JsonValue::Array(items)) = basis {
        for entry in items {
            if entry.as_object().is_none() {
                continue;
            }
            let clause_id = match entry.get("clause_id") {
                Some(v) if v.truthy() => py_str_value(v),
                _ => String::new(),
            };
            if clause_id.is_empty() {
                continue;
            }
            let status = kb
                .get("clause", &clause_id)
                .and_then(|c| c.get("status"))
                .and_then(|v| v.as_str())
                .unwrap_or("missing");
            if status != "verified" {
                blockers.insert(clause_id);
            }
        }
    }
    blockers.into_iter().collect()
}

fn threshold_null_of(assert_spec: &JsonValue) -> Vec<String> {
    let kind = assert_spec
        .get("kind")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if !THRESHOLD_KINDS.contains(&kind) {
        return Vec::new();
    }
    let mut out: Vec<String> = THRESHOLD_FIELDS
        .iter()
        .filter(|f| assert_spec.get(f).map(|v| v.is_null()).unwrap_or(false))
        .map(|f| f.to_string())
        .collect();
    out.sort();
    out
}

fn rule_board(kb: &KB) -> JsonValue {
    let mut rules: Vec<JsonValue> = kb
        .records
        .get("rule")
        .map(|v| {
            v.iter()
                .filter(|r| r.as_object().is_some())
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    rules.sort_by_key(|a| a.get("id").map(py_str_value).unwrap_or_default());
    let mut rows = Vec::new();
    for rec in &rules {
        let rule_id = rec.get("id").map(py_str_value).unwrap_or_default();
        let (status, basis_detail) = effective_status(kb, rec);
        let assert_spec = match rec.get("assert") {
            Some(v) if v.as_object().is_some() => v.clone(),
            _ => JsonValue::obj(vec![]),
        };
        let mut slots: BTreeSet<String> = BTreeSet::new();
        for s in assert_slots(&assert_spec) {
            slots.insert(s);
        }
        let mut when_slots = Vec::new();
        if let Some(w) = rec.get("when") {
            condition_slots(w, &mut when_slots);
        }
        for s in when_slots {
            slots.insert(s);
        }
        let slots: Vec<String> = slots.into_iter().collect();
        let mut unsupported: Vec<String> = slots
            .iter()
            .filter(|s| !SLOT_NAMES.contains(&s.as_str()))
            .cloned()
            .collect();
        unsupported.sort();
        let threshold_null = threshold_null_of(&assert_spec);
        let check_type = rec
            .get("check_type")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let silent = ["missing", "mismatch", "ambiguous"]
            .iter()
            .any(|outcome| level_for(&check_type, outcome, &status).is_none());
        let reason = if !unsupported.is_empty() {
            "slot_unsupported"
        } else if !threshold_null.is_empty() {
            "threshold_unverified"
        } else if silent {
            "matrix_silent"
        } else {
            "active"
        };
        rows.push(JsonValue::obj(vec![
            ("id", JsonValue::str(rule_id)),
            (
                "name",
                rec.get("name").cloned().unwrap_or(JsonValue::str("")),
            ),
            ("check_type", JsonValue::str(check_type)),
            (
                "status",
                rec.get("status").cloned().unwrap_or(JsonValue::str("")),
            ),
            ("effective_status", JsonValue::str(status)),
            (
                "basis",
                JsonValue::arr(basis_detail.into_iter().map(JsonValue::str).collect()),
            ),
            (
                "slots",
                JsonValue::arr(slots.into_iter().map(JsonValue::str).collect()),
            ),
            (
                "unsupported_slots",
                JsonValue::arr(unsupported.into_iter().map(JsonValue::str).collect()),
            ),
            (
                "threshold_null",
                JsonValue::arr(threshold_null.into_iter().map(JsonValue::str).collect()),
            ),
            ("reason", JsonValue::str(reason)),
            (
                "blockers",
                JsonValue::arr(
                    unverified_basis(kb, rec.get("basis"))
                        .into_iter()
                        .map(JsonValue::str)
                        .collect(),
                ),
            ),
        ]));
    }
    let mut counts = Vec::new();
    for reason in REASON_ORDER {
        let n = rows
            .iter()
            .filter(|r| r.get("reason").and_then(|v| v.as_str()) == Some(*reason))
            .count() as i64;
        counts.push((reason.to_string(), JsonValue::int(n)));
    }
    JsonValue::obj(vec![
        ("rules", JsonValue::arr(rows)),
        ("counts", JsonValue::obj_owned(counts)),
    ])
}

fn checklist_board(kb: &KB) -> JsonValue {
    let mut recs: Vec<JsonValue> = kb
        .records
        .get("checklist")
        .map(|v| {
            v.iter()
                .filter(|r| r.as_object().is_some())
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    recs.sort_by_key(|a| a.get("id").map(py_str_value).unwrap_or_default());
    let mut rows = Vec::new();
    for rec in &recs {
        let check = rec
            .get("check")
            .filter(|c| c.as_object().is_some())
            .cloned();
        let assert_spec = match &check {
            Some(c) => c.get("assert").cloned().unwrap_or(JsonValue::obj(vec![])),
            None => JsonValue::obj(vec![]),
        };
        let threshold_null = threshold_null_of(&assert_spec);
        let clause_id = match rec.get("clause_id") {
            Some(v) if v.truthy() => py_str_value(v),
            _ => String::new(),
        };
        let blockers = if clause_id.is_empty() {
            Vec::new()
        } else {
            let basis = JsonValue::arr(vec![JsonValue::obj(vec![
                ("clause_id", JsonValue::str(clause_id.clone())),
                ("gist", JsonValue::str("")),
            ])]);
            unverified_basis(kb, Some(&basis))
        };
        let auto = match &check {
            Some(c) => c.get("assert").is_some(),
            None => false,
        };
        rows.push(JsonValue::obj(vec![
            (
                "id",
                rec.get("id")
                    .map(py_str_value)
                    .map(JsonValue::str)
                    .unwrap_or(JsonValue::str("")),
            ),
            (
                "chapter",
                rec.get("chapter").cloned().unwrap_or(JsonValue::str("")),
            ),
            (
                "status",
                rec.get("status").cloned().unwrap_or(JsonValue::str("")),
            ),
            ("auto", JsonValue::Bool(auto)),
            (
                "threshold_null",
                JsonValue::arr(threshold_null.into_iter().map(JsonValue::str).collect()),
            ),
            (
                "blockers",
                JsonValue::arr(blockers.into_iter().map(JsonValue::str).collect()),
            ),
        ]));
    }
    let total = rows.len() as i64;
    let auto_judgeable = rows
        .iter()
        .filter(|r| matches!(r.get("auto"), Some(JsonValue::Bool(true))))
        .count() as i64;
    let manip = rows
        .iter()
        .filter(|r| !matches!(r.get("auto"), Some(JsonValue::Bool(true))))
        .count() as i64;
    let threshold_null = rows
        .iter()
        .filter(|r| {
            r.get("threshold_null")
                .and_then(|v| v.as_array())
                .map(|a| !a.is_empty())
                .unwrap_or(false)
        })
        .count() as i64;
    JsonValue::obj(vec![
        ("total", JsonValue::int(total)),
        ("auto_judgeable", JsonValue::int(auto_judgeable)),
        ("manual_only", JsonValue::int(manip)),
        ("threshold_null", JsonValue::int(threshold_null)),
        ("entries", JsonValue::arr(rows)),
    ])
}

fn verify_queue(rule_board: &JsonValue, checklist_board: &JsonValue, kb: &KB) -> JsonValue {
    let mut buckets: BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)> = BTreeMap::new();
    if let Some(JsonValue::Array(rows)) = rule_board.get("rules") {
        for row in rows {
            let rid = row.get("id").map(py_str_value).unwrap_or_default();
            if let Some(JsonValue::Array(blockers)) = row.get("blockers") {
                for b in blockers {
                    let cid = py_str_value(b);
                    buckets.entry(cid).or_default().0.insert(rid.clone());
                }
            }
        }
    }
    if let Some(JsonValue::Array(rows)) = checklist_board.get("entries") {
        for row in rows {
            let rid = row.get("id").map(py_str_value).unwrap_or_default();
            if let Some(JsonValue::Array(blockers)) = row.get("blockers") {
                for b in blockers {
                    let cid = py_str_value(b);
                    buckets.entry(cid).or_default().1.insert(rid.clone());
                }
            }
        }
    }
    let mut out: Vec<(i64, String, JsonValue)> = Vec::new();
    for (clause_id, (rules, entries)) in buckets {
        let rec = kb.get("clause", &clause_id);
        let status = rec
            .and_then(|r| r.get("status"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("missing")
            .to_string();
        let standard = rec
            .and_then(|r| r.get("standard"))
            .cloned()
            .unwrap_or(JsonValue::str(""));
        let clause_no = rec
            .and_then(|r| r.get("clause_no"))
            .cloned()
            .unwrap_or(JsonValue::str(""));
        let gist = match rec {
            Some(r) => match r.get("gist") {
                Some(v) if v.truthy() => v.clone(),
                _ => r.get("title").cloned().unwrap_or(JsonValue::str("")),
            },
            None => JsonValue::str(""),
        };
        let unlock = (rules.len() + entries.len()) as i64;
        let rules_v: Vec<JsonValue> = rules.iter().cloned().map(JsonValue::str).collect();
        let entries_v: Vec<JsonValue> = entries.iter().cloned().map(JsonValue::str).collect();
        out.push((
            unlock,
            clause_id.clone(),
            JsonValue::obj(vec![
                ("clause_id", JsonValue::str(clause_id)),
                ("status", JsonValue::str(status)),
                ("standard", standard),
                ("clause_no", clause_no),
                ("gist", gist),
                ("rules", JsonValue::arr(rules_v)),
                ("entries", JsonValue::arr(entries_v)),
                ("unlock_count", JsonValue::int(unlock)),
            ]),
        ));
    }
    out.sort_by_key(|a| (-a.0, a.1.clone()));
    JsonValue::arr(out.into_iter().map(|(_, _, v)| v).collect())
}

fn progress_of(kb: &KB) -> JsonValue {
    let mut out = Vec::new();
    for kind in PROGRESS_KINDS {
        let recs: Vec<&JsonValue> = kb
            .records
            .get(*kind)
            .map(|v| v.iter().filter(|r| r.as_object().is_some()).collect())
            .unwrap_or_default();
        let total = recs.len();
        let count = |want: &str| {
            recs.iter()
                .filter(|r| r.get("status").and_then(|v| v.as_str()) == Some(want))
                .count()
        };
        let verified = count("verified");
        let percent = if total > 0 {
            verified as f64 / total as f64 * 100.0
        } else {
            0.0
        };
        out.push((
            (*kind).to_string(),
            JsonValue::obj(vec![
                ("total", JsonValue::int(total as i64)),
                ("verified", JsonValue::int(verified as i64)),
                ("located", JsonValue::int(count("located") as i64)),
                ("pending", JsonValue::int(count("pending") as i64)),
                ("percent_verified", JsonValue::float(percent)),
            ]),
        ));
    }
    JsonValue::obj_owned(out)
}

pub fn build_report(data_dir: &str) -> JsonValue {
    let kb = load_kb_cached(data_dir);
    let rb = rule_board(&kb);
    let cb = checklist_board(&kb);
    let queue = verify_queue(&rb, &cb, &kb);
    JsonValue::obj(vec![
        ("data_dir", JsonValue::str(data_dir)),
        ("counts", counts_of(&kb)),
        ("traceability", traceability(&kb)),
        ("problems", JsonValue::arr(kb.problems.clone())),
        ("modules", JsonValue::arr(all_module_gates(&kb))),
        ("status_board", status_board(&kb)),
        ("progress", progress_of(&kb)),
        ("rules", rb),
        ("checklist", cb),
        ("verify_queue", queue),
        ("data_fingerprint", JsonValue::str(kb.fingerprint())),
        ("ok", JsonValue::Bool(kb.problems.is_empty())),
    ])
}

fn get_i64(v: &JsonValue, key: &str) -> i64 {
    v.get(key).and_then(|x| x.as_i64()).unwrap_or(0)
}
fn get_s<'a>(v: &'a JsonValue, key: &str) -> &'a str {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("")
}

pub fn render_text(report: &JsonValue) -> String {
    let rule = "=".repeat(72);
    let mut out: Vec<String> = vec![
        rule.clone(),
        "sdc selfcheck（数据完整性与三档 status 看板）".to_string(),
        rule,
    ];
    out.push(format!("数据目录：{}", get_s(report, "data_dir")));
    out.push(format!(
        "data_fingerprint：{}",
        get_s(report, "data_fingerprint")
    ));
    out.push(String::new());

    out.push("[1] 记录计数（口径见 plan/05 §一/§二）".to_string());
    out.push(format!(
        "{} {} {} {} {} {} {}",
        pad_right("kind", 9),
        pad_left("total", 5),
        pad_left("verified", 8),
        pad_left("located", 7),
        pad_left("pending", 7),
        pad_left("selfchk", 7),
        pad_left("无档", 7)
    ));
    let counts = report
        .get("counts")
        .cloned()
        .unwrap_or(JsonValue::obj(vec![]));
    for kind in KINDS {
        let c = counts.get(kind).cloned().unwrap_or(JsonValue::obj(vec![]));
        out.push(format!(
            "{} {} {} {} {} {} {}",
            pad_right(kind, 9),
            pad_left(&get_i64(&c, "total").to_string(), 5),
            pad_left(&get_i64(&c, "verified").to_string(), 8),
            pad_left(&get_i64(&c, "located").to_string(), 7),
            pad_left(&get_i64(&c, "pending").to_string(), 7),
            pad_left(&get_i64(&c, "selfcheck_only").to_string(), 7),
            pad_left(&get_i64(&c, "no_status").to_string(), 7)
        ));
    }
    let trace = report
        .get("traceability")
        .cloned()
        .unwrap_or(JsonValue::obj(vec![]));
    out.push(format!(
        "已挂核对档的渠道完整率：{} / {}",
        get_i64(&trace, "checked_with_channel"),
        get_i64(&trace, "checked_total")
    ));
    out.push(String::new());

    let problems = report
        .get("problems")
        .and_then(|v| v.as_array())
        .map(|a| a.to_vec())
        .unwrap_or_default();
    out.push(format!("[2] 结构与引用问题：{} 项", problems.len()));
    if problems.is_empty() {
        out.push("  无".to_string());
    } else {
        for p in problems.iter().take(40) {
            let id = get_s(p, "id");
            out.push(format!(
                "  - [{}] {} {}.{}：{}",
                get_s(p, "type"),
                get_s(p, "file"),
                if id.is_empty() { "(无 id)" } else { id },
                get_s(p, "field"),
                get_s(p, "problem")
            ));
        }
        if problems.len() > 40 {
            out.push(format!("  …（其余 {} 项见 --json）", problems.len() - 40));
        }
    }
    out.push(String::new());

    out.push("[3] 模块门控（只有 verified 能进计算）".to_string());
    if let Some(JsonValue::Array(mods)) = report.get("modules") {
        for gate in mods {
            out.push(format!(
                "  {} {} {}",
                pad_right(get_s(gate, "module"), 20),
                pad_right(get_s(gate, "status"), 8),
                get_s(gate, "reason")
            ));
            if let Some(JsonValue::Array(unready)) = gate.get("unready") {
                for item in unready.iter().take(8) {
                    out.push(format!(
                        "      · {} {} → {}",
                        get_s(item, "kind"),
                        get_s(item, "id"),
                        get_s(item, "status")
                    ));
                }
                if unready.len() > 8 {
                    out.push(format!(
                        "      · …（其余 {} 项见 --json）",
                        unready.len() - 8
                    ));
                }
            }
        }
    }
    out.push(String::new());

    out.push("[4] 三档看板（pending=条号未确认，located=条号已定位、数值未取到）".to_string());
    if let Some(board) = report.get("status_board").and_then(|v| v.as_object()) {
        let mut kinds: Vec<&String> = board.iter().map(|(k, _)| k).collect();
        kinds.sort();
        for kind in kinds {
            let buckets = report.get("status_board").unwrap().get(kind).unwrap();
            let mut listed: Vec<(String, Vec<String>)> = Vec::new();
            if let Some(b) = buckets.as_object() {
                let mut names: Vec<&String> = b.iter().map(|(k, _)| k).collect();
                names.sort();
                for name in names {
                    let ids: Vec<String> = b
                        .iter()
                        .find(|(k, _)| k == name)
                        .map(|(_, v)| {
                            v.as_array()
                                .map(|a| a.iter().map(py_str_value).collect())
                                .unwrap_or_default()
                        })
                        .unwrap_or_default();
                    if !ids.is_empty() {
                        listed.push((name.clone(), ids));
                    }
                }
            }
            if listed.is_empty() {
                continue;
            }
            let summary: Vec<String> = listed
                .iter()
                .map(|(name, ids)| format!("{} {} 项", name, ids.len()))
                .collect();
            out.push(format!("  {}：{}", kind, summary.join("，")));
            for (name, ids) in &listed {
                if name == "verified" {
                    continue;
                }
                let shown: Vec<&str> = ids.iter().take(15).map(|s| s.as_str()).collect();
                out.push(format!("      [{}] {}", name, shown.join(", ")));
                if ids.len() > 15 {
                    out.push(format!(
                        "             …（其余 {} 项见 --json）",
                        ids.len() - 15
                    ));
                }
            }
        }
    }
    out.push(String::new());

    out.push("[5] 各 kind 的目录与 id 字段（schema 见 src/sdc/kb/schema.py）".to_string());
    for kind in KINDS {
        let sp = crate::kb::spec(kind);
        out.push(format!(
            "  {} data/{}/*.json  id={}",
            pad_right(kind, 9),
            sp.dir,
            sp.id_field
        ));
    }
    out.push(String::new());

    out.extend(render_progress(report));
    out.push(String::new());
    out.extend(render_queue(report));
    out.join("\n")
}

fn render_progress(report: &JsonValue) -> Vec<String> {
    let mut out = vec!["[6] 推进看板：located→verified 进度与未启用原因（口径 K44）".to_string()];
    let progress = report
        .get("progress")
        .cloned()
        .unwrap_or(JsonValue::obj(vec![]));
    for kind in PROGRESS_KINDS {
        let row = progress
            .get(kind)
            .cloned()
            .unwrap_or(JsonValue::obj(vec![]));
        let total = get_i64(&row, "total");
        if total == 0 {
            continue;
        }
        let pct = row
            .get("percent_verified")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        out.push(format!(
            "  {} {} 条，verified {}（{}），located {}，pending {}",
            pad_right(kind, 9),
            pad_left(&total.to_string(), 3),
            get_i64(&row, "verified"),
            py_format("%.1f%%", &[&pct as &dyn PyFmt]),
            get_i64(&row, "located"),
            get_i64(&row, "pending")
        ));
    }
    let rules_obj = report
        .get("rules")
        .cloned()
        .unwrap_or(JsonValue::obj(vec![]));
    let rules = rules_obj
        .get("rules")
        .and_then(|v| v.as_array())
        .map(|a| a.to_vec())
        .unwrap_or_default();
    let counts = rules_obj
        .get("counts")
        .cloned()
        .unwrap_or(JsonValue::obj(vec![]));
    out.push(String::new());
    out.push(format!("  核查规则 {} 条：", rules.len()));
    for reason in REASON_ORDER {
        let n = get_i64(&counts, reason);
        if n != 0 {
            out.push(format!(
                "    {} {} 条 —— {}",
                pad_right(reason, 20),
                pad_left(&n.to_string(), 2),
                reason_label(reason)
            ));
        }
    }
    for row in &rules {
        if get_s(row, "reason") == "active" {
            continue;
        }
        let mut extra: Vec<String> = Vec::new();
        let unsup: Vec<String> = row
            .get("unsupported_slots")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().map(py_str_value).collect())
            .unwrap_or_default();
        if !unsup.is_empty() {
            extra.push(format!("解析未支持 {}", unsup.join(", ")));
        }
        let tnull: Vec<String> = row
            .get("threshold_null")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().map(py_str_value).collect())
            .unwrap_or_default();
        if !tnull.is_empty() {
            extra.push(format!("阈值 null：{}", tnull.join(", ")));
        }
        if get_s(row, "reason") == "matrix_silent" {
            extra.push(format!(
                "闸门表 {}/{} 不出结论",
                get_s(row, "check_type"),
                get_s(row, "effective_status")
            ));
        }
        out.push(format!(
            "    - {} [{}] 有效档位 {}｜{}",
            pad_right(get_s(row, "id"), 28),
            get_s(row, "check_type"),
            get_s(row, "effective_status"),
            if extra.is_empty() {
                "无".to_string()
            } else {
                extra.join("；")
            }
        ));
        let blockers: Vec<String> = row
            .get("blockers")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().map(py_str_value).collect())
            .unwrap_or_default();
        if !blockers.is_empty() {
            out.push(format!("      还差核对：{}", blockers.join(", ")));
        }
    }
    let cl = report
        .get("checklist")
        .cloned()
        .unwrap_or(JsonValue::obj(vec![]));
    out.push(String::new());
    out.push(format!(
        "  检查单条目 {} 条：挂自动初判 {}，其余 {} 条只能人工确认；条目阈值未核对 {}",
        get_i64(&cl, "total"),
        get_i64(&cl, "auto_judgeable"),
        get_i64(&cl, "manual_only"),
        get_i64(&cl, "threshold_null")
    ));
    out.push("  未启用的原因与 `sdc check` 报告里的「未启用规则」同一套判据（同一个闸门矩阵 + 同一批 schema 字段，不是第二套口径）。".to_string());
    out
}

fn render_queue(report: &JsonValue) -> Vec<String> {
    let queue = report
        .get("verify_queue")
        .and_then(|v| v.as_array())
        .map(|a| a.to_vec())
        .unwrap_or_default();
    let mut out = vec!["[7] 核对队列（工单顺序：核对完这一条能解锁什么）".to_string()];
    if queue.is_empty() {
        out.push("  队列为空：没有条目在等条款核对（通常意味着 verified 已到位）。".to_string());
        return out;
    }
    for (i, item) in queue.iter().take(15).enumerate() {
        let rules: Vec<String> = item
            .get("rules")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().map(py_str_value).collect())
            .unwrap_or_default();
        let entries: Vec<String> = item
            .get("entries")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().map(py_str_value).collect())
            .unwrap_or_default();
        out.push(format!(
            "  {}. {} status={} 解锁 {} 项（规则 {}／条目 {}）",
            pad_left(&(i + 1).to_string(), 2),
            pad_right(get_s(item, "clause_id"), 28),
            pad_right(get_s(item, "status"), 8),
            pad_left(&get_i64(item, "unlock_count").to_string(), 2),
            rules.len(),
            entries.len()
        ));
        let gist = get_s(item, "gist");
        if !gist.is_empty() {
            let chars: Vec<char> = gist.chars().collect();
            let shown: String = chars.iter().take(70).collect();
            out.push(format!(
                "      {}{}",
                shown,
                if chars.len() > 70 { "…" } else { "" }
            ));
        }
        if !rules.is_empty() {
            let shown: Vec<&str> = rules.iter().take(8).map(|s| s.as_str()).collect();
            out.push(format!("      规则：{}", shown.join(", ")));
        }
        if !entries.is_empty() {
            let shown: Vec<&str> = entries.iter().take(6).map(|s| s.as_str()).collect();
            out.push(format!(
                "      条目：{}{}",
                shown.join(", "),
                if entries.len() > 6 { " …" } else { "" }
            ));
        }
    }
    if queue.len() > 15 {
        out.push(format!(
            "      …（其余 {} 条见 --json：整份队列都在 verify_queue 里）",
            queue.len() - 15
        ));
    }
    let total_unlock: i64 = queue.iter().map(|it| get_i64(it, "unlock_count")).sum();
    out.push(format!(
        "  合计 {} 条条款在挡着 {} 项判定（按解锁数排序，先啃解锁多的）。",
        queue.len(),
        total_unlock
    ));
    out
}
