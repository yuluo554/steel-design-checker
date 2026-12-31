//! Shared command layer: the same functions back both the CLI and the GUI
//! (口径 D08): identical exception mapping, identical exit codes, identical text.

use crate::checklist;
use crate::engine::{result_exit_code, run_case};
use crate::kb::{load_kb_cached, KB};
use crate::parse::{load_ir, py_os_error_str};
use crate::rules::run_rules;
use crate::suite;
use crate::util::*;
use organ_core::json::JsonValue;
use std::collections::BTreeMap;
use std::fs;

pub fn load_kb_or_error(data_dir: &str) -> (Option<std::sync::Arc<KB>>, String) {
    let kb = load_kb_cached(data_dir);
    if kb.has_problems() {
        return (
            None,
            format!(
                "知识库存在 {} 项结构/引用问题，拒绝计算。先跑 `sdc selfcheck` 看明细。\n",
                kb.problems.len()
            ),
        );
    }
    (Some(kb), String::new())
}

/// Already-parsed parameter card -> (Result or None, exit code, error text).
pub fn run_card_command(
    data_dir: &str,
    card: &JsonValue,
    module: Option<&str>,
) -> (Option<JsonValue>, i32, String) {
    let mut card = card.clone();
    if let Some(m) = module {
        if !m.is_empty() && card.as_object().is_some() {
            let card_module = card.get("module").cloned().unwrap_or(JsonValue::Null);
            if card_module.truthy() {
                let cm = py_str_value(&card_module);
                if cm != m {
                    return (
                        None,
                        EXIT_BAD_INPUT,
                        format!("--module={} 与参数卡的 module={} 不一致\n", m, cm),
                    );
                }
            } else {
                card.set("module", JsonValue::str(m));
            }
        }
    }

    let (kb, error) = load_kb_or_error(data_dir);
    let kb = match kb {
        Some(kb) => kb,
        None => return (None, EXIT_BAD_INPUT, error),
    };

    match run_case(&kb, &card) {
        Ok(result) => {
            let code = result_exit_code(&result);
            (Some(result), code, String::new())
        }
        Err(e) => {
            if e.code == EXIT_BAD_INPUT {
                (
                    None,
                    EXIT_BAD_INPUT,
                    format!("参数卡不可用：{}\n", e.message),
                )
            } else {
                (
                    None,
                    EXIT_DEGRADED,
                    format!(
                        "计算未完成（数据不自洽）：{}\n免责声明：{}\n",
                        e.message,
                        crate::DISCLAIMER
                    ),
                )
            }
        }
    }
}

pub fn run_case_command(
    data_dir: &str,
    case_path: &str,
    module: Option<&str>,
) -> (Option<JsonValue>, i32, String) {
    let raw = match fs::read(case_path) {
        Ok(b) => b,
        Err(e) => {
            return (
                None,
                EXIT_BAD_INPUT,
                format!("参数卡读取失败：{}\n", py_os_error_str(&e, case_path)),
            )
        }
    };
    let card = match std::str::from_utf8(&raw) {
        Ok(text) => match organ_core::json::parse(text) {
            Ok(v) => v,
            Err(e) => {
                return (
                    None,
                    EXIT_BAD_INPUT,
                    format!("参数卡不是合法 JSON：{}（{}）\n", case_path, e),
                )
            }
        },
        Err(e) => {
            let pos = e.valid_up_to();
            return (
                None,
                EXIT_BAD_INPUT,
                format!(
                    "参数卡不是合法 JSON：{}（'utf-8' codec can't decode byte at position {}）\n",
                    case_path, pos
                ),
            );
        }
    };
    run_card_command(data_dir, &card, module)
}

pub fn check_command(data_dir: &str, ir_path: &str) -> (Option<JsonValue>, i32, String) {
    let (kb, error) = load_kb_or_error(data_dir);
    let kb = match kb {
        Some(kb) => kb,
        None => return (None, EXIT_BAD_INPUT, error),
    };
    let ir = match load_ir(ir_path) {
        Ok(v) => v,
        Err(e) => return (None, EXIT_BAD_INPUT, format!("核查未完成：{}\n", e.message)),
    };
    let report = match run_rules(&kb, &ir) {
        Ok(r) => r,
        Err(e) => return (None, EXIT_BAD_INPUT, format!("核查未完成：{}\n", e.message)),
    };
    let code = if report.get("conclusion").and_then(|v| v.as_str()) == Some("pass") {
        EXIT_OK
    } else {
        EXIT_DEGRADED
    };
    (Some(report), code, String::new())
}

pub fn checklist_command(
    data_dir: &str,
    ir_path: Option<&str>,
    answers_path: Option<&str>,
) -> (Option<JsonValue>, i32, String) {
    let (kb, error) = load_kb_or_error(data_dir);
    let kb = match kb {
        Some(kb) => kb,
        None => return (None, EXIT_BAD_INPUT, error),
    };
    let mut ir: Option<JsonValue> = None;
    if let Some(p) = ir_path.filter(|p| !p.is_empty()) {
        match load_ir(p) {
            Ok(v) => ir = Some(v),
            Err(e) => return (None, EXIT_BAD_INPUT, format!("IR 不可用：{}\n", e.message)),
        }
    }
    let mut answers: Option<BTreeMap<String, JsonValue>> = None;
    if let Some(p) = answers_path.filter(|p| !p.is_empty()) {
        let raw = match fs::read(p) {
            Ok(b) => b,
            Err(e) => {
                return (
                    None,
                    EXIT_BAD_INPUT,
                    format!("人工答复读取失败：{}\n", py_os_error_str(&e, p)),
                )
            }
        };
        let text = String::from_utf8_lossy(&raw).into_owned();
        let parsed = match organ_core::json::parse(&text) {
            Ok(v) => v,
            Err(e) => {
                return (
                    None,
                    EXIT_BAD_INPUT,
                    format!("人工答复不是合法 JSON：{}（{}）\n", p, e),
                )
            }
        };
        let pairs = match parsed.as_object() {
            Some(pairs) => pairs,
            None => {
                return (
                    None,
                    EXIT_BAD_INPUT,
                    "人工答复需要 {条目 id: 判定} 对象\n".to_string(),
                )
            }
        };
        let mut map = BTreeMap::new();
        for (k, v) in pairs {
            map.insert(k.clone(), v.clone());
        }
        answers = Some(map);
    }

    let report = match checklist::build_report(&kb, ir.as_ref(), answers.as_ref()) {
        Ok(r) => r,
        Err(e) => {
            return (
                None,
                EXIT_BAD_INPUT,
                format!("检查单未完成：{}\n", e.message),
            )
        }
    };
    let ir_used = matches!(report.get("ir_used"), Some(JsonValue::Bool(true)));
    let chapters_missing = report
        .get("summary")
        .and_then(|s| s.get("chapters_missing"))
        .and_then(|v| v.as_array())
        .map(|a| !a.is_empty())
        .unwrap_or(false);
    let degraded = !ir_used || chapters_missing;
    (
        Some(report),
        if degraded { EXIT_DEGRADED } else { EXIT_OK },
        String::new(),
    )
}

pub fn bench_suite_command(
    data_dir: &str,
    workdir: Option<&str>,
    sweep_only: bool,
    as_markdown: bool,
    allow_indeterminate: bool,
) -> (Option<JsonValue>, i32, String) {
    let (kb, error) = load_kb_or_error(data_dir);
    let kb = match kb {
        Some(kb) => kb,
        None => return (None, EXIT_BAD_INPUT, error),
    };
    if as_markdown && sweep_only {
        return (
            None,
            EXIT_BAD_INPUT,
            "bench --sweep 没有指标表：--markdown 只对 --all 有意义\n".to_string(),
        );
    }
    let report = match suite::build_report(&kb, data_dir, workdir, allow_indeterminate) {
        Ok(r) => r,
        Err(e) => {
            return (
                None,
                EXIT_BAD_INPUT,
                format!("套件输入不可用：{}\n", e.message),
            )
        }
    };
    let code = if sweep_only {
        suite::sweep_exit_code(&report)
    } else {
        report
            .get("exit_code")
            .and_then(|v| v.as_i64())
            .unwrap_or(1) as i32
    };
    (Some(report), code, String::new())
}

pub fn export_command(paragraphs: &[String], out_path: &str) -> (Option<String>, i32, String) {
    match crate::report::export_docx(paragraphs, out_path) {
        Ok(written) => (Some(written), EXIT_OK, String::new()),
        Err(e) => (None, EXIT_BAD_INPUT, format!("{}\n", e.message)),
    }
}
