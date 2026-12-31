//! The parser must reject malformed JSON with the *same* message and position as
//! CPython's `json.loads` (`str(JSONDecodeError)`).

use organ_core::json;

#[test]
fn parse_errors_match_python_messages() {
    let text = std::fs::read_to_string(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("golden")
            .join("parse_errors.json"),
    )
    .expect("parse_errors.json");
    let doc = json::parse(&text).expect("parse_errors.json must parse");
    let rows = doc.as_array().expect("array of {input, error}");
    let mut checked = 0usize;
    let mut failures: Vec<String> = Vec::new();
    for row in rows {
        let input = row.get("input").and_then(|v| v.as_str()).expect("input");
        let expected = row.get("error").and_then(|v| v.as_str()).expect("error");
        match json::parse(input) {
            Ok(_) => failures.push(format!(
                "{:?}: parsed but python rejected it ({})",
                input, expected
            )),
            Err(e) => {
                let actual = e.to_string();
                if actual != expected {
                    failures.push(format!(
                        "{:?}: python={:?} rust={:?}",
                        input, expected, actual
                    ));
                }
            }
        }
        checked += 1;
    }
    assert!(checked >= 30, "too few parse-error fixtures: {}", checked);
    assert!(
        failures.is_empty(),
        "{} of {} parse errors differ:\n{}",
        failures.len(),
        checked,
        failures.join("\n")
    );
}

#[test]
fn valid_json_still_parses() {
    assert_eq!(
        json::parse("  {\"a\": [1, 2.5, true, null, \"x\"]}  ")
            .unwrap()
            .to_python_compact(),
        r#"{"a":[1,2.5,true,null,"x"]}"#
    );
    assert_eq!(json::parse("0").unwrap(), json::JsonValue::Int(0));
    assert_eq!(json::parse("-0").unwrap(), json::JsonValue::Int(0));
    assert_eq!(json::parse("1e2").unwrap(), json::JsonValue::Float(100.0));
    assert_eq!(
        json::parse("\"\\u4e2d\\u6587\"").unwrap().as_str(),
        Some("中文")
    );
    assert_eq!(
        json::parse("\"\\ud83d\\ude00\"").unwrap().as_str(),
        Some("😀")
    );
    assert_eq!(json::parse("\"a\\/b\"").unwrap().as_str(), Some("a/b"));
}
