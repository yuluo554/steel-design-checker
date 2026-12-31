//! Shared test helpers: temporary data dirs built from fixture records.
#![allow(dead_code)]

use organ_core::json::JsonValue;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

pub fn repo_root() -> PathBuf {
    let raw = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
    // Windows canonicalize yields \\?\C:\... — strip the verbatim prefix so
    // string joins with '/' stay valid for std::fs.
    let text = raw.to_string_lossy().into_owned();
    let stripped = text
        .strip_prefix("\\\\?\\")
        .map(|s| s.to_string())
        .unwrap_or(text);
    PathBuf::from(stripped)
}

pub fn data_dir() -> String {
    repo_root().join("data").to_string_lossy().into_owned()
}

pub fn fixtures_dir(name: &str) -> String {
    repo_root()
        .join("fixtures")
        .join(name)
        .to_string_lossy()
        .into_owned()
}

pub fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("sdc-test-{}-{}-{}", std::process::id(), tag, n));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

pub fn copy_dir_all(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).expect("mkdir");
    for entry in fs::read_dir(src).expect("read_dir") {
        let entry = entry.expect("entry");
        let to = dst.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir_all(&entry.path(), &to);
        } else {
            fs::copy(entry.path(), &to).expect("copy file");
        }
    }
}

/// A minimal valid all-pending dataset (mirrors the legacy tests/_helpers.py).
pub fn pending_records() -> JsonValue {
    let clause = JsonValue::obj(vec![
        ("id", JsonValue::str("GB50017-2017:7.6.3")),
        ("standard", JsonValue::str("GB 50017-2017")),
        ("standard_title", JsonValue::str("钢结构设计标准")),
        ("clause_no", JsonValue::str("7.6.3")),
        ("title", JsonValue::str("角焊缝强度计算")),
        ("kind", JsonValue::str("formula")),
        ("status", JsonValue::str("pending")),
        (
            "gist",
            JsonValue::str("角焊缝承载力按有效截面计算（测试夹具要点，非规范原文）"),
        ),
        ("symbols", JsonValue::arr(vec![JsonValue::str("h_e")])),
        (
            "tables",
            JsonValue::arr(vec![JsonValue::str("T-fillet-weld-value")]),
        ),
    ]);
    let formula = JsonValue::obj(vec![
        ("id", JsonValue::str("F-FILLET-POSITIVE")),
        ("clause_id", JsonValue::str("GB50017-2017:7.6.3")),
        ("expr", JsonValue::str("N / (h_e * l_w) <= beta_f * f_f_w")),
        ("symbols", JsonValue::arr(vec![JsonValue::str("h_e")])),
        ("applies_to", JsonValue::str("fillet_weld")),
        ("status", JsonValue::str("pending")),
    ]);
    let symbol = JsonValue::obj(vec![
        ("symbol", JsonValue::str("h_e")),
        ("name_zh", JsonValue::str("角焊缝有效厚度")),
        ("unit", JsonValue::str("mm")),
        ("definition", JsonValue::str("h_e = 0.7 * h_f")),
        ("clause_id", JsonValue::str("GB50017-2017:7.6.3")),
        ("status", JsonValue::str("pending")),
    ]);
    let table = JsonValue::obj(vec![
        ("id", JsonValue::str("T-fillet-weld-value")),
        ("clause", JsonValue::str("GB50017-2017:7.6.3")),
        ("title", JsonValue::str("角焊缝强度设计值")),
        ("axes", JsonValue::arr(vec![JsonValue::str("steel_grade")])),
        ("values", JsonValue::arr(vec![])),
        ("interpolation", JsonValue::str("group")),
        ("status", JsonValue::str("pending")),
    ]);
    let case = JsonValue::obj(vec![
        ("case_id", JsonValue::str("CASE-A2-FILLET-001")),
        ("module", JsonValue::str("fillet_weld")),
        (
            "inputs",
            JsonValue::obj(vec![
                ("h_f", JsonValue::float(8.0)),
                ("l_w", JsonValue::float(240.0)),
                ("N", JsonValue::float(420000.0)),
            ]),
        ),
        (
            "expected",
            JsonValue::obj(vec![
                ("ratio", JsonValue::float(0.83)),
                ("conclusion", JsonValue::str("satisfied")),
            ]),
        ),
        ("status", JsonValue::str("pending")),
    ]);
    JsonValue::obj(vec![
        ("clauses", JsonValue::arr(vec![clause])),
        ("formulas", JsonValue::arr(vec![formula])),
        ("symbols", JsonValue::arr(vec![symbol])),
        ("tables", JsonValue::arr(vec![table])),
        ("cases", JsonValue::arr(vec![case])),
    ])
}

pub fn verified_by() -> JsonValue {
    JsonValue::obj(vec![
        ("channel", JsonValue::str("建标库")),
        (
            "url",
            JsonValue::str("https://example.invalid/gb50017/7.6.3"),
        ),
        ("date", JsonValue::str("2026-10-06")),
        ("note", JsonValue::str("测试夹具：模拟已核对")),
    ])
}

pub fn set_verified(rec: &mut JsonValue) {
    rec.set("status", JsonValue::str("verified"));
    rec.set("verified_by", verified_by());
}

pub fn records_mut<'a>(recs: &'a mut JsonValue, key: &str) -> &'a mut Vec<JsonValue> {
    match recs {
        JsonValue::Object(pairs) => pairs
            .iter_mut()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
            .and_then(|v| match v {
                JsonValue::Array(items) => Some(items),
                _ => None,
            })
            .expect("records key"),
        _ => panic!("records must be object"),
    }
}

pub fn field_mut<'a>(v: &'a mut JsonValue, key: &str) -> &'a mut JsonValue {
    match v {
        JsonValue::Object(pairs) => pairs
            .iter_mut()
            .find(|(k, _)| k == key)
            .map(|(_, val)| val)
            .expect("object key"),
        _ => panic!("must be object"),
    }
}

pub fn remove_field(v: &mut JsonValue, key: &str) {
    if let JsonValue::Object(pairs) = v {
        pairs.retain(|(k, _)| k != key);
    }
}

pub fn write_records(data_dir: &Path, subdir: &str, records: &JsonValue) {
    let dir = data_dir.join(subdir);
    fs::create_dir_all(&dir).expect("mkdir");
    fs::write(dir.join("records.json"), records.to_python()).expect("write records");
}

/// Creates <base>/data with the six standard subdirs and the given records.
pub fn make_data_dir(base: &Path, records: &JsonValue) -> String {
    let data = base.join("data");
    for sub in [
        "clauses",
        "tables",
        "symbols",
        "formulas",
        "rules",
        "checklist",
        "cases",
        "selfcheck",
    ] {
        fs::create_dir_all(data.join(sub)).expect("mkdir subdir");
    }
    if let JsonValue::Object(pairs) = records {
        for (sub, items) in pairs {
            write_records(&data, sub, items);
        }
    }
    data.to_string_lossy().into_owned()
}

pub fn write_raw(data_dir: &Path, rel: &str, payload: &[u8]) {
    let path = data_dir.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("mkdir parents");
    }
    fs::write(path, payload).expect("write raw");
}

/// Rewrites status for records whose id_field is in ids (like legacy patch_status).
pub fn patch_status(data_dir: &str, subdir: &str, id_field: &str, ids: &[&str], status: &str) {
    let dir = Path::new(data_dir).join(subdir);
    let mut names: Vec<String> = fs::read_dir(&dir)
        .expect("read dir")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".json"))
        .collect();
    names.sort();
    let mut matched = 0usize;
    for name in names {
        let path = dir.join(&name);
        let text = fs::read_to_string(&path).expect("read");
        let mut payload = organ_core::json::parse(&text).expect("parse");
        let items: &mut Vec<JsonValue> = match &mut payload {
            JsonValue::Array(items) => items,
            _ => continue,
        };
        for rec in items.iter_mut() {
            if let Some(id) = rec.get(id_field).and_then(|v| v.as_str()) {
                if ids.contains(&id) {
                    rec.set("status", JsonValue::str(status));
                    matched += 1;
                }
            }
        }
        fs::write(&path, payload.to_python()).expect("write");
    }
    assert!(matched > 0, "no record matched: {:?}", ids);
}

pub fn read_json(path: impl AsRef<Path>) -> JsonValue {
    let text = fs::read_to_string(path.as_ref()).expect("read json file");
    organ_core::json::parse(&text).expect("parse json file")
}

/// Copies fixtures/kb into <base>/data (fresh temp KB).
pub fn fixture_kb_copy(base: &Path) -> String {
    let target = base.join("data");
    copy_dir_all(&repo_root().join("fixtures").join("kb"), &target);
    target.to_string_lossy().into_owned()
}

pub fn paras(texts: &[&str]) -> Vec<JsonValue> {
    texts
        .iter()
        .enumerate()
        .map(|(i, t)| {
            JsonValue::obj(vec![
                ("index", JsonValue::int(i as i64)),
                ("line", JsonValue::int(i as i64 + 1)),
                ("text", JsonValue::str(*t)),
            ])
        })
        .collect()
}

pub fn arr_strs(v: &JsonValue, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(|x| x.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

pub fn flag(v: &JsonValue, key: &str) -> bool {
    matches!(v.get(key), Some(JsonValue::Bool(true)))
}
