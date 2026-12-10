//! 외부 양식 없이 문항 명세를 인쇄용 HWPX로 만든다.
//!
//! 객관식·단답형·서술형 문항, `$…$` LaTeX 수식, 문항당 그림 한 장, 상자 친 <보기>·지문,
//! 1단 또는 2단(제목은 1단) 배치를 지원한다. 풀이 칸은 빈 문단이 아니라 문항 블록 아래 여백으로 만든다.

use crate::{check, fix, model::Layout};
use hwpx_common::pkg::Entry;

#[path = "build_image.rs"]
mod build_image;
#[path = "suneung.rs"]
mod suneung;
use anyhow::{Context, Result, bail, ensure};
use build_image::Picture;
use hwpx_common::compose::{Piece, split_math};
use hwpx_common::equation::{self, EqSize};
use hwpx_common::{latex, mm, pkg::Hwpx, render, xml};
use rhwp::model::style::{Alignment, UnderlineType};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

pub const SCHEMA: &str = include_str!("../exam.schema.json");
const MAX_QUESTIONS: usize = 99;
const CHOICES: [char; 5] = ['①', '②', '③', '④', '⑤'];
const SECTION: &str = "Contents/section0.xml";
const HEADER: &str = "Contents/header.xml";
const MAX_SPACE_MM: f64 = 250.0;

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    title: Option<String>,
    top: Option<String>,
    period: Option<String>,
    subtitle: Option<String>,
    /// 수능형: 마지막 문항 뒤 '확인 사항' 상자에 넣을 글
    notice: Option<String>,
}

#[derive(Default, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
enum Kind {
    #[default]
    Choice,
    Short,
    Written,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Answer {
    Choice(usize),
    Text(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Part {
    text: String,
    space_mm: Option<f64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Question {
    #[serde(rename = "type", default)]
    kind: Kind,
    section: Option<String>,
    stem: String,
    passage: Option<String>,
    #[serde(default)]
    passage_box: bool,
    source: Option<String>,
    image: Option<PathBuf>,
    image_width_mm: Option<f64>,
    /// 선지마다 그림 한 장(그래프·사진 고르기). 선지 글은 생략할 수 있다.
    #[serde(default)]
    choice_images: Vec<PathBuf>,
    #[serde(default)]
    choices_layout: ChoicesLayout,
    #[serde(default)]
    bogi: Vec<String>,
    #[serde(default)]
    choices: Vec<String>,
    answer: Answer,
    #[serde(default)]
    parts: Vec<Part>,
    space_mm: Option<f64>,
    explanation: Option<String>,
    /// 오답 풀이(선지마다 한 줄). 정답지에만 들어간다.
    #[serde(default)]
    wrong: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum ChoicesLayout {
    Auto,
    Inline,
    Grid,
    #[default]
    List,
}

#[derive(Default, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
enum Style {
    #[default]
    Plain,
    Suneung,
}

/// 명세에 쓴 값. 쓰지 않은 값은 양식마다 다른 기본값으로 채운다.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RawLayout {
    style: Style,
    pic_width_mm: Option<f64>,
    gap_top_mm: Option<f64>,
    gap_bottom_mm: Option<f64>,
    columns: Option<u8>,
    column_gap_mm: Option<f64>,
    margin_mm: Option<f64>,
    font_pt: Option<f64>,
}

#[derive(Deserialize)]
#[serde(from = "RawLayout")]
struct LayoutSpec {
    style: Style,
    pic_width_mm: Option<f64>,
    gap_top_mm: f64,
    gap_bottom_mm: f64,
    columns: u8,
    column_gap_mm: f64,
    margin_mm: f64,
    font_pt: f64,
}

impl Default for LayoutSpec {
    fn default() -> Self {
        RawLayout::default().into()
    }
}

impl From<RawLayout> for LayoutSpec {
    fn from(r: RawLayout) -> Self {
        let suneung = r.style == Style::Suneung;
        let pick = |v: Option<f64>, plain: f64, csat: f64| v.unwrap_or(if suneung { csat } else { plain });
        Self {
            style: r.style,
            pic_width_mm: r.pic_width_mm.or(suneung.then_some(72.0)),
            gap_top_mm: r.gap_top_mm.unwrap_or(1.5),
            gap_bottom_mm: pick(r.gap_bottom_mm, 3.0, 6.0),
            columns: r.columns.unwrap_or(if suneung { 2 } else { 1 }),
            column_gap_mm: r.column_gap_mm.unwrap_or(8.0),
            margin_mm: pick(r.margin_mm, 20.0, 14.0),
            font_pt: pick(r.font_pt, 11.0, 10.0),
        }
    }
}

impl LayoutSpec {
    fn pic_width(&self) -> i64 {
        mm(self.pic_width_mm.unwrap_or(104.0).min(170.0))
    }

    fn base_unit(&self) -> u32 {
        (self.font_pt * 100.0).round() as u32
    }
}

impl Question {
    fn pic_width(&self, layout: &LayoutSpec) -> i64 {
        self.image_width_mm.map(|w| mm(w.min(170.0))).unwrap_or_else(|| layout.pic_width())
    }

    fn choice_count(&self) -> usize {
        self.choices.len().max(self.choice_images.len())
    }

    /// 학생용 문서에 들어가는 글(수식 포함)
    fn printed(&self) -> Vec<&str> {
        let mut v = vec![self.stem.as_str()];
        v.extend(self.section.as_deref());
        v.extend(self.passage.iter().flat_map(|p| p.lines()));
        v.extend(self.source.as_deref());
        v.extend(self.bogi.iter().map(String::as_str));
        v.extend(self.choices.iter().map(String::as_str));
        v.extend(self.parts.iter().map(|p| p.text.as_str()));
        v
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Replace {
    from: String,
    to: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Spec {
    #[serde(default)]
    header: Header,
    #[serde(default)]
    layout: LayoutSpec,
    /// 틀(--template)의 제목·머리말 글 바꾸기. 문항을 채우기 전에 틀에만 적용한다.
    #[serde(default)]
    replace: Vec<Replace>,
    questions: Vec<Question>,
}

#[derive(Serialize)]
struct SpecError {
    path: String,
    message: String,
}

/// `**` 구간마다 `$`가 짝을 이루는지, 수식 안 LaTeX 명령을 모두 아는지
fn math_problem(value: &str) -> Option<String> {
    for line in value.lines() {
        for seg in line.split("**") {
            if seg.replace("\\$", "").matches('$').count() % 2 != 0 {
                return Some("수식은 한 줄, 한 강조 구간 안에서 $…$로 닫아 주세요.".into());
            }
            for piece in split_math(seg) {
                if let Piece::Math(m) = piece {
                    if m.trim().is_empty() {
                        return Some("빈 수식($$)이 있습니다.".into());
                    }
                    let unknown = latex::to_hancom(&m).unknown;
                    if !unknown.is_empty() {
                        return Some(format!("모르는 LaTeX 명령: {}", unknown.join(", ")));
                    }
                }
            }
        }
    }
    None
}

fn parse(text: &str) -> Result<Spec, Vec<SpecError>> {
    let spec: Spec = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| vec![SpecError { path: "$".into(), message: e.to_string() }])?;
    let mut errors = Vec::new();
    let mut error = |path: String, message: &str| errors.push(SpecError { path, message: message.into() });
    let l = &spec.layout;
    for (path, value, min, max, message) in [
        ("pic_width_mm", l.pic_width_mm, 1.0, 170.0, "그림 폭은 1~170 mm로 지정하세요."),
        ("gap_top_mm", Some(l.gap_top_mm), 0.0, 30.0, "여백은 0~30 mm로 지정하세요."),
        ("gap_bottom_mm", Some(l.gap_bottom_mm), 0.0, 30.0, "여백은 0~30 mm로 지정하세요."),
        ("column_gap_mm", Some(l.column_gap_mm), 0.0, 30.0, "단 사이 간격은 0~30 mm로 지정하세요."),
        ("margin_mm", Some(l.margin_mm), 5.0, 40.0, "왼쪽·오른쪽 여백은 5~40 mm로 지정하세요."),
        ("font_pt", Some(l.font_pt), 8.0, 14.0, "본문 글자 크기는 8~14 pt로 지정하세요."),
    ] {
        if value.is_some_and(|v| !(min..=max).contains(&v)) {
            error(format!("layout.{path}"), message);
        }
    }
    if spec.header.notice.is_some() && l.style != Style::Suneung {
        error("header.notice".into(), "확인 사항 상자는 layout.style이 suneung일 때만 씁니다.");
    }
    if !(1..=2).contains(&l.columns) {
        error("layout.columns".into(), "단 수는 1 또는 2입니다.");
    }
    let mut text_fields = Vec::new();
    for (key, value) in [
        ("title", &spec.header.title),
        ("top", &spec.header.top),
        ("period", &spec.header.period),
        ("subtitle", &spec.header.subtitle),
        ("notice", &spec.header.notice),
    ] {
        if let Some(v) = value {
            text_fields.push((format!("header.{key}"), v, false));
        }
    }
    for (i, r) in spec.replace.iter().enumerate() {
        if r.from.trim().is_empty() {
            error(format!("replace[{i}].from"), "바꿀 글자를 쓰세요.");
        }
        if r.from.contains(['\n', '\r']) || r.to.contains(['\n', '\r']) {
            error(format!("replace[{i}]"), "바꿀 글은 한 줄이어야 합니다.");
        }
    }
    if !(1..=MAX_QUESTIONS).contains(&spec.questions.len()) {
        error("questions".into(), "문항은 1~99개여야 합니다.");
    }
    for (i, q) in spec.questions.iter().enumerate() {
        let path = format!("questions[{i}]");
        text_fields.push((format!("{path}.stem"), &q.stem, false));
        for (key, value, multiline) in [
            ("section", &q.section, false),
            ("passage", &q.passage, true),
            ("source", &q.source, false),
            ("explanation", &q.explanation, true),
        ] {
            if let Some(v) = value {
                text_fields.push((format!("{path}.{key}"), v, multiline));
            }
        }
        for (key, value, max) in [("image_width_mm", q.image_width_mm, 170.0), ("space_mm", q.space_mm, MAX_SPACE_MM)] {
            if value.is_some_and(|v| !(0.0..=max).contains(&v) || (key == "image_width_mm" && v < 1.0)) {
                error(format!("{path}.{key}"), "범위를 벗어난 값입니다(그림 폭 1~170 mm, 풀이 칸 0~250 mm).");
            }
        }
        match (q.kind, &q.answer) {
            (Kind::Choice, Answer::Choice(n)) => {
                if !(2..=CHOICES.len()).contains(&q.choice_count()) {
                    error(format!("{path}.choices"), "선지는 2~5개여야 합니다.");
                }
                if !q.choices.is_empty() && !q.choice_images.is_empty() && q.choices.len() != q.choice_images.len() {
                    error(format!("{path}.choice_images"), "선지 글과 선지 그림의 수가 같아야 합니다.");
                }
                if !(1..=q.choice_count()).contains(n) {
                    error(format!("{path}.answer"), "정답은 첫 선지를 1로 세는 선지 번호여야 합니다.");
                }
                if !q.parts.is_empty() {
                    error(format!("{path}.parts"), "객관식에는 하위 물음(parts)을 쓸 수 없습니다.");
                }
            }
            (Kind::Choice, Answer::Text(_)) => {
                error(format!("{path}.answer"), "객관식 정답은 선지 번호(정수)입니다.");
            }
            (_, Answer::Choice(_)) => {
                error(format!("{path}.answer"), "단답형·서술형 정답은 글(문자열)로 씁니다.");
            }
            (_, Answer::Text(t)) => text_fields.push((format!("{path}.answer"), t, true)),
        }
        if q.kind != Kind::Choice && q.choice_count() > 0 {
            error(format!("{path}.choices"), "단답형·서술형에는 선지를 쓰지 않습니다.");
        }
        for (j, c) in q.choices.iter().enumerate() {
            let field = format!("{path}.choices[{j}]");
            if c.trim_start().starts_with(CHOICES) {
                error(field.clone(), "선지 번호(①~⑤)는 자동으로 붙습니다.");
            }
            if q.choices[..j].iter().any(|p| p.trim() == c.trim()) {
                error(field.clone(), "앞선 선지와 내용이 같습니다.");
            }
            text_fields.push((field, c, false));
        }
        for (j, v) in q.wrong.iter().enumerate() {
            text_fields.push((format!("{path}.wrong[{j}]"), v, false));
        }
        for (j, v) in q.bogi.iter().enumerate() {
            text_fields.push((format!("{path}.bogi[{j}]"), v, false));
        }
        for (j, p) in q.parts.iter().enumerate() {
            text_fields.push((format!("{path}.parts[{j}].text"), &p.text, false));
            if p.space_mm.is_some_and(|v| !(0.0..=MAX_SPACE_MM).contains(&v)) {
                error(format!("{path}.parts[{j}].space_mm"), "풀이 칸은 0~250 mm로 지정하세요.");
            }
        }
    }
    for (path, value, multiline) in text_fields {
        let key_only = path.ends_with(".explanation") || path.ends_with(".answer") || path.contains(".wrong[");
        // 수능형은 정답지도 한글 문서로 만들므로 풀이의 수식까지 확인한다
        let typeset = !key_only || spec.layout.style == Style::Suneung;
        if value.trim().is_empty() {
            error(path, "빈 문자열은 쓸 수 없습니다. 선택 항목은 생략하세요.");
        } else if !multiline && value.contains(['\n', '\r']) {
            error(path, "이 항목은 한 줄로 입력하세요.");
        } else if value.chars().any(|c| {
            !matches!(c, '\n' | '\r' | '\u{0020}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
        }) {
            error(path, "탭이나 XML에서 사용할 수 없는 제어 문자가 들어 있습니다.");
        } else if !key_only
            && value.lines().any(|line| {
                line.matches("**").count() % 2 != 0 || line.split("**").skip(1).step_by(2).any(|t| t.trim().is_empty())
            })
        {
            error(path, "강조할 글자를 한 줄 안에서 **…**로 감싸 주세요.");
        } else if typeset && let Some(message) = math_problem(value) {
            error(path, &message);
        }
    }
    if errors.is_empty() { Ok(spec) } else { Err(errors) }
}

/// 학생용 문서의 수식 LaTeX(겹침 없이, 나온 순서)
fn math_sources(spec: &Spec) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for q in &spec.questions {
        for text in q.printed() {
            for seg in text.split("**") {
                for piece in split_math(seg) {
                    if let Piece::Math(m) = piece
                        && !out.contains(&m)
                    {
                        out.push(m);
                    }
                }
            }
        }
    }
    out
}

/// rhwp로 어림한 수식 크기
fn estimate_sizes(spec: &Spec, unit: u32) -> HashMap<String, EqSize> {
    math_sources(spec)
        .into_iter()
        .map(|m| {
            let size = equation::estimate(&latex::to_hancom(&m).script, unit);
            (m, size)
        })
        .collect()
}

struct Styles {
    base: usize,
    bold: usize,
    emphasis: usize,
    title: usize,
    center: usize,
    student: usize,
    /// 풀이 칸(문단 아래 간격, HWPUNIT) → 문단 모양 id
    space: HashMap<i64, usize>,
    /// 문항 번호 글자, 발문 글자, 발문 문단(틀에서는 내어쓰기), 그 밖의 본문 문단
    number: usize,
    stem: usize,
    stem_para: usize,
    plain: usize,
    suneung: Option<suneung::Shapes>,
}

/// 틀 문서에서 가져온 바탕: 문항 앞(구역 정의·제목·머리말)과 뒤(확인 사항 등)
struct Frame {
    pkg: Hwpx,
    styles: Styles,
    head: String,
    tail: String,
    layout: Layout,
    unit: u32,
    next_id: u64,
    findings: Vec<check::Finding>,
    /// 틀의 첫 문항 문단 머리에 있던 단 정의(예: 제목 1단 → 문항 2단). 새 첫 문항에 다시 붙인다.
    column_ctrl: Option<String>,
}

/// 문단의 직속(중첩 아님) 단 정의 컨트롤 `<hp:ctrl><hp:colPr …>…</hp:ctrl>`.
fn direct_column_ctrl(p: &str) -> Option<String> {
    let mut i = 0;
    while let Some(off) = p[i..].find("<hp:ctrl>") {
        let st = i + off;
        let end = xml::element_end(p, st, "hp:ctrl")?;
        let before = &p[..st];
        let nested = before.matches("<hp:subList").count() > before.matches("</hp:subList>").count();
        let ctrl = &p[st..end];
        if !nested && ctrl.contains("<hp:colPr ") {
            return Some(ctrl.to_string());
        }
        i = end;
    }
    None
}

/// 문단의 직속 글(표·글상자 안 글은 그대로)만 지운다.
fn clear_direct_text(p: &str) -> String {
    let re = regex::Regex::new(r"(?s)<hp:t(?:\s[^>]*[^/>])?>.*?</hp:t>").unwrap();
    let mut out = String::with_capacity(p.len());
    let mut last = 0;
    for m in re.find_iter(p) {
        let before = &p[..m.start()];
        let nested = before.matches("<hp:subList").count() > before.matches("</hp:subList>").count();
        out.push_str(&p[last..m.start()]);
        out.push_str(if nested { m.as_str() } else { "<hp:t/>" });
        last = m.end();
    }
    out.push_str(&p[last..]);
    out
}

/// 틀 시험지를 바탕으로: 첫 문단(구역 정의·머리말·꼬리말·첫 쪽 제목)과 꼬리(확인 사항)는 두고
/// 문항은 모두 뺀다. 번호·발문 글자와 발문 문단 모양은 틀의 문항에서 읽는다.
fn template_frame(mut pkg: Hwpx, replace: &[Replace], spaces: &[i64]) -> Result<Frame> {
    use crate::answer::{add_item, char_heights, drop_unused_images, item_xml, set_id};
    ensure!(pkg.section_names().len() == 1, "구역이 하나인 시험지 틀만 지원합니다.");
    let (sec, _) = crate::page::split_floating(&pkg.text(SECTION)?);
    pkg.set_text(SECTION, sec);
    // 틀의 쪽수(예: 1/4)는 옛 시험지 기준이라 새 시험지 전체 쪽수 자동 번호로 바꾼다
    let pages: Vec<String> = pkg
        .entries
        .iter()
        .filter(|e| e.name.starts_with("Contents/masterpage") || e.name.starts_with("Contents/section"))
        .map(|e| e.name.clone())
        .collect();
    for name in pages {
        let (x, n) = crate::page::total_pages(&pkg.text(&name)?);
        if n > 0 {
            pkg.set_text(&name, x);
        }
    }
    let mut findings = Vec::new();
    if !replace.is_empty() {
        let pairs: Vec<(String, String)> = replace.iter().map(|r| (r.from.clone(), r.to.clone())).collect();
        for r in hwpx_common::replace::replace(&mut pkg, &pairs)? {
            if r.replaced == 0 || !r.missed.is_empty() {
                findings.push(check::Finding {
                    code: "L19",
                    level: "warn",
                    question: None,
                    message: format!(
                        "틀에서 '{}'를 {}곳 바꿨고, 글자 모양 경계에 걸려 못 바꾼 곳이 {}곳입니다.",
                        r.from,
                        r.replaced,
                        r.missed.len()
                    ),
                });
            }
        }
    }
    let sec = pkg.text(SECTION)?;
    let exam = crate::model::Exam::read(&sec);
    let paras = &exam.paras;
    let first = paras.first().context("틀 문서에 문단이 없습니다.")?;
    ensure!(first.anchor, "틀의 첫 문단에 구역 정의가 없습니다.");
    ensure!(!exam.blocks.is_empty(), "틀에서 문항 번호(예: '1.')로 시작하는 문단을 찾지 못했습니다.");
    let first_question = &paras[exam.blocks[0].first];
    let head = if first_question.start == first.start {
        ensure!(!first_question.wrapped, "첫 문단의 구역 정의와 문항 블록을 분리한 틀을 사용하세요.");
        format!("{}{}", &sec[..first.start], xml::strip_linesegs(&clear_direct_text(&sec[first.start..first.end])))
    } else {
        xml::strip_linesegs(&sec[..first_question.start])
    };
    let tail = match paras.get(exam.tail_start) {
        Some(p) => sec[p.start..].to_string(),
        None => sec[paras.last().unwrap().end..].to_string(),
    };
    // 제목은 1단·문항은 2단처럼 첫 문항 문단에 단 정의가 있으면 새 첫 문항으로 옮긴다
    let column_ctrl = (!first_question.anchor && first_question.top_colpr)
        .then(|| direct_column_ctrl(&sec[first_question.start..first_question.end]))
        .flatten();

    // 번호·발문 모양: 구역 정의 문단이 아닌 첫 문항 문단(없으면 첫 문항 문단)
    let stem_para =
        exam.blocks.iter().map(|b| &paras[b.first]).find(|p| !p.anchor).unwrap_or(&paras[exam.blocks[0].first]);
    let stem_xml = &sec[stem_para.start..stem_para.end];
    let stem_xml = if stem_para.wrapped {
        // 블록 표 안에서 번호로 시작하는 문단(앞의 구역 이름 상자는 건너뜀)
        let (s, e) = crate::model::wrapped_stem(stem_xml).context("틀 문항 표 안에서 번호 문단을 찾지 못했습니다.")?;
        &stem_xml[s..e]
    } else {
        stem_xml
    };
    let direct = xml::strip_nested(stem_xml);
    let run_re = regex::Regex::new(r#"(?s)<hp:run charPrIDRef="(\d+)"[^>]*>(.*?)</hp:run>"#).unwrap();
    let mut number = None;
    let mut stem = None;
    for c in run_re.captures_iter(&direct) {
        let text = xml::text_of(&format!("<hp:p>{}</hp:p>", &c[2]), true);
        if text.trim().is_empty() {
            continue;
        }
        if number.is_none() {
            number = Some(c[1].to_string());
            if text
                .trim_start()
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .trim_start_matches('.')
                .trim()
                .is_empty()
            {
                continue; // 번호만 든 글자 모양
            }
        }
        stem = Some(c[1].to_string());
        break;
    }
    let number = number.context("틀 문항의 번호 글자 모양을 찾지 못했습니다.")?;
    let stem = stem.unwrap_or_else(|| number.clone());
    let para_id = xml::attr(&stem_xml[..stem_xml.find('>').unwrap_or(0)], "paraPrIDRef").unwrap_or("0").to_string();

    let mut header = pkg.text(HEADER)?;
    let unit = char_heights(&header).get(&stem).copied().filter(|&h| h > 0).unwrap_or(1000) as u32;
    let text_xml = item_xml(&header, "hh:charPr", &stem).context("발문 글자 모양")?;
    let bold_xml = if text_xml.contains("<hh:bold/>") {
        text_xml.clone()
    } else if let Some(p) = text_xml.find("<hh:underline") {
        format!("{}<hh:bold/>{}", &text_xml[..p], &text_xml[p..])
    } else {
        text_xml.replace("</hh:charPr>", "<hh:bold/></hh:charPr>")
    };
    let bold = add_item(&mut header, "hh:charProperties", "hh:charPr", |id| set_id(&bold_xml, id))?;
    let emphasis_xml = regex::Regex::new(r#"<hh:underline type="\w+""#)
        .unwrap()
        .replace(&bold_xml, r#"<hh:underline type="BOTTOM""#)
        .into_owned();
    let emphasis = add_item(&mut header, "hh:charProperties", "hh:charPr", |id| set_id(&emphasis_xml, id))?;
    let para_xml = item_xml(&header, "hh:paraPr", &para_id).context("발문 문단 모양")?;
    let flat = regex::Regex::new(r#"<hc:(intent|left|prev|next) value="-?\d+""#)
        .unwrap()
        .replace_all(&para_xml, r#"<hc:$1 value="0""#)
        .into_owned();
    let plain = add_item(&mut header, "hh:paraProperties", "hh:paraPr", |id| set_id(&flat, id))?;
    let centered =
        regex::Regex::new(r#"horizontal="\w+""#).unwrap().replace(&flat, r#"horizontal="CENTER""#).into_owned();
    let center = add_item(&mut header, "hh:paraProperties", "hh:paraPr", |id| set_id(&centered, id))?;
    let mut space = HashMap::new();
    let after = regex::Regex::new(r#"<hc:next value="0""#).unwrap();
    for &v in spaces {
        if v > 0 && !space.contains_key(&v) {
            // HwpUnitChar 기록(case)은 HWPUNIT 그대로, 옛 기록(default)은 두 배
            let mut k = 0;
            let x = after
                .replace_all(&flat, |_: &regex::Captures| {
                    k += 1;
                    format!(r#"<hc:next value="{}""#, if k == 1 { v } else { v * 2 })
                })
                .into_owned();
            let id = add_item(&mut header, "hh:paraProperties", "hh:paraPr", |id| set_id(&x, id))?;
            space.insert(v, id.parse()?);
        }
    }
    pkg.set_text(HEADER, header);
    let next_id = regex::Regex::new(r#"<hp:(?:tbl|pic|rect|equation|container|ellipse|line) id="(\d+)""#)
        .unwrap()
        .captures_iter(&sec)
        .filter_map(|c| c[1].parse::<u64>().ok())
        .max()
        .unwrap_or(1_920_000_000)
        .max(1_920_000_000);
    let layout = Layout::read(&sec);
    // 바탕에 문항을 넣기 전 빈 바탕으로 둔다(옛 문항 그림은 이때 빠진다)
    pkg.set_text(SECTION, format!("{head}{tail}"));
    drop_unused_images(&mut pkg)?;
    pkg.entries.retain(|e| !e.name.starts_with("Preview/"));
    let n = |s: &str| s.parse::<usize>().unwrap_or(0);
    let stem_id = n(&stem);
    let styles = Styles {
        base: stem_id,
        bold: n(&bold),
        emphasis: n(&emphasis),
        title: n(&bold),
        center: n(&center),
        student: n(&center),
        space,
        number: n(&number),
        stem: stem_id,
        stem_para: n(&para_id),
        plain: n(&plain),
        suneung: None,
    };
    Ok(Frame { pkg, styles, head, tail, layout, unit, next_id, findings, column_ctrl })
}

/// rhwp 문단 간격 값 1이 한글에서 차지하는 HWPUNIT의 역수(HwpUnitChar 기록이 절반으로 저장된다)
const SPACING_SCALE: i64 = 2;

/// 문단 아래 간격으로 만드는 풀이 칸. 단 끝에서는 한글이 간격을 잘라 내므로 문항이 다음 단으로
/// 밀리지 않는다(표 바깥 여백으로 만들면 여백까지 들어갈 자리가 없을 때 문항이 통째로 밀린다).
fn template(layout: &LayoutSpec, spaces: &[i64]) -> Result<(Hwpx, Styles)> {
    // rhwp에 내장된 빈 한글 문서의 글꼴·기본 문서 설정을 사용한다.
    let mut core = rhwp::DocumentCore::new_empty();
    core.create_blank_document_native().map_err(|e| anyhow::anyhow!("내장 빈 문서를 열지 못함: {e:?}"))?;
    let doc = core.document_mut();
    let page = &mut doc.sections[0].section_def.page_def;
    page.margin_left = mm(layout.margin_mm) as _;
    page.margin_right = mm(layout.margin_mm) as _;
    let doc_info = &mut doc.doc_info;
    let base = doc_info.char_shapes.len();
    let mut normal = doc_info.char_shapes[0].clone();
    normal.base_size = layout.base_unit() as _;
    let bold = rhwp::model::style::CharShape { bold: true, ..normal.clone() };
    let emphasis = rhwp::model::style::CharShape { underline_type: UnderlineType::Bottom, ..bold.clone() };
    let title = rhwp::model::style::CharShape { base_size: 2200, ..bold.clone() };
    doc_info.char_shapes.extend([normal.clone(), bold, emphasis, title]);
    let center = doc_info.para_shapes.len();
    let centered = rhwp::model::style::ParaShape { alignment: Alignment::Center, ..doc_info.para_shapes[0].clone() };
    let student = rhwp::model::style::ParaShape { spacing_before: 700, spacing_after: 2800, ..centered.clone() };
    let plain = doc_info.para_shapes[0].clone();
    doc_info.para_shapes.extend([centered, student]);
    let mut space = HashMap::new();
    for &v in spaces {
        if v > 0 && !space.contains_key(&v) {
            space.insert(v, doc_info.para_shapes.len());
            let spacing_after = (v * SPACING_SCALE).min(i64::from(i32::MAX)) as i32;
            doc_info.para_shapes.push(rhwp::model::style::ParaShape { spacing_after, ..plain.clone() });
        }
    }
    let suneung = (layout.style == Style::Suneung).then(|| suneung::prepare(doc, &normal));
    let styles = Styles {
        base,
        bold: base + 1,
        emphasis: base + 2,
        title: base + 3,
        center,
        student: center + 1,
        space,
        number: suneung.as_ref().map_or(base + 1, |s| s.number),
        stem: if suneung.is_some() { base } else { base + 1 },
        stem_para: 0,
        plain: 0,
        suneung,
    };
    let bytes = rhwp::serializer::hwpx::serialize_hwpx(doc)
        .map_err(|e| anyhow::anyhow!("내장 빈 문서를 HWPX로 만들지 못함: {e:?}"))?;
    Ok((Hwpx::from_bytes(&bytes)?, styles))
}

/// 네 변이 가는 실선이고 채우기 없는 borderFill id. 없으면 만든다.
fn solid_fill(header: &mut String) -> String {
    let re = regex::Regex::new(r#"(?s)<hh:borderFill id="(\d+)".*?</hh:borderFill>"#).unwrap();
    let mut max_id = 0u32;
    for c in re.captures_iter(header) {
        max_id = max_id.max(c[1].parse().unwrap_or(0));
        let b = &c[0];
        if ["left", "right", "top", "bottom"]
            .iter()
            .all(|side| b.contains(&format!(r#"<hh:{side}Border type="SOLID" width="0.12 mm""#)))
            && !b.contains("fillBrush")
        {
            return c[1].to_string();
        }
    }
    let id = max_id + 1;
    let line = |side: &str| format!(r##"<hh:{side}Border type="SOLID" width="0.12 mm" color="#000000"/>"##);
    let new = format!(
        r##"<hh:borderFill id="{id}" threeD="0" shadow="0" centerLine="NONE" breakCellSeparateLine="0"><hh:slash type="NONE" Crooked="0" isCounter="0"/><hh:backSlash type="NONE" Crooked="0" isCounter="0"/>{}{}{}{}<hh:diagonal type="SOLID" width="0.1 mm" color="#000000"/></hh:borderFill>"##,
        line("left"),
        line("right"),
        line("top"),
        line("bottom")
    );
    if let Some(p) = header.find("</hh:borderFills>") {
        header.insert_str(p, &new);
        let cnt = regex::Regex::new(r#"<hh:borderFills itemCnt="(\d+)""#).unwrap();
        *header = cnt
            .replace(header, |c: &regex::Captures| {
                format!("<hh:borderFills itemCnt=\"{}\"", c[1].parse::<u32>().unwrap_or(0) + 1)
            })
            .into_owned();
    }
    id.to_string()
}

/// 글과 수식을 문단·표로 만든다. 개체 id는 겹치지 않게 차례로 붙인다.
struct Ink<'a> {
    s: &'a Styles,
    eqs: &'a HashMap<String, EqSize>,
    unit: u32,
    next: u64,
}

impl Ink<'_> {
    fn id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn runs(&mut self, text: &str, char_pr: usize, emphasis: usize) -> String {
        let mut out = String::new();
        for (i, seg) in text.split("**").enumerate().filter(|(_, t)| !t.is_empty()) {
            let shape = if i % 2 == 0 { char_pr } else { emphasis };
            let mut run = String::new();
            let mut ends_with_math = false;
            for piece in split_math(seg) {
                match piece {
                    Piece::Text(t) => {
                        write!(run, "<hp:t>{}</hp:t>", xml::escape(&t)).unwrap();
                        ends_with_math = false;
                    }
                    Piece::Math(m) => {
                        let script = latex::to_hancom(&m).script;
                        let size = self.eqs.get(&m).copied().unwrap_or_else(|| equation::estimate(&script, self.unit));
                        let id = self.id();
                        run.push_str(&equation::xml(id, id, &script, self.unit, size, equation::DEFAULT_FONT));
                        ends_with_math = true;
                    }
                }
            }
            if ends_with_math {
                run.push_str("<hp:t/>");
            }
            write!(out, r#"<hp:run charPrIDRef="{shape}">{run}</hp:run>"#).unwrap();
        }
        out
    }

    fn para(&mut self, text: &str, para: usize, char_pr: usize) -> String {
        let emphasis = self.s.emphasis;
        format!(
            r#"<hp:p id="2147483648" paraPrIDRef="{para}" styleIDRef="0" pageBreak="0" columnBreak="0" merged="0">{}</hp:p>"#,
            self.runs(text, char_pr, emphasis)
        )
    }

    /// 글자처럼 놓인 표 하나를 담은 문단. `rows`는 칸마다 문단 XML.
    #[allow(clippy::too_many_arguments)]
    fn table(
        &mut self,
        para: usize,
        rows: &[Vec<String>],
        widths: &[i64],
        bf: &str,
        pad: (i64, i64),
        out_margin: (i64, i64),
        cell_h: i64,
    ) -> String {
        let id = self.id();
        let w: i64 = widths.iter().sum();
        let h = cell_h * rows.len() as i64;
        let charpr = self.s.base;
        let (pad_x, pad_y) = pad;
        let (top, bottom) = out_margin;
        let mut trs = String::new();
        for (r, row) in rows.iter().enumerate() {
            trs.push_str("<hp:tr>");
            for (c, inner) in row.iter().enumerate() {
                let cw = widths[c];
                write!(
                    trs,
                    r#"<hp:tc name="" header="0" hasMargin="1" protect="0" editable="0" dirty="1" borderFillIDRef="{bf}"><hp:subList id="" textDirection="HORIZONTAL" lineWrap="BREAK" vertAlign="CENTER" linkListIDRef="0" linkListNextIDRef="0" textWidth="0" textHeight="0" hasTextRef="0" hasNumRef="0">{inner}</hp:subList><hp:cellAddr colAddr="{c}" rowAddr="{r}"/><hp:cellSpan colSpan="1" rowSpan="1"/><hp:cellSz width="{cw}" height="{cell_h}"/><hp:cellMargin left="{pad_x}" right="{pad_x}" top="{pad_y}" bottom="{pad_y}"/></hp:tc>"#
                )
                .unwrap();
            }
            trs.push_str("</hp:tr>");
        }
        format!(
            r#"<hp:p id="2147483648" paraPrIDRef="{para}" styleIDRef="0" pageBreak="0" columnBreak="0" merged="0"><hp:run charPrIDRef="{charpr}"><hp:tbl id="{id}" zOrder="{id}" numberingType="TABLE" textWrap="TOP_AND_BOTTOM" textFlow="BOTH_SIDES" lock="0" dropcapstyle="None" pageBreak="CELL" repeatHeader="0" rowCnt="{rc}" colCnt="{cc}" cellSpacing="0" borderFillIDRef="{bf}" noAdjust="0"><hp:sz width="{w}" widthRelTo="ABSOLUTE" height="{h}" heightRelTo="ABSOLUTE" protect="0"/><hp:pos treatAsChar="1" affectLSpacing="0" flowWithText="1" allowOverlap="0" holdAnchorAndSO="0" vertRelTo="PARA" horzRelTo="COLUMN" vertAlign="TOP" horzAlign="LEFT" vertOffset="0" horzOffset="0"/><hp:outMargin left="0" right="0" top="{top}" bottom="{bottom}"/><hp:inMargin left="{pad_x}" right="{pad_x}" top="{pad_y}" bottom="{pad_y}"/>{trs}</hp:tbl><hp:t/></hp:run></hp:p>"#,
            rc = rows.len(),
            cc = widths.len(),
        )
    }
}

/// 한 줄에 놓였을 때의 폭 어림(HWPUNIT). 한글·기호는 전각, 영문·숫자·공백은 반각, 수식은 잰 폭.
fn text_width(text: &str, eqs: &HashMap<String, EqSize>, unit: u32) -> i64 {
    let unit = i64::from(unit);
    let mut w = 0;
    for piece in split_math(&text.replace("**", "")) {
        match piece {
            Piece::Text(t) => {
                w += t.chars().map(|c| if c.is_ascii() { unit * 11 / 20 } else { unit }).sum::<i64>();
            }
            Piece::Math(m) => {
                w += eqs.get(&m).map(|s| s.width + 112).unwrap_or_else(|| m.chars().count() as i64 * unit / 2);
            }
        }
    }
    w
}

fn answer_spaces(spec: &Spec) -> Vec<i64> {
    spec.questions
        .iter()
        .flat_map(|q| q.space_mm.iter().chain(q.parts.iter().filter_map(|p| p.space_mm.as_ref())))
        .map(|&v| mm(v))
        .collect()
}

fn generate(
    spec: &Spec,
    mut pictures: Vec<Option<Picture>>,
    mut choice_pictures: Vec<Vec<Picture>>,
    eqs: &HashMap<String, EqSize>,
    frame: Option<Frame>,
) -> Result<(Hwpx, Vec<check::Finding>)> {
    let two = frame.is_none() && spec.layout.columns == 2;
    let custom = frame.is_some();
    let Frame { mut pkg, styles: s, head: mut sec, tail, mut layout, unit, next_id, mut findings, column_ctrl } =
        match frame {
            Some(frame) => frame,
            None => {
                let (pkg, styles) = template(&spec.layout, &answer_spaces(spec))?;
                let blank = pkg.text(SECTION)?;
                let paras = xml::top_level_paras(&blank);
                let &(first, first_end) = paras.first().context("내장 문서에 구역 정의 문단이 없습니다.")?;
                Frame {
                    pkg,
                    styles,
                    head: format!("{}{}", &blank[..first], xml::strip_linesegs(&blank[first..first_end])),
                    tail: blank[paras.last().unwrap().1..].to_string(),
                    layout: Layout::read(&blank),
                    unit: spec.layout.base_unit(),
                    next_id: 1_920_000_000,
                    findings: Vec::new(),
                    column_ctrl: None,
                }
            }
        };
    let mut header = pkg.text(HEADER)?;
    let border = fix::borderless_fill(&mut header);
    let solid = solid_fill(&mut header);
    let rule = match &s.suneung {
        Some(_) => {
            // 낱말 중간에서 줄이 갈리지 않게 한다. 한글 2022는 이름과 달리 BREAK_WORD일 때 어절 단위로 줄을 나눈다.
            header = header.replace(r#"breakNonLatinWord="KEEP_WORD""#, r#"breakNonLatinWord="BREAK_WORD""#);
            crate::answer::add_item(&mut header, "hh:borderFills", "hh:borderFill", |id| {
                suneung::border(id, [None, None, None, Some("0.4")])
            })?
        }
        None => String::new(),
    };
    pkg.set_text(HEADER, header);
    let col_gap = mm(spec.layout.column_gap_mm);
    if two {
        layout.cols = 2;
        layout.col_gap = col_gap;
        layout.col_w = (layout.page_w - 2 * mm(spec.layout.margin_mm) - col_gap) / 2;
    }
    let mut ink = Ink { s: &s, eqs, unit, next: next_id };
    if let Some(shapes) = &s.suneung {
        let h = &spec.header;
        let (start, _) = *xml::top_level_paras(&sec).first().context("내장 문서에 구역 정의 문단이 없습니다.")?;
        let heading = suneung::Heading {
            shapes,
            center: s.center,
            plain: s.plain,
            none: &border,
            solid: &solid,
            rule: &rule,
            top: h.top.as_deref(),
            title: h.title.as_deref().unwrap_or("학습 확인 문제"),
            subtitle: h.subtitle.as_deref(),
            period: h.period.as_deref(),
            width: layout.page_w - 2 * mm(spec.layout.margin_mm),
            next_id: ink.next,
        };
        let (first, next) = heading.apply(&sec[start..], spec.layout.columns, col_gap, s.base);
        sec.truncate(start);
        sec.push_str(&first);
        ink.next = next;
    } else if !custom {
        let h = &spec.header;
        let top = [h.top.as_deref(), h.period.as_deref()].into_iter().flatten().collect::<Vec<_>>().join("   |   ");
        if !top.is_empty() {
            sec.push_str(&ink.para(&top, s.center, s.base));
        }
        sec.push_str(&ink.para(h.title.as_deref().unwrap_or("학습 확인 문제"), s.center, s.title));
        if let Some(subtitle) = &h.subtitle {
            sec.push_str(&ink.para(subtitle, s.center, s.base));
        }
        let total = spec.questions.len();
        sec.push_str(&ink.para(
            &format!("학년 ______    반 ______    번호 ______    이름 ______________    |    총 {total}문항"),
            s.student,
            s.base,
        ));
    }
    // 2단: 첫 문항 문단 머리에 새 단 정의를 둔다(제목은 1단으로 남는다).
    let mut column_ctrl = (two && s.suneung.is_none())
        .then(|| {
            format!(
                r##"<hp:ctrl><hp:colPr id="" type="NEWSPAPER" layout="LEFT" colCount="2" sameSz="1" sameGap="{col_gap}"><hp:colLine type="SOLID" width="0.12 mm" color="#000000"/></hp:colPr></hp:ctrl>"##
            )
        })
        .or(column_ctrl);
    if custom {
        // 틀 머리글의 '총 N문항'을 새 문항 수로
        let total = spec.questions.len();
        sec = regex::Regex::new(r"총\s*\d+\s*문항").unwrap().replace_all(&sec, format!("총 {total}문항")).into_owned();
    }
    let mut manifest = String::new();
    let base_ref = s.base.to_string();
    let line_h = i64::from(unit) * 16 / 10;
    // 글 폭과 기본 줄 간격으로 문항 높이를 가늠한다(줄 끝 낱말 넘김 몫으로 한 글자를 남긴다).
    let lines_in = |text: &str, w: i64| {
        let usable = (w - i64::from(unit)).max(i64::from(unit));
        (text_width(text, eqs, unit) + usable - 1).div_euclid(usable).max(1)
    };
    let box_pad = (mm(2.0), mm(1.5));
    let box_margin = (mm(1.5), mm(1.5));
    let col_w = layout.col_w;
    let space_para = s.space.clone();
    let mut emit = |sec: &mut String, inner: &str, gap: (i64, i64), space: i64, id: u64| {
        let mut wrapped = fix::wrap_question(inner, col_w, gap, &border, &base_ref, id, id);
        if let Some(para) = space_para.get(&space) {
            wrapped = wrapped.replacen(r#"paraPrIDRef="0""#, &format!(r#"paraPrIDRef="{para}""#), 1);
        }
        if let Some(ctrl) = column_ctrl.take() {
            let run = wrapped.find("<hp:run ").unwrap();
            let gt = wrapped[run..].find('>').unwrap() + run + 1;
            wrapped.insert_str(gt, &ctrl);
        }
        sec.push_str(&wrapped);
    };
    for (i, q) in spec.questions.iter().enumerate() {
        let number = i + 1;
        let mut inner = String::new();
        let mut height = 0i64;
        if let Some(section) = &q.section {
            let label = ink.para(section.trim(), s.center, s.bold);
            let w = text_width(section, eqs, unit) * 13 / 10 + 4 * i64::from(unit);
            inner.push_str(&ink.table(
                0,
                &[vec![label]],
                &[w.min(col_w)],
                &solid,
                (mm(1.0), mm(0.8)),
                (0, mm(2.0)),
                line_h,
            ));
            height += line_h + mm(3.6);
        }
        let stem = format!("{number}. {}", q.stem.trim());
        height += lines_in(&stem, col_w) * line_h;
        if custom || s.suneung.is_some() {
            let mut p = ink.para(q.stem.trim(), s.stem_para, s.stem);
            let pos = p.find('>').unwrap() + 1;
            p.insert_str(pos, &ink.runs(&format!("{number}. "), s.number, s.emphasis));
            inner.push_str(&p);
        } else {
            inner.push_str(&ink.para(&stem, s.stem_para, s.stem));
        }
        let boxed = |ink: &mut Ink, lines: &[String], title: Option<&str>| -> (String, i64) {
            let inner_w = col_w - 2 * box_pad.0;
            let mut body = String::new();
            let mut h = 2 * box_pad.1 + box_margin.0 + box_margin.1;
            if let Some(t) = title {
                body.push_str(&ink.para(t, s.center, s.base));
                h += line_h;
            }
            for line in lines {
                body.push_str(&ink.para(line.trim(), s.plain, s.base));
                h += lines_in(line, inner_w) * line_h;
            }
            (ink.table(0, &[vec![body]], &[col_w], &solid, box_pad, box_margin, line_h), h)
        };
        if let Some(passage) = &q.passage {
            let lines: Vec<String> = passage.lines().filter(|l| !l.trim().is_empty()).map(String::from).collect();
            if q.passage_box {
                let (x, h) = boxed(&mut ink, &lines, None);
                inner.push_str(&x);
                height += h;
            } else {
                for line in &lines {
                    height += lines_in(line, col_w) * line_h;
                    inner.push_str(&ink.para(line.trim(), s.plain, s.base));
                }
            }
        }
        if let Some(source) = &q.source {
            let text = format!("〈{}〉", source.trim());
            height += lines_in(&text, col_w) * line_h;
            inner.push_str(&ink.para(&text, s.plain, s.base));
        }
        if let Some(picture) = pictures.get_mut(i).and_then(Option::take) {
            let width = q.pic_width(&spec.layout).min(col_w);
            height += picture.height(width);
            let item = format!("examImage{number}");
            let name = format!("BinData/{item}.{}", picture.ext);
            let id = ink.id();
            inner.push_str(&picture.paragraph(id, &item, s.center, s.base, width));
            write!(manifest, r#"<opf:item id="{item}" href="{name}" media-type="{}" isEmbeded="1"/>"#, picture.media)?;
            pkg.entries.push(Entry { name, data: picture.data, stored: true });
        }
        if !q.bogi.is_empty() {
            let (x, h) = boxed(&mut ink, &q.bogi, Some("<보 기>"));
            inner.push_str(&x);
            height += h;
        }
        let art = choice_pictures.get_mut(i).map(std::mem::take).unwrap_or_default();
        if !art.is_empty() {
            // 그림 선지: 번호(와 선지 글) 아래에 그림. 4개까지는 2열, 5개는 3열.
            let per_row = if art.len() == 5 { 3 } else { 2 };
            let cell_w = col_w / per_row as i64;
            let room = cell_w - mm(3.0);
            let mut cells = Vec::new();
            let mut row_h = 0;
            for (j, picture) in art.into_iter().enumerate() {
                // 세로로 긴 그림이 쪽을 넘기지 않게 높이를 45mm 안으로 맞춘다
                let width = (room * mm(45.0) / picture.height(room).max(1)).min(room);
                let label = match q.choices.get(j) {
                    Some(text) => format!("{} {}", CHOICES[j], text.trim()),
                    None => CHOICES[j].to_string(),
                };
                let item = format!("examImage{number}c{}", j + 1);
                let name = format!("BinData/{item}.{}", picture.ext);
                let id = ink.id();
                let mut cell = ink.para(&label, s.plain, s.base);
                cell.push_str(&picture.paragraph(id, &item, s.plain, s.base, width));
                row_h = row_h.max(picture.height(width) + (lines_in(&label, cell_w) + 1) * line_h);
                write!(
                    manifest,
                    r#"<opf:item id="{item}" href="{name}" media-type="{}" isEmbeded="1"/>"#,
                    picture.media
                )?;
                pkg.entries.push(Entry { name, data: picture.data, stored: true });
                cells.push(cell);
            }
            let mut rows: Vec<Vec<String>> = cells.chunks(per_row).map(<[String]>::to_vec).collect();
            for row in &mut rows {
                while row.len() < per_row {
                    row.push(ink.para(" ", s.plain, s.base));
                }
            }
            height += (row_h + mm(2.0)) * rows.len() as i64;
            inner.push_str(&ink.table(0, &rows, &vec![cell_w; per_row], &border, (0, mm(1.0)), (0, 0), line_h));
        } else if !q.choices.is_empty() {
            let choices: Vec<_> =
                CHOICES.iter().zip(&q.choices).map(|(c, text)| format!("{c} {}", text.trim())).collect();
            let inline = choices.join("    ");
            let per_row = if choices.len() == 4 { 2 } else { 3 };
            let cell_w = col_w / per_row as i64;
            let fits_cell = choices.iter().all(|c| text_width(c, eqs, unit) + i64::from(unit) <= cell_w);
            let layout_kind = match q.choices_layout {
                ChoicesLayout::Auto if lines_in(&inline, col_w) == 1 => ChoicesLayout::Inline,
                ChoicesLayout::Auto if fits_cell => ChoicesLayout::Grid,
                ChoicesLayout::Auto => ChoicesLayout::List,
                ChoicesLayout::Inline => ChoicesLayout::Inline,
                ChoicesLayout::Grid => ChoicesLayout::Grid,
                ChoicesLayout::List => ChoicesLayout::List,
            };
            match layout_kind {
                ChoicesLayout::Inline => {
                    height += lines_in(&inline, col_w) * line_h;
                    inner.push_str(&ink.para(&inline, s.plain, s.base));
                }
                ChoicesLayout::Grid => {
                    let mut rows = Vec::new();
                    for chunk in choices.chunks(per_row) {
                        let mut row: Vec<String> = chunk.iter().map(|c| ink.para(c, s.plain, s.base)).collect();
                        while row.len() < per_row {
                            row.push(ink.para(" ", s.plain, s.base));
                        }
                        height += line_h;
                        rows.push(row);
                    }
                    inner.push_str(&ink.table(0, &rows, &vec![cell_w; per_row], &border, (0, 0), (mm(1.0), 0), line_h));
                    height += mm(1.0);
                }
                _ => {
                    for choice in &choices {
                        height += lines_in(choice, col_w) * line_h;
                        inner.push_str(&ink.para(choice, s.plain, s.base));
                    }
                }
            }
        }
        let space = mm(q.space_mm.unwrap_or(0.0));
        let gap_top = if i == 0 { 0 } else { mm(spec.layout.gap_top_mm) };
        let gap_bottom = mm(spec.layout.gap_bottom_mm);
        let too_tall = |h: i64| h > layout.col_h - mm(5.0);
        // 풀이 칸(문단 아래 간격)은 단 끝에서 잘리므로 높이에 넣지 않는다.
        let mut tall = too_tall(height);
        let parts: Vec<_> = q
            .parts
            .iter()
            .map(|p| {
                tall |= too_tall(lines_in(&p.text, col_w) * line_h);
                (ink.para(p.text.trim(), s.plain, s.base), mm(p.space_mm.unwrap_or(0.0)))
            })
            .collect();
        if tall {
            findings.push(check::Finding {
                code: "L1",
                level: "error",
                question: Some(number as u32),
                message: "한 쪽에 묶기에는 문항이 깁니다. 지문·선지·풀이 칸을 줄이거나 그림 폭을 좁혀 주세요.".into(),
            });
            continue;
        }
        // 블록 바깥 여백은 모든 문항이 같고(L9), 풀이 칸은 문단 아래 간격으로 따로 둔다.
        let id = ink.id();
        emit(&mut sec, &inner, (gap_top, gap_bottom), space, id);
        for (para, space) in parts {
            let id = ink.id();
            emit(&mut sec, &para, (0, gap_bottom), space, id);
        }
    }
    if let Some(notice) = &spec.header.notice {
        let body = format!(
            "{}{}",
            ink.para("※ 확인 사항", s.plain, s.bold),
            ink.para(&format!("○ {}", notice.trim()), s.plain, s.base)
        );
        sec.push_str(&ink.table(0, &[vec![body]], &[col_w], &solid, box_pad, box_margin, line_h));
    }
    sec.push_str(&tail);
    pkg.set_text(SECTION, sec);
    if !manifest.is_empty() {
        let mut hpf = pkg.text("Contents/content.hpf")?;
        let pos = hpf.find("</opf:manifest>").context("HWPX 그림 목록을 찾지 못했습니다.")?;
        hpf.insert_str(pos, &manifest);
        pkg.set_text("Contents/content.hpf", hpf);
    }
    if findings.iter().all(|f| f.level != "error") {
        findings.extend(check::check(&pkg, &pkg.text(SECTION)?).1);
    }
    Ok((pkg, findings))
}

fn answer_key(spec: &Spec) -> String {
    let title = spec.header.title.as_deref().unwrap_or("학습 확인 문제");
    let mut key = format!("# {title} — 정답\n\n");
    for (i, q) in spec.questions.iter().enumerate() {
        match &q.answer {
            Answer::Choice(n) => {
                let text = q.choices.get(n - 1).map(|c| format!(" {}", c.trim())).unwrap_or_default();
                writeln!(key, "{}. {}{text}", i + 1, CHOICES[n - 1]).unwrap();
            }
            Answer::Text(t) => writeln!(key, "{}. {}", i + 1, t.trim().replace('\n', "\n   ")).unwrap(),
        }
        if let Some(explanation) = &q.explanation {
            writeln!(key, "\n   {}\n", explanation.trim().replace('\n', "\n   ")).unwrap();
        }
        for line in &q.wrong {
            writeln!(key, "   - {}", line.trim()).unwrap();
        }
    }
    key
}

/// 수능형 시험지와 같은 제목부·머리말을 쓰는 정답지 문서. 정답 상자 아래에 문항별 풀이가 이어진다.
fn answer_sheet(spec: &Spec, hancom: bool) -> Result<Hwpx> {
    use crate::answer::{AnswerKey, AnswerValue, Item};
    let items = spec
        .questions
        .iter()
        .map(|q| Item {
            answer: match &q.answer {
                Answer::Choice(n) => AnswerValue::Choice(*n as u8),
                Answer::Text(t) => AnswerValue::Text(t.trim().to_string()),
            },
            why: q.explanation.as_deref().unwrap_or_default().trim().to_string(),
            wrong: q.wrong.clone(),
        })
        .collect();
    // 문항마다 빈 블록 하나씩만 둔 시험지를 틀로 쓴다(그림·하위 물음·풀이 칸 없이)
    let l = &spec.layout;
    let h = &spec.header;
    let shell: Spec = serde_json::from_value(json!({
        "layout": {
            "style": "suneung", "columns": l.columns, "column_gap_mm": l.column_gap_mm,
            "margin_mm": l.margin_mm, "font_pt": l.font_pt
        },
        "header": {"title": h.title, "top": h.top, "period": h.period, "subtitle": h.subtitle},
        "questions": vec![json!({"type": "short", "stem": "풀이", "answer": "-"}); spec.questions.len()]
    }))?;
    let (mut pkg, _) = generate(&shell, vec![], vec![], &HashMap::new(), None)?;
    crate::answer::build(&mut pkg, &AnswerKey { title_suffix: None, items }, hancom)?;
    Ok(pkg)
}

fn sidecar(out: &Path, suffix: &str) -> PathBuf {
    let mut name = out.file_stem().unwrap_or_default().to_os_string();
    name.push(suffix);
    out.with_file_name(name)
}

fn save_new(path: &Path, data: &[u8]) -> Result<()> {
    let ctx = || format!("새 파일을 저장하지 못했습니다: {}", path.display());
    OpenOptions::new().write(true).create_new(true).open(path).with_context(ctx)?.write_all(data).with_context(ctx)
}

pub fn run(input: &Path, output: &Path, template_path: Option<&Path>, hancom: bool, as_json: bool) -> Result<i32> {
    let text = fs::read_to_string(input).with_context(|| format!("명세를 읽지 못했습니다: {}", input.display()))?;
    let spec = match parse(&text) {
        Ok(spec) => spec,
        Err(errors) => {
            if as_json {
                println!("{}", serde_json::to_string_pretty(&json!({"errors": errors}))?);
            } else {
                for e in errors {
                    eprintln!("{}: {}", e.path, e.message);
                }
            }
            return Ok(1);
        }
    };
    ensure!(output.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("hwpx")), "-o는 .hwpx 파일이어야 합니다.");
    let key = sidecar(output, "_정답.md");
    let sheet = (spec.layout.style == Style::Suneung && template_path.is_none()).then(|| sidecar(output, "_정답.hwpx"));
    let pdf = hancom.then(|| sidecar(output, "_미리보기.pdf"));
    for p in [Some(output), Some(key.as_path()), sheet.as_deref(), pdf.as_deref()].into_iter().flatten() {
        match p.symlink_metadata() {
            Ok(_) => bail!("기존 파일을 덮어쓸 수 없습니다: {}", p.display()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(|| format!("출력 경로를 확인하지 못했습니다: {}", p.display())),
        }
    }
    if hancom {
        ensure!(render::hancom_available(), "한글 자동화가 없습니다. --hancom 없이 다시 실행하세요.");
    }
    let base = input.parent().unwrap_or_else(|| Path::new("."));
    let mut asset_errors = Vec::new();
    let mut load = |path: &Path, field: String, width: i64| {
        let relative = !path.as_os_str().is_empty()
            && !path.has_root()
            && !matches!(path.components().next(), Some(std::path::Component::Prefix(_)));
        let picture = if relative {
            Picture::load(&base.join(path), width).map_err(|e| format!("{}: {e:#}", path.display()))
        } else {
            Err("명세 파일 기준 상대 경로를 사용하세요.".to_string())
        };
        picture.map_err(|message| asset_errors.push(SpecError { path: field, message })).ok()
    };
    let mut pictures = Vec::new();
    let mut choice_pictures: Vec<Vec<Picture>> = Vec::new();
    for (i, q) in spec.questions.iter().enumerate() {
        let path = format!("questions[{i}]");
        pictures.push(q.image.as_deref().and_then(|p| load(p, format!("{path}.image"), q.pic_width(&spec.layout))));
        let art = q.choice_images.iter().enumerate();
        choice_pictures
            .push(art.filter_map(|(j, p)| load(p, format!("{path}.choice_images[{j}]"), mm(85.0))).collect());
    }
    if !asset_errors.is_empty() {
        if as_json {
            println!("{}", serde_json::to_string_pretty(&json!({"errors": asset_errors}))?);
        } else {
            for e in asset_errors {
                eprintln!("{}: {}", e.path, e.message);
            }
        }
        return Ok(1);
    }
    ensure!(template_path.is_some() || spec.replace.is_empty(), "replace에는 --template이 필요합니다.");
    ensure!(
        template_path.is_none() || spec.layout.style == Style::Plain,
        "--template을 쓰면 틀의 양식을 따르므로 layout.style을 함께 쓸 수 없습니다."
    );
    let frame = template_path
        .map(|path| template_frame(Hwpx::open(path)?, &spec.replace, &answer_spaces(&spec)))
        .transpose()?;
    let unit = frame.as_ref().map_or_else(|| spec.layout.base_unit(), |f| f.unit);
    let eqs = if hancom {
        let sources = math_sources(&spec);
        let scripts: Vec<String> = sources.iter().map(|m| latex::to_hancom(m).script).collect();
        let sizes = if scripts.is_empty() {
            Vec::new()
        } else {
            render::hancom_measure_equations(&scripts, unit, crate::HANCOM_TIMEOUT)
                .context("한글로 수식 크기를 재지 못했습니다.")?
        };
        sources.into_iter().zip(sizes).collect()
    } else {
        estimate_sizes(&spec, unit)
    };
    let (pkg, mut findings) = generate(&spec, pictures, choice_pictures, &eqs, frame)?;
    let questions = spec.questions.len();
    let errors = findings.iter().filter(|f| f.level == "error").count();
    if errors > 0 {
        if as_json {
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({"questions": questions, "findings": findings, "errors": errors}))?
            );
        } else {
            crate::print_findings(&findings);
        }
        return Ok(2);
    }
    let bytes = pkg.to_bytes()?;
    let pages_rhwp = render::rhwp_pages(&bytes, None)?;
    ensure!(pages_rhwp > 0, "rhwp에서 본문 쪽을 찾지 못했습니다.");
    let sheet = match sheet {
        Some(path) => Some((path, answer_sheet(&spec, hancom)?.to_bytes()?)),
        None => None,
    };
    save_new(output, &bytes)?;
    save_new(&key, answer_key(&spec).as_bytes())?;
    if let Some((path, bytes)) = &sheet {
        save_new(path, bytes)?;
    }
    let sheet = sheet.map(|(path, _)| path);
    let pages_hancom = if let Some(p) = &pdf {
        let n = render::hancom_pages(output, Some(p), crate::HANCOM_TIMEOUT).with_context(|| {
            format!("시험지와 정답은 저장했지만 한글 미리보기를 만들지 못했습니다: {}", output.display())
        })?;
        ensure!(
            n > 0 && p.metadata().is_ok_and(|m| m.is_file() && m.len() > 0),
            "시험지와 정답은 저장했지만 한글 쪽수 또는 PDF를 확인하지 못했습니다."
        );
        if n != pages_rhwp {
            findings.push(check::Finding {
                code: "L10",
                level: "warn",
                question: None,
                message: format!("쪽수가 한글 {n}쪽, rhwp {pages_rhwp}쪽으로 다릅니다. 한글 결과를 기준으로 보세요."),
            });
        }
        Some(n)
    } else {
        None
    };
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "output": output, "answer_key": key, "answer_sheet": sheet, "pdf": pdf, "questions": questions,
                "pages_rhwp": pages_rhwp, "pages_hancom": pages_hancom, "findings": findings, "errors": errors
            }))?
        );
    } else {
        println!(
            "시험지 {} ({}문항, {}쪽)\n정답 {}",
            output.display(),
            questions,
            pages_hancom.unwrap_or(pages_rhwp),
            key.display()
        );
        if let Some(p) = sheet {
            println!("정답지 {}", p.display());
        }
        if let Some(p) = pdf {
            println!("미리보기 {}", p.display());
        }
        crate::print_findings(&findings);
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(spec: &Spec, pictures: Vec<Option<Picture>>) -> Result<(Hwpx, Vec<check::Finding>)> {
        generate(spec, pictures, vec![], &estimate_sizes(spec, spec.layout.base_unit()), None)
    }

    #[test]
    fn replaces_old_questions_without_losing_template_heading() -> Result<()> {
        let old = parse(r#"{"header":{"title":"Old heading"},"questions":[{"stem":"Old question","choices":["A","B"],"answer":1}]}"#).ok().unwrap();
        let (mut original, _) = build(&old, vec![])?;
        original.set_text("Preview/PrvText.txt", "Old question".into());
        let new = parse(r#"{"replace":[{"from":"Old heading","to":"New heading"}],"questions":[{"type":"short","stem":"New question","answer":"New answer"}]}"#).ok().unwrap();
        let frame = template_frame(original, &new.replace, &answer_spaces(&new))?;
        let (pkg, findings) = generate(&new, vec![], vec![], &estimate_sizes(&new, frame.unit), Some(frame))?;
        let xml = pkg.text(SECTION)?;
        assert!(xml.contains("New heading") && xml.contains("New question"));
        assert!(!xml.contains("Old question") && !xml.contains("New answer"));
        assert!(!pkg.entries.iter().any(|e| e.name.starts_with("Preview/")));
        assert!(!findings.iter().any(|f| f.level == "error"), "{findings:?}");
        Ok(())
    }

    #[test]
    fn keeps_two_columns_of_a_sectioned_template() -> Result<()> {
        let old = parse(
            &json!({
                "header": {"title": "수학 영역"},
                "layout": {"columns": 2},
                "questions": [
                    {"section": "5지선다형", "stem": "옛 문제", "choices": ["A", "B"], "answer": 1},
                    {"type": "short", "section": "단답형", "stem": "옛 단답", "answer": "1"}
                ]
            })
            .to_string(),
        )
        .ok()
        .unwrap();
        let (original, _) = build(&old, vec![])?;
        let new = parse(r#"{"questions":[{"stem":"새 문제","choices":["A","B"],"answer":2}]}"#).ok().unwrap();
        let frame = template_frame(original, &new.replace, &answer_spaces(&new))?;
        assert!(frame.column_ctrl.as_deref().is_some_and(|c| c.contains(r#"colCount="2""#)));
        let (pkg, findings) = generate(&new, vec![], vec![], &estimate_sizes(&new, frame.unit), Some(frame))?;
        let xml = pkg.text(SECTION)?;
        assert!(xml.contains("새 문제") && !xml.contains("옛 문제") && !xml.contains("옛 단답"));
        assert!(xml.contains(r#"colCount="2""#), "2단 정의가 빠짐");
        assert!(xml.contains("총 1문항") && !xml.contains("총 2문항"));
        assert!(!findings.iter().any(|f| f.level == "error"), "{findings:?}");
        Ok(())
    }

    #[test]
    fn builds_suneung_style_with_picture_choices_and_answer_sheet() -> Result<()> {
        let spec = parse(
            &json!({
                "header": {"top": "1학기 학습지", "title": "물리학 영역", "subtitle": "힘과 운동", "notice": "확인하시오."},
                "layout": {"style": "suneung"},
                "questions": [
                    {"stem": "알맞은 그래프는?", "choice_images": ["a.png", "b.png"], "answer": 2,
                     "explanation": "$v = at$이다.", "wrong": ["① 속도가 일정하다."]},
                    {"type": "written", "stem": "구하시오.", "answer": "(1) $\\sqrt{2gh}$ (2) 풀이 참조",
                     "parts": [{"text": "(1) 속력"}, {"text": "(2) 이유"}], "explanation": "첫 줄\n둘째 줄"}
                ]
            })
            .to_string(),
        )
        .ok()
        .unwrap();
        assert_eq!((spec.layout.columns, spec.layout.font_pt), (2, 10.0));
        let work = tempfile::tempdir()?;
        let path = work.path().join("a.png");
        image::RgbaImage::from_pixel(60, 40, image::Rgba([0, 0, 0, 255])).save(&path)?;
        let art = vec![Picture::load(&path, 8000)?, Picture::load(&path, 8000)?];
        let (pkg, findings) = generate(&spec, vec![], vec![art], &HashMap::new(), None)?;
        assert!(findings.is_empty(), "{findings:?}");
        let sec = pkg.text(SECTION)?;
        let exam = crate::model::Exam::read(&sec);
        assert_eq!(exam.layout.cols, 2);
        assert_eq!(exam.blocks.iter().map(|b| b.qnum).collect::<Vec<_>>(), vec![1, 2]);
        assert!(sec.contains("examImage1c1") && sec.contains("examImage1c2") && sec.contains("확인 사항"));
        assert!(sec.contains(r#"applyPageType="ODD""#) && sec.contains(r#"numType="TOTAL_PAGE""#));
        assert!(!sec.contains("속도가 일정하다"));

        let sheet = answer_sheet(&spec, false)?;
        let key = sheet.text(SECTION)?;
        assert!(key.contains("정답과 풀이") && key.contains("[오답] ") && key.contains("둘째 줄"));
        assert_eq!(key.matches("<hp:equation ").count(), 2);
        assert!(!key.contains('$') && !key.contains("확인 사항"));
        assert!(render::rhwp_pages(&sheet.to_bytes()?, None)? >= 1);
        Ok(())
    }

    #[test]
    fn rejects_suneung_only_fields_and_mismatched_picture_choices() {
        let text = json!({"header": {"notice": "확인"}, "questions": [
            {"stem": "그림 고르기", "choices": ["A", "B", "C"], "choice_images": ["a.png", "b.png"], "answer": 1}
        ]});
        let errors = parse(&text.to_string()).err().unwrap();
        for path in ["header.notice", "questions[0].choice_images"] {
            assert!(errors.iter().any(|e| e.path == path), "{path} 오류가 없음");
        }
    }

    #[test]
    fn rejects_invalid_items_with_paths() {
        let errors = parse(r#"{"questions":[{"stem":" ","choices":["① 하나","① 하나"],"answer":3}]}"#).err().unwrap();
        for field in ["stem", "choices[0]", "choices[1]", "answer"] {
            assert!(errors.iter().any(|e| e.path == format!("questions[0].{field}")));
        }
    }

    #[test]
    fn rejects_mismatched_answer_kinds_and_bad_math() {
        let text = json!({"layout": {"columns": 3}, "questions": [
            {"stem": "객관식", "choices": ["A", "B"], "answer": "A"},
            {"type": "short", "stem": "단답", "choices": ["A", "B"], "answer": 1},
            {"type": "written", "stem": "값 $0.5 \\times 0.6", "answer": "0.3"},
            {"type": "written", "stem": "값 $\\foo{1}$", "answer": "1",
             "parts": [{"text": "(1) 쓰시오.", "space_mm": 400}]}
        ]});
        let errors = parse(&text.to_string()).err().unwrap();
        for path in [
            "layout.columns",
            "questions[0].answer",
            "questions[1].answer",
            "questions[1].choices",
            "questions[2].stem",
            "questions[3].stem",
            "questions[3].parts[0].space_mm",
        ] {
            assert!(errors.iter().any(|e| e.path == path), "{path} 오류가 없음");
        }
    }

    #[test]
    fn embeds_resized_picture_and_preserves_display_ratio() -> Result<()> {
        let spec = parse(r#"{"layout":{"pic_width_mm":101.6},"questions":[{"stem":"문제","image":"q.png","choices":["A","B"],"answer":1}]}"#).ok().unwrap();
        let work = tempfile::tempdir()?;
        let path = work.path().join("q.png");
        image::RgbaImage::from_pixel(2400, 1200, image::Rgba([200, 30, 100, 110])).save(&path)?;
        let original = fs::read(&path)?;
        let picture = Picture::load(&path, spec.layout.pic_width())?;
        assert!(picture.data.len() < original.len());
        assert_eq!(picture.height(spec.layout.pic_width()), 14400);
        let (pkg, findings) = build(&spec, vec![Some(picture)])?;
        assert!(findings.is_empty(), "{findings:?}");
        let embedded = &pkg.bin_item("examImage1").unwrap().data;
        let decoded = image::load_from_memory(embedded)?.into_rgba8();
        assert_eq!(decoded.dimensions(), (1200, 600));
        assert_eq!(decoded.get_pixel(600, 300).0, [200, 30, 100, 110]);
        assert!(pkg.text("Contents/content.hpf")?.contains(r#"href="BinData/examImage1.png""#));
        assert!(pkg.text(SECTION)?.contains(r#"binaryItemIDRef="examImage1""#));
        assert!(Picture::load(&path, 57_600)?.data == original);
        assert_eq!(fs::read(path)?, original);
        assert_eq!(render::rhwp_pages(&pkg.to_bytes()?, None)?, 1);
        Ok(())
    }

    #[test]
    fn reports_a_question_that_is_too_tall_to_keep_together() -> Result<()> {
        let text = json!({"questions": [{
            "stem": "다음 자료를 읽고 답하세요.",
            "passage": "가나다라마바사아자차카타파하\n".repeat(50),
            "choices": ["A", "B"], "answer": 2
        }]});
        let spec = parse(&text.to_string()).ok().unwrap();
        let (_, findings) = build(&spec, vec![])?;
        assert_eq!(findings.len(), 1);
        assert_eq!((findings[0].code, findings[0].level, findings[0].question), ("L1", "error", Some(1)));
        Ok(())
    }

    #[test]
    fn builds_twenty_numbered_blocks_without_a_template() -> Result<()> {
        let questions: Vec<_> = (1..=20)
            .map(|n| {
                json!({
                    "stem": format!("<조선>에서 **옳은** 설명은? ({n})"),
                    "passage": "1. 구역으로 착각하면 안 되는 지문\n자료 & 설명",
                    "source": "학습 자료 3쪽", "bogi": ["ㄱ. 전기", "ㄴ. 후기"],
                    "choices": ["정답 예시", "오답 예시"], "answer": 1, "explanation": "지문에 나온다."
                })
            })
            .collect();
        let spec = parse(&json!({"header": {"title":"역사"}, "questions": questions}).to_string()).ok().unwrap();
        let (pkg, findings) = build(&spec, vec![])?;
        assert!(findings.is_empty(), "{findings:?}");
        let sec = pkg.text(SECTION)?;
        let exam = crate::model::Exam::read(&sec);
        assert_eq!(exam.blocks.iter().map(|b| b.qnum).collect::<Vec<_>>(), (1..=20).collect::<Vec<_>>());
        assert!(exam.blocks.iter().all(|b| exam.paras[b.first].wrapped));
        assert!(sec.contains("&lt;조선&gt;") && sec.contains("자료 &amp; 설명") && sec.contains("② 오답 예시"));
        assert!(!sec.contains("**") && !sec.contains("지문에 나온다"));
        assert!(answer_key(&spec).contains("20. ① 정답 예시"));
        assert!(render::rhwp_pages(&pkg.to_bytes()?, None)? > 1);
        Ok(())
    }

    #[test]
    fn builds_two_columns_with_written_items_and_equations() -> Result<()> {
        let text = json!({
            "layout": {"columns": 2, "margin_mm": 15, "font_pt": 10},
            "questions": [
                {"section": "5지선다형", "stem": "$0.4 \\times 2.5$의 값은?",
                 "choices": ["$0.001$", "$0.01$", "$0.1$", "$1$", "$10$"], "choices_layout": "auto",
                 "answer": 4, "space_mm": 30},
                {"type": "short", "section": "단답형", "stem": "**두** 수의 곱을 구하시오.", "answer": "12.6", "space_mm": 40},
                {"type": "written", "section": "서술형", "stem": "다음은 계산 과정이다.",
                 "passage": "$5 \\times 6 = 30$이다.", "passage_box": true, "answer": "0.30",
                 "parts": [{"text": "(1) 잘못된 부분을 쓰시오.", "space_mm": 25},
                           {"text": "(2) 바르게 계산하시오.", "space_mm": 25}]}
            ]
        });
        let spec = parse(&text.to_string()).ok().unwrap();
        let (pkg, findings) = build(&spec, vec![])?;
        assert!(findings.iter().all(|f| f.level != "error"), "{findings:?}");
        let sec = pkg.text(SECTION)?;
        let exam = crate::model::Exam::read(&sec);
        assert_eq!(exam.layout.cols, 2);
        assert_eq!(exam.blocks.iter().map(|b| b.qnum).collect::<Vec<_>>(), vec![1, 2, 3]);
        assert_eq!(sec.matches("<hp:equation ").count(), 7);
        assert!(sec.contains("0.4 TIMES 2.5") || sec.contains("0.4 times 2.5"), "수식 스크립트가 없음");
        assert!(sec.contains("단답형") && sec.contains("(2) 바르게 계산하시오."));
        assert!(!sec.contains('$'));
        let key = answer_key(&spec);
        assert!(key.contains("1. ④ $1$") && key.contains("2. 12.6"));
        assert!(render::rhwp_pages(&pkg.to_bytes()?, None)? >= 1);
        Ok(())
    }
}
