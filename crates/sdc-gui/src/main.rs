//! sdc-gui: native egui/eframe GUI for steel-design-checker (five tabs).
//! Reuses the sdc-core command layer (same text renders and exit codes as the CLI).
//! Chinese font is read from system fonts (msyh.ttc / simhei.ttf ...) with a fallback.

use eframe::egui;
use egui::{FontData, FontDefinitions, FontFamily, RichText, TextEdit, Ui};
use organ_core::json::JsonValue;
use sdc_core::checklist;
use sdc_core::commands;
use sdc_core::engine;
use sdc_core::kb::{self, MODULES};
use sdc_core::parse;
use sdc_core::paths;
use sdc_core::report;
use sdc_core::rules;
use sdc_core::selfcheck;
use sdc_core::suite;
use sdc_core::util::*;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

const TAB_TITLES: [&str; 5] = [
    "① 验算台",
    "② 设计说明核查",
    "③ 规范检查单",
    "④ 报告导出",
    "⑤ 知识库与状态",
];
const UNIT_FAMILIES: [&str; 5] = ["force", "moment", "length", "area", "second_moment"];
const FORCE_NAMES: [&str; 4] = ["N", "V", "M", "T"];

fn module_label(m: &str) -> &'static str {
    match m {
        "butt_weld" => "A1 对接焊缝",
        "fillet_weld" => "A2 角焊缝",
        "bolt_normal" => "A3 普通螺栓",
        "bolt_hsb_friction" => "A4 高强度螺栓摩擦型",
        "column_buckling" => "A5 轴心受压构件整体稳定",
        _ => "",
    }
}

fn install_fonts(ctx: &egui::Context) -> Option<String> {
    let candidates: &[(&str, u32)] = &[
        ("C:\\Windows\\Fonts\\msyh.ttc", 0),
        ("C:\\Windows\\Fonts\\msyh.ttf", 0),
        ("C:\\Windows\\Fonts\\simhei.ttf", 0),
        ("C:\\Windows\\Fonts\\simsun.ttc", 0),
        ("C:\\Windows\\Fonts\\Deng.ttf", 0),
        ("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", 0),
        ("/usr/share/fonts/truetype/wqy/wqy-microhei.ttc", 0),
        ("/System/Library/Fonts/PingFang.ttc", 0),
    ];
    for (path, index) in candidates {
        if let Ok(bytes) = fs::read(path) {
            let mut fd = FontData::from_owned(bytes);
            fd.index = *index;
            let mut fonts = FontDefinitions::default();
            fonts.font_data.insert("cjk".to_owned(), Arc::new(fd));
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .push("cjk".to_owned());
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .push("cjk".to_owned());
            ctx.set_fonts(fonts);
            return Some((*path).to_string());
        }
    }
    None
}

fn write_probe_json(path: &str, first_frame_ms: f64, font: &Option<String>) {
    let obj = JsonValue::obj(vec![
        ("first_frame_ms", JsonValue::float(first_frame_ms)),
        ("font_loaded", JsonValue::Bool(font.is_some())),
        (
            "font",
            match font {
                Some(f) => JsonValue::str(f.clone()),
                None => JsonValue::Null,
            },
        ),
    ]);
    if let Some(parent) = Path::new(path).parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(path, format!("{}\n", dumps_sorted(&obj)));
}

fn save_png(path: &str, image: &egui::ColorImage) -> Result<(), String> {
    let [w, h] = image.size;
    let mut data: Vec<u8> = Vec::with_capacity(w * h * 4);
    for p in &image.pixels {
        let [r, g, b, a] = p.to_srgba_unmultiplied();
        data.extend_from_slice(&[r, g, b, a]);
    }
    if let Some(parent) = Path::new(path).parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let file = fs::File::create(path).map_err(|e| e.to_string())?;
    let wtr = std::io::BufWriter::new(file);
    let mut enc = png::Encoder::new(wtr, w as u32, h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(&data).map_err(|e| e.to_string())?;
    Ok(())
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
}

fn jstr(v: &JsonValue, key: &str) -> String {
    v.get(key)
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string()
}

fn ji64(v: &JsonValue, key: &str) -> i64 {
    v.get(key).and_then(|x| x.as_i64()).unwrap_or(0)
}

fn jbool(v: &JsonValue, key: &str) -> bool {
    matches!(v.get(key), Some(JsonValue::Bool(true)))
}

fn combo_opts(
    ui: &mut Ui,
    id: &str,
    current: &str,
    options: &[&str],
    empty_label: Option<&str>,
) -> Option<String> {
    let mut picked: Option<String> = None;
    let shown = if current.is_empty() {
        empty_label.unwrap_or("")
    } else {
        current
    };
    egui::ComboBox::from_id_salt(id)
        .selected_text(shown)
        .show_ui(ui, |ui| {
            if let Some(label) = empty_label {
                if ui.selectable_label(current.is_empty(), label).clicked() {
                    picked = Some(String::new());
                }
            }
            for opt in options {
                if ui.selectable_label(current == *opt, *opt).clicked() {
                    picked = Some((*opt).to_string());
                }
            }
        });
    picked
}

fn text_pane(ui: &mut Ui, id: &str, text: &str, height: f32) {
    egui::ScrollArea::both()
        .id_salt(id)
        .max_height(height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(RichText::new(text).monospace())
                    .wrap_mode(egui::TextWrapMode::Extend),
            );
        });
}

fn section(ui: &mut Ui, title: &str, id: &str, text: &str, height: f32) {
    ui.group(|ui| {
        ui.set_min_width(ui.available_width());
        ui.label(RichText::new(title).strong());
        text_pane(ui, id, text, height);
    });
}

fn table(ui: &mut Ui, id: &str, headers: &[&str], rows: &[Vec<String>], height: f32) {
    egui::ScrollArea::both()
        .id_salt(id)
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            egui::Grid::new(format!("{}_g", id))
                .striped(true)
                .show(ui, |ui| {
                    for h in headers {
                        ui.strong(*h);
                    }
                    ui.end_row();
                    for row in rows {
                        for cell in row {
                            ui.label(cell.as_str());
                        }
                        ui.end_row();
                    }
                });
        });
}

fn ir_summary(ir: &JsonValue, module: Option<&str>) -> String {
    let doc = ir.get("doc").cloned().unwrap_or(JsonValue::obj(vec![]));
    let name = jstr(&doc, "name");
    let pc = ji64(&doc, "paragraph_count");
    let sha: String = jstr(&doc, "sha256").chars().take(12).collect();
    let mut lines: Vec<String> = vec![format!("文档：{}（{} 段，sha256={}）", name, pc, sha)];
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
            let slot = jstr(c, "slot");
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
                let slot = jstr(item, "slot");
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
                let reason = jstr(item, "reason");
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
    if let Ok(gaps) = parse::card_gaps(ir, module) {
        for g in gaps {
            lines.push(format!("距可运行参数卡：{}", g));
        }
    }
    lines.join("\n")
}

// ---------------------------------------------------------------------------
// Parameter card form (tab 1)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum FieldKind {
    Enum,
    TriBool,
    GroupText,
    Text,
}

#[derive(Clone)]
struct Field {
    slot: String,
    required: bool,
    kind: FieldKind,
    value: String,
}

struct CardForm {
    module_idx: usize,
    case_id: String,
    fields: Vec<Field>,
    units: BTreeMap<String, String>,
    forces: [String; 4],
}

impl CardForm {
    fn new() -> Self {
        let defaults = engine::default_units();
        let mut units = BTreeMap::new();
        for f in UNIT_FAMILIES {
            units.insert(f.to_string(), defaults.get(f).cloned().unwrap_or_default());
        }
        let mut form = CardForm {
            module_idx: 0,
            case_id: "GUI-CASE".to_string(),
            fields: Vec::new(),
            units,
            forces: [String::new(), String::new(), String::new(), String::new()],
        };
        form.rebuild();
        form
    }

    fn set_module(&mut self, idx: usize) {
        self.module_idx = idx;
        self.rebuild();
    }

    fn rebuild(&mut self) {
        let module = MODULES[self.module_idx];
        let spec = match engine::module_slots(module) {
            Some(s) => s,
            None => return,
        };
        self.fields.clear();
        for (list, required) in [(spec.required, true), (spec.optional, false)] {
            for slot in list {
                let kind = if engine::enum_slots(slot).is_some() {
                    FieldKind::Enum
                } else if *slot == "has_opening_gap" {
                    FieldKind::TriBool
                } else if *slot == "group" {
                    FieldKind::GroupText
                } else {
                    FieldKind::Text
                };
                self.fields.push(Field {
                    slot: (*slot).to_string(),
                    required,
                    kind,
                    value: String::new(),
                });
            }
        }
    }

    fn field_label(&self, f: &Field, symbol_names: &BTreeMap<String, String>) -> String {
        let zh = symbol_names.get(&f.slot).map(|s| s.as_str()).unwrap_or("");
        let mut text = if zh.is_empty() {
            f.slot.clone()
        } else {
            format!("{}（{}）", f.slot, zh)
        };
        if f.required {
            text.push_str(" *");
        }
        text
    }

    fn to_card(&self) -> JsonValue {
        let mut card = JsonValue::obj(vec![
            ("case_id", JsonValue::str(self.case_id.trim().to_string())),
            ("module", JsonValue::str(MODULES[self.module_idx])),
        ]);
        for f in &self.fields {
            let text = f.value.trim();
            if text.is_empty() {
                continue;
            }
            let val = match f.kind {
                FieldKind::Enum => JsonValue::str(text.to_string()),
                FieldKind::TriBool => JsonValue::Bool(text == "true"),
                FieldKind::GroupText => match organ_core::json::parse(text) {
                    Ok(v) => v,
                    Err(_) => JsonValue::str(text.to_string()),
                },
                FieldKind::Text => {
                    if f.slot == "section" || f.slot.starts_with("thickness_group") {
                        JsonValue::str(text.to_string())
                    } else if engine::POSITIVE_INT_SLOTS.contains(&f.slot.as_str()) {
                        match text.parse::<i64>() {
                            Ok(v) => JsonValue::int(v),
                            Err(_) => match text.parse::<f64>() {
                                Ok(v) => JsonValue::float(v),
                                Err(_) => JsonValue::str(text.to_string()),
                            },
                        }
                    } else {
                        match text.parse::<f64>() {
                            Ok(v) => JsonValue::float(v),
                            Err(_) => JsonValue::str(text.to_string()),
                        }
                    }
                }
            };
            card.set(&f.slot, val);
        }
        let mut forces: Vec<(String, JsonValue)> = Vec::new();
        for (i, name) in FORCE_NAMES.iter().enumerate() {
            let text = self.forces[i].trim();
            if text.is_empty() {
                continue;
            }
            let val = match text.parse::<f64>() {
                Ok(v) => JsonValue::float(v),
                Err(_) => JsonValue::str(text.to_string()),
            };
            forces.push(((*name).to_string(), val));
        }
        if !forces.is_empty() {
            card.set("forces", JsonValue::obj_owned(forces));
        }
        let units: Vec<(String, JsonValue)> = self
            .units
            .iter()
            .map(|(k, v)| (k.clone(), JsonValue::str(v.clone())))
            .collect();
        card.set("units", JsonValue::obj_owned(units));
        card
    }

    fn load_card(&mut self, card: &JsonValue) {
        if let Some(m) = card.get("module").and_then(|v| v.as_str()) {
            if let Some(idx) = MODULES.iter().position(|x| *x == m) {
                self.module_idx = idx;
                self.rebuild();
            }
        }
        if let Some(cid) = card.get("case_id") {
            self.case_id = py_str_value(cid);
        }
        if let Some(pairs) = card.as_object() {
            for (slot, value) in pairs {
                let idx = match self.fields.iter().position(|f| f.slot == *slot) {
                    Some(i) => i,
                    None => continue,
                };
                let field = &mut self.fields[idx];
                match field.kind {
                    FieldKind::Enum => field.value = py_str_value(value),
                    FieldKind::TriBool => {
                        field.value = if value.truthy() { "true" } else { "false" }.to_string()
                    }
                    FieldKind::GroupText => field.value = to_python_oneline(value),
                    FieldKind::Text => {
                        field.value = if value.is_null() {
                            String::new()
                        } else {
                            py_str_value(value)
                        }
                    }
                }
            }
        }
        if let Some(JsonValue::Object(pairs)) = card.get("forces") {
            for (name, value) in pairs {
                if let Some(i) = FORCE_NAMES.iter().position(|n| *n == name.as_str()) {
                    self.forces[i] = py_str_value(value);
                }
            }
        }
        if let Some(JsonValue::Object(pairs)) = card.get("units") {
            for (family, value) in pairs {
                if let Some(unit) = value.as_str() {
                    if UNIT_FAMILIES.contains(&family.as_str())
                        && engine::unit_keys(family).contains(&unit)
                    {
                        self.units.insert(family.clone(), unit.to_string());
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Tab 1: verify
// ---------------------------------------------------------------------------

struct VerifyPage {
    form: CardForm,
    examples: Vec<String>,
    example_idx: usize,
    load_path: String,
    summary: String,
    notice: String,
    text: String,
    steps: Vec<Vec<String>>,
    basis: Vec<Vec<String>>,
    blocked: Vec<Vec<String>>,
    exit_code: Option<i32>,
}

impl VerifyPage {
    fn new(data_dir: &str) -> Self {
        let mut examples = Vec::new();
        let dir = Path::new(data_dir).join("examples");
        if let Ok(entries) = fs::read_dir(&dir) {
            let mut names: Vec<String> = entries
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.ends_with(".json"))
                .collect();
            names.sort();
            examples = names;
        }
        VerifyPage {
            form: CardForm::new(),
            examples,
            example_idx: 0,
            load_path: String::new(),
            summary: "尚未验算。引用未核对的数据时按门控拒算，拒算结果里一个数值都没有。"
                .to_string(),
            notice: String::new(),
            text: String::new(),
            steps: Vec::new(),
            basis: Vec::new(),
            blocked: Vec::new(),
            exit_code: None,
        }
    }

    fn load_card_file(&mut self, path: &str) -> Result<String, String> {
        let raw = fs::read(path)
            .map_err(|e| format!("参数卡读取失败：{}", parse::py_os_error_str(&e, path)))?;
        let text = String::from_utf8_lossy(&raw).into_owned();
        let card =
            organ_core::json::parse(&text).map_err(|e| format!("参数卡不是合法 JSON：{}", e))?;
        if card.as_object().is_none() {
            return Err("参数卡必须是 JSON 对象".to_string());
        }
        let module = jstr(&card, "module");
        self.form.load_card(&card);
        Ok(module)
    }

    fn load_example(&mut self, data_dir: &str) {
        if self.example_idx == 0 {
            self.notice = "[warn] 先在下拉框里选一份 data/examples/ 参数卡".to_string();
            return;
        }
        let name = self.examples[self.example_idx - 1].clone();
        let path = Path::new(data_dir).join("examples").join(&name);
        let path_s = path.to_string_lossy().into_owned();
        match self.load_card_file(&path_s) {
            Ok(module) => {
                self.notice = format!("[info] 已载入参数卡：{}（{}）", name, module);
            }
            Err(e) => self.notice = format!("[error] {}", e),
        }
    }

    fn load_file_path(&mut self) {
        let path = self.load_path.trim().to_string();
        if path.is_empty() {
            self.notice = "[warn] 先填写参数卡 JSON 路径".to_string();
            return;
        }
        match self.load_card_file(&path) {
            Ok(module) => {
                self.notice = format!(
                    "[info] 已载入参数卡：{}（{}）",
                    paths::basename(&path),
                    module
                );
            }
            Err(e) => self.notice = format!("[error] {}", e),
        }
    }

    fn clear(&mut self) {
        self.exit_code = None;
        self.text.clear();
        self.steps.clear();
        self.basis.clear();
        self.blocked.clear();
        self.summary = "已清空。".to_string();
    }

    fn run(&mut self, data_dir: &str) {
        let card = self.form.to_card();
        let (result, code, error) = commands::run_card_command(data_dir, &card, None);
        self.exit_code = Some(code);
        match result {
            None => {
                self.steps.clear();
                self.basis.clear();
                self.blocked.clear();
                self.text = error.clone();
                self.summary = format!("未完成（退出码 {}）：{}", code, error.trim());
                self.notice = format!("[error] {}", error.trim());
            }
            Some(result) => self.render(&result, code),
        }
    }

    fn render(&mut self, result: &JsonValue, code: i32) {
        self.steps = result
            .get("steps")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .map(|step| {
                        let sub = step
                            .get("substituted")
                            .and_then(|v| v.as_object())
                            .map(|pairs| {
                                let mut p: Vec<(String, String)> = pairs
                                    .iter()
                                    .map(|(k, v)| (k.clone(), py_str_value(v)))
                                    .collect();
                                p.sort_by(|a, b| a.0.cmp(&b.0));
                                p.iter()
                                    .map(|(k, v)| format!("{}={}", k, v))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            })
                            .unwrap_or_default();
                        vec![
                            step.get("no").map(py_str_value).unwrap_or_default(),
                            jstr(step, "formula_id"),
                            jstr(step, "expr"),
                            sub,
                            step.get("value").map(py_str_value).unwrap_or_default(),
                            step.get("unit").map(py_str_value).unwrap_or_default(),
                            step.get("symbol_zh").map(py_str_value).unwrap_or_default(),
                        ]
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.basis = result
            .get("basis")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .map(|item| {
                        vec![
                            jstr(item, "clause_id"),
                            jstr(item, "title"),
                            jstr(item, "kind"),
                            jstr(item, "status"),
                            if jbool(item, "mandatory") { "是" } else { "" }.to_string(),
                        ]
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.blocked = result
            .get("blocked")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .map(|item| {
                        vec![
                            jstr(item, "kind"),
                            jstr(item, "id"),
                            jstr(item, "status"),
                            jstr(item, "reason"),
                        ]
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.text = engine::render_result(result);
        let conclusion = jstr(result, "conclusion");
        let ratio_s = if conclusion == "blocked" {
            "不出数值（blocked）".to_string()
        } else {
            match result.get("ratio") {
                Some(JsonValue::Float(f)) => py_round_repr(*f, 6),
                Some(other) => py_str_value(other),
                None => "None".to_string(),
            }
        };
        let meta = result
            .get("meta")
            .cloned()
            .unwrap_or(JsonValue::obj(vec![]));
        let fp = jstr(&meta, "data_fingerprint");
        let fp12: String = fp.chars().take(12).collect();
        self.summary = format!(
            "结论：{}｜比值：{}｜退出码：{}｜数据指纹：{}",
            conclusion, ratio_s, code, fp12
        );
        self.notice = format!("[info] 验算完成（退出码 {}）", code);
    }

    fn ui(&mut self, ui: &mut Ui, data_dir: &str, symbol_names: &BTreeMap<String, String>) {
        ui.horizontal(|ui| {
            ui.label("验算模块（5 个，来自 kb.schema.MODULES）");
            let cur = module_label(MODULES[self.form.module_idx]).to_string();
            let mut chosen: Option<usize> = None;
            egui::ComboBox::from_id_salt("verify_module")
                .selected_text(cur)
                .show_ui(ui, |ui| {
                    for (i, m) in MODULES.iter().enumerate() {
                        if ui
                            .selectable_label(self.form.module_idx == i, module_label(m))
                            .clicked()
                        {
                            chosen = Some(i);
                        }
                    }
                });
            if let Some(i) = chosen {
                self.form.set_module(i);
            }
        });
        ui.horizontal(|ui| {
            ui.label("case_id");
            ui.add(TextEdit::singleline(&mut self.form.case_id).desired_width(200.0));
        });

        let labels: Vec<String> = self
            .form
            .fields
            .iter()
            .map(|f| self.form.field_label(f, symbol_names))
            .collect();
        egui::ScrollArea::vertical()
            .id_salt("verify_fields")
            .max_height(230.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                egui::Grid::new("verify_form_grid")
                    .striped(true)
                    .show(ui, |ui| {
                        for (field, label) in self.form.fields.iter_mut().zip(labels) {
                            ui.label(label);
                            match field.kind {
                                FieldKind::Enum => {
                                    let opts = engine::enum_slots(&field.slot).unwrap_or_default();
                                    let cur = field.value.clone();
                                    if let Some(v) = combo_opts(
                                        ui,
                                        &format!("f_{}", field.slot),
                                        &cur,
                                        &opts,
                                        Some("（未填）"),
                                    ) {
                                        field.value = v;
                                    }
                                }
                                FieldKind::TriBool => {
                                    let cur = field.value.clone();
                                    if let Some(v) = combo_opts(
                                        ui,
                                        &format!("f_{}", field.slot),
                                        &cur,
                                        &["true", "false"],
                                        Some("（未填）"),
                                    ) {
                                        field.value = v;
                                    }
                                }
                                FieldKind::GroupText => {
                                    ui.add(
                                        TextEdit::multiline(&mut field.value)
                                            .desired_rows(2)
                                            .desired_width(380.0)
                                            .hint_text("{\"n_x\": 2, \"n_y\": 2, \"pitch\": 80}"),
                                    );
                                }
                                FieldKind::Text => {
                                    ui.add(
                                        TextEdit::singleline(&mut field.value)
                                            .desired_width(240.0)
                                            .hint_text(field.slot.as_str()),
                                    );
                                }
                            }
                            ui.end_row();
                        }
                    });
            });

        ui.horizontal_wrapped(|ui| {
            ui.label("单位声明（engine.units.UNIT_TABLE）");
            for family in UNIT_FAMILIES {
                let current = self.form.units.get(family).cloned().unwrap_or_default();
                ui.label(family);
                let opts = engine::unit_keys(family);
                if let Some(v) = combo_opts(ui, &format!("unit_{}", family), &current, &opts, None)
                {
                    self.form.units.insert(family.to_string(), v);
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("设计内力 forces（荷载组合由外部给定）");
            for (name, field) in FORCE_NAMES.iter().zip(self.form.forces.iter_mut()) {
                ui.label(*name);
                ui.add(
                    TextEdit::singleline(field)
                        .desired_width(80.0)
                        .hint_text(*name),
                );
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("data/examples/");
            let ex_name = if self.example_idx == 0 {
                String::new()
            } else {
                self.examples
                    .get(self.example_idx - 1)
                    .cloned()
                    .unwrap_or_default()
            };
            let mut idx = self.example_idx;
            egui::ComboBox::from_id_salt("verify_examples")
                .selected_text(ex_name.as_str())
                .show_ui(ui, |ui| {
                    if ui.selectable_label(idx == 0, "").clicked() {
                        idx = 0;
                    }
                    for (i, n) in self.examples.iter().enumerate() {
                        if ui.selectable_label(idx == i + 1, n.as_str()).clicked() {
                            idx = i + 1;
                        }
                    }
                });
            self.example_idx = idx;
            if ui.button("载入示例参数卡").clicked() {
                self.load_example(data_dir);
            }
            if ui.button("验算").clicked() {
                self.run(data_dir);
            }
            if ui.button("清空结果").clicked() {
                self.clear();
            }
        });
        ui.horizontal(|ui| {
            ui.label("参数卡路径");
            ui.add(
                TextEdit::singleline(&mut self.load_path)
                    .desired_width(420.0)
                    .hint_text("X.json"),
            );
            if ui.button("从文件载入").clicked() {
                self.load_file_path();
            }
        });

        ui.add_space(4.0);
        ui.label(RichText::new(self.summary.clone()).strong());

        ui.group(|ui| {
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new("逐步计算 steps").strong());
            table(
                ui,
                "t_steps",
                &[
                    "步序",
                    "公式 id",
                    "式体",
                    "代入",
                    "结果",
                    "单位",
                    "符号含义",
                ],
                &self.steps,
                110.0,
            );
            ui.label(RichText::new("依据条款 basis").strong());
            table(
                ui,
                "t_basis",
                &["条款 id", "标题", "kind", "status", "强条"],
                &self.basis,
                90.0,
            );
            ui.label(RichText::new("拒算项 blocked").strong());
            table(
                ui,
                "t_blocked",
                &["kind", "id", "status", "原因"],
                &self.blocked,
                110.0,
            );
        });
        section(
            ui,
            "结果原文（与 sdc run 同一批行）",
            "verify_text",
            &self.text,
            260.0,
        );
    }
}

// ---------------------------------------------------------------------------
// Tab 2: check
// ---------------------------------------------------------------------------

struct CheckPage {
    doc_path: String,
    ir_path: String,
    summary: String,
    notice: String,
    parse_text: String,
    check_text: String,
    findings: Vec<Vec<String>>,
    inactive: Vec<Vec<String>>,
    exit_code: Option<i32>,
}

impl CheckPage {
    fn new() -> Self {
        CheckPage {
            doc_path: String::new(),
            ir_path: String::new(),
            summary: "尚未核查。异常/可疑的分级由依据条款的档位决定，依据未核对时限值类规则不硬判不符合。"
                .to_string(),
            notice: String::new(),
            parse_text: String::new(),
            check_text: String::new(),
            findings: Vec::new(),
            inactive: Vec::new(),
            exit_code: None,
        }
    }

    fn parse_document(&mut self) -> Option<String> {
        let doc = self.doc_path.trim().to_string();
        if doc.is_empty() {
            self.notice = "[warn] 先选择设计说明文档".to_string();
            return None;
        }
        let stem = paths::stem(&doc);
        let scratch = std::env::temp_dir().join("sdc-gui");
        let _ = fs::create_dir_all(&scratch);
        let target = scratch.join(format!("{}.ir.json", stem));
        let target_s = target.to_string_lossy().into_owned();
        match parse::build_ir(&doc) {
            Ok(ir) => match parse::write_ir(&ir, &target_s) {
                Ok(written) => {
                    self.parse_text = format!("{}\nIR 已写入：{}", ir_summary(&ir, None), written);
                    self.ir_path = paths::abspath(&written);
                    self.notice = format!("[info] 已生成 IR：{}", paths::basename(&written));
                    Some(self.ir_path.clone())
                }
                Err(e) => {
                    self.parse_text = e.message.clone();
                    self.notice = format!("[error] 解析失败：{}", e.message.trim());
                    None
                }
            },
            Err(e) => {
                self.parse_text = format!("{}：文档不可读：{}", doc, e.message);
                self.notice = format!("[error] 解析失败：{}", e.message.trim());
                None
            }
        }
    }

    fn check(&mut self, data_dir: &str) {
        let path = self.ir_path.trim().to_string();
        if path.is_empty() {
            self.notice = "[warn] 先解析文档或选择现成 IR".to_string();
            return;
        }
        let (report_opt, code, error) = commands::check_command(data_dir, &path);
        self.exit_code = Some(code);
        match report_opt {
            None => {
                self.findings.clear();
                self.inactive.clear();
                self.check_text = error.clone();
                self.summary = format!("核查未完成（退出码 {}）：{}", code, error.trim());
                self.notice = format!("[error] {}", error.trim());
            }
            Some(report) => {
                let counts = report
                    .get("counts")
                    .cloned()
                    .unwrap_or(JsonValue::obj(vec![]));
                let meta = report
                    .get("meta")
                    .cloned()
                    .unwrap_or(JsonValue::obj(vec![]));
                let fp: String = jstr(&meta, "data_fingerprint").chars().take(12).collect();
                self.summary = format!(
                    "文档级结论：{}｜异常 {}｜可疑 {}｜退出码 {}｜规则库 {} 条｜指纹 {}",
                    jstr(&report, "conclusion"),
                    ji64(&counts, "abnormal"),
                    ji64(&counts, "suspicious"),
                    code,
                    ji64(&report, "rules_total"),
                    fp
                );
                self.findings = report
                    .get("findings")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .map(|item| {
                                let evidence = item
                                    .get("evidence")
                                    .and_then(|v| v.as_array())
                                    .and_then(|e| e.first())
                                    .cloned()
                                    .unwrap_or(JsonValue::Null);
                                let where_s = if evidence.is_null() {
                                    String::new()
                                } else {
                                    format!(
                                        "第 {} 段：{}",
                                        evidence.get("para").map(py_str_value).unwrap_or_default(),
                                        jstr(&evidence, "text")
                                    )
                                };
                                let clause_ids: Vec<String> = item
                                    .get("clause_ids")
                                    .and_then(|v| v.as_array())
                                    .map(|c| c.iter().map(py_str_value).collect())
                                    .unwrap_or_default();
                                vec![
                                    jstr(item, "level"),
                                    jstr(item, "rule_id"),
                                    jstr(item, "name"),
                                    jstr(item, "outcome"),
                                    jstr(item, "status"),
                                    clause_ids.join(", "),
                                    where_s,
                                ]
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                self.inactive = report
                    .get("not_activated")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .map(|item| vec![jstr(item, "rule_id"), jstr(item, "reason")])
                            .collect()
                    })
                    .unwrap_or_default();
                self.check_text = rules::render_report(&report);
                self.notice = format!("[info] 核查完成（退出码 {}）", code);
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, data_dir: &str) {
        ui.horizontal(|ui| {
            ui.label("文档");
            ui.add(
                TextEdit::singleline(&mut self.doc_path)
                    .desired_width(520.0)
                    .hint_text("设计说明文档（.docx/.txt/.md）"),
            );
        });
        ui.horizontal(|ui| {
            ui.label("IR");
            ui.add(
                TextEdit::singleline(&mut self.ir_path)
                    .desired_width(520.0)
                    .hint_text("IR 文件（解析后自动填；也可以直接指向现成 IR）"),
            );
        });
        ui.horizontal(|ui| {
            if ui.button("① 解析为 IR（进程内）").clicked() {
                self.parse_document();
            }
            if ui.button("② 核查（三级判定）").clicked() {
                self.check(data_dir);
            }
        });
        ui.label(self.summary.as_str());
        section(ui, "核查清单原文", "check_text", &self.check_text, 220.0);
        ui.label(RichText::new("非 pass 项 findings").strong());
        table(
            ui,
            "t_findings",
            &[
                "等级",
                "规则 id",
                "规则名",
                "判定",
                "依据档位",
                "条款",
                "原文证据",
            ],
            &self.findings,
            140.0,
        );
        ui.label(RichText::new("未启用的规则").strong());
        table(
            ui,
            "t_inactive",
            &["规则 id", "未启用原因"],
            &self.inactive,
            110.0,
        );
        section(ui, "解析输出", "check_parse_text", &self.parse_text, 110.0);
    }
}

// ---------------------------------------------------------------------------
// Tab 3: checklist
// ---------------------------------------------------------------------------

struct ChecklistPage {
    ir_path: String,
    summary: String,
    notice: String,
    text: String,
    rows: Vec<JsonValue>,
    answers: Vec<String>,
    exit_code: Option<i32>,
}

impl ChecklistPage {
    fn new() -> Self {
        ChecklistPage {
            ir_path: String::new(),
            summary: "尚未生成。共 107 条（全 8 章），只有少数条目挂得上自动初判，其余必须人工确认——这是事实，界面不替它涂绿。"
                .to_string(),
            notice: String::new(),
            text: String::new(),
            rows: Vec::new(),
            answers: Vec::new(),
            exit_code: None,
        }
    }

    fn build_with(
        &mut self,
        data_dir: &str,
        ir_path: Option<&str>,
        answers: Option<&BTreeMap<String, JsonValue>>,
    ) {
        let (kb_opt, kberr) = commands::load_kb_or_error(data_dir);
        let kb = match kb_opt {
            Some(k) => k,
            None => {
                self.text = kberr.clone();
                self.summary = format!("未完成（退出码 2）：{}", kberr.trim());
                self.notice = format!("[error] {}", kberr.trim());
                self.exit_code = Some(2);
                return;
            }
        };
        let path = ir_path
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| self.ir_path.trim().to_string());
        let ir = if path.is_empty() {
            None
        } else {
            match parse::load_ir(&path) {
                Ok(ir) => Some(ir),
                Err(e) => {
                    let msg = format!("IR 不可用：{}\n", e.message);
                    self.text = msg.clone();
                    self.summary = format!("未完成（退出码 2）：{}", msg.trim());
                    self.notice = format!("[error] {}", msg.trim());
                    self.exit_code = Some(2);
                    return;
                }
            }
        };
        let report = match checklist::build_report(&kb, ir.as_ref(), answers) {
            Ok(r) => r,
            Err(e) => {
                self.text = e.message.clone();
                self.summary = format!("未完成（退出码 {}）：{}", e.code, e.message);
                self.notice = format!("[error] {}", e.message);
                self.exit_code = Some(e.code);
                return;
            }
        };
        let ir_used = jbool(&report, "ir_used");
        let summary_obj = report
            .get("summary")
            .cloned()
            .unwrap_or(JsonValue::obj(vec![]));
        let missing: Vec<String> = summary_obj
            .get("chapters_missing")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().map(py_str_value).collect())
            .unwrap_or_default();
        let code = if !ir_used || !missing.is_empty() {
            1
        } else {
            0
        };
        self.exit_code = Some(code);
        let by_verdict = summary_obj
            .get("by_verdict")
            .and_then(|v| v.as_object())
            .map(|p| p.to_vec())
            .unwrap_or_default();
        let dist: Vec<String> = by_verdict
            .iter()
            .map(|(k, v)| {
                let l = checklist::verdict_label(k);
                format!(
                    "{}={}",
                    if l.is_empty() { k.as_str() } else { l },
                    v.as_i64().unwrap_or(0)
                )
            })
            .collect();
        let covered = summary_obj
            .get("chapters_covered")
            .and_then(|v| v.as_array())
            .map(|a| a.len())
            .unwrap_or(0);
        let mut s = format!(
            "条目 {} 条｜覆盖 {} 章｜判定分布 {}｜退出码 {}",
            ji64(&summary_obj, "total"),
            covered,
            dist.join("、"),
            code
        );
        if !missing.is_empty() {
            s.push_str(&format!("｜未覆盖的章：{}", missing.join("、")));
        }
        self.summary = s;
        self.notice = format!("[info] 检查单已生成（退出码 {}）", code);
        let entries = report
            .get("entries")
            .and_then(|v| v.as_array())
            .map(|a| a.to_vec())
            .unwrap_or_default();
        self.answers = entries.iter().map(|r| jstr(r, "human_answer")).collect();
        self.rows = entries;
        self.text = checklist::render_text(&report);
    }

    fn build(
        &mut self,
        data_dir: &str,
        ir_path: Option<&str>,
        answers: Option<&BTreeMap<String, JsonValue>>,
    ) {
        self.build_with(data_dir, ir_path, answers);
    }

    fn apply_answers(&mut self, data_dir: &str) {
        let mut map: BTreeMap<String, JsonValue> = BTreeMap::new();
        for (idx, row) in self.rows.iter().enumerate() {
            let answer = self.answers.get(idx).cloned().unwrap_or_default();
            if !answer.is_empty() {
                map.insert(jstr(row, "id"), JsonValue::str(answer));
            }
        }
        if map.is_empty() {
            self.notice = "[warn] 没有人工答复可提交（先在「人工答复」列里选）".to_string();
            return;
        }
        self.build_with(data_dir, None, Some(&map));
    }

    fn ui(&mut self, ui: &mut Ui, data_dir: &str) {
        ui.horizontal(|ui| {
            ui.label("IR");
            ui.add(
                TextEdit::singleline(&mut self.ir_path)
                    .desired_width(520.0)
                    .hint_text("可选：接 IR 做自动初判；不接则全部条目只能待人工确认"),
            );
            if ui.button("生成检查单").clicked() {
                self.build(data_dir, None, None);
            }
            if ui.button("按人工答复重新判定").clicked() {
                self.apply_answers(data_dir);
            }
        });
        ui.label(self.summary.as_str());

        let rows = self.rows.clone();
        let answers = &mut self.answers;
        egui::ScrollArea::both()
            .id_salt("checklist_table")
            .max_height(300.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                egui::Grid::new("checklist_grid")
                    .striped(true)
                    .show(ui, |ui| {
                        for h in [
                            "条目 id",
                            "章",
                            "标题",
                            "自动初判",
                            "人工答复",
                            "status",
                            "强条",
                            "出处渠道",
                        ] {
                            ui.strong(h);
                        }
                        ui.end_row();
                        for (idx, row) in rows.iter().enumerate() {
                            ui.label(jstr(row, "id"));
                            ui.label(jstr(row, "chapter_text"));
                            ui.label(jstr(row, "title"));
                            ui.label(jstr(row, "verdict_label"));
                            let cur = answers.get(idx).cloned().unwrap_or_default();
                            let mut picked: Option<String> = None;
                            egui::ComboBox::from_id_salt(format!("ans_{}", idx))
                                .selected_text(if cur.is_empty() {
                                    "（未答复）"
                                } else {
                                    cur.as_str()
                                })
                                .show_ui(ui, |ui| {
                                    if ui.selectable_label(cur.is_empty(), "（未答复）").clicked()
                                    {
                                        picked = Some(String::new());
                                    }
                                    for opt in checklist::ANSWER_OPTIONS {
                                        if ui.selectable_label(cur == *opt, *opt).clicked() {
                                            picked = Some((*opt).to_string());
                                        }
                                    }
                                });
                            if let Some(v) = picked {
                                if idx < answers.len() {
                                    answers[idx] = v;
                                }
                            }
                            ui.label(jstr(row, "status"));
                            ui.label(if jbool(row, "mandatory") { "是" } else { "" });
                            ui.label(jstr(row, "source"));
                            ui.end_row();
                        }
                    });
            });
        section(
            ui,
            "清单原文（sdc checklist 的输出）",
            "checklist_text",
            &self.text,
            260.0,
        );
    }
}

// ---------------------------------------------------------------------------
// Tab 4: export
// ---------------------------------------------------------------------------

struct ExportPage {
    out_dir: String,
    case_path: String,
    ir_path: String,
    log: String,
    notice: String,
}

impl ExportPage {
    fn new() -> Self {
        let cwd = std::env::current_dir()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| ".".to_string());
        ExportPage {
            out_dir: Path::new(&cwd)
                .join(".tmp_parse")
                .join("reports")
                .to_string_lossy()
                .into_owned(),
            case_path: String::new(),
            ir_path: String::new(),
            log: String::new(),
            notice: String::new(),
        }
    }

    fn out_path(&self, name: &str) -> String {
        let dir = if self.out_dir.trim().is_empty() {
            std::env::current_dir()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| ".".to_string())
        } else {
            paths::abspath(self.out_dir.trim())
        };
        let _ = fs::create_dir_all(&dir);
        Path::new(&dir).join(name).to_string_lossy().into_owned()
    }

    fn lines(
        &self,
        kind: &str,
        written: &Option<String>,
        code: i32,
        error: &str,
        source_code: i32,
    ) -> String {
        match written {
            None => format!(
                "{}未写出（退出码 {}）：落盘前自检未通过\n{}\n说明：自检不过就不写文件，这是交付物纪律（口径 K40/K41），不是导出功能坏了。",
                kind,
                code,
                error.trim_end()
            ),
            Some(path) => {
                let payload = fs::read(path).unwrap_or_default();
                let refs = report::find_external_refs(&payload).map(|v| v.len()).unwrap_or(99);
                let meta = report::metadata_values(&payload).unwrap_or(JsonValue::obj(vec![]));
                let visible = report::body_text(&payload).unwrap_or_default();
                format!(
                    "{}已导出：{}\n退出码：{}（判定通路 {}，导出 {}）\n文件大小：{} 字节\n0 外链自检：{} 处违规（口径 K40 的机器定义）\ndocProps：creator={}｜lastModifiedBy={}｜Application={}\n免责声明在正文里：{}（{}）",
                    kind,
                    paths::basename(path),
                    code.max(source_code),
                    source_code,
                    code,
                    payload.len(),
                    refs,
                    jstr(&meta, "creator"),
                    jstr(&meta, "lastModifiedBy"),
                    jstr(&meta, "Application"),
                    if visible.contains(sdc_core::DISCLAIMER) { "是" } else { "否" },
                    sdc_core::DISCLAIMER
                )
            }
        }
    }

    fn export_result(&mut self, data_dir: &str, out_path: Option<&str>) -> (Option<String>, i32) {
        let case = self.case_path.trim().to_string();
        if case.is_empty() {
            self.notice = "[warn] 先选择参数卡".to_string();
            return (None, 2);
        }
        let (result, code, error) = commands::run_case_command(data_dir, &case, None);
        let result = match result {
            None => {
                self.log = format!(
                    "验算书未写出：参数卡通路失败（退出码 {}）\n{}",
                    code,
                    error.trim_end()
                );
                self.notice = format!(
                    "[error] 验算书未写出：参数卡通路失败（退出码 {}）；{}",
                    code,
                    error.trim()
                );
                return (None, code);
            }
            Some(r) => r,
        };
        let target = out_path
            .map(|s| s.to_string())
            .unwrap_or_else(|| self.out_path("验算书.docx"));
        let body = report::result_body(&result, &case);
        let (written, export_code, err) = commands::export_command(&body, &target);
        self.log = self.lines("验算书", &written, export_code, &err, code);
        self.notice = match &written {
            Some(p) => format!("[info] 验算书已导出：{}", paths::basename(p)),
            None => format!("[error] {}", err.trim()),
        };
        (written, code.max(export_code))
    }

    fn export_check(&mut self, data_dir: &str, out_path: Option<&str>) -> (Option<String>, i32) {
        let ir = self.ir_path.trim().to_string();
        if ir.is_empty() {
            self.notice = "[warn] 先选择 IR（可在页签②解析得到）".to_string();
            return (None, 2);
        }
        let (report_opt, code, error) = commands::check_command(data_dir, &ir);
        let report_v = match report_opt {
            None => {
                self.log = format!("核查清单未写出：{}", error.trim_end());
                self.notice = format!("[error] {}", error.trim());
                return (None, code);
            }
            Some(r) => r,
        };
        let target = out_path
            .map(|s| s.to_string())
            .unwrap_or_else(|| self.out_path("核查清单.docx"));
        let body = report::check_body(&report_v);
        let (written, export_code, err) = commands::export_command(&body, &target);
        self.log = self.lines("核查清单", &written, export_code, &err, code);
        self.notice = match &written {
            Some(p) => format!("[info] 核查清单已导出：{}", paths::basename(p)),
            None => format!("[error] {}", err.trim()),
        };
        (written, code.max(export_code))
    }

    fn export_checklist(
        &mut self,
        data_dir: &str,
        out_path: Option<&str>,
    ) -> (Option<String>, i32) {
        let ir = self.ir_path.trim().to_string();
        let (report_opt, code, error) = commands::checklist_command(
            data_dir,
            if ir.is_empty() {
                None
            } else {
                Some(ir.as_str())
            },
            None,
        );
        let report_v = match report_opt {
            None => {
                self.log = format!("检查单未写出：{}", error.trim_end());
                self.notice = format!("[error] {}", error.trim());
                return (None, code);
            }
            Some(r) => r,
        };
        let target = out_path
            .map(|s| s.to_string())
            .unwrap_or_else(|| self.out_path("检查单.docx"));
        let body = report::checklist_body(&report_v, &ir);
        let (written, export_code, err) = commands::export_command(&body, &target);
        self.log = self.lines("检查单", &written, export_code, &err, code);
        self.notice = match &written {
            Some(p) => format!("[info] 检查单已导出：{}", paths::basename(p)),
            None => format!("[error] {}", err.trim()),
        };
        (written, code.max(export_code))
    }

    fn ui(&mut self, ui: &mut Ui, data_dir: &str) {
        ui.horizontal(|ui| {
            ui.label("输出目录");
            ui.add(TextEdit::singleline(&mut self.out_dir).desired_width(520.0));
        });
        ui.label("验算书输入：参数卡");
        ui.horizontal(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.case_path)
                    .desired_width(520.0)
                    .hint_text("参数卡 JSON（data/examples/*.json）"),
            );
        });
        ui.label("核查/检查单输入：IR");
        ui.horizontal(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.ir_path)
                    .desired_width(520.0)
                    .hint_text("IR 文件（.ir.json，由页签②解析得到）"),
            );
        });
        ui.horizontal(|ui| {
            if ui.button("导出验算书.docx").clicked() {
                self.export_result(data_dir, None);
            }
            if ui.button("导出核查清单.docx").clicked() {
                self.export_check(data_dir, None);
            }
            if ui.button("导出检查单.docx").clicked() {
                self.export_checklist(data_dir, None);
            }
        });
        section(ui, "导出记录", "export_log", &self.log, 320.0);
    }
}

// ---------------------------------------------------------------------------
// Tab 5: status
// ---------------------------------------------------------------------------

struct StatusPage {
    summary: String,
    notice: String,
    gates: Vec<Vec<String>>,
    progress: Vec<Vec<String>>,
    rules: Vec<Vec<String>>,
    queue: Vec<Vec<String>>,
    metrics_rows: Vec<Vec<String>>,
    metrics_json: Vec<JsonValue>,
    selfcheck_text: String,
    bench_text: String,
    selfcheck_ok: bool,
    exit_code: Option<i32>,
}

impl StatusPage {
    fn new(data_dir: &str) -> Self {
        let mut page = StatusPage {
            summary: String::new(),
            notice: String::new(),
            gates: Vec::new(),
            progress: Vec::new(),
            rules: Vec::new(),
            queue: Vec::new(),
            metrics_rows: Vec::new(),
            metrics_json: Vec::new(),
            selfcheck_text: String::new(),
            bench_text: String::new(),
            selfcheck_ok: false,
            exit_code: None,
        };
        page.refresh(data_dir);
        page
    }

    fn refresh(&mut self, data_dir: &str) {
        let report = selfcheck::build_report(data_dir);
        let trace = report
            .get("traceability")
            .cloned()
            .unwrap_or(JsonValue::obj(vec![]));
        let fp: String = jstr(&report, "data_fingerprint").chars().take(12).collect();
        let problems = report
            .get("problems")
            .and_then(|v| v.as_array())
            .map(|a| a.len())
            .unwrap_or(0);
        self.summary = format!(
            "数据目录：{}｜指纹 {}｜结构与引用问题 {} 项｜可溯源 {}/{}",
            jstr(&report, "data_dir"),
            fp,
            problems,
            ji64(&trace, "checked_with_channel"),
            ji64(&trace, "checked_total")
        );
        self.gates = report
            .get("modules")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .map(|g| {
                        let unready: Vec<String> = g
                            .get("unready")
                            .and_then(|v| v.as_array())
                            .map(|u| {
                                u.iter()
                                    .map(|it| format!("{} {}", jstr(it, "kind"), jstr(it, "id")))
                                    .collect()
                            })
                            .unwrap_or_default();
                        vec![
                            jstr(g, "module"),
                            jstr(g, "status"),
                            jstr(g, "reason"),
                            unready.join("; "),
                        ]
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.progress = match report.get("progress").and_then(|v| v.as_object()) {
            Some(pairs) => {
                let mut keys: Vec<&String> = pairs.iter().map(|(k, _)| k).collect();
                keys.sort();
                keys.iter()
                    .filter_map(|k| {
                        let row = pairs.iter().find(|(kk, _)| kk == *k).map(|(_, v)| v)?;
                        if ji64(row, "total") == 0 {
                            return None;
                        }
                        let pct = row
                            .get("percent_verified")
                            .and_then(|v| v.as_f64())
                            .unwrap_or(0.0);
                        Some(vec![
                            (*k).clone(),
                            ji64(row, "total").to_string(),
                            ji64(row, "verified").to_string(),
                            ji64(row, "located").to_string(),
                            ji64(row, "pending").to_string(),
                            py_format("%.1f", &[&pct as &dyn PyFmt]),
                        ])
                    })
                    .collect()
            }
            None => Vec::new(),
        };
        let rules_obj = report
            .get("rules")
            .cloned()
            .unwrap_or(JsonValue::obj(vec![]));
        self.rules = rules_obj
            .get("rules")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .map(|r| {
                        let blockers: Vec<String> = r
                            .get("blockers")
                            .and_then(|v| v.as_array())
                            .map(|b| b.iter().map(py_str_value).collect())
                            .unwrap_or_default();
                        vec![
                            jstr(r, "id"),
                            jstr(r, "check_type"),
                            jstr(r, "effective_status"),
                            jstr(r, "reason"),
                            blockers.join(", "),
                        ]
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.queue = report
            .get("verify_queue")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .map(|q| {
                        let rules: Vec<String> = q
                            .get("rules")
                            .and_then(|v| v.as_array())
                            .map(|b| b.iter().map(py_str_value).collect())
                            .unwrap_or_default();
                        let entries: Vec<String> = q
                            .get("entries")
                            .and_then(|v| v.as_array())
                            .map(|b| b.iter().map(py_str_value).collect())
                            .unwrap_or_default();
                        vec![
                            jstr(q, "clause_id"),
                            jstr(q, "status"),
                            ji64(q, "unlock_count").to_string(),
                            rules.join(", "),
                            entries.join(", "),
                        ]
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.selfcheck_text = selfcheck::render_text(&report);
        self.selfcheck_ok = jbool(&report, "ok");
        self.notice = format!(
            "[info] selfcheck 看板已刷新（ok={}）",
            if self.selfcheck_ok { "true" } else { "false" }
        );
    }

    fn run_bench(&mut self, data_dir: &str) {
        let wd = std::env::temp_dir().join("sdc-gui-suite");
        let wd_s = wd.to_string_lossy().into_owned();
        let (report_opt, code, error) =
            commands::bench_suite_command(data_dir, Some(&wd_s), false, false, false);
        match report_opt {
            None => {
                self.bench_text = error.clone();
                self.notice = format!("[error] {}", error.trim());
            }
            Some(report) => {
                self.exit_code = Some(code);
                let metrics = report
                    .get("metrics")
                    .and_then(|v| v.as_array())
                    .map(|a| a.to_vec())
                    .unwrap_or_default();
                self.metrics_rows = metrics
                    .iter()
                    .map(|r| {
                        vec![
                            jstr(r, "name"),
                            jstr(r, "gate"),
                            jstr(r, "measured"),
                            suite::status_label(
                                r.get("status").and_then(|v| v.as_str()).unwrap_or(""),
                            )
                            .to_string(),
                            jstr(r, "source"),
                        ]
                    })
                    .collect();
                self.metrics_json = metrics.clone();
                self.bench_text = suite::render_text(&report, false, Some(code));
                let count = |st: &str| {
                    metrics
                        .iter()
                        .filter(|r| r.get("status").and_then(|v| v.as_str()) == Some(st))
                        .count()
                };
                self.notice = format!(
                    "[info] 一键基准退出码 {}：达标 {}／不可判 {}／未达标 {}／不可用 {}",
                    code,
                    count("pass"),
                    count("unmeasurable"),
                    count("fail"),
                    count("unavailable")
                );
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, data_dir: &str) {
        ui.horizontal(|ui| {
            if ui.button("刷新 selfcheck 看板").clicked() {
                self.refresh(data_dir);
            }
            if ui.button("跑一键基准（sdc bench --all）").clicked() {
                self.run_bench(data_dir);
            }
        });
        ui.label(self.summary.as_str());
        ui.label(RichText::new("模块门控 [3]").strong());
        table(
            ui,
            "st_gate",
            &["模块", "门控", "原因", "未就绪依赖"],
            &self.gates,
            100.0,
        );
        ui.label(RichText::new("推进看板 [6]").strong());
        table(
            ui,
            "st_progress",
            &[
                "kind",
                "总数",
                "verified",
                "located",
                "pending",
                "verified %",
            ],
            &self.progress,
            90.0,
        );
        ui.label(RichText::new("规则未启用原因").strong());
        table(
            ui,
            "st_rules",
            &[
                "规则 id",
                "check_type",
                "有效档位",
                "未启用原因",
                "还差核对",
            ],
            &self.rules,
            110.0,
        );
        ui.label(RichText::new("核对队列 [7]").strong());
        table(
            ui,
            "st_queue",
            &["条款 id", "status", "解锁项数", "规则", "条目"],
            &self.queue,
            110.0,
        );
        ui.label(RichText::new("指标表（一键基准）").strong());
        table(
            ui,
            "st_metrics",
            &["指标", "门槛", "实测", "结论", "来源命令"],
            &self.metrics_rows,
            120.0,
        );
        section(
            ui,
            "selfcheck 原文",
            "st_selfcheck",
            &self.selfcheck_text,
            220.0,
        );
        section(ui, "bench --all 原文", "st_bench", &self.bench_text, 220.0);
    }
}

fn load_symbol_names(data_dir: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let kb = kb::load_kb_cached(data_dir);
    if let Some(recs) = kb.records.get("symbol") {
        for rec in recs {
            if let (Some(sym), Some(name)) = (
                rec.get("symbol").and_then(|v| v.as_str()),
                rec.get("name_zh").and_then(|v| v.as_str()),
            ) {
                if !name.is_empty() {
                    out.insert(sym.to_string(), name.to_string());
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Automated self test (drives all five tabs, runs verification and docx export)
// ---------------------------------------------------------------------------

struct AutoTest {
    out_json: String,
    shot_dir: String,
    export_dir: String,
    step: usize,
    waiting_shot: Option<String>,
    shot_requested: bool,
    finished: bool,
    report: BTreeMap<String, JsonValue>,
    shots: Vec<String>,
}

struct AppOpts {
    screenshot_out: Option<String>,
    probe_json: Option<String>,
    exit_after_first: bool,
    autotest: Option<AutoTest>,
}

struct SdcApp {
    data_dir: String,
    symbol_names: BTreeMap<String, String>,
    tab: usize,
    notice: String,
    verify: VerifyPage,
    check: CheckPage,
    checklist: ChecklistPage,
    export: ExportPage,
    status: StatusPage,
    start: Instant,
    font: Option<String>,
    first_frame_done: bool,
    first_frame_ms: f64,
    frame: u64,
    screenshot_out: Option<String>,
    probe_json: Option<String>,
    exit_after_first: bool,
    shot_requested: bool,
    shot_done: bool,
    closed: bool,
    autotest: Option<AutoTest>,
}

impl SdcApp {
    fn new(
        cc: &eframe::CreationContext<'_>,
        data_dir: String,
        opts: AppOpts,
        start: Instant,
    ) -> Self {
        let font = install_fonts(&cc.egui_ctx);
        let symbol_names = load_symbol_names(&data_dir);
        let verify = VerifyPage::new(&data_dir);
        let check = CheckPage::new();
        let checklist = ChecklistPage::new();
        let export = ExportPage::new();
        let status = StatusPage::new(&data_dir);
        let notice = status.notice.clone();
        SdcApp {
            data_dir,
            symbol_names,
            tab: 0,
            notice,
            verify,
            check,
            checklist,
            export,
            status,
            start,
            font,
            first_frame_done: false,
            first_frame_ms: 0.0,
            frame: 0,
            screenshot_out: opts.screenshot_out,
            probe_json: opts.probe_json,
            exit_after_first: opts.exit_after_first,
            shot_requested: false,
            shot_done: false,
            closed: false,
            autotest: opts.autotest,
        }
    }

    fn on_screenshot(&mut self, ctx: &egui::Context, image: &egui::ColorImage) {
        if let Some(at) = self.autotest.as_mut() {
            if let Some(name) = at.waiting_shot.take() {
                let path = Path::new(&at.shot_dir).join(&name);
                let path_s = path.to_string_lossy().into_owned();
                match save_png(&path_s, image) {
                    Ok(()) => at.shots.push(name),
                    Err(e) => {
                        at.report
                            .insert(format!("shot_error_{}", name), JsonValue::str(e));
                    }
                }
                at.shot_requested = false;
                return;
            }
        }
        if let Some(out) = self.screenshot_out.clone() {
            if !self.shot_done {
                if let Err(e) = save_png(&out, image) {
                    eprintln!("screenshot failed: {}", e);
                }
                if let Some(p) = self.probe_json.clone() {
                    write_probe_json(&p, self.first_frame_ms, &self.font);
                }
                self.shot_done = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    fn autotest_step(&mut self, ctx: &egui::Context) {
        let step = match self.autotest.as_ref() {
            Some(a) => a.step,
            None => return,
        };
        if step >= 5 {
            self.finish_autotest(ctx);
            return;
        }
        let data_dir = self.data_dir.clone();
        let key: String;
        let rec: JsonValue;
        let shot: String;
        match step {
            0 => {
                self.tab = 0;
                let ex_file = Path::new(&data_dir)
                    .join("examples")
                    .join("A2-fillet-weld.json")
                    .to_string_lossy()
                    .into_owned();
                let loaded = self.verify.load_card_file(&ex_file).is_ok();
                self.verify.run(&data_dir);
                key = "verify".to_string();
                shot = "01-verify.png".to_string();
                rec = JsonValue::obj(vec![
                    ("loaded", JsonValue::Bool(loaded)),
                    (
                        "exit_code",
                        JsonValue::int(self.verify.exit_code.unwrap_or(-1) as i64),
                    ),
                    ("summary", JsonValue::str(self.verify.summary.clone())),
                    ("steps", JsonValue::int(self.verify.steps.len() as i64)),
                    ("blocked", JsonValue::int(self.verify.blocked.len() as i64)),
                ]);
            }
            1 => {
                self.tab = 1;
                let doc = Path::new(&data_dir)
                    .join("synth")
                    .join("docx")
                    .join("SYNTH-0013.docx")
                    .to_string_lossy()
                    .into_owned();
                self.check.doc_path = doc;
                let parsed = self.check.parse_document().is_some();
                self.check.check(&data_dir);
                key = "check".to_string();
                shot = "02-check.png".to_string();
                rec = JsonValue::obj(vec![
                    ("parsed", JsonValue::Bool(parsed)),
                    (
                        "ir_path_set",
                        JsonValue::Bool(!self.check.ir_path.is_empty()),
                    ),
                    (
                        "exit_code",
                        JsonValue::int(self.check.exit_code.unwrap_or(-1) as i64),
                    ),
                    ("summary", JsonValue::str(self.check.summary.clone())),
                    ("findings", JsonValue::int(self.check.findings.len() as i64)),
                    ("inactive", JsonValue::int(self.check.inactive.len() as i64)),
                ]);
            }
            2 => {
                self.tab = 2;
                self.checklist.ir_path = self.check.ir_path.clone();
                self.checklist.build(&data_dir, None, None);
                key = "checklist".to_string();
                shot = "03-checklist.png".to_string();
                rec = JsonValue::obj(vec![
                    (
                        "exit_code",
                        JsonValue::int(self.checklist.exit_code.unwrap_or(-1) as i64),
                    ),
                    ("summary", JsonValue::str(self.checklist.summary.clone())),
                    ("entries", JsonValue::int(self.checklist.rows.len() as i64)),
                ]);
            }
            3 => {
                self.tab = 3;
                let export_dir = self
                    .autotest
                    .as_ref()
                    .map(|a| a.export_dir.clone())
                    .unwrap_or_default();
                let _ = fs::create_dir_all(&export_dir);
                self.export.out_dir = export_dir.clone();
                self.export.case_path = Path::new(&data_dir)
                    .join("examples")
                    .join("A2-fillet-weld.json")
                    .to_string_lossy()
                    .into_owned();
                self.export.ir_path = self.check.ir_path.clone();
                let (w1, rc1) = self.export.export_result(&data_dir, None);
                let log_result = self.export.log.clone();
                let second = Path::new(&export_dir)
                    .join("验算书-2.docx")
                    .to_string_lossy()
                    .into_owned();
                let (w2, _rc2) = self.export.export_result(&data_dir, Some(&second));
                let (wc, rcc) = self.export.export_check(&data_dir, None);
                let log_check = self.export.log.clone();
                let (wk, rck) = self.export.export_checklist(&data_dir, None);
                let log_checklist = self.export.log.clone();
                self.export.log = format!("{}\n\n{}\n\n{}", log_result, log_check, log_checklist);
                let same = match (&w1, &w2) {
                    (Some(a), Some(b)) => fs::read(a).ok() == fs::read(b).ok(),
                    _ => false,
                };
                let info = |w: &Option<String>| -> JsonValue {
                    match w {
                        Some(p) => {
                            let bytes = fs::read(p).unwrap_or_default();
                            let refs = report::find_external_refs(&bytes)
                                .map(|v| v.len())
                                .unwrap_or(99);
                            let meta =
                                report::metadata_values(&bytes).unwrap_or(JsonValue::obj(vec![]));
                            let visible = report::body_text(&bytes).unwrap_or_default();
                            JsonValue::obj(vec![
                                ("path", JsonValue::str(p.clone())),
                                ("bytes", JsonValue::int(bytes.len() as i64)),
                                ("sha256", JsonValue::str(sha256_hex(&bytes))),
                                ("external_refs", JsonValue::int(refs as i64)),
                                ("creator", JsonValue::str(jstr(&meta, "creator"))),
                                ("application", JsonValue::str(jstr(&meta, "Application"))),
                                (
                                    "disclaimer",
                                    JsonValue::Bool(visible.contains(sdc_core::DISCLAIMER)),
                                ),
                            ])
                        }
                        None => JsonValue::Null,
                    }
                };
                key = "export".to_string();
                shot = "04-export.png".to_string();
                rec = JsonValue::obj(vec![
                    ("result", info(&w1)),
                    ("result_exit_code", JsonValue::int(rc1 as i64)),
                    ("result_repeat_identical", JsonValue::Bool(same)),
                    ("check", info(&wc)),
                    ("check_exit_code", JsonValue::int(rcc as i64)),
                    ("checklist", info(&wk)),
                    ("checklist_exit_code", JsonValue::int(rck as i64)),
                ]);
            }
            4 => {
                self.tab = 4;
                self.status.refresh(&data_dir);
                self.status.run_bench(&data_dir);
                let metrics: Vec<JsonValue> = self.status.metrics_json.clone();
                let statuses: Vec<JsonValue> = metrics
                    .iter()
                    .map(|m| {
                        JsonValue::obj(vec![
                            ("name", m.get("name").cloned().unwrap_or(JsonValue::str(""))),
                            (
                                "measured",
                                m.get("measured").cloned().unwrap_or(JsonValue::str("")),
                            ),
                            (
                                "status",
                                m.get("status").cloned().unwrap_or(JsonValue::str("")),
                            ),
                        ])
                    })
                    .collect();
                key = "status".to_string();
                shot = "05-status.png".to_string();
                rec = JsonValue::obj(vec![
                    ("selfcheck_ok", JsonValue::Bool(self.status.selfcheck_ok)),
                    (
                        "selfcheck_summary",
                        JsonValue::str(self.status.summary.clone()),
                    ),
                    (
                        "bench_exit_code",
                        JsonValue::int(self.status.exit_code.unwrap_or(-1) as i64),
                    ),
                    ("metrics", JsonValue::arr(statuses)),
                    ("bench_notice", JsonValue::str(self.status.notice.clone())),
                ]);
            }
            _ => return,
        }
        if let Some(at) = self.autotest.as_mut() {
            at.report.insert(key, rec);
            at.waiting_shot = Some(shot);
            at.step += 1;
        }
    }

    fn finish_autotest(&mut self, ctx: &egui::Context) {
        let font_loaded = self.font.is_some();
        let font_val = match &self.font {
            Some(f) => JsonValue::str(f.clone()),
            None => JsonValue::Null,
        };
        let startup = JsonValue::obj(vec![
            ("first_frame_ms", JsonValue::float(self.first_frame_ms)),
            (
                "total_ms",
                JsonValue::float(self.start.elapsed().as_secs_f64() * 1000.0),
            ),
            ("font_loaded", JsonValue::Bool(font_loaded)),
            ("font", font_val),
        ]);
        let payload = if let Some(at) = self.autotest.as_mut() {
            if at.finished {
                return;
            }
            at.finished = true;
            at.report.insert("startup".to_string(), startup);
            at.report.insert(
                "screenshots".to_string(),
                JsonValue::arr(at.shots.iter().map(|s| JsonValue::str(s.clone())).collect()),
            );
            let payload = JsonValue::obj_owned(at.report.clone().into_iter().collect());
            let out = at.out_json.clone();
            if let Some(parent) = Path::new(&out).parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::write(&out, dumps_sorted_line(&payload));
            payload
        } else {
            JsonValue::obj(vec![])
        };
        let _ = payload;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

impl eframe::App for SdcApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.first_frame_done {
            self.first_frame_done = true;
            self.first_frame_ms = self.start.elapsed().as_secs_f64() * 1000.0;
        }
        let events = ctx.input(|i| i.events.clone());
        for ev in events {
            if let egui::Event::Screenshot { ref image, .. } = ev {
                self.on_screenshot(ctx, image.as_ref());
            }
        }
        let auto_ready = self
            .autotest
            .as_ref()
            .map(|a| a.waiting_shot.is_none() && !a.finished)
            .unwrap_or(false);
        if auto_ready {
            self.autotest_step(ctx);
        }

        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(format!("免责声明：{}", sdc_core::DISCLAIMER)).strong());
            });
        });
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.label(format!(
                "数据目录：{}｜引擎版本 {}｜{}",
                self.data_dir,
                sdc_core::VERSION,
                sdc_core::DISCLAIMER
            ));
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (i, title) in TAB_TITLES.iter().enumerate() {
                    let _ = ui.selectable_value(&mut self.tab, i, *title);
                }
            });
            if !self.notice.is_empty() {
                ui.label(
                    RichText::new(self.notice.clone()).color(egui::Color32::from_rgb(180, 80, 0)),
                );
            }
            ui.separator();
            let data_dir = self.data_dir.clone();
            let symbol_names = self.symbol_names.clone();
            let tab = self.tab;
            let mut notice = String::new();
            egui::ScrollArea::vertical()
                .id_salt("page_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    match tab {
                        0 => {
                            self.verify.ui(ui, &data_dir, &symbol_names);
                            notice = self.verify.notice.clone();
                        }
                        1 => {
                            self.check.ui(ui, &data_dir);
                            notice = self.check.notice.clone();
                        }
                        2 => {
                            self.checklist.ui(ui, &data_dir);
                            notice = self.checklist.notice.clone();
                        }
                        3 => {
                            self.export.ui(ui, &data_dir);
                            notice = self.export.notice.clone();
                        }
                        4 => {
                            self.status.ui(ui, &data_dir);
                            notice = self.status.notice.clone();
                        }
                        _ => {}
                    }
                });
            if !notice.is_empty() {
                self.notice = notice;
            }
        });

        self.frame += 1;
        if self.exit_after_first && !self.closed && self.frame >= 1 {
            if let Some(p) = self.probe_json.clone() {
                write_probe_json(&p, self.first_frame_ms, &self.font);
            }
            self.closed = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if self.screenshot_out.is_some()
            && !self.shot_requested
            && !self.shot_done
            && !self.exit_after_first
        {
            self.shot_requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            ctx.request_repaint();
        }
        let need_auto_shot = self
            .autotest
            .as_ref()
            .map(|a| a.waiting_shot.is_some() && !a.shot_requested && !a.finished)
            .unwrap_or(false);
        if need_auto_shot {
            if let Some(at) = self.autotest.as_mut() {
                at.shot_requested = true;
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            ctx.request_repaint();
        }
    }
}

fn main() {
    let start = Instant::now();
    let mut data_dir_arg: Option<String> = None;
    let mut screenshot_out: Option<String> = None;
    let mut probe_json: Option<String> = None;
    let mut exit_after_first = false;
    let mut autotest: Option<AutoTest> = None;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--data-dir" => {
                i += 1;
                if i < args.len() {
                    data_dir_arg = Some(args[i].clone());
                }
            }
            "--screenshot" => {
                i += 1;
                if i < args.len() {
                    screenshot_out = Some(args[i].clone());
                }
            }
            "--probe-json" => {
                i += 1;
                if i < args.len() {
                    probe_json = Some(args[i].clone());
                }
            }
            "--exit-after-first-frame" => exit_after_first = true,
            "--autotest" => {
                i += 1;
                let out_json = if i < args.len() {
                    args[i].clone()
                } else {
                    String::new()
                };
                autotest = Some(AutoTest {
                    out_json,
                    shot_dir: String::new(),
                    export_dir: String::new(),
                    step: 0,
                    waiting_shot: None,
                    shot_requested: false,
                    finished: false,
                    report: BTreeMap::new(),
                    shots: Vec::new(),
                });
            }
            "--shot-dir" => {
                i += 1;
                if i < args.len() {
                    if let Some(at) = autotest.as_mut() {
                        at.shot_dir = args[i].clone();
                    }
                }
            }
            "--export-dir" => {
                i += 1;
                if i < args.len() {
                    if let Some(at) = autotest.as_mut() {
                        at.export_dir = args[i].clone();
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    let data_dir = match paths::find_data_dir(data_dir_arg.as_deref()) {
        Ok(p) => p.to_string_lossy().into_owned(),
        Err(e) => {
            eprintln!("{}", e.message);
            std::process::exit(2);
        }
    };
    if !Path::new(&data_dir).join("clauses").is_dir() {
        eprintln!("数据目录不可用：{}（缺少 clauses/）", data_dir);
        std::process::exit(2);
    }
    let opts = AppOpts {
        screenshot_out,
        probe_json,
        exit_after_first,
        autotest,
    };
    let title = format!("钢结构连接与构件验算计算器（v{}）", sdc_core::VERSION);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 860.0])
            .with_min_inner_size([960.0, 640.0])
            .with_title(title),
        ..Default::default()
    };
    let res = eframe::run_native(
        "sdc-gui",
        options,
        Box::new(move |cc| {
            let app = SdcApp::new(cc, data_dir.clone(), opts, start);
            Ok::<Box<dyn eframe::App>, Box<dyn std::error::Error + Send + Sync>>(Box::new(app))
        }),
    );
    if let Err(e) = res {
        eprintln!("桌面界面不可用：{}", e);
        std::process::exit(1);
    }
}
