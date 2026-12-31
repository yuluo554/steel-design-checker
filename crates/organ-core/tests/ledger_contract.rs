//! Framework contract tests: ledger invariants, exit codes, basis packs,
//! registry, CLI helpers and the Python-compatible numeric helpers.

use organ_core::basis::{Basis, ClauseRef, RuleRef};
use organ_core::cli::{crlf_translate, ParsedArgs};
use organ_core::exit::{ErrorStyle, OrganError, EXIT_BLOCKED, EXIT_CONTRACT, EXIT_INPUT, EXIT_OK};
use organ_core::json::{self, JsonValue};
use organ_core::ledger::{
    sort_byteproof, sort_speccalc, Record, Report, ReportOptions, BYTEPROOF, SPECCALC,
};
use organ_core::num::{py_format_fixed, py_round, py_strip_fixed4};
use organ_core::registry::{Pack, Registry};

fn speccalc_record(item: &str, verdict: &str, code: &str, clause: &str, msg: &str) -> Record {
    Record::new("item_id", item, verdict, msg)
        .id_suffix(format!("{}:{}", code, clause))
        .basis_fields(
            ClauseRef {
                code: code.into(),
                clause: clause.into(),
                version: "2017".into(),
                text: "t".into(),
            }
            .to_fields(),
        )
}

// ---------------------------------------------------------------------------
// Record / Report
// ---------------------------------------------------------------------------
#[test]
fn record_json_key_order_speccalc() {
    let r = speccalc_record("fillet.side", "rejected", "GB 50017-2017", "11.2.2", "msg")
        .evidence("ratio", JsonValue::Float(1.1160714285714286))
        .evidence("need_adjust", JsonValue::Bool(true));
    assert_eq!(
        r.as_json().to_python_compact(),
        r#"{"id":"fillet.side@GB 50017-2017:11.2.2","item_id":"fillet.side","verdict":"rejected","message":"msg","basis_ref":{"code":"GB 50017-2017","clause":"11.2.2","version":"2017","text":"t"},"evidence":{"ratio":1.1160714285714286,"need_adjust":true}}"#
    );
}

#[test]
fn record_json_places_extra_between_basis_and_evidence() {
    let r = Record::new("rule_id", "r1", "error", "boom")
        .id_suffix("r1@path")
        .rule_basis(&RuleRef {
            rule_id: "r1".into(),
            rule_version: "1".into(),
            source: "s".into(),
            quote: "q".into(),
        })
        .extra("path", JsonValue::str("a/b"))
        .evidence("k", JsonValue::Int(1));
    let doc = r.as_json();
    let keys: Vec<&str> = doc
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, _)| k.as_str())
        .collect();
    assert_eq!(
        keys,
        vec![
            "id",
            "rule_id",
            "verdict",
            "message",
            "basis_ref",
            "path",
            "evidence"
        ]
    );
}

#[test]
fn record_line_format() {
    let r = speccalc_record(
        "fillet.side",
        "rejected",
        "GB 50017-2017",
        "11.2.2",
        "作用 400000 N / 抗力 358400 N = 1.1161",
    );
    let clause = ClauseRef {
        code: "GB 50017-2017".into(),
        clause: "11.2.2".into(),
        version: "2017".into(),
        text: "".into(),
    };
    assert_eq!(
        r.line_with(&clause.where_text()),
        "[rejected] fillet.side — 作用 400000 N / 抗力 358400 N = 1.1161 :: GB 50017-2017 11.2.2（2017）"
    );
}

#[test]
fn report_summary_exit_code_and_json_shape() {
    let records = vec![
        speccalc_record("b.item", "ok", "C", "2", "second"),
        speccalc_record("a.item", "rejected", "C", "1", "first"),
    ];
    let report = Report::speccalc("speccalc", "steel-member", "0.1.0", "x.json", records).unwrap();
    // deterministic sort by item_id regardless of input order
    let ids: Vec<&str> = report.records.iter().map(|r| r.key.as_str()).collect();
    assert_eq!(ids, vec!["a.item", "b.item"]);
    assert_eq!(report.exit_code(), EXIT_BLOCKED);
    assert_eq!(report.blocking().len(), 1);
    let json = report.to_json();
    let top: Vec<&str> = json
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, _)| k.as_str())
        .collect();
    assert_eq!(
        top,
        vec![
            "product",
            "organ",
            "organ_version",
            "subject",
            "summary",
            "records"
        ]
    );
    assert_eq!(
        json.get("summary").unwrap().to_python_compact(),
        r#"{"blocking":1,"total":2,"verdicts":{"ok":1,"rejected":1}}"#
    );
    assert!(report.json_text().ends_with("\n"));
}

#[test]
fn report_without_blocking_exits_zero() {
    let report = Report::speccalc(
        "p",
        "o",
        "1",
        "s",
        vec![speccalc_record("i", "ok", "c", "k", "m")],
    )
    .unwrap();
    assert_eq!(report.exit_code(), EXIT_OK);
}

#[test]
fn report_blocking_without_basis_is_contract_error() {
    let bare = Record::new("rule_id", "r1", "error", "m").with_id("r1@-");
    let err = Report::byteproof("p", "o", "1", "s", vec![bare]).unwrap_err();
    assert_eq!(err.exit_code(), EXIT_CONTRACT);
    assert_eq!(err.name, "ContractError");
    assert!(
        err.message.contains("无规则依据不得下 error"),
        "{}",
        err.message
    );
    // non-blocking records may omit the basis
    let warn = Record::new("rule_id", "r1", "warn", "m").with_id("r1@-");
    assert!(Report::byteproof("p", "o", "1", "s", vec![warn]).is_ok());
}

#[test]
fn report_illegal_verdict_is_contract_error() {
    let bad = Record::new("item_id", "i", "maybe", "m").with_id("i@c");
    let err = Report::speccalc("p", "o", "1", "s", vec![bad]).unwrap_err();
    assert_eq!(err.message, "非法结论：maybe（允许 ('ok', 'rejected')）");
}

#[test]
fn report_duplicate_ids_is_contract_error() {
    let a = speccalc_record("i", "ok", "C", "1", "m1");
    let b = speccalc_record("i", "ok", "C", "1", "m2");
    let err = Report::speccalc("p", "o", "1", "s", vec![a, b]).unwrap_err();
    assert!(
        err.message
            .starts_with("计算书 id 冲突（同一计算项命中同一条款两次）："),
        "{}",
        err.message
    );
}

#[test]
fn report_header_fields_required() {
    let err = Report::speccalc("", "o", "1", "s", vec![]).unwrap_err();
    assert_eq!(err.message, "计算书表头字段为空：product");
    let err = Report::byteproof("p", "o", "1", " ", vec![]).unwrap_err();
    assert_eq!(err.message, "账本表头字段为空：subject");
}

#[test]
fn report_record_without_id_is_contract_error() {
    let mut r = speccalc_record("i", "ok", "C", "1", "m");
    r.id = String::new();
    let err = Report::speccalc("p", "o", "1", "s", vec![r]).unwrap_err();
    assert!(err.message.contains("id 为空"), "{}", err.message);
}

#[test]
fn byteproof_report_verdicts_and_sort() {
    let mk = |rule: &str, verdict: &str, path: &str, msg: &str| {
        let mut r = Record::new("rule_id", rule, verdict, msg);
        if path.is_empty() {
            r = r.with_id(format!("{}@-", rule));
        } else {
            r = r
                .with_id(format!("{}@{}", rule, path))
                .extra("path", JsonValue::str(path));
        }
        if verdict == "error" {
            r = r.basis_fields(vec![
                ("rule_id".to_string(), JsonValue::str(rule)),
                ("rule_version".to_string(), JsonValue::str("1")),
                ("source".to_string(), JsonValue::str("s")),
                ("quote".to_string(), JsonValue::str("q")),
            ]);
        }
        r
    };
    let records = vec![
        mk("b.rule", "info", "p2", "m"),
        mk("a.rule", "warn", "p1", "m"),
        mk("a.rule", "error", "p0", "m"),
    ];
    let report = Report::byteproof("byteproof", "testdeck", "1", "x.zip", records).unwrap();
    let keys: Vec<String> = report.records.iter().map(|r| r.id.clone()).collect();
    assert_eq!(keys, vec!["a.rule@p0", "a.rule@p1", "b.rule@p2"]);
    assert_eq!(
        report.summary_json().to_python_compact(),
        r#"{"blocking":1,"total":3,"verdicts":{"error":1,"warn":1,"info":1}}"#
    );
    assert_eq!(report.exit_code(), EXIT_BLOCKED);
    // the exported sort functions are usable directly as Report sorters
    let mut a = [mk("b", "warn", "p", "m"), mk("a", "error", "p", "m")];
    a.sort_by(sort_byteproof);
    assert_eq!(a[0].key, "a");
    a.sort_by(sort_speccalc);
    assert_eq!(a[0].key, "a");
    assert_eq!(BYTEPROOF.all, &["error", "warn", "info"]);
    assert_eq!(SPECCALC.blocking, &["rejected"]);
}

#[test]
fn report_lines_plain_text() {
    let report = Report::speccalc(
        "speccalc",
        "steel-member",
        "0.1.0",
        "a.json",
        vec![speccalc_record("x", "ok", "C", "1", "m")],
    )
    .unwrap();
    let clause = ClauseRef {
        code: "C".into(),
        clause: "1".into(),
        version: "2017".into(),
        text: "".into(),
    };
    let lines = report.lines(
        &|_| clause.where_text(),
        "合计 1 条，阻断 0 条（ok=1 rejected=0）",
    );
    assert_eq!(
        lines,
        vec![
            "speccalc :: steel-member 0.1.0 :: a.json",
            "[ok] x — m :: C 1（2017）",
            "合计 1 条，阻断 0 条（ok=1 rejected=0）",
        ]
    );
}

// ---------------------------------------------------------------------------
// Basis
// ---------------------------------------------------------------------------
fn clause_pack() -> Basis {
    let data = json::parse(
        r#"{"version": "v1", "clauses": [
            {"code": "GB 50017-2017", "clause": "11.2.2", "version": "2017", "text": "角焊缝的强度应按有效截面计算。"},
            {"code": "GB 50017-2017", "clause": "11.2.1", "version": "2017", "text": "对接焊缝"}
        ]}"#,
    )
    .unwrap();
    Basis::from_clauses_json(&data).unwrap()
}

#[test]
fn clause_basis_lookup_and_missing() {
    let basis = clause_pack();
    assert_eq!(basis.version(), "v1");
    assert_eq!(basis.len(), 2);
    let r = basis.clause_ref("GB 50017-2017", "11.2.2").unwrap();
    assert_eq!(r.id_suffix(), "GB 50017-2017:11.2.2");
    assert_eq!(r.where_text(), "GB 50017-2017 11.2.2（2017）");
    let err = basis.clause_ref("GB 50017-2017", "9.9.9").unwrap_err();
    assert_eq!(err.exit_code(), EXIT_CONTRACT);
    assert_eq!(err.name, "ClauseMissing");
    assert_eq!(err.message, "条文库 v1 无此条款：GB 50017-2017 9.9.9");
    assert_eq!(
        basis.clause_keys(),
        vec!["GB 50017-2017 11.2.1", "GB 50017-2017 11.2.2"]
    );
    // empty basis (what --basis absent produces) has version "0"
    let empty = Basis::empty();
    assert_eq!(empty.version(), "0");
    assert_eq!(
        empty
            .clause_ref("GB 50017-2017", "11.2.2")
            .unwrap_err()
            .message,
        "条文库 0 无此条款：GB 50017-2017 11.2.2"
    );
}

#[test]
fn clause_basis_validation_messages() {
    let err = |src: &str| Basis::from_clauses_json(&json::parse(src).unwrap()).unwrap_err();
    assert_eq!(
        err(r#"{"clauses": []}"#).message,
        "条文库版本为空（依据包版本缺失）"
    );
    assert_eq!(
        err(r#"{"version": " ", "clauses": []}"#).message,
        "条文库版本为空（依据包版本缺失）"
    );
    assert_eq!(
        err(r#"{"version": "v", "clauses": {}}"#).message,
        "clauses 必须是数组"
    );
    assert_eq!(
        err(r#"{"version": "v", "clauses": [{"clause": "1", "version": "2017"}]}"#).message,
        "条款字段为空：code"
    );
    assert_eq!(
        err(r#"{"version": "v", "clauses": [{"code": "C", "version": "2017"}]}"#).message,
        "条款字段为空：clause"
    );
    assert_eq!(
        err(r#"{"version": "v", "clauses": [{"code": "C", "clause": "1"}]}"#).message,
        "条款字段为空：version"
    );
    assert_eq!(
        err(r#"{"version": "v", "clauses": [{"code": "C", "clause": "1", "version": "2017"}, {"code": "C", "clause": "1", "version": "2018"}]}"#).message,
        "条款重复：C 1"
    );
    // absent "clauses" behaves like [] ; "text" defaults to ""
    let ok = Basis::from_clauses_json(&json::parse(r#"{"version": "v"}"#).unwrap()).unwrap();
    assert_eq!(ok.len(), 0);
}

#[test]
fn rule_basis_inherits_pack_version() {
    let data = json::parse(
        r#"{"version": "pack-1", "rules": [
            {"rule_id": "r1", "title": "t", "source": "s", "text": "quote"},
            {"rule_id": "r2", "version": "own-9", "source": "s2"}
        ]}"#,
    )
    .unwrap();
    let basis = Basis::from_rules_json(&data).unwrap();
    let r1 = basis.rule_ref("r1").unwrap();
    assert_eq!(r1.rule_version, "pack-1");
    assert_eq!(r1.quote, "quote");
    assert_eq!(
        r1.to_fields()
            .iter()
            .map(|(k, _)| k.as_str())
            .collect::<Vec<_>>(),
        vec!["rule_id", "rule_version", "source", "quote"]
    );
    assert_eq!(basis.rule_ref("r2").unwrap().rule_version, "own-9");
    let missing = basis.rule_ref("r3").unwrap_err();
    assert_eq!(missing.name, "RuleMissing");
    assert_eq!(missing.message, "规则包 pack-1 无此规则：r3");
    assert_eq!(missing.exit_code(), EXIT_CONTRACT);
    let err = Basis::from_rules_json(&json::parse(r#"{"rules": []}"#).unwrap()).unwrap_err();
    assert_eq!(err.message, "规则包版本为空（依据包版本缺失）");
    let err = Basis::from_rules_json(&json::parse(r#"{"version": "v", "rules": {}}"#).unwrap())
        .unwrap_err();
    assert_eq!(err.message, "rules 必须是数组");
}

// ---------------------------------------------------------------------------
// Registry
// ---------------------------------------------------------------------------
fn dummy_eval(_s: &JsonValue, _b: &Basis) -> Result<Vec<Record>, OrganError> {
    Ok(vec![])
}

#[test]
fn registry_register_get_list() {
    let mut reg = Registry::new();
    reg.register(Pack::new("zeta", "1", "最后", &["a"], dummy_eval).unwrap())
        .unwrap();
    reg.register(Pack::new("alpha", "0.1.0", "第一", &["x", "y"], dummy_eval).unwrap())
        .unwrap();
    assert_eq!(reg.slugs(), vec!["alpha", "zeta"]);
    assert_eq!(reg.get("alpha").unwrap().input_fields, vec!["x", "y"]);
    let missing = reg.get("nope").unwrap_err();
    assert_eq!(missing.name, "PackMissing");
    assert_eq!(missing.message, "未注册的器官：nope");
    assert_eq!(missing.exit_code(), EXIT_CONTRACT);
    let dup = reg
        .register(Pack::new("zeta", "1", "dup", &["a"], dummy_eval).unwrap())
        .unwrap_err();
    assert_eq!(dup, "器官重复注册：zeta");
    assert_eq!(
        reg.list_json().to_python_compact(),
        r#"[{"slug":"alpha","version":"0.1.0","summary":"第一","input_fields":["x","y"]},{"slug":"zeta","version":"1","summary":"最后","input_fields":["a"]}]"#
    );
    assert_eq!(
        reg.list_lines()[0],
        "alpha                        0.1.0      第一"
    );
    assert_eq!(Registry::new().list_lines(), vec!["（未注册任何器官）"]);
}

#[test]
fn pack_validation() {
    assert_eq!(
        Pack::new("Bad_Slug", "1", "s", &["a"], dummy_eval).unwrap_err(),
        "器官 slug 非法（要求 ^[a-z][a-z0-9-]*$）：'Bad_Slug'"
    );
    assert_eq!(
        Pack::new("ok", " ", "s", &["a"], dummy_eval).unwrap_err(),
        "器官字段为空：version"
    );
    assert_eq!(
        Pack::new("ok", "1", "", &["a"], dummy_eval).unwrap_err(),
        "器官字段为空：summary"
    );
    assert_eq!(
        Pack::new("ok", "1", "s", &[], dummy_eval).unwrap_err(),
        "器官 ok 未声明输入字段"
    );
}

// ---------------------------------------------------------------------------
// CLI / exit codes
// ---------------------------------------------------------------------------
#[test]
fn cli_parses_options_flags_and_positionals() {
    let argv: Vec<String> = [
        "check",
        "steel-member",
        "--input",
        "-",
        "--basis=foo.json",
        "--json",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let args = ParsedArgs::parse(&argv, &["--input", "--basis"], &["--json"]).unwrap();
    assert_eq!(args.positional(0), Some("check"));
    assert_eq!(args.positional(1), Some("steel-member"));
    assert_eq!(args.value("--input"), Some("-"));
    assert_eq!(args.value("--basis"), Some("foo.json"));
    assert!(args.flag("--json"));
    assert!(!args.flag("--nope"));
    let err = ParsedArgs::parse(&["--input".to_string()], &["--input"], &[]).unwrap_err();
    assert_eq!(err.exit_code(), EXIT_INPUT);
    assert!(err.message.contains("expected one argument"));
    let err = ParsedArgs::parse(&["--what".to_string()], &[], &[]).unwrap_err();
    assert!(err.message.contains("unrecognized arguments: --what"));
}

#[test]
fn error_rendering_matches_legacy_cli() {
    let style = ErrorStyle::standard();
    assert_eq!(
        OrganError::value_error("坏输入").render(&style),
        "输入不合法：坏输入"
    );
    assert_eq!(
        OrganError::contract_error("契约").render(&style),
        "ContractError: 契约"
    );
    assert_eq!(
        OrganError::clause_missing("x").render(&style),
        "ClauseMissing: x"
    );
    assert_eq!(
        OrganError::pack_missing("x").render(&style),
        "PackMissing: x"
    );
    assert_eq!(OrganError::value_error("x").exit_code(), 2);
    assert_eq!(OrganError::contract_error("x").exit_code(), 3);
    assert_eq!(EXIT_OK, 0);
    assert_eq!(EXIT_BLOCKED, 1);
    assert_eq!(EXIT_CONTRACT, 3);
}

#[test]
fn crlf_translation_matches_python_text_mode() {
    let translated = crlf_translate(b"a\nb\n");
    if cfg!(windows) {
        assert_eq!(translated, b"a\r\nb\r\n");
    } else {
        assert_eq!(translated, b"a\nb\n");
    }
}

// ---------------------------------------------------------------------------
// Python-compatible helpers
// ---------------------------------------------------------------------------
#[test]
fn number_helpers_match_python() {
    assert_eq!(py_format_fixed(1.1160714285714286, 4), "1.1161");
    assert_eq!(py_format_fixed(400000.0, 4), "400000.0000");
    assert_eq!(py_strip_fixed4(400000.0), "400000");
    assert_eq!(py_strip_fixed4(-0.0), "-0");
    assert_eq!(py_strip_fixed4(358400.0), "358400");
    assert_eq!(py_strip_fixed4(0.0), "0");
    assert_eq!(py_round(314.1592645, 6), 314.159265);
    assert_eq!(py_round(2.675, 2), 2.67);
    assert_eq!(py_round(5.6, 6), 5.6);
    assert_eq!(py_round(2240.0, 6), 2240.0);
}

#[test]
fn json_value_python_semantics() {
    let doc = json::parse(
        r#"{"s": "verified", "n": 0, "e": "", "l": [], "o": {}, "t": true, "z": null}"#,
    )
    .unwrap();
    assert!(doc.get("s").unwrap().truthy());
    assert!(!doc.get("n").unwrap().truthy());
    assert!(!doc.get("e").unwrap().truthy());
    assert!(!doc.get("l").unwrap().truthy());
    assert!(!doc.get("o").unwrap().truthy());
    assert!(doc.get("t").unwrap().truthy());
    assert!(!doc.get("z").unwrap().truthy());
    assert_eq!(doc.get("z").unwrap().py_repr(), "None");
    assert_eq!(doc.get("t").unwrap().py_repr(), "True");
    assert_eq!(JsonValue::str("pending").py_repr(), "'pending'");
    assert_eq!(JsonValue::Float(1.5).py_repr(), "1.5");
    assert_eq!(JsonValue::Float(f64::NAN).py_repr(), "nan");
    assert_eq!(json::py_str(&JsonValue::Bool(true)), "True");
    assert_eq!(json::py_str(&JsonValue::Int(2017)), "2017");
    assert_eq!(json::py_str(&JsonValue::Float(5.0)), "5.0");
}

#[test]
fn report_options_can_disable_sort_and_basis_rule() {
    let opts = ReportOptions {
        verdicts: SPECCALC,
        require_basis_for_blocking: false,
        no_basis_blocking_msg: "x",
        sort: None,
        header_label: "计算书",
        duplicate_prefix: "计算书 id 冲突（同一计算项命中同一条款两次）",
    };
    let records = vec![
        speccalc_record("b", "ok", "c", "2", "m"),
        speccalc_record("a", "ok", "c", "1", "m"),
    ];
    let report = Report::with_options("p", "o", "1", "s", records, opts).unwrap();
    assert_eq!(
        report
            .records
            .iter()
            .map(|r| r.key.as_str())
            .collect::<Vec<_>>(),
        vec!["b", "a"]
    );
}
