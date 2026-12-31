//! Rule engine: IR (slot evidence) + rule table -> three-level findings, gate
//! matrix and text rendering. Mirrors sdc.rules.gate / engine / render.

use crate::kb::KB;
use crate::parse::canonical_value;
use crate::util::*;
use organ_core::json::JsonValue;
use std::collections::{BTreeMap, BTreeSet};

pub const AMBIGUOUS_LEVEL: &str = "suspicious";
pub const EVIDENCE_TEXT_LIMIT: usize = 160;

fn rule_err(msg: impl Into<String>) -> SdcError {
    SdcError::input(msg)
}

pub fn status_rank(status: Option<&str>) -> i64 {
    match status.unwrap_or("pending") {
        "located" => 1,
        "verified" => 2,
        _ => 0,
    }
}

/// (effective status, basis detail lines "clause_id=status").
pub fn effective_status(kb: &KB, rule: &JsonValue) -> (String, Vec<String>) {
    let mut status = match rule.get("status").and_then(|v| v.as_str()) {
        Some(s) if !s.is_empty() => s.to_string(),
        _ => "pending".to_string(),
    };
    let mut details: Vec<String> = Vec::new();
    if let Some(JsonValue::Array(items)) = rule.get("basis") {
        for entry in items {
            if entry.as_object().is_none() {
                continue;
            }
            let clause_id = entry
                .get("clause_id")
                .map(|v| {
                    if v.as_str().is_some() {
                        v.as_str().unwrap().to_string()
                    } else {
                        py_str_value(v)
                    }
                })
                .unwrap_or_else(|| "None".to_string());
            let clause_status = match kb.get("clause", &clause_id) {
                Some(c) => c
                    .get("status")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
                None => None,
            };
            details.push(format!(
                "{}={}",
                clause_id,
                clause_status
                    .clone()
                    .unwrap_or_else(|| "missing".to_string())
            ));
            let cs = clause_status.as_deref();
            if status_rank(cs) < status_rank(Some(&status)) {
                status = match cs {
                    Some("pending") | Some("located") | Some("verified") => cs.unwrap().to_string(),
                    _ => "pending".to_string(),
                };
            }
        }
    }
    (status, details)
}

pub fn level_for(check_type: &str, outcome: &str, status: &str) -> Option<&'static str> {
    if outcome == "none" {
        return None;
    }
    let column = match check_type {
        "consistency" => "consistency",
        "presence" => "presence",
        "limit" | "construct" | "cross_param" => "limit",
        _ => return None,
    };
    if outcome == "ambiguous" {
        return Some(AMBIGUOUS_LEVEL);
    }
    match (column, status) {
        ("consistency", "verified") => Some("abnormal"),
        ("consistency", "located") => Some("abnormal"),
        ("consistency", "pending") => Some("suspicious"),
        ("presence", "verified") => Some("abnormal"),
        ("presence", "located") => Some("suspicious"),
        ("presence", "pending") => Some("suspicious"),
        ("limit", "verified") => Some("abnormal"),
        ("limit", "located") => Some("suspicious"),
        ("limit", "pending") => None,
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// units
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct Unit {
    pub para: Option<i64>,
    pub text: String,
    pub evidence: Vec<JsonValue>,
    pub dropped: Vec<JsonValue>,
    pub conflicts: Vec<String>,
}

impl Unit {
    pub fn values(&self, slot: &str) -> Vec<String> {
        let mut set: BTreeSet<String> = BTreeSet::new();
        for item in &self.evidence {
            if item.get("slot").and_then(|v| v.as_str()) == Some(slot) {
                if let Some(v) = item.get("value") {
                    set.insert(py_str_value(v));
                }
            }
        }
        set.into_iter().collect()
    }

    pub fn dropped_for(&self, slot: &str) -> Vec<&JsonValue> {
        self.dropped
            .iter()
            .filter(|item| item.get("slot").and_then(|v| v.as_str()) == Some(slot))
            .collect()
    }
}

pub fn build_units(ir: &JsonValue) -> (Unit, Vec<Unit>) {
    let evidence: Vec<JsonValue> = match ir.get("slot_evidence") {
        Some(JsonValue::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    let dropped: Vec<JsonValue> = match ir.get("dropped") {
        Some(JsonValue::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    let paragraphs: Vec<JsonValue> = match ir.get("paragraphs") {
        Some(JsonValue::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    let text = paragraphs
        .iter()
        .map(|p| {
            p.get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n");
    let mut conflicts: Vec<String> = match ir.get("conflicts") {
        Some(JsonValue::Array(items)) => items
            .iter()
            .map(|c| {
                c.get("slot")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string()
            })
            .collect(),
        _ => Vec::new(),
    };
    conflicts.sort();
    let document = Unit {
        para: None,
        text,
        evidence: evidence.clone(),
        dropped: dropped.clone(),
        conflicts,
    };

    let mut para_units: Vec<Unit> = Vec::new();
    for para in &paragraphs {
        let index = para.get("index").and_then(|v| v.as_i64()).unwrap_or(0);
        let p_text = para
            .get("text")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let ev: Vec<JsonValue> = evidence
            .iter()
            .filter(|e| e.get("para").and_then(|v| v.as_i64()) == Some(index))
            .cloned()
            .collect();
        let dr: Vec<JsonValue> = dropped
            .iter()
            .filter(|d| d.get("para").and_then(|v| v.as_i64()) == Some(index))
            .cloned()
            .collect();
        let mut seen: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for item in &ev {
            let slot = item
                .get("slot")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let value = item.get("value").map(py_str_value).unwrap_or_default();
            seen.entry(slot).or_default().insert(value);
        }
        let mut unit_conflicts: Vec<String> = seen
            .iter()
            .filter(|(_, vals)| vals.len() > 1)
            .map(|(slot, _)| slot.clone())
            .collect();
        unit_conflicts.sort();
        para_units.push(Unit {
            para: Some(index),
            text: p_text,
            evidence: ev,
            dropped: dr,
            conflicts: unit_conflicts,
        });
    }
    para_units.sort_by_key(|u| u.para);
    (document, para_units)
}

// ---------------------------------------------------------------------------
// conditions and assertions
// ---------------------------------------------------------------------------

pub fn condition_ok(condition: &JsonValue, unit: &Unit) -> Res<bool> {
    let pairs = match condition.as_object() {
        Some(p) if p.len() == 1 => p,
        _ => return Err(rule_err("未知条件算子")),
    };
    let (op, value) = &pairs[0];
    let kw_list = |v: &JsonValue| -> Vec<String> {
        match v.as_array() {
            Some(items) => items
                .iter()
                .map(|x| x.as_str().unwrap_or("").to_string())
                .collect(),
            None => Vec::new(),
        }
    };
    Ok(match op.as_str() {
        "keyword_any" => kw_list(value)
            .iter()
            .any(|kw| unit.text.contains(kw.as_str())),
        "keyword_all" => kw_list(value)
            .iter()
            .all(|kw| unit.text.contains(kw.as_str())),
        "slot_present" => {
            let slot = value.as_str().unwrap_or("");
            !unit.values(slot).is_empty()
        }
        "slot_absent" => {
            let slot = value.as_str().unwrap_or("");
            unit.values(slot).is_empty()
        }
        "slot_in" => {
            let slot = value.get("slot").and_then(|v| v.as_str()).unwrap_or("");
            let vals = unit.values(slot);
            match value.get("values").and_then(|v| v.as_array()) {
                Some(items) => items.iter().any(|v| {
                    v.as_str()
                        .map(|s| vals.iter().any(|x| x == s))
                        .unwrap_or(false)
                }),
                None => false,
            }
        }
        "all_of" => {
            let mut all = true;
            if let Some(items) = value.as_array() {
                for sub in items {
                    if !condition_ok(sub, unit)? {
                        all = false;
                        break;
                    }
                }
            }
            all
        }
        "any_of" => {
            let mut any = false;
            if let Some(items) = value.as_array() {
                for sub in items {
                    if condition_ok(sub, unit)? {
                        any = true;
                        break;
                    }
                }
            }
            any
        }
        "not" => !condition_ok(value, unit)?,
        other => return Err(rule_err(py_format("未知条件算子 %r", &[&other]))),
    })
}

fn str_list(v: Option<&JsonValue>) -> Vec<String> {
    match v {
        Some(JsonValue::Array(items)) => items.iter().map(py_str_value).collect(),
        _ => Vec::new(),
    }
}

/// Returns (outcome, detail).
pub fn judge_assert(assert_spec: &JsonValue, unit: &Unit, status: &str) -> Res<(String, String)> {
    let kind = assert_spec
        .get("kind")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    match kind {
        "presence" => {
            let slots = str_list(assert_spec.get("slots"));
            let keywords = str_list(assert_spec.get("keyword_any"));
            let absent: Vec<String> = slots
                .iter()
                .filter(|slot| unit.values(slot).is_empty())
                .cloned()
                .collect();
            if absent.is_empty() || keywords.iter().any(|kw| unit.text.contains(kw.as_str())) {
                return Ok(("none".into(), String::new()));
            }
            let mut ambiguous: Vec<String> = absent
                .iter()
                .filter(|slot| !unit.dropped_for(slot).is_empty())
                .cloned()
                .collect();
            ambiguous.sort();
            if !ambiguous.is_empty() {
                return Ok((
                    "ambiguous".into(),
                    py_format(
                        "文档写了 %s，但取值不合法/不在词表（见 IR dropped），需人工确认",
                        &[&ambiguous.join(", ").as_str()],
                    ),
                ));
            }
            let mut sorted_absent = absent.clone();
            sorted_absent.sort();
            Ok((
                "missing".into(),
                py_format("应有标注未写明：%s", &[&sorted_absent.join(", ").as_str()]),
            ))
        }
        "cross_param" => {
            let slots = str_list(assert_spec.get("require_any_slots"));
            let keywords = str_list(assert_spec.get("require_any_keywords"));
            if slots.iter().any(|slot| !unit.values(slot).is_empty())
                || keywords.iter().any(|kw| unit.text.contains(kw.as_str()))
            {
                return Ok(("none".into(), String::new()));
            }
            let mut wanted: Vec<String> = slots.clone();
            wanted.extend(keywords.iter().cloned());
            wanted.sort();
            Ok((
                "missing".into(),
                py_format("交叉参数未写明任一项：%s", &[&wanted.join(", ").as_str()]),
            ))
        }
        "consistency" => {
            let slot = assert_spec
                .get("slot")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if unit.conflicts.iter().any(|c| c == slot) {
                let values = unit.values(slot);
                return Ok((
                    "mismatch".into(),
                    py_format(
                        "同一参数前后取值不一致：%s = %s",
                        &[&slot, &values.join(", ").as_str()],
                    ),
                ));
            }
            Ok(("none".into(), String::new()))
        }
        "ordinal_min" => {
            let threshold = assert_spec.get("min").cloned().unwrap_or(JsonValue::Null);
            if threshold.is_null() {
                let slot = assert_spec
                    .get("slot")
                    .map(py_str_value)
                    .unwrap_or_default();
                return Ok((
                    "disabled".into(),
                    py_format("阈值（%s）未核对，status=%s，规则不启用", &[&slot, &status]),
                ));
            }
            let order = str_list(assert_spec.get("order"));
            let threshold_s = py_str_value(&threshold);
            if !order.iter().any(|o| o == &threshold_s) {
                let order_repr =
                    py_repr_list_str(&order.iter().map(|s| s.as_str()).collect::<Vec<_>>());
                return Err(rule_err(py_format(
                    "ordinal_min 的 min=%r 不在 order=%s 内",
                    &[&threshold, &order_repr.as_str()],
                )));
            }
            let slot = assert_spec
                .get("slot")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let values = unit.values(slot);
            let unknown: Vec<String> = values
                .iter()
                .filter(|v| !order.iter().any(|o| o == *v))
                .cloned()
                .collect();
            if !unknown.is_empty() {
                return Ok((
                    "ambiguous".into(),
                    py_format(
                        "取值 %s 不在已定义的等级序内，无法比较",
                        &[&unknown.join(", ").as_str()],
                    ),
                ));
            }
            if values.is_empty() {
                return Ok(("none".into(), String::new()));
            }
            let worst = values
                .iter()
                .map(|v| order.iter().position(|o| o == v).unwrap())
                .min()
                .unwrap();
            let threshold_idx = order.iter().position(|o| o == &threshold_s).unwrap();
            if worst < threshold_idx {
                let order_joined = order.join(" < ");
                return Ok((
                    "mismatch".into(),
                    py_format(
                        "取值 %s 低于要求的 %s（等级序：%s）",
                        &[
                            &values.join(", ").as_str(),
                            &threshold_s,
                            &order_joined.as_str(),
                        ],
                    ),
                ));
            }
            Ok(("none".into(), String::new()))
        }
        "numeric_min" | "numeric_max" => {
            let bound = assert_spec.get("bound").cloned().unwrap_or(JsonValue::Null);
            if bound.is_null() {
                let slot = assert_spec
                    .get("slot")
                    .map(py_str_value)
                    .unwrap_or_default();
                return Ok((
                    "disabled".into(),
                    py_format("限值（%s）未核对，status=%s，规则不启用", &[&slot, &status]),
                ));
            }
            let slot = assert_spec
                .get("slot")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let values = unit.values(slot);
            if values.is_empty() {
                return Ok(("none".into(), String::new()));
            }
            let mut numbers: Vec<(String, f64)> = Vec::new();
            for raw in &values {
                match canonical_value(slot, raw) {
                    Some(canon) => numbers.push((raw.clone(), canon)),
                    None => {
                        return Ok((
                            "ambiguous".into(),
                            py_format("取值 %r 不是可比较的数值", &[raw]),
                        ));
                    }
                }
            }
            let bound_f = match &bound {
                JsonValue::Int(i) => *i as f64,
                JsonValue::BigInt(s) => s.parse::<f64>().unwrap_or(f64::NAN),
                JsonValue::Float(f) => *f,
                JsonValue::Str(s) => s.parse::<f64>().unwrap_or(f64::NAN),
                _ => f64::NAN,
            };
            let breaches: Vec<String> = numbers
                .iter()
                .filter(|(_, canon)| {
                    if kind == "numeric_min" {
                        *canon < bound_f
                    } else {
                        *canon > bound_f
                    }
                })
                .map(|(raw, _)| raw.clone())
                .collect();
            if !breaches.is_empty() {
                let op = if kind == "numeric_min" { "<" } else { ">" };
                let unit_s = assert_spec
                    .get("unit")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                return Ok((
                    "mismatch".into(),
                    py_format(
                        "取值 %s %s 限值 %s（%s），未满足",
                        &[&breaches.join(", ").as_str(), &op, &bound, &unit_s],
                    ),
                ));
            }
            Ok(("none".into(), String::new()))
        }
        other => Err(rule_err(py_format("未知断言算子 %r", &[&other]))),
    }
}

fn truncate(text: &str) -> String {
    let collapsed = py_collapse_ws(text);
    if collapsed.chars().count() <= EVIDENCE_TEXT_LIMIT {
        collapsed
    } else {
        let mut s: String = collapsed.chars().take(EVIDENCE_TEXT_LIMIT).collect();
        s.push('…');
        s
    }
}

fn rule_gate_hit(rule: &JsonValue, document_unit: &Unit) -> bool {
    let keywords = str_list(rule.get("gate_keywords"));
    if keywords.is_empty() {
        return true;
    }
    keywords
        .iter()
        .any(|kw| document_unit.text.contains(kw.as_str()))
}

fn mandatory_of(kb: &KB, clause_ids: &[String]) -> Vec<String> {
    let mut set: BTreeSet<String> = BTreeSet::new();
    for cid in clause_ids {
        if let Some(rec) = kb.get("clause", cid) {
            if matches!(rec.get("mandatory"), Some(JsonValue::Bool(true))) {
                set.insert(cid.clone());
            }
        }
    }
    set.into_iter().collect()
}

pub fn run_rules(kb: &KB, ir: &JsonValue) -> Res<JsonValue> {
    let (document_unit, para_units) = build_units(ir);
    let mut findings: Vec<JsonValue> = Vec::new();
    let mut not_activated: Vec<JsonValue> = Vec::new();

    let mut rules: Vec<JsonValue> = match kb.records.get("rule") {
        Some(recs) => recs
            .iter()
            .filter(|r| r.as_object().is_some())
            .cloned()
            .collect(),
        None => Vec::new(),
    };
    rules.sort_by(|a, b| {
        let ka = a.get("id").map(py_str_value).unwrap_or_default();
        let kb_ = b.get("id").map(py_str_value).unwrap_or_default();
        ka.cmp(&kb_)
    });
    let rules_total = rules.len();

    for rule in &rules {
        let rule_id = rule.get("id").map(py_str_value).unwrap_or_default();
        if !rule_gate_hit(rule, &document_unit) {
            let kws = match rule.get("gate_keywords") {
                Some(v @ JsonValue::Array(_)) => v.clone(),
                _ => JsonValue::arr(vec![]),
            };
            not_activated.push(JsonValue::obj(vec![
                ("rule_id", JsonValue::str(rule_id)),
                (
                    "reason",
                    JsonValue::str(py_format(
                        "类目隔离：文档未出现规则关键词 %s",
                        &[&kws.py_repr()],
                    )),
                ),
            ]));
            continue;
        }
        let when = rule.get("when");
        let assert_spec = match rule.get("assert") {
            Some(v @ JsonValue::Object(_)) => v.clone(),
            _ => JsonValue::obj(vec![]),
        };
        if assert_spec.get("kind").is_none() {
            return Err(rule_err(py_format(
                "规则 %s 的 assert 缺 kind",
                &[&rule_id],
            )));
        }
        let scope = rule
            .get("scope")
            .and_then(|v| v.as_str())
            .unwrap_or("document");
        let (status, basis_detail) = effective_status(kb, rule);

        let units: &[Unit] = if scope == "paragraph" {
            &para_units
        } else {
            std::slice::from_ref(&document_unit)
        };
        let mut hits: Vec<JsonValue> = Vec::new();
        let mut disabled: Option<String> = None;
        for unit in units {
            if let Some(w) = when {
                if !w.is_null() && !condition_ok(w, unit)? {
                    continue;
                }
            }
            let (outcome, detail) = judge_assert(&assert_spec, unit, &status)?;
            if outcome == "none" {
                continue;
            }
            if outcome == "disabled" {
                disabled = Some(detail);
                continue;
            }
            let check_type = rule
                .get("check_type")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let level = match level_for(check_type, &outcome, &status) {
                Some(l) => l,
                None => {
                    not_activated.push(JsonValue::obj(vec![
                        ("rule_id", JsonValue::str(rule_id.clone())),
                        (
                            "reason",
                            JsonValue::str(py_format(
                                "闸门表规定 %s/%s 不出结论",
                                &[
                                    &rule
                                        .get("check_type")
                                        .map(py_str_value)
                                        .unwrap_or_default()
                                        .as_str(),
                                    &status,
                                ],
                            )),
                        ),
                    ]));
                    continue;
                }
            };
            let mut values: BTreeSet<String> = BTreeSet::new();
            for item in &unit.evidence {
                if let Some(v) = item.get("value") {
                    values.insert(py_str_value(v));
                }
            }
            hits.push(JsonValue::obj(vec![
                ("level", JsonValue::str(level)),
                ("outcome", JsonValue::str(outcome)),
                ("detail", JsonValue::str(detail)),
                (
                    "para",
                    match unit.para {
                        Some(p) => JsonValue::int(p),
                        None => JsonValue::Null,
                    },
                ),
                ("text", JsonValue::str(truncate(&unit.text))),
                (
                    "values",
                    JsonValue::arr(values.into_iter().map(JsonValue::str).collect()),
                ),
            ]));
        }
        if let Some(d) = &disabled {
            if hits.is_empty() {
                not_activated.push(JsonValue::obj(vec![
                    ("rule_id", JsonValue::str(rule_id)),
                    ("reason", JsonValue::str(d.clone())),
                ]));
                continue;
            }
        }
        if hits.is_empty() {
            continue;
        }
        let mut clause_ids: BTreeSet<String> = BTreeSet::new();
        if let Some(JsonValue::Array(basis)) = rule.get("basis") {
            for b in basis {
                if b.as_object().is_some() {
                    if let Some(cid) = b.get("clause_id") {
                        clause_ids.insert(py_str_value(cid));
                    }
                }
            }
        }
        let clause_ids: Vec<String> = clause_ids.into_iter().collect();
        let mut paras_set: BTreeSet<i64> = BTreeSet::new();
        for hit in &hits {
            if let Some(JsonValue::Int(p)) = hit.get("para") {
                paras_set.insert(*p);
            }
        }
        let paras: Vec<i64> = paras_set.into_iter().collect();
        let levels: BTreeSet<String> = hits
            .iter()
            .map(|h| {
                h.get("level")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string()
            })
            .collect();
        let level = if levels.contains("abnormal") {
            "abnormal"
        } else {
            "suspicious"
        };
        let mut detail_set: BTreeSet<String> = BTreeSet::new();
        let mut evidence: Vec<JsonValue> = Vec::new();
        for hit in &hits {
            detail_set.insert(
                hit.get("detail")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
            );
            evidence.push(JsonValue::obj(vec![
                ("para", hit.get("para").cloned().unwrap_or(JsonValue::Null)),
                (
                    "text",
                    hit.get("text").cloned().unwrap_or(JsonValue::str("")),
                ),
            ]));
        }
        let detail: Vec<String> = detail_set.into_iter().collect();
        let also_expect = str_list(rule.get("also_expect"));
        let mut also_sorted: Vec<String> = also_expect.clone();
        also_sorted.sort();
        also_sorted.dedup();
        let mandatory = mandatory_of(kb, &clause_ids);
        findings.push(JsonValue::obj(vec![
            ("rule_id", JsonValue::str(rule_id)),
            (
                "name",
                rule.get("name").cloned().unwrap_or(JsonValue::str("")),
            ),
            (
                "check_type",
                rule.get("check_type")
                    .cloned()
                    .unwrap_or(JsonValue::str("")),
            ),
            (
                "outcome",
                hits[0]
                    .get("outcome")
                    .cloned()
                    .unwrap_or(JsonValue::str("")),
            ),
            ("level", JsonValue::str(level)),
            ("status", JsonValue::str(status.clone())),
            (
                "basis",
                JsonValue::arr(basis_detail.into_iter().map(JsonValue::str).collect()),
            ),
            (
                "clause_ids",
                JsonValue::arr(
                    clause_ids
                        .iter()
                        .map(|s| JsonValue::str(s.clone()))
                        .collect(),
                ),
            ),
            (
                "mandatory",
                JsonValue::arr(mandatory.into_iter().map(JsonValue::str).collect()),
            ),
            ("detail", JsonValue::str(detail.join("；"))),
            (
                "paras",
                JsonValue::arr(paras.into_iter().map(JsonValue::int).collect()),
            ),
            ("evidence", JsonValue::arr(evidence)),
            (
                "suggestion",
                rule.get("suggestion")
                    .cloned()
                    .unwrap_or(JsonValue::str("")),
            ),
            (
                "also_expect",
                JsonValue::arr(also_sorted.into_iter().map(JsonValue::str).collect()),
            ),
        ]));
    }

    findings.sort_by(|a, b| {
        let ka = (
            a.get("level").and_then(|v| v.as_str()) != Some("abnormal"),
            a.get("rule_id").map(py_str_value).unwrap_or_default(),
            a.get("paras")
                .and_then(|v| v.as_array())
                .map(|arr| arr.iter().filter_map(|x| x.as_i64()).collect::<Vec<i64>>())
                .unwrap_or_default(),
        );
        let kb_ = (
            b.get("level").and_then(|v| v.as_str()) != Some("abnormal"),
            b.get("rule_id").map(py_str_value).unwrap_or_default(),
            b.get("paras")
                .and_then(|v| v.as_array())
                .map(|arr| arr.iter().filter_map(|x| x.as_i64()).collect::<Vec<i64>>())
                .unwrap_or_default(),
        );
        ka.cmp(&kb_)
    });

    let abnormal = findings
        .iter()
        .filter(|f| f.get("level").and_then(|v| v.as_str()) == Some("abnormal"))
        .count();
    let suspicious = findings
        .iter()
        .filter(|f| f.get("level").and_then(|v| v.as_str()) == Some("suspicious"))
        .count();
    let conclusion = if abnormal > 0 {
        "abnormal"
    } else if suspicious > 0 {
        "suspicious"
    } else {
        "pass"
    };
    let mut mandatory_set: BTreeSet<String> = BTreeSet::new();
    for f in &findings {
        if let Some(JsonValue::Array(items)) = f.get("mandatory") {
            for it in items {
                if let Some(s) = it.as_str() {
                    mandatory_set.insert(s.to_string());
                }
            }
        }
    }
    Ok(JsonValue::obj(vec![
        (
            "doc",
            ir.get("doc").cloned().unwrap_or(JsonValue::obj(vec![])),
        ),
        ("rules_total", JsonValue::int(rules_total as i64)),
        ("findings", JsonValue::arr(findings)),
        ("not_activated", JsonValue::arr(not_activated)),
        (
            "mandatory_clause_ids",
            JsonValue::arr(mandatory_set.into_iter().map(JsonValue::str).collect()),
        ),
        (
            "counts",
            JsonValue::obj(vec![
                ("abnormal", JsonValue::int(abnormal as i64)),
                ("suspicious", JsonValue::int(suspicious as i64)),
            ]),
        ),
        ("conclusion", JsonValue::str(conclusion)),
        (
            "meta",
            JsonValue::obj(vec![
                ("engine_version", JsonValue::str(crate::VERSION)),
                ("data_fingerprint", JsonValue::str(kb.fingerprint())),
            ]),
        ),
        ("disclaimer", JsonValue::str(crate::DISCLAIMER)),
    ]))
}

pub fn findings_tokens(report: &JsonValue) -> Vec<String> {
    let mut set: BTreeSet<String> = BTreeSet::new();
    if let Some(JsonValue::Array(findings)) = report.get("findings") {
        for f in findings {
            if let Some(rid) = f.get("rule_id") {
                set.insert(py_str_value(rid));
            }
            if let Some(JsonValue::Array(items)) = f.get("also_expect") {
                for it in items {
                    set.insert(py_str_value(it));
                }
            }
        }
    }
    set.into_iter().collect()
}

pub fn render_report(report: &JsonValue) -> String {
    let rule = "=".repeat(72);
    let mut out: Vec<String> = vec![
        rule.clone(),
        "sdc check（设计说明文本核查）".to_string(),
        rule,
    ];
    let doc = report.get("doc").cloned().unwrap_or(JsonValue::obj(vec![]));
    let get_str = |v: &JsonValue, key: &str| {
        v.get(key)
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string()
    };
    let sha = get_str(&doc, "sha256");
    let sha12: String = sha.chars().take(12).collect();
    let pc = doc
        .get("paragraph_count")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    out.push(format!(
        "文档：{}（{}，{} 段，sha256={}）",
        get_str(&doc, "name"),
        get_str(&doc, "format"),
        pc,
        sha12
    ));
    let meta = report
        .get("meta")
        .cloned()
        .unwrap_or(JsonValue::obj(vec![]));
    let fp: String = get_str(&meta, "data_fingerprint")
        .chars()
        .take(12)
        .collect();
    out.push(format!(
        "规则库：{} 条；data_fingerprint：{}",
        report
            .get("rules_total")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        fp
    ));
    let counts = report
        .get("counts")
        .cloned()
        .unwrap_or(JsonValue::obj(vec![]));
    out.push(format!(
        "文档级结论：{}（异常 {} / 可疑 {}）",
        report
            .get("conclusion")
            .and_then(|v| v.as_str())
            .unwrap_or(""),
        counts.get("abnormal").and_then(|v| v.as_i64()).unwrap_or(0),
        counts
            .get("suspicious")
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
    ));
    out.push(String::new());

    let findings = report
        .get("findings")
        .and_then(|v| v.as_array())
        .unwrap_or(&[]);
    if findings.is_empty() {
        out.push(
            "未发现非 pass 项。注意：这不等于合规——依据未核对的规则未启用，见下表。".to_string(),
        );
    }
    for f in findings {
        let level = f.get("level").and_then(|v| v.as_str()).unwrap_or("");
        let mark = match level {
            "abnormal" => "异常",
            "suspicious" => "可疑",
            other => other,
        };
        out.push(format!(
            "[{}] {} {}",
            mark,
            f.get("rule_id").and_then(|v| v.as_str()).unwrap_or(""),
            f.get("name").and_then(|v| v.as_str()).unwrap_or("")
        ));
        let basis: Vec<String> = f
            .get("basis")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().map(py_str_value).collect())
            .unwrap_or_default();
        let basis_s = if basis.is_empty() {
            "无依据登记".to_string()
        } else {
            basis.join(", ")
        };
        out.push(format!(
            "    判定：{}（依据档位 {}，{}）",
            f.get("outcome").and_then(|v| v.as_str()).unwrap_or(""),
            f.get("status").and_then(|v| v.as_str()).unwrap_or(""),
            basis_s
        ));
        let detail = f.get("detail").and_then(|v| v.as_str()).unwrap_or("");
        if !detail.is_empty() {
            out.push(format!("    事实：{}", detail));
        }
        let clause_ids: Vec<String> = f
            .get("clause_ids")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().map(py_str_value).collect())
            .unwrap_or_default();
        if !clause_ids.is_empty() {
            out.push(format!("    条款：{}", clause_ids.join(", ")));
        }
        if let Some(JsonValue::Array(evidence)) = f.get("evidence") {
            for item in evidence {
                let para = item.get("para").cloned().unwrap_or(JsonValue::Null);
                let where_s = match para {
                    JsonValue::Int(i) => format!("第 {} 段", i),
                    _ => "全文".to_string(),
                };
                out.push(format!(
                    "    原文（{}）：{}",
                    where_s,
                    item.get("text").and_then(|v| v.as_str()).unwrap_or("")
                ));
            }
        }
        let also: Vec<String> = f
            .get("also_expect")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().map(py_str_value).collect())
            .unwrap_or_default();
        if !also.is_empty() {
            out.push(format!("    连带：{}", also.join("；")));
        }
        let suggestion = f.get("suggestion").and_then(|v| v.as_str()).unwrap_or("");
        if !suggestion.is_empty() {
            out.push(format!("    建议：{}", suggestion));
        }
        out.push(String::new());
    }

    let mandatory: Vec<String> = report
        .get("mandatory_clause_ids")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().map(py_str_value).collect())
        .unwrap_or_default();
    if !mandatory.is_empty() {
        out.push(
            "命中强制性条文（50017 的 7 条清单见 06 D14；GB 55006-2021 全文强制）：".to_string(),
        );
        for cid in &mandatory {
            out.push(format!("  ！ {} —— 请同步核对强条要求与检验记录", cid));
        }
        out.push(String::new());
    }

    let inactive = report
        .get("not_activated")
        .and_then(|v| v.as_array())
        .unwrap_or(&[]);
    if !inactive.is_empty() {
        out.push("未启用的规则（类目未命中 / 阈值未核对 / 闸门表不出结论）：".to_string());
        for item in inactive {
            out.push(format!(
                "  - {}：{}",
                item.get("rule_id").and_then(|v| v.as_str()).unwrap_or(""),
                item.get("reason").and_then(|v| v.as_str()).unwrap_or("")
            ));
        }
        out.push(String::new());
    }
    out.push(format!(
        "免责声明：{}",
        report
            .get("disclaimer")
            .and_then(|v| v.as_str())
            .unwrap_or("")
    ));
    out.join("\n")
}
