//! Byte-level golden tests for the deterministic JSON writer:
//! `json.dumps(value, ensure_ascii=False, indent=2)` must be reproduced exactly.
//!
//! Fixtures live in `tests/golden/edge/` and are produced by
//! `harness/gen_golden.py` with CPython itself.

use organ_core::json;
use std::fs;
use std::path::PathBuf;

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
}

const EDGE_CASES: &[&str] = &[
    "empty_containers",
    "scalars",
    "string_escapes",
    "floats",
    "nested_mixed",
    "keys_order",
];

#[test]
fn edge_cases_match_python_json_dumps() {
    let dir = golden_dir().join("edge");
    let mut checked = 0;
    for name in EDGE_CASES {
        let input = fs::read_to_string(dir.join(format!("{}.json", name))).expect("edge input");
        let expected =
            fs::read_to_string(dir.join(format!("{}.expected", name))).expect("edge expected");
        let value = json::parse(&input).unwrap_or_else(|e| panic!("{}: parse failed: {}", name, e));
        let actual = value.to_python();
        assert_eq!(
            actual, expected,
            "edge case {} differs from python json.dumps",
            name
        );
        // and the writer output must re-parse to the same value (lossless)
        let reparsed =
            json::parse(&actual).unwrap_or_else(|e| panic!("{}: reparse failed: {}", name, e));
        assert_eq!(
            reparsed, value,
            "edge case {} is not round-trip stable",
            name
        );
        checked += 1;
    }
    assert_eq!(checked, EDGE_CASES.len());
}

#[test]
fn trailing_newline_variant_matches_print() {
    let input = r#"{"a": [1, 2], "b": {}}"#;
    let value = json::parse(input).unwrap();
    assert_eq!(
        value.to_python(),
        "{\n  \"a\": [\n    1,\n    2\n  ],\n  \"b\": {}\n}"
    );
    assert_eq!(value.to_python_line(), format!("{}\n", value.to_python()));
}

#[test]
fn empty_containers_are_compact() {
    let value = json::parse(r#"[{}, [], {"a": {}, "b": []}]"#).unwrap();
    assert_eq!(
        value.to_python(),
        "[\n  {},\n  [],\n  {\n    \"a\": {},\n    \"b\": []\n  }\n]"
    );
}

#[test]
fn int_and_float_are_printed_differently() {
    let value = json::parse(r#"[1, 1.0, -0, -0.0, 1e2, 100, 1E2]"#).unwrap();
    assert_eq!(value.to_python_compact(), "[1,1.0,0,-0.0,100.0,100,100.0]");
}

#[test]
fn ascii_control_escapes_and_raw_unicode() {
    let value = json::JsonValue::obj(vec![(
        "s",
        json::JsonValue::str("\u{0}\u{1}\u{8}\u{9}\u{a}\u{c}\u{d}\u{1f}\u{7f}中文\u{2028}😀"),
    )]);
    assert_eq!(
        value.to_python(),
        "{\n  \"s\": \"\\u0000\\u0001\\b\\t\\n\\f\\r\\u001f\u{7f}中文\u{2028}😀\"\n}"
    );
    // ensure_ascii=False: non-ASCII is never escaped
    assert!(value.to_python().contains("中文"));
    assert!(!value.to_python().contains("\\u4e2d"));
}

#[test]
fn object_key_order_is_insertion_order_not_sorted() {
    let value = json::parse(r#"{"z": 1, "a": 2, "m": 3}"#).unwrap();
    assert_eq!(value.to_python_compact(), r#"{"z":1,"a":2,"m":3}"#);
}

#[test]
fn duplicate_keys_keep_first_position_last_value_like_python() {
    let value = json::parse(r#"{"a": 1, "b": 2, "a": 3}"#).unwrap();
    assert_eq!(value.to_python_compact(), r#"{"a":3,"b":2}"#);
}

#[test]
fn float_format_matches_python_boundaries() {
    use organ_core::json::format_float_python;
    let cases: &[(f64, &str)] = &[
        (0.0, "0.0"),
        (-0.0, "-0.0"),
        (1.0, "1.0"),
        (0.1, "0.1"),
        (358400.0, "358400.0"),
        (1.1160714285714286, "1.1160714285714286"),
        (1e15, "1000000000000000.0"),
        (1e16, "1e+16"),
        (1e-4, "0.0001"),
        (1e-5, "1e-05"),
        (1e100, "1e+100"),
        (1e-100, "1e-100"),
        (5e-324, "5e-324"),
        (1.7976931348623157e308, "1.7976931348623157e+308"),
        (1234567890123456.0, "1234567890123456.0"),
        (f64::INFINITY, "Infinity"),
        (f64::NEG_INFINITY, "-Infinity"),
    ];
    for (value, expected) in cases {
        assert_eq!(format_float_python(*value), *expected, "float {}", value);
    }
    assert_eq!(format_float_python(f64::NAN), "NaN");
}
