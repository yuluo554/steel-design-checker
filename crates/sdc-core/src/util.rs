//! Shared helpers: Python-compatible error mapping, formatting, sorted JSON.

use organ_core::json::{format_float_python, write_py_string, JsonValue};
pub use organ_core::json::{py_float_repr, py_repr_str};

pub const EXIT_OK: i32 = 0;
pub const EXIT_DEGRADED: i32 = 1;
pub const EXIT_BAD_INPUT: i32 = 2;

#[derive(Debug, Clone)]
pub struct SdcError {
    pub code: i32,
    pub message: String,
}

impl SdcError {
    pub fn input(message: impl Into<String>) -> Self {
        SdcError {
            code: EXIT_BAD_INPUT,
            message: message.into(),
        }
    }
    pub fn degraded(message: impl Into<String>) -> Self {
        SdcError {
            code: EXIT_DEGRADED,
            message: message.into(),
        }
    }
}

pub type Res<T> = Result<T, SdcError>;

/// Python \`%s\` / \`%r\` / \`%d\` / \`%.Nf\` / \`%.Ng\` formatting for the templates used in sdc.
pub trait PyFmt {
    fn py_str(&self) -> String;
    fn py_repr(&self) -> String;
    fn py_int_str(&self) -> String;
    fn py_f64(&self) -> Option<f64>;
}

fn int_from_f64(v: f64) -> String {
    if !v.is_finite() {
        return format!("{}", v);
    }
    format!("{}", v.trunc() as i64)
}

impl PyFmt for str {
    fn py_str(&self) -> String {
        self.to_string()
    }
    fn py_repr(&self) -> String {
        py_repr_str(self)
    }
    fn py_int_str(&self) -> String {
        self.to_string()
    }
    fn py_f64(&self) -> Option<f64> {
        self.parse::<f64>().ok()
    }
}
impl PyFmt for &str {
    fn py_str(&self) -> String {
        (*self).to_string()
    }
    fn py_repr(&self) -> String {
        py_repr_str(self)
    }
    fn py_int_str(&self) -> String {
        (*self).to_string()
    }
    fn py_f64(&self) -> Option<f64> {
        self.parse::<f64>().ok()
    }
}
impl PyFmt for String {
    fn py_str(&self) -> String {
        self.clone()
    }
    fn py_repr(&self) -> String {
        py_repr_str(self)
    }
    fn py_int_str(&self) -> String {
        self.clone()
    }
    fn py_f64(&self) -> Option<f64> {
        self.parse::<f64>().ok()
    }
}
impl PyFmt for i64 {
    fn py_str(&self) -> String {
        self.to_string()
    }
    fn py_repr(&self) -> String {
        self.to_string()
    }
    fn py_int_str(&self) -> String {
        self.to_string()
    }
    fn py_f64(&self) -> Option<f64> {
        Some(*self as f64)
    }
}
impl PyFmt for usize {
    fn py_str(&self) -> String {
        self.to_string()
    }
    fn py_repr(&self) -> String {
        self.to_string()
    }
    fn py_int_str(&self) -> String {
        self.to_string()
    }
    fn py_f64(&self) -> Option<f64> {
        Some(*self as f64)
    }
}
impl PyFmt for f64 {
    fn py_str(&self) -> String {
        py_float_repr(*self)
    }
    fn py_repr(&self) -> String {
        py_float_repr(*self)
    }
    fn py_int_str(&self) -> String {
        int_from_f64(*self)
    }
    fn py_f64(&self) -> Option<f64> {
        Some(*self)
    }
}
impl PyFmt for bool {
    fn py_str(&self) -> String {
        if *self {
            "True".to_string()
        } else {
            "False".to_string()
        }
    }
    fn py_repr(&self) -> String {
        self.py_str()
    }
    fn py_int_str(&self) -> String {
        if *self {
            "1".to_string()
        } else {
            "0".to_string()
        }
    }
    fn py_f64(&self) -> Option<f64> {
        None
    }
}
impl PyFmt for JsonValue {
    fn py_str(&self) -> String {
        match self {
            JsonValue::Str(s) => s.clone(),
            JsonValue::Null => "None".to_string(),
            JsonValue::Bool(true) => "True".to_string(),
            JsonValue::Bool(false) => "False".to_string(),
            JsonValue::Int(i) => i.to_string(),
            JsonValue::BigInt(s) => s.clone(),
            JsonValue::Float(f) => py_float_repr(*f),
            other => other.py_repr(),
        }
    }
    fn py_repr(&self) -> String {
        JsonValue::py_repr(self)
    }
    fn py_int_str(&self) -> String {
        match self {
            JsonValue::Int(i) => i.to_string(),
            JsonValue::BigInt(s) => s.clone(),
            JsonValue::Float(f) => int_from_f64(*f),
            JsonValue::Bool(b) => {
                if *b {
                    "1".to_string()
                } else {
                    "0".to_string()
                }
            }
            other => other.py_str(),
        }
    }
    fn py_f64(&self) -> Option<f64> {
        self.as_f64()
    }
}
impl PyFmt for &JsonValue {
    fn py_str(&self) -> String {
        (*self).py_str()
    }
    fn py_repr(&self) -> String {
        (*self).py_repr()
    }
    fn py_int_str(&self) -> String {
        (*self).py_int_str()
    }
    fn py_f64(&self) -> Option<f64> {
        (*self).as_f64()
    }
}
impl PyFmt for Vec<String> {
    fn py_str(&self) -> String {
        let refs: Vec<&str> = self.iter().map(|s| s.as_str()).collect();
        py_repr_list_str(&refs)
    }
    fn py_repr(&self) -> String {
        self.py_str()
    }
    fn py_int_str(&self) -> String {
        self.py_str()
    }
    fn py_f64(&self) -> Option<f64> {
        None
    }
}
impl PyFmt for &[&str] {
    fn py_str(&self) -> String {
        py_repr_list_str(self)
    }
    fn py_repr(&self) -> String {
        self.py_str()
    }
    fn py_int_str(&self) -> String {
        self.py_str()
    }
    fn py_f64(&self) -> Option<f64> {
        None
    }
}
impl PyFmt for Vec<&str> {
    fn py_str(&self) -> String {
        let refs: Vec<&str> = self.to_vec();
        py_repr_list_str(&refs)
    }
    fn py_repr(&self) -> String {
        self.py_str()
    }
    fn py_int_str(&self) -> String {
        self.py_str()
    }
    fn py_f64(&self) -> Option<f64> {
        None
    }
}

/// Python \`repr\` of a list of strings: \`['a', 'b']\`.
pub fn py_repr_list_str(items: &[&str]) -> String {
    let parts: Vec<String> = items.iter().map(|s| py_repr_str(s)).collect();
    format!("[{}]", parts.join(", "))
}

/// Python \`repr\` of a tuple of strings.
pub fn py_repr_tuple(items: &[String]) -> String {
    if items.len() == 1 {
        format!("({},)", py_repr_str(&items[0]))
    } else {
        let parts: Vec<String> = items.iter().map(|s| py_repr_str(s)).collect();
        format!("({})", parts.join(", "))
    }
}

/// C \`printf("%.Ng", v)\` for the value ranges used by sdc.
pub fn py_format_g(v: f64, precision: usize) -> String {
    if v.is_nan() {
        return "nan".to_string();
    }
    if v.is_infinite() {
        return if v > 0.0 {
            "inf".to_string()
        } else {
            "-inf".to_string()
        };
    }
    if v == 0.0 {
        return "0".to_string();
    }
    let p = precision.max(1);
    let neg = v < 0.0;
    let a = v.abs();
    let exp = a.log10().floor() as i32;
    let mut out;
    if exp < -4 || exp >= p as i32 {
        let sci = format!("{:.*e}", p - 1, a);
        let (m, e) = sci.split_once('e').unwrap_or((sci.as_str(), "0"));
        let mut mant = m.to_string();
        if mant.contains('.') {
            while mant.ends_with('0') {
                mant.pop();
            }
            if mant.ends_with('.') {
                mant.pop();
            }
        }
        let ev: i32 = e.parse().unwrap_or(0);
        out = format!("{}e{}{:02}", mant, if ev < 0 { "-" } else { "+" }, ev.abs());
    } else {
        let dec = (p as i32 - 1 - exp).max(0) as usize;
        out = format!("{:.*}", dec, a);
        if out.contains('.') {
            while out.ends_with('0') {
                out.pop();
            }
            if out.ends_with('.') {
                out.pop();
            }
        }
    }
    if neg {
        out.insert(0, '-');
    }
    out
}

pub fn py_format(format: &str, args: &[&dyn PyFmt]) -> String {
    let chars: Vec<char> = format.chars().collect();
    let mut out = String::new();
    let mut i = 0usize;
    let mut argi = 0usize;
    while i < chars.len() {
        if chars[i] != '%' {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        if i + 1 < chars.len() && chars[i + 1] == '%' {
            out.push('%');
            i += 2;
            continue;
        }
        i += 1;
        let mut left = false;
        while i < chars.len() && matches!(chars[i], '-' | '+' | ' ' | '#' | '0') {
            if chars[i] == '-' {
                left = true;
            }
            i += 1;
        }
        let mut width = 0usize;
        while i < chars.len() && chars[i].is_ascii_digit() {
            width = width * 10 + (chars[i] as usize - '0' as usize);
            i += 1;
        }
        let mut prec: Option<usize> = None;
        if i < chars.len() && chars[i] == '.' {
            i += 1;
            let mut p = 0usize;
            while i < chars.len() && chars[i].is_ascii_digit() {
                p = p * 10 + (chars[i] as usize - '0' as usize);
                i += 1;
            }
            prec = Some(p);
        }
        let conv = if i < chars.len() {
            let c = chars[i];
            i += 1;
            c
        } else {
            's'
        };
        let value = match args.get(argi) {
            Some(v) => {
                argi += 1;
                *v
            }
            None => {
                out.push('%');
                out.push(conv);
                continue;
            }
        };
        let mut text = match conv {
            'r' => value.py_repr(),
            's' => value.py_str(),
            'd' | 'i' => value.py_int_str(),
            'f' => {
                let v = value.py_f64().unwrap_or(f64::NAN);
                organ_core::num::py_format_fixed(v, prec.unwrap_or(6))
            }
            'g' => {
                let v = value.py_f64().unwrap_or(f64::NAN);
                py_format_g(v, prec.unwrap_or(6))
            }
            _ => value.py_str(),
        };
        if matches!(conv, 's' | 'r') {
            if let Some(p) = prec {
                text = text.chars().take(p).collect();
            }
        }
        let len = text.chars().count();
        if width > len {
            let pad = " ".repeat(width - len);
            if left {
                text.push_str(&pad);
            } else {
                text = format!("{}{}", pad, text);
            }
        }
        out.push_str(&text);
    }
    out
}

/// Sorted-key writers that borrow the value tree (no deep clone).
/// Byte-identical to the earlier clone-then-sort implementation.
fn sorted_pairs(pairs: &[(String, JsonValue)]) -> Vec<&(String, JsonValue)> {
    let mut refs: Vec<&(String, JsonValue)> = pairs.iter().collect();
    refs.sort_by(|a, b| a.0.cmp(&b.0));
    refs
}

fn write_indent(out: &mut String, n: usize) {
    for _ in 0..n {
        out.push(' ');
    }
}

pub fn write_sorted_pretty(out: &mut String, value: &JsonValue, level: usize) {
    match value {
        JsonValue::Null => out.push_str("null"),
        JsonValue::Bool(true) => out.push_str("true"),
        JsonValue::Bool(false) => out.push_str("false"),
        JsonValue::Int(i) => out.push_str(&i.to_string()),
        JsonValue::BigInt(s) => out.push_str(s),
        JsonValue::Float(f) => out.push_str(&format_float_python(*f)),
        JsonValue::Str(s) => write_py_string(out, s),
        JsonValue::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push_str("[\n");
            let child = level + 1;
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                write_indent(out, child * 2);
                write_sorted_pretty(out, item, child);
            }
            out.push('\n');
            write_indent(out, level * 2);
            out.push(']');
        }
        JsonValue::Object(pairs) => {
            if pairs.is_empty() {
                out.push_str("{}");
                return;
            }
            let refs = sorted_pairs(pairs);
            out.push_str("{\n");
            let child = level + 1;
            for (i, (k, v)) in refs.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                write_indent(out, child * 2);
                write_py_string(out, k);
                out.push_str(": ");
                write_sorted_pretty(out, v, child);
            }
            out.push('\n');
            write_indent(out, level * 2);
            out.push('}');
        }
    }
}

pub fn write_sorted_compact(out: &mut String, value: &JsonValue) {
    match value {
        JsonValue::Null => out.push_str("null"),
        JsonValue::Bool(true) => out.push_str("true"),
        JsonValue::Bool(false) => out.push_str("false"),
        JsonValue::Int(i) => out.push_str(&i.to_string()),
        JsonValue::BigInt(s) => out.push_str(s),
        JsonValue::Float(f) => out.push_str(&format_float_python(*f)),
        JsonValue::Str(s) => write_py_string(out, s),
        JsonValue::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_sorted_compact(out, item);
            }
            out.push(']');
        }
        JsonValue::Object(pairs) => {
            out.push('{');
            for (i, (k, v)) in sorted_pairs(pairs).iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_py_string(out, k);
                out.push(':');
                write_sorted_compact(out, v);
            }
            out.push('}');
        }
    }
}

fn write_sorted_oneline(out: &mut String, value: &JsonValue) {
    match value {
        JsonValue::Null => out.push_str("null"),
        JsonValue::Bool(true) => out.push_str("true"),
        JsonValue::Bool(false) => out.push_str("false"),
        JsonValue::Int(i) => out.push_str(&i.to_string()),
        JsonValue::BigInt(s) => out.push_str(s),
        JsonValue::Float(f) => out.push_str(&format_float_python(*f)),
        JsonValue::Str(s) => write_py_string(out, s),
        JsonValue::Array(items) => {
            out.push('[');
            for (i, it) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write_sorted_oneline(out, it);
            }
            out.push(']');
        }
        JsonValue::Object(pairs) => {
            out.push('{');
            for (i, (k, val)) in sorted_pairs(pairs).iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write_py_string(out, k);
                out.push_str(": ");
                write_sorted_oneline(out, val);
            }
            out.push('}');
        }
    }
}

/// Recursively sort object keys (like Python json.dumps sort_keys=True).
pub fn sorted_json(value: &JsonValue) -> JsonValue {
    match value {
        JsonValue::Object(pairs) => {
            let mut sorted: Vec<(String, JsonValue)> = pairs
                .iter()
                .map(|(k, v)| (k.clone(), sorted_json(v)))
                .collect();
            sorted.sort_by(|a, b| a.0.cmp(&b.0));
            JsonValue::Object(sorted)
        }
        JsonValue::Array(items) => JsonValue::Array(items.iter().map(sorted_json).collect()),
        other => other.clone(),
    }
}

pub fn dumps_sorted(value: &JsonValue) -> String {
    let mut out = String::new();
    write_sorted_pretty(&mut out, value, 0);
    out
}

pub fn dumps_sorted_line(value: &JsonValue) -> String {
    let mut s = dumps_sorted(value);
    s.push('\n');
    s
}

pub fn dumps_sorted_compact(value: &JsonValue) -> String {
    let mut out = String::new();
    write_sorted_compact(&mut out, value);
    out
}

/// Python json.dumps(v, sort_keys=True, ensure_ascii=False) one line with ", " / ": ".
pub fn to_python_oneline(value: &JsonValue) -> String {
    let mut out = String::new();
    write_sorted_oneline(&mut out, value);
    out
}

pub fn dumps_sorted_oneline(value: &JsonValue) -> String {
    to_python_oneline(value)
}

/// Python \`str.strip()\` on Unicode whitespace (incl. the extra ASCII separators).
pub fn py_strip(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || ('\x1c'..='\x1f').contains(&c))
}

/// Python \`str.splitlines()\`.
pub fn py_splitlines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c == '\r' {
            lines.push(std::mem::take(&mut cur));
            if i + 1 < chars.len() && chars[i + 1] == '\n' {
                i += 1;
            }
        } else if matches!(
            c,
            '\n' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}'
        ) {
            lines.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
        i += 1;
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

/// Python \`str.split()\` then \`" ".join(...)\`.
pub fn py_collapse_ws(text: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    let bytes = text.as_bytes();
    let mut start: Option<usize> = None;
    for (idx, ch) in text.char_indices() {
        let ws = ch.is_whitespace() || ('\x1c'..='\x1f').contains(&ch);
        if ws {
            if let Some(s) = start.take() {
                parts.push(&text[s..idx]);
            }
        } else if start.is_none() {
            start = Some(idx);
        }
    }
    if let Some(s) = start {
        parts.push(&text[s..bytes.len()]);
    }
    parts.join(" ")
}

/// Python \`str(value)\` for JSON values.
pub fn py_repr_value(v: &JsonValue) -> String {
    v.py_repr()
}

pub fn py_str_value(v: &JsonValue) -> String {
    organ_core::json::py_str(v)
}

/// Python \`==\` between JSON values (numeric int/float cross-equality).
pub fn py_eq(a: &JsonValue, b: &JsonValue) -> bool {
    match (a, b) {
        (JsonValue::Int(_), JsonValue::Int(_)) | (JsonValue::BigInt(_), JsonValue::BigInt(_)) => {
            a == b
        }
        (
            JsonValue::Int(_) | JsonValue::BigInt(_) | JsonValue::Float(_),
            JsonValue::Int(_) | JsonValue::BigInt(_) | JsonValue::Float(_),
        ) => match (a.as_f64(), b.as_f64()) {
            (Some(x), Some(y)) => x == y,
            _ => false,
        },
        (JsonValue::Array(x), JsonValue::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| py_eq(p, q))
        }
        (JsonValue::Object(x), JsonValue::Object(y)) => {
            if x.len() != y.len() {
                return false;
            }
            x.iter().all(|(k, v)| {
                y.iter()
                    .find(|(k2, _)| k2 == k)
                    .map(|(_, v2)| py_eq(v, v2))
                    .unwrap_or(false)
            })
        }
        _ => a == b,
    }
}

/// Python \`round(v, 6)\` followed by \`repr\` (what engine.render._fmt does).
pub fn py_round_repr(v: f64, digits: usize) -> String {
    let rounded = organ_core::num::py_round(v, digits);
    py_float_repr(rounded)
}

/// Python \`type(value).__name__\`.
pub fn py_type_name(v: &JsonValue) -> &'static str {
    v.type_name()
}

/// Python repr of a Python list of JSON values (for \`list(FAMILIES)\` style messages).
pub fn py_repr_list_values(items: &[JsonValue]) -> String {
    let parts: Vec<String> = items.iter().map(|v| v.py_repr()).collect();
    format!("[{}]", parts.join(", "))
}

/// Python list() of a string-slice constant.
pub fn py_repr_list_strs(items: &[&str]) -> String {
    py_repr_list_str(items)
}

/// Python \`str.format\`-free helper: replace \`{name}\` placeholders with values.
pub fn format_placeholders(
    template: &str,
    values: &std::collections::BTreeMap<String, String>,
) -> String {
    let mut out = String::with_capacity(template.len());
    let chars: Vec<char> = template.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '{' {
            if let Some(end) = chars[i + 1..].iter().position(|c| *c == '}') {
                let name: String = chars[i + 1..i + 1 + end].iter().collect();
                if let Some(v) = values.get(&name) {
                    out.push_str(v);
                    i = i + 1 + end + 1;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}
