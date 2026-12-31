//! Verification engine: units, parameter-card normalization, table lookup,
//! status gate orchestration and human-readable rendering.

use crate::expr::{build_plan, evaluate, parse_expression, FormulaPlan};
use crate::kb::{module_gate, KB};
use crate::util::*;
use organ_core::json::JsonValue;
use std::collections::BTreeMap;

pub fn input_err(msg: impl Into<String>) -> SdcError {
    SdcError::input(msg)
}
pub fn engine_err(msg: impl Into<String>) -> SdcError {
    SdcError::degraded(msg)
}

pub const NEED_ADJUST_FLOOR: f64 = 0.95;
pub const RATIO_TOL: f64 = 1e-3;

pub const FAMILIES: &[&str] = &[
    "force",
    "moment",
    "length",
    "area",
    "second_moment",
    "stress",
    "angle",
];

pub const STEEL_GRADES: &[&str] = &["Q235", "Q275", "Q345", "Q355", "Q390", "Q420"];
pub const QUALITY_CLASSES: &[&str] = &["A", "B", "C", "D", "E"];
pub const WELD_QUALITY: &[&str] = &["一级", "二级", "三级"];
pub const BOLT_GRADES: &[&str] = &["4.6", "4.8", "5.6", "6.8", "8.8", "10.9"];
pub const LOAD_DIRECTIONS: &[&str] = &["侧面", "正面", "混合"];
pub const LOAD_STATES: &[&str] = &["受剪", "受拉", "剪拉联合"];
pub const WELD_TYPES: &[&str] = &["直缝", "斜缝", "T形对接"];
pub const GROOVE_FORMS: &[&str] = &["全熔透", "部分熔透"];
pub const BOLT_TYPES: &[&str] = &["C级", "A、B级"];
pub const HOLE_TYPES: &[&str] = &["标准孔", "大孔"];
pub const SECTION_CLASSES: &[&str] = &["a", "b", "c", "d"];
pub const SURFACE_TREATMENTS: &[&str] = &["喷砂", "涂富锌漆后喷砂", "手工钢丝刷清除浮锈", "不处理"];
pub const CONNECTION_TYPES: &[&str] = &["摩擦型"];

pub fn enum_slots(slot: &str) -> Option<Vec<&'static str>> {
    Some(match slot {
        "steel_grade" => STEEL_GRADES.to_vec(),
        "quality_class" => QUALITY_CLASSES.to_vec(),
        "weld_quality_class" => WELD_QUALITY.to_vec(),
        "bolt_grade" => BOLT_GRADES.to_vec(),
        "load_direction" => LOAD_DIRECTIONS.to_vec(),
        "load_state" => LOAD_STATES.to_vec(),
        "weld_type" => WELD_TYPES.to_vec(),
        "groove_form" => GROOVE_FORMS.to_vec(),
        "bolt_type" => BOLT_TYPES.to_vec(),
        "hole_type" => HOLE_TYPES.to_vec(),
        "section_class" => SECTION_CLASSES.to_vec(),
        "surface_treatment" => SURFACE_TREATMENTS.to_vec(),
        "connection_type" => CONNECTION_TYPES.to_vec(),
        _ => return None,
    })
}

pub fn enum_slot_names() -> Vec<&'static str> {
    vec![
        "steel_grade",
        "quality_class",
        "weld_quality_class",
        "bolt_grade",
        "load_direction",
        "load_state",
        "weld_type",
        "groove_form",
        "bolt_type",
        "hole_type",
        "section_class",
        "surface_treatment",
        "connection_type",
    ]
}

pub fn scope_rejection(value: &str) -> Option<&'static str> {
    match value {
        "承压型" => Some("承压型高强螺栓（GB 50017-2017:11.4.3）属扩展项 E，首期只做摩擦型"),
        _ => None,
    }
}

pub fn slot_family(slot: &str) -> Option<&'static str> {
    Some(match slot {
        "b"
        | "t"
        | "h_f"
        | "l_w"
        | "d"
        | "d_0"
        | "t_min"
        | "t_max"
        | "a"
        | "l"
        | "l_0x"
        | "l_0y"
        | "e"
        | "sum_t"
        | "spacing"
        | "pitch"
        | "edge"
        | "end_distance"
        | "bearing_parts_min_thickness"
        | "i_x"
        | "i_y" => "length",
        "A" | "A_e" => "area",
        "I_x" | "I_y" => "second_moment",
        "angle_deg" | "theta" => "angle",
        _ => return None,
    })
}

pub const POSITIVE_INT_SLOTS: &[&str] = &["n_welds", "n_f", "n_v", "bolt_count"];
pub const FORCE_SLOTS: &[&str] = &["N", "V", "T"];
pub const MOMENT_SLOTS: &[&str] = &["M"];
pub const FORBIDDEN_SLOTS: &[&str] = &[
    "beta_f",
    "slip_factor_mu",
    "mu",
    "preload_P",
    "P",
    "phi",
    "f_f_w",
    "f_t_w",
    "f_c_w",
    "f_v_w",
    "f_t_b",
    "f_v_b",
    "f_c_b",
    "f",
];
pub const HEAD_SLOTS: &[&str] = &["case_id", "module", "forces", "units"];
pub const GROUP_KEYS: &[&str] = &["n_x", "n_y", "pitch", "edge", "coordinates"];

pub struct ModuleSlotSpec {
    pub required: &'static [&'static str],
    pub optional: &'static [&'static str],
}

pub fn module_slots(module: &str) -> Option<ModuleSlotSpec> {
    Some(match module {
        "butt_weld" => ModuleSlotSpec {
            required: &[
                "steel_grade",
                "thickness_group",
                "weld_quality_class",
                "weld_type",
                "groove_form",
                "b",
                "t",
                "l_w",
            ],
            optional: &["quality_class", "has_opening_gap", "angle_deg", "t_min"],
        },
        "fillet_weld" => ModuleSlotSpec {
            required: &[
                "steel_grade",
                "thickness_group",
                "h_f",
                "l_w",
                "n_welds",
                "load_direction",
            ],
            optional: &[
                "quality_class",
                "weld_quality_class",
                "t_min",
                "t_max",
                "angle_deg",
            ],
        },
        "bolt_normal" => ModuleSlotSpec {
            required: &[
                "steel_grade",
                "thickness_group",
                "bolt_grade",
                "bolt_type",
                "d",
                "d_0",
                "load_state",
                "group",
            ],
            optional: &[
                "quality_class",
                "weld_quality_class",
                "hole_type",
                "bearing_parts_min_thickness",
                "n_v",
                "t_min",
                "bolt_count",
                "sum_t",
            ],
        },
        "bolt_hsb_friction" => ModuleSlotSpec {
            required: &[
                "steel_grade",
                "thickness_group",
                "bolt_grade",
                "surface_treatment",
                "n_f",
                "bolt_count",
                "hole_type",
                "load_state",
                "group",
            ],
            optional: &["quality_class", "connection_type", "d", "d_0", "t_min"],
        },
        "column_buckling" => ModuleSlotSpec {
            required: &[
                "steel_grade",
                "thickness_group",
                "section",
                "section_class",
                "l_0x",
                "l_0y",
                "A",
            ],
            optional: &[
                "quality_class",
                "thickness_group_y",
                "I_x",
                "I_y",
                "i_x",
                "i_y",
                "b",
                "t",
            ],
        },
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// units.rs
// ---------------------------------------------------------------------------

pub fn unit_factor(family: &str, unit: &str) -> Option<f64> {
    Some(match (family, unit) {
        ("force", "N") => 1.0,
        ("force", "kN") => 1000.0,
        ("moment", "N·mm") => 1.0,
        ("moment", "N·m") => 1000.0,
        ("moment", "kN·mm") => 1000.0,
        ("moment", "kN·m") => 1000000.0,
        ("length", "mm") => 1.0,
        ("length", "cm") => 10.0,
        ("length", "m") => 1000.0,
        ("area", "mm2") => 1.0,
        ("area", "mm²") => 1.0,
        ("area", "cm2") => 100.0,
        ("area", "cm²") => 100.0,
        ("area", "m2") => 1000000.0,
        ("area", "m²") => 1000000.0,
        ("second_moment", "mm4") => 1.0,
        ("second_moment", "mm⁴") => 1.0,
        ("second_moment", "cm4") => 10000.0,
        ("second_moment", "cm⁴") => 10000.0,
        ("second_moment", "m4") => 1000000000.0,
        ("second_moment", "m⁴") => 1000000000.0,
        ("stress", "MPa") => 1.0,
        ("stress", "N/mm2") => 1.0,
        ("stress", "N/mm²") => 1.0,
        ("angle", "deg") => 1.0,
        ("angle", "°") => 1.0,
        _ => return None,
    })
}

pub fn unit_keys(family: &str) -> Vec<&'static str> {
    let mut v: Vec<&'static str> = match family {
        "force" => vec!["N", "kN"],
        "moment" => vec!["N·mm", "N·m", "kN·mm", "kN·m"],
        "length" => vec!["mm", "cm", "m"],
        "area" => vec!["mm2", "mm²", "cm2", "cm²", "m2", "m²"],
        "second_moment" => vec!["mm4", "mm⁴", "cm4", "cm⁴", "m4", "m⁴"],
        "stress" => vec!["MPa", "N/mm2", "N/mm²"],
        "angle" => vec!["deg", "°"],
        _ => vec![],
    };
    v.sort();
    v
}

pub fn default_units() -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    m.insert("force".into(), "N".into());
    m.insert("moment".into(), "N·mm".into());
    m.insert("length".into(), "mm".into());
    m.insert("area".into(), "mm2".into());
    m.insert("second_moment".into(), "mm4".into());
    m.insert("stress".into(), "MPa".into());
    m.insert("angle".into(), "deg".into());
    m
}

pub fn resolve_units(raw_units: Option<&JsonValue>) -> Res<BTreeMap<String, String>> {
    let mut units = default_units();
    let raw = match raw_units {
        None | Some(JsonValue::Null) => return Ok(units),
        Some(v) => v,
    };
    let pairs = match raw.as_object() {
        Some(p) => p,
        None => {
            return Err(input_err(py_format(
                "units 必须是对象，实际 %s",
                &[&raw.type_name()],
            )))
        }
    };
    let mut sorted: Vec<&(String, JsonValue)> = pairs.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    for (family, unit) in sorted {
        if !FAMILIES.contains(&family.as_str()) {
            return Err(input_err(py_format(
                "units 出现未知量纲族 %s（可用：%s）",
                &[family, &FAMILIES],
            )));
        }
        let ok = match unit.as_str() {
            Some(u) => unit_factor(family, u).is_some(),
            None => false,
        };
        if !ok {
            let keys = unit_keys(family);
            return Err(input_err(py_format(
                "单位 %r 不属于量纲族 %s（可用：%s）",
                &[unit, family, &keys],
            )));
        }
        units.insert(family.clone(), unit.as_str().unwrap().to_string());
    }
    Ok(units)
}

pub fn convert(value: f64, unit: &str, family: &str, where_: &str) -> Res<f64> {
    match unit_factor(family, unit) {
        Some(f) => Ok(value * f),
        None => Err(input_err(py_format(
            "%s：单位 %r 不在量纲族 %s 内",
            &[&where_, &unit, &family],
        ))),
    }
}

pub fn table_unit_to_internal(value: f64, unit: Option<&JsonValue>, where_: &str) -> Res<f64> {
    match unit {
        None | Some(JsonValue::Null) => Ok(value),
        Some(JsonValue::Str(u)) => {
            let family = match u.as_str() {
                "MPa" | "N/mm2" | "N/mm²" => Some("stress"),
                "kN" | "N" => Some("force"),
                "mm" => Some("length"),
                "" | "无量纲" => None,
                _ => {
                    return Err(input_err(py_format(
                        "%s：数值表单位 %r 无法归入内部量纲体系",
                        &[&where_, unit.unwrap()],
                    )))
                }
            };
            match family {
                None => Ok(value),
                Some(f) => {
                    let factor = unit_factor(f, u).unwrap_or(1.0);
                    Ok(value * factor)
                }
            }
        }
        Some(other) => Err(input_err(py_format(
            "%s：数值表单位 %r 无法归入内部量纲体系",
            &[&where_, other],
        ))),
    }
}

pub fn number(value: &JsonValue, where_: &str, allow_zero: bool) -> Res<f64> {
    let out = match value {
        JsonValue::Int(_) | JsonValue::BigInt(_) | JsonValue::Float(_) => {
            value.as_f64().unwrap_or(f64::NAN)
        }
        _ => {
            return Err(input_err(py_format(
                "%s：期望数值，实际 %r",
                &[&where_, value],
            )))
        }
    };
    if out.is_nan() || out.is_infinite() {
        return Err(input_err(py_format(
            "%s：数值非有限（%r）",
            &[&where_, value],
        )));
    }
    if out < 0.0 {
        return Err(input_err(py_format(
            "%s：不允许负值（%r）",
            &[&where_, value],
        )));
    }
    if out == 0.0 && !allow_zero {
        return Err(input_err(py_format("%s：不允许为 0", &[&where_])));
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// params.rs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct Card {
    pub case_id: String,
    pub module: String,
    pub values: BTreeMap<String, JsonValue>,
    pub units: BTreeMap<String, String>,
    pub table_axes: BTreeMap<String, JsonValue>,
}

impl Card {
    pub fn numeric_env(&self) -> BTreeMap<String, f64> {
        let mut env = BTreeMap::new();
        for (name, value) in &self.values {
            match value {
                JsonValue::Int(_) | JsonValue::BigInt(_) | JsonValue::Float(_) => {
                    if let Some(f) = value.as_f64() {
                        env.insert(name.clone(), f);
                    }
                }
                _ => {}
            }
        }
        env
    }
}

fn check_enum(slot: &str, value: &JsonValue) -> Res<()> {
    let allowed = enum_slots(slot).unwrap();
    let ok = match value.as_str() {
        Some(s) => allowed.contains(&s),
        None => false,
    };
    if !ok {
        return Err(input_err(py_format(
            "槽位 %s 取值 %r 不在输入词表 %s 内",
            &[&slot, value, &allowed],
        )));
    }
    Ok(())
}

fn validate_group(value: &JsonValue, units: &BTreeMap<String, String>) -> Res<JsonValue> {
    let pairs = match value.as_object() {
        Some(p) if !p.is_empty() => p,
        _ => {
            return Err(input_err(py_format(
                "group 必须是排列信息对象（可用键：%s）",
                &[&GROUP_KEYS],
            )))
        }
    };
    let mut unknown: Vec<String> = pairs
        .iter()
        .map(|(k, _)| k.clone())
        .filter(|k| !GROUP_KEYS.contains(&k.as_str()))
        .collect();
    unknown.sort();
    if !unknown.is_empty() {
        return Err(input_err(py_format(
            "group 存在未知键：%s",
            &[&unknown.join(", ").as_str()],
        )));
    }
    let mut out: Vec<(String, JsonValue)> = Vec::new();
    for key in GROUP_KEYS {
        let val = match value.get(key) {
            Some(v) => v,
            None => continue,
        };
        if *key == "coordinates" {
            let coords = match val.as_array() {
                Some(a) if !a.is_empty() => a,
                _ => return Err(input_err("group.coordinates 必须是非空 [[x, y], …] 列表")),
            };
            let mut out_pairs = Vec::new();
            for (index, pair) in coords.iter().enumerate() {
                let ok = match pair.as_array() {
                    Some(p) if p.len() == 2 => p.iter().all(|x| {
                        matches!(
                            x,
                            JsonValue::Int(_) | JsonValue::BigInt(_) | JsonValue::Float(_)
                        )
                    }),
                    _ => false,
                };
                if !ok {
                    return Err(input_err(py_format(
                        "group.coordinates[%d] 必须是两个数值",
                        &[&(index as i64)],
                    )));
                }
                let arr = pair.as_array().unwrap();
                let xv = arr[0].as_f64().unwrap_or(f64::NAN);
                let yv = arr[1].as_f64().unwrap_or(f64::NAN);
                let u = units.get("length").map(|s| s.as_str()).unwrap_or("mm");
                let x = convert(xv, u, "length", &format!("group.coordinates[{}].x", index))?;
                let y = convert(yv, u, "length", &format!("group.coordinates[{}].y", index))?;
                out_pairs.push(JsonValue::arr(vec![
                    JsonValue::float(x),
                    JsonValue::float(y),
                ]));
            }
            out.push((key.to_string(), JsonValue::arr(out_pairs)));
            continue;
        }
        let family = "length";
        let n = number(val, &format!("group.{}", key), false)?;
        let conv = convert(
            n,
            units.get(family).map(|s| s.as_str()).unwrap_or("mm"),
            family,
            &format!("group.{}", key),
        )?;
        out.push((key.to_string(), JsonValue::float(conv)));
    }
    Ok(JsonValue::obj_owned(out))
}

pub fn normalize_card(raw: &JsonValue) -> Res<Card> {
    let _obj = match raw.as_object() {
        Some(o) => o,
        None => {
            return Err(input_err(py_format(
                "参数卡必须是 JSON 对象，实际 %s",
                &[&raw.type_name()],
            )))
        }
    };
    let case_id = match raw.get("case_id").and_then(|v| v.as_str()) {
        Some(s) if !py_strip(s).is_empty() => s.to_string(),
        _ => return Err(input_err("参数卡缺少非空 case_id")),
    };
    let module = match raw.get("module").and_then(|v| v.as_str()) {
        Some(s) if !s.is_empty() => s.to_string(),
        Some(_) => return Err(input_err("参数卡缺少 module")),
        None => {
            // None or non-string
            match raw.get("module") {
                None | Some(JsonValue::Null) => return Err(input_err("参数卡缺少 module")),
                Some(_) => return Err(input_err("参数卡缺少 module")),
            }
        }
    };
    let sp = match module_slots(&module) {
        Some(sp) => sp,
        None => {
            return Err(input_err(py_format(
                "module 取值 %r 不在 5 个验算模块枚举 %s 内",
                &[&raw.get("module").unwrap(), &crate::kb::MODULES],
            )))
        }
    };
    let mut allowed: Vec<&str> = HEAD_SLOTS.to_vec();
    allowed.extend_from_slice(sp.required);
    allowed.extend_from_slice(sp.optional);
    let mut unknown: Vec<String> = raw
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, _)| k.clone())
        .filter(|k| !allowed.contains(&k.as_str()))
        .collect();
    unknown.sort();
    if !unknown.is_empty() {
        let hints: Vec<&str> = unknown
            .iter()
            .map(|s| s.as_str())
            .filter(|n| FORBIDDEN_SLOTS.contains(n))
            .collect();
        if !hints.is_empty() {
            return Err(input_err(py_format(
                "槽位 %s 属数据侧量（由知识库提供，未核对即 blocked），不允许由参数卡传入",
                &[&hints.join(", ").as_str()],
            )));
        }
        return Err(input_err(py_format(
            "参数卡存在 %s 模块未定义的槽位：%s",
            &[&module, &unknown.join(", ").as_str()],
        )));
    }
    let missing: Vec<&str> = sp
        .required
        .iter()
        .copied()
        .filter(|name| matches!(raw.get(name), None | Some(JsonValue::Null)))
        .collect();
    if !missing.is_empty() {
        return Err(input_err(py_format(
            "参数卡缺少必填槽位：%s",
            &[&missing.join(", ").as_str()],
        )));
    }
    let units = resolve_units(raw.get("units"))?;
    let mut values: BTreeMap<String, JsonValue> = BTreeMap::new();

    let all_slots: Vec<&str> = sp
        .required
        .iter()
        .chain(sp.optional.iter())
        .copied()
        .collect();
    for slot in all_slots {
        let value = match raw.get(slot) {
            None | Some(JsonValue::Null) => continue,
            Some(v) => v,
        };
        if enum_slots(slot).is_some() {
            if slot == "connection_type" {
                if let Some(s) = value.as_str() {
                    if let Some(msg) = scope_rejection(s) {
                        return Err(input_err(py_format("%s 槽位越界：%s", &[&slot, &msg])));
                    }
                }
            }
            check_enum(slot, value)?;
            values.insert(slot.to_string(), value.clone());
            continue;
        }
        if slot == "group" {
            values.insert(slot.to_string(), validate_group(value, &units)?);
            continue;
        }
        if slot == "section" {
            match value.as_str() {
                Some(s) if !py_strip(s).is_empty() => {
                    values.insert(slot.to_string(), value.clone());
                    continue;
                }
                _ => return Err(input_err("section 必须是非空截面名称字符串")),
            }
        }
        if slot == "has_opening_gap" {
            match value {
                JsonValue::Bool(_) => {
                    values.insert(slot.to_string(), value.clone());
                    continue;
                }
                _ => return Err(input_err("has_opening_gap 必须是布尔值（有无引弧板）")),
            }
        }
        if POSITIVE_INT_SLOTS.contains(&slot) {
            let ok = match value {
                JsonValue::Int(i) => *i > 0,
                JsonValue::BigInt(s) => !s.starts_with('-') && s.chars().any(|c| c != '0'),
                _ => false,
            };
            if !ok {
                return Err(input_err(py_format(
                    "槽位 %s 必须是正整数，实际 %r",
                    &[&slot, value],
                )));
            }
            values.insert(
                slot.to_string(),
                JsonValue::float(value.as_f64().unwrap_or(0.0)),
            );
            continue;
        }
        match slot_family(slot) {
            None => {
                if value.as_str().is_some() {
                    values.insert(slot.to_string(), value.clone());
                    continue;
                }
                let n = number(value, slot, false)?;
                values.insert(slot.to_string(), JsonValue::float(n));
            }
            Some(family) => {
                if let Some(s) = value.as_str() {
                    return Err(input_err(py_format(
                        "槽位 %s 应为 %s 量纲的数值，实际是字符串 %r",
                        &[&slot, &family, &s],
                    )));
                }
                let n = number(value, slot, false)?;
                let u = units.get(family).map(|s| s.as_str()).unwrap_or("mm");
                let conv = convert(n, u, family, slot)?;
                values.insert(slot.to_string(), JsonValue::float(conv));
            }
        }
    }

    let forces = match raw.get("forces") {
        Some(v @ JsonValue::Object(p)) if !p.is_empty() => v,
        _ => {
            return Err(input_err(
                "参数卡缺少 forces（设计内力，荷载组合由外部给定）",
            ))
        }
    };
    let allowed_forces: Vec<&str> = FORCE_SLOTS
        .iter()
        .chain(MOMENT_SLOTS.iter())
        .copied()
        .collect();
    let mut unknown_forces: Vec<String> = forces
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, _)| k.clone())
        .filter(|k| !allowed_forces.contains(&k.as_str()))
        .collect();
    unknown_forces.sort();
    if !unknown_forces.is_empty() {
        return Err(input_err(py_format(
            "forces 出现未知分量：%s（可用：%s）",
            &[&unknown_forces.join(", ").as_str(), &allowed_forces],
        )));
    }
    let mut force_names: Vec<&String> =
        forces.as_object().unwrap().iter().map(|(k, _)| k).collect();
    force_names.sort();
    for name in force_names {
        let family = if MOMENT_SLOTS.contains(&name.as_str()) {
            "moment"
        } else {
            "force"
        };
        let raw_val = forces.get(name).unwrap();
        let n = number(raw_val, &format!("forces.{}", name), true)?;
        let u = units.get(family).map(|s| s.as_str()).unwrap_or("N");
        let conv = convert(n, u, family, &format!("forces.{}", name))?;
        values.insert(name.clone(), JsonValue::float(conv));
    }

    let mut axes: BTreeMap<String, JsonValue> = BTreeMap::new();
    for axis_slot in [
        "steel_grade",
        "thickness_group",
        "weld_quality_class",
        "bolt_grade",
        "surface_treatment",
        "hole_type",
        "section_class",
        "load_direction",
        "groove_form",
        "bolt_type",
        "quality_class",
    ] {
        if let Some(v) = values.get(axis_slot) {
            axes.insert(axis_slot.to_string(), v.clone());
        }
    }
    Ok(Card {
        case_id: py_strip(&case_id).to_string(),
        module,
        values,
        units,
        table_axes: axes,
    })
}

// ---------------------------------------------------------------------------
// tables.rs
// ---------------------------------------------------------------------------

fn table_record<'a>(kb: &'a KB, table_id: &str) -> Res<&'a JsonValue> {
    let rec = match kb.get("table", table_id) {
        Some(r) if r.as_object().is_some() => r,
        _ => {
            return Err(engine_err(py_format(
                "数值表 %s 未入库，无法查表",
                &[&table_id],
            )))
        }
    };
    if rec.get("status").and_then(|v| v.as_str()) != Some("verified") {
        let status = rec.get("status").cloned().unwrap_or(JsonValue::Null);
        return Err(engine_err(py_format(
            "数值表 %s 的 status=%s，未核对不进计算（口径 K2/K15）",
            &[&table_id, &status],
        )));
    }
    Ok(rec)
}

fn table_entries<'a>(rec: &'a JsonValue, table_id: &str) -> Res<&'a Vec<JsonValue>> {
    match rec.get("values") {
        Some(JsonValue::Array(items)) if !items.is_empty() => Ok(items),
        _ => Err(engine_err(py_format(
            "数值表 %s 已声称 verified 但 values 为空",
            &[&table_id],
        ))),
    }
}

fn table_outputs(
    entry: &JsonValue,
    table_id: &str,
    unit: Option<&JsonValue>,
) -> Res<BTreeMap<String, f64>> {
    let outputs = match entry.get("outputs") {
        Some(JsonValue::Object(p)) if !p.is_empty() => p,
        _ => {
            return Err(engine_err(py_format(
                "数值表 %s 存在没有 outputs 的行",
                &[&table_id],
            )))
        }
    };
    let mut out = BTreeMap::new();
    let mut keys: Vec<&String> = outputs.iter().map(|(k, _)| k).collect();
    keys.sort();
    for key in keys {
        let value = entry.get("outputs").unwrap().get(key).unwrap();
        let num = match value {
            JsonValue::Int(_) | JsonValue::BigInt(_) | JsonValue::Float(_) => {
                value.as_f64().unwrap_or(f64::NAN)
            }
            _ => {
                return Err(engine_err(py_format(
                    "数值表 %s 的 outputs.%s 不是数值（%r）",
                    &[&table_id, key, value],
                )))
            }
        };
        let v = table_unit_to_internal(num, unit, &format!("数值表 {} outputs.{}", table_id, key))?;
        out.insert(key.clone(), v);
    }
    Ok(out)
}

fn declared_axes(rec: &JsonValue, table_id: &str) -> Res<Vec<String>> {
    let declared: Vec<String> = match rec.get("axes") {
        Some(JsonValue::Array(items)) => items.iter().map(py_str_value).collect(),
        _ => vec![],
    };
    if declared.is_empty() {
        return Err(engine_err(py_format("数值表 %s 未声明 axes", &[&table_id])));
    }
    Ok(declared)
}

fn group_lookup(
    rec: &JsonValue,
    table_id: &str,
    axes: &BTreeMap<String, JsonValue>,
) -> Res<Option<BTreeMap<String, f64>>> {
    let declared = declared_axes(rec, table_id)?;
    let missing: Vec<&String> = declared
        .iter()
        .filter(|n| !axes.contains_key(n.as_str()))
        .collect();
    if !missing.is_empty() {
        return Ok(None);
    }
    let unit = rec.get("unit");
    let mut matches: Vec<BTreeMap<String, f64>> = Vec::new();
    for entry in table_entries(rec, table_id)? {
        if entry.as_object().is_none() {
            return Err(engine_err(py_format(
                "数值表 %s 的行不是对象",
                &[&table_id],
            )));
        }
        let row_axes = match entry.get("axes") {
            Some(v @ JsonValue::Object(_)) => v,
            _ => {
                return Err(engine_err(py_format(
                    "数值表 %s 的行缺少 axes 匹配键",
                    &[&table_id],
                )))
            }
        };
        let mut all = true;
        for name in &declared {
            let want = axes.get(name).unwrap();
            let got = row_axes.get(name).unwrap_or(&JsonValue::Null);
            if !py_eq(got, want) {
                all = false;
                break;
            }
        }
        if all {
            matches.push(table_outputs(entry, table_id, unit)?);
        }
    }
    if matches.is_empty() {
        let desc: Vec<String> = declared
            .iter()
            .map(|name| format!("{}={}", name, py_str_value(axes.get(name).unwrap())))
            .collect();
        return Err(engine_err(py_format(
            "数值表 %s 中找不到分组 %s（分组边界与取值待正式文本核对）",
            &[&table_id, &desc.join(", ").as_str()],
        )));
    }
    if matches.len() > 1 && matches.iter().skip(1).any(|m| *m != matches[0]) {
        let vals: Vec<String> = declared
            .iter()
            .map(|name| py_str_value(axes.get(name).unwrap()))
            .collect();
        let tuple_repr = if vals.len() == 1 {
            format!("({},)", py_repr_str(&vals[0]))
        } else {
            format!(
                "({})",
                vals.iter()
                    .map(|s| py_repr_str(s))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        return Err(engine_err(py_format(
            "数值表 %s 的分组 %s 命中多行且取值不一致，属数据冲突",
            &[&table_id, &tuple_repr.as_str()],
        )));
    }
    Ok(Some(matches.remove(0)))
}

fn linear_lookup(
    rec: &JsonValue,
    table_id: &str,
    axes: &BTreeMap<String, JsonValue>,
    numeric_env: &BTreeMap<String, f64>,
) -> Res<Option<BTreeMap<String, f64>>> {
    let declared = declared_axes(rec, table_id)?;
    let numeric_axes: Vec<String> = declared
        .iter()
        .filter(|n| numeric_env.contains_key(n.as_str()))
        .cloned()
        .collect();
    if numeric_axes.is_empty() {
        return Ok(None);
    }
    if numeric_axes.len() > 1 {
        let nums: Vec<String> = numeric_axes.iter().map(|s| py_repr_str(s)).collect();
        let decl: Vec<String> = declared.iter().map(|s| py_repr_str(s)).collect();
        return Err(engine_err(format!(
            "数值表 {} 的 linear 数值轴不唯一（声明 [{}]，环境里命中 [{}]）",
            table_id,
            decl.join(", "),
            nums.join(", ")
        )));
    }
    let axis = numeric_axes[0].clone();
    let group_axes: Vec<String> = declared.iter().filter(|n| **n != axis).cloned().collect();
    let missing: Vec<&String> = group_axes
        .iter()
        .filter(|n| !axes.contains_key(n.as_str()))
        .collect();
    if !missing.is_empty() {
        return Ok(None);
    }
    let position = numeric_env[&axis];
    let unit = rec.get("unit");
    let mut points: Vec<(f64, BTreeMap<String, f64>)> = Vec::new();
    for entry in table_entries(rec, table_id)? {
        let x_ok = entry.as_object().is_some()
            && matches!(
                entry.get("x"),
                Some(JsonValue::Int(_) | JsonValue::BigInt(_) | JsonValue::Float(_))
            );
        if !x_ok {
            return Err(engine_err(py_format(
                "数值表 %s 的 linear 行需要数值键 x",
                &[&table_id],
            )));
        }
        if !group_axes.is_empty() {
            let row_axes = match entry.get("axes") {
                Some(v @ JsonValue::Object(_)) => v,
                _ => {
                    let ga: Vec<String> = group_axes.iter().map(|s| py_repr_str(s)).collect();
                    return Err(engine_err(format!(
                        "数值表 {} 的 linear 行缺少分组过滤键 axes（声明了 [{}]）",
                        table_id,
                        ga.join(", ")
                    )));
                }
            };
            let mut all = true;
            for name in &group_axes {
                let want = axes.get(name).unwrap();
                let got = row_axes.get(name).unwrap_or(&JsonValue::Null);
                if !py_eq(got, want) {
                    all = false;
                    break;
                }
            }
            if !all {
                continue;
            }
        }
        let x = entry.get("x").unwrap().as_f64().unwrap_or(f64::NAN);
        points.push((x, table_outputs(entry, table_id, unit)?));
    }
    if points.is_empty() {
        let desc: Vec<String> = group_axes
            .iter()
            .map(|name| format!("{}={}", name, py_str_value(axes.get(name).unwrap())))
            .collect();
        return Err(engine_err(py_format(
            "数值表 %s：分组 %s 在本表没有任何行（分类归属与表体不一致？）",
            &[&table_id, &desc.join(", ").as_str()],
        )));
    }
    points.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let first = points[0].0;
    let last = points[points.len() - 1].0;
    if position < first || position > last {
        return Err(engine_err(format!(
            "数值表 {}：轴 {}={} 超出表界 [{}, {}]，禁止外推（插值口径必须与原文一致，见 plan/04 A5 易错点）",
            table_id, axis, py_float_repr(position), py_float_repr(first), py_float_repr(last))));
    }
    let mut low = 0usize;
    for (index, point) in points.iter().enumerate().skip(1) {
        if point.0 >= position {
            low = index - 1;
            break;
        }
    }
    let x0 = points[low].0;
    let y0 = &points[low].1;
    if low + 1 >= points.len() || points[low + 1].0 == x0 || position == x0 {
        return Ok(Some(y0.clone()));
    }
    let x1 = points[low + 1].0;
    let y1 = &points[low + 1].1;
    let weight = (position - x0) / (x1 - x0);
    if y0.len() != y1.len() || y0.keys().zip(y1.keys()).any(|(a, b)| a != b) {
        return Err(engine_err(py_format(
            "数值表 %s 相邻两行的 outputs 键不一致",
            &[&table_id],
        )));
    }
    let mut out = BTreeMap::new();
    for (key, v0) in y0.iter() {
        let v1 = y1[key];
        out.insert(key.clone(), v0 + weight * (v1 - v0));
    }
    Ok(Some(out))
}

pub fn lookup(
    kb: &KB,
    table_id: &str,
    axes: &BTreeMap<String, JsonValue>,
    numeric_env: &BTreeMap<String, f64>,
) -> Res<Option<BTreeMap<String, f64>>> {
    let rec = table_record(kb, table_id)?;
    let mode = rec
        .get("interpolation")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    match mode {
        "group" | "none" => group_lookup(rec, table_id, axes),
        "linear" => linear_lookup(rec, table_id, axes, numeric_env),
        _ => {
            let m = rec.get("interpolation").cloned().unwrap_or(JsonValue::Null);
            Err(engine_err(py_format(
                "数值表 %s 的 interpolation=%r 不被支持",
                &[&table_id, &m],
            )))
        }
    }
}

// ---------------------------------------------------------------------------
// core.rs
// ---------------------------------------------------------------------------

fn kind_reason(status: &str) -> String {
    match status {
        "pending" => "status=pending（条号未确认），不进计算".to_string(),
        "located" => "status=located（条号/表号已定位，式体与数值未核对），不进计算".to_string(),
        "missing" => "依赖项未入库，不进计算".to_string(),
        other => format!("status={}，不进计算", other),
    }
}

fn symbol_field(kb: &KB, name: &str, field: &str, fallback: &str) -> String {
    if let Some(rec) = kb.get("symbol", name) {
        if let Some(v) = rec.get(field).and_then(|x| x.as_str()) {
            if !v.is_empty() {
                return v.to_string();
            }
        }
    }
    fallback.to_string()
}

fn satisfies(op: &str, actual: f64, bound: f64) -> Res<bool> {
    let tol = RATIO_TOL * bound.abs().max(1.0);
    let close = (actual - bound).abs() <= tol;
    Ok(match op {
        ">=" => actual > bound || close,
        "<=" => actual < bound || close,
        ">" => actual > bound,
        "<" => actual < bound,
        "==" => close,
        _ => return Err(engine_err(py_format("构造限值比较符 %r 不被支持", &[&op]))),
    })
}

fn expr_of(rec: &JsonValue, where_: &str) -> Res<String> {
    match rec.get("expr") {
        Some(JsonValue::Str(s)) => Ok(s.clone()),
        _ => Err(engine_err(py_format(
            "%s：expr 为空或非字符串，拒绝按默认值计算",
            &[&where_],
        ))),
    }
}

fn resolve(
    kb: &KB,
    card: &Card,
    requirements: &BTreeMap<String, Vec<String>>,
    formulas: Vec<JsonValue>,
    env: &mut BTreeMap<String, f64>,
    steps: &mut Vec<JsonValue>,
    notes: &mut Vec<String>,
) -> Res<Vec<(String, JsonValue, FormulaPlan)>> {
    let mut remaining = formulas;
    let mut pending_tables: Vec<String> = requirements.get("table").cloned().unwrap_or_default();
    pending_tables.sort();
    let mut checks: Vec<(String, JsonValue, FormulaPlan)> = Vec::new();

    loop {
        let mut progressed = false;
        let snapshot = remaining.clone();
        for rec in snapshot {
            let formula_id = rec.get("id").map(py_str_value).unwrap_or_default();
            let expr = expr_of(&rec, &formula_id)?;
            let plan = build_plan(&expr, &formula_id)?;
            if plan.kind != "derivation" {
                continue;
            }
            if plan.names.iter().any(|n| !env.contains_key(n)) {
                continue;
            }
            let target = plan.target.clone().unwrap_or_default();
            if env.contains_key(&target) {
                return Err(engine_err(py_format(
                    "派生式 %s 的目标 %s 已有值，式体与参数卡/查表结果冲突",
                    &[&formula_id, &target],
                )));
            }
            let value = evaluate(&plan.left, env, &formula_id)?;
            env.insert(target.clone(), value);
            let mut sub = Vec::new();
            for name in &plan.names {
                sub.push((name.clone(), JsonValue::float(env[name])));
            }
            let clause_id = rec.get("clause_id").cloned().unwrap_or(JsonValue::str(""));
            let raw_expr = rec.get("expr").cloned().unwrap_or(JsonValue::str(""));
            steps.push(JsonValue::obj(vec![
                ("no", JsonValue::int(steps.len() as i64 + 1)),
                ("formula_id", JsonValue::str(formula_id.clone())),
                ("clause_id", clause_id),
                ("expr", raw_expr),
                ("substituted", JsonValue::obj_owned(sub)),
                ("value", JsonValue::float(value)),
                (
                    "unit",
                    JsonValue::str(symbol_field(kb, &target, "unit", "")),
                ),
                (
                    "symbol_zh",
                    JsonValue::str(symbol_field(kb, &target, "name_zh", &target)),
                ),
                ("output", JsonValue::str(target.clone())),
            ]));
            if let Some(pos) = remaining
                .iter()
                .position(|r| r.get("id").map(py_str_value).unwrap_or_default() == formula_id)
            {
                remaining.remove(pos);
            }
            progressed = true;
        }
        let tables_snapshot = pending_tables.clone();
        for table_id in tables_snapshot {
            let values = lookup(kb, &table_id, &card.table_axes, env)?;
            let values = match values {
                Some(v) => v,
                None => continue,
            };
            let mut keys: Vec<&String> = values.keys().collect();
            keys.sort();
            for key in keys {
                if env.contains_key(key) {
                    return Err(engine_err(py_format(
                        "数值表 %s 输出的符号 %s 与已有量同名，数据侧量不允许由输入提供",
                        &[&table_id, key],
                    )));
                }
                env.insert(key.clone(), values[key]);
            }
            pending_tables.retain(|t| *t != table_id);
            progressed = true;
        }
        if !progressed {
            break;
        }
    }
    for table_id in &pending_tables {
        notes.push(format!(
            "数值表 {} 的轴值本算例取不到（参数卡未提供且派生式未产出），未查表",
            table_id
        ));
    }
    for rec in &remaining {
        let formula_id = rec.get("id").map(py_str_value).unwrap_or_default();
        let expr = expr_of(rec, &formula_id)?;
        let plan = build_plan(&expr, &formula_id)?;
        if plan.kind == "derivation" {
            let mut missing: Vec<String> = plan
                .names
                .iter()
                .filter(|n| !env.contains_key(*n))
                .cloned()
                .collect();
            missing.sort();
            missing.dedup();
            let id_val = rec.get("id").cloned().unwrap_or(JsonValue::Null);
            return Err(engine_err(format!(
                "派生式 {} 无法求解，缺少符号：{}",
                py_str_value(&id_val),
                missing.join(", ")
            )));
        }
    }
    for rec in remaining {
        let formula_id = rec.get("id").map(py_str_value).unwrap_or_default();
        let expr = expr_of(&rec, &formula_id)?;
        let plan = build_plan(&expr, &formula_id)?;
        checks.push((formula_id, rec, plan));
    }
    checks.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(checks)
}

fn evaluate_checks(
    checks: &[(String, JsonValue, FormulaPlan)],
    env: &BTreeMap<String, f64>,
    steps: &mut Vec<JsonValue>,
) -> Res<Vec<f64>> {
    if checks.is_empty() {
        return Err(engine_err("没有 <=/>= 验算式，无法给出结论"));
    }
    let mut ratios = Vec::new();
    for (formula_id, rec, plan) in checks {
        for name in &plan.names {
            if !env.contains_key(name) {
                return Err(engine_err(py_format(
                    "验算式 %s 缺少符号 %s（式体、查表或参数卡的对应关系未闭合）",
                    &[&formula_id.as_str(), &name.as_str()],
                )));
            }
        }
        let demand = evaluate(&plan.left, env, formula_id)?;
        let right = plan.right.as_ref().expect("check plan has right");
        let capacity = evaluate(right, env, formula_id)?;
        if capacity == 0.0 {
            return Err(engine_err(py_format(
                "验算式 %s 的抗力端为 0，比值无意义",
                &[&formula_id.as_str()],
            )));
        }
        let ratio = demand / capacity;
        if !ratio.is_finite() {
            return Err(engine_err(py_format(
                "验算式 %s 的比值不是有限值",
                &[&formula_id.as_str()],
            )));
        }
        ratios.push(ratio);
        let mut sub = Vec::new();
        for name in &plan.names {
            sub.push((name.clone(), JsonValue::float(env[name])));
        }
        let clause_id = rec.get("clause_id").cloned().unwrap_or(JsonValue::str(""));
        let raw_expr = rec.get("expr").cloned().unwrap_or(JsonValue::str(""));
        steps.push(JsonValue::obj(vec![
            ("no", JsonValue::int(steps.len() as i64 + 1)),
            ("formula_id", JsonValue::str(formula_id.clone())),
            ("clause_id", clause_id),
            ("expr", raw_expr),
            ("substituted", JsonValue::obj_owned(sub)),
            ("value", JsonValue::float(ratio)),
            ("unit", JsonValue::str("无量纲")),
            (
                "symbol_zh",
                JsonValue::str(format!(
                    "作用效应/抗力（{}）",
                    plan.op.clone().unwrap_or_default()
                )),
            ),
            ("output", JsonValue::str("ratio")),
        ]));
    }
    Ok(ratios)
}

fn run_limits(kb: &KB, clause_ids: &[String], env: &BTreeMap<String, f64>) -> Res<Vec<JsonValue>> {
    let mut out = Vec::new();
    let mut ids: Vec<String> = clause_ids.to_vec();
    ids.sort();
    ids.dedup();
    for clause_id in ids {
        let clause = match kb.get("clause", &clause_id) {
            Some(c) if c.as_object().is_some() => c,
            _ => continue,
        };
        let limits = match clause.get("limits") {
            Some(JsonValue::Array(items)) => items.clone(),
            _ => vec![],
        };
        for item in limits {
            if item.as_object().is_none() {
                return Err(engine_err(py_format(
                    "条款 %s 的 limits 项不是对象",
                    &[&clause_id.as_str()],
                )));
            }
            let param_val = item.get("param").cloned().unwrap_or(JsonValue::Null);
            let param = param_val.as_str().map(|s| s.to_string());
            let param_ok = match &param {
                Some(p) => env.contains_key(p.as_str()),
                None => false,
            };
            if !param_ok {
                let desc = item.get("desc").cloned().unwrap_or(JsonValue::str(""));
                return Err(engine_err(py_format(
                    "条款 %s 的限值「%s」需要参数 %s，参数卡与式体都没提供",
                    &[&clause_id.as_str(), &desc, &param_val],
                )));
            }
            let param = param.unwrap();
            let actual = env[&param];
            let bound = if item.contains_key("bound_expr") {
                let where_ = format!("{}:limits.bound_expr", clause_id);
                let be = item.get("bound_expr").cloned().unwrap_or(JsonValue::Null);
                let be_str = match be.as_str() {
                    Some(s) => s.to_string(),
                    None => {
                        return Err(engine_err(py_format(
                            "%s：expr 为空或非字符串，拒绝按默认值计算",
                            &[&where_],
                        )))
                    }
                };
                let (node, _names) = parse_expression(&be_str, &where_)?;
                evaluate(&node, env, &where_)?
            } else if let Some(v) = item.get("bound") {
                match v {
                    JsonValue::Int(_) | JsonValue::BigInt(_) | JsonValue::Float(_) => {
                        v.as_f64().unwrap_or(f64::NAN)
                    }
                    _ => {
                        return Err(engine_err(py_format(
                            "条款 %s 的限值项需要 bound 或 bound_expr",
                            &[&clause_id.as_str()],
                        )))
                    }
                }
            } else {
                return Err(engine_err(py_format(
                    "条款 %s 的限值项需要 bound 或 bound_expr",
                    &[&clause_id.as_str()],
                )));
            };
            let op_val = item.get("op").cloned().unwrap_or(JsonValue::str(""));
            let op = py_str_value(&op_val);
            let ok = satisfies(&op, actual, bound)?;
            let desc = item.get("desc").cloned().unwrap_or(JsonValue::str(""));
            out.push(JsonValue::obj(vec![
                ("param", JsonValue::str(param)),
                ("actual", JsonValue::float(actual)),
                ("bound", JsonValue::float(bound)),
                ("op", op_val),
                ("clause_id", JsonValue::str(clause_id.clone())),
                ("desc", desc),
                ("ok", JsonValue::Bool(ok)),
            ]));
        }
    }
    Ok(out)
}

fn basis_of(kb: &KB, clause_ids: &[String]) -> Vec<JsonValue> {
    let mut out = Vec::new();
    let mut ids: Vec<String> = clause_ids.to_vec();
    ids.sort();
    ids.dedup();
    for clause_id in ids {
        let rec = match kb.get("clause", &clause_id) {
            Some(r) if r.as_object().is_some() => r,
            _ => continue,
        };
        let title = match rec.get("title") {
            Some(v) if v.truthy() => v.clone(),
            _ => rec.get("standard").cloned().unwrap_or(JsonValue::str("")),
        };
        let mandatory = matches!(rec.get("mandatory"), Some(JsonValue::Bool(true)));
        out.push(JsonValue::obj(vec![
            ("clause_id", JsonValue::str(clause_id)),
            ("title", title),
            (
                "kind",
                rec.get("kind").cloned().unwrap_or(JsonValue::str("")),
            ),
            (
                "status",
                rec.get("status").cloned().unwrap_or(JsonValue::str("")),
            ),
            ("mandatory", JsonValue::Bool(mandatory)),
        ]));
    }
    out
}

fn warnings_of(basis: &[JsonValue]) -> Vec<JsonValue> {
    let mut out = Vec::new();
    for item in basis {
        let mandatory = matches!(item.get("mandatory"), Some(JsonValue::Bool(true)));
        let status = item.get("status").and_then(|v| v.as_str()).unwrap_or("");
        if mandatory && status == "verified" {
            let cid = item.get("clause_id").cloned().unwrap_or(JsonValue::str(""));
            let title = item.get("title").cloned().unwrap_or(JsonValue::str(""));
            out.push(JsonValue::obj(vec![
                ("type", JsonValue::str("mandatory_clause")),
                ("clause_id", cid.clone()),
                (
                    "message",
                    JsonValue::str(format!(
                        "本计算路径引用强制性条文，请同步核对 {}（{}）",
                        py_str_value(&cid),
                        py_str_value(&title)
                    )),
                ),
            ]));
        }
    }
    out
}

fn blocked_result(card: &Card, gate: &JsonValue, kb: &KB) -> JsonValue {
    let mut blocked = Vec::new();
    if let Some(JsonValue::Array(items)) = gate.get("unready") {
        for item in items {
            let status = item.get("status").cloned().unwrap_or(JsonValue::Null);
            let reason = JsonValue::str(kind_reason(status.as_str().unwrap_or("")));
            blocked.push(JsonValue::obj(vec![
                (
                    "kind",
                    item.get("kind").cloned().unwrap_or(JsonValue::str("")),
                ),
                ("id", item.get("id").cloned().unwrap_or(JsonValue::str(""))),
                ("status", status),
                ("reason", reason),
            ]));
        }
    }
    let notes = match gate.get("reason") {
        Some(v) => vec![v.clone()],
        None => vec![JsonValue::str("")],
    };
    JsonValue::obj(vec![
        ("case_id", JsonValue::str(card.case_id.clone())),
        ("module", JsonValue::str(card.module.clone())),
        ("conclusion", JsonValue::str("blocked")),
        ("ratio", JsonValue::Null),
        ("steps", JsonValue::arr(vec![])),
        ("basis", JsonValue::arr(vec![])),
        ("limits", JsonValue::arr(vec![])),
        ("warnings", JsonValue::arr(vec![])),
        ("blocked", JsonValue::arr(blocked)),
        ("notes", JsonValue::arr(notes)),
        (
            "meta",
            JsonValue::obj(vec![
                ("engine_version", JsonValue::str(crate::VERSION)),
                ("data_fingerprint", JsonValue::str(kb.fingerprint())),
            ]),
        ),
    ])
}

pub fn run_case(kb: &KB, raw_card: &JsonValue) -> Res<JsonValue> {
    let card = normalize_card(raw_card)?;
    let gate = module_gate(&card.module, kb);
    let gate_status = gate.get("status").and_then(|v| v.as_str()).unwrap_or("");
    if gate_status != "ready" {
        return Ok(blocked_result(&card, &gate, kb));
    }
    let requirements: BTreeMap<String, Vec<String>> = {
        let mut m = BTreeMap::new();
        if let Some(JsonValue::Object(pairs)) = gate.get("requirements") {
            for (k, v) in pairs {
                let mut list: Vec<String> = match v {
                    JsonValue::Array(items) => items
                        .iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                        .collect(),
                    _ => vec![],
                };
                list.sort();
                m.insert(k.clone(), list);
            }
        }
        m
    };
    let formula_ids = requirements.get("formula").cloned().unwrap_or_default();
    let mut formulas = Vec::new();
    for formula_id in &formula_ids {
        match kb.get("formula", formula_id) {
            Some(rec) if rec.as_object().is_some() => formulas.push(rec.clone()),
            _ => {
                return Err(engine_err(py_format(
                    "公式 %s 在门控与执行之间消失了（数据被改？）",
                    &[&formula_id.as_str()],
                )))
            }
        }
    }
    formulas.sort_by(|a, b| {
        let ka = a.get("id").map(py_str_value).unwrap_or_default();
        let kb_ = b.get("id").map(py_str_value).unwrap_or_default();
        ka.cmp(&kb_)
    });

    let mut notes: Vec<String> = Vec::new();
    let mut steps: Vec<JsonValue> = Vec::new();
    let mut env = card.numeric_env();

    let checks = resolve(
        kb,
        &card,
        &requirements,
        formulas,
        &mut env,
        &mut steps,
        &mut notes,
    )?;
    let ratios = evaluate_checks(&checks, &env, &mut steps)?;
    let clause_ids = requirements.get("clause").cloned().unwrap_or_default();
    let limits = run_limits(kb, &clause_ids, &env)?;
    let basis = basis_of(kb, &clause_ids);

    let ratio = ratios.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let limits_ok = limits
        .iter()
        .all(|l| matches!(l.get("ok"), Some(JsonValue::Bool(true))));
    let conclusion = if ratio > 1.0 + RATIO_TOL || !limits_ok {
        "unsatisfied"
    } else if ratio > NEED_ADJUST_FLOOR {
        "need_adjust"
    } else {
        "satisfied"
    };
    let warnings = warnings_of(&basis);
    Ok(JsonValue::obj(vec![
        ("case_id", JsonValue::str(card.case_id.clone())),
        ("module", JsonValue::str(card.module.clone())),
        ("conclusion", JsonValue::str(conclusion)),
        ("ratio", JsonValue::float(ratio)),
        ("steps", JsonValue::arr(steps)),
        ("basis", JsonValue::arr(basis)),
        ("limits", JsonValue::arr(limits)),
        ("warnings", JsonValue::arr(warnings)),
        ("blocked", JsonValue::arr(vec![])),
        (
            "notes",
            JsonValue::arr(notes.into_iter().map(JsonValue::str).collect()),
        ),
        (
            "meta",
            JsonValue::obj(vec![
                ("engine_version", JsonValue::str(crate::VERSION)),
                ("data_fingerprint", JsonValue::str(kb.fingerprint())),
            ]),
        ),
    ]))
}

pub fn result_exit_code(result: &JsonValue) -> i32 {
    if result.get("conclusion").and_then(|v| v.as_str()) == Some("blocked") {
        1
    } else {
        0
    }
}

// ---------------------------------------------------------------------------
// render.rs
// ---------------------------------------------------------------------------

pub fn conclusion_zh(c: &str) -> &'static str {
    match c {
        "satisfied" => "满足",
        "unsatisfied" => "不满足",
        "need_adjust" => "需调整/宜复核（接近限值）",
        "blocked" => "拒算（数据未核对）",
        _ => "",
    }
}

fn fmt_value(value: Option<&JsonValue>) -> String {
    match value {
        Some(JsonValue::Float(f)) => py_round_repr(*f, 6),
        Some(other) => py_str_value(other),
        None => "None".to_string(),
    }
}

pub fn render_result(result: &JsonValue) -> String {
    let mut lines: Vec<String> = Vec::new();
    let rule = "=".repeat(72);
    lines.push(rule.clone());
    lines.push(format!(
        "验算结果  {}  ·  {}",
        py_str_value(result.get("case_id").unwrap_or(&JsonValue::Null)),
        py_str_value(result.get("module").unwrap_or(&JsonValue::Null))
    ));
    lines.push(rule);
    let conclusion = result
        .get("conclusion")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    lines.push(format!(
        "结论：{}（{}）",
        conclusion,
        conclusion_zh(conclusion)
    ));
    let ratio_str = if conclusion == "blocked" {
        "不出数值（blocked）".to_string()
    } else {
        fmt_value(result.get("ratio"))
    };
    lines.push(format!("比值（作用效应/抗力）：{}", ratio_str));
    let empty_obj = JsonValue::obj(vec![]);
    let meta = result.get("meta").unwrap_or(&empty_obj);
    lines.push(format!(
        "数据指纹：{}",
        py_str_value(meta.get("data_fingerprint").unwrap_or(&JsonValue::Null))
    ));
    lines.push(String::new());

    let blocked = result
        .get("blocked")
        .and_then(|v| v.as_array())
        .unwrap_or(&[]);
    if !blocked.is_empty() {
        lines.push("[拒算依据] 引用了未核对的数据，按口径 K2/K15 不产生数值：".to_string());
        for item in blocked {
            lines.push(format!(
                "  - {:<8} {:<28} {}",
                py_str_value(item.get("kind").unwrap_or(&JsonValue::Null)),
                py_str_value(item.get("id").unwrap_or(&JsonValue::Null)),
                py_str_value(item.get("reason").unwrap_or(&JsonValue::Null))
            ));
        }
        lines.push(String::new());
    }

    let steps = result
        .get("steps")
        .and_then(|v| v.as_array())
        .unwrap_or(&[]);
    if !steps.is_empty() {
        lines.push("[计算过程] 逐步可核（式体与数值均来自知识库）：".to_string());
        for step in steps {
            let no = step.get("no").map(py_str_value).unwrap_or_default();
            lines.push(format!(
                "  {}. {}  {}",
                no,
                py_str_value(step.get("formula_id").unwrap_or(&JsonValue::Null)),
                py_str_value(step.get("expr").unwrap_or(&JsonValue::Null))
            ));
            if let Some(sub) = step.get("substituted").and_then(|v| v.as_object()) {
                if !sub.is_empty() {
                    let mut pairs: Vec<&(String, JsonValue)> = sub.iter().collect();
                    pairs.sort_by(|a, b| a.0.cmp(&b.0));
                    let text: Vec<String> = pairs
                        .iter()
                        .map(|(name, v)| format!("{}={}", name, fmt_value(Some(v))))
                        .collect();
                    lines.push(format!("     代入：{}", text.join(", ")));
                }
            }
            let unit = step
                .get("unit")
                .filter(|v| v.truthy())
                .map(|v| format!(" {}", py_str_value(v)))
                .unwrap_or_default();
            let zh = step
                .get("symbol_zh")
                .filter(|v| v.truthy())
                .map(|v| format!("（{}）", py_str_value(v)))
                .unwrap_or_default();
            lines.push(format!(
                "     结果：{}{}{}",
                fmt_value(step.get("value")),
                unit,
                zh
            ));
        }
        lines.push(String::new());
    }

    let limits = result
        .get("limits")
        .and_then(|v| v.as_array())
        .unwrap_or(&[]);
    if !limits.is_empty() {
        lines.push("[构造与限值检查]".to_string());
        for item in limits {
            let ok = matches!(item.get("ok"), Some(JsonValue::Bool(true)));
            lines.push(format!(
                "  {:<22} {} {} = {}  实测 {}  {}",
                py_str_value(item.get("param").unwrap_or(&JsonValue::Null)),
                py_str_value(item.get("op").unwrap_or(&JsonValue::Null)),
                py_str_value(item.get("desc").unwrap_or(&JsonValue::Null)),
                fmt_value(item.get("bound")),
                fmt_value(item.get("actual")),
                if ok { "通过" } else { "不通过" }
            ));
        }
        lines.push(String::new());
    }

    let warnings = result
        .get("warnings")
        .and_then(|v| v.as_array())
        .unwrap_or(&[]);
    if !warnings.is_empty() {
        lines.push("[强制性条文联动提示]".to_string());
        for item in warnings {
            lines.push(format!(
                "  - {}",
                py_str_value(item.get("message").unwrap_or(&JsonValue::Null))
            ));
        }
        lines.push(String::new());
    }

    lines.push("[依据条款]".to_string());
    let basis = result
        .get("basis")
        .and_then(|v| v.as_array())
        .unwrap_or(&[]);
    if !basis.is_empty() {
        for item in basis {
            let mandatory = matches!(item.get("mandatory"), Some(JsonValue::Bool(true)));
            lines.push(format!(
                "  - {}  {}  [{}]{}",
                py_str_value(item.get("clause_id").unwrap_or(&JsonValue::Null)),
                py_str_value(item.get("title").unwrap_or(&JsonValue::Null)),
                py_str_value(item.get("status").unwrap_or(&JsonValue::Null)),
                if mandatory { "（强条）" } else { "" }
            ));
        }
    } else {
        lines.push("  （无：全部依赖未核对，未进入计算）".to_string());
    }
    lines.push(String::new());

    let notes = result
        .get("notes")
        .and_then(|v| v.as_array())
        .unwrap_or(&[]);
    if !notes.is_empty() {
        lines.push("[留痕]".to_string());
        for note in notes {
            lines.push(format!("  · {}", py_str_value(note)));
        }
        lines.push(String::new());
    }

    lines.push("-".repeat(72));
    lines.push(format!("免责声明：{}", crate::DISCLAIMER));
    lines.join("\n")
}
