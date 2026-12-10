//! 정답지 만들기: 시험지 HWPX를 틀로 써서 용지·글꼴·머리말·쪽번호를 그대로 두고,
//! 1단 맨 위에 단 너비 정답 상자, 그 아래로 2단 문항별 풀이(정답 풀이·오답 풀이)를 넣는다.
//!
//! 문항 블록(단 너비 1×1 표, `fix`가 만드는 것)마다 풀이를 하나씩 넣으므로 시험지는 블록화돼 있어야 한다.
//! 필요한 글자·문단·테두리 모양은 틀의 것을 복제해 header.xml에 새로 더한다(기존 번호는 건드리지 않음).

use anyhow::{Context, Result, bail};
use hwpx_common::compose::{Piece, split_math};
use hwpx_common::equation::{self, EqSize};
use hwpx_common::{latex, pkg::Hwpx, render, xml};
use regex::Regex;
use serde::Deserialize;
use std::cell::Cell;
use std::collections::HashMap;

use crate::model;

const CIRCLED: [&str; 5] = ["①", "②", "③", "④", "⑤"];
/// 정답 상자 한 줄에 넣는 문항 수. 글로 쓴 답(단답형)이 있으면 칸을 넓혀 절반만 넣는다.
const PER_ROW: usize = 10;
const PER_ROW_TEXT: usize = 5;
/// 정답 상자 행 높이(HWPUNIT, 약 6.7mm)
const ROW_H: i64 = 1900;

/// 정답·풀이 JSON
#[derive(Debug, Deserialize)]
pub struct AnswerKey {
    /// 제목 뒤에 붙일 말 (기본: "정답과 풀이")
    #[serde(default)]
    pub title_suffix: Option<String>,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum AnswerValue {
    Choice(u8),
    Text(String),
}

/// 글 폭 어림(전각 10, 반각 6)
fn width(t: &str) -> usize {
    t.chars().filter(|&c| c != '$').map(|c| if c.is_ascii() { 6 } else { 10 }).sum()
}

impl AnswerValue {
    fn full(&self) -> String {
        match self {
            Self::Choice(n) => CIRCLED[*n as usize - 1].to_string(),
            Self::Text(t) => t.lines().map(str::trim).collect::<Vec<_>>().join(" "),
        }
    }

    /// 정답 상자 칸에 들어갈 글. 칸에 안 들어가는 답(한글 네 글자 폭 넘음, 명령이 든 수식)은 풀이에서 보게 한다.
    fn short(&self) -> String {
        match self {
            Self::Text(t) if t.contains(['\n', '\\']) || width(t) > 40 => "풀이".into(),
            _ => self.full(),
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct Item {
    /// 객관식은 정답 번호(1~5), 단답형·서술형은 답(글)
    pub answer: AnswerValue,
    /// 정답 풀이. `$…$`는 LaTeX 수식, 여러 줄이면 줄마다 한 문단.
    #[serde(default)]
    pub why: String,
    /// 오답 풀이(선지마다 한 줄, 예: "① …")
    #[serde(default)]
    pub wrong: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Report {
    pub questions: usize,
    pub title_found: bool,
    pub images_removed: usize,
}

/// 풀이에 쓰는 모양 번호
struct Styles {
    stem_para: String,
    body_para: String,
    center_para: String,
    num_char: String,
    text_char: String,
    bold_char: String,
    cell_fill: String,
    head_fill: String,
    math: Math,
}

/// 풀이 속 수식의 크기와 개체 번호
#[derive(Default)]
struct Math {
    unit: u32,
    sizes: HashMap<String, EqSize>,
    next: Cell<u64>,
}

/// 풀이 전체의 수식 크기를 잰다. 한글을 쓰지 않으면 어림한다.
fn measure(key: &AnswerKey, unit: u32, hancom: bool) -> Result<HashMap<String, EqSize>> {
    let mut sources: Vec<String> = Vec::new();
    for (i, it) in key.items.iter().enumerate() {
        let answer = it.answer.full();
        for line in std::iter::once(answer.as_str()).chain(it.why.lines()).chain(it.wrong.iter().map(String::as_str)) {
            if line.replace("\\$", "").matches('$').count() % 2 != 0 {
                bail!("{}번 풀이: 수식은 한 줄 안에서 $…$로 닫아 주세요.", i + 1);
            }
            for piece in split_math(line) {
                if let Piece::Math(m) = piece
                    && !sources.contains(&m)
                {
                    let unknown = latex::to_hancom(&m).unknown;
                    if !unknown.is_empty() {
                        bail!("{}번 풀이: 모르는 LaTeX 명령 {}", i + 1, unknown.join(", "));
                    }
                    sources.push(m);
                }
            }
        }
    }
    let scripts: Vec<String> = sources.iter().map(|m| latex::to_hancom(m).script).collect();
    let sizes = if hancom && !scripts.is_empty() {
        render::hancom_measure_equations(&scripts, unit, crate::HANCOM_TIMEOUT)
            .context("한글로 풀이 수식 크기를 재지 못했습니다.")?
    } else {
        scripts.iter().map(|s| equation::estimate(s, unit)).collect()
    };
    Ok(sources.into_iter().zip(sizes).collect())
}

/// `hancom`이면 풀이 수식의 크기를 한글로 잰다.
pub fn build(pkg: &mut Hwpx, key: &AnswerKey, hancom: bool) -> Result<Report> {
    for (i, it) in key.items.iter().enumerate() {
        if let AnswerValue::Choice(n) = it.answer
            && !(1..=5).contains(&n)
        {
            bail!("{}번 정답 {n}: 1~5 사이여야 합니다.", i + 1);
        }
    }
    let sec_name = "Contents/section0.xml";
    let sec = pkg.text(sec_name)?;
    let mut header = pkg.text("Contents/header.xml")?;
    let layout = model::Layout::read(&sec);
    let paras = xml::top_level_paras(&sec);

    // 문항 블록이 든 최상위 문단들
    let blocks: Vec<(usize, (usize, usize))> = paras
        .iter()
        .enumerate()
        .filter_map(|(pi, &(s, e))| block_table(&sec[s..e], layout.col_w).map(|b| (pi, b)))
        .collect();
    if blocks.is_empty() {
        bail!("문항 블록(단 너비 표)을 찾지 못했습니다. 먼저 `exam-tidy fix`로 정리한 시험지를 쓰세요.");
    }
    if blocks.len() != key.items.len() {
        bail!("시험지 문항 블록은 {}개인데 정답은 {}개입니다.", blocks.len(), key.items.len());
    }

    let (fs, fe) = paras[blocks[0].0];
    let first_block = &sec[fs..fe][blocks[0].1.0..blocks[0].1.1];
    let mut st = make_styles(&mut header, first_block)?;
    let unit = char_heights(&header).get(&st.text_char).copied().filter(|&h| h > 0).unwrap_or(1000) as u32;
    st.math = Math { unit, sizes: measure(key, unit, hancom)?, next: Cell::new(1_998_000_000) };
    let answers: Vec<String> = key.items.iter().map(|i| i.answer.short()).collect();
    let box_xml = answer_table(&answers, layout.col_w, &st);

    let mut rep = Report { questions: key.items.len(), ..Default::default() };
    let suffix = key.title_suffix.clone().unwrap_or_else(|| "정답과 풀이".into());
    let mut out = String::with_capacity(sec.len());
    let mut last = 0;
    let mut box_placed = false;
    let mut qn = 0;
    for (pi, &(s, e)) in paras.iter().enumerate() {
        let mut p = sec[s..e].to_string();
        if pi == 0
            && let Some((t0, t1)) = title_table(&p)
        {
            // 제목 표 뒤에 남은 글(시험지 1번 발문 등)을 지우고 그 자리, 곧 1단 맨 윗줄에 정답 상자를 둔다
            let title = add_title_suffix(&p[t0..t1], &header, &suffix);
            rep.title_found = title.is_some();
            let title = title.unwrap_or_else(|| p[t0..t1].to_string());
            let rest = clear_text(&p[t1..]);
            p = format!("{}{}{}{}", &p[..t0], title, box_xml, rest);
            box_placed = true;
        }
        // 제목 처리로 문단이 바뀌었을 수 있으니 블록 위치는 지금 문단에서 다시 찾는다
        if let Some((b0, b1)) = blocks.iter().any(|(bi, _)| *bi == pi).then(|| block_table(&p, layout.col_w)).flatten()
        {
            let new_block = explain_block(&p[b0..b1], qn + 1, &key.items[qn], &st);
            let mut np = format!("{}{}{}", &p[..b0], new_block, &p[b1..]);
            if qn == 0 && !box_placed {
                // 제목 표가 없는 틀: 정답 상자만 든 문단을 1번 풀이 앞에 둔다
                let open_end = p.find('>').context("문단 태그")? + 1;
                np = format!(
                    "{}<hp:run charPrIDRef=\"{}\">{}<hp:t/></hp:run></hp:p>{}",
                    &p[..open_end],
                    st.text_char,
                    box_xml,
                    np
                );
                box_placed = true;
            }
            p = np;
            qn += 1;
        } else if pi != 0 && !p.contains("<hp:secPr") {
            p.clear(); // 문항 밖 꼬리 문단(답안지 확인 사항 등)은 뺀다
        }
        out.push_str(&sec[last..s]);
        out.push_str(&xml::strip_linesegs(&p));
        last = e;
    }
    out.push_str(&sec[last..]);

    pkg.set_text(sec_name, out);
    pkg.set_text("Contents/header.xml", header);
    rep.images_removed = drop_unused_images(pkg)?;
    Ok(rep)
}

/// 문단 안 최상위 문항 블록 표(단 너비, 글자처럼 취급, 번호 없음)의 구간.
fn block_table(p: &str, col_w: i64) -> Option<(usize, usize)> {
    let width_re = Regex::new(r#"<hp:sz width="(\d+)""#).unwrap();
    let mut i = 0;
    while let Some(off) = p[i..].find("<hp:tbl ") {
        let st = i + off;
        let end = xml::element_end(p, st, "hp:tbl")?;
        let head = table_head(p, st, end);
        let width = width_re.captures(head).and_then(|c| c[1].parse::<i64>().ok());
        if head.contains(r#"numberingType="NONE""#)
            && head.contains(r#"treatAsChar="1""#)
            && head.contains(r#"horzRelTo="COLUMN""#)
            && width.is_some_and(|w| (w - col_w).abs() <= 200)
        {
            return Some((st, end));
        }
        i = end;
    }
    None
}

/// 표 머리(크기·위치 속성이 든 앞부분)만 잘라 본다. 글자 중간에서 자르지 않는다.
fn table_head(p: &str, st: usize, end: usize) -> &str {
    let mut cut = (st + 1200).min(end);
    while !p.is_char_boundary(cut) {
        cut -= 1;
    }
    &p[st..cut]
}

/// 첫 문단 안 용지 기준으로 띄운 제목 표의 구간.
pub(crate) fn title_table(p: &str) -> Option<(usize, usize)> {
    let mut i = 0;
    while let Some(off) = p[i..].find("<hp:tbl ") {
        let st = i + off;
        let end = xml::element_end(p, st, "hp:tbl")?;
        let head = table_head(p, st, end);
        if head.contains(r#"vertRelTo="PAPER""#) && head.contains(r#"treatAsChar="0""#) {
            return Some((st, end));
        }
        i = end;
    }
    None
}

/// 제목 표에서 가장 큰 글자가 든 문단 끝에 " 정답과 풀이"를 붙인다.
/// 쪽 번호처럼 한 글자뿐인 큰 글자 칸은 제목이 아니므로 두 글자 이상인 문단만 본다.
fn add_title_suffix(table: &str, header: &str, suffix: &str) -> Option<String> {
    let heights = char_heights(header);
    let run_re = Regex::new(r#"<hp:run charPrIDRef="(\d+)">"#).unwrap();
    let mut best: Option<(i64, usize)> = None; // (글자 높이, 문단 시작)
    let mut i = 0;
    while let Some(off) = table[i..].find("<hp:p ") {
        let ps = i + off;
        let pe = xml::element_end(table, ps, "hp:p")?;
        let para = &table[ps..pe];
        // 안에 든 글상자·표(중첩 문단)는 걷어 내고 이 문단 자신의 글자만 본다
        let own = xml::strip_nested(para);
        let text = xml::text_of(para, false);
        if text.chars().filter(|c| !c.is_whitespace()).count() >= 2 {
            let h = run_re.captures_iter(&own).filter_map(|c| heights.get(&c[1]).copied()).max().unwrap_or(0);
            if best.is_none_or(|(bh, _)| h > bh) {
                best = Some((h, ps));
            }
        }
        i = ps + 6;
    }
    let (_, ps) = best?;
    let pe = xml::element_end(table, ps, "hp:p")?;
    let para = &table[ps..pe];
    let last_run = run_re.captures_iter(para).last()?[1].to_string();
    let close = para.rfind("</hp:p>")?;
    let insert = format!("<hp:run charPrIDRef=\"{last_run}\"><hp:t> {}</hp:t></hp:run>", xml::escape(suffix));
    Some(format!("{}{}{}{}", &table[..ps], &para[..close], insert, &table[ps + close..]))
}

pub(crate) fn char_heights(header: &str) -> std::collections::HashMap<String, i64> {
    Regex::new(r#"<hh:charPr id="(\d+)" height="(\d+)""#)
        .unwrap()
        .captures_iter(header)
        .map(|c| (c[1].to_string(), c[2].parse().unwrap_or(0)))
        .collect()
}

fn clear_text(s: &str) -> String {
    Regex::new(r"(?s)<hp:t(?:\s[^>]*)?>.*?</hp:t>").unwrap().replace_all(s, "<hp:t/>").into_owned()
}

fn para(pp: &str, runs: &[(&str, &str)], math: &Math) -> String {
    let mut body = String::new();
    for (c, t) in runs {
        body.push_str(&format!("<hp:run charPrIDRef=\"{c}\">"));
        for piece in split_math(t) {
            match piece {
                Piece::Text(t) => body.push_str(&format!("<hp:t>{}</hp:t>", xml::escape(&t))),
                Piece::Math(m) => {
                    let script = latex::to_hancom(&m).script;
                    let size = math.sizes.get(&m).copied().unwrap_or_else(|| equation::estimate(&script, math.unit));
                    let id = math.next.get() + 1;
                    math.next.set(id);
                    body.push_str(&equation::xml(id, id, &script, math.unit, size, equation::DEFAULT_FONT));
                    body.push_str("<hp:t/>");
                }
            }
        }
        body.push_str("</hp:run>");
    }
    format!(r#"<hp:p id="0" paraPrIDRef="{pp}" styleIDRef="0" pageBreak="0" columnBreak="0" merged="0">{body}</hp:p>"#)
}

/// 문항 블록 표의 겉(크기·여백)은 두고 안의 문단을 풀이로 바꾼다. 높이는 최솟값으로 두어 한글이 늘린다.
fn explain_block(block: &str, n: usize, item: &Item, st: &Styles) -> String {
    let mut inner = vec![para(
        &st.stem_para,
        &[(&st.num_char, &format!("{n}.")), (&st.bold_char, &format!(" 정답 {}", item.answer.full()))],
        &st.math,
    )];
    for line in item.why.lines().filter(|l| !l.trim().is_empty()) {
        inner.push(para(&st.body_para, &[(&st.text_char, line.trim())], &st.math));
    }
    for (k, w) in item.wrong.iter().enumerate() {
        inner.push(if k == 0 {
            para(&st.body_para, &[(&st.bold_char, "[오답] "), (&st.text_char, w)], &st.math)
        } else {
            para(&st.body_para, &[(&st.text_char, w)], &st.math)
        });
    }
    let open_end = block.find("<hp:subList").and_then(|s| block[s..].find('>').map(|g| s + g + 1)).unwrap_or(0);
    let close_start = block.rfind("</hp:subList><hp:cellAddr").unwrap_or(block.len());
    let head = Regex::new(r#"(<hp:sz width="\d+" widthRelTo="ABSOLUTE" height=")\d+"#)
        .unwrap()
        .replace(&block[..open_end], "${1}1000")
        .into_owned();
    let tail = Regex::new(r#"(<hp:cellSz width="\d+" height=")\d+"#)
        .unwrap()
        .replace(&block[close_start..], "${1}1000")
        .into_owned();
    format!("{head}{}{tail}", inner.concat())
}

/// 단 너비 정답 상자: 10문항씩 "문항" 줄과 "정답" 줄.
fn answer_table(answers: &[String], col_w: i64, st: &Styles) -> String {
    let per_row = if answers.iter().all(|a| CIRCLED.contains(&a.as_str())) { PER_ROW } else { PER_ROW_TEXT };
    let first_w = col_w * 127 / 1000;
    let cw = (col_w - first_w) / per_row as i64;
    let last_w = col_w - first_w - cw * (per_row as i64 - 1);
    let mut rows: Vec<(&str, Vec<String>, bool)> = Vec::new();
    for chunk in (1..=answers.len()).collect::<Vec<_>>().chunks(per_row) {
        rows.push(("문항", chunk.iter().map(|n| n.to_string()).collect(), true));
        rows.push(("정답", chunk.iter().map(|&n| answers[n - 1].clone()).collect(), false));
    }
    let mut trs = String::new();
    for (r, (label, cells, head)) in rows.iter().enumerate() {
        trs.push_str("<hp:tr>");
        for c in 0..=per_row {
            let (text, w, fill, ch) = if c == 0 {
                (label.to_string(), first_w, &st.head_fill, &st.bold_char)
            } else {
                let w = if c == per_row { last_w } else { cw };
                let fill = if *head { &st.head_fill } else { &st.cell_fill };
                let ch = if *head { &st.bold_char } else { &st.text_char };
                (cells.get(c - 1).cloned().unwrap_or_default(), w, fill, ch)
            };
            trs.push_str(&format!(
                r#"<hp:tc name="" header="0" hasMargin="0" protect="0" editable="0" dirty="0" borderFillIDRef="{fill}"><hp:subList id="" textDirection="HORIZONTAL" lineWrap="BREAK" vertAlign="CENTER" linkListIDRef="0" linkListNextIDRef="0" textWidth="0" textHeight="0" hasTextRef="0" hasNumRef="0">{p}</hp:subList><hp:cellAddr colAddr="{c}" rowAddr="{r}"/><hp:cellSpan colSpan="1" rowSpan="1"/><hp:cellSz width="{w}" height="{ROW_H}"/><hp:cellMargin left="141" right="141" top="141" bottom="141"/></hp:tc>"#,
                p = para(&st.center_para, &[(ch, &text)], &st.math),
            ));
        }
        trs.push_str("</hp:tr>");
    }
    format!(
        r#"<hp:tbl id="1999000001" zOrder="90" numberingType="NONE" textWrap="TOP_AND_BOTTOM" textFlow="BOTH_SIDES" lock="0" dropcapstyle="None" pageBreak="NONE" repeatHeader="0" rowCnt="{rc}" colCnt="{cc}" cellSpacing="0" borderFillIDRef="{bf}" noAdjust="0"><hp:sz width="{col_w}" widthRelTo="ABSOLUTE" height="{h}" heightRelTo="ABSOLUTE" protect="0"/><hp:pos treatAsChar="1" affectLSpacing="0" flowWithText="1" allowOverlap="0" holdAnchorAndSO="0" vertRelTo="PARA" horzRelTo="COLUMN" vertAlign="TOP" horzAlign="LEFT" vertOffset="0" horzOffset="0"/><hp:outMargin left="0" right="0" top="0" bottom="1134"/><hp:inMargin left="141" right="141" top="141" bottom="141"/>{trs}</hp:tbl>"#,
        rc = rows.len(),
        cc = per_row + 1,
        bf = st.cell_fill,
        h = ROW_H * rows.len() as i64,
    )
}

/// 1번 블록의 첫 문단(발문)에서 번호·발문 모양을 읽고, 굵은 글자·본문·가운데 문단·칸 테두리를 더한다.
fn make_styles(header: &mut String, first_block: &str) -> Result<Styles> {
    let p_start = first_block.find("<hp:p ").context("1번 문항 블록에 문단이 없습니다")?;
    let p_end = xml::element_end(first_block, p_start, "hp:p").context("문단 끝")?;
    let stem = &first_block[p_start..p_end];
    let stem_para = xml::attr(&stem[..stem.find('>').unwrap_or(0)], "paraPrIDRef").unwrap_or("0").to_string();
    let runs: Vec<String> =
        Regex::new(r#"<hp:run charPrIDRef="(\d+)">"#).unwrap().captures_iter(stem).map(|c| c[1].to_string()).collect();
    let num_char = runs.first().cloned().unwrap_or_else(|| "0".into());
    let text_char = runs.get(1).cloned().unwrap_or_else(|| num_char.clone());

    let text_xml = item_xml(header, "hh:charPr", &text_char).context("발문 글자 모양")?;
    let bold_char = add_item(header, "hh:charProperties", "hh:charPr", |id| {
        let x = set_id(&text_xml, id);
        if x.contains("<hh:bold/>") {
            x
        } else if let Some(p) = x.find("<hh:underline") {
            format!("{}<hh:bold/>{}", &x[..p], &x[p..])
        } else {
            x.replace("</hh:charPr>", "<hh:bold/></hh:charPr>")
        }
    })?;

    let stem_xml = item_xml(header, "hh:paraPr", &stem_para).context("발문 문단 모양")?;
    let flat = Regex::new(r#"<hc:(intent|left) value="-?\d+""#)
        .unwrap()
        .replace_all(&stem_xml, r#"<hc:$1 value="0""#)
        .into_owned();
    let body_para = add_item(header, "hh:paraProperties", "hh:paraPr", |id| set_id(&flat, id))?;
    let center = Regex::new(r#"<hc:(prev|next) value="-?\d+""#)
        .unwrap()
        .replace_all(&flat.replace(r#"horizontal="JUSTIFY""#, r#"horizontal="CENTER""#), r#"<hc:$1 value="0""#)
        .into_owned();
    let center = Regex::new(r#"horizontal="\w+""#).unwrap().replace(&center, r#"horizontal="CENTER""#).into_owned();
    let center_para = add_item(header, "hh:paraProperties", "hh:paraPr", |id| set_id(&center, id))?;

    let cell_fill = add_item(header, "hh:borderFills", "hh:borderFill", |id| border_fill(id, "#FFFFFF"))?;
    let head_fill = add_item(header, "hh:borderFills", "hh:borderFill", |id| border_fill(id, "#E8E8E8"))?;
    Ok(Styles {
        stem_para,
        body_para,
        center_para,
        num_char,
        text_char,
        bold_char,
        cell_fill,
        head_fill,
        math: Math::default(),
    })
}

/// 얇은 실선 네 변 + 채우기. 흰 칸은 단 사이 구분선이 정답 상자를 지나가지 않게 가린다.
fn border_fill(id: u32, face: &str) -> String {
    format!(
        r##"<hh:borderFill id="{id}" threeD="0" shadow="0" centerLine="NONE" breakCellSeparateLine="0"><hh:slash type="NONE" Crooked="0" isCounter="0"/><hh:backSlash type="NONE" Crooked="0" isCounter="0"/><hh:leftBorder type="SOLID" width="0.12 mm" color="#000000"/><hh:rightBorder type="SOLID" width="0.12 mm" color="#000000"/><hh:topBorder type="SOLID" width="0.12 mm" color="#000000"/><hh:bottomBorder type="SOLID" width="0.12 mm" color="#000000"/><hh:diagonal type="SOLID" width="0.1 mm" color="#000000"/><hc:fillBrush><hc:winBrush faceColor="{face}" hatchColor="#999999" alpha="0"/></hc:fillBrush></hh:borderFill>"##
    )
}

pub(crate) fn item_xml(header: &str, tag: &str, id: &str) -> Option<String> {
    let re = Regex::new(&format!(r#"(?s)<{tag} id="{id}"[ >].*?</{tag}>"#)).ok()?;
    re.find(header).map(|m| m.as_str().to_string())
}

pub(crate) fn set_id(x: &str, id: u32) -> String {
    Regex::new(r#"^(<[\w:]+ id=")\d+"#).unwrap().replace(x, format!("${{1}}{id}")).into_owned()
}

/// 목록(`list`) 끝에 새 항목을 더하고 itemCnt를 늘린다. 새 번호를 돌려준다.
pub(crate) fn add_item(header: &mut String, list: &str, tag: &str, make: impl FnOnce(u32) -> String) -> Result<String> {
    let max = Regex::new(&format!(r#"<{tag} id="(\d+)""#))
        .unwrap()
        .captures_iter(header)
        .filter_map(|c| c[1].parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    let id = max + 1;
    let close = format!("</{list}>");
    let pos = header.find(&close).with_context(|| format!("header.xml에 {list}가 없습니다"))?;
    header.insert_str(pos, &make(id));
    let cnt = Regex::new(&format!(r#"<{list} itemCnt="(\d+)""#)).unwrap();
    *header = cnt
        .replace(header, |c: &regex::Captures| format!("<{list} itemCnt=\"{}\"", c[1].parse::<u32>().unwrap_or(0) + 1))
        .into_owned();
    Ok(id.to_string())
}

/// 이제 쓰지 않는 그림(BinData)과 목록 항목을 뺀다.
pub(crate) fn drop_unused_images(pkg: &mut Hwpx) -> Result<usize> {
    let used: String = pkg
        .entries
        .iter()
        .filter(|e| e.name.starts_with("Contents/") && e.name.ends_with(".xml"))
        .map(|e| String::from_utf8_lossy(&e.data).into_owned())
        .collect();
    let id_of = |name: &str| name["BinData/".len()..].split('.').next().unwrap_or("").to_string();
    let unused: Vec<String> = pkg
        .entries
        .iter()
        .filter(|e| e.name.starts_with("BinData/"))
        .map(|e| id_of(&e.name))
        .filter(|id| !used.contains(&format!("binaryItemIDRef=\"{id}\"")))
        .collect();
    if unused.is_empty() {
        return Ok(0);
    }
    pkg.entries.retain(|e| !(e.name.starts_with("BinData/") && unused.contains(&id_of(&e.name))));
    if let Ok(hpf) = pkg.text("Contents/content.hpf") {
        let mut hpf = hpf;
        for id in &unused {
            let re = Regex::new(&format!(r#"<opf:item [^>]*id="{}"[^>]*/>"#, regex::escape(id))).unwrap();
            hpf = re.replace_all(&hpf, "").into_owned();
        }
        pkg.set_text("Contents/content.hpf", hpf);
    }
    Ok(unused.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_item_bumps_count_and_id() {
        let mut h = r#"<hh:borderFills itemCnt="2"><hh:borderFill id="1"></hh:borderFill><hh:borderFill id="2"></hh:borderFill></hh:borderFills>"#.to_string();
        let id = add_item(&mut h, "hh:borderFills", "hh:borderFill", |id| border_fill(id, "#FFFFFF")).unwrap();
        assert_eq!(id, "3");
        assert!(h.contains(r#"<hh:borderFills itemCnt="3">"#));
        assert!(h.contains(r#"<hh:borderFill id="3""#));
    }

    #[test]
    fn answer_table_has_rows_per_ten() {
        let st = Styles {
            stem_para: "1".into(),
            body_para: "2".into(),
            center_para: "3".into(),
            num_char: "4".into(),
            text_char: "5".into(),
            bold_char: "6".into(),
            cell_fill: "7".into(),
            head_fill: "8".into(),
            math: Math::default(),
        };
        let t = answer_table(&vec!["②".to_string(); 13], 32740, &st);
        assert!(t.contains(r#"rowCnt="4""#));
        assert!(t.contains("13"));
        assert_eq!(t.matches("<hp:tc ").count(), 4 * 11);
        // 칸 너비 합이 단 너비와 같다
        let w: i64 = Regex::new(r#"<hp:cellSz width="(\d+)""#)
            .unwrap()
            .captures_iter(t.split("</hp:tr>").next().unwrap())
            .map(|c| c[1].parse::<i64>().unwrap())
            .sum();
        assert_eq!(w, 32740);
    }
}
