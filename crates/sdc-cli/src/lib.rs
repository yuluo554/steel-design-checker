//! sdc-cli: byte-compatible CLI for steel-design-checker (argparse-compatible
//! argument handling, exit codes 0/1/2, stdout/stderr text-mode CRLF on Windows).

mod help_texts;

use help_texts::*;
use organ_core::json::JsonValue;
use sdc_core::bench;
use sdc_core::checklist;
use sdc_core::commands;
use sdc_core::engine;
use sdc_core::kb::MODULES;
use sdc_core::parse::{build_ir, card_gaps, default_ir_path, write_ir};
use sdc_core::paths::{find_data_dir, join, stem};
use sdc_core::report;
use sdc_core::rules;
use sdc_core::selfcheck;
use sdc_core::suite;
use sdc_core::synth;
use sdc_core::util::*;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

thread_local! {
    static CAPTURE: RefCell<Option<(Vec<u8>, Vec<u8>)>> = const { RefCell::new(None) };
}

type Args = BTreeMap<String, String>;

fn crlf(text: &str) -> String {
    if cfg!(windows) {
        text.replace('\n', "\r\n")
    } else {
        text.to_string()
    }
}

fn write_out(bytes: &[u8]) {
    let captured = CAPTURE.with(|c| {
        let mut cell = c.borrow_mut();
        if let Some((out, _)) = cell.as_mut() {
            out.extend_from_slice(bytes);
            true
        } else {
            false
        }
    });
    if !captured {
        let mut so = std::io::stdout();
        let _ = so.write_all(bytes);
        let _ = so.flush();
    }
}

fn write_err(bytes: &[u8]) {
    let captured = CAPTURE.with(|c| {
        let mut cell = c.borrow_mut();
        if let Some((_, err)) = cell.as_mut() {
            err.extend_from_slice(bytes);
            true
        } else {
            false
        }
    });
    if !captured {
        let mut se = std::io::stderr();
        let _ = se.write_all(bytes);
        let _ = se.flush();
    }
}

fn out_stdout(text: &str) {
    write_out(crlf(text).as_bytes());
}

fn emit(text: &str) {
    out_stdout(&format!("{}\n", text));
}

fn err_raw(text: &str) {
    write_err(crlf(text).as_bytes());
}

fn usage_of(help: &str) -> String {
    let idx = help.find("\n\n").unwrap_or(help.len());
    help[..idx].to_string()
}

fn argparse_error(usage: &str, prog: &str, msg: &str) -> i32 {
    err_raw(&format!("{}\n{}: error: {}\n", usage, prog, msg));
    2
}

fn flag(args: &Args, name: &str) -> bool {
    args.contains_key(name)
}

struct SubResult {
    args: Args,
    extras: Vec<String>,
}

fn parse_sub(
    cmd: &str,
    help: &str,
    argv: &[String],
    value_opts: &[(&str, bool)],
    flag_opts: &[&str],
    choices: &[(&str, &[&str])],
    int_opts: &[&str],
) -> Result<SubResult, i32> {
    let usage = usage_of(help);
    let prog = format!("sdc {}", cmd);
    let mut out: Args = BTreeMap::new();
    let mut extras: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < argv.len() {
        let tok = &argv[i];
        if tok == "-h" || tok == "--help" {
            emit(help);
            return Err(0);
        }
        if let Some(rest) = tok.strip_prefix("--") {
            let (name, inline) = match rest.split_once('=') {
                Some((n, v)) => (format!("--{}", n), Some(v.to_string())),
                None => (format!("--{}", rest), None),
            };
            if let Some((_, _)) = value_opts.iter().find(|(n, _)| *n == name.as_str()) {
                let value = match inline {
                    Some(v) => v,
                    None => {
                        let next = argv.get(i + 1);
                        let next_is_opt = match next {
                            Some(t) => {
                                t.starts_with('-') && t.len() > 1 && t.parse::<f64>().is_err()
                            }
                            None => true,
                        };
                        if next_is_opt {
                            return Err(argparse_error(
                                &usage,
                                &prog,
                                &format!("argument {}: expected one argument", name),
                            ));
                        }
                        i += 1;
                        argv[i].clone()
                    }
                };
                if let Some((_, allowed)) = choices.iter().find(|(n, _)| *n == name.as_str()) {
                    if !allowed.contains(&value.as_str()) {
                        let list = allowed
                            .iter()
                            .map(|s| format!("'{}'", s))
                            .collect::<Vec<_>>()
                            .join(", ");
                        return Err(argparse_error(
                            &usage,
                            &prog,
                            &format!(
                                "argument {}: invalid choice: '{}' (choose from {})",
                                name, value, list
                            ),
                        ));
                    }
                }
                if int_opts.contains(&name.as_str()) && value.parse::<i64>().is_err() {
                    return Err(argparse_error(
                        &usage,
                        &prog,
                        &format!("argument {}: invalid int value: '{}'", name, value),
                    ));
                }
                out.insert(name, value);
                i += 1;
                continue;
            }
            if flag_opts.contains(&name.as_str()) {
                if let Some(v) = inline {
                    return Err(argparse_error(
                        &usage,
                        &prog,
                        &format!("argument {}: ignored explicit argument '{}'", name, v),
                    ));
                }
                out.insert(name, "1".to_string());
                i += 1;
                continue;
            }
            extras.push(tok.clone());
            i += 1;
            continue;
        }
        extras.push(tok.clone());
        i += 1;
    }
    let missing: Vec<String> = value_opts
        .iter()
        .filter(|(n, req)| *req && !out.contains_key(*n))
        .map(|(n, _)| n.to_string())
        .collect();
    if !missing.is_empty() {
        return Err(argparse_error(
            &usage,
            &prog,
            &format!(
                "the following arguments are required: {}",
                missing.join(", ")
            ),
        ));
    }
    Ok(SubResult { args: out, extras })
}

struct TopArgs {
    data_dir: Option<String>,
    command: String,
    rest: Vec<String>,
    top_extras: Vec<String>,
}

fn parse_top(argv: &[String]) -> Result<TopArgs, i32> {
    let top_usage = usage_of(HELP_TOP);
    let mut data_dir: Option<String> = None;
    let mut top_extras: Vec<String> = Vec::new();
    let mut i = 0usize;
    let choices = [
        "selfcheck",
        "synth",
        "run",
        "bench",
        "parse",
        "check",
        "checklist",
        "report",
        "gui",
    ];
    while i < argv.len() {
        let tok = &argv[i];
        if tok == "-h" || tok == "--help" {
            emit(HELP_TOP);
            return Err(0);
        }
        if tok == "--version" {
            emit(&format!("sdc {}", sdc_core::VERSION));
            return Err(0);
        }
        if tok == "--data-dir" || tok.starts_with("--data-dir=") {
            let value = if let Some(v) = tok.strip_prefix("--data-dir=") {
                v.to_string()
            } else {
                let next = argv.get(i + 1);
                let next_is_opt = match next {
                    Some(t) => t.starts_with('-') && t.len() > 1 && t.parse::<f64>().is_err(),
                    None => true,
                };
                if next_is_opt {
                    return Err(argparse_error(
                        &top_usage,
                        "sdc",
                        "argument --data-dir: expected one argument",
                    ));
                }
                i += 1;
                argv[i].clone()
            };
            data_dir = Some(value);
            i += 1;
            continue;
        }
        if tok.starts_with('-') && tok != "-" {
            top_extras.push(tok.clone());
            i += 1;
            continue;
        }
        if !choices.contains(&tok.as_str()) {
            let list = choices
                .iter()
                .map(|s| format!("'{}'", s))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(argparse_error(
                &top_usage,
                "sdc",
                &format!(
                    "argument command: invalid choice: '{}' (choose from {})",
                    tok, list
                ),
            ));
        }
        let rest = argv[i + 1..].to_vec();
        return Ok(TopArgs {
            data_dir,
            command: tok.clone(),
            rest,
            top_extras,
        });
    }
    if !top_extras.is_empty() {
        return Err(argparse_error(
            &top_usage,
            "sdc",
            &format!("unrecognized arguments: {}", top_extras.join(" ")),
        ));
    }
    out_stdout(&format!("{}\n", HELP_TOP));
    Err(2)
}

type SubSpec = (
    &'static str,
    &'static [(&'static str, bool)],
    &'static [&'static str],
    &'static [&'static str],
);

fn sub_spec(cmd: &str) -> SubSpec {
    match cmd {
        "selfcheck" => (HELP_SELFCHECK, &[], &["--json"], &[]),
        "synth" => (HELP_SYNTH, &[("--seed", false)], &["--check"], &["--seed"]),
        "run" => (
            HELP_RUN,
            &[("--case", true), ("--module", false)],
            &["--json"],
            &[],
        ),
        "bench" => (
            HELP_BENCH,
            &[("--ir-dir", false), ("--workdir", false)],
            &[
                "--cases",
                "--allow-indeterminate",
                "--parse",
                "--audit",
                "--sweep",
                "--all",
                "--markdown",
                "--json",
            ],
            &[],
        ),
        "parse" => (
            HELP_PARSE,
            &[
                ("--doc", false),
                ("--dir", false),
                ("--out", false),
                ("--out-dir", false),
                ("--module", false),
            ],
            &["--json"],
            &[],
        ),
        "check" => (
            HELP_CHECK,
            &[("--ir", true), ("--out", false)],
            &["--json"],
            &[],
        ),
        "checklist" => (
            HELP_CHECKLIST,
            &[("--ir", false), ("--answers", false), ("--out", false)],
            &["--json"],
            &[],
        ),
        "report" => (
            HELP_REPORT,
            &[("--case", true), ("--module", false), ("--out", true)],
            &[],
            &[],
        ),
        "gui" => (HELP_GUI, &[("--screenshot", false)], &[], &[]),
        _ => (HELP_TOP, &[], &[], &[]),
    }
}

pub fn run(argv: &[String]) -> i32 {
    let top = match parse_top(argv) {
        Ok(t) => t,
        Err(code) => return code,
    };
    let (help, value_opts, flag_opts, int_opts) = sub_spec(&top.command);
    let choices: Vec<(&str, &[&str])> =
        if top.command == "run" || top.command == "parse" || top.command == "report" {
            vec![("--module", MODULES)]
        } else {
            vec![]
        };
    let sub = match parse_sub(
        &top.command,
        help,
        &top.rest,
        value_opts,
        flag_opts,
        &choices,
        int_opts,
    ) {
        Ok(s) => s,
        Err(code) => return code,
    };
    let mut extras = top.top_extras;
    extras.extend(sub.extras);
    if !extras.is_empty() {
        return argparse_error(
            &usage_of(HELP_TOP),
            "sdc",
            &format!("unrecognized arguments: {}", extras.join(" ")),
        );
    }
    let args = sub.args;

    let data_dir = match find_data_dir(top.data_dir.as_deref()) {
        Ok(p) => p.to_string_lossy().into_owned(),
        Err(e) => {
            err_raw(&format!("{}\n", e.message));
            return 2;
        }
    };
    if !Path::new(&data_dir).join("clauses").is_dir() {
        err_raw(&format!("数据目录不可用：{}（缺少 clauses/）\n", data_dir));
        return 2;
    }

    match top.command.as_str() {
        "selfcheck" => cmd_selfcheck(&data_dir, &args),
        "synth" => cmd_synth(&data_dir, &args),
        "run" => cmd_run(&data_dir, &args),
        "bench" => cmd_bench(&data_dir, &args),
        "parse" => cmd_parse(&args),
        "check" => cmd_check(&data_dir, &args),
        "checklist" => cmd_checklist(&data_dir, &args),
        "report" => cmd_report(&data_dir, &args),
        "gui" => cmd_gui(&data_dir, &args),
        other => {
            err_raw(&format!("未知命令：{}\n", other));
            2
        }
    }
}

fn cmd_selfcheck(data_dir: &str, args: &Args) -> i32 {
    let report = selfcheck::build_report(data_dir);
    if flag(args, "--json") {
        emit(&dumps_sorted(&report));
    } else {
        emit(&selfcheck::render_text(&report));
    }
    if matches!(report.get("ok"), Some(JsonValue::Bool(true))) {
        0
    } else {
        1
    }
}

fn cmd_synth(data_dir: &str, args: &Args) -> i32 {
    let seed: i64 = args
        .get("--seed")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(synth::DEFAULT_SEED as i64);
    if flag(args, "--check") {
        let problems = synth::compare_corpus(data_dir, Some(seed as u64));
        if !problems.is_empty() {
            emit(&format!(
                "合成语料与固定 seed 重生成结果不一致（seed={}）：",
                seed
            ));
            for p in &problems {
                emit(&format!("  - {}", p));
            }
            return 1;
        }
        emit(&format!("合成语料位级一致（seed={}）。", seed));
        return 0;
    }
    let out_dir = join(data_dir, "synth");
    match synth::generate_corpus(&out_dir, seed as u64) {
        Ok(manifest) => {
            let doc_count = manifest
                .get("doc_count")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let clean = manifest
                .get("clean_count")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let injected = manifest
                .get("injected_count")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            emit(&format!(
                "已生成合成语料 {} 份（干净 {} / 含注入 {}），seed={}",
                doc_count, clean, injected, seed
            ));
            if let Some(pairs) = manifest.get("injection_counts").and_then(|v| v.as_object()) {
                let mut keys: Vec<&String> = pairs.iter().map(|(k, _)| k).collect();
                keys.sort();
                for k in keys {
                    let n = pairs
                        .iter()
                        .find(|(kk, _)| kk == k)
                        .unwrap()
                        .1
                        .as_i64()
                        .unwrap_or(0);
                    emit(&format!("  {:<28} {} 处", k, n));
                }
            }
            0
        }
        Err(e) => {
            err_raw(&format!("{}\n", e.message));
            2
        }
    }
}

fn cmd_run(data_dir: &str, args: &Args) -> i32 {
    let case_path = args.get("--case").cloned().unwrap_or_default();
    let module = args.get("--module").map(|s| s.as_str());
    let (result, rc, error) = commands::run_case_command(data_dir, &case_path, module);
    match result {
        None => {
            err_raw(&error);
            rc
        }
        Some(r) => {
            if flag(args, "--json") {
                emit(&dumps_sorted(&r));
            } else {
                emit(&engine::render_result(&r));
            }
            rc
        }
    }
}

fn cmd_report(data_dir: &str, args: &Args) -> i32 {
    let case_path = args.get("--case").cloned().unwrap_or_default();
    let out_path = args.get("--out").cloned().unwrap_or_default();
    let module = args.get("--module").map(|s| s.as_str());
    let (result, rc, error) = commands::run_case_command(data_dir, &case_path, module);
    let result = match result {
        None => {
            err_raw(&error);
            return rc;
        }
        Some(r) => r,
    };
    let body = report::result_body(&result, &case_path);
    let (written, export_rc, error) = commands::export_command(&body, &out_path);
    let written = match written {
        None => {
            err_raw(&error);
            return export_rc;
        }
        Some(w) => w,
    };
    emit(&format!("验算书已导出：{}", written));
    let conclusion = result
        .get("conclusion")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let ratio_s = if conclusion == "blocked" {
        "不出数值（blocked）".to_string()
    } else {
        match result.get("ratio") {
            Some(JsonValue::Float(f)) => py_float_repr(*f),
            Some(other) => py_str_value(other),
            None => "None".to_string(),
        }
    };
    let basis_len = result
        .get("basis")
        .and_then(|v| v.as_array())
        .map(|a| a.len())
        .unwrap_or(0);
    emit(&format!(
        "结论：{}；比值：{}；依据条款 {} 条；免责声明已强制写入。",
        conclusion, ratio_s, basis_len
    ));
    rc
}

fn cmd_check(data_dir: &str, args: &Args) -> i32 {
    let ir_path = args.get("--ir").cloned().unwrap_or_default();
    let (report_opt, code, error) = commands::check_command(data_dir, &ir_path);
    let report_v = match report_opt {
        None => {
            err_raw(&error);
            return code;
        }
        Some(r) => r,
    };
    if flag(args, "--json") {
        emit(&dumps_sorted(&report_v));
    } else {
        emit(&rules::render_report(&report_v));
    }
    let export_rc = match args.get("--out") {
        None => 0,
        Some(out) => {
            let body = report::check_body(&report_v);
            let (written, ecode, eerr) = commands::export_command(&body, out);
            match written {
                None => {
                    err_raw(&eerr);
                    ecode
                }
                Some(w) => {
                    emit(&format!("docx 已导出：{}", w));
                    ecode
                }
            }
        }
    };
    code.max(export_rc)
}

fn cmd_checklist(data_dir: &str, args: &Args) -> i32 {
    let ir_path = args.get("--ir").filter(|s| !s.is_empty()).cloned();
    let answers = args.get("--answers").filter(|s| !s.is_empty()).cloned();
    let (report_opt, code, error) =
        commands::checklist_command(data_dir, ir_path.as_deref(), answers.as_deref());
    let report_v = match report_opt {
        None => {
            err_raw(&error);
            return code;
        }
        Some(r) => r,
    };
    if flag(args, "--json") {
        emit(&dumps_sorted(&report_v));
    } else {
        emit(&checklist::render_text(&report_v));
    }
    let export_rc = match args.get("--out") {
        None => 0,
        Some(out) => {
            let body = report::checklist_body(&report_v, ir_path.as_deref().unwrap_or(""));
            let (written, ecode, eerr) = commands::export_command(&body, out);
            match written {
                None => {
                    err_raw(&eerr);
                    ecode
                }
                Some(w) => {
                    emit(&format!("docx 已导出：{}", w));
                    ecode
                }
            }
        }
    };
    code.max(export_rc)
}

fn cmd_parse(args: &Args) -> i32 {
    let doc = args.get("--doc").filter(|s| !s.is_empty()).cloned();
    let doc_dir = args.get("--dir").filter(|s| !s.is_empty()).cloned();
    if doc.is_some() == doc_dir.is_some() {
        err_raw("parse 需要 --doc 或 --dir 二者之一（单文档 / 批量）\n");
        return 2;
    }
    let targets: Vec<String>;
    if let Some(d) = &doc {
        targets = vec![d.clone()];
    } else {
        let dir = doc_dir.clone().unwrap();
        let dir_path = Path::new(&dir);
        if !dir_path.is_dir() {
            err_raw(&format!("文档目录不存在：{}\n", dir));
            return 2;
        }
        let mut names: Vec<String> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(dir_path) {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                let lower = name.to_lowercase();
                if lower.ends_with(".docx") || lower.ends_with(".txt") || lower.ends_with(".md") {
                    names.push(name);
                }
            }
        }
        names.sort();
        targets = names.iter().map(|n| join(&dir, n)).collect();
        if targets.is_empty() {
            err_raw(&format!(
                "目录里没有可解析的文档（支持 .docx, .txt, .md）：{}\n",
                dir
            ));
            return 2;
        }
    }
    let mut failures = 0usize;
    let out = args.get("--out").filter(|s| !s.is_empty()).cloned();
    let ir_dir = args.get("--out-dir").filter(|s| !s.is_empty()).cloned();
    let module = args.get("--module").map(|s| s.as_str());
    let as_json = flag(args, "--json");
    for path in &targets {
        let ir = match build_ir(path) {
            Ok(ir) => ir,
            Err(e) => {
                err_raw(&format!("{}：文档不可读：{}\n", path, e.message));
                failures += 1;
                continue;
            }
        };
        let target = if doc.is_some() {
            match &out {
                Some(o) => o.clone(),
                None => default_ir_path(path),
            }
        } else {
            let stem_ = stem(path);
            join(
                ir_dir.as_deref().unwrap_or(".tmp_parse"),
                &format!("{}.ir.json", stem_),
            )
        };
        let written = match write_ir(&ir, &target) {
            Ok(w) => w,
            Err(e) => {
                err_raw(&format!("{}\n", e.message));
                failures += 1;
                continue;
            }
        };
        if as_json {
            emit(&dumps_sorted(&ir));
        } else if doc.is_some() {
            emit(&ir_summary(&ir, module));
            emit(&format!("IR 已写入：{}", written));
        } else {
            let doc_obj = ir.get("doc").cloned().unwrap_or(JsonValue::obj(vec![]));
            let name = doc_obj.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let pc = doc_obj
                .get("paragraph_count")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let slots = ir
                .get("slots")
                .and_then(|v| v.as_object())
                .map(|p| p.len())
                .unwrap_or(0);
            let conflicts = ir
                .get("conflicts")
                .and_then(|v| v.as_array())
                .map(|a| a.len())
                .unwrap_or(0);
            let dropped = ir
                .get("dropped")
                .and_then(|v| v.as_array())
                .map(|a| a.len())
                .unwrap_or(0)
                + ir.get("card_dropped")
                    .and_then(|v| v.as_array())
                    .map(|a| a.len())
                    .unwrap_or(0);
            emit(&format!(
                "{:<12} 段落 {:>2} 槽位 {:>2} 冲突 {} 丢弃 {} → {}",
                name, pc, slots, conflicts, dropped, written
            ));
        }
    }
    if failures == 0 {
        0
    } else if failures == targets.len() {
        2
    } else {
        1
    }
}

fn ir_summary(ir: &JsonValue, module: Option<&str>) -> String {
    let doc = ir.get("doc").cloned().unwrap_or(JsonValue::obj(vec![]));
    let name = doc.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let pc = doc
        .get("paragraph_count")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let sha = doc.get("sha256").and_then(|v| v.as_str()).unwrap_or("");
    let sha12: String = sha.chars().take(12).collect();
    let mut lines: Vec<String> = vec![format!("文档：{}（{} 段，sha256={}）", name, pc, sha12)];
    let sorted_pairs = |obj: Option<&JsonValue>| -> Vec<(String, String)> {
        let mut pairs: Vec<(String, String)> = obj
            .and_then(|v| v.as_object())
            .map(|p| {
                p.iter()
                    .map(|(k, v)| (k.clone(), py_str_value(v)))
                    .collect()
            })
            .unwrap_or_default();
        pairs.sort_by(|a, b| a.0.cmp(&b.0));
        pairs
    };
    let slots_pairs = sorted_pairs(ir.get("slots"));
    let slot_s = if slots_pairs.is_empty() {
        "无".to_string()
    } else {
        slots_pairs
            .iter()
            .map(|(k, v)| format!("{}={}", k, v))
            .collect::<Vec<_>>()
            .join(", ")
    };
    lines.push(format!("抽到槽位 {} 个：{}", slots_pairs.len(), slot_s));
    if let Some(JsonValue::Array(conflicts)) = ir.get("conflicts") {
        for c in conflicts {
            let slot = c.get("slot").and_then(|v| v.as_str()).unwrap_or("");
            let values: Vec<String> = c
                .get("values")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().map(py_str_value).collect())
                .unwrap_or_default();
            let paras: Vec<String> = c
                .get("paras")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().map(py_str_value).collect())
                .unwrap_or_default();
            lines.push(format!(
                "同槽位多值：{} → {}（段落 {}）",
                slot,
                values.join(", "),
                paras.join(", ")
            ));
        }
    }
    if let Some(JsonValue::Array(dropped)) = ir.get("dropped") {
        if !dropped.is_empty() {
            lines.push(format!(
                "白名单外丢弃 {} 处（留痕，不进参数卡）：",
                dropped.len()
            ));
            for item in dropped.iter().take(10) {
                let slot = item.get("slot").and_then(|v| v.as_str()).unwrap_or("");
                let value = item
                    .get("value")
                    .or_else(|| item.get("candidate"))
                    .cloned()
                    .unwrap_or(JsonValue::Null);
                let para = item
                    .get("para")
                    .or_else(|| item.get("paras"))
                    .cloned()
                    .unwrap_or_else(|| JsonValue::str("-"));
                let reason = item.get("reason").and_then(|v| v.as_str()).unwrap_or("");
                lines.push(format!(
                    "  - {}={}（第 {} 段）：{}",
                    slot,
                    py_str_value(&value),
                    py_str_value(&para),
                    reason
                ));
            }
            if dropped.len() > 10 {
                lines.push(format!("  …（其余 {} 处见 IR）", dropped.len() - 10));
            }
        }
    }
    let card_pairs = sorted_pairs(ir.get("card_slots"));
    let card_s = if card_pairs.is_empty() {
        "无".to_string()
    } else {
        card_pairs
            .iter()
            .map(|(k, v)| format!("{}={}", k, v))
            .collect::<Vec<_>>()
            .join(", ")
    };
    lines.push(format!(
        "参数卡槽位（可等值落进输入词表的部分）：{}",
        card_s
    ));
    if let Ok(gaps) = card_gaps(ir, module) {
        for g in gaps {
            lines.push(format!("距可运行参数卡：{}", g));
        }
    }
    lines.join("\n")
}

fn cmd_bench(data_dir: &str, args: &Args) -> i32 {
    let chosen: Vec<&str> = [
        ("cases", "--cases"),
        ("parse", "--parse"),
        ("audit", "--audit"),
        ("sweep", "--sweep"),
        ("all", "--all"),
    ]
    .iter()
    .filter(|(_, f)| flag(args, f))
    .map(|(n, _)| *n)
    .collect();
    if chosen.len() > 1 {
        let list = chosen
            .iter()
            .map(|n| format!("--{}", n))
            .collect::<Vec<_>>()
            .join("、");
        err_raw(&format!("bench：一次只能选一种基准，同时给了 {}\n", list));
        return 2;
    }
    let ir_dir = args.get("--ir-dir").filter(|s| !s.is_empty()).cloned();
    let workdir = args.get("--workdir").filter(|s| !s.is_empty()).cloned();
    let allow = flag(args, "--allow-indeterminate");
    let as_json = flag(args, "--json");
    let as_markdown = flag(args, "--markdown");
    if chosen == ["sweep"] || chosen == ["all"] {
        if ir_dir.is_some() {
            err_raw(&format!(
                "bench --{} 不接受 --ir-dir：它自己跑两遍解析做字节比对，复用现成 IR 请用 --parse/--audit\n",
                chosen[0]
            ));
            return 2;
        }
        return cmd_bench_suite(
            data_dir,
            workdir.as_deref(),
            chosen[0] == "sweep",
            as_json,
            as_markdown,
            allow,
        );
    }
    if chosen == ["parse"] || chosen == ["audit"] {
        if allow {
            err_raw(&format!(
                "bench --{} 的「不可判」是缺 IR / 缺语料，不由 --allow-indeterminate放宽（它只作用于 --cases / --all 的分母 0）\n",
                chosen[0]
            ));
            return 2;
        }
        return cmd_bench_text(data_dir, chosen[0], ir_dir.as_deref(), as_json);
    }
    if ir_dir.is_some() || workdir.is_some() {
        err_raw("bench：--ir-dir/--workdir 只对 --parse/--audit/--sweep/--all 有意义\n");
        return 2;
    }
    cmd_bench_cases(data_dir, flag(args, "--cases"), as_json, allow)
}

fn cmd_bench_cases(data_dir: &str, only_cases: bool, as_json: bool, allow: bool) -> i32 {
    let (kb, error) = commands::load_kb_or_error(data_dir);
    let kb = match kb {
        None => {
            err_raw(&error);
            return 2;
        }
        Some(k) => k,
    };
    let report = bench::build_report(&kb, only_cases, allow);
    if as_json {
        emit(&dumps_sorted(&report));
    } else {
        emit(&bench::render_text(&report));
    }
    if matches!(report.get("ok"), Some(JsonValue::Bool(true))) {
        0
    } else {
        1
    }
}

fn cmd_bench_text(data_dir: &str, kind: &str, ir_dir: Option<&str>, as_json: bool) -> i32 {
    let ir_dir = match ir_dir {
        Some(d) => d,
        None => {
            err_raw(&format!(
                "--{} 需要 --ir-dir（先跑 `sdc parse --dir … --out-dir …`）\n",
                kind
            ));
            return 2;
        }
    };
    if kind == "parse" {
        match bench::run_parse_eval(data_dir, ir_dir) {
            Ok(report) => {
                if as_json {
                    emit(&dumps_sorted(&report));
                } else {
                    emit(&bench::render_parse(&report));
                }
                if matches!(report.get("ok"), Some(JsonValue::Bool(true))) {
                    0
                } else {
                    1
                }
            }
            Err(e) => {
                err_raw(&format!("评测输入不可用：{}\n", e.message));
                2
            }
        }
    } else {
        let (kb, error) = commands::load_kb_or_error(data_dir);
        let kb = match kb {
            None => {
                err_raw(&error);
                return 2;
            }
            Some(k) => k,
        };
        match bench::run_audit_eval(&kb, data_dir, ir_dir) {
            Ok(report) => {
                if as_json {
                    emit(&dumps_sorted(&report));
                } else {
                    emit(&bench::render_audit(&report));
                }
                if matches!(report.get("ok"), Some(JsonValue::Bool(true))) {
                    0
                } else {
                    1
                }
            }
            Err(e) => {
                err_raw(&format!("评测输入不可用：{}\n", e.message));
                2
            }
        }
    }
}

fn cmd_bench_suite(
    data_dir: &str,
    workdir: Option<&str>,
    sweep_only: bool,
    as_json: bool,
    as_markdown: bool,
    allow: bool,
) -> i32 {
    let (report_opt, code, error) =
        commands::bench_suite_command(data_dir, workdir, sweep_only, as_markdown, allow);
    let report = match report_opt {
        None => {
            err_raw(&error);
            return code;
        }
        Some(r) => r,
    };
    if as_markdown {
        emit(&suite::metrics_markdown(&report));
        return code;
    }
    if as_json {
        if sweep_only {
            let payload = JsonValue::obj(vec![
                (
                    "data_dir",
                    report
                        .get("data_dir")
                        .cloned()
                        .unwrap_or_else(|| JsonValue::str("")),
                ),
                (
                    "data_fingerprint",
                    report
                        .get("data_fingerprint")
                        .cloned()
                        .unwrap_or_else(|| JsonValue::str("")),
                ),
                (
                    "workdir",
                    report
                        .get("workdir")
                        .cloned()
                        .unwrap_or_else(|| JsonValue::str("")),
                ),
                (
                    "determinism",
                    report
                        .get("detail")
                        .and_then(|d| d.get("determinism"))
                        .cloned()
                        .unwrap_or_else(|| JsonValue::obj(vec![])),
                ),
                ("exit_code", JsonValue::int(code as i64)),
                ("ok", JsonValue::Bool(code == 0)),
            ]);
            emit(&dumps_sorted(&payload));
        } else {
            emit(&dumps_sorted(&report));
        }
    } else {
        emit(&suite::render_text(&report, sweep_only, Some(code)));
    }
    code
}

fn cmd_gui(data_dir: &str, args: &Args) -> i32 {
    let exe_dir: Option<PathBuf> = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()));
    let mut candidate: Option<PathBuf> = None;
    if let Some(d) = &exe_dir {
        for name in ["sdc-gui.exe", "sdc-gui"] {
            let p = d.join(name);
            if p.is_file() {
                candidate = Some(p);
                break;
            }
        }
    }
    let gui = match candidate {
        Some(p) => p,
        None => {
            err_raw("桌面界面不可用：未找到同目录的 sdc-gui 可执行文件（GUI 已用 egui 重写，见 README 构建说明）\n");
            return 2;
        }
    };
    let mut cmd = std::process::Command::new(gui);
    cmd.arg("--data-dir").arg(data_dir);
    if let Some(shot) = args.get("--screenshot") {
        cmd.arg("--screenshot").arg(shot);
    }
    match cmd.status() {
        Ok(st) => st.code().unwrap_or(0),
        Err(e) => {
            err_raw(&format!("桌面界面不可用：{}\n", e));
            2
        }
    }
}

/// In-process entry point used by examples/inproc_bench.rs (harness/bench_harness.py).
pub fn run_captured(argv: &[String]) -> (i32, Vec<u8>, Vec<u8>) {
    CAPTURE.with(|c| *c.borrow_mut() = Some((Vec::new(), Vec::new())));
    let code = run(argv);
    let (out, err) = CAPTURE.with(|c| c.borrow_mut().take()).unwrap_or_default();
    (code, out, err)
}
