//! GB 55006-2021 conformance checklist engine (mirrors sdc.checklist).

use crate::kb::KB;
use crate::rules::{build_units, condition_ok, effective_status, judge_assert, level_for, Unit};
use crate::util::*;
use organ_core::json::JsonValue;
use std::collections::BTreeMap;

pub const STANDARD: &str = "GB 55006-2021";
pub const ANSWER_OPTIONS: &[&str] = &["符合", "不符合", "不适用", "待确认"];

const CHAPTERS: &[(&str, &str)] = &[
    ("1", "1 总则"),
    ("2", "2 基本规定"),
    ("3", "3 材料"),
    ("4", "4 构件及连接设计"),
    ("5", "5 结构设计"),
    ("6", "6 抗震与防护"),
    ("7", "7 施工及验收"),
    ("8", "8 维护与拆除"),
];

pub fn verdict_label(key: &str) -> &'static str {
    match key {
        "auto_pass" => "自动初判：未见缺失",
        "auto_flag" => "自动初判：可疑",
        "need_human" => "待人工确认",
        "not_activated" => "文档未涉及该主题",
        "human_pass" => "人工答复：符合",
        "human_fail" => "人工答复：不符合",
        "not_applicable" => "人工答复：不适用",
        _ => "",
    }
}

fn answer_to_verdict(key: &str) -> Option<&'static str> {
    match key {
        "符合" => Some("human_pass"),
        "不符合" => Some("human_fail"),
        "不适用" => Some("not_applicable"),
        "待确认" => Some("need_human"),
        _ => None,
    }
}

fn chapter_key(chapter: &str) -> String {
    let head = py_strip(chapter);
    for (num, token) in CHAPTERS {
        let prefix = token.split(' ').next().unwrap_or("");
        if head.starts_with(prefix)
            && head.chars().next().map(|c| c.to_string())
                == token.chars().next().map(|c| c.to_string())
        {
            return num.to_string();
        }
    }
    let digits: String = head
        .chars()
        .take_while(|c| c.is_ascii_digit() || c.is_numeric())
        .collect();
    if digits.is_empty() {
        "?".to_string()
    } else {
        digits
    }
}

fn linked_slot_state(entry: &JsonValue, ir: Option<&JsonValue>) -> Vec<String> {
    let ir = match ir {
        Some(v) => v,
        None => return Vec::new(),
    };
    let slots = match ir.get("slots") {
        Some(JsonValue::Object(pairs)) => pairs.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>(),
        _ => Vec::new(),
    };
    let mut names: Vec<String> = match entry.get("linked_slots") {
        Some(JsonValue::Array(items)) => items
            .iter()
            .map(|x| x.as_str().unwrap_or("").to_string())
            .collect(),
        _ => Vec::new(),
    };
    names.retain(|n| !slots.contains(n));
    names.sort();
    names
}

fn need_human(reason: &str) -> JsonValue {
    JsonValue::obj(vec![
        ("verdict", JsonValue::str("need_human")),
        ("level", JsonValue::str("")),
        ("reason", JsonValue::str(reason)),
    ])
}

fn auto_verdict(kb: &KB, entry: &JsonValue, unit: Option<&Unit>) -> Res<JsonValue> {
    let check = entry.get("check");
    let check = match (unit, check) {
        (Some(_), Some(c)) if c.as_object().is_some() && c.contains_key("assert") => c,
        _ => return Ok(need_human("无文档 IR 或本条目未定义可自动判定的检查项")),
    };
    let unit = unit.unwrap();
    let clause_id = entry
        .get("clause_id")
        .cloned()
        .unwrap_or(JsonValue::str(""));
    let basis = if clause_id.truthy() {
        vec![JsonValue::obj(vec![
            ("clause_id", clause_id),
            ("gist", JsonValue::str("")),
        ])]
    } else {
        vec![]
    };
    let pseudo = JsonValue::obj(vec![
        (
            "status",
            entry
                .get("status")
                .cloned()
                .unwrap_or(JsonValue::str("pending")),
        ),
        ("basis", JsonValue::arr(basis)),
    ]);
    let (status, _detail) = effective_status(kb, &pseudo);
    if let Some(when) = check.get("when") {
        if !when.is_null() && !condition_ok(when, unit)? {
            return Ok(JsonValue::obj(vec![
                ("verdict", JsonValue::str("not_activated")),
                ("level", JsonValue::str("")),
                (
                    "reason",
                    JsonValue::str("文档未出现本条目关注的用词（类目隔离）"),
                ),
            ]));
        }
    }
    let assert_spec = check
        .get("assert")
        .cloned()
        .unwrap_or(JsonValue::obj(vec![]));
    let (outcome, _detail) = judge_assert(&assert_spec, unit, &status)?;
    if outcome == "none" {
        return Ok(JsonValue::obj(vec![
            ("verdict", JsonValue::str("auto_pass")),
            ("level", JsonValue::str("")),
            ("reason", JsonValue::str("文档层面未见缺失")),
        ]));
    }
    if outcome == "disabled" {
        return Ok(need_human("条目阈值未核对（一律写 null），不做数值判定"));
    }
    let check_type = entry
        .get("check_type")
        .and_then(|v| v.as_str())
        .unwrap_or("presence");
    let level = level_for(check_type, &outcome, &status);
    match level {
        None => Ok(need_human(&format!(
            "闸门表规定 {}/{} 不出结论",
            check_type, status
        ))),
        Some(l) => Ok(JsonValue::obj(vec![
            ("verdict", JsonValue::str("auto_flag")),
            ("level", JsonValue::str(l)),
            ("reason", JsonValue::str(format!("判定结果：{}", outcome))),
        ])),
    }
}

pub fn build_report(
    kb: &KB,
    ir: Option<&JsonValue>,
    answers: Option<&BTreeMap<String, JsonValue>>,
) -> Res<JsonValue> {
    let mut entries: Vec<JsonValue> = kb
        .records
        .get("checklist")
        .map(|v| {
            v.iter()
                .filter(|r| r.as_object().is_some())
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    entries.sort_by(|a, b| {
        a.get("id")
            .map(py_str_value)
            .unwrap_or_default()
            .cmp(&b.get("id").map(py_str_value).unwrap_or_default())
    });
    let unit = ir.map(|ir| build_units(ir).0);
    let empty_answers: BTreeMap<String, JsonValue> = BTreeMap::new();
    let answers = answers.unwrap_or(&empty_answers);

    let mut rows: Vec<JsonValue> = Vec::new();
    let mut by_verdict: BTreeMap<String, i64> = BTreeMap::new();
    for entry in &entries {
        let entry_id = entry.get("id").map(py_str_value).unwrap_or_default();
        let clause = kb.get(
            "clause",
            entry
                .get("clause_id")
                .and_then(|v| v.as_str())
                .unwrap_or(""),
        );
        let auto = auto_verdict(kb, entry, unit.as_ref())?;
        let auto_verdict_str = auto
            .get("verdict")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let answer_val = answers.get(&entry_id);
        let answer_str: Option<String> = match answer_val {
            Some(JsonValue::Str(s)) => Some(s.clone()),
            _ => None,
        };
        let verdict = answer_str
            .as_deref()
            .and_then(answer_to_verdict)
            .unwrap_or(auto_verdict_str.as_str())
            .to_string();
        let chapter_raw = entry.get("chapter").cloned().unwrap_or(JsonValue::str(""));
        let chapter_text_s = if chapter_raw.truthy() {
            py_str_value(&chapter_raw)
        } else {
            String::new()
        };
        let chapter = chapter_key(&chapter_text_s);
        let mandatory = matches!(entry.get("mandatory"), Some(JsonValue::Bool(true)))
            || matches!(
                clause.and_then(|c| c.get("mandatory")),
                Some(JsonValue::Bool(true))
            );
        let mut linked_slots: Vec<String> = match entry.get("linked_slots") {
            Some(JsonValue::Array(items)) => items
                .iter()
                .map(|x| x.as_str().unwrap_or("").to_string())
                .collect(),
            _ => Vec::new(),
        };
        linked_slots.sort();
        let missing_slots = linked_slot_state(entry, ir);
        let label = {
            let base = verdict_label(&auto_verdict_str);
            let is_human = answer_str
                .as_deref()
                .map(|a| answer_to_verdict(a).is_some() && a != "待确认")
                .unwrap_or(false);
            if is_human {
                format!(
                    "{}（人工答复：{}）",
                    base,
                    answer_str.clone().unwrap_or_default()
                )
            } else if base.is_empty() {
                auto_verdict_str.clone()
            } else {
                base.to_string()
            }
        };
        let human_answer: JsonValue = match answer_val {
            Some(JsonValue::Str(s)) => JsonValue::str(s.clone()),
            Some(v) if v.truthy() => v.clone(),
            _ => JsonValue::str(""),
        };
        let source = entry
            .get("verified_by")
            .and_then(|v| v.get("channel"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let source_url = entry
            .get("verified_by")
            .and_then(|v| v.get("url"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        *by_verdict.entry(verdict.clone()).or_insert(0) += 1;
        rows.push(JsonValue::obj(vec![
            ("id", JsonValue::str(entry_id)),
            ("chapter", JsonValue::str(chapter)),
            ("chapter_text", chapter_raw),
            (
                "title",
                entry.get("title").cloned().unwrap_or(JsonValue::str("")),
            ),
            (
                "gist",
                entry.get("gist").cloned().unwrap_or(JsonValue::str("")),
            ),
            (
                "requirement_type",
                entry
                    .get("requirement_type")
                    .cloned()
                    .unwrap_or(JsonValue::str("")),
            ),
            ("mandatory", JsonValue::Bool(mandatory)),
            (
                "status",
                entry
                    .get("status")
                    .cloned()
                    .unwrap_or(JsonValue::str("pending")),
            ),
            (
                "check_hint",
                entry
                    .get("check_hint")
                    .cloned()
                    .unwrap_or(JsonValue::str("")),
            ),
            (
                "supersedes",
                entry
                    .get("supersedes")
                    .cloned()
                    .unwrap_or(JsonValue::str("")),
            ),
            (
                "linked_slots",
                JsonValue::arr(linked_slots.into_iter().map(JsonValue::str).collect()),
            ),
            (
                "missing_slots",
                JsonValue::arr(missing_slots.into_iter().map(JsonValue::str).collect()),
            ),
            ("verdict", JsonValue::str(verdict)),
            ("verdict_label", JsonValue::str(label)),
            ("auto", auto),
            ("human_answer", human_answer),
            ("source", JsonValue::str(source)),
            ("source_url", JsonValue::str(source_url)),
        ]));
    }

    let mut covered: Vec<String> = rows
        .iter()
        .filter_map(|r| {
            r.get("chapter")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
        })
        .collect();
    covered.sort();
    covered.dedup();
    covered.sort_by(|a, b| {
        let ka = (a == "?", a.clone());
        let kb_ = (b == "?", b.clone());
        ka.cmp(&kb_)
    });
    let mut missing: Vec<&str> = CHAPTERS
        .iter()
        .filter(|(k, _)| !covered.iter().any(|c| c == k))
        .map(|(_, label)| *label)
        .collect();
    missing.sort();

    let mandatory_total = rows
        .iter()
        .filter(|r| matches!(r.get("mandatory"), Some(JsonValue::Bool(true))))
        .count();
    let status_count = |name: &str| {
        rows.iter()
            .filter(|r| r.get("status").and_then(|v| v.as_str()) == Some(name))
            .count()
    };
    let verified_total = status_count("verified") as i64;
    let located_total = status_count("located") as i64;
    let pending_total = status_count("pending") as i64;

    Ok(JsonValue::obj(vec![
        ("standard", JsonValue::str(STANDARD)),
        ("ir_used", JsonValue::Bool(ir.is_some())),
        ("entries", JsonValue::arr(rows)),
        (
            "summary",
            JsonValue::obj(vec![
                ("total", JsonValue::int(entries.len() as i64)),
                (
                    "by_verdict",
                    JsonValue::obj_owned(
                        by_verdict
                            .into_iter()
                            .map(|(k, v)| (k, JsonValue::int(v)))
                            .collect(),
                    ),
                ),
                (
                    "chapters_covered",
                    JsonValue::arr(covered.into_iter().map(JsonValue::str).collect()),
                ),
                (
                    "chapters_missing",
                    JsonValue::arr(missing.into_iter().map(JsonValue::str).collect()),
                ),
                ("mandatory_total", JsonValue::int(mandatory_total as i64)),
                ("verified_total", JsonValue::int(verified_total)),
                ("located_total", JsonValue::int(located_total)),
                ("pending_total", JsonValue::int(pending_total)),
            ]),
        ),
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

pub fn render_text(report: &JsonValue) -> String {
    let summary = report
        .get("summary")
        .cloned()
        .unwrap_or(JsonValue::obj(vec![]));
    let rule = "=".repeat(72);
    let mut out: Vec<String> = vec![
        rule.clone(),
        "sdc checklist（GB 55006-2021 符合性检查单）".to_string(),
        rule,
    ];
    let covered = summary
        .get("chapters_covered")
        .and_then(|v| v.as_array())
        .map(|a| a.len())
        .unwrap_or(0);
    out.push(format!(
        "条目 {} 条，覆盖 {} 章；依据档位 verified {} / located {} / pending {}",
        summary.get("total").and_then(|v| v.as_i64()).unwrap_or(0),
        covered,
        summary
            .get("verified_total")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        summary
            .get("located_total")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        summary
            .get("pending_total")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
    ));
    out.push(format!(
        "全文强制规范：本清单 {} 条**都是**强制性条文（前言「全部条文必须严格执行」，50017 的 7 条强条清单不适用于本标准）",
        summary.get("mandatory_total").and_then(|v| v.as_i64()).unwrap_or(0)
    ));
    let ir_used = matches!(report.get("ir_used"), Some(JsonValue::Bool(true)));
    out.push(format!(
        "文档 IR：{}",
        if ir_used {
            "已接入，可自动初判的条目见下"
        } else {
            "未接入 —— 全部条目只能标为待人工确认"
        }
    ));
    let by_verdict = summary
        .get("by_verdict")
        .and_then(|v| v.as_object())
        .map(|p| p.to_vec())
        .unwrap_or_default();
    let dist: Vec<String> = by_verdict
        .iter()
        .map(|(k, v)| {
            let label = {
                let l = verdict_label(k);
                if l.is_empty() {
                    k.clone()
                } else {
                    l.to_string()
                }
            };
            format!("{}={}", label, v.as_i64().unwrap_or(0))
        })
        .collect();
    out.push(format!("判定分布：{}", dist.join(", ")));
    let chapters_missing: Vec<String> = summary
        .get("chapters_missing")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().map(py_str_value).collect())
        .unwrap_or_default();
    if !chapters_missing.is_empty() {
        out.push(format!(
            "尚未覆盖的章（T4 要求全 8 章要点化，缺口必须显式）：{}",
            chapters_missing.join(", ")
        ));
    }
    out.push(String::new());

    let entries = report
        .get("entries")
        .and_then(|v| v.as_array())
        .map(|a| a.to_vec())
        .unwrap_or_default();
    let flagged: Vec<&JsonValue> = entries
        .iter()
        .filter(|r| r.get("verdict").and_then(|v| v.as_str()) == Some("auto_flag"))
        .collect();
    if !flagged.is_empty() {
        out.push("[1] 自动初判为可疑的条目（依据只到 located，不判不符合）".to_string());
        for row in flagged {
            out.push(format!(
                "  ？ {} {}",
                py_str_value(row.get("id").unwrap_or(&JsonValue::Null)),
                py_str_value(row.get("title").unwrap_or(&JsonValue::Null))
            ));
            let missing_slots: Vec<String> = row
                .get("missing_slots")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().map(py_str_value).collect())
                .unwrap_or_default();
            let reason = row
                .get("auto")
                .and_then(|a| a.get("reason"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            out.push(format!(
                "      {}；文档中未找到的相关槽位：{}",
                reason,
                if missing_slots.is_empty() {
                    "-".to_string()
                } else {
                    missing_slots.join(", ")
                }
            ));
            let hint = row.get("check_hint").and_then(|v| v.as_str()).unwrap_or("");
            if !hint.is_empty() {
                out.push(format!("      核对：{}", hint));
            }
        }
        out.push(String::new());
    }

    out.push("[2] 分章清单（判定｜条目｜标题）".to_string());
    let mut current: Option<String> = None;
    for row in &entries {
        let chapter = row
            .get("chapter")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if current.as_deref() != Some(chapter.as_str()) {
            current = Some(chapter.clone());
            let ct_raw = row
                .get("chapter_text")
                .cloned()
                .unwrap_or(JsonValue::str(""));
            let ct = if ct_raw.truthy() {
                py_str_value(&ct_raw)
            } else {
                format!("第 {} 章", chapter)
            };
            out.push(String::new());
            out.push(format!("— {} —", ct));
        }
        let verdict = row.get("verdict").and_then(|v| v.as_str()).unwrap_or("");
        let mark = match verdict {
            "auto_pass" => "初判无缺失",
            "auto_flag" => "可疑",
            "need_human" => "待确认",
            "not_applicable" => "不适用(人工)",
            "not_activated" => "未涉及",
            "human_pass" => "符合(人工)",
            "human_fail" => "不符合(人工)",
            other => other,
        };
        let source = row.get("source").and_then(|v| v.as_str()).unwrap_or("");
        out.push(format!(
            "  [{:<10}] {:<22} {}（{}｜出处：{}）",
            mark,
            py_str_value(row.get("id").unwrap_or(&JsonValue::Null)),
            py_str_value(row.get("title").unwrap_or(&JsonValue::Null)),
            py_str_value(row.get("requirement_type").unwrap_or(&JsonValue::Null)),
            if source.is_empty() {
                "渠道未登记"
            } else {
                source
            }
        ));
        let human = row
            .get("human_answer")
            .cloned()
            .unwrap_or(JsonValue::str(""));
        if human.truthy() {
            let auto_v = row
                .get("auto")
                .and_then(|a| a.get("verdict"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            out.push(format!(
                "        人工答复：{}（自动初判：{}）",
                py_str_value(&human),
                verdict_label(auto_v)
            ));
        }
    }
    out.push(String::new());

    out.push("[3] 说明".to_string());
    out.push(
        "  · 自动初判受依据档位约束：依据只是 located 的条目不会判「不符合」（口径 K5）。"
            .to_string(),
    );
    out.push("  · 未挂自动判据的条目一律「待确认」，本工具不替人打勾。".to_string());
    out.push(
        "  · 人工答复用 --answers 提供（{\"条目 id\": \"符合|不符合|不适用|待确认\"}），"
            .to_string(),
    );
    out.push("    答复与自动初判分列留痕。".to_string());
    out.push("  · 逐条出处只写渠道名：渠道 URL 属取证台账（data/README.md、.tmp_verify/），不写进交付物（口径 K40/K42）。".to_string());
    out.push(
        "  · docx 导出：`sdc checklist --out 检查单.docx`（与本文同源，含免责声明）。".to_string(),
    );
    out.push(format!(
        "免责声明：{}",
        report
            .get("disclaimer")
            .and_then(|v| v.as_str())
            .unwrap_or("")
    ));
    out.join("\n")
}
