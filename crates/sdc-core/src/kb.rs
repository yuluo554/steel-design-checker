//! Knowledge-base loading, schema validation, reference integrity, status gate
//! and data fingerprint (mirrors sdc.kb.*).

use crate::util::{py_format, py_str_value, sorted_json};
use organ_core::json::JsonValue;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

pub const KINDS: &[&str] = &[
    "clause",
    "table",
    "formula",
    "symbol",
    "rule",
    "checklist",
    "case",
    "selfcheck",
];
pub const MODULES: &[&str] = &[
    "butt_weld",
    "fillet_weld",
    "bolt_normal",
    "bolt_hsb_friction",
    "column_buckling",
];
pub const STATUS_KB: &[&str] = &["pending", "located", "verified"];
pub const STATUS_CASE: &[&str] = &["pending", "verified", "selfcheck"];
pub const CHECKED_STATUSES: &[&str] = &["located", "verified"];
pub const KB_RECORD_KINDS: &[&str] = &["clause", "table", "formula", "symbol", "rule", "checklist"];
pub const VERIFIED_BY_REQUIRED: &[&str] = &["channel", "date", "url"];
pub const VERIFIED_BY_CHANNELS: &[&str] = &[
    "官方",
    "建标库",
    "纸质规范",
    "国标全文公开",
    "住建部公告",
    "双主机文字层",
    "电子版PDF文字层",
    "合成夹具",
];
pub const CASE_SOURCE_REQUIRED: &[&str] = &["title", "example_no"];
pub const CONDITION_OPS: &[&str] = &[
    "keyword_any",
    "keyword_all",
    "slot_present",
    "slot_absent",
    "slot_in",
    "all_of",
    "any_of",
    "not",
];
pub const ASSERT_KIND_ORDER: &[&str] = &[
    "consistency",
    "cross_param",
    "numeric_max",
    "numeric_min",
    "ordinal_min",
    "presence",
];
pub const THRESHOLD_KINDS: &[&str] = &["ordinal_min", "numeric_min", "numeric_max"];
pub const THRESHOLD_FIELDS: &[&str] = &["min", "bound"];

pub struct KindSpec {
    pub dir: &'static str,
    pub id_field: &'static str,
    pub required: &'static [(&'static str, &'static str)],
    pub optional: &'static [(&'static str, &'static str)],
    pub enums: &'static [(&'static str, &'static [&'static str])],
    pub refs: &'static [(&'static str, &'static str)],
    pub list_refs: &'static [(&'static str, &'static str)],
    pub dict_refs: &'static [(&'static str, &'static str, &'static str)],
}

const STATUS_KB_ARR: &[&str] = STATUS_KB;
const MODULES_WITH_GENERAL: &[&str] = &[
    "butt_weld",
    "fillet_weld",
    "bolt_normal",
    "bolt_hsb_friction",
    "column_buckling",
    "general",
];

pub fn spec(kind: &str) -> &'static KindSpec {
    match kind {
        "clause" => &KindSpec {
            dir: "clauses",
            id_field: "id",
            required: &[
                ("id", "str"),
                ("standard", "str"),
                ("clause_no", "str"),
                ("kind", "str"),
                ("status", "str"),
                ("gist", "str"),
            ],
            optional: &[
                ("standard_title", "str"),
                ("chapter", "str"),
                ("title", "str"),
                ("mandatory", "bool"),
                ("verified_by", "dict"),
                ("formulas", "list"),
                ("symbols", "list"),
                ("tables", "list"),
                ("limits", "list"),
                ("supersedes", "str"),
                ("notes", "str"),
            ],
            enums: &[
                (
                    "kind",
                    &["formula", "table", "limit", "construct", "mandatory"],
                ),
                ("status", STATUS_KB_ARR),
            ],
            refs: &[],
            list_refs: &[
                ("formulas", "formula"),
                ("symbols", "symbol"),
                ("tables", "table"),
            ],
            dict_refs: &[],
        },
        "table" => &KindSpec {
            dir: "tables",
            id_field: "id",
            required: &[
                ("id", "str"),
                ("clause", "str"),
                ("axes", "list"),
                ("values", "list"),
                ("interpolation", "str"),
                ("status", "str"),
            ],
            optional: &[
                ("title", "str"),
                ("unit", "str"),
                ("verified_by", "dict"),
                ("notes", "str"),
                ("source_table_no", "str"),
            ],
            enums: &[
                ("interpolation", &["none", "group", "linear"]),
                ("status", STATUS_KB_ARR),
            ],
            refs: &[("clause", "clause")],
            list_refs: &[],
            dict_refs: &[],
        },
        "formula" => &KindSpec {
            dir: "formulas",
            id_field: "id",
            required: &[
                ("id", "str"),
                ("clause_id", "str"),
                ("expr", "str"),
                ("symbols", "list"),
                ("applies_to", "str"),
                ("status", "str"),
            ],
            optional: &[
                ("direction", "str"),
                ("unit_system", "str"),
                ("notes", "str"),
                ("verified_by", "dict"),
            ],
            enums: &[
                ("applies_to", MODULES_WITH_GENERAL),
                ("status", STATUS_KB_ARR),
            ],
            refs: &[("clause_id", "clause")],
            list_refs: &[("symbols", "symbol")],
            dict_refs: &[],
        },
        "symbol" => &KindSpec {
            dir: "symbols",
            id_field: "symbol",
            required: &[
                ("symbol", "str"),
                ("name_zh", "str"),
                ("unit", "str"),
                ("status", "str"),
            ],
            optional: &[
                ("definition", "str"),
                ("clause_id", "str"),
                ("derivation", "str"),
                ("notes", "str"),
                ("verified_by", "dict"),
            ],
            enums: &[("status", STATUS_KB_ARR)],
            refs: &[("clause_id", "clause")],
            list_refs: &[],
            dict_refs: &[],
        },
        "case" => &KindSpec {
            dir: "cases",
            id_field: "case_id",
            required: &[
                ("case_id", "str"),
                ("module", "str"),
                ("inputs", "dict"),
                ("expected", "dict"),
                ("status", "str"),
            ],
            optional: &[
                ("source", "dict"),
                ("tolerance", "dict"),
                ("applicability_checks", "list"),
                ("notes", "str"),
            ],
            enums: &[("module", MODULES), ("status", STATUS_CASE)],
            refs: &[],
            list_refs: &[],
            dict_refs: &[],
        },
        "selfcheck" => &KindSpec {
            dir: "selfcheck",
            id_field: "case_id",
            required: &[("case_id", "str"), ("module", "str"), ("inputs", "dict")],
            optional: &[
                ("expected", "dict"),
                ("assertions", "list"),
                ("expect_input_error", "bool"),
                ("source", "dict"),
                ("tolerance", "dict"),
                ("notes", "str"),
                ("status", "str"),
            ],
            enums: &[("module", MODULES), ("status", &["pending", "selfcheck"])],
            refs: &[],
            list_refs: &[],
            dict_refs: &[],
        },
        "rule" => &KindSpec {
            dir: "rules",
            id_field: "id",
            required: &[
                ("id", "str"),
                ("name", "str"),
                ("check_type", "str"),
                ("status", "str"),
                ("basis", "list"),
                ("assert", "dict"),
            ],
            optional: &[
                ("gate_keywords", "list"),
                ("scope", "str"),
                ("when", "dict"),
                ("also_expect", "list"),
                ("suggestion", "str"),
                ("notes", "str"),
                ("verified_by", "dict"),
            ],
            enums: &[
                (
                    "check_type",
                    &[
                        "consistency",
                        "presence",
                        "limit",
                        "construct",
                        "cross_param",
                    ],
                ),
                ("scope", &["document", "paragraph"]),
                ("status", STATUS_KB_ARR),
            ],
            refs: &[],
            list_refs: &[],
            dict_refs: &[("basis", "clause_id", "clause")],
        },
        "checklist" => &KindSpec {
            dir: "checklist",
            id_field: "id",
            required: &[
                ("id", "str"),
                ("standard", "str"),
                ("chapter", "str"),
                ("gist", "str"),
                ("requirement_type", "str"),
                ("status", "str"),
            ],
            optional: &[
                ("clause_id", "str"),
                ("title", "str"),
                ("check_hint", "str"),
                ("check_type", "str"),
                ("linked_slots", "list"),
                ("supersedes", "str"),
                ("mandatory", "bool"),
                ("check", "dict"),
                ("verified_by", "dict"),
                ("notes", "str"),
            ],
            enums: &[
                ("requirement_type", &["must", "should", "may"]),
                (
                    "check_type",
                    &[
                        "consistency",
                        "presence",
                        "limit",
                        "construct",
                        "cross_param",
                    ],
                ),
                ("status", STATUS_KB_ARR),
            ],
            refs: &[("clause_id", "clause")],
            list_refs: &[],
            dict_refs: &[],
        },
        _ => unreachable!(),
    }
}

fn check_type(value: &JsonValue, expected: &str) -> bool {
    match expected {
        "bool" => matches!(value, JsonValue::Bool(_)),
        "int" => matches!(value, JsonValue::Int(_) | JsonValue::BigInt(_)),
        "num" => matches!(
            value,
            JsonValue::Int(_) | JsonValue::BigInt(_) | JsonValue::Float(_)
        ),
        "list" => matches!(value, JsonValue::Array(_)),
        "dict" => matches!(value, JsonValue::Object(_)),
        "str" => matches!(value, JsonValue::Str(_)),
        _ => false,
    }
}

fn problem(file: &str, kind: &str, id: &str, field: &str, ptype: &str, msg: String) -> JsonValue {
    JsonValue::obj(vec![
        ("file", JsonValue::str(file)),
        ("kind", JsonValue::str(kind)),
        ("id", JsonValue::str(id)),
        ("field", JsonValue::str(field)),
        ("type", JsonValue::str(ptype)),
        ("problem", JsonValue::str(msg)),
    ])
}

fn push_problem(
    out: &mut Vec<JsonValue>,
    file: &str,
    kind: &str,
    id: &str,
    field: &str,
    ptype: &str,
    msg: String,
) {
    out.push(problem(file, kind, id, field, ptype, msg));
}

fn check_condition(
    cond: &JsonValue,
    where_: &str,
    out: &mut Vec<JsonValue>,
    file: &str,
    kind: &str,
    id: &str,
) {
    let pairs = match cond.as_object() {
        Some(p) if p.len() == 1 => p,
        _ => {
            push_problem(
                out,
                file,
                kind,
                id,
                where_,
                "schema",
                py_format("条件必须是只含一个算子的对象，实际 %r", &[&cond]),
            );
            return;
        }
    };
    let (op, val) = &pairs[0];
    if !CONDITION_OPS.contains(&op.as_str()) {
        push_problem(
            out,
            file,
            kind,
            id,
            where_,
            "schema",
            py_format(
                "未知条件算子 %r（可用：%s）",
                &[&op.as_str(), &CONDITION_OPS],
            ),
        );
        return;
    }
    let w = format!("{}.{}", where_, op);
    if op == "all_of" || op == "any_of" {
        match val.as_array() {
            Some(items) if !items.is_empty() => {
                for (i, sub) in items.iter().enumerate() {
                    check_condition(sub, &format!("{}[{}]", w, i), out, file, kind, id);
                }
            }
            _ => push_problem(
                out,
                file,
                kind,
                id,
                &w,
                "schema",
                "all_of/any_of 需要非空条件列表".into(),
            ),
        }
        return;
    }
    if op == "not" {
        check_condition(val, &format!("{}.not", where_), out, file, kind, id);
        return;
    }
    let ok = if op == "keyword_any" || op == "keyword_all" {
        val.as_array()
            .map(|a| {
                !a.is_empty()
                    && a.iter()
                        .all(|x| matches!(x, JsonValue::Str(s) if !s.is_empty()))
            })
            .unwrap_or(false)
    } else if op == "slot_present" || op == "slot_absent" {
        matches!(val, JsonValue::Str(s) if !s.is_empty())
    } else {
        val.as_object().map(|o| {
            matches!(o.iter().find(|(k, _)| k == "slot").map(|(_, v)| v), Some(JsonValue::Str(s)) if !s.is_empty())
                && matches!(o.iter().find(|(k, _)| k == "values").map(|(_, v)| v), Some(JsonValue::Array(a)) if !a.is_empty())
        }).unwrap_or(false)
    };
    if !ok {
        push_problem(
            out,
            file,
            kind,
            id,
            &w,
            "schema",
            py_format("算子 %s 的操作数不合法：%r", &[&op.as_str(), val]),
        );
    }
}

fn check_verified_by(
    rec: &JsonValue,
    status: &str,
    out: &mut Vec<JsonValue>,
    file: &str,
    kind: &str,
    id: &str,
) {
    let obj = match rec.get("verified_by") {
        Some(v @ JsonValue::Object(_)) => v,
        _ => {
            push_problem(
                out,
                file,
                kind,
                id,
                "verified_by",
                "schema",
                py_format("status=%s 但缺 verified_by（渠道+日期+URL）", &[&status]),
            );
            return;
        }
    };
    for field in VERIFIED_BY_REQUIRED {
        let bad = match obj.get(field) {
            Some(JsonValue::Str(s)) => s.is_empty() || s == "待补",
            Some(JsonValue::Null) | None => true,
            _ => false,
        };
        if bad {
            push_problem(
                out,
                file,
                kind,
                id,
                &format!("verified_by.{}", field),
                "schema",
                py_format(
                    "status=%s 必须填 %s（无出处不得登记为已定位/已核对）",
                    &[&status, &field.to_string()],
                ),
            );
        }
    }
    if let Some(JsonValue::Str(ch)) = obj.get("channel") {
        if !VERIFIED_BY_CHANNELS.contains(&ch.as_str()) {
            push_problem(
                out,
                file,
                kind,
                id,
                "verified_by.channel",
                "schema",
                py_format("渠道 %r 不在白名单内", &[&ch.as_str()]),
            );
        }
    }
}

fn check_case_source(rec: &JsonValue, out: &mut Vec<JsonValue>, file: &str, kind: &str, id: &str) {
    let src = rec.get("source");
    if !matches!(src, Some(JsonValue::Object(_))) {
        push_problem(
            out,
            file,
            kind,
            id,
            "source",
            "schema",
            "status=verified 的算例必须有来源（D07）".into(),
        );
        return;
    }
    for field in CASE_SOURCE_REQUIRED {
        let empty = match src.and_then(|v| v.get(field)) {
            Some(JsonValue::Str(s)) => s.is_empty(),
            _ => true,
        };
        if empty {
            push_problem(
                out,
                file,
                kind,
                id,
                &format!("source.{}", field),
                "schema",
                py_format(
                    "真值算例来源缺 %s（无来源不得作真值）",
                    &[&field.to_string()],
                ),
            );
        }
    }
    let has_ed = src
        .and_then(|v| v.get("edition"))
        .map(|x| x.truthy())
        .unwrap_or(false);
    let has_pg = src
        .and_then(|v| v.get("page"))
        .map(|x| x.truthy())
        .unwrap_or(false);
    if !(has_ed || has_pg) {
        push_problem(
            out,
            file,
            kind,
            id,
            "source.edition",
            "schema",
            "真值算例来源需版次或页码之一".into(),
        );
    }
}

fn check_rule(rec: &JsonValue, out: &mut Vec<JsonValue>, file: &str, kind: &str, id: &str) {
    if let Some(when) = rec.get("when") {
        check_condition(when, "when", out, file, kind, id);
    }
    let basis_empty = match rec.get("basis") {
        Some(JsonValue::Array(a)) => a.is_empty(),
        _ => true,
    };
    if basis_empty {
        push_problem(
            out,
            file,
            kind,
            id,
            "basis",
            "schema",
            "规则必须挂依据条款（basis 为空＝无出处，不得进核查路径）".into(),
        );
    }
    if let Some(JsonValue::Array(items)) = rec.get("basis") {
        for (i, entry) in items.iter().enumerate() {
            match entry {
                JsonValue::Object(_) => {
                    let ok_id = entry.get("clause_id").map(|v| v.truthy()).unwrap_or(false);
                    let ok_gist = entry.get("gist").map(|v| v.truthy()).unwrap_or(false);
                    if !ok_id || !ok_gist {
                        push_problem(
                            out,
                            file,
                            kind,
                            id,
                            "basis",
                            "schema",
                            py_format(
                                "basis[%d] 缺 clause_id 或 gist（无依据的规则不得进核查）",
                                &[&(i as i64)],
                            ),
                        );
                    }
                }
                _ => push_problem(
                    out,
                    file,
                    kind,
                    id,
                    "basis",
                    "schema",
                    py_format(
                        "basis[%d] 必须是对象（含 clause_id 与 gist）",
                        &[&(i as i64)],
                    ),
                ),
            }
        }
    }
    let assert_spec = match rec.get("assert") {
        Some(v @ JsonValue::Object(_)) => v,
        _ => {
            push_problem(
                out,
                file,
                kind,
                id,
                "assert",
                "schema",
                "assert 必须是对象".into(),
            );
            return;
        }
    };
    let kind_s = assert_spec
        .get("kind")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if !ASSERT_KIND_ORDER.contains(&kind_s) {
        push_problem(
            out,
            file,
            kind,
            id,
            "assert.kind",
            "schema",
            py_format(
                "未知断言算子 %r（可用：%s）",
                &[&kind_s, &ASSERT_KIND_ORDER],
            ),
        );
        return;
    }
    let req_all: &[&str] = match kind_s {
        "consistency" => &["slot"],
        "ordinal_min" => &["slot", "order"],
        "numeric_min" | "numeric_max" => &["slot"],
        _ => &[],
    };
    for f in req_all {
        if !assert_spec.get(f).map(|v| v.truthy()).unwrap_or(false) {
            push_problem(
                out,
                file,
                kind,
                id,
                &format!("assert.{}", f),
                "schema",
                py_format("%s 断言需要非空 %s", &[&kind_s, &f.to_string()]),
            );
        }
    }
    let req_thr: &[&str] = match kind_s {
        "ordinal_min" => &["min"],
        "numeric_min" | "numeric_max" => &["bound"],
        _ => &[],
    };
    for f in req_thr {
        if !assert_spec.contains_key(f) {
            push_problem(
                out,
                file,
                kind,
                id,
                &format!("assert.{}", f),
                "schema",
                py_format(
                    "%s 断言必须显式写出 %s（未核对就写 null，不要省略键）",
                    &[&kind_s, &f.to_string()],
                ),
            );
        }
    }
    let any_of: &[&str] = match kind_s {
        "presence" => &["slots", "keyword_any"],
        "cross_param" => &["require_any_slots", "require_any_keywords"],
        _ => &[],
    };
    if !any_of.is_empty()
        && !any_of
            .iter()
            .any(|f| assert_spec.get(f).map(|v| v.truthy()).unwrap_or(false))
    {
        let joined = any_of.join(" / ");
        push_problem(
            out,
            file,
            kind,
            id,
            "assert",
            "schema",
            py_format("%s 断言需要 %s 至少一项非空", &[&kind_s, &joined]),
        );
    }
    if THRESHOLD_KINDS.contains(&kind_s) {
        let status = rec.get("status").and_then(|v| v.as_str()).unwrap_or("");
        for f in THRESHOLD_FIELDS {
            if let Some(val) = assert_spec.get(f) {
                if status == "verified" {
                    if val.is_null() {
                        push_problem(
                            out,
                            file,
                            kind,
                            id,
                            &format!("assert.{}", f),
                            "schema",
                            py_format(
                                "status=verified 的规则必须给出核对过的 %s",
                                &[&f.to_string()],
                            ),
                        );
                    }
                } else if !val.is_null() {
                    push_problem(out, file, kind, id, &format!("assert.{}", f), "schema",
                        py_format("status=%s 的规则不得携带 %s=%r：未核对的阈值一律写 null，由判定层记「规则不启用」而不是猜一个数",
                            &[&status, &f.to_string(), val]));
                }
            }
        }
    }
}

pub fn validate_record(
    kind: &str,
    rec: &JsonValue,
    where_: &str,
    known_ids: Option<&BTreeMap<String, BTreeSet<String>>>,
) -> Vec<JsonValue> {
    let sp = spec(kind);
    let mut out = Vec::new();
    if rec.as_object().is_none() {
        push_problem(
            &mut out,
            where_,
            kind,
            "",
            "",
            "schema",
            "记录不是 JSON 对象".into(),
        );
        return out;
    }
    let id = rec.get(sp.id_field).map(py_str_value).unwrap_or_default();

    for (field, expected) in sp.required {
        match rec.get(field) {
            None | Some(JsonValue::Null) => push_problem(
                &mut out,
                where_,
                kind,
                &id,
                field,
                "schema",
                py_format("必填字段缺失（要求 %s）", &[&expected.to_string()]),
            ),
            Some(JsonValue::Str(s)) if *expected == "str" && s.is_empty() => push_problem(
                &mut out,
                where_,
                kind,
                &id,
                field,
                "schema",
                "必填字符串为空（要求 str）".into(),
            ),
            Some(v) if !check_type(v, expected) => push_problem(
                &mut out,
                where_,
                kind,
                &id,
                field,
                "schema",
                py_format(
                    "类型应为 %s，实际 %s",
                    &[&expected.to_string(), &v.type_name().to_string()],
                ),
            ),
            _ => {}
        }
    }
    for (field, expected) in sp.optional {
        if let Some(v) = rec.get(field) {
            if !v.is_null() && !check_type(v, expected) {
                push_problem(
                    &mut out,
                    where_,
                    kind,
                    &id,
                    field,
                    "schema",
                    py_format(
                        "类型应为 %s，实际 %s",
                        &[&expected.to_string(), &v.type_name().to_string()],
                    ),
                );
            }
        }
    }
    for (field, allowed) in sp.enums {
        if let Some(v) = rec.get(field) {
            if !v.is_null() {
                let ok = v.as_str().map(|s| allowed.contains(&s)).unwrap_or(false);
                if !ok {
                    let allowed_slice: &[&str] = allowed;
                    push_problem(
                        &mut out,
                        where_,
                        kind,
                        &id,
                        field,
                        "schema",
                        py_format("取值 %r 不在枚举 %s 内", &[v, &allowed_slice]),
                    );
                }
            }
        }
    }
    let allowed_keys: BTreeSet<&str> = sp
        .required
        .iter()
        .chain(sp.optional.iter())
        .map(|(f, _)| *f)
        .collect();
    let mut unknown: Vec<String> = rec
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, _)| k.as_str())
        .filter(|k| !allowed_keys.contains(k))
        .map(|s| s.to_string())
        .collect();
    unknown.sort();
    if !unknown.is_empty() {
        let joined = unknown.join(", ");
        push_problem(
            &mut out,
            where_,
            kind,
            &id,
            "",
            "schema",
            py_format("存在 schema 外字段：%s", &[&joined]),
        );
    }
    let status = rec.get("status").and_then(|v| v.as_str()).unwrap_or("");
    if status == "verified" {
        for (field, expected) in sp.required {
            if *expected == "list" || *expected == "dict" {
                let empty = match rec.get(field) {
                    Some(JsonValue::Array(a)) => a.is_empty(),
                    Some(JsonValue::Object(o)) => o.is_empty(),
                    _ => true,
                };
                if empty {
                    push_problem(
                        &mut out,
                        where_,
                        kind,
                        &id,
                        field,
                        "schema",
                        py_format(
                            "status=verified 但 %s 为空（未核对到位不得声称已核对）",
                            &[&field.to_string()],
                        ),
                    );
                }
            }
        }
    }
    if kind == "case" && status == "selfcheck" {
        push_problem(
            &mut out,
            where_,
            kind,
            &id,
            "status",
            "schema",
            "status=selfcheck 的样例属 data/selfcheck/，不得放在 data/cases/（不参与通过率）"
                .into(),
        );
    }
    if KB_RECORD_KINDS.contains(&kind) && CHECKED_STATUSES.contains(&status) {
        check_verified_by(rec, status, &mut out, where_, kind, &id);
    }
    if kind == "case" && status == "verified" {
        check_case_source(rec, &mut out, where_, kind, &id);
        let tol_ok = matches!(rec.get("tolerance"), Some(JsonValue::Object(o)) if !o.is_empty());
        if !tol_ok {
            push_problem(
                &mut out,
                where_,
                kind,
                &id,
                "tolerance",
                "schema",
                "status=verified 的算例必须逐条登记真值比对容差（口径 K3）".into(),
            );
        }
    }
    if kind == "rule" {
        check_rule(rec, &mut out, where_, kind, &id);
    }
    if let Some(known) = known_ids {
        for (field, ref_kind) in sp.refs {
            if let Some(JsonValue::Str(v)) = rec.get(field) {
                if !v.is_empty() && !known.get(*ref_kind).map(|s| s.contains(v)).unwrap_or(false) {
                    push_problem(
                        &mut out,
                        where_,
                        kind,
                        &id,
                        field,
                        "reference",
                        py_format(
                            "悬空引用：%s 指向不存在的 %s",
                            &[&v.as_str(), &ref_kind.to_string()],
                        ),
                    );
                }
            }
        }
        for (field, ref_kind) in sp.list_refs {
            if let Some(JsonValue::Array(items)) = rec.get(field) {
                for v in items {
                    if let JsonValue::Str(s) = v {
                        if !known
                            .get(*ref_kind)
                            .map(|set| set.contains(s))
                            .unwrap_or(false)
                        {
                            push_problem(
                                &mut out,
                                where_,
                                kind,
                                &id,
                                field,
                                "reference",
                                py_format(
                                    "悬空引用：%s 指向不存在的 %s",
                                    &[&s.as_str(), &ref_kind.to_string()],
                                ),
                            );
                        }
                    }
                }
            }
        }
        for (field, inner, ref_kind) in sp.dict_refs {
            if let Some(JsonValue::Array(items)) = rec.get(field) {
                for entry in items {
                    match entry {
                        JsonValue::Object(_) => match entry.get(inner) {
                            Some(JsonValue::Str(v)) if !v.is_empty() => {
                                if !known
                                    .get(*ref_kind)
                                    .map(|set| set.contains(v))
                                    .unwrap_or(false)
                                {
                                    push_problem(
                                        &mut out,
                                        where_,
                                        kind,
                                        &id,
                                        field,
                                        "reference",
                                        py_format(
                                            "悬空引用：%s 指向不存在的 %s",
                                            &[&v.as_str(), &ref_kind.to_string()],
                                        ),
                                    );
                                }
                            }
                            _ => push_problem(
                                &mut out,
                                where_,
                                kind,
                                &id,
                                field,
                                "reference",
                                py_format(
                                    "%s 的每项需要非空 %s",
                                    &[&field.to_string(), &inner.to_string()],
                                ),
                            ),
                        },
                        _ => push_problem(
                            &mut out,
                            where_,
                            kind,
                            &id,
                            field,
                            "reference",
                            py_format("%s 的每项必须是对象", &[&field.to_string()]),
                        ),
                    }
                }
            }
        }
    }
    out
}

pub struct KB {
    pub data_dir: String,
    pub records: BTreeMap<String, Vec<JsonValue>>,
    pub problems: Vec<JsonValue>,
    index: BTreeMap<String, BTreeMap<String, usize>>,
    fingerprint: std::sync::OnceLock<String>,
}

impl KB {
    pub fn id_of(&self, kind: &str, rec: &JsonValue) -> String {
        rec.get(spec(kind).id_field)
            .map(py_str_value)
            .unwrap_or_default()
    }
    pub fn by_id(&self, kind: &str) -> BTreeMap<String, JsonValue> {
        let mut out = BTreeMap::new();
        for rec in self.records.get(kind).map(|v| v.as_slice()).unwrap_or(&[]) {
            out.insert(self.id_of(kind, rec), rec.clone());
        }
        out
    }
    pub fn status_of(&self, kind: &str, item_id: &str) -> Option<String> {
        self.get(kind, item_id)
            .and_then(|r| r.get("status"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
    }
    pub fn has_problems(&self) -> bool {
        !self.problems.is_empty()
    }
    /// Cached data fingerprint (same bytes as recomputing every call; 口径 K12).
    pub fn fingerprint(&self) -> String {
        self.fingerprint
            .get_or_init(|| data_fingerprint(&self.data_dir, SIGNED_DIRS))
            .clone()
    }
    /// Look up a record by id within one kind (mirrors Python by_id()[id]).
    pub fn get(&self, kind: &str, item_id: &str) -> Option<&JsonValue> {
        let recs = self.records.get(kind)?;
        if let Some(idx) = self.index.get(kind).and_then(|m| m.get(item_id)) {
            return recs.get(*idx);
        }
        recs.iter().find(|r| self.id_of(kind, r) == item_id)
    }
}

fn iter_json_files(dir: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if dir.is_dir() {
        if let Ok(entries) = fs::read_dir(dir) {
            let mut names: Vec<String> = entries
                .filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.ends_with(".json"))
                .collect();
            names.sort();
            for name in names {
                out.push((name.clone(), dir.join(name).to_string_lossy().into_owned()));
            }
        }
    }
    out
}

pub fn load_kb(data_dir: &str) -> KB {
    let mut records: BTreeMap<String, Vec<JsonValue>> = BTreeMap::new();
    let mut places: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut problems: Vec<JsonValue> = Vec::new();
    let mut origin: BTreeMap<(String, String), String> = BTreeMap::new();

    for kind in KINDS {
        let sp = spec(kind);
        records.insert((*kind).to_string(), Vec::new());
        places.insert((*kind).to_string(), Vec::new());
        let dir = Path::new(data_dir).join(sp.dir);
        for (name, path) in iter_json_files(&dir) {
            let where_ = format!("{}/{}", sp.dir, name);
            let raw = match fs::read(&path) {
                Ok(b) => b,
                Err(e) => {
                    problems.push(problem(
                        &where_,
                        kind,
                        "",
                        "",
                        "parse",
                        format!("文件读取失败：{}", e),
                    ));
                    continue;
                }
            };
            let text = String::from_utf8_lossy(&raw).into_owned();
            let payload = match organ_core::json::parse(&text) {
                Ok(v) => v,
                Err(e) => {
                    problems.push(problem(
                        &where_,
                        kind,
                        "",
                        "",
                        "parse",
                        format!("JSON 解析失败：{}", e),
                    ));
                    continue;
                }
            };
            let list: Vec<JsonValue> = match payload {
                JsonValue::Array(items) => items,
                other => vec![other],
            };
            for rec in list {
                records.get_mut(*kind).unwrap().push(rec);
                places.get_mut(*kind).unwrap().push(where_.clone());
                let rec = records.get(*kind).unwrap().last().unwrap();
                if let JsonValue::Object(_) = rec {
                    let item_id = rec.get(sp.id_field).map(py_str_value).unwrap_or_default();
                    if !item_id.is_empty() {
                        let key = ((*kind).to_string(), item_id.clone());
                        if let Some(prev) = origin.get(&key) {
                            problems.push(problem(
                                &where_,
                                kind,
                                &item_id,
                                sp.id_field,
                                "duplicate",
                                format!("同类记录 id 重复（已见于 {}）", prev),
                            ));
                        } else {
                            origin.insert(key, where_.clone());
                        }
                    }
                }
            }
        }
    }

    let mut known_ids: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut index: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    for kind in KINDS {
        let mut set = BTreeSet::new();
        let mut idx: BTreeMap<String, usize> = BTreeMap::new();
        let id_field = spec(kind).id_field;
        for (pos, rec) in records.get(*kind).unwrap().iter().enumerate() {
            if rec.as_object().is_some() {
                let item_id = rec.get(id_field).map(py_str_value).unwrap_or_default();
                set.insert(item_id.clone());
                idx.insert(item_id, pos);
            }
        }
        known_ids.insert((*kind).to_string(), set);
        index.insert((*kind).to_string(), idx);
    }
    for kind in KINDS {
        let recs = records.get(*kind).unwrap();
        let wh = places.get(*kind).unwrap();
        for (i, rec) in recs.iter().enumerate() {
            problems.extend(validate_record(kind, rec, &wh[i], Some(&known_ids)));
        }
    }
    let mut seen = BTreeSet::new();
    let mut dedup = Vec::new();
    for item in problems {
        let key = sorted_json(&item).to_python_compact();
        if seen.insert(key) {
            dedup.push(item);
        }
    }
    dedup.sort_by(|a, b| {
        let key = |p: &JsonValue| -> (String, String, String, String, String) {
            let get = |f: &str| p.get(f).and_then(|v| v.as_str()).unwrap_or("").to_string();
            (
                get("file"),
                get("kind"),
                get("id"),
                get("field"),
                get("type"),
            )
        };
        key(a).cmp(&key(b))
    });
    KB {
        data_dir: data_dir.to_string(),
        records,
        problems: dedup,
        index,
        fingerprint: std::sync::OnceLock::new(),
    }
}

/// Process-wide cache of validated knowledge bases, keyed by absolute data dir.
/// A metadata signature (name + len + mtime of every JSON file under the
/// scanned directories) guards against on-disk changes. Removing repeated
/// read+parse+validate work for in-process callers is the architectural win
/// over the legacy Python CLI, which reloads the 0.7 MB data pack every call.
type KbCacheMap = BTreeMap<String, (String, std::sync::Arc<KB>)>;

pub fn load_kb_cached(data_dir: &str) -> std::sync::Arc<KB> {
    use std::sync::{Arc, Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<KbCacheMap>> = OnceLock::new();
    let key = crate::paths::abspath(data_dir);
    let cache = CACHE.get_or_init(|| Mutex::new(BTreeMap::new()));
    let sig = data_signature(data_dir);
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((cached_sig, kb)) = guard.get(&key) {
        if *cached_sig == sig {
            return kb.clone();
        }
    }
    let kb = Arc::new(load_kb(data_dir));
    guard.insert(key, (sig, kb.clone()));
    kb
}

fn data_signature(data_dir: &str) -> String {
    let mut sig = String::new();
    let mut dirs: Vec<&str> = KINDS.iter().map(|k| spec(k).dir).collect();
    for d in SIGNED_DIRS {
        if !dirs.contains(d) {
            dirs.push(d);
        }
    }
    dirs.sort();
    for sub in dirs {
        let dir = Path::new(data_dir).join(sub);
        for (name, path) in iter_json_files(&dir) {
            sig.push_str(&name);
            sig.push('|');
            if let Ok(meta) = fs::metadata(&path) {
                sig.push_str(&meta.len().to_string());
                sig.push('|');
                if let Ok(mtime) = meta.modified() {
                    if let Ok(d) = mtime.duration_since(std::time::UNIX_EPOCH) {
                        sig.push_str(&d.as_secs().to_string());
                        sig.push('.');
                        sig.push_str(&d.subsec_nanos().to_string());
                    }
                }
            }
            sig.push('\n');
        }
    }
    sig
}

pub const SIGNED_DIRS: &[&str] = &["clauses", "tables"];

fn normalize(raw: &[u8]) -> Vec<u8> {
    match std::str::from_utf8(raw)
        .ok()
        .and_then(|s| organ_core::json::parse(s).ok())
    {
        Some(v) => sorted_json(&v).to_python_compact().into_bytes(),
        None => raw.to_vec(),
    }
}

pub fn data_fingerprint(data_dir: &str, subdirs: &[&str]) -> String {
    let mut digest = Sha256::new();
    for sub in subdirs {
        let dir = Path::new(data_dir).join(sub);
        for (name, path) in iter_json_files(&dir) {
            let rel = format!("{}/{}", sub, name);
            digest.update(rel.as_bytes());
            digest.update(b"\0");
            if let Ok(raw) = fs::read(&path) {
                digest.update(normalize(&raw));
            }
            digest.update(b"\0");
        }
    }
    format!("{:x}", digest.finalize())
}

pub fn all_module_gates(kb: &KB) -> Vec<JsonValue> {
    MODULES.iter().map(|m| module_gate(m, kb)).collect()
}

pub fn module_requirements(module: &str, kb: &KB) -> BTreeMap<String, Vec<String>> {
    let mut formulas = BTreeSet::new();
    let mut clauses = BTreeSet::new();
    let mut symbols = BTreeSet::new();
    let mut tables = BTreeSet::new();

    for rec in kb
        .records
        .get("formula")
        .map(|v| v.as_slice())
        .unwrap_or(&[])
    {
        if rec.get("applies_to").and_then(|v| v.as_str()) != Some(module)
            && rec.get("applies_to").and_then(|v| v.as_str()) != Some("general")
        {
            continue;
        }
        if let Some(id) = rec.get("id").and_then(|v| v.as_str()) {
            formulas.insert(id.to_string());
        }
        if let Some(cid) = rec.get("clause_id").and_then(|v| v.as_str()) {
            if !cid.is_empty() {
                clauses.insert(cid.to_string());
            }
        }
        if let Some(JsonValue::Array(items)) = rec.get("symbols") {
            for s in items {
                if let JsonValue::Str(x) = s {
                    symbols.insert(x.clone());
                }
            }
        }
    }
    for rec in kb
        .records
        .get("clause")
        .map(|v| v.as_slice())
        .unwrap_or(&[])
    {
        if let Some(JsonValue::Array(refs)) = rec.get("formulas") {
            if refs
                .iter()
                .any(|r| r.as_str().map(|s| formulas.contains(s)).unwrap_or(false))
            {
                if let Some(cid) = rec.get("id").and_then(|v| v.as_str()) {
                    if !cid.is_empty() {
                        clauses.insert(cid.to_string());
                    }
                }
            }
        }
    }
    for cid in &clauses {
        if let Some(clause) = kb.get("clause", cid) {
            if let Some(JsonValue::Array(ids)) = clause.get("tables") {
                for t in ids {
                    if let JsonValue::Str(s) = t {
                        tables.insert(s.clone());
                    }
                }
            }
        }
    }
    let mut out = BTreeMap::new();
    out.insert("formula".to_string(), formulas.into_iter().collect());
    out.insert("clause".to_string(), clauses.into_iter().collect());
    out.insert("symbol".to_string(), symbols.into_iter().collect());
    out.insert("table".to_string(), tables.into_iter().collect());
    out
}

pub fn module_gate(module: &str, kb: &KB) -> JsonValue {
    let requirements = module_requirements(module, kb);
    let mut unready = Vec::new();
    for kind in ["formula", "clause", "symbol", "table"] {
        for item_id in requirements.get(kind).unwrap() {
            let status = kb
                .status_of(kind, item_id)
                .unwrap_or_else(|| "missing".to_string());
            if status != "verified" {
                unready.push(JsonValue::obj(vec![
                    ("kind", JsonValue::str(kind)),
                    ("id", JsonValue::str(item_id)),
                    ("status", JsonValue::str(status)),
                ]));
            }
        }
    }
    let reason = if requirements.get("formula").unwrap().is_empty() {
        format!("该模块尚无已入库公式（applies_to={}）", module)
    } else if !unready.is_empty() {
        "依赖数据未核对或未入库，拒绝出数值".to_string()
    } else {
        String::new()
    };
    let status = if requirements.get("formula").unwrap().is_empty() || !unready.is_empty() {
        "blocked"
    } else {
        "ready"
    };
    let mut req_obj = Vec::new();
    for (k, v) in &requirements {
        req_obj.push((
            k.clone(),
            JsonValue::Array(v.iter().map(JsonValue::str).collect()),
        ));
    }
    JsonValue::obj(vec![
        ("module", JsonValue::str(module)),
        ("status", JsonValue::str(status)),
        ("reason", JsonValue::str(reason)),
        ("requirements", JsonValue::obj_owned(req_obj)),
        ("unready", JsonValue::Array(unready)),
    ])
}
