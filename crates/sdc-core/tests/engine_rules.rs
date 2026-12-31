//! Engine, rules, checklist, report, parse, synth, bench, selfcheck and suite
//! tests ported from the legacy pytest suite.

mod common;

use common::*;
use organ_core::json::JsonValue;
use sdc_core::bench;
use sdc_core::checklist;
use sdc_core::commands;
use sdc_core::engine;
use sdc_core::expr;
use sdc_core::kb::{load_kb, KB};
use sdc_core::parse;
use sdc_core::report;
use sdc_core::rules;
use sdc_core::selfcheck;
use sdc_core::suite;
use sdc_core::synth;
use sdc_core::util::py_str_value;
use sdc_core::DISCLAIMER;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

fn s(v: &str) -> JsonValue {
    JsonValue::str(v)
}
fn fl(v: f64) -> JsonValue {
    JsonValue::float(v)
}
fn arr(items: Vec<JsonValue>) -> JsonValue {
    JsonValue::arr(items)
}
fn obj(pairs: Vec<(&str, JsonValue)>) -> JsonValue {
    JsonValue::obj(pairs)
}

fn env_of(pairs: &[(&str, f64)]) -> BTreeMap<String, f64> {
    pairs.iter().map(|(k, v)| ((*k).to_string(), *v)).collect()
}

fn approx(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

fn paras_str(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

// ---------------------------------------------------------------------------
// fixture parameter cards (mirror legacy tests/_helpers.py)
// ---------------------------------------------------------------------------

fn card_a1() -> JsonValue {
    obj(vec![
        ("case_id", s("CARD-A1")),
        ("module", s("butt_weld")),
        ("steel_grade", s("Q235")),
        ("thickness_group", s("t<=16")),
        ("weld_quality_class", s("二级")),
        ("weld_type", s("直缝")),
        ("groove_form", s("全熔透")),
        ("has_opening_gap", JsonValue::Bool(true)),
        ("b", fl(100.0)),
        ("t", fl(10.0)),
        ("l_w", fl(100.0)),
        ("forces", obj(vec![("N", fl(100000.0)), ("V", fl(0.0))])),
        ("units", obj(vec![("force", s("N")), ("length", s("mm"))])),
    ])
}

fn card_a2() -> JsonValue {
    obj(vec![
        ("case_id", s("CARD-A2")),
        ("module", s("fillet_weld")),
        ("steel_grade", s("Q235")),
        ("thickness_group", s("t<=16")),
        ("load_direction", s("侧面")),
        ("h_f", fl(10.0)),
        ("l_w", fl(100.0)),
        ("n_welds", JsonValue::int(2)),
        ("t_min", fl(10.0)),
        ("forces", obj(vec![("N", fl(100000.0))])),
        ("units", obj(vec![("force", s("N")), ("length", s("mm"))])),
    ])
}

fn card_a3() -> JsonValue {
    obj(vec![
        ("case_id", s("CARD-A3")),
        ("module", s("bolt_normal")),
        ("steel_grade", s("Q235")),
        ("thickness_group", s("t<=16")),
        ("bolt_grade", s("4.6")),
        ("bolt_type", s("C级")),
        ("load_state", s("受剪")),
        ("d", fl(20.0)),
        ("d_0", fl(21.5)),
        ("sum_t", fl(10.0)),
        ("bolt_count", JsonValue::int(5)),
        (
            "group",
            obj(vec![
                ("n_x", JsonValue::int(1)),
                ("n_y", JsonValue::int(5)),
                ("pitch", fl(80.0)),
            ]),
        ),
        ("forces", obj(vec![("V", fl(100000.0))])),
        ("units", obj(vec![("force", s("N")), ("length", s("mm"))])),
    ])
}

fn card_a4() -> JsonValue {
    obj(vec![
        ("case_id", s("CARD-A4")),
        ("module", s("bolt_hsb_friction")),
        ("steel_grade", s("Q235")),
        ("thickness_group", s("t<=16")),
        ("bolt_grade", s("10.9")),
        ("surface_treatment", s("喷砂")),
        ("hole_type", s("标准孔")),
        ("load_state", s("受剪")),
        ("connection_type", s("摩擦型")),
        ("n_f", JsonValue::int(2)),
        ("bolt_count", JsonValue::int(4)),
        (
            "group",
            obj(vec![
                ("n_x", JsonValue::int(2)),
                ("n_y", JsonValue::int(2)),
                ("pitch", fl(80.0)),
            ]),
        ),
        ("forces", obj(vec![("V", fl(80000.0))])),
        ("units", obj(vec![("force", s("N")), ("length", s("mm"))])),
    ])
}

fn card_a5() -> JsonValue {
    obj(vec![
        ("case_id", s("CARD-A5")),
        ("module", s("column_buckling")),
        ("steel_grade", s("Q345")),
        ("thickness_group", s("t<=16")),
        ("section", s("双轴对称工字形（夹具）")),
        ("section_class", s("b")),
        ("l_0x", fl(1000.0)),
        ("l_0y", fl(800.0)),
        ("A", fl(1000.0)),
        ("i_x", fl(50.0)),
        ("i_y", fl(40.0)),
        ("forces", obj(vec![("N", fl(97000.0))])),
        (
            "units",
            obj(vec![
                ("force", s("N")),
                ("length", s("mm")),
                ("area", s("mm2")),
            ]),
        ),
    ])
}

fn with_field(mut card: JsonValue, key: &str, value: JsonValue) -> JsonValue {
    card.set(key, value);
    card
}

fn with_force(mut card: JsonValue, name: &str, value: f64) -> JsonValue {
    if let JsonValue::Object(pairs) = &mut card {
        for (k, v) in pairs.iter_mut() {
            if k == "forces" {
                v.set(name, fl(value));
            }
        }
    }
    card
}

fn set_expected_ratio(rec: &mut JsonValue, ratio: f64) {
    if let JsonValue::Object(pairs) = rec {
        for (k, v) in pairs.iter_mut() {
            if k == "expected" {
                v.set("ratio", fl(ratio));
            }
        }
    }
}

fn fixture_kb() -> KB {
    load_kb(&fixtures_dir("kb"))
}

fn data_kb() -> KB {
    load_kb(&data_dir())
}

// ---------------------------------------------------------------------------
// expression evaluator
// ---------------------------------------------------------------------------

#[test]
fn expr_derivation_plan_shape() {
    let plan = expr::build_plan("h_e = 0.7*h_f", "F-TEST").unwrap();
    assert_eq!(plan.kind, "derivation");
    assert_eq!(plan.target.as_deref(), Some("h_e"));
    assert_eq!(plan.names, vec!["h_f".to_string()]);
}

#[test]
fn expr_check_ratio_is_demand_over_capacity() {
    let plan = expr::build_plan("N/(h_e*l_w) <= beta_f*f_f_w", "F-TEST").unwrap();
    assert_eq!(plan.kind, "check");
    assert_eq!(plan.op.as_deref(), Some("<="));
    let env = env_of(&[
        ("N", 100000.0),
        ("h_e", 7.0),
        ("l_w", 200.0),
        ("beta_f", 1.2),
        ("f_f_w", 100.0),
    ]);
    let demand = expr::evaluate(&plan.left, &env, "F-TEST").unwrap();
    let capacity = expr::evaluate(plan.right.as_ref().unwrap(), &env, "F-TEST").unwrap();
    assert!(approx(demand, 71.42857142857143), "{}", demand);
    assert!(approx(capacity, 120.0), "{}", capacity);
}

#[test]
fn expr_reversed_comparison_still_demand_over_capacity() {
    let plan = expr::build_plan("k*n_f*mu*P >= N_v_bolt", "F-TEST").unwrap();
    assert_eq!(plan.op.as_deref(), Some(">="));
    let env = env_of(&[
        ("k", 1.0),
        ("n_f", 2.0),
        ("mu", 0.4),
        ("P", 60000.0),
        ("N_v_bolt", 20000.0),
    ]);
    let demand = expr::evaluate(&plan.left, &env, "F-TEST").unwrap();
    let capacity = expr::evaluate(plan.right.as_ref().unwrap(), &env, "F-TEST").unwrap();
    assert!(approx(demand, 20000.0), "{}", demand);
    assert!(approx(capacity, 48000.0), "{}", capacity);
    assert_eq!(
        plan.names,
        vec!["N_v_bolt", "P", "k", "mu", "n_f"]
            .into_iter()
            .map(|x| x.to_string())
            .collect::<Vec<_>>()
    );
}

#[test]
fn expr_bound_expression_entry_point() {
    let (node, names) = expr::parse_expression("1.5*sqrt(t_min)", "FX:limits").unwrap();
    assert_eq!(names, vec!["t_min".to_string()]);
    let value = expr::evaluate(&node, &env_of(&[("t_min", 40.0)]), "FX:limits").unwrap();
    assert!(approx(value, 9.486832980505138), "{}", value);
    assert!(expr::parse_expression("h_f >= 1.5*sqrt(t_min)", "FX:limits").is_err());
}

#[test]
fn expr_functions_and_constants_allowed() {
    let plan = expr::build_plan("lambda = max(l_0x/i_x, l_0y/i_y)", "F-TEST").unwrap();
    let value = expr::evaluate(
        &plan.left,
        &env_of(&[
            ("l_0x", 1000.0),
            ("i_x", 50.0),
            ("l_0y", 800.0),
            ("i_y", 40.0),
        ]),
        "F-TEST",
    )
    .unwrap();
    assert!(approx(value, 20.0), "{}", value);
    let area = expr::build_plan("A_s = pi*d*d/4", "F-TEST").unwrap();
    let value = expr::evaluate(&area.left, &env_of(&[("d", 20.0)]), "F-TEST").unwrap();
    assert!(approx(value, 314.1592653589793), "{}", value);
}

#[test]
fn expr_rejected_structures() {
    for bad in [
        "N <= f; import os",
        "x <= y <= z",
        "x < y",
        "x == y",
        "h_e = 0.7*h_f = 1",
        "= 0.7*h_f",
        "lambda n <= 0.215",
    ] {
        assert!(expr::build_plan(bad, "F-TEST").is_err(), "{}", bad);
    }
}

#[test]
fn expr_rejected_leaves() {
    for bad in [
        "__import__('os').system('x') <= 1",
        "N.__class__ <= 1",
        "a[0] <= b",
        "N <= (f for f in [])",
    ] {
        let env = env_of(&[("N", 1.0), ("a", 2.0), ("f", 3.0), ("x", 4.0), ("y", 5.0)]);
        let rejected = match expr::build_plan(bad, "F-TEST") {
            Err(_) => true,
            Ok(plan) => {
                expr::evaluate(&plan.left, &env, "F-TEST").is_err()
                    || plan
                        .right
                        .as_ref()
                        .map(|r| expr::evaluate(r, &env, "F-TEST").is_err())
                        .unwrap_or(false)
            }
        };
        assert!(rejected, "{}", bad);
    }
}

#[test]
fn expr_evaluation_errors() {
    let plan = expr::build_plan("N <= f", "F-TEST").unwrap();
    assert!(expr::evaluate(&plan.left, &env_of(&[("f", 2.0)]), "F-TEST").is_err());
    let plan = expr::build_plan("V/A_w <= f_v_w", "F-TEST").unwrap();
    assert!(expr::evaluate(
        &plan.left,
        &env_of(&[("V", 1.0), ("A_w", 0.0), ("f_v_w", 1.0)]),
        "F-TEST"
    )
    .is_err());
    let plan = expr::build_plan("10**1000 <= f", "F-TEST").unwrap();
    assert!(expr::evaluate(&plan.left, &env_of(&[("f", 1.0)]), "F-TEST").is_err());
    let plan = expr::build_plan("True <= f", "F-TEST").unwrap();
    assert!(expr::evaluate(&plan.left, &env_of(&[("f", 1.0)]), "F-TEST").is_err());
}

#[test]
fn expr_empty_is_refused_not_defaulted() {
    for bad in ["", "   "] {
        assert!(expr::build_plan(bad, "F-TEST").is_err(), "{:?}", bad);
    }
}

// ---------------------------------------------------------------------------
// engine on verified fixture KB
// ---------------------------------------------------------------------------

fn ratio_of(result: &JsonValue) -> f64 {
    result.get("ratio").and_then(|v| v.as_f64()).expect("ratio")
}

#[test]
fn fixture_cards_produce_expected_ratios() {
    let kb = fixture_kb();
    let cases: Vec<(JsonValue, f64)> = vec![
        (card_a1(), 0.625),
        (card_a2(), 0.7142857142857143),
        (card_a3(), 0.707355302630646),
        (card_a4(), 0.4166666666666667),
        (card_a5(), 0.5),
    ];
    for (card, want) in cases {
        let result = engine::run_case(&kb, &card).unwrap();
        assert_eq!(
            result.get("conclusion").and_then(|v| v.as_str()),
            Some("satisfied"),
            "{}",
            card.to_python_compact()
        );
        assert!(
            (ratio_of(&result) - want).abs() < 1e-9,
            "ratio {} want {}",
            ratio_of(&result),
            want
        );
        assert_eq!(engine::result_exit_code(&result), 0);
        assert!(
            result
                .get("steps")
                .and_then(|v| v.as_array())
                .map(|a| !a.is_empty())
                .unwrap_or(false),
            "steps empty for {}",
            card.to_python_compact()
        );
        assert!(result
            .get("basis")
            .and_then(|v| v.as_array())
            .map(|a| !a.is_empty())
            .unwrap_or(false));
    }
}

#[test]
fn conclusion_thresholds_follow_k2() {
    let kb = fixture_kb();
    let res = engine::run_case(&kb, &with_force(card_a2(), "N", 135800.0)).unwrap();
    assert_eq!(
        res.get("conclusion").and_then(|v| v.as_str()),
        Some("need_adjust")
    );
    assert!(approx(ratio_of(&res), 0.97), "{}", ratio_of(&res));
    let res = engine::run_case(&kb, &with_force(card_a2(), "N", 200000.0)).unwrap();
    assert_eq!(
        res.get("conclusion").and_then(|v| v.as_str()),
        Some("unsatisfied")
    );
    assert!(ratio_of(&res) > 1.4, "{}", ratio_of(&res));
}

#[test]
fn unit_variant_gives_same_ratio() {
    let kb = fixture_kb();
    let base = engine::run_case(&kb, &card_a2()).unwrap();
    let variant = obj(vec![
        ("case_id", s("CARD-A2-UNITS")),
        ("module", s("fillet_weld")),
        ("steel_grade", s("Q235")),
        ("thickness_group", s("t<=16")),
        ("load_direction", s("侧面")),
        ("h_f", fl(1.0)),
        ("l_w", fl(10.0)),
        ("n_welds", JsonValue::int(2)),
        ("t_min", fl(1.0)),
        ("forces", obj(vec![("N", fl(100.0))])),
        ("units", obj(vec![("force", s("kN")), ("length", s("cm"))])),
    ]);
    let res = engine::run_case(&kb, &variant).unwrap();
    assert_eq!(res.get("conclusion"), base.get("conclusion"));
    assert!(approx(ratio_of(&res), ratio_of(&base)));
}

fn assert_input_error(kb: &KB, card: &JsonValue, needle: &str) {
    let err = engine::run_case(kb, card).unwrap_err();
    assert_eq!(err.code, 2, "{}", err.message);
    assert!(
        err.message.contains(needle),
        "{} not in {}",
        needle,
        err.message
    );
}

#[test]
fn invalid_cards_are_input_errors_exit_2() {
    let kb = fixture_kb();
    assert_input_error(
        &kb,
        &with_field(card_a2(), "steel_grade", s("Q999")),
        "输入词表",
    );
    assert_input_error(&kb, &with_field(card_a2(), "beta_f", fl(1.2)), "属数据侧量");
    assert_input_error(
        &kb,
        &with_field(
            card_a2(),
            "forces",
            obj(vec![("N", fl(100000.0)), ("Z", fl(1.0))]),
        ),
        "未知分量",
    );
    let mut missing = card_a2();
    remove_field(&mut missing, "h_f");
    assert_input_error(&kb, &missing, "缺少必填槽位");
    assert_input_error(
        &kb,
        &with_field(
            card_a3(),
            "group",
            obj(vec![
                ("n_x", JsonValue::int(1)),
                ("n_x2", JsonValue::int(2)),
            ]),
        ),
        "未知键",
    );
}

#[test]
fn lambda_out_of_table_range_is_degraded_exit_1() {
    let kb = fixture_kb();
    let card = with_field(card_a5(), "i_y", fl(2.0));
    let err = engine::run_case(&kb, &card).unwrap_err();
    assert_eq!(err.code, 1);
    assert!(err.message.contains("禁止外推"), "{}", err.message);
    let (res, code, msg) = commands::run_card_command(&fixtures_dir("kb"), &card, None);
    assert!(res.is_none());
    assert_eq!(code, 1);
    assert!(msg.contains("禁止外推"), "{}", msg);
    assert!(msg.contains("免责声明"), "{}", msg);
}

#[test]
fn repo_data_blocks_and_produces_no_numbers() {
    let kb = data_kb();
    let card = read_json(
        Path::new(&data_dir())
            .join("examples")
            .join("A2-fillet-weld.json"),
    );
    let result = engine::run_case(&kb, &card).unwrap();
    assert_eq!(
        result.get("conclusion").and_then(|v| v.as_str()),
        Some("blocked")
    );
    assert!(result.get("ratio").map(|v| v.is_null()).unwrap_or(false));
    assert_eq!(
        result
            .get("steps")
            .and_then(|v| v.as_array())
            .map(|a| a.len()),
        Some(0)
    );
    assert!(!result
        .get("blocked")
        .and_then(|v| v.as_array())
        .unwrap_or(&[])
        .is_empty());
    assert_eq!(engine::result_exit_code(&result), 1);
    let text = engine::render_result(&result);
    assert!(text.contains("拒算依据"));
    assert!(text.contains("status=located"));
    assert!(text.contains("免责声明"));
}

#[test]
fn command_layer_maps_errors_and_module_mismatch() {
    let data = data_dir();
    let (res, code, err) = commands::run_card_command(
        &data,
        &with_field(card_a2(), "steel_grade", s("Q999")),
        None,
    );
    assert!(res.is_none());
    assert_eq!(code, 2);
    assert!(err.contains("输入词表"), "{}", err);
    let a2_example = read_json(
        Path::new(&data)
            .join("examples")
            .join("A2-fillet-weld.json"),
    );
    let (res, code, err) = commands::run_card_command(&data, &a2_example, Some("butt_weld"));
    assert!(res.is_none());
    assert_eq!(code, 2);
    assert!(err.contains("不一致"), "{}", err);
    let (res, code, err) = commands::run_case_command(&data, "nope/missing.json", None);
    assert!(res.is_none());
    assert_eq!(code, 2);
    assert!(err.contains("参数卡读取失败"), "{}", err);
}

#[test]
fn lookup_supports_group_and_linear_interpolation() {
    let kb = fixture_kb();
    let mut axes = BTreeMap::new();
    axes.insert("weld_quality_class".to_string(), s("三级"));
    let env = BTreeMap::new();
    let row = engine::lookup(&kb, "FX-T-WELD", &axes, &env)
        .unwrap()
        .unwrap();
    assert!(approx(row["f_t_w"], 115.0));
    assert!(approx(row["f_v_w"], 80.0));

    let axes = BTreeMap::new();
    let row = engine::lookup(&kb, "FX-T-PHI", &axes, &env_of(&[("lambda", 30.0)]))
        .unwrap()
        .unwrap();
    assert!(approx(row["phi"], 0.945), "{}", row["phi"]);

    let err = engine::lookup(&kb, "FX-T-PHI", &axes, &env_of(&[("lambda", 500.0)])).unwrap_err();
    assert!(err.message.contains("禁止外推"), "{}", err.message);
}

// ---------------------------------------------------------------------------
// rules engine
// ---------------------------------------------------------------------------

fn finding_by_rule<'a>(report: &'a JsonValue, rule_id: &str) -> Option<&'a JsonValue> {
    report
        .get("findings")?
        .as_array()?
        .iter()
        .find(|f| f.get("rule_id").and_then(|v| v.as_str()) == Some(rule_id))
}

#[test]
fn gate_matrix_matches_plan_table() {
    assert_eq!(
        rules::level_for("consistency", "missing", "located"),
        Some("abnormal")
    );
    assert_eq!(
        rules::level_for("presence", "missing", "located"),
        Some("suspicious")
    );
    assert_eq!(
        rules::level_for("limit", "missing", "located"),
        Some("suspicious")
    );
    assert_eq!(rules::level_for("limit", "missing", "pending"), None);
    assert_eq!(
        rules::level_for("presence", "missing", "pending"),
        Some("suspicious")
    );
    assert_eq!(
        rules::level_for("consistency", "missing", "verified"),
        Some("abnormal")
    );
    assert_eq!(rules::level_for("construct", "missing", "pending"), None);
    assert_eq!(
        rules::level_for("construct", "mismatch", "located"),
        Some("suspicious")
    );
    assert_eq!(rules::level_for("cross_param", "missing", "pending"), None);
    assert_eq!(
        rules::level_for("limit", "mismatch", "verified"),
        Some("abnormal")
    );
    assert_eq!(
        rules::level_for("limit", "ambiguous", "verified"),
        Some("suspicious")
    );
    assert_eq!(rules::level_for("presence", "none", "verified"), None);
    assert_eq!(
        rules::level_for("unknown_type", "missing", "verified"),
        None
    );
}

#[test]
fn effective_status_is_min_of_rule_and_basis() {
    let kb = load_kb(&fixtures_dir("rules_kb"));
    let rule_list = kb.records.get("rule").unwrap();
    let capped = rule_list
        .iter()
        .find(|r| r.get("id").and_then(|v| v.as_str()) == Some("FX-R-HF-CAPPED"))
        .unwrap();
    let (status, detail) = rules::effective_status(&kb, capped);
    assert_eq!(status, "located");
    assert!(
        detail.iter().any(|d| d == "FX-C-LOC=located"),
        "{:?}",
        detail
    );
    let honest = rule_list
        .iter()
        .find(|r| r.get("id").and_then(|v| v.as_str()) == Some("FX-R-HF-VERIFIED"))
        .unwrap();
    assert_eq!(rules::effective_status(&kb, honest).0, "verified");
    let missing = obj(vec![
        ("status", s("verified")),
        (
            "basis",
            arr(vec![obj(vec![
                ("clause_id", s("不存在")),
                ("gist", s("x")),
            ])]),
        ),
    ]);
    let (status, detail) = rules::effective_status(&kb, &missing);
    assert_eq!(status, "pending");
    assert_eq!(detail, vec!["不存在=missing".to_string()]);
}

#[test]
fn fixture_verified_rules_emit_abnormal_and_cap_located() {
    let kb = load_kb(&fixtures_dir("rules_kb"));
    let ir = parse::build_ir(&format!("{}/docs/doc_low.txt", fixtures_dir("rules_kb"))).unwrap();
    let report = rules::run_rules(&kb, &ir).unwrap();
    for rule_id in ["FX-R-WELD-ORDINAL", "FX-R-MU-PRESENCE", "FX-R-HF-VERIFIED"] {
        assert_eq!(
            finding_by_rule(&report, rule_id)
                .and_then(|f| f.get("level"))
                .and_then(|v| v.as_str()),
            Some("abnormal"),
            "{}",
            rule_id
        );
    }
    let capped = finding_by_rule(&report, "FX-R-HF-CAPPED").expect("capped finding");
    assert_eq!(
        capped.get("level").and_then(|v| v.as_str()),
        Some("suspicious")
    );
    assert_eq!(
        capped.get("status").and_then(|v| v.as_str()),
        Some("located")
    );
    let counts = report.get("counts").unwrap();
    assert_eq!(counts.get("abnormal").and_then(|v| v.as_i64()), Some(3));
    let mandatory = arr_strs(&report, "mandatory_clause_ids");
    assert!(
        mandatory.iter().any(|m| m == "FX-C-WELD"),
        "{:?}",
        mandatory
    );
}

#[test]
fn fixture_clean_doc_has_no_findings_and_rules_are_byte_stable() {
    let kb = load_kb(&fixtures_dir("rules_kb"));
    let ir = parse::build_ir(&format!("{}/docs/doc_ok.txt", fixtures_dir("rules_kb"))).unwrap();
    let report = rules::run_rules(&kb, &ir).unwrap();
    assert_eq!(
        report
            .get("findings")
            .and_then(|v| v.as_array())
            .map(|a| a.len()),
        Some(0)
    );
    assert_eq!(
        report.get("conclusion").and_then(|v| v.as_str()),
        Some("pass")
    );
    let low = parse::build_ir(&format!("{}/docs/doc_low.txt", fixtures_dir("rules_kb"))).unwrap();
    let first = sdc_core::util::dumps_sorted_compact(&rules::run_rules(&kb, &low).unwrap());
    let second = sdc_core::util::dumps_sorted_compact(&rules::run_rules(&kb, &low).unwrap());
    assert_eq!(first, second);
}

#[test]
fn real_data_rules_never_emit_abnormal_except_consistency() {
    let kb = data_kb();
    let dir = Path::new(&data_dir()).join("synth").join("docx");
    let mut names: Vec<String> = fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names.len(), 24);
    for name in names {
        let ir = parse::build_ir(&dir.join(&name).to_string_lossy()).unwrap();
        let report = rules::run_rules(&kb, &ir).unwrap();
        for f in report.get("findings").and_then(|v| v.as_array()).unwrap() {
            if f.get("level").and_then(|v| v.as_str()) == Some("abnormal") {
                assert_eq!(
                    f.get("check_type").and_then(|v| v.as_str()),
                    Some("consistency"),
                    "{} {}",
                    name,
                    f.to_python_compact()
                );
            }
        }
    }
}

#[test]
fn real_data_threshold_rules_are_disabled_not_guessed() {
    let kb = data_kb();
    let ir = parse::build_ir(&format!("{}/synth/docx/SYNTH-0000.docx", data_dir())).unwrap();
    let report = rules::run_rules(&kb, &ir).unwrap();
    let reasons: BTreeMap<String, String> = report
        .get("not_activated")
        .and_then(|v| v.as_array())
        .unwrap()
        .iter()
        .map(|i| {
            (
                i.get("rule_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                i.get("reason")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
            )
        })
        .collect();
    assert!(
        reasons
            .get("R-WELD-MIN-HF-CONSTRUCT")
            .map(|r| r.contains("限值（min_hf）未核对"))
            .unwrap_or(false),
        "{:?}",
        reasons
    );
    assert!(reasons
        .get("R-FIRE-HOUR-LIMIT")
        .map(|r| r.contains("限值（fire_hour）未核对"))
        .unwrap_or(false));
    assert!(reasons
        .get("R-WELD-CLASS-ORDINAL")
        .map(|r| r.contains("阈值（weld_class）未核对"))
        .unwrap_or(false));
}

#[test]
fn category_isolation_keeps_irrelevant_rules_out() {
    let kb = data_kb();
    let ir = parse::build_ir(&format!("{}/synth/docx/SYNTH-0000.docx", data_dir())).unwrap();
    let report = rules::run_rules(&kb, &ir).unwrap();
    let inactive = report
        .get("not_activated")
        .and_then(|v| v.as_array())
        .unwrap();
    let hit = inactive
        .iter()
        .find(|i| i.get("rule_id").and_then(|v| v.as_str()) == Some("R-HIGH-TEMP-PROTECTION"))
        .expect("rule should be category-isolated");
    assert!(
        hit.get("reason")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .contains("类目隔离"),
        "{:?}",
        hit
    );
}

#[test]
fn findings_tokens_include_also_expect() {
    let report = obj(vec![(
        "findings",
        arr(vec![obj(vec![
            ("rule_id", s("R1")),
            ("also_expect", arr(vec![s("连带")])),
        ])]),
    )]);
    assert_eq!(
        rules::findings_tokens(&report),
        vec!["R1".to_string(), "连带".to_string()]
    );
}

// ---------------------------------------------------------------------------
// checklist
// ---------------------------------------------------------------------------

#[test]
fn checklist_without_ir_is_all_need_human() {
    let kb = data_kb();
    let report = checklist::build_report(&kb, None, None).unwrap();
    assert_eq!(report.get("ir_used").and_then(|v| v.as_bool()), Some(false));
    let summary = report.get("summary").unwrap();
    assert_eq!(summary.get("total").and_then(|v| v.as_i64()), Some(107));
    assert_eq!(
        summary
            .get("chapters_covered")
            .and_then(|v| v.as_array())
            .map(|a| a.len()),
        Some(8)
    );
    assert_eq!(
        summary
            .get("chapters_missing")
            .and_then(|v| v.as_array())
            .map(|a| a.len()),
        Some(0)
    );
    let by = summary.get("by_verdict").unwrap();
    assert_eq!(by.get("need_human").and_then(|v| v.as_i64()), Some(107));
    let text = checklist::render_text(&report);
    assert!(text.contains("未接入 —— 全部条目只能标为待人工确认"));
    assert!(text.contains("条目 107 条，覆盖 8 章"));
    assert!(!text.contains("尚未覆盖的章"));
}

#[test]
fn checklist_with_ir_and_answers() {
    let kb = data_kb();
    let ir = parse::build_ir(&format!("{}/synth/docx/SYNTH-0013.docx", data_dir())).unwrap();
    let report = checklist::build_report(&kb, Some(&ir), None).unwrap();
    assert_eq!(report.get("ir_used").and_then(|v| v.as_bool()), Some(true));
    let by = report.get("summary").unwrap().get("by_verdict").unwrap();
    assert_eq!(by.get("auto_pass").and_then(|v| v.as_i64()), Some(9));
    assert_eq!(by.get("need_human").and_then(|v| v.as_i64()), Some(98));
    let text = checklist::render_text(&report);
    assert!(!text.contains("尚未覆盖的章"));

    let mut answers = BTreeMap::new();
    answers.insert("GB55006-2021:5.1.3".to_string(), s("符合"));
    answers.insert("GB55006-2021:3.0.2".to_string(), s("不适用"));
    let report = checklist::build_report(&kb, Some(&ir), Some(&answers)).unwrap();
    let entries = report.get("entries").and_then(|v| v.as_array()).unwrap();
    let e1 = entries
        .iter()
        .find(|e| e.get("id").and_then(|v| v.as_str()) == Some("GB55006-2021:5.1.3"))
        .expect("answer target entry");
    assert_eq!(
        e1.get("verdict").and_then(|v| v.as_str()),
        Some("human_pass")
    );
    assert_eq!(
        e1.get("human_answer").and_then(|v| v.as_str()),
        Some("符合")
    );
    assert!(e1
        .get("verdict_label")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .contains("（人工答复：符合）"));
    let e2 = entries
        .iter()
        .find(|e| e.get("id").and_then(|v| v.as_str()) == Some("GB55006-2021:3.0.2"))
        .expect("second answer entry");
    assert_eq!(
        e2.get("verdict").and_then(|v| v.as_str()),
        Some("not_applicable")
    );
    for e in entries {
        let auto_level = e
            .get("auto")
            .and_then(|a| a.get("level"))
            .and_then(|v| v.as_str());
        if e.get("verdict").and_then(|v| v.as_str()) == Some("auto_flag")
            && auto_level == Some("abnormal")
        {
            assert_ne!(e.get("status").and_then(|v| v.as_str()), Some("located"));
        }
    }
}

// ---------------------------------------------------------------------------
// report / docx
// ---------------------------------------------------------------------------

fn sample_bodies() -> BTreeMap<String, Vec<String>> {
    let kb = data_kb();
    let card = read_json(
        Path::new(&data_dir())
            .join("examples")
            .join("A2-fillet-weld.json"),
    );
    let result = engine::run_case(&kb, &card).unwrap();
    let ir = parse::build_ir(&format!("{}/synth/docx/SYNTH-0013.docx", data_dir())).unwrap();
    let rules_report = rules::run_rules(&kb, &ir).unwrap();
    let cl = checklist::build_report(&kb, Some(&ir), None).unwrap();
    let mut out = BTreeMap::new();
    out.insert(
        "验算书".to_string(),
        report::result_body(&result, "data/examples/A2-fillet-weld.json"),
    );
    out.insert("核查清单".to_string(), report::check_body(&rules_report));
    out.insert(
        "检查单".to_string(),
        report::checklist_body(&cl, "x/SYNTH-0013.ir.json"),
    );
    out
}

#[test]
fn exports_are_deterministic_clean_and_without_identity() {
    let bodies = sample_bodies();
    let markers: Vec<String> = ["USERNAME", "USER", "USERPROFILE"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .filter(|v| !v.is_empty())
        .collect();
    for (name, body) in &bodies {
        let a = report::docx_bytes(body);
        let b = report::docx_bytes(body);
        assert_eq!(a, b, "{}", name);
        assert!(
            report::find_external_refs(&a).unwrap().is_empty(),
            "{}",
            name
        );
        let visible = report::body_text(&a).unwrap();
        assert!(visible.contains(DISCLAIMER), "{}", name);
        let meta = report::metadata_values(&a).unwrap();
        assert_eq!(
            meta.get("creator").and_then(|v| v.as_str()),
            Some(report::REPORT_PLACEHOLDER)
        );
        assert_eq!(
            meta.get("lastModifiedBy").and_then(|v| v.as_str()),
            Some(report::REPORT_PLACEHOLDER)
        );
        assert_eq!(
            meta.get("Application").and_then(|v| v.as_str()),
            Some(report::REPORT_APP_NAME)
        );
        assert!(
            report::find_personal_info(&a, &markers).unwrap().is_empty(),
            "{}",
            name
        );
    }
    let joined = bodies.get("验算书").unwrap().join("\n");
    assert!(joined.contains("依据规范：GB 50017-2017"), "{}", joined);
    assert!(!joined.contains("http"));
    assert!(!joined.contains("生成时间"));
}

#[test]
fn synth_corpus_docx_also_passes_zero_link_scan() {
    let dir = Path::new(&data_dir()).join("synth").join("docx");
    let mut count = 0;
    for entry in fs::read_dir(&dir).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".docx") {
            continue;
        }
        let payload = fs::read(entry.path()).unwrap();
        assert!(
            report::find_external_refs(&payload).unwrap().is_empty(),
            "{}",
            name
        );
        count += 1;
    }
    assert_eq!(count, 24);
}

#[test]
fn external_ref_scanner_is_not_vacuous() {
    let url_doc = report::docx_bytes(&paras_str(&["https://example.com", DISCLAIMER]));
    let violations = report::find_external_refs(&url_doc).unwrap();
    assert!(
        violations.iter().any(|v| v.contains("正文出现外部地址")),
        "{:?}",
        violations
    );
    let path_doc = report::docx_bytes(&paras_str(&["见 C:/Users/foo/x", DISCLAIMER]));
    let violations = report::find_external_refs(&path_doc).unwrap();
    assert!(
        violations.iter().any(|v| v.contains("正文出现绝对路径")),
        "{:?}",
        violations
    );
    let rels = br#"<Relationships><Relationship Id="rId9" Type="x" Target="http://evil.example/x"/></Relationships>"#;
    let entries: Vec<(&str, Vec<u8>)> = vec![
        ("word/document.xml", b"<w:document/>".to_vec()),
        ("word/_rels/document.xml.rels", rels.to_vec()),
    ];
    let rels_doc = parse::zip_stored(&entries);
    let violations = report::find_external_refs(&rels_doc).unwrap();
    assert!(
        violations
            .iter()
            .any(|v| v.contains("部件不在白名单内") || v.contains("缺少预期部件")),
        "{:?}",
        violations
    );
    assert!(
        violations.iter().any(|v| v.contains("关系目标是外部地址")),
        "{:?}",
        violations
    );
}

#[test]
fn export_docx_refuses_bad_deliverables() {
    let base = temp_dir("export-neg");
    let out = base.join("bad.docx").to_string_lossy().into_owned();
    let err =
        report::export_docx(&paras_str(&["https://example.com", DISCLAIMER]), &out).unwrap_err();
    assert!(err.message.contains("交付物自检未通过"), "{}", err.message);
    assert!(!Path::new(&out).exists());
    let out2 = base.join("nodisc.docx").to_string_lossy().into_owned();
    let err = report::export_docx(&paras_str(&["正文"]), &out2).unwrap_err();
    assert!(err.message.contains("正文缺免责声明"), "{}", err.message);
    assert!(!Path::new(&out2).exists());
    let good = base.join("good.docx").to_string_lossy().into_owned();
    assert!(report::export_docx(&paras_str(&["正文", DISCLAIMER]), &good).is_ok());
    assert!(Path::new(&good).exists());
}

// ---------------------------------------------------------------------------
// parse
// ---------------------------------------------------------------------------

#[test]
fn reads_synth_docx() {
    let doc = parse::read_document(&format!("{}/synth/docx/SYNTH-0000.docx", data_dir())).unwrap();
    assert_eq!(doc.format, "docx");
    assert_eq!(doc.paragraphs.len(), 11);
    assert!(doc.paragraphs[0].starts_with("钢结构设计说明"));
    assert_eq!(doc.sha256.len(), 64);
}

#[test]
fn docx_table_rows_become_paragraphs() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tr><w:tc><w:p><w:r><w:t>焊脚</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>8mm</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p><w:r><w:t>正文段</w:t></w:r></w:p></w:body></w:document>"#;
    let entries: Vec<(&str, Vec<u8>)> = vec![("word/document.xml", xml.as_bytes().to_vec())];
    let payload = parse::zip_stored(&entries);
    let paras = parse::docx_paragraphs(&payload).unwrap();
    assert_eq!(paras, vec!["焊脚 | 8mm".to_string(), "正文段".to_string()]);
}

#[test]
fn docx_without_document_part_or_broken_zip_is_rejected() {
    let entries: Vec<(&str, Vec<u8>)> = vec![("word/footer.xml", b"<x/>".to_vec())];
    let payload = parse::zip_stored(&entries);
    assert!(parse::docx_paragraphs(&payload).is_err());
    assert!(parse::docx_paragraphs(b"not a zip at all").is_err());
}

#[test]
fn text_falls_back_to_gb18030_and_records_encoding() {
    let (encoded, _, _) = encoding_rs::GB18030.encode("钢材牌号Q355B，质量等级B级。\n");
    let (paragraphs, encoding) = parse::plain_text_paragraphs(&encoded).unwrap();
    assert_eq!(encoding, "gb18030");
    assert_eq!(paragraphs, vec!["钢材牌号Q355B，质量等级B级。".to_string()]);
}

#[test]
fn blank_lines_are_skipped_in_text_mode() {
    let (paragraphs, encoding) =
        parse::plain_text_paragraphs("第一段\n\n\n第二段\n".as_bytes()).unwrap();
    assert_eq!(encoding, "utf-8-sig");
    assert_eq!(paragraphs, vec!["第一段".to_string(), "第二段".to_string()]);
}

#[test]
fn unsupported_suffix_is_rejected() {
    let base = temp_dir("parse-pdf");
    let p = base.join("x.pdf");
    fs::write(&p, b"%PDF-1.4").unwrap();
    let err = parse::read_document(&p.to_string_lossy()).unwrap_err();
    assert!(err.message.contains("不支持的文档格式"), "{}", err.message);
}

#[test]
fn category_isolation_blocks_out_of_scope_numbers() {
    let ex = parse::extract_slots(&paras(&[
        "构件间距为 1.50h 时不影响判断。",
        "螺栓间距 8.8 系列不作数。",
    ]));
    let slots: Vec<&str> = ex
        .slot_evidence
        .iter()
        .filter_map(|e| e.get("slot").and_then(|v| v.as_str()))
        .collect();
    assert!(!slots.contains(&"fire_hour"));
    assert!(!slots.contains(&"bolt_grade"));
}

#[test]
fn secondary_weld_class_statement_is_not_merged() {
    let ex = parse::extract_slots(&paras(&[
        "直接承受动力荷载且垂直于焊缝受力方向的对接焊缝质量等级为一级，其余对接焊缝不低于三级；角焊缝焊脚尺寸不小于8mm。",
    ]));
    let values: Vec<String> = ex
        .slot_evidence
        .iter()
        .filter(|e| e.get("slot").and_then(|v| v.as_str()) == Some("weld_class"))
        .map(|e| {
            e.get("value")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        })
        .collect();
    assert_eq!(values, vec!["一级".to_string()]);
    assert!(ex.conflicts.is_empty(), "{:?}", ex.conflicts);
}

#[test]
fn unknown_steel_grade_is_kept_but_dropped_from_card() {
    let ex = parse::extract_slots(&paras(&["次要构件采用Q460B。"]));
    assert_eq!(ex.slots.get("grade").map(|s| s.as_str()), Some("Q460B"));
    let (card, dropped) = parse::normalize_to_card_slots(&ex);
    assert!(!card.contains_key("steel_grade"));
    assert!(
        dropped.iter().any(|d| d
            .get("reason")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .contains("Q460")),
        "{:?}",
        dropped
    );
}

#[test]
fn surface_synonyms_are_not_guessed() {
    let ex = parse::extract_slots(&paras(&["摩擦面处理为涂富锌漆后喷砂。"]));
    let (mapped, _d1) = parse::normalize_to_card_slots(&ex);
    assert_eq!(
        mapped.get("surface_treatment").map(|s| s.as_str()),
        Some("涂富锌漆后喷砂")
    );
    let ex = parse::extract_slots(&paras(&["摩擦面处理为喷砂后涂富锌漆。"]));
    let (unmapped, d2) = parse::normalize_to_card_slots(&ex);
    assert!(!unmapped.contains_key("surface_treatment"));
    assert!(
        d2.iter().any(|d| d
            .get("reason")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .contains("未做同义猜测")),
        "{:?}",
        d2
    );
}

#[test]
fn data_side_quantity_never_reaches_card_slots() {
    let ex = parse::extract_slots(&paras(&["摩擦面处理为喷砂，抗滑移系数取0.40。"]));
    assert_eq!(ex.slots.get("mu").map(|s| s.as_str()), Some("0.40"));
    let (card, _dropped) = parse::normalize_to_card_slots(&ex);
    assert!(!card.contains_key("mu"));
    assert!(!card.contains_key("slip_factor_mu"));
    assert_eq!(
        card.get("surface_treatment").map(|s| s.as_str()),
        Some("喷砂")
    );
}

#[test]
fn numeric_domain_rejects_absurd_value() {
    let ex = parse::extract_slots(&paras(&["角焊缝最小焊脚4000mm。"]));
    assert!(ex.slot_evidence.is_empty(), "{:?}", ex.slot_evidence);
    assert!(
        ex.dropped.iter().any(|d| {
            d.get("slot").and_then(|v| v.as_str()) == Some("min_hf")
                && d.get("reason")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .contains("取值域外")
        }),
        "{:?}",
        ex.dropped
    );
}

#[test]
fn grade_conflict_is_reported_and_removed_from_card() {
    let ex = parse::extract_slots(&paras(&["主体构件采用Q420D。", "连接板采用Q235B。"]));
    let conflict = ex
        .conflicts
        .iter()
        .find(|c| c.get("slot").and_then(|v| v.as_str()) == Some("grade"))
        .expect("grade conflict");
    assert_eq!(
        arr_strs(conflict, "values"),
        vec!["Q235B".to_string(), "Q420D".to_string()]
    );
    let (card, dropped) = parse::normalize_to_card_slots(&ex);
    assert!(!card.contains_key("steel_grade"));
    assert!(
        dropped.iter().any(|d| d
            .get("reason")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .contains("同槽位多值")),
        "{:?}",
        dropped
    );
}

#[test]
fn ir_is_stable_and_rejects_tampering() {
    let base = temp_dir("ir-stable");
    let ir = parse::build_ir(&format!("{}/synth/docx/SYNTH-0013.docx", data_dir())).unwrap();
    assert_eq!(
        ir.get("slots")
            .and_then(|v| v.get("grade"))
            .and_then(|v| v.as_str()),
        Some("Q420D")
    );
    let conflicts = ir.get("conflicts").and_then(|v| v.as_array()).unwrap();
    assert_eq!(
        conflicts[0].get("slot").and_then(|v| v.as_str()),
        Some("grade")
    );
    let out = base.join("a.ir.json").to_string_lossy().into_owned();
    parse::write_ir(&ir, &out).unwrap();
    let raw = fs::read(&out).unwrap();
    assert!(!raw.contains(&b'\r'));
    let loaded = parse::load_ir(&out).unwrap();
    assert_eq!(
        sdc_core::util::dumps_sorted(&loaded),
        sdc_core::util::dumps_sorted(&ir)
    );

    let mut broken = ir.clone();
    remove_field(&mut broken, "parser_version");
    let err = parse::validate_ir(&broken, "x").unwrap_err();
    assert!(err.message.contains("IR 缺少"), "{}", err.message);

    let mut broken = ir.clone();
    if let JsonValue::Object(pairs) = &mut broken {
        for (k, v) in pairs.iter_mut() {
            if k == "paragraphs" {
                *v = JsonValue::arr(vec![]);
            }
        }
    }
    let err = parse::validate_ir(&broken, "x").unwrap_err();
    assert!(err.message.contains("不一致"), "{}", err.message);
}

#[test]
fn card_gaps_lists_missing_required_slots() {
    let ir = parse::build_ir(&format!("{}/synth/docx/SYNTH-0013.docx", data_dir())).unwrap();
    let gaps = parse::card_gaps(&ir, None).unwrap();
    assert_eq!(gaps.len(), 5);
    let fillet = gaps.iter().find(|g| g.starts_with("fillet_weld")).unwrap();
    assert!(fillet.contains("缺少必填槽位"), "{}", fillet);
    assert!(parse::card_gaps(&ir, Some("bogus")).is_err());
}

// ---------------------------------------------------------------------------
// synth corpus
// ---------------------------------------------------------------------------

const SEED: u64 = synth::DEFAULT_SEED;

#[test]
fn synth_corpus_same_seed_same_bytes_and_different_seed_differs() {
    let a = synth::corpus_payloads(SEED);
    let b = synth::corpus_payloads(SEED);
    assert_eq!(a, b);
    let c = synth::corpus_payloads(SEED + 1);
    assert_ne!(a, c);
}

#[test]
fn synth_corpus_shape_and_injection_semantics() {
    let payloads = synth::corpus_payloads(SEED);
    let manifest =
        organ_core::json::parse(std::str::from_utf8(&payloads["injections.json"]).unwrap())
            .unwrap();
    assert_eq!(manifest.get("doc_count").and_then(|v| v.as_i64()), Some(24));
    assert_eq!(
        manifest.get("clean_count").and_then(|v| v.as_i64()),
        Some(12)
    );
    assert_eq!(
        manifest.get("injected_count").and_then(|v| v.as_i64()),
        Some(12)
    );
    let counts = manifest.get("injection_counts").unwrap();
    let mut keys: Vec<&str> = counts
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, _)| k.as_str())
        .collect();
    keys.sort();
    let mut expected: Vec<&str> = synth::INJECTION_TYPES.to_vec();
    expected.sort();
    assert_eq!(keys, expected);
    let total: i64 = counts
        .as_object()
        .unwrap()
        .iter()
        .map(|(_, v)| v.as_i64().unwrap_or(0))
        .sum();
    assert_eq!(total, 12);

    let gt = organ_core::json::parse(std::str::from_utf8(&payloads["groundtruth.json"]).unwrap())
        .unwrap();
    let docs = gt.get("documents").and_then(|v| v.as_array()).unwrap();
    assert_eq!(docs.len(), 24);
    let docx_files: Vec<&String> = payloads.keys().filter(|k| k.ends_with(".docx")).collect();
    assert_eq!(docx_files.len(), 24);
    for doc in docs {
        let clean = matches!(doc.get("clean"), Some(JsonValue::Bool(true)));
        let injections = doc.get("injections").and_then(|v| v.as_array()).unwrap();
        let expected_non_pass = doc
            .get("expected_non_pass")
            .and_then(|v| v.as_array())
            .unwrap();
        if !clean {
            assert!(!injections.is_empty());
            assert!(!expected_non_pass.is_empty());
            continue;
        }
        assert!(injections.is_empty());
        assert!(expected_non_pass.is_empty());
        let slots = doc.get("slots").unwrap();
        for slot in [
            "grade",
            "weld_class",
            "bolt_grade",
            "surface",
            "mu",
            "fire_hour",
        ] {
            assert!(
                slots.get(slot).is_some(),
                "{} missing {}",
                doc.get("doc_id").map(py_str_value).unwrap_or_default(),
                slot
            );
        }
    }
    let has_inj = |doc: &JsonValue, kind: &str| {
        doc.get("injections")
            .and_then(|v| v.as_array())
            .unwrap()
            .iter()
            .any(|m| m.get("type").and_then(|v| v.as_str()) == Some(kind))
    };
    let hit: Vec<&JsonValue> = docs
        .iter()
        .filter(|d| has_inj(d, "weld_class_missing"))
        .collect();
    assert!(!hit.is_empty());
    for doc in hit {
        assert!(doc.get("slots").unwrap().get("weld_class").is_none());
        assert!(!doc
            .get("expected_non_pass")
            .and_then(|v| v.as_array())
            .unwrap()
            .is_empty());
    }
    let hit: Vec<&JsonValue> = docs
        .iter()
        .filter(|d| has_inj(d, "steel_grade_contradiction"))
        .collect();
    assert!(!hit.is_empty());
    for doc in hit {
        let slots = doc.get("slots").unwrap();
        assert_ne!(
            slots.get("grade").map(py_str_value),
            slots.get("grade_alt").map(py_str_value)
        );
    }
    let hit: Vec<&JsonValue> = docs
        .iter()
        .filter(|d| has_inj(d, "bolt_grade_mismatch"))
        .collect();
    assert!(!hit.is_empty());
    for doc in hit {
        assert_eq!(
            doc.get("slots")
                .unwrap()
                .get("bolt_grade")
                .and_then(|v| v.as_str()),
            Some("4.6")
        );
    }
}

#[test]
fn synth_docx_entries_have_fixed_stamps_and_no_external_targets() {
    let payloads = synth::corpus_payloads(SEED);
    let mut checked = 0;
    for (rel, payload) in &payloads {
        if !rel.ends_with(".docx") {
            continue;
        }
        checked += 1;
        let parts = parse::zip_read_parts(payload).unwrap();
        let names: Vec<&str> = parts.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            names.iter().filter(|n| **n == "word/document.xml").count(),
            1,
            "{}",
            rel
        );
        for (name, data) in &parts {
            let text = String::from_utf8_lossy(data);
            assert!(
                !text.contains("TargetMode=\"External\""),
                "{} {}",
                rel,
                name
            );
            if name == "docProps/core.xml" {
                assert!(text.contains("SYNTH_PLACEHOLDER"), "{}", rel);
                assert!(text.contains("1970-01-01T00:00:00Z"), "{}", rel);
            }
        }
        assert_eq!(&payload[10..14], &[0u8, 0u8, 0x21, 0x00], "{}", rel);
    }
    assert_eq!(checked, 24);
}

#[test]
fn synth_generate_then_compare_detects_edits_and_foreign_files() {
    let base = temp_dir("synth-gen");
    let data = base.join("data");
    fs::create_dir_all(data.join("clauses")).unwrap();
    let out_dir = data.join("synth");
    synth::generate_corpus(&out_dir.to_string_lossy(), SEED).unwrap();
    let data_s = data.to_string_lossy().into_owned();
    assert!(synth::compare_corpus(&data_s, Some(SEED)).is_empty());
    let target = out_dir.join("docx").join("SYNTH-0000.docx");
    let mut raw = fs::read(&target).unwrap();
    raw.push(b'x');
    fs::write(&target, raw).unwrap();
    let problems = synth::compare_corpus(&data_s, Some(SEED));
    assert!(
        problems.iter().any(|p| p.contains("SYNTH-0000.docx")),
        "{:?}",
        problems
    );
    fs::write(out_dir.join("手工加的一份.json"), b"{}").unwrap();
    let problems = synth::compare_corpus(&data_s, Some(SEED));
    assert!(
        problems.iter().any(|p| p.contains("未登记文件")),
        "{:?}",
        problems
    );
}

#[test]
fn splitmix64_is_pure_and_diverges_by_seed() {
    let seq = |seed: u64| -> Vec<u64> {
        let mut rng = synth::SplitMix64::new(seed);
        (0..3).map(|_| rng.next_u64()).collect()
    };
    let a = seq(7);
    let b = seq(7);
    let c = seq(8);
    assert_eq!(a, b);
    assert_ne!(a, c);
}

// ---------------------------------------------------------------------------
// bench
// ---------------------------------------------------------------------------

#[test]
fn fixture_bench_full_pass() {
    let kb = load_kb(&fixtures_dir("kb"));
    let report = bench::build_report(&kb, false, false);
    let cases = report.get("cases").unwrap();
    assert_eq!(cases.get("denominator").and_then(|v| v.as_i64()), Some(7));
    assert_eq!(cases.get("passed").and_then(|v| v.as_i64()), Some(7));
    assert!(approx(
        cases.get("pass_rate").and_then(|v| v.as_f64()).unwrap(),
        1.0
    ));
    let pending = arr_strs(cases, "pending_case_ids");
    assert!(pending.iter().any(|p| p == "FX-CASE-PENDING-001"));
    assert!(flag(&report, "ok"));
    for row in cases.get("rows").and_then(|v| v.as_array()).unwrap() {
        assert_eq!(
            row.get("status").and_then(|v| v.as_str()),
            Some("pass"),
            "{:?}",
            row
        );
    }
}

#[test]
fn tampered_expectation_is_a_fail() {
    let base = temp_dir("bench-tamper");
    let dir = fixture_kb_copy(&base);
    let path = Path::new(&dir).join("cases").join("fix.json");
    let mut records = read_json(&path);
    if let JsonValue::Array(items) = &mut records {
        for rec in items.iter_mut() {
            if rec.get("case_id").and_then(|v| v.as_str()) == Some("FX-CASE-A2-OK") {
                set_expected_ratio(rec, 0.8);
            }
        }
    }
    fs::write(&path, records.to_python()).unwrap();
    let kb = load_kb(&dir);
    let report = bench::build_report(&kb, true, false);
    let cases = report.get("cases").unwrap();
    assert_eq!(cases.get("passed").and_then(|v| v.as_i64()), Some(6));
    assert!(!flag(&report, "ok"));
    let failed: Vec<&JsonValue> = cases
        .get("rows")
        .and_then(|v| v.as_array())
        .unwrap()
        .iter()
        .filter(|r| r.get("status").and_then(|v| v.as_str()) == Some("fail"))
        .collect();
    assert_eq!(failed.len(), 1);
    let details = arr_strs(failed[0], "details");
    assert!(details[0].contains("ratio 期望 0.8"), "{:?}", details);
}

#[test]
fn verified_case_without_tolerance_is_a_fail() {
    let base = temp_dir("bench-tol");
    let dir = fixture_kb_copy(&base);
    let path = Path::new(&dir).join("cases").join("fix.json");
    let mut records = read_json(&path);
    if let JsonValue::Array(items) = &mut records {
        for rec in items.iter_mut() {
            if rec.get("case_id").and_then(|v| v.as_str()) == Some("FX-CASE-A5-OK") {
                remove_field(rec, "tolerance");
            }
        }
    }
    fs::write(&path, records.to_python()).unwrap();
    let kb = load_kb(&dir);
    assert!(
        kb.problems
            .iter()
            .any(|p| p.get("field").and_then(|v| v.as_str()) == Some("tolerance")),
        "{:?}",
        kb.problems
    );
    let report = bench::build_report(&kb, false, false);
    let rows = report
        .get("cases")
        .unwrap()
        .get("rows")
        .and_then(|v| v.as_array())
        .unwrap();
    let row = rows
        .iter()
        .find(|r| r.get("case_id").and_then(|v| v.as_str()) == Some("FX-CASE-A5-OK"))
        .unwrap();
    assert_eq!(row.get("status").and_then(|v| v.as_str()), Some("fail"));
    let details = arr_strs(row, "details");
    assert!(details[0].contains("未登记容差"), "{:?}", details);
}

#[test]
fn blocked_cases_are_skipped_explicitly() {
    let base = temp_dir("bench-blocked");
    let dir = fixture_kb_copy(&base);
    patch_status(&dir, "tables", "id", &["FX-T-FILLET"], "located");
    let kb = load_kb(&dir);
    let report = bench::build_report(&kb, false, false);
    let cases = report.get("cases").unwrap();
    let rows = cases.get("rows").and_then(|v| v.as_array()).unwrap();
    let row = rows
        .iter()
        .find(|r| r.get("case_id").and_then(|v| v.as_str()) == Some("FX-CASE-A2-OK"))
        .unwrap();
    assert_eq!(
        row.get("status").and_then(|v| v.as_str()),
        Some("blocked_skip")
    );
    let details = arr_strs(row, "details");
    assert!(details[0].contains("不静默通过"), "{:?}", details);
    assert_eq!(cases.get("denominator").and_then(|v| v.as_i64()), Some(7));
    assert_eq!(cases.get("passed").and_then(|v| v.as_i64()), Some(4));
    assert!(!flag(&report, "ok"));
}

#[test]
fn repo_data_bench_declares_zero_denominator() {
    let kb = data_kb();
    let report = bench::build_report(&kb, false, false);
    assert_eq!(
        report
            .get("cases")
            .unwrap()
            .get("denominator")
            .and_then(|v| v.as_i64()),
        Some(0)
    );
    assert!(!flag(&report, "ok"));
    let text = bench::render_text(&report);
    assert!(text.contains("分母 0，样本待补"));
    let samples = report
        .get("selfcheck_samples")
        .and_then(|v| v.as_array())
        .unwrap();
    assert_eq!(samples.len(), 9);
    for row in samples {
        assert_eq!(
            row.get("status").and_then(|v| v.as_str()),
            Some("ok"),
            "{:?}",
            row
        );
    }
    let scope = samples
        .iter()
        .find(|r| r.get("case_id").and_then(|v| v.as_str()) == Some("SC-A4-SCOPE-001"))
        .unwrap();
    assert!(
        arr_strs(scope, "details")[0].contains("承压型"),
        "{:?}",
        scope
    );
    let only = bench::build_report(&kb, true, false);
    assert!(only
        .get("selfcheck_samples")
        .and_then(|v| v.as_array())
        .map(|a| a.is_empty())
        .unwrap_or(false));
}

// ---------------------------------------------------------------------------
// selfcheck
// ---------------------------------------------------------------------------

#[test]
fn selfcheck_shape_and_progress_on_repo_data() {
    let report = selfcheck::build_report(&data_dir());
    assert!(flag(&report, "ok"));
    assert_eq!(
        report
            .get("problems")
            .and_then(|v| v.as_array())
            .map(|a| a.len()),
        Some(0)
    );
    let counts = report.get("counts").unwrap();
    let clause = counts.get("clause").unwrap();
    assert_eq!(clause.get("total").and_then(|v| v.as_i64()), Some(161));
    assert_eq!(clause.get("verified").and_then(|v| v.as_i64()), Some(5));
    assert_eq!(clause.get("located").and_then(|v| v.as_i64()), Some(155));
    assert_eq!(clause.get("pending").and_then(|v| v.as_i64()), Some(1));
    assert_eq!(
        counts
            .get("checklist")
            .unwrap()
            .get("total")
            .and_then(|v| v.as_i64()),
        Some(107)
    );
    let modules = report.get("modules").and_then(|v| v.as_array()).unwrap();
    assert_eq!(modules.len(), 5);
    for gate in modules {
        assert_eq!(gate.get("status").and_then(|v| v.as_str()), Some("blocked"));
    }
    let fp = report
        .get("data_fingerprint")
        .and_then(|v| v.as_str())
        .unwrap();
    assert_eq!(fp.len(), 64);
    assert!(fp.starts_with("235a0c1453ad"), "{}", fp);
    let trace = report.get("traceability").unwrap();
    assert_eq!(
        trace.get("checked_total").and_then(|v| v.as_i64()),
        Some(180)
    );
    assert_eq!(
        trace.get("checked_with_channel").and_then(|v| v.as_i64()),
        Some(180)
    );
    let progress = report.get("progress").unwrap();
    assert_eq!(
        progress
            .get("clause")
            .unwrap()
            .get("total")
            .and_then(|v| v.as_i64()),
        Some(161)
    );
    assert_eq!(
        progress
            .get("clause")
            .unwrap()
            .get("verified")
            .and_then(|v| v.as_i64()),
        Some(5)
    );
    assert_eq!(
        progress
            .get("table")
            .unwrap()
            .get("verified")
            .and_then(|v| v.as_i64()),
        Some(2)
    );
    assert_eq!(
        progress
            .get("symbol")
            .unwrap()
            .get("verified")
            .and_then(|v| v.as_i64()),
        Some(1)
    );
    assert_eq!(
        progress
            .get("formula")
            .unwrap()
            .get("verified")
            .and_then(|v| v.as_i64()),
        Some(0)
    );
    assert_eq!(
        progress
            .get("rule")
            .unwrap()
            .get("total")
            .and_then(|v| v.as_i64()),
        Some(10)
    );
    let rules_counts = report.get("rules").unwrap().get("counts").unwrap();
    assert_eq!(
        rules_counts
            .get("threshold_unverified")
            .and_then(|v| v.as_i64()),
        Some(3)
    );
    assert_eq!(rules_counts.get("active").and_then(|v| v.as_i64()), Some(7));
    assert_eq!(
        rules_counts
            .get("slot_unsupported")
            .and_then(|v| v.as_i64()),
        Some(0)
    );
    let queue = report
        .get("verify_queue")
        .and_then(|v| v.as_array())
        .unwrap();
    assert!(!queue.is_empty());
    let mut prev = i64::MAX;
    for item in queue {
        let n = item.get("unlock_count").and_then(|v| v.as_i64()).unwrap();
        assert!(n <= prev);
        prev = n;
    }
    let text = selfcheck::render_text(&report);
    for section in [
        "[1] 记录计数",
        "[2] 结构与引用问题",
        "[3] 模块门控",
        "[4] 三档看板",
        "[5] 各 kind 的目录",
        "[6] 推进看板",
        "[7] 核对队列",
    ] {
        assert!(text.contains(section), "{}", section);
    }
    assert_eq!(text, selfcheck::render_text(&report));
}

#[test]
fn selfcheck_on_minimal_pending_dataset() {
    let base = temp_dir("selfcheck-pending");
    let dir = make_data_dir(&base, &pending_records());
    let report = selfcheck::build_report(&dir);
    assert!(flag(&report, "ok"));
    let clause = report.get("counts").unwrap().get("clause").unwrap();
    assert_eq!(clause.get("total").and_then(|v| v.as_i64()), Some(1));
    assert_eq!(clause.get("pending").and_then(|v| v.as_i64()), Some(1));
    assert!(report
        .get("modules")
        .and_then(|v| v.as_array())
        .unwrap()
        .iter()
        .all(|m| m.get("status").and_then(|v| v.as_str()) == Some("blocked")));
    let board = report.get("status_board").unwrap();
    assert_eq!(
        arr_strs(board.get("clause").unwrap(), "pending"),
        vec!["GB50017-2017:7.6.3".to_string()]
    );
    assert!(arr_strs(board.get("clause").unwrap(), "located").is_empty());
    assert_eq!(
        report
            .get("data_fingerprint")
            .and_then(|v| v.as_str())
            .map(|s| s.len()),
        Some(64)
    );
}

#[test]
fn selfcheck_reports_problems_and_ok_false() {
    let mut recs = pending_records();
    {
        let symbols = records_mut(&mut recs, "symbols");
        symbols[0].set("status", s("unknown"));
    }
    let base = temp_dir("selfcheck-problems");
    let dir = make_data_dir(&base, &recs);
    let report = selfcheck::build_report(&dir);
    assert!(!flag(&report, "ok"));
    let text = selfcheck::render_text(&report);
    assert!(
        text.contains("status") && text.contains("symbol"),
        "{}",
        text
    );
}

// ---------------------------------------------------------------------------
// suite
// ---------------------------------------------------------------------------

fn metric_row<'a>(metrics: &'a [JsonValue], name: &str) -> &'a JsonValue {
    metrics
        .iter()
        .find(|r| r.get("name").and_then(|v| v.as_str()) == Some(name))
        .unwrap_or_else(|| panic!("missing metric {}", name))
}

fn status_metric(status: &str) -> JsonValue {
    obj(vec![("name", s("x")), ("status", s(status))])
}

#[test]
fn suite_diff_digests_detects_changes() {
    let mut a = BTreeMap::new();
    a.insert("X.ir.json".to_string(), "aaa".to_string());
    a.insert("Y.ir.json".to_string(), "bbb".to_string());
    assert!(suite::diff_digests(&a, &a).is_empty());
    let mut b = a.clone();
    b.insert("Y.ir.json".to_string(), "zzz".to_string());
    assert_eq!(
        suite::diff_digests(&a, &b),
        vec!["Y.ir.json 两次字节不一致".to_string()]
    );
    let mut only = BTreeMap::new();
    only.insert("X.ir.json".to_string(), "aaa".to_string());
    assert_eq!(
        suite::diff_digests(&a, &only),
        vec!["Y.ir.json 只在一侧产出".to_string()]
    );
}

#[test]
fn suite_exit_code_separates_states() {
    assert_eq!(suite::exit_code_for(&[status_metric("pass")], false), 0);
    assert_eq!(
        suite::exit_code_for(
            &[status_metric("pass"), status_metric("unmeasurable")],
            false
        ),
        1
    );
    assert_eq!(
        suite::exit_code_for(
            &[status_metric("pass"), status_metric("unmeasurable")],
            true
        ),
        0
    );
    assert_eq!(
        suite::exit_code_for(
            &[
                status_metric("pass"),
                status_metric("unmeasurable"),
                status_metric("fail")
            ],
            true
        ),
        1
    );
    assert_eq!(
        suite::exit_code_for(
            &[status_metric("pass"), status_metric("unavailable")],
            false
        ),
        2
    );
    assert_eq!(
        suite::exit_code_for(&[status_metric("pass"), status_metric("unavailable")], true),
        2
    );
}

#[test]
fn suite_count_leaks_detects_numbers_out_of_blocked_module() {
    let kb = data_kb();
    let honest = obj(vec![
        ("ratio", JsonValue::Null),
        ("steps", arr(vec![])),
        ("limits", arr(vec![])),
        ("conclusion", s("blocked")),
    ]);
    assert!(suite::count_leaks(&kb, &[("fillet_weld".to_string(), honest)]).is_empty());
    let leaking = obj(vec![
        ("ratio", fl(0.8)),
        ("steps", arr(vec![obj(vec![("no", JsonValue::int(1))])])),
        ("limits", arr(vec![])),
        ("conclusion", s("satisfied")),
    ]);
    assert_eq!(
        suite::count_leaks(&kb, &[("fillet_weld".to_string(), leaking)]),
        vec!["fillet_weld".to_string()]
    );
}

#[test]
fn suite_all_on_repo_data() {
    let kb = data_kb();
    let base = temp_dir("suite-all");
    let workdir = base.join("suite").to_string_lossy().into_owned();
    let report = suite::build_report(&kb, &data_dir(), Some(&workdir), false).unwrap();
    assert_eq!(report.get("exit_code").and_then(|v| v.as_i64()), Some(1));
    assert!(!flag(&report, "ok"));
    let metrics = report.get("metrics").and_then(|v| v.as_array()).unwrap();
    assert_eq!(
        metric_row(metrics, "算例通过率")
            .get("status")
            .and_then(|v| v.as_str()),
        Some("unmeasurable")
    );
    assert_eq!(
        metric_row(metrics, "算例通过率")
            .get("measured")
            .and_then(|v| v.as_str()),
        Some("分母 0，样本待补")
    );
    assert_eq!(
        metric_row(metrics, "确定性回归")
            .get("status")
            .and_then(|v| v.as_str()),
        Some("pass")
    );
    assert_eq!(
        metric_row(metrics, "解析 F1")
            .get("measured")
            .and_then(|v| v.as_str()),
        Some("1.0000")
    );
    assert_eq!(
        metric_row(metrics, "解析 F1")
            .get("status")
            .and_then(|v| v.as_str()),
        Some("pass")
    );
    assert_eq!(
        metric_row(metrics, "缺陷检出率")
            .get("measured")
            .and_then(|v| v.as_str()),
        Some("1.0000")
    );
    assert_eq!(
        metric_row(metrics, "误报")
            .get("measured")
            .and_then(|v| v.as_str()),
        Some("0 处")
    );
    assert_eq!(
        metric_row(metrics, "误报")
            .get("status")
            .and_then(|v| v.as_str()),
        Some("pass")
    );
    let trace = metric_row(metrics, "条款可溯源率");
    assert!(trace
        .get("measured")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .starts_with("12 / 12"));
    assert_eq!(trace.get("status").and_then(|v| v.as_str()), Some("pass"));
    assert_eq!(
        metric_row(metrics, "待核对闸门")
            .get("measured")
            .and_then(|v| v.as_str()),
        Some("0 例漏出数值")
    );
    assert_eq!(
        metric_row(metrics, "0 外链")
            .get("measured")
            .and_then(|v| v.as_str()),
        Some("0 处（3 份交付物）")
    );
    assert_eq!(
        metric_row(metrics, "可硬判 abnormal 的规则分母")
            .get("status")
            .and_then(|v| v.as_str()),
        Some("unmeasurable")
    );
    let det = report.get("detail").unwrap().get("determinism").unwrap();
    let ir = det.get("ir").unwrap();
    assert_eq!(ir.get("status").and_then(|v| v.as_str()), Some("pass"));
    assert_eq!(ir.get("files").and_then(|v| v.as_i64()), Some(24));
    assert!(ir
        .get("diffs")
        .and_then(|v| v.as_array())
        .unwrap()
        .is_empty());
    let checks = det
        .get("reports")
        .unwrap()
        .get("checks")
        .and_then(|v| v.as_array())
        .unwrap();
    assert_eq!(checks.len(), 2);
    assert!(checks
        .iter()
        .all(|c| matches!(c.get("ok"), Some(JsonValue::Bool(true)))));
    let items = det
        .get("exports")
        .unwrap()
        .get("items")
        .and_then(|v| v.as_array())
        .unwrap();
    assert_eq!(items.len(), 3);
    for want in ["检查单", "核查清单", "验算书"] {
        assert!(
            items
                .iter()
                .any(|i| i.get("name").and_then(|v| v.as_str()) == Some(want)),
            "{}",
            want
        );
    }
    for item in items {
        assert!(flag(item, "stable"));
        assert!(item
            .get("link_violations")
            .and_then(|v| v.as_array())
            .unwrap()
            .is_empty());
    }
    let gate = report.get("detail").unwrap().get("gate").unwrap();
    assert_eq!(gate.get("runs").and_then(|v| v.as_i64()), Some(2));
    assert!(!gate
        .get("blocked_modules")
        .and_then(|v| v.as_array())
        .unwrap()
        .is_empty());
    for card in gate.get("cards").and_then(|v| v.as_array()).unwrap() {
        assert_eq!(
            card.get("conclusion").and_then(|v| v.as_str()),
            Some("blocked")
        );
    }
    let md = suite::metrics_markdown(&report);
    assert!(md.contains("| 指标 | 门槛 | 实测 | 结论 | 来源命令 |"));
    let text = suite::render_text(&report, false, None);
    assert!(text.contains("不可判的指标（是诚实的分母 0，不是通过）"));
}

#[test]
fn suite_allow_indeterminate_relaxes_only_zero_denominator() {
    let kb = data_kb();
    let base = temp_dir("suite-allow");
    let workdir = base.join("suite").to_string_lossy().into_owned();
    let report = suite::build_report(&kb, &data_dir(), Some(&workdir), true).unwrap();
    assert_eq!(report.get("exit_code").and_then(|v| v.as_i64()), Some(0));
    assert!(flag(&report, "ok"));
    let metrics = report.get("metrics").and_then(|v| v.as_array()).unwrap();
    let unmeasurable: Vec<String> = metrics
        .iter()
        .filter(|r| r.get("status").and_then(|v| v.as_str()) == Some("unmeasurable"))
        .map(|r| {
            r.get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        })
        .collect();
    assert!(!unmeasurable.is_empty());
    let text = suite::render_text(&report, false, None);
    assert!(text.contains("--allow-indeterminate"));
    assert!(text.contains("不可判的指标（是诚实的分母 0，不是通过）"));
}

#[test]
fn suite_on_fixture_kb_degrades_text_rows() {
    let base = temp_dir("suite-fixture");
    let dir = fixture_kb_copy(&base);
    let kb = load_kb(&dir);
    let workdir = base.join("wd").to_string_lossy().into_owned();
    let report = suite::build_report(&kb, &dir, Some(&workdir), false).unwrap();
    let metrics = report.get("metrics").and_then(|v| v.as_array()).unwrap();
    assert_eq!(
        metric_row(metrics, "算例通过率")
            .get("measured")
            .and_then(|v| v.as_str()),
        Some("7 / 7")
    );
    assert_eq!(
        metric_row(metrics, "算例通过率")
            .get("status")
            .and_then(|v| v.as_str()),
        Some("pass")
    );
    assert_eq!(
        metric_row(metrics, "解析 F1")
            .get("status")
            .and_then(|v| v.as_str()),
        Some("unavailable")
    );
    assert_eq!(
        metric_row(metrics, "待核对闸门")
            .get("status")
            .and_then(|v| v.as_str()),
        Some("unavailable")
    );
    assert_eq!(report.get("exit_code").and_then(|v| v.as_i64()), Some(2));
}
