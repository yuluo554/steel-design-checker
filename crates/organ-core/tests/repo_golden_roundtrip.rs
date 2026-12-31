//! Golden round-trip over *real* CLI output captured from the legacy repos
//! (byteproof 15 organs + list, speccalc list + 17 steel-member checks,
//! clauseproof 6 organs). Requirement: parse the captured JSON, write it back
//! with organ-core's writer, and get the exact same bytes — which exercises
//! key order, nested indentation, unicode, floats, nulls and booleans on real
//! product payloads.

use organ_core::json;
use std::fs;
use std::path::{Path, PathBuf};

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
}

fn collect_json(dir: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_json(&path, out);
            } else if path.extension().and_then(|e| e.to_str()) == Some("json")
                && path.file_name().and_then(|n| n.to_str()) != Some("manifest.json")
                && !path.starts_with(golden_dir().join("edge"))
                && !path.to_string_lossy().contains("parse_errors")
            {
                out.push(path);
            }
        }
    }
}

#[test]
fn real_repo_outputs_roundtrip_byte_for_byte() {
    let root = golden_dir();
    let mut files = Vec::new();
    for repo in ["byteproof", "speccalc", "clauseproof"] {
        collect_json(&root.join(repo), &mut files);
    }
    files.sort();
    assert!(
        files.len() >= 38,
        "expected at least 38 golden files, found {}",
        files.len()
    );
    let mut checked = 0usize;
    let mut failures = Vec::new();
    for path in &files {
        let text = fs::read_to_string(path).expect("golden file");
        match json::parse(&text) {
            Ok(value) => {
                let actual = value.to_python_line();
                if actual != text {
                    let a = actual.as_bytes();
                    let b = text.as_bytes();
                    let off = a
                        .iter()
                        .zip(b.iter())
                        .position(|(x, y)| x != y)
                        .unwrap_or(a.len().min(b.len()));
                    failures.push(format!(
                        "{}: differs at byte {} (len {} vs {}): rust={:?} python={:?}",
                        path.display(),
                        off,
                        a.len(),
                        b.len(),
                        String::from_utf8_lossy(
                            &a[off.saturating_sub(20)..(off + 40).min(a.len())]
                        ),
                        String::from_utf8_lossy(
                            &b[off.saturating_sub(20)..(off + 40).min(b.len())]
                        ),
                    ));
                }
            }
            Err(e) => failures.push(format!("{}: parse error {}", path.display(), e)),
        }
        checked += 1;
    }
    assert!(
        failures.is_empty(),
        "{} of {} golden files differ:\n{}",
        failures.len(),
        checked,
        failures.join("\n")
    );
    println!("golden round-trip files: {}", checked);
}
