//! Report export layer: result / check / checklist bodies -> docx deliverables,
//! with fail-closed self checks (0 external refs, disclaimer present, metadata
//! placeholders). Mirrors sdc.report.*.

use crate::checklist::render_text as render_checklist;
use crate::engine::render_result;
use crate::parse::{build_docx, parse_xml, zip_read_parts, W_NS};
use crate::rules::render_report;
use crate::util::*;
use organ_core::json::JsonValue;
use std::fs;
use std::path::Path;

pub const REPORT_APP_NAME: &str = "sdc-report";
pub const REPORT_PLACEHOLDER: &str = "REPORT_PLACEHOLDER";
pub const TITLE_RESULT: &str = "钢结构连接与构件验算书";
pub const TITLE_CHECK: &str = "设计说明文本核查清单";
pub const TITLE_CHECKLIST: &str = "GB 55006-2021 符合性检查单";
pub const STANDARDS_LINE: &str = "依据规范：GB 50017-2017（2018-07-01 实施）、GB 55006-2021（2022-01-01 实施）、JGJ 82-2011（2011-10-01 实施）；本次复核 2026-10-19，下次复核 2027-10-19";
pub const URL_MARKS: &[&str] = &["http:", "https:", "ftp:", "mailto:", "file:", "www."];
const DC_NS: &str = "http://purl.org/dc/elements/1.1/";
const CP_NS: &str = "http://schemas.openxmlformats.org/package/2006/metadata/core-properties";

fn name_of(path: &str) -> String {
    let text = path.replace('\\', "/");
    let text = text.trim_end_matches('/').to_string();
    if text.is_empty() {
        return String::new();
    }
    match text.rsplit_once('/') {
        Some((_, last)) => last.to_string(),
        None => text,
    }
}

fn header(title: &str, tool: &str, extra: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = vec![
        title.to_string(),
        format!("导出命令：sdc {}；引擎版本：{}", tool, crate::VERSION),
        STANDARDS_LINE.to_string(),
    ];
    for line in extra {
        if !line.is_empty() {
            out.push(line);
        }
    }
    out.push(String::new());
    out
}

pub fn result_body(result: &JsonValue, case_path: &str) -> Vec<String> {
    let mut lines = header(
        TITLE_RESULT,
        "report",
        vec![format!("参数卡：{}", name_of(case_path))],
    );
    lines.extend(render_result(result).split('\n').map(|s| s.to_string()));
    lines
}

pub fn check_body(report: &JsonValue) -> Vec<String> {
    let doc_name = report
        .get("doc")
        .and_then(|d| d.get("name"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let mut lines = header(
        TITLE_CHECK,
        "check",
        vec![format!("文档：{}", name_of(doc_name))],
    );
    lines.extend(render_report(report).split('\n').map(|s| s.to_string()));
    lines
}

pub fn checklist_body(report: &JsonValue, ir_path: &str) -> Vec<String> {
    let mut lines = header(
        TITLE_CHECKLIST,
        "checklist",
        vec![format!("依据文档：{}", name_of(ir_path))],
    );
    lines.extend(render_checklist(report).split('\n').map(|s| s.to_string()));
    lines
}

pub fn docx_bytes(paragraphs: &[String]) -> Vec<u8> {
    build_docx(paragraphs, REPORT_APP_NAME, REPORT_PLACEHOLDER)
}

fn parts_of(payload: &[u8]) -> Res<Vec<(String, Vec<u8>)>> {
    zip_read_parts(payload).map_err(|e| SdcError::input(format!("docx 读取失败：{}", e)))
}

/// Visible body text: paragraph texts joined with newlines.
pub fn body_text(payload: &[u8]) -> Res<String> {
    let parts = parts_of(payload)?;
    let document = parts
        .iter()
        .find(|(name, _)| name == "word/document.xml")
        .map(|(_, data)| data.clone())
        .ok_or_else(|| SdcError::input("docx 缺少 word/document.xml".to_string()))?;
    let xml = String::from_utf8_lossy(&document).into_owned();
    let root = parse_xml(&xml).map_err(SdcError::input)?;
    let p_tag = format!("{{{}}}p", W_NS);
    let t_tag = format!("{{{}}}t", W_NS);
    let mut lines: Vec<String> = Vec::new();
    for node in root.iter_all() {
        if node.tag != p_tag {
            continue;
        }
        let mut joined = String::new();
        for inner in node.iter_all() {
            if inner.tag == t_tag {
                joined.push_str(&inner.text);
            }
        }
        lines.push(joined);
    }
    Ok(lines.join("\n"))
}

fn drive_path_hit(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    for (index, ch) in chars.iter().enumerate() {
        if !ch.is_alphabetic() || chars.len() <= index + 2 {
            continue;
        }
        if chars[index + 1] == ':' && (chars[index + 2] == '/' || chars[index + 2] == '\\') {
            let end = (index + 12).min(chars.len());
            return chars[index..end].iter().collect();
        }
    }
    String::new()
}

fn rels_violations(name: &str, raw: &[u8]) -> Res<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    let text = String::from_utf8_lossy(raw).into_owned();
    let root =
        parse_xml(&text).map_err(|e| SdcError::input(format!("{} 不是合法 XML：{}", name, e)))?;
    for element in root.iter_all() {
        if !element.tag.ends_with("}Relationship") && element.tag != "Relationship" {
            continue;
        }
        let target = element.attr("Target").unwrap_or("");
        let id = element.attr("Id").unwrap_or("?");
        if element.attr("TargetMode") == Some("External") {
            out.push(format!(
                "{} 的关系 {} 声明为外部（TargetMode=External）",
                name, id
            ));
        }
        let lowered = target.to_lowercase();
        for mark in URL_MARKS {
            if lowered.contains(mark) {
                out.push(format!("{} 的关系目标是外部地址：{}", name, target));
                break;
            }
        }
        let hit = drive_path_hit(target);
        if !hit.is_empty() {
            out.push(format!("{} 的关系目标是绝对路径：{}", name, hit));
        }
    }
    Ok(out)
}

pub fn find_external_refs(payload: &[u8]) -> Res<Vec<String>> {
    let mut violations: Vec<String> = Vec::new();
    let parts = parts_of(payload)?;
    let expected: Vec<&str> = crate::parse::docx_part_names();
    let actual: std::collections::BTreeSet<&str> = parts.iter().map(|(n, _)| n.as_str()).collect();
    let want: std::collections::BTreeSet<&str> = expected.iter().copied().collect();
    for name in actual.difference(&want) {
        violations.push(format!("部件不在白名单内：{}", name));
    }
    for name in want.difference(&actual) {
        violations.push(format!("缺少预期部件：{}", name));
    }
    let mut sorted_parts: Vec<&(String, Vec<u8>)> = parts.iter().collect();
    sorted_parts.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, raw) in sorted_parts {
        if !name.ends_with(".rels") {
            continue;
        }
        violations.extend(rels_violations(name, raw)?);
    }
    let document = parts
        .iter()
        .find(|(name, _)| name == "word/document.xml")
        .map(|(_, data)| String::from_utf8_lossy(data).into_owned())
        .unwrap_or_default();
    if document.contains("<w:hyperlink") {
        violations.push("正文含超链接字段 <w:hyperlink>".to_string());
    }
    let visible = body_text(payload)?;
    let lowered = visible.to_lowercase();
    for mark in URL_MARKS {
        if lowered.contains(mark) {
            violations.push(py_format(
                "正文出现外部地址 %r（出处只写标准号+条号+渠道名，不写 URL）",
                &[&mark.to_string()],
            ));
        }
    }
    let hit = drive_path_hit(&visible);
    if !hit.is_empty() {
        violations.push(py_format(
            "正文出现绝对路径 %r（交付物只写文件名，路径里带机器与用户名）",
            &[&hit],
        ));
    }
    Ok(violations)
}

pub fn metadata_values(payload: &[u8]) -> Res<JsonValue> {
    let parts = parts_of(payload)?;
    let mut out = JsonValue::obj(vec![]);
    if let Some((_, core)) = parts.iter().find(|(n, _)| n == "docProps/core.xml") {
        let text = String::from_utf8_lossy(core).into_owned();
        if let Ok(root) = parse_xml(&text) {
            for (tag, name) in [
                (format!("{{{}}}creator", DC_NS), "creator"),
                (format!("{{{}}}lastModifiedBy", CP_NS), "lastModifiedBy"),
            ] {
                let value = root
                    .iter_all()
                    .into_iter()
                    .find(|n| n.tag == tag)
                    .map(|n| n.text.clone())
                    .unwrap_or_default();
                out.set(name, JsonValue::str(value));
            }
        }
    }
    if let Some((_, app)) = parts.iter().find(|(n, _)| n == "docProps/app.xml") {
        let text = String::from_utf8_lossy(app).into_owned();
        if let Ok(root) = parse_xml(&text) {
            let value = root
                .iter_all()
                .into_iter()
                .find(|n| n.tag == "Application" || n.tag.ends_with("}Application"))
                .map(|n| n.text.clone())
                .unwrap_or_default();
            out.set("Application", JsonValue::str(value));
        }
    }
    Ok(out)
}

pub fn find_personal_info(payload: &[u8], markers: &[String]) -> Res<Vec<String>> {
    let mut violations: Vec<String> = Vec::new();
    let values = metadata_values(payload)?;
    let val_of = |field: &str| -> String {
        let v = values.get(field).cloned().unwrap_or(JsonValue::Null);
        match v {
            JsonValue::Str(s) => s,
            other => py_str_value(&other),
        }
    };
    for field in ["creator", "lastModifiedBy"] {
        let v = val_of(field);
        if v != REPORT_PLACEHOLDER {
            violations.push(py_format("docProps.%s=%r 不是占位符", &[&field, &v]));
        }
    }
    let app = val_of("Application");
    if app != REPORT_APP_NAME {
        violations.push(py_format("docProps.Application=%r 不是本工具标识", &[&app]));
    }
    let mut haystack = body_text(payload)?;
    haystack.push('\n');
    if let Some(pairs) = values.as_object() {
        let mut sorted: Vec<&(String, JsonValue)> = pairs.iter().collect();
        sorted.sort_by(|a, b| a.0.cmp(&b.0));
        let lines: Vec<String> = sorted
            .iter()
            .map(|(k, v)| match v {
                JsonValue::Str(s) => format!("{}={}", k, s),
                other => format!("{}={}", k, py_str_value(other)),
            })
            .collect();
        haystack.push_str(&lines.join("\n"));
    }
    for marker in markers {
        let needle = py_strip(marker).to_string();
        if needle.chars().count() >= 3 && haystack.contains(&needle) {
            violations.push(py_format("交付物出现真实身份信息 %r", &[&needle]));
        }
    }
    Ok(violations)
}

pub fn export_docx(paragraphs: &[String], out_path: &str) -> Res<String> {
    let payload = docx_bytes(paragraphs);
    let mut problems = find_external_refs(&payload)?;
    let visible = body_text(&payload)?;
    if !visible.contains(crate::DISCLAIMER) {
        problems.push(format!("正文缺免责声明（{}）", crate::DISCLAIMER));
    }
    if !problems.is_empty() {
        return Err(SdcError::input(format!(
            "交付物自检未通过，未写出 {}：{}",
            out_path,
            problems.join("；")
        )));
    }
    if let Some(parent) = Path::new(out_path).parent() {
        if !parent.as_os_str().is_empty() {
            if let Err(e) = fs::create_dir_all(parent) {
                return Err(SdcError::input(format!(
                    "docx 写入失败：{}（{}）",
                    out_path, e
                )));
            }
        }
    }
    if let Err(e) = fs::write(out_path, &payload) {
        return Err(SdcError::input(format!(
            "docx 写入失败：{}（{}）",
            out_path, e
        )));
    }
    Ok(out_path.to_string())
}
