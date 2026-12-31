//! KB schema validation, reference integrity, status gate and fingerprint.
//! Ported from legacy tests/test_kb_schema.py, test_kb_gate.py, test_fingerprint.py.

mod common;

use common::*;
use organ_core::json::JsonValue;
use sdc_core::kb::{
    data_fingerprint, load_kb, module_gate, module_requirements, MODULES, SIGNED_DIRS,
};

fn problem_fields(problems: &[JsonValue]) -> Vec<(String, String)> {
    problems
        .iter()
        .map(|p| {
            (
                p.get("kind")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                p.get("field")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
            )
        })
        .collect()
}

fn has_field(problems: &[JsonValue], kind: &str, field: &str) -> bool {
    problem_fields(problems)
        .iter()
        .any(|(k, f)| k == kind && f == field)
}

fn load_custom(tag: &str, records: &JsonValue) -> (String, Vec<JsonValue>) {
    let base = temp_dir(tag);
    let dir = make_data_dir(&base, records);
    let kb = load_kb(&dir);
    (dir, kb.problems)
}

#[test]
fn pending_dataset_is_clean() {
    let (_dir, problems) = load_custom("schema-clean", &pending_records());
    assert!(problems.is_empty(), "{:?}", problems);
}

#[test]
fn required_field_missing() {
    let mut recs = pending_records();
    {
        let clauses = records_mut(&mut recs, "clauses");
        remove_field(&mut clauses[0], "gist");
    }
    let (_dir, problems) = load_custom("schema-required", &recs);
    assert!(has_field(&problems, "clause", "gist"), "{:?}", problems);
}

#[test]
fn enum_violation() {
    let mut recs = pending_records();
    {
        let clauses = records_mut(&mut recs, "clauses");
        *field_mut(&mut clauses[0], "status") = JsonValue::str("checked");
    }
    let (_dir, problems) = load_custom("schema-enum", &recs);
    assert!(has_field(&problems, "clause", "status"), "{:?}", problems);
}

#[test]
fn type_mismatch() {
    let mut recs = pending_records();
    {
        let clauses = records_mut(&mut recs, "clauses");
        clauses[0].set("mandatory", JsonValue::str("true"));
    }
    let (_dir, problems) = load_custom("schema-type", &recs);
    assert!(
        has_field(&problems, "clause", "mandatory"),
        "{:?}",
        problems
    );
}

#[test]
fn field_outside_schema() {
    let mut recs = pending_records();
    {
        let clauses = records_mut(&mut recs, "clauses");
        clauses[0].set("remark", JsonValue::str("多余字段"));
    }
    let (_dir, problems) = load_custom("schema-extra", &recs);
    assert!(
        problems.iter().any(|p| p
            .get("problem")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .starts_with("存在 schema 外字段")),
        "{:?}",
        problems
    );
}

#[test]
fn verified_clause_without_channel_is_rejected() {
    let mut recs = pending_records();
    {
        let clauses = records_mut(&mut recs, "clauses");
        clauses[0].set("status", JsonValue::str("verified"));
    }
    let (_dir, problems) = load_custom("schema-vb", &recs);
    assert!(
        has_field(&problems, "clause", "verified_by"),
        "{:?}",
        problems
    );
}

#[test]
fn verified_without_url_is_rejected() {
    let mut recs = pending_records();
    {
        let clauses = records_mut(&mut recs, "clauses");
        let mut vb = verified_by();
        remove_field(&mut vb, "url");
        clauses[0].set("status", JsonValue::str("verified"));
        clauses[0].set("verified_by", vb);
    }
    let (_dir, problems) = load_custom("schema-url", &recs);
    assert!(
        has_field(&problems, "clause", "verified_by.url"),
        "{:?}",
        problems
    );
}

#[test]
fn untrusted_channel_is_rejected() {
    let mut recs = pending_records();
    {
        let clauses = records_mut(&mut recs, "clauses");
        let mut vb = verified_by();
        vb.set("channel", JsonValue::str("凭记忆"));
        clauses[0].set("status", JsonValue::str("verified"));
        clauses[0].set("verified_by", vb);
    }
    let (_dir, problems) = load_custom("schema-channel", &recs);
    assert!(
        has_field(&problems, "clause", "verified_by.channel"),
        "{:?}",
        problems
    );
}

#[test]
fn verified_table_must_carry_values() {
    let mut recs = pending_records();
    {
        let tables = records_mut(&mut recs, "tables");
        set_verified(&mut tables[0]);
    }
    let (_dir, problems) = load_custom("schema-table", &recs);
    assert!(has_field(&problems, "table", "values"), "{:?}", problems);
}

#[test]
fn dangling_reference() {
    let mut recs = pending_records();
    {
        let formulas = records_mut(&mut recs, "formulas");
        *field_mut(&mut formulas[0], "clause_id") = JsonValue::str("GB50017-2017:9.9.9");
    }
    let (_dir, problems) = load_custom("schema-ref", &recs);
    let refs: Vec<&JsonValue> = problems
        .iter()
        .filter(|p| p.get("type").and_then(|v| v.as_str()) == Some("reference"))
        .collect();
    assert_eq!(refs.len(), 1, "{:?}", problems);
    assert_eq!(
        refs[0].get("field").and_then(|v| v.as_str()),
        Some("clause_id")
    );
}

#[test]
fn dangling_list_reference() {
    let mut recs = pending_records();
    {
        let clauses = records_mut(&mut recs, "clauses");
        clauses[0].set(
            "tables",
            JsonValue::arr(vec![JsonValue::str("T-不存在的表")]),
        );
    }
    let (_dir, problems) = load_custom("schema-listref", &recs);
    assert!(
        problems.iter().any(|p| {
            p.get("type").and_then(|v| v.as_str()) == Some("reference")
                && p.get("field").and_then(|v| v.as_str()) == Some("tables")
        }),
        "{:?}",
        problems
    );
}

#[test]
fn duplicate_id() {
    let mut recs = pending_records();
    {
        let symbols = records_mut(&mut recs, "symbols");
        let dup = symbols[0].clone();
        symbols.push(dup);
    }
    let (_dir, problems) = load_custom("schema-dup", &recs);
    assert!(
        problems
            .iter()
            .any(|p| p.get("type").and_then(|v| v.as_str()) == Some("duplicate")),
        "{:?}",
        problems
    );
}

#[test]
fn malformed_json_reported_not_crash() {
    let base = temp_dir("schema-badjson");
    let dir = make_data_dir(&base, &pending_records());
    write_raw(
        std::path::Path::new(&dir),
        "symbols/broken.json",
        b"{\"symbol\": \"h_e\",,}",
    );
    let kb = load_kb(&dir);
    assert!(
        kb.problems
            .iter()
            .any(|p| p.get("type").and_then(|v| v.as_str()) == Some("parse")),
        "{:?}",
        kb.problems
    );
}

#[test]
fn record_must_be_object() {
    let base = temp_dir("schema-notobj");
    let dir = make_data_dir(&base, &pending_records());
    write_raw(
        std::path::Path::new(&dir),
        "symbols/list.json",
        b"[\"a\", \"b\"]",
    );
    let kb = load_kb(&dir);
    assert!(
        kb.problems.iter().any(|p| {
            p.get("problem").and_then(|v| v.as_str()) == Some("记录不是 JSON 对象")
        }),
        "{:?}",
        kb.problems
    );
}

#[test]
fn located_still_needs_a_channel() {
    let mut recs = pending_records();
    {
        let clauses = records_mut(&mut recs, "clauses");
        clauses[0].set("status", JsonValue::str("located"));
    }
    let (_dir, problems) = load_custom("schema-located", &recs);
    assert!(
        has_field(&problems, "clause", "verified_by"),
        "{:?}",
        problems
    );
}

#[test]
fn located_clause_with_channel_is_clean() {
    let mut recs = pending_records();
    {
        let clauses = records_mut(&mut recs, "clauses");
        set_verified(&mut clauses[0]);
        clauses[0].set("status", JsonValue::str("located"));
    }
    let (_dir, problems) = load_custom("schema-located-clean", &recs);
    assert!(problems.is_empty(), "{:?}", problems);
}

#[test]
fn verified_case_requires_source() {
    let mut recs = pending_records();
    {
        let cases = records_mut(&mut recs, "cases");
        cases[0].set("status", JsonValue::str("verified"));
    }
    let (_dir, problems) = load_custom("schema-case-source", &recs);
    assert!(has_field(&problems, "case", "source"), "{:?}", problems);
}

#[test]
fn verified_case_with_full_source_is_clean() {
    let mut recs = pending_records();
    {
        let cases = records_mut(&mut recs, "cases");
        cases[0].set("status", JsonValue::str("verified"));
        cases[0].set(
            "source",
            JsonValue::obj(vec![
                ("type", JsonValue::str("textbook")),
                ("title", JsonValue::str("夹具书名")),
                ("edition", JsonValue::str("第 1 版")),
                ("example_no", JsonValue::str("例 1-1")),
            ]),
        );
        cases[0].set(
            "tolerance",
            JsonValue::obj(vec![("ratio", JsonValue::float(0.01))]),
        );
    }
    let (_dir, problems) = load_custom("schema-case-clean", &recs);
    assert!(problems.is_empty(), "{:?}", problems);
}

#[test]
fn verified_case_without_tolerance_is_rejected() {
    let mut recs = pending_records();
    {
        let cases = records_mut(&mut recs, "cases");
        cases[0].set("status", JsonValue::str("verified"));
        cases[0].set(
            "source",
            JsonValue::obj(vec![
                ("title", JsonValue::str("夹具书名")),
                ("edition", JsonValue::str("第 1 版")),
                ("example_no", JsonValue::str("例 1-1")),
            ]),
        );
    }
    let (_dir, problems) = load_custom("schema-case-tol", &recs);
    assert!(has_field(&problems, "case", "tolerance"), "{:?}", problems);
}

// ---------------------------------------------------------------------------
// gate
// ---------------------------------------------------------------------------

fn verify_all_for_gate(recs: &mut JsonValue) {
    {
        let clauses = records_mut(recs, "clauses");
        set_verified(&mut clauses[0]);
    }
    {
        let formulas = records_mut(recs, "formulas");
        set_verified(&mut formulas[0]);
    }
    {
        let symbols = records_mut(recs, "symbols");
        set_verified(&mut symbols[0]);
    }
    {
        let tables = records_mut(recs, "tables");
        set_verified(&mut tables[0]);
        tables[0].set(
            "values",
            JsonValue::arr(vec![JsonValue::obj(vec![
                (
                    "axes",
                    JsonValue::obj(vec![("steel_grade", JsonValue::str("Q235"))]),
                ),
                (
                    "outputs",
                    JsonValue::obj(vec![("f_f_w", JsonValue::float(1.0))]),
                ),
            ])]),
        );
    }
}

fn gate_for(tag: &str, recs: &JsonValue, module: &str) -> JsonValue {
    let base = temp_dir(tag);
    let dir = make_data_dir(&base, recs);
    module_gate(module, &load_kb(&dir))
}

#[test]
fn all_modules_blocked_when_nothing_verified() {
    let base = temp_dir("gate-pending");
    let dir = make_data_dir(&base, &pending_records());
    let kb = load_kb(&dir);
    for module in MODULES {
        let gate = module_gate(module, &kb);
        assert_eq!(
            gate.get("status").and_then(|v| v.as_str()),
            Some("blocked"),
            "{}",
            module
        );
    }
}

#[test]
fn requirements_are_derived_from_data() {
    let base = temp_dir("gate-req");
    let dir = make_data_dir(&base, &pending_records());
    let kb = load_kb(&dir);
    let req = module_requirements("fillet_weld", &kb);
    let strs = |key: &str| -> Vec<String> { req.get(key).cloned().unwrap_or_default() };
    assert_eq!(strs("formula"), vec!["F-FILLET-POSITIVE".to_string()]);
    assert_eq!(strs("clause"), vec!["GB50017-2017:7.6.3".to_string()]);
    assert_eq!(strs("symbol"), vec!["h_e".to_string()]);
    assert_eq!(strs("table"), vec!["T-fillet-weld-value".to_string()]);
}

#[test]
fn blocked_lists_every_unready_dependency() {
    let gate = gate_for("gate-unready", &pending_records(), "fillet_weld");
    let unready = gate
        .get("unready")
        .and_then(|v| v.as_array())
        .map(|a| a.to_vec())
        .unwrap_or_default();
    let kinds: Vec<String> = unready
        .iter()
        .map(|i| {
            i.get("kind")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        })
        .collect();
    assert_eq!(kinds, vec!["formula", "clause", "symbol", "table"]);
    assert!(unready
        .iter()
        .all(|i| i.get("status").and_then(|v| v.as_str()) == Some("pending")));
}

#[test]
fn module_becomes_ready_when_dependencies_verified() {
    let mut recs = pending_records();
    verify_all_for_gate(&mut recs);
    let gate = gate_for("gate-ready", &recs, "fillet_weld");
    assert_eq!(
        gate.get("status").and_then(|v| v.as_str()),
        Some("ready"),
        "{:?}",
        gate
    );
    assert!(gate
        .get("unready")
        .and_then(|v| v.as_array())
        .unwrap()
        .is_empty());
}

#[test]
fn one_pending_dependency_keeps_module_blocked() {
    let mut recs = pending_records();
    verify_all_for_gate(&mut recs);
    {
        let tables = records_mut(&mut recs, "tables");
        tables[0].set("status", JsonValue::str("pending"));
        tables[0].set("values", JsonValue::arr(vec![]));
    }
    let gate = gate_for("gate-one", &recs, "fillet_weld");
    assert_eq!(gate.get("status").and_then(|v| v.as_str()), Some("blocked"));
    let kinds: Vec<String> = gate
        .get("unready")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .map(|i| {
                    i.get("kind")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string()
                })
                .collect()
        })
        .unwrap_or_default();
    assert_eq!(kinds, vec!["table"]);
}

#[test]
fn missing_dependency_reports_missing() {
    let mut recs = pending_records();
    {
        let clauses = records_mut(&mut recs, "clauses");
        clauses.clear();
    }
    let gate = gate_for("gate-missing", &recs, "fillet_weld");
    assert_eq!(gate.get("status").and_then(|v| v.as_str()), Some("blocked"));
    let missing: Vec<String> = gate
        .get("unready")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter(|i| i.get("status").and_then(|v| v.as_str()) == Some("missing"))
                .map(|i| {
                    i.get("id")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string()
                })
                .collect()
        })
        .unwrap_or_default();
    assert_eq!(missing, vec!["GB50017-2017:7.6.3"]);
}

#[test]
fn module_without_formula_is_blocked() {
    let gate = gate_for("gate-noformula", &pending_records(), "butt_weld");
    assert_eq!(gate.get("status").and_then(|v| v.as_str()), Some("blocked"));
    let reason = gate.get("reason").and_then(|v| v.as_str()).unwrap_or("");
    assert!(reason.contains("尚无已入库公式"), "{}", reason);
}

#[test]
fn blocked_gate_carries_no_numbers() {
    let gate = gate_for("gate-nonumbers", &pending_records(), "fillet_weld");
    assert!(gate.get("ratio").is_none() && gate.get("value").is_none());
    let text = gate.to_python_compact();
    assert!(!text.contains("MPa"), "{}", text);
}

// ---------------------------------------------------------------------------
// fingerprint
// ---------------------------------------------------------------------------

fn fingerprint_of(tag: &str) -> (String, std::path::PathBuf) {
    let base = temp_dir(tag);
    let dir = make_data_dir(&base, &pending_records());
    let fp = data_fingerprint(&dir, SIGNED_DIRS);
    (fp, std::path::PathBuf::from(dir))
}

#[test]
fn fingerprint_is_stable_and_hex() {
    let base = temp_dir("fp-stable");
    let dir = make_data_dir(&base, &pending_records());
    let first = data_fingerprint(&dir, SIGNED_DIRS);
    let second = data_fingerprint(&dir, SIGNED_DIRS);
    assert_eq!(first, second);
    assert_eq!(first.len(), 64);
    assert!(first
        .chars()
        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
}

#[test]
fn formatting_and_key_order_do_not_matter() {
    let base = temp_dir("fp-format");
    let src = make_data_dir(&base, &pending_records());
    let dst = base.join("other");
    for sub in ["clauses", "tables"] {
        let recs = read_json(std::path::Path::new(&src).join(sub).join("records.json"));
        let compact = sdc_core::util::dumps_sorted_compact(&recs);
        let dir = dst.join(sub);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("records.json"), compact).unwrap();
    }
    let dst_s = dst.to_string_lossy().into_owned();
    assert_eq!(
        data_fingerprint(&src, SIGNED_DIRS),
        data_fingerprint(&dst_s, SIGNED_DIRS)
    );
}

#[test]
fn value_and_clause_number_changes_change_fingerprint() {
    let (before, dir) = fingerprint_of("fp-value");
    let path = dir.join("tables").join("records.json");
    let mut arr = read_json(&path);
    if let JsonValue::Array(items) = &mut arr {
        items[0].set(
            "values",
            JsonValue::arr(vec![JsonValue::obj(vec![
                ("steel_grade", JsonValue::str("Q355")),
                ("value", JsonValue::float(2.0)),
            ])]),
        );
    }
    std::fs::write(&path, arr.to_python()).unwrap();
    let after = data_fingerprint(&dir.to_string_lossy(), SIGNED_DIRS);
    assert_ne!(before, after);

    let path = dir.join("clauses").join("records.json");
    let mut clauses = read_json(&path);
    if let JsonValue::Array(items) = &mut clauses {
        items[0].set("clause_no", JsonValue::str("7.6.4"));
    }
    std::fs::write(&path, clauses.to_python()).unwrap();
    let after2 = data_fingerprint(&dir.to_string_lossy(), SIGNED_DIRS);
    assert_ne!(after, after2);
}

#[test]
fn symbols_and_cases_are_not_signed() {
    let (before, dir) = fingerprint_of("fp-symbols");
    let path = dir.join("symbols").join("records.json");
    let mut symbols = read_json(&path);
    if let JsonValue::Array(items) = &mut symbols {
        items[0].set("name_zh", JsonValue::str("改了名"));
    }
    std::fs::write(&path, symbols.to_python()).unwrap();
    let after = data_fingerprint(&dir.to_string_lossy(), SIGNED_DIRS);
    assert_eq!(before, after);
}
