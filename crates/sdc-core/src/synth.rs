//! Synthetic design-note corpus generator (mirrors sdc.synth.*).

use crate::parse::build_docx_default;
use crate::util::*;
use organ_core::json::JsonValue;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

pub const DOC_COUNT: usize = 24;
pub const CLEAN_COUNT: usize = 12;
pub const TITLE: &str = "钢结构设计说明（合成样例，非真实工程）";
pub const DEFAULT_SEED: u64 = 20261006;

pub const SECTIONS: &[&str] = &["material", "welding", "bolt", "protection", "construct"];
pub const INJECTION_TYPES: &[&str] = &[
    "weld_class_missing",
    "steel_grade_contradiction",
    "bolt_grade_mismatch",
];
pub const MISMATCH_BOLT_GRADE: &str = "4.6";

pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    pub fn new(seed: u64) -> Self {
        SplitMix64 { state: seed }
    }
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % (n as u64)) as usize
    }
}

fn section_heading(section: &str) -> &'static str {
    match section {
        "material" => "一、钢材",
        "welding" => "二、焊接",
        "bolt" => "三、螺栓连接",
        "protection" => "四、涂装与防火",
        "construct" => "五、构造与安装要求",
        _ => "",
    }
}

fn variants(section: &str) -> &'static [&'static str] {
    match section {
        "material" => &[
            "承重钢结构钢材采用{grade}，质量等级{qclass}级，焊接材料应与主体材质相匹配。",
            "主体结构选用{grade}钢（质量等级{qclass}），其强度设计值按现行国家标准取值。",
            "本工程钢构件材质为{grade}，质量等级{qclass}级，进场时按批复验。",
        ],
        "welding" => &[
            "直接承受动力荷载且垂直于焊缝受力方向的对接焊缝质量等级为{weld_class}，其余对接焊缝不低于三级；角焊缝焊脚尺寸不小于{min_hf}mm。",
            "对接焊缝中受拉者按{weld_class}检验，受压及受剪者按三级检验；角焊缝焊脚取{min_hf}mm，焊缝长度满足构造要求。",
            "本工程对接焊缝质量等级取{weld_class}，焊后按相应等级进行无损检测；角焊缝最小焊脚{min_hf}mm。",
        ],
        "bolt" => &[
            "主受力连接采用{bolt_grade}级高强度螺栓摩擦型连接，摩擦面处理为{surface}，抗滑移系数取{mu}。",
            "高强螺栓摩擦型连接的性能等级为{bolt_grade}，摩擦面{surface}，设计抗滑移系数{mu}。",
            "连接螺栓选用{bolt_grade}级，摩擦面处理方式{surface}，抗滑移系数按{mu}采用。",
        ],
        "protection" => &[
            "钢构件防腐按{coating}体系施工；室外及隐蔽部位构件耐火极限不低于{fire_hour}h。",
            "涂装体系为{coating}，承重构件的防火保护按耐火极限{fire_hour}h 设计。",
            "表面除锈后采用{coating}；防火涂层厚度应满足{fire_hour}h 耐火极限要求。",
        ],
        "construct" => &[
            "受压构件长细比按规范限值控制，支撑系统与主框架的连接应满足构造要求。",
            "安装阶段应保证构件定位与临时支撑，焊缝与螺栓施工按前述要求执行。",
            "构件运输与拼装不得损伤摩擦面，摩擦面处理后应保持{surface}状态。",
        ],
        _ => &[],
    }
}

const INJECT_WELD: &str = "承重结构对接焊缝应保证焊接质量，焊缝检验按相关标准执行。";
const INJECT_GRADE: &str = "次要构件及连接板采用{grade_alt}，其余要求同前述。";
const INJECT_BOLT: &str = "主受力连接采用{bolt_grade}级螺栓，普通C 级螺栓施工按常规要求。";

fn template_for(section: &str, rng: &mut SplitMix64, injections: &[String]) -> String {
    let has = |t: &str| injections.iter().any(|x| x == t);
    if has("weld_class_missing") && section == "welding" {
        return INJECT_WELD.to_string();
    }
    if has("bolt_grade_mismatch") && section == "bolt" {
        return INJECT_BOLT.to_string();
    }
    if has("steel_grade_contradiction") && section == "construct" {
        return INJECT_GRADE.to_string();
    }
    let vs = variants(section);
    vs[rng.below(vs.len())].to_string()
}

fn parameter_pool() -> BTreeMap<&'static str, Vec<&'static str>> {
    let mut m = BTreeMap::new();
    m.insert("grade", vec!["Q235B", "Q355B", "Q390C", "Q420D"]);
    m.insert("grade_alt", vec!["Q235B"]);
    m.insert("qclass", vec!["A", "B", "C", "D"]);
    m.insert("weld_class", vec!["一级", "二级"]);
    m.insert("min_hf", vec!["4", "6", "8", "10"]);
    m.insert("bolt_grade", vec!["8.8", "10.9"]);
    m.insert(
        "surface",
        vec![
            "喷砂",
            "喷砂后涂富锌漆",
            "表面自然生红锈",
            "手工钢丝刷清理浮锈",
        ],
    );
    m.insert("mu", vec!["0.30", "0.35", "0.40", "0.45"]);
    m.insert(
        "coating",
        vec![
            "两道环氧富锌底漆加两道面漆",
            "热浸镀锌加两道面漆",
            "无机富锌底漆加环氧中间漆加面漆",
        ],
    );
    m.insert("fire_hour", vec!["1.00", "1.50", "2.00"]);
    m
}

fn slots_used(template: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let chars: Vec<char> = template.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '{' {
            if let Some(end) = chars[i + 1..].iter().position(|c| *c == '}') {
                let name: String = chars[i + 1..i + 1 + end].iter().collect();
                if !names.contains(&name) {
                    names.push(name);
                }
                i = i + 1 + end + 1;
                continue;
            }
        }
        i += 1;
    }
    names.sort();
    names
}

fn section_of_injection(kind: &str) -> &'static str {
    match kind {
        "weld_class_missing" => "welding",
        "steel_grade_contradiction" => "construct",
        "bolt_grade_mismatch" => "bolt",
        _ => "",
    }
}

fn injections_for(index: usize) -> Vec<String> {
    if index < CLEAN_COUNT {
        return Vec::new();
    }
    vec![INJECTION_TYPES[(index - CLEAN_COUNT) % INJECTION_TYPES.len()].to_string()]
}

fn draw_values(rng: &mut SplitMix64, injections: &[String]) -> BTreeMap<String, String> {
    let pool = parameter_pool();
    let mut values: BTreeMap<String, String> = BTreeMap::new();
    for (name, opts) in &pool {
        values.insert((*name).to_string(), opts[rng.below(opts.len())].to_string());
    }
    let has = |t: &str| injections.iter().any(|x| x == t);
    if has("steel_grade_contradiction") {
        let alt = values.get("grade_alt").cloned().unwrap_or_default();
        let candidates: Vec<&&str> = pool["grade"].iter().filter(|g| **g != alt).collect();
        let pick = candidates[rng.below(candidates.len())];
        values.insert("grade".to_string(), (*pick).to_string());
    }
    if has("bolt_grade_mismatch") {
        values.insert("bolt_grade".to_string(), MISMATCH_BOLT_GRADE.to_string());
    }
    values
}

struct Truth {
    doc_id: String,
    file: String,
    clean: bool,
    paragraphs: Vec<String>,
    slots: BTreeMap<String, String>,
    slot_evidence: Vec<JsonValue>,
    injections: Vec<JsonValue>,
    expected_non_pass: Vec<String>,
    sha256: String,
}

fn primary_rule(kind: &str) -> (&'static str, &'static str, &'static str, Vec<&'static str>) {
    match kind {
        "weld_class_missing" => (
            "R-WELD-CLASS-001",
            "weld_class",
            "abnormal",
            vec!["焊缝检验要求未写明对应质量等级"],
        ),
        "steel_grade_contradiction" => (
            "R-STEEL-GRADE-CONSISTENCY",
            "grade",
            "abnormal",
            vec!["连接板与主体材质不匹配需人工确认"],
        ),
        "bolt_grade_mismatch" => (
            "R-BOLT-GRADE-MISMATCH",
            "bolt_grade",
            "abnormal",
            vec!["主受力连接未采用摩擦型高强螺栓"],
        ),
        _ => ("", "", "", vec![]),
    }
}

fn build_document(index: usize, rng: &mut SplitMix64) -> (String, Vec<String>, Truth) {
    let doc_id = format!("SYNTH-{:04}", index);
    let injections = injections_for(index);
    let values = draw_values(rng, &injections);

    let mut paragraphs: Vec<String> = vec![TITLE.to_string()];
    let mut evidence: Vec<(usize, String, String, String)> = Vec::new();
    let mut marks: Vec<JsonValue> = Vec::new();

    for section in SECTIONS {
        paragraphs.push(section_heading(section).to_string());
        let template = template_for(section, rng, &injections);
        let text = format_placeholders(&template, &values);
        paragraphs.push(text);
        let body_index = paragraphs.len() - 1;
        for slot in slots_used(&template) {
            let value = values.get(&slot).cloned().unwrap_or_default();
            evidence.push((body_index, section.to_string(), slot, value));
        }
        for injection in &injections {
            if section_of_injection(injection) != *section {
                continue;
            }
            let (rule, slot, expect, also) = primary_rule(injection);
            marks.push(JsonValue::obj(vec![
                ("type", JsonValue::str(injection.clone())),
                ("para", JsonValue::int(body_index as i64)),
                ("section", JsonValue::str(*section)),
                (
                    "primary",
                    JsonValue::obj(vec![
                        ("rule", JsonValue::str(rule)),
                        ("slot", JsonValue::str(slot)),
                        ("expect", JsonValue::str(expect)),
                        (
                            "also_expect",
                            JsonValue::arr(also.iter().map(|s| JsonValue::str(*s)).collect()),
                        ),
                        ("para", JsonValue::int(body_index as i64)),
                    ]),
                ),
            ]));
        }
    }

    evidence.sort_by(|a, b| (a.0, &a.2).cmp(&(b.0, &b.2)));
    let mut pairs: Vec<(String, String)> = evidence
        .iter()
        .map(|(_, _, slot, value)| (slot.clone(), value.clone()))
        .collect();
    pairs.sort();
    let mut slots: BTreeMap<String, String> = BTreeMap::new();
    for (slot, value) in pairs {
        slots.insert(slot, value);
    }
    let slot_evidence: Vec<JsonValue> = evidence
        .iter()
        .map(|(para, section, slot, value)| {
            JsonValue::obj(vec![
                ("slot", JsonValue::str(slot.clone())),
                ("value", JsonValue::str(value.clone())),
                ("para", JsonValue::int(*para as i64)),
                ("section", JsonValue::str(section.clone())),
            ])
        })
        .collect();

    let mut expected: Vec<String> = Vec::new();
    for m in &marks {
        let primary = m.get("primary").unwrap();
        expected.push(
            primary
                .get("rule")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
        );
        if let Some(JsonValue::Array(items)) = primary.get("also_expect") {
            for it in items {
                expected.push(py_str_value(it));
            }
        }
    }
    expected.sort();
    expected.dedup();

    let truth = Truth {
        doc_id: doc_id.clone(),
        file: format!("docx/{}.docx", doc_id),
        clean: injections.is_empty(),
        paragraphs: paragraphs.clone(),
        slots,
        slot_evidence,
        injections: marks,
        expected_non_pass: expected,
        sha256: String::new(),
    };
    (doc_id, paragraphs, truth)
}

fn sha256_hex(payload: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(payload);
    format!("{:x}", hasher.finalize())
}

fn dump_sorted(payload: &JsonValue) -> Vec<u8> {
    let mut s = dumps_sorted_line(payload);
    s.pop();
    // Python: (text + "\n").encode("utf-8")
    let mut out = s.into_bytes();
    out.push(b'\n');
    out
}

fn truth_json(t: &Truth) -> JsonValue {
    let mut slots_obj = Vec::new();
    for (k, v) in &t.slots {
        slots_obj.push((k.clone(), JsonValue::str(v.clone())));
    }
    let para_count = t.paragraphs.len() as i64;
    JsonValue::obj(vec![
        ("doc_id", JsonValue::str(t.doc_id.clone())),
        ("file", JsonValue::str(t.file.clone())),
        ("title", JsonValue::str(TITLE)),
        ("clean", JsonValue::Bool(t.clean)),
        ("paragraph_count", JsonValue::int(para_count)),
        ("slots", JsonValue::obj_owned(slots_obj)),
        ("slot_evidence", JsonValue::arr(t.slot_evidence.clone())),
        ("injections", JsonValue::arr(t.injections.clone())),
        (
            "expected_non_pass",
            JsonValue::arr(
                t.expected_non_pass
                    .iter()
                    .map(|s| JsonValue::str(s.clone()))
                    .collect(),
            ),
        ),
        ("sha256", JsonValue::str(t.sha256.clone())),
    ])
}

fn build_all(seed: u64) -> Vec<(String, Vec<u8>, Truth)> {
    let mut rng = SplitMix64::new(seed);
    let mut produced = Vec::new();
    for index in 0..DOC_COUNT {
        let (_doc_id, paragraphs, mut truth) = build_document(index, &mut rng);
        let payload = build_docx_default(&paragraphs);
        truth.sha256 = sha256_hex(&payload);
        produced.push((truth.file.clone(), payload, truth));
    }
    produced
}

type CorpusCache = BTreeMap<u64, BTreeMap<String, Vec<u8>>>;

pub fn corpus_payloads(seed: u64) -> BTreeMap<String, Vec<u8>> {
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<CorpusCache>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(BTreeMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(hit) = guard.get(&seed) {
            return hit.clone();
        }
    }
    let payloads = build_corpus_payloads(seed);
    if let Ok(mut guard) = cache.lock() {
        guard.insert(seed, payloads.clone());
    }
    payloads
}

fn build_corpus_payloads(seed: u64) -> BTreeMap<String, Vec<u8>> {
    let produced = build_all(seed);
    let mut counts: BTreeMap<String, i64> = BTreeMap::new();
    for t in INJECTION_TYPES {
        counts.insert((*t).to_string(), 0);
    }
    let mut injected = 0i64;
    for (_rel, _payload, truth) in &produced {
        if !truth.injections.is_empty() {
            injected += 1;
        }
        for mark in &truth.injections {
            let kind = mark
                .get("type")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            *counts.entry(kind).or_insert(0) += 1;
        }
    }

    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for (rel, payload, _truth) in &produced {
        files.insert(rel.clone(), payload.clone());
    }
    let mut docs: Vec<&Truth> = produced.iter().map(|(_, _, t)| t).collect();
    docs.sort_by(|a, b| a.doc_id.cmp(&b.doc_id));
    let gt = JsonValue::obj(vec![
        ("seed", JsonValue::int(seed as i64)),
        ("doc_count", JsonValue::int(produced.len() as i64)),
        (
            "documents",
            JsonValue::arr(docs.iter().map(|t| truth_json(t)).collect()),
        ),
    ]);
    files.insert("groundtruth.json".to_string(), dump_sorted(&gt));

    let mut inj_docs: Vec<JsonValue> = produced
        .iter()
        .map(|(_rel, _p, t)| {
            let mut types: Vec<String> = t
                .injections
                .iter()
                .map(|m| {
                    m.get("type")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string()
                })
                .collect();
            types.sort();
            JsonValue::obj(vec![
                ("doc_id", JsonValue::str(t.doc_id.clone())),
                ("file", JsonValue::str(t.file.clone())),
                ("sha256", JsonValue::str(t.sha256.clone())),
                ("clean", JsonValue::Bool(t.clean)),
                (
                    "injection_types",
                    JsonValue::arr(types.into_iter().map(JsonValue::str).collect()),
                ),
                (
                    "expected_non_pass",
                    JsonValue::arr(
                        t.expected_non_pass
                            .iter()
                            .map(|s| JsonValue::str(s.clone()))
                            .collect(),
                    ),
                ),
            ])
        })
        .collect();
    inj_docs.sort_by(|a, b| {
        let ka = a
            .get("doc_id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let kb = b
            .get("doc_id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        ka.cmp(&kb)
    });
    let inj = JsonValue::obj(vec![
        ("seed", JsonValue::int(seed as i64)),
        ("doc_count", JsonValue::int(produced.len() as i64)),
        (
            "clean_count",
            JsonValue::int(produced.len() as i64 - injected),
        ),
        ("injected_count", JsonValue::int(injected)),
        (
            "injection_counts",
            JsonValue::obj_owned(
                counts
                    .into_iter()
                    .map(|(k, v)| (k, JsonValue::int(v)))
                    .collect(),
            ),
        ),
        ("generator", JsonValue::str("sdc.synth v0")),
        ("documents", JsonValue::arr(inj_docs)),
    ]);
    files.insert("injections.json".to_string(), dump_sorted(&inj));
    files
}

pub fn generate_corpus(out_dir: &str, seed: u64) -> Res<JsonValue> {
    let dir = Path::new(out_dir);
    if dir.is_dir() {
        if let Ok(entries) = fs::read_dir(dir) {
            let mut names: Vec<String> = entries
                .filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            for name in names {
                let p = dir.join(&name);
                if name.ends_with(".json") && p.is_file() {
                    let _ = fs::remove_file(&p);
                } else if name == "docx" && p.is_dir() {
                    let _ = fs::remove_dir_all(&p);
                }
            }
        }
    }
    let _ = fs::create_dir_all(dir.join("docx"));
    let files = corpus_payloads(seed);
    for (rel, payload) in &files {
        let target = dir.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        let _ = fs::write(target, payload);
    }
    let raw = fs::read(dir.join("injections.json")).unwrap_or_default();
    let text = String::from_utf8_lossy(&raw).into_owned();
    organ_core::json::parse(&text).map_err(|e| SdcError::input(e.to_string()))
}

fn corpus_files(data_dir: &str) -> Vec<String> {
    let root = Path::new(data_dir).join("synth");
    let mut found: Vec<String> = Vec::new();
    fn walk(root: &Path, cur: &Path, out: &mut Vec<String>) {
        if let Ok(entries) = fs::read_dir(cur) {
            let mut names: Vec<String> = entries
                .filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            let mut dirs: Vec<String> = Vec::new();
            let mut files: Vec<String> = Vec::new();
            for name in names {
                let p = cur.join(&name);
                if p.is_dir() {
                    dirs.push(name);
                } else {
                    files.push(name);
                }
            }
            // Python os.walk yields current dir files first, then recurses into sorted dirs.
            for name in &files {
                let full = cur.join(name);
                let rel = full.strip_prefix(root).unwrap_or(&full);
                let s = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                out.push(s);
            }
            for d in dirs {
                walk(root, &cur.join(&d), out);
            }
        }
    }
    walk(&root, &root, &mut found);
    found.sort();
    found
}

pub fn compare_corpus(data_dir: &str, seed: Option<u64>) -> Vec<String> {
    let seed = seed.unwrap_or(DEFAULT_SEED);
    let root = Path::new(data_dir).join("synth");
    let expected = corpus_payloads(seed);
    let present: std::collections::BTreeSet<String> = corpus_files(data_dir).into_iter().collect();
    let wanted: std::collections::BTreeSet<String> = expected.keys().cloned().collect();
    let mut problems: Vec<String> = Vec::new();
    for missing in wanted.difference(&present) {
        problems.push(format!("缺失产物：synth/{}", missing));
    }
    for extra in present.difference(&wanted) {
        problems.push(format!(
            "语料目录有未登记文件（不得手改或手工添加）：synth/{}",
            extra
        ));
    }
    for rel in wanted.intersection(&present) {
        let path = root.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        let on_disk = fs::read(&path).unwrap_or_default();
        if on_disk != expected[rel] {
            problems.push(format!(
                "字节不一致：synth/{}（应由生成器重生成，不要手改）",
                rel
            ));
        }
    }
    problems
}
