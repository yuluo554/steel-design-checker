//! Parsing layer: document (docx/txt/md) -> paragraphs -> slot evidence -> IR.
//! Mirrors sdc.parse.* (textio, slots, ir) and sdc.synth.docx (zip writer/reader).

use crate::engine::{
    module_slots, BOLT_GRADES, QUALITY_CLASSES, STEEL_GRADES, SURFACE_TREATMENTS, WELD_QUALITY,
};
use crate::kb::MODULES;
use crate::util::*;
use fancy_regex::Regex;
use flate2::read::DeflateDecoder;
use organ_core::json::JsonValue;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

// ---------------------------------------------------------------------------
// synth/docx.rs: minimal deterministic docx writer (ZIP_STORED, fixed dates)
// ---------------------------------------------------------------------------

pub const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
pub const META_PLACEHOLDER: &str = "SYNTH_PLACEHOLDER";
pub const EPOCH_STAMP: &str = "1970-01-01T00:00:00Z";
pub const APP_NAME: &str = "sdc-synth";
const DC_NS: &str = "http://purl.org/dc/elements/1.1/";
const CP_NS: &str = "http://schemas.openxmlformats.org/package/2006/metadata/core-properties";

const CONTENT_TYPES: &str = concat!(
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
    r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
    r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
    r#"<Default Extension="xml" ContentType="application/xml"/>"#,
    r#"<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>"#,
    r#"<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>"#,
    r#"<Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>"#,
    r#"<Override PartName="/docProps/app.xml" ContentType="application/vnd.openxmlformats-officedocument.extended-properties+xml"/>"#,
    r#"</Types>"#
);

const ROOT_RELS: &str = concat!(
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
    r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
    r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>"#,
    r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/>"#,
    r#"<Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties" Target="docProps/app.xml"/>"#,
    r#"</Relationships>"#
);

const DOC_RELS: &str = concat!(
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
    r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
    r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#,
    r#"</Relationships>"#
);

fn styles_xml() -> String {
    format!(
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<w:styles xmlns:w="{}"><w:docDefaults><w:rPrDefault><w:rPr>"#,
            r#"<w:rFonts w:ascii="SimSun" w:eastAsia="SimSun" w:hAnsi="SimSun"/>"#,
            r#"<w:sz w:val="21"/></w:rPr></w:rPrDefault></w:docDefaults>"#,
            r#"<w:style w:type="paragraph" w:styleId="Normal" w:default="1">"#,
            r#"<w:name w:val="Normal"/></w:style></w:styles>"#
        ),
        W_NS
    )
}

fn core_xml(creator: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><cp:coreProperties xmlns:cp="{}" xmlns:dc="{}" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><dc:creator>{}</dc:creator><cp:lastModifiedBy>{}</cp:lastModifiedBy><dcterms:created xsi:type="dcterms:W3CDTF">{}</dcterms:created><dcterms:modified xsi:type="dcterms:W3CDTF">{}</dcterms:modified></cp:coreProperties>"#,
        CP_NS, DC_NS, creator, creator, EPOCH_STAMP, EPOCH_STAMP
    )
}

fn app_xml(application: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"><Application>{}</Application></Properties>"#,
        application
    )
}

fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn paragraph_xml(text: &str) -> String {
    if text.is_empty() {
        return "<w:p/>".to_string();
    }
    format!(
        r#"<w:p><w:r><w:t xml:space="preserve">{}</w:t></w:r></w:p>"#,
        escape_xml(text)
    )
}

pub fn document_xml(paragraphs: &[String]) -> String {
    let mut body = String::new();
    for line in paragraphs {
        body.push_str(&paragraph_xml(line));
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="{}"><w:body>{}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr></w:body></w:document>"#,
        W_NS, body
    )
}

pub fn docx_part_names() -> Vec<&'static str> {
    vec![
        "[Content_Types].xml",
        "_rels/.rels",
        "word/_rels/document.xml.rels",
        "word/styles.xml",
        "word/document.xml",
        "docProps/core.xml",
        "docProps/app.xml",
    ]
}

fn docx_entries(
    paragraphs: &[String],
    application: &str,
    creator: &str,
) -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("[Content_Types].xml", CONTENT_TYPES.as_bytes().to_vec()),
        ("_rels/.rels", ROOT_RELS.as_bytes().to_vec()),
        ("word/_rels/document.xml.rels", DOC_RELS.as_bytes().to_vec()),
        ("word/styles.xml", styles_xml().into_bytes()),
        ("word/document.xml", document_xml(paragraphs).into_bytes()),
        ("docProps/core.xml", core_xml(creator).into_bytes()),
        ("docProps/app.xml", app_xml(application).into_bytes()),
    ]
}

fn crc32(payload: &[u8]) -> u32 {
    let mut crc = flate2::Crc::new();
    crc.update(payload);
    crc.sum()
}

fn push_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn push_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// Reproduces Python zipfile.ZipFile("w", ZIP_STORED).writestr(ZipInfo(...)) byte for byte.
pub fn zip_stored(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    let mut count: u16 = 0;
    for (name, payload) in entries {
        let name_bytes = name.as_bytes();
        let crc = crc32(payload);
        let size = payload.len() as u32;
        let offset = out.len() as u32;
        out.extend_from_slice(b"PK\x03\x04");
        push_u16(&mut out, 20);
        push_u16(&mut out, 0);
        push_u16(&mut out, 0);
        push_u16(&mut out, 0);
        push_u16(&mut out, 0x0021);
        push_u32(&mut out, crc);
        push_u32(&mut out, size);
        push_u32(&mut out, size);
        push_u16(&mut out, name_bytes.len() as u16);
        push_u16(&mut out, 0);
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(payload);

        central.extend_from_slice(b"PK\x01\x02");
        push_u16(&mut central, 20);
        push_u16(&mut central, 20);
        push_u16(&mut central, 0);
        push_u16(&mut central, 0);
        push_u16(&mut central, 0);
        push_u16(&mut central, 0x0021);
        push_u32(&mut central, crc);
        push_u32(&mut central, size);
        push_u32(&mut central, size);
        push_u16(&mut central, name_bytes.len() as u16);
        push_u16(&mut central, 0);
        push_u16(&mut central, 0);
        push_u16(&mut central, 0);
        push_u16(&mut central, 0);
        push_u32(&mut central, 0x0180_0000);
        push_u32(&mut central, offset);
        central.extend_from_slice(name_bytes);
        count += 1;
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(b"PK\x05\x06");
    push_u16(&mut out, 0);
    push_u16(&mut out, 0);
    push_u16(&mut out, count);
    push_u16(&mut out, count);
    push_u32(&mut out, cd_size);
    push_u32(&mut out, cd_offset);
    push_u16(&mut out, 0);
    out
}

pub fn build_docx(paragraphs: &[String], application: &str, creator: &str) -> Vec<u8> {
    let entries = docx_entries(paragraphs, application, creator);
    zip_stored(&entries)
}

pub fn build_docx_default(paragraphs: &[String]) -> Vec<u8> {
    build_docx(paragraphs, APP_NAME, META_PLACEHOLDER)
}

// ---------------------------------------------------------------------------
// Minimal ZIP reader for docx (stored + deflate)
// ---------------------------------------------------------------------------

pub fn zip_read_parts(payload: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let n = payload.len();
    if n < 22 {
        return Err("File is not a zip file".to_string());
    }
    let search_start = n.saturating_sub(65557);
    let mut eocd: Option<usize> = None;
    let mut i = n.saturating_sub(22);
    loop {
        if payload[i..i + 4] == *b"PK\x05\x06" {
            let comment_len = u16::from_le_bytes([payload[i + 20], payload[i + 21]]) as usize;
            if i + 22 + comment_len == n {
                eocd = Some(i);
                break;
            }
        }
        if i == search_start {
            break;
        }
        i -= 1;
    }
    let eocd = match eocd {
        Some(v) => v,
        None => return Err("File is not a zip file".to_string()),
    };
    let mut count = u16::from_le_bytes([payload[eocd + 10], payload[eocd + 11]]) as usize;
    let mut cd_offset = u32::from_le_bytes([
        payload[eocd + 16],
        payload[eocd + 17],
        payload[eocd + 18],
        payload[eocd + 19],
    ]) as usize;
    let mut cd_size = u32::from_le_bytes([
        payload[eocd + 12],
        payload[eocd + 13],
        payload[eocd + 14],
        payload[eocd + 15],
    ]) as usize;
    // zip64 sentinel handling
    if cd_offset == 0xFFFF_FFFF || count == 0xFFFF || cd_size == 0xFFFF_FFFF {
        // find zip64 EOCD locator right before eocd
        if eocd >= 20 && payload[eocd - 20..eocd - 16] == *b"PK\x06\x07" {
            let loc = u64::from_le_bytes([
                payload[eocd - 12],
                payload[eocd - 11],
                payload[eocd - 10],
                payload[eocd - 9],
                payload[eocd - 8],
                payload[eocd - 7],
                payload[eocd - 6],
                payload[eocd - 5],
            ]) as usize;
            if loc + 56 <= n && payload[loc..loc + 4] == *b"PK\x06\x06" {
                count = u64::from_le_bytes([
                    payload[loc + 32],
                    payload[loc + 33],
                    payload[loc + 34],
                    payload[loc + 35],
                    payload[loc + 36],
                    payload[loc + 37],
                    payload[loc + 38],
                    payload[loc + 39],
                ]) as usize;
                cd_size = u64::from_le_bytes([
                    payload[loc + 40],
                    payload[loc + 41],
                    payload[loc + 42],
                    payload[loc + 43],
                    payload[loc + 44],
                    payload[loc + 45],
                    payload[loc + 46],
                    payload[loc + 47],
                ]) as usize;
                cd_offset = u64::from_le_bytes([
                    payload[loc + 48],
                    payload[loc + 49],
                    payload[loc + 50],
                    payload[loc + 51],
                    payload[loc + 52],
                    payload[loc + 53],
                    payload[loc + 54],
                    payload[loc + 55],
                ]) as usize;
            }
        }
    }
    let _ = cd_size;
    let mut parts: Vec<(String, Vec<u8>)> = Vec::new();
    let mut pos = cd_offset;
    for _ in 0..count {
        if pos + 46 > n || payload[pos..pos + 4] != *b"PK\x01\x02" {
            return Err("Bad magic number for central directory".to_string());
        }
        let method = u16::from_le_bytes([payload[pos + 10], payload[pos + 11]]);
        let mut csize = u32::from_le_bytes([
            payload[pos + 20],
            payload[pos + 21],
            payload[pos + 22],
            payload[pos + 23],
        ]) as usize;
        let mut usize_ = u32::from_le_bytes([
            payload[pos + 24],
            payload[pos + 25],
            payload[pos + 26],
            payload[pos + 27],
        ]) as usize;
        let name_len = u16::from_le_bytes([payload[pos + 28], payload[pos + 29]]) as usize;
        let extra_len = u16::from_le_bytes([payload[pos + 30], payload[pos + 31]]) as usize;
        let comment_len = u16::from_le_bytes([payload[pos + 32], payload[pos + 33]]) as usize;
        let mut local = u32::from_le_bytes([
            payload[pos + 42],
            payload[pos + 43],
            payload[pos + 44],
            payload[pos + 45],
        ]) as usize;
        let name = String::from_utf8_lossy(&payload[pos + 46..pos + 46 + name_len]).into_owned();
        let extra = &payload[pos + 46 + name_len..pos + 46 + name_len + extra_len];
        if csize == 0xFFFF_FFFF || usize_ == 0xFFFF_FFFF || local == 0xFFFF_FFFF {
            let mut k = 0usize;
            while k + 4 <= extra.len() {
                let id = u16::from_le_bytes([extra[k], extra[k + 1]]);
                let sz = u16::from_le_bytes([extra[k + 2], extra[k + 3]]) as usize;
                if id == 0x0001 {
                    let mut off = k + 4;
                    if usize_ == 0xFFFF_FFFF && off + 8 <= extra.len() {
                        usize_ = u64::from_le_bytes([
                            extra[off],
                            extra[off + 1],
                            extra[off + 2],
                            extra[off + 3],
                            extra[off + 4],
                            extra[off + 5],
                            extra[off + 6],
                            extra[off + 7],
                        ]) as usize;
                        off += 8;
                    }
                    if csize == 0xFFFF_FFFF && off + 8 <= extra.len() {
                        csize = u64::from_le_bytes([
                            extra[off],
                            extra[off + 1],
                            extra[off + 2],
                            extra[off + 3],
                            extra[off + 4],
                            extra[off + 5],
                            extra[off + 6],
                            extra[off + 7],
                        ]) as usize;
                        off += 8;
                    }
                    if local == 0xFFFF_FFFF && off + 8 <= extra.len() {
                        local = u64::from_le_bytes([
                            extra[off],
                            extra[off + 1],
                            extra[off + 2],
                            extra[off + 3],
                            extra[off + 4],
                            extra[off + 5],
                            extra[off + 6],
                            extra[off + 7],
                        ]) as usize;
                    }
                    break;
                }
                k += 4 + sz;
            }
        }
        pos += 46 + name_len + extra_len + comment_len;

        if local + 30 > n || payload[local..local + 4] != *b"PK\x03\x04" {
            return Err("Bad magic number for file header".to_string());
        }
        let fname_len = u16::from_le_bytes([payload[local + 26], payload[local + 27]]) as usize;
        let fextra_len = u16::from_le_bytes([payload[local + 28], payload[local + 29]]) as usize;
        let data_start = local + 30 + fname_len + fextra_len;
        if data_start + csize > n {
            return Err("Truncated file".to_string());
        }
        let raw = &payload[data_start..data_start + csize];
        let data = match method {
            0 => raw.to_vec(),
            8 => {
                let mut decoder = DeflateDecoder::new(raw);
                let mut out = Vec::with_capacity(usize_);
                decoder.read_to_end(&mut out).map_err(|e| e.to_string())?;
                out
            }
            other => return Err(format!("Unsupported compression method {}", other)),
        };
        parts.push((name, data));
    }
    Ok(parts)
}

// ---------------------------------------------------------------------------
// Minimal XML DOM (namespace-aware, mirrors ElementTree subset used here)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct XmlNode {
    pub tag: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<XmlNode>,
    pub text: String,
}

impl XmlNode {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
    pub fn find_child(&self, tag: &str) -> Option<&XmlNode> {
        self.children.iter().find(|c| c.tag == tag)
    }
    pub fn iter_all(&self) -> Vec<&XmlNode> {
        let mut out = Vec::new();
        fn walk<'a>(node: &'a XmlNode, out: &mut Vec<&'a XmlNode>) {
            out.push(node);
            for c in &node.children {
                walk(c, out);
            }
        }
        walk(self, &mut out);
        out
    }
}

struct XmlParser<'a> {
    s: &'a str,
    b: &'a [u8],
    pos: usize,
}

fn decode_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '&' {
            if let Some(semi) = chars[i..].iter().position(|c| *c == ';') {
                if semi <= 10 {
                    let ent: String = chars[i + 1..i + semi].iter().collect();
                    let replaced = match ent.as_str() {
                        "amp" => Some('&'),
                        "lt" => Some('<'),
                        "gt" => Some('>'),
                        "quot" => Some('"'),
                        "apos" => Some('\''),
                        _ => {
                            if let Some(hex) =
                                ent.strip_prefix("#x").or_else(|| ent.strip_prefix("#X"))
                            {
                                u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
                            } else if let Some(dec) = ent.strip_prefix('#') {
                                dec.parse::<u32>().ok().and_then(char::from_u32)
                            } else {
                                None
                            }
                        }
                    };
                    if let Some(c) = replaced {
                        out.push(c);
                        i += semi + 1;
                        continue;
                    }
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

impl<'a> XmlParser<'a> {
    fn err(&self, msg: &str) -> String {
        // ElementTree: "msg: line L, column C"
        let before = &self.s[..self.pos.min(self.s.len())];
        let line = before.matches('\n').count() + 1;
        let line_start = before.rfind('\n').map(|p| p + 1).unwrap_or(0);
        let col = before[line_start..].chars().count();
        format!("{}: line {}, column {}", msg, line, col)
    }
    fn parse_document(&mut self) -> Result<XmlNode, String> {
        // skip prolog: whitespace, <?...?>, <!--...-->, <!DOCTYPE ...>
        loop {
            self.skip_ws_text();
            if self.s[self.pos..].starts_with("<?") {
                match self.s[self.pos..].find("?>") {
                    Some(end) => self.pos += end + 2,
                    None => return Err(self.err("unclosed token")),
                }
            } else if self.s[self.pos..].starts_with("<!--") {
                match self.s[self.pos..].find("-->") {
                    Some(end) => self.pos += end + 3,
                    None => return Err(self.err("unclosed token")),
                }
            } else if self.s[self.pos..].starts_with("<!") {
                match self.s[self.pos..].find('>') {
                    Some(end) => self.pos += end + 1,
                    None => return Err(self.err("unclosed token")),
                }
            } else {
                break;
            }
        }
        let mut ns_stack: Vec<Vec<(String, String)>> = vec![Vec::new()];
        let node = self.parse_element(&mut ns_stack)?;
        Ok(node)
    }
    fn skip_ws_text(&mut self) {
        while self.pos < self.b.len() && self.b[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }
    fn parse_name(&mut self) -> String {
        let start = self.pos;
        while self.pos < self.b.len() {
            let c = self.b[self.pos];
            if c.is_ascii_whitespace() || matches!(c, b'>' | b'/' | b'=' | b'<') {
                break;
            }
            self.pos += 1;
        }
        self.s[start..self.pos].to_string()
    }
    fn parse_element(
        &mut self,
        ns_stack: &mut Vec<Vec<(String, String)>>,
    ) -> Result<XmlNode, String> {
        if !self.s[self.pos..].starts_with('<') {
            return Err(self.err("not well-formed (invalid token)"));
        }
        self.pos += 1;
        let raw_name = self.parse_name();
        let mut attrs: Vec<(String, String)> = Vec::new();
        let mut scope: Vec<(String, String)> = Vec::new();
        loop {
            while self.pos < self.b.len() && self.b[self.pos].is_ascii_whitespace() {
                self.pos += 1;
            }
            if self.pos >= self.b.len() {
                return Err(self.err("unclosed token"));
            }
            let c = self.b[self.pos];
            if c == b'/' {
                self.pos += 1;
                if self.pos >= self.b.len() || self.b[self.pos] != b'>' {
                    return Err(self.err("not well-formed (invalid token)"));
                }
                self.pos += 1;
                break;
            }
            if c == b'>' {
                self.pos += 1;
                break;
            }
            let attr_name = self.parse_name();
            while self.pos < self.b.len() && self.b[self.pos].is_ascii_whitespace() {
                self.pos += 1;
            }
            if self.pos >= self.b.len() || self.b[self.pos] != b'=' {
                return Err(self.err("not well-formed (invalid token)"));
            }
            self.pos += 1;
            while self.pos < self.b.len() && self.b[self.pos].is_ascii_whitespace() {
                self.pos += 1;
            }
            if self.pos >= self.b.len() {
                return Err(self.err("not well-formed (invalid token)"));
            }
            let quote = self.b[self.pos];
            if quote != b'"' && quote != b'\'' {
                return Err(self.err("not well-formed (invalid token)"));
            }
            self.pos += 1;
            let vstart = self.pos;
            while self.pos < self.b.len() && self.b[self.pos] != quote {
                self.pos += 1;
            }
            if self.pos >= self.b.len() {
                return Err(self.err("unclosed token"));
            }
            let value = decode_entities(&self.s[vstart..self.pos]);
            self.pos += 1;
            if attr_name == "xmlns" {
                scope.push((String::new(), value));
            } else if let Some(prefix) = attr_name.strip_prefix("xmlns:") {
                scope.push((prefix.to_string(), value));
            } else {
                attrs.push((attr_name, value));
            }
        }
        ns_stack.push(scope);
        let tag = self.expand(&raw_name, ns_stack);
        let mut children: Vec<XmlNode> = Vec::new();
        let mut text = String::new();
        let self_closed = self.s[..self.pos].ends_with("/>");
        if !self_closed {
            loop {
                if self.pos >= self.b.len() {
                    return Err(self.err("no element found"));
                }
                if self.b[self.pos] == b'<' {
                    if self.s[self.pos..].starts_with("</") {
                        self.pos += 2;
                        let close_name = self.parse_name();
                        while self.pos < self.b.len() && self.b[self.pos].is_ascii_whitespace() {
                            self.pos += 1;
                        }
                        if self.pos >= self.b.len() || self.b[self.pos] != b'>' {
                            return Err(self.err("not well-formed (invalid token)"));
                        }
                        self.pos += 1;
                        if close_name != raw_name {
                            return Err(self.err("mismatched tag"));
                        }
                        break;
                    }
                    if self.s[self.pos..].starts_with("<!--") {
                        match self.s[self.pos..].find("-->") {
                            Some(end) => {
                                self.pos += end + 3;
                                continue;
                            }
                            None => return Err(self.err("unclosed token")),
                        }
                    }
                    if self.s[self.pos..].starts_with("<![CDATA[") {
                        match self.s[self.pos..].find("]]>") {
                            Some(end) => {
                                text.push_str(&self.s[self.pos + 9..self.pos + end]);
                                self.pos += end + 3;
                                continue;
                            }
                            None => return Err(self.err("unclosed token")),
                        }
                    }
                    if self.s[self.pos..].starts_with("<?") {
                        match self.s[self.pos..].find("?>") {
                            Some(end) => {
                                self.pos += end + 2;
                                continue;
                            }
                            None => return Err(self.err("unclosed token")),
                        }
                    }
                    let child = self.parse_element(ns_stack)?;
                    children.push(child);
                } else {
                    let start = self.pos;
                    while self.pos < self.b.len() && self.b[self.pos] != b'<' {
                        self.pos += 1;
                    }
                    let chunk = decode_entities(&self.s[start..self.pos]);
                    text.push_str(&chunk);
                }
            }
        }
        ns_stack.pop();
        // ElementTree keeps .text as text before first child; for our use, fold
        // leading text into text and merge tail text of children into text too
        // when there are no element children that need separation; we keep text
        // as concatenation of all direct text (w:t never has children).
        let mut attrs_out = Vec::new();
        for (k, v) in attrs {
            attrs_out.push((self.expand_attr(&k, ns_stack), v));
        }
        Ok(XmlNode {
            tag,
            attrs: attrs_out,
            children,
            text,
        })
    }
    fn expand_attr(&self, name: &str, ns_stack: &[Vec<(String, String)>]) -> String {
        if let Some((prefix, local)) = name.split_once(':') {
            for scope in ns_stack.iter().rev() {
                for (p, uri) in scope {
                    if p == prefix {
                        return format!("{{{}}}{}", uri, local);
                    }
                }
            }
            format!("{{{}}}{}", prefix, local)
        } else {
            name.to_string()
        }
    }
    fn expand(&self, name: &str, ns_stack: &[Vec<(String, String)>]) -> String {
        if let Some((prefix, local)) = name.split_once(':') {
            for scope in ns_stack.iter().rev() {
                for (p, uri) in scope {
                    if p == prefix {
                        return format!("{{{}}}{}", uri, local);
                    }
                }
            }
            format!("{{{}}}{}", prefix, local)
        } else {
            for scope in ns_stack.iter().rev() {
                for (p, uri) in scope {
                    if p.is_empty() {
                        return format!("{{{}}}{}", uri, name);
                    }
                }
            }
            name.to_string()
        }
    }
}

pub fn parse_xml(text: &str) -> Result<XmlNode, String> {
    let trimmed = text.trim_start_matches('\u{feff}');
    let mut p = XmlParser {
        s: trimmed,
        b: trimmed.as_bytes(),
        pos: 0,
    };
    p.parse_document()
}

fn w_tag(name: &str) -> String {
    format!("{{{}}}{}", W_NS, name)
}

// ---------------------------------------------------------------------------
// parse/textio.rs
// ---------------------------------------------------------------------------

const MAX_TEXT_BYTES: usize = 32 * 1024 * 1024;

fn paragraph_text(node: &XmlNode) -> String {
    let mut parts = String::new();
    let t_tag = w_tag("t");
    let tab_tag = w_tag("tab");
    let br_tag = w_tag("br");
    for n in node.iter_all() {
        if n.tag == t_tag {
            if !n.text.is_empty() {
                parts.push_str(&n.text);
            }
        } else if n.tag == tab_tag || n.tag == br_tag {
            parts.push(' ');
        }
    }
    py_strip(&parts).to_string()
}

pub fn docx_paragraphs(payload: &[u8]) -> Result<Vec<String>, SdcError> {
    let parts = match zip_read_parts(payload) {
        Ok(p) => p,
        Err(e) => {
            return Err(SdcError::input(format!(
                "docx 不是合法 zip（文件损坏或不是 docx）：{}",
                e
            )))
        }
    };
    let mut total: u64 = 0;
    for (_, data) in &parts {
        total += data.len() as u64;
    }
    let doc_part = parts.iter().find(|(name, _)| name == "word/document.xml");
    let xml_bytes = match doc_part {
        Some((_, data)) => data.clone(),
        None => {
            return Err(SdcError::input(
                "docx 缺少 word/document.xml（不是有效的 WordprocessingML 文档）".to_string(),
            ))
        }
    };
    if total > MAX_TEXT_BYTES as u64 {
        return Err(SdcError::input(format!(
            "docx 解压后体积 {} 字节超过上限 {}，拒绝解析",
            total, MAX_TEXT_BYTES
        )));
    }
    let xml = String::from_utf8_lossy(&xml_bytes).into_owned();
    let root = match parse_xml(&xml) {
        Ok(r) => r,
        Err(e) => {
            return Err(SdcError::input(format!(
                "word/document.xml 解析失败：{}",
                e
            )))
        }
    };
    let body = match root.find_child(&w_tag("body")) {
        Some(b) => b,
        None => return Err(SdcError::input("word/document.xml 没有 w:body".to_string())),
    };
    let mut out: Vec<String> = Vec::new();
    let p_tag = w_tag("p");
    let tbl_tag = w_tag("tbl");
    let tr_tag = w_tag("tr");
    let tc_tag = w_tag("tc");
    for child in &body.children {
        if child.tag == p_tag {
            out.push(paragraph_text(child));
        } else if child.tag == tbl_tag {
            for row in child.iter_all() {
                if row.tag != tr_tag {
                    continue;
                }
                let mut cells: Vec<String> = Vec::new();
                for cell in &row.children {
                    if cell.tag == tc_tag {
                        let text = paragraph_text(cell);
                        if !text.is_empty() {
                            cells.push(text);
                        }
                    }
                }
                out.push(cells.join(" | "));
            }
        }
    }
    Ok(out)
}

pub fn plain_text_paragraphs(payload: &[u8]) -> Result<(Vec<String>, String), SdcError> {
    let (text, encoding): (String, String) = if let Ok(s) = std::str::from_utf8(payload) {
        let stripped = s.strip_prefix('\u{feff}').unwrap_or(s);
        (stripped.to_string(), "utf-8-sig".to_string())
    } else {
        let (cow, _, had_errors) = encoding_rs::GB18030.decode(payload);
        if had_errors {
            return Err(SdcError::input(
                "文本文件编码无法识别（尝试过：utf-8-sig, utf-8, gb18030）".to_string(),
            ));
        }
        (cow.into_owned(), "gb18030".to_string())
    };
    let mut paragraphs = Vec::new();
    for line in py_splitlines(&text) {
        let stripped = py_strip(&line);
        if !stripped.is_empty() {
            paragraphs.push(stripped.to_string());
        }
    }
    Ok((paragraphs, encoding))
}

#[derive(Debug, Clone)]
pub struct Document {
    pub format: String,
    pub encoding: String,
    pub sha256: String,
    pub byte_size: usize,
    pub paragraphs: Vec<String>,
}

pub fn read_document(path: &str) -> Res<Document> {
    let payload = match fs::read(path) {
        Ok(p) => p,
        Err(e) => {
            return Err(SdcError::input(format!(
                "文档读取失败：{}",
                py_os_error_str(&e, path)
            )))
        }
    };
    let mut hasher = Sha256::new();
    hasher.update(&payload);
    let digest = format!("{:x}", hasher.finalize());
    let suffix = Path::new(path)
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy().to_lowercase()))
        .unwrap_or_default();
    let (fmt, texts, encoding) = if suffix == ".docx" {
        ("docx", docx_paragraphs(&payload)?, String::new())
    } else if suffix == ".txt" || suffix == ".md" {
        let (paras, enc) = plain_text_paragraphs(&payload)?;
        ("text", paras, enc)
    } else {
        return Err(SdcError::input(py_format(
            "不支持的文档格式 %r（首期支持 .docx/.txt/.md；PDF 属扩展项）",
            &[&suffix.as_str()],
        )));
    };
    Ok(Document {
        format: fmt.to_string(),
        encoding,
        sha256: digest,
        byte_size: payload.len(),
        paragraphs: texts,
    })
}

/// Python 3.14 `OSError.__str__`: `[Errno N] strerror: 'filename'`.
pub fn py_os_error_str(err: &std::io::Error, path: &str) -> String {
    let (code, msg) = match err.kind() {
        std::io::ErrorKind::NotFound => (2, "No such file or directory"),
        std::io::ErrorKind::PermissionDenied => (13, "Permission denied"),
        std::io::ErrorKind::AlreadyExists => (17, "File exists"),
        std::io::ErrorKind::IsADirectory => {
            if cfg!(windows) {
                (13, "Permission denied")
            } else {
                (21, "Is a directory")
            }
        }
        std::io::ErrorKind::DirectoryNotEmpty => (39, "Directory not empty"),
        std::io::ErrorKind::InvalidInput => (22, "Invalid argument"),
        _ => (
            err.raw_os_error()
                .map(|c| if cfg!(windows) && c > 1000 { 13 } else { c })
                .unwrap_or(5),
            "Input/output error",
        ),
    };
    format!("[Errno {}] {}: '{}'", code, msg, path)
}

// ---------------------------------------------------------------------------
// parse/slots.rs
// ---------------------------------------------------------------------------

pub const NUMERIC_DOMAIN: &[(&str, f64, f64, &str)] = &[
    ("min_hf", 0.0, 1000.0, "mm"),
    ("mu", 0.0, 1.0, "无量纲"),
    ("fire_hour", 0.0, 100.0, "h"),
];
pub const MAX_TEXT_LEN: usize = 24;

pub const SLOT_NAMES: &[&str] = &[
    "bolt_grade",
    "coating",
    "fire_hour",
    "grade",
    "min_hf",
    "mu",
    "qclass",
    "surface",
    "weld_class",
];

pub enum Pat {
    Fast(regex::Regex),
    Slow(Regex),
}

fn patterns() -> &'static Vec<(&'static str, Pat)> {
    static PATTERNS: OnceLock<Vec<(&'static str, Pat)>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        vec![
            ("grade", Pat::Fast(regex::Regex::new(r"Q\s*(\d{3})\s*([A-E])?").unwrap())),
            (
                "qclass",
                Pat::Fast(regex::Regex::new(r"质量等级\s*([A-E])\s*级|（质量等级\s*([A-E])\s*）").unwrap()),
            ),
            (
                "weld_class",
                Pat::Fast(
                    regex::Regex::new(
                        r"对接焊缝(?:的)?质量等级\s*[为取是]\s*(一级|二级|三级)|受拉者按\s*(一级|二级|三级)\s*(?:检验|执行)|对接焊缝中受拉者按\s*(一级|二级|三级)",
                    )
                    .unwrap(),
                ),
            ),
            (
                "min_hf",
                Pat::Fast(regex::Regex::new(r"焊脚[^0-9\n]{0,8}(\d+(?:\.\d+)?)\s*mm").unwrap()),
            ),
            (
                "bolt_grade",
                Pat::Slow(
                    Regex::new(
                        r"(?<![\d.])(\d{1,2}\.\d)\s*级(?=\s*(?:高强度|高强|螺栓|普通|C))|螺栓(?:选用|采用|等级为)\s*(\d{1,2}\.\d)\s*级?|(?:性能等级|螺栓等级|等级)为\s*(\d{1,2}\.\d)(?![\d.])",
                    )
                    .unwrap(),
                ),
            ),
            ("surface", Pat::Fast(regex::Regex::new(r"摩擦面[^，；。]{0,30}").unwrap())),
            (
                "mu",
                Pat::Fast(regex::Regex::new(r"抗滑移系数[^0-9\n]{0,8}(\d+(?:\.\d+)?)").unwrap()),
            ),
            (
                "coating",
                Pat::Slow(
                    Regex::new(
                        r"(?:防腐按|涂装体系为|涂装为|除锈后采用)\s*([^，；。]{3,60}?)(?=体系|，|；|。)",
                    )
                    .unwrap(),
                ),
            ),
            (
                "fire_hour",
                Pat::Fast(
                    regex::Regex::new(
                        r"耐火极限[^0-9\n]{0,8}(\d+(?:\.\d+)?)\s*(?:h|小时)|(\d+(?:\.\d+)?)\s*(?:h|小时)[^，；。\n]{0,6}耐火极限",
                    )
                    .unwrap(),
                ),
            ),
        ]
    })
}

fn only_if_text(slot: &str) -> &'static [&'static str] {
    match slot {
        "grade" => &[
            "钢",
            "构件",
            "牌号",
            "材质",
            "连接板",
            "螺栓",
            "焊缝",
            "节点",
        ],
        "qclass" => &["钢", "质量等级", "构件", "材质"],
        "weld_class" => &["焊缝", "焊接"],
        "min_hf" => &["焊脚", "角焊缝"],
        "bolt_grade" => &["螺栓"],
        "surface" => &["摩擦面", "抗滑移"],
        "mu" => &["抗滑移", "摩擦面"],
        "coating" => &["防腐", "涂装", "涂层", "除锈"],
        "fire_hour" => &["防火", "耐火"],
        _ => &[],
    }
}

const SURFACE_PREFIXES: &[&str] = &[
    "处理方式为",
    "处理方式",
    "处理为",
    "处理后应保持",
    "处理状态为",
    "状态为",
    "方式为",
    "处理",
    "为",
    "取",
    "采用",
    "是",
];
const SURFACE_SUFFIXES: &[&str] = &["状态", "处理", "要求"];

fn canonical_regex() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"^(\d+(?:\.\d+)?)").unwrap())
}

pub fn canonical_value(slot: &str, raw: &str) -> Option<f64> {
    if !NUMERIC_DOMAIN.iter().any(|(s, _, _, _)| *s == slot) {
        return None;
    }
    let text = py_strip(raw);
    let re = canonical_regex();
    let caps = re.captures(text)?;
    let m = caps.get(1)?;
    m.as_str().parse::<f64>().ok()
}

fn strip_surface(clause: &str) -> String {
    let mut text: String = match clause.split_once("摩擦面") {
        Some((_, after)) => after.to_string(),
        None => clause.to_string(),
    };
    for prefix in SURFACE_PREFIXES {
        if text.starts_with(prefix) {
            text = text[prefix.len()..].to_string();
            break;
        }
    }
    for suffix in SURFACE_SUFFIXES {
        if text.ends_with(suffix) && text.chars().count() > suffix.chars().count() {
            let cut = text.len() - suffix.len();
            text = text[..cut].to_string();
            break;
        }
    }
    text.trim_matches(|c: char| "，；。、 ".contains(c))
        .to_string()
}

fn char_offset(text: &str, byte_idx: usize) -> usize {
    text[..byte_idx].chars().count()
}

fn push_match(
    slot: &str,
    text: &str,
    whole: &str,
    whole_start_byte: usize,
    groups: &[(String, usize)],
    out: &mut Vec<(String, usize)>,
) {
    let whole_start = char_offset(text, whole_start_byte);
    let value: String;
    let start_final: usize;
    if slot == "surface" {
        value = strip_surface(whole);
        start_final = whole_start;
    } else if slot == "grade" {
        let g1 = groups.first().map(|(s, _)| s.as_str()).unwrap_or("");
        let g2 = groups.get(1).map(|(s, _)| s.as_str()).unwrap_or("");
        value = format!("Q{}{}", g1, g2);
        start_final = whole_start;
    } else if slot == "qclass" {
        let pick = |idx: usize| -> Option<&str> {
            groups
                .get(idx)
                .map(|(s, _)| s.as_str())
                .filter(|s| !s.is_empty())
        };
        value = pick(0).or_else(|| pick(1)).unwrap_or("").to_string();
        start_final = whole_start;
    } else {
        let mut v = String::new();
        let mut st = whole_start;
        for (gv, gb) in groups {
            if !gv.is_empty() {
                v = gv.clone();
                st = char_offset(text, *gb);
                break;
            }
        }
        value = v;
        start_final = st;
    }
    if !value.is_empty() {
        out.push((value, start_final));
    }
}

fn matches_for(slot: &str, pat: &Pat, text: &str) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    match pat {
        Pat::Fast(re) => {
            for caps in re.captures_iter(text) {
                let m0 = match caps.get(0) {
                    Some(m) => m,
                    None => continue,
                };
                let mut groups: Vec<(String, usize)> = Vec::new();
                for i in 1..caps.len() {
                    match caps.get(i) {
                        Some(m) => groups.push((m.as_str().to_string(), m.start())),
                        None => groups.push((String::new(), 0)),
                    }
                }
                push_match(slot, text, m0.as_str(), m0.start(), &groups, &mut out);
            }
        }
        Pat::Slow(re) => {
            for caps_res in re.captures_iter(text) {
                let caps = match caps_res {
                    Ok(c) => c,
                    Err(_) => continue,
                };
                let m0 = match caps.get(0) {
                    Some(m) => m,
                    None => continue,
                };
                let mut groups: Vec<(String, usize)> = Vec::new();
                for i in 1..caps.len() {
                    match caps.get(i) {
                        Some(m) => groups.push((m.as_str().to_string(), m.start())),
                        None => groups.push((String::new(), 0)),
                    }
                }
                push_match(slot, text, m0.as_str(), m0.start(), &groups, &mut out);
            }
        }
    }
    out
}

fn domain_of(slot: &str) -> Option<(f64, f64, &'static str)> {
    NUMERIC_DOMAIN
        .iter()
        .find(|(s, _, _, _)| *s == slot)
        .map(|(_, lo, hi, u)| (*lo, *hi, *u))
}

fn domain_ok(slot: &str, value: &str) -> bool {
    match domain_of(slot) {
        None => true,
        Some((low, high, _)) => match canonical_value(slot, value) {
            Some(c) => low < c && c < high,
            None => false,
        },
    }
}

pub struct Extracted {
    pub slots: BTreeMap<String, String>,
    pub slot_evidence: Vec<JsonValue>,
    pub dropped: Vec<JsonValue>,
    pub conflicts: Vec<JsonValue>,
}

pub fn extract_slots(paragraphs: &[JsonValue]) -> Extracted {
    let pats = patterns();
    let mut evidence: Vec<(usize, String, String, usize)> = Vec::new();
    let mut dropped: Vec<JsonValue> = Vec::new();
    for para in paragraphs {
        let index = para.get("index").and_then(|v| v.as_i64()).unwrap_or(0);
        let text = para
            .get("text")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        for (slot, re) in pats {
            let keywords = only_if_text(slot);
            if !keywords.is_empty() && !keywords.iter().any(|kw| text.contains(kw)) {
                continue;
            }
            for (value, offset) in matches_for(slot, re, &text) {
                let mut record = JsonValue::obj(vec![
                    ("slot", JsonValue::str(*slot)),
                    ("value", JsonValue::str(value.clone())),
                    ("para", JsonValue::int(index)),
                    ("offset", JsonValue::int(offset as i64)),
                ]);
                if *slot == "grade"
                    && !(value.starts_with('Q')
                        && value.chars().skip(1).take(3).all(|c| c.is_ascii_digit()))
                {
                    record.set("reason", JsonValue::str("牌号取值形式无法解析"));
                    dropped.push(record);
                    continue;
                }
                if !domain_ok(slot, &value) {
                    let (_, high, unit) = domain_of(slot).unwrap();
                    let msg = format!(
                        "取值域外（格式检查：0<值<{} {}）",
                        py_format_g(high, 6),
                        unit
                    );
                    record.set("reason", JsonValue::str(msg));
                    dropped.push(record);
                    continue;
                }
                if domain_of(slot).is_none() && value.chars().count() > MAX_TEXT_LEN {
                    record.set(
                        "reason",
                        JsonValue::str("取值超过 24 字，疑似整句误抽，不作为槽位值"),
                    );
                    dropped.push(record);
                    continue;
                }
                evidence.push((index as usize, slot.to_string(), value, offset));
            }
        }
    }
    evidence.sort_by(|a, b| (a.0, &a.1, &a.2, a.3).cmp(&(b.0, &b.1, &b.2, b.3)));
    let slot_evidence: Vec<JsonValue> = evidence
        .iter()
        .map(|(para, slot, value, offset)| {
            JsonValue::obj(vec![
                ("slot", JsonValue::str(slot)),
                ("value", JsonValue::str(value)),
                ("para", JsonValue::int(*para as i64)),
                ("offset", JsonValue::int(*offset as i64)),
            ])
        })
        .collect();

    let mut by_slot: BTreeMap<String, Vec<(usize, String, String, usize)>> = BTreeMap::new();
    for item in &evidence {
        by_slot
            .entry(item.1.clone())
            .or_default()
            .push(item.clone());
    }
    let mut conflicts: Vec<JsonValue> = Vec::new();
    for (slot, items) in &by_slot {
        let values_set: BTreeSet<&String> = items.iter().map(|it| &it.2).collect();
        if values_set.len() > 1 {
            let paras_set: BTreeSet<usize> = items.iter().map(|it| it.0).collect();
            conflicts.push(JsonValue::obj(vec![
                ("slot", JsonValue::str(slot)),
                (
                    "values",
                    JsonValue::arr(values_set.iter().map(|s| JsonValue::str(*s)).collect()),
                ),
                (
                    "paras",
                    JsonValue::arr(
                        paras_set
                            .iter()
                            .map(|p| JsonValue::int(*p as i64))
                            .collect(),
                    ),
                ),
            ]));
        }
    }
    let mut slots: BTreeMap<String, String> = BTreeMap::new();
    for (slot, items) in &by_slot {
        slots.insert(slot.clone(), items[0].2.clone());
    }
    Extracted {
        slots,
        slot_evidence,
        dropped,
        conflicts,
    }
}

fn split_grade(value: &str) -> (Option<String>, Option<String>) {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r"^Q\s*(\d{3})\s*([A-E])?").unwrap());
    match re.captures(value) {
        Some(caps) => {
            let digits = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            let quality = caps.get(2).map(|m| m.as_str().to_string());
            (Some(format!("Q{}", digits)), quality)
        }
        None => (None, None),
    }
}

const CARD_SLOT_MAP: &[(&str, &str)] = &[
    ("weld_class", "weld_quality_class"),
    ("bolt_grade", "bolt_grade"),
    ("surface", "surface_treatment"),
];

pub fn normalize_to_card_slots(
    extracted: &Extracted,
) -> (BTreeMap<String, String>, Vec<JsonValue>) {
    let mut card: BTreeMap<String, String> = BTreeMap::new();
    let mut dropped: Vec<JsonValue> = Vec::new();
    for (slot, value) in &extracted.slots {
        if slot == "grade" {
            let (grade, quality) = split_grade(value);
            let grade = match grade {
                Some(g) => g,
                None => {
                    dropped.push(JsonValue::obj(vec![
                        ("slot", JsonValue::str(slot)),
                        ("value", JsonValue::str(value)),
                        ("reason", JsonValue::str("牌号取值形式无法解析")),
                    ]));
                    continue;
                }
            };
            if !STEEL_GRADES.contains(&grade.as_str()) {
                dropped.push(JsonValue::obj(vec![
                    ("slot", JsonValue::str(slot)),
                    ("value", JsonValue::str(value)),
                    ("reason", JsonValue::str(format!(
                        "牌号 {} 不在输入词表（V5 牌号体系未定案，词表只是输入界面，不代表该值可用）", grade
                    ))),
                ]));
                continue;
            }
            card.insert("steel_grade".to_string(), grade);
            if let Some(q) = quality {
                if QUALITY_CLASSES.contains(&q.as_str()) {
                    card.insert("quality_class".to_string(), q);
                }
            }
            continue;
        }
        if slot == "qclass" {
            if QUALITY_CLASSES.contains(&value.as_str()) {
                card.entry("quality_class".to_string())
                    .or_insert_with(|| value.clone());
            } else {
                dropped.push(JsonValue::obj(vec![
                    ("slot", JsonValue::str(slot)),
                    ("value", JsonValue::str(value)),
                    (
                        "reason",
                        JsonValue::str(format!(
                            "质量等级不在输入词表 {}",
                            py_repr_list_str(QUALITY_CLASSES)
                        )),
                    ),
                ]));
            }
            continue;
        }
        let target = match CARD_SLOT_MAP.iter().find(|(s, _)| *s == slot.as_str()) {
            Some((_, t)) => *t,
            None => continue,
        };
        let allowed: &[&str] = match target {
            "weld_quality_class" => WELD_QUALITY,
            "bolt_grade" => BOLT_GRADES,
            "surface_treatment" => SURFACE_TREATMENTS,
            _ => &[],
        };
        if allowed.contains(&value.as_str()) {
            card.insert(target.to_string(), value.clone());
        } else {
            dropped.push(JsonValue::obj(vec![
                ("slot", JsonValue::str(slot)),
                ("value", JsonValue::str(value)),
                (
                    "reason",
                    JsonValue::str(format!(
                        "文档写法 {} 不等于输入词表任何一项，未做同义猜测（词表：{}）",
                        py_repr_str(value),
                        py_repr_list_str(allowed)
                    )),
                ),
            ]));
        }
    }
    for conflict in &extracted.conflicts {
        let cslot = conflict.get("slot").and_then(|v| v.as_str()).unwrap_or("");
        if cslot == "grade" && card.contains_key("steel_grade") {
            card.remove("steel_grade");
        }
    }
    for conflict in &extracted.conflicts {
        let cslot = conflict.get("slot").and_then(|v| v.as_str()).unwrap_or("");
        if ["grade", "weld_class", "bolt_grade", "surface"].contains(&cslot) {
            let values = conflict
                .get("values")
                .and_then(|v| v.as_array())
                .map(|a| a.to_vec())
                .unwrap_or_default();
            let joined: Vec<String> = values.iter().map(py_str_value).collect();
            dropped.push(JsonValue::obj(vec![
                ("slot", JsonValue::str(cslot)),
                ("value", JsonValue::str(joined.join("|"))),
                (
                    "paras",
                    conflict
                        .get("paras")
                        .cloned()
                        .unwrap_or(JsonValue::arr(vec![])),
                ),
                (
                    "reason",
                    JsonValue::str("同槽位多值，取值不唯一，不进参数卡（歧义判定交规则层）"),
                ),
            ]));
        }
    }
    (card, dropped)
}

// ---------------------------------------------------------------------------
// parse/ir.rs
// ---------------------------------------------------------------------------

pub const IR_KEYS: &[&str] = &[
    "parser_version",
    "doc",
    "paragraphs",
    "slots",
    "slot_evidence",
    "dropped",
    "conflicts",
    "card_slots",
    "card_dropped",
];

pub fn build_ir(path: &str) -> Res<JsonValue> {
    let document = read_document(path)?;
    let paragraphs_json: Vec<JsonValue> = document
        .paragraphs
        .iter()
        .enumerate()
        .map(|(i, text)| {
            JsonValue::obj(vec![
                ("index", JsonValue::int(i as i64)),
                ("line", JsonValue::int(i as i64 + 1)),
                ("text", JsonValue::str(text)),
            ])
        })
        .collect();
    let extracted = extract_slots(&paragraphs_json);
    let (card_slots, card_dropped) = normalize_to_card_slots(&extracted);
    let title = document.paragraphs.first().cloned().unwrap_or_default();
    let name = Path::new(path)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut slots_obj = Vec::new();
    for (k, v) in &extracted.slots {
        slots_obj.push((k.clone(), JsonValue::str(v)));
    }
    let mut card_obj = Vec::new();
    for (k, v) in &card_slots {
        card_obj.push((k.clone(), JsonValue::str(v)));
    }
    Ok(JsonValue::obj(vec![
        ("parser_version", JsonValue::str(crate::VERSION)),
        (
            "doc",
            JsonValue::obj(vec![
                ("name", JsonValue::str(name)),
                ("format", JsonValue::str(document.format)),
                ("encoding", JsonValue::str(document.encoding)),
                ("sha256", JsonValue::str(document.sha256)),
                ("byte_size", JsonValue::int(document.byte_size as i64)),
                (
                    "paragraph_count",
                    JsonValue::int(document.paragraphs.len() as i64),
                ),
                ("title", JsonValue::str(title)),
            ]),
        ),
        ("paragraphs", JsonValue::arr(paragraphs_json)),
        ("slots", JsonValue::obj_owned(slots_obj)),
        ("slot_evidence", JsonValue::arr(extracted.slot_evidence)),
        ("dropped", JsonValue::arr(extracted.dropped)),
        ("conflicts", JsonValue::arr(extracted.conflicts)),
        ("card_slots", JsonValue::obj_owned(card_obj)),
        ("card_dropped", JsonValue::arr(card_dropped)),
    ]))
}

pub fn write_ir(ir: &JsonValue, out_path: &str) -> Res<String> {
    if let Some(parent) = Path::new(out_path).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    let payload = dumps_sorted_line(ir);
    if let Err(e) = fs::write(out_path, payload.as_bytes()) {
        return Err(SdcError::degraded(format!(
            "IR 写入失败：{}",
            py_os_error_str(&e, out_path)
        )));
    }
    Ok(out_path.to_string())
}

pub fn default_ir_path(doc_path: &str) -> String {
    let stem = crate::paths::stem(doc_path);
    crate::paths::join(".tmp_parse", &format!("{}.ir.json", stem))
}

pub fn validate_ir(ir: &JsonValue, where_: &str) -> Res<()> {
    if ir.as_object().is_none() {
        return Err(SdcError::input(format!("{}：IR 必须是对象", where_)));
    }
    for key in IR_KEYS {
        if ir.get(key).is_none() {
            return Err(SdcError::input(format!(
                "{}：IR 缺少 {}（请用当前解析层重新生成，判定层不吃手改 IR）",
                where_, key
            )));
        }
    }
    let doc = ir.get("doc");
    if !matches!(doc, Some(JsonValue::Object(_))) || doc.unwrap().get("sha256").is_none() {
        return Err(SdcError::input(format!("{}：doc 字段不完整", where_)));
    }
    let paragraphs = match ir.get("paragraphs") {
        Some(JsonValue::Array(items)) => items,
        _ => {
            return Err(SdcError::input(format!(
                "{}：paragraphs 必须是列表",
                where_
            )))
        }
    };
    let pc = doc
        .unwrap()
        .get("paragraph_count")
        .cloned()
        .unwrap_or(JsonValue::Null);
    let pc_ok = match &pc {
        JsonValue::Int(i) => *i == paragraphs.len() as i64,
        _ => false,
    };
    if !pc_ok {
        return Err(SdcError::input(format!(
            "{}：doc.paragraph_count={} 与 paragraphs 长度 {} 不一致（IR 被截断或手工添加过段落）",
            where_,
            py_repr_value(&pc),
            paragraphs.len()
        )));
    }
    for (index, para) in paragraphs.iter().enumerate() {
        let ok = para.as_object().is_some() && matches!(para.get("text"), Some(JsonValue::Str(_)));
        if !ok {
            return Err(SdcError::input(format!(
                "{}：paragraphs[{}] 需要 {{index,text}} 结构",
                where_, index
            )));
        }
        let idx = para.get("index").cloned().unwrap_or(JsonValue::Null);
        let idx_ok = matches!(&idx, JsonValue::Int(i) if *i == index as i64);
        if !idx_ok {
            return Err(SdcError::input(format!(
                "{}：paragraphs[{}].index={} 与位置不一致（IR 被手改或截断）",
                where_,
                index,
                py_repr_value(&idx)
            )));
        }
    }
    if let Some(JsonValue::Array(evidence)) = ir.get("slot_evidence") {
        for record in evidence {
            let ok = record.as_object().is_some()
                && record
                    .get("slot")
                    .and_then(|v| v.as_str())
                    .map(|s| SLOT_NAMES.contains(&s))
                    .unwrap_or(false);
            if !ok {
                return Err(SdcError::input(format!(
                    "{}：slot_evidence 含未知槽位 {}",
                    where_,
                    py_repr_value(record)
                )));
            }
        }
    } else {
        // Python iterates ir["slot_evidence"] directly; non-list would raise TypeError.
        return Err(SdcError::input(format!(
            "{}：slot_evidence 结构不合法",
            where_
        )));
    }
    if !matches!(ir.get("slots"), Some(JsonValue::Object(_)))
        || !matches!(ir.get("card_slots"), Some(JsonValue::Object(_)))
    {
        return Err(SdcError::input(format!(
            "{}：slots/card_slots 必须是对象",
            where_
        )));
    }
    if let Some(JsonValue::Array(conflicts)) = ir.get("conflicts") {
        for conflict in conflicts {
            let ok = conflict.as_object().is_some()
                && matches!(conflict.get("values"), Some(JsonValue::Array(_)));
            if !ok {
                return Err(SdcError::input(format!(
                    "{}：conflicts 结构不合法：{}",
                    where_,
                    py_repr_value(conflict)
                )));
            }
        }
    } else {
        return Err(SdcError::input(format!("{}：conflicts 结构不合法", where_)));
    }
    Ok(())
}

pub fn load_ir(path: &str) -> Res<JsonValue> {
    let raw = match fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            return Err(SdcError::input(format!(
                "IR 读取失败：{}",
                py_os_error_str(&e, path)
            )))
        }
    };
    let text = String::from_utf8_lossy(&raw).into_owned();
    let ir = match organ_core::json::parse(&text) {
        Ok(v) => v,
        Err(e) => {
            return Err(SdcError::input(format!(
                "IR 不是合法 JSON：{}（{}）",
                path, e
            )))
        }
    };
    let base = crate::paths::basename(path);
    validate_ir(&ir, &base)?;
    Ok(ir)
}

pub fn card_gaps(ir: &JsonValue, module: Option<&str>) -> Res<Vec<String>> {
    let modules: Vec<&str> = match module {
        Some(m) => vec![m],
        None => MODULES.to_vec(),
    };
    let have: BTreeSet<String> = match ir.get("card_slots") {
        Some(JsonValue::Object(pairs)) => pairs.iter().map(|(k, _)| k.clone()).collect(),
        _ => BTreeSet::new(),
    };
    let mut out = Vec::new();
    for name in modules {
        if !MODULES.contains(&name) {
            return Err(SdcError::input(format!(
                "module {} 不是 5 个验算模块之一",
                py_repr_str(name)
            )));
        }
        let spec = module_slots(name).unwrap();
        let mut missing: Vec<&str> = spec
            .required
            .iter()
            .copied()
            .filter(|s| !have.contains(*s) && *s != "case_id" && *s != "module")
            .collect();
        missing.sort();
        out.push(format!(
            "{} 缺少必填槽位：{}（另需 forces）",
            name,
            missing.join(", ")
        ));
    }
    Ok(out)
}
