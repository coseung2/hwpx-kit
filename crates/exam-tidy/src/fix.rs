//! 정리본 만들기: 문항 블록화(R1·R3), 빈 문단·수동 나눔 제거(R4), 그림 정규화(R5·R6).

use crate::model::{Exam, mm, to_mm};
use crate::pic;
use anyhow::Result;
use hwpx_common::{pkg::Hwpx, xml};
use regex::Regex;
use serde::Serialize;

#[derive(Debug, Clone)]
pub struct FixOptions {
    pub gap_top_mm: f64,
    pub gap_bottom_mm: f64,
    pub pic_width_mm: Option<f64>,
    pub keep_breaks: bool,
    /// 수식 기본 크기를 이 값(pt)으로 통일. 없으면 문서에서 가장 많이 쓴 크기
    pub eq_pt: Option<f64>,
    /// 수식 글꼴. 없으면 문서에서 가장 많이 쓴 글꼴
    pub eq_font: Option<String>,
    /// 쪽번호 옆 숫자로 고정된 전체 쪽수를 자동 번호로 바꾼다 (묶음 시험지는 끄고 둔다)
    pub auto_total_pages: bool,
}

#[derive(Debug, Default, Serialize)]
pub struct FixReport {
    pub questions: usize,
    pub wrapped: usize,
    pub too_tall: Vec<u32>,
    pub empty_removed: usize,
    pub breaks_removed: usize,
    pub pictures_fixed: usize,
    pub floating_split: usize,
    pub total_page_fields: usize,
    pub boxes_raised: usize,
    pub equations: crate::eq::EqFixReport,
}

/// 테두리·채우기 없는 borderFill id. 없으면 header.xml에 새로 만든다.
pub(crate) fn borderless_fill(header: &mut String) -> String {
    let re = Regex::new(r#"(?s)<hh:borderFill id="(\d+)".*?</hh:borderFill>"#).unwrap();
    let mut max_id = 0u32;
    for c in re.captures_iter(header) {
        let id: u32 = c[1].parse().unwrap_or(0);
        max_id = max_id.max(id);
        let b = &c[0];
        let all_none = ["left", "right", "top", "bottom"]
            .iter()
            .all(|side| b.contains(&format!("<hh:{side}Border type=\"NONE\"")));
        if all_none && !b.contains("fillBrush") && !b.contains("Border type=\"SOLID\"") {
            return c[1].to_string();
        }
    }
    let id = max_id + 1;
    let new = format!(
        r##"<hh:borderFill id="{id}" threeD="0" shadow="0" centerLine="NONE" breakCellSeparateLine="0"><hh:slash type="NONE" Crooked="0" isCounter="0"/><hh:backSlash type="NONE" Crooked="0" isCounter="0"/><hh:leftBorder type="NONE" width="0.1 mm" color="#000000"/><hh:rightBorder type="NONE" width="0.1 mm" color="#000000"/><hh:topBorder type="NONE" width="0.1 mm" color="#000000"/><hh:bottomBorder type="NONE" width="0.1 mm" color="#000000"/><hh:diagonal type="SOLID" width="0.1 mm" color="#000000"/></hh:borderFill>"##
    );
    if let Some(p) = header.find("</hh:borderFills>") {
        header.insert_str(p, &new);
        let cnt = Regex::new(r#"<hh:borderFills itemCnt="(\d+)""#).unwrap();
        *header = cnt
            .replace(header, |c: &regex::Captures| {
                format!("<hh:borderFills itemCnt=\"{}\"", c[1].parse::<u32>().unwrap_or(0) + 1)
            })
            .into_owned();
    }
    id.to_string()
}

/// 이미 감싼 문항이면 셀 안 문단들을, 아니면 그대로.
fn unwrap_block(p: &str) -> Option<String> {
    let sub = p.find("<hp:subList")?;
    let end = xml::element_end(p, sub, "hp:subList")?;
    let gt = p[sub..].find('>')? + sub + 1;
    Some(p[gt..end - "</hp:subList>".len()].to_string())
}

fn split_paras(s: &str) -> Vec<String> {
    let mut v = Vec::new();
    let mut i = 0;
    while let Some(off) = s[i..].find("<hp:p ") {
        let st = i + off;
        let Some(e) = xml::element_end(s, st, "hp:p") else { break };
        v.push(s[st..e].to_string());
        i = e;
    }
    v
}

fn is_empty_para(p: &str) -> bool {
    xml::text_of(p, false).trim().is_empty()
        && ![
            "<hp:tbl ",
            "<hp:pic ",
            "<hp:rect ",
            "<hp:ctrl>",
            "<hp:equation ",
            "<hp:container ",
            "<hp:ole ",
            "<hp:line ",
        ]
        .iter()
        .any(|t| p.contains(t))
}

pub fn fix(pkg: &mut Hwpx, opt: &FixOptions) -> Result<FixReport> {
    let mut rep = FixReport::default();
    let mut header = pkg.text("Contents/header.xml")?;
    let bf = borderless_fill(&mut header);
    pkg.set_text("Contents/header.xml", header);

    let sec_name = "Contents/section0.xml";
    let (sec, split) = crate::page::split_floating(&pkg.text(sec_name)?);
    rep.floating_split = split;
    let exam = Exam::read(&sec);
    let lay = exam.layout.clone();
    if exam.blocks.is_empty() {
        anyhow::bail!("문항 번호(예: '1.')로 시작하는 문단을 찾지 못해 정리할 수 없습니다.");
    }
    rep.questions = exam.blocks.len();

    let id_re = Regex::new(r#"<hp:(?:tbl|pic|rect|container) id="(\d+)""#).unwrap();
    let mut next_id: u64 =
        id_re.captures_iter(&sec).filter_map(|c| c[1].parse::<u64>().ok()).max().unwrap_or(1_900_000_000) + 1;
    let z_re = Regex::new(r#"zOrder="(\d+)""#).unwrap();
    let mut next_z: u64 = z_re.captures_iter(&sec).filter_map(|c| c[1].parse::<u64>().ok()).max().unwrap_or(0) + 1;
    let charpr_re = Regex::new(r#"<hp:run charPrIDRef="(\d+)""#).unwrap();

    let first = &exam.paras[exam.blocks[0].first];
    let mut out = String::with_capacity(sec.len());
    out.push_str(&sec[..first.start]);

    for (k, b) in exam.blocks.iter().enumerate() {
        // 구역 정의(secPr)를 품은 첫 문단은 그 자리에 두고 나머지만 묶는다
        let body_first = if exam.paras[b.first].anchor { b.first + 1 } else { b.first };
        if body_first > b.first {
            out.push_str(&sec[exam.paras[b.first].start..exam.paras[b.first].end]);
        }
        let src_paras: Vec<String> = exam.paras[body_first..b.last]
            .iter()
            .flat_map(|p| {
                let x = &sec[p.start..p.end];
                if p.is_wrapper { split_paras(&unwrap_block(x).unwrap_or_default()) } else { vec![x.to_string()] }
            })
            .collect();
        if src_paras.is_empty() {
            continue;
        }
        let height = exam.block_height(&crate::model::Block { qnum: b.qnum, first: body_first, last: b.last });
        let mut paras = Vec::new();
        for p in src_paras {
            if is_empty_para(&p) {
                rep.empty_removed += 1;
                continue;
            }
            let gt = p.find('>').unwrap() + 1;
            let mut open = p[..gt].to_string();
            if !opt.keep_breaks {
                for a in ["columnBreak", "pageBreak"] {
                    if xml::attr(&open, a) == Some("1") {
                        open = xml::set_attr(&open, a, "0");
                        rep.breaks_removed += 1;
                    }
                }
            }
            let body = fix_pictures(pkg, &p[gt..], &lay, opt, &mut rep);
            paras.push(xml::strip_linesegs(&format!("{open}{body}")));
        }
        let charpr = charpr_re.captures(&paras.concat()).map(|c| c[1].to_string()).unwrap_or_else(|| "0".into());
        let too_tall = height.map(|h| h > lay.col_h * 95 / 100).unwrap_or(false);
        if too_tall {
            rep.too_tall.push(b.qnum);
            out.push_str(&paras.concat());
            continue;
        }
        let top = if k == 0 { 0 } else { mm(opt.gap_top_mm) };
        let gap = (top, mm(opt.gap_bottom_mm));
        out.push_str(&wrap_question(&paras.concat(), lay.col_w, gap, &bf, &charpr, next_id, next_z));
        next_id += 1;
        next_z += 1;
        rep.wrapped += 1;
    }
    if exam.tail_start < exam.paras.len() {
        out.push_str(&sec[exam.paras[exam.tail_start].start..]);
    } else {
        out.push_str(&sec[exam.paras.last().unwrap().end..]);
    }
    pkg.set_text(sec_name, out);
    let sec = pkg.text(sec_name)?;
    let (sec, eqrep) = crate::eq::fix(&sec, opt.eq_pt.map(|p| (p * 100.0).round() as u32), opt.eq_font.as_deref());
    pkg.set_text(sec_name, sec);
    rep.equations = eqrep;
    let (totals, raised) = crate::page::apply(pkg, opt.auto_total_pages)?;
    rep.total_page_fields = totals;
    rep.boxes_raised = raised;
    let _ = to_mm;
    Ok(rep)
}

pub(crate) fn wrap_question(
    inner: &str,
    w: i64,
    (top, bottom): (i64, i64),
    bf: &str,
    charpr: &str,
    id: u64,
    z: u64,
) -> String {
    // 셀 높이는 최솟값이다. 한글이 내용 높이에 맞춰 늘린다.
    let h = mm(1.0);
    format!(
        r#"<hp:p id="2147483648" paraPrIDRef="0" styleIDRef="0" pageBreak="0" columnBreak="0" merged="0"><hp:run charPrIDRef="{charpr}"><hp:tbl id="{id}" zOrder="{z}" numberingType="NONE" textWrap="TOP_AND_BOTTOM" textFlow="BOTH_SIDES" lock="0" dropcapstyle="None" pageBreak="NONE" repeatHeader="0" rowCnt="1" colCnt="1" cellSpacing="0" borderFillIDRef="{bf}" noAdjust="0"><hp:sz width="{w}" widthRelTo="ABSOLUTE" height="{h}" heightRelTo="ABSOLUTE" protect="0"/><hp:pos treatAsChar="1" affectLSpacing="0" flowWithText="1" allowOverlap="0" holdAnchorAndSO="0" vertRelTo="PARA" horzRelTo="COLUMN" vertAlign="TOP" horzAlign="LEFT" vertOffset="0" horzOffset="0"/><hp:outMargin left="0" right="0" top="{top}" bottom="{bottom}"/><hp:inMargin left="0" right="0" top="0" bottom="0"/><hp:tr><hp:tc name="" header="0" hasMargin="1" protect="0" editable="0" dirty="1" borderFillIDRef="{bf}"><hp:subList id="" textDirection="HORIZONTAL" lineWrap="BREAK" vertAlign="TOP" linkListIDRef="0" linkListNextIDRef="0" textWidth="0" textHeight="0" hasTextRef="0" hasNumRef="0">{inner}</hp:subList><hp:cellAddr colAddr="0" rowAddr="0"/><hp:cellSpan colSpan="1" rowSpan="1"/><hp:cellSz width="{w}" height="{h}"/><hp:cellMargin left="0" right="0" top="0" bottom="0"/></hp:tc></hp:tr></hp:tbl><hp:t/></hp:run></hp:p>"#,
    )
}

/// 문단 본문 안 그림: 비율 복원, 폭 제한·통일, 글자처럼·위아래 배치.
fn fix_pictures(pkg: &Hwpx, body: &str, lay: &crate::model::Layout, opt: &FixOptions, rep: &mut FixReport) -> String {
    let spans = pic::spans(body);
    if spans.is_empty() {
        return body.to_string();
    }
    // 중첩(표 셀 안) 그림인지: 그림 앞까지 subList가 열려 있으면 중첩
    let nested_at = |pos: usize| -> bool {
        let before = &body[..pos];
        before.matches("<hp:subList").count() > before.matches("</hp:subList>").count()
    };
    let mut out = String::with_capacity(body.len());
    let mut i = 0;
    for (s, e) in spans {
        out.push_str(&body[i..s]);
        let x = &body[s..e];
        let p = pic::Pic::read(x, pkg);
        let nested = nested_at(s);
        let mut w = p.w;
        if !nested {
            if let Some(t) = opt.pic_width_mm {
                w = mm(t);
            }
            w = w.min(lay.col_w);
        }
        let h = match p.true_ratio {
            Some(r) if p.distortion().map(|d| d > crate::check::TOLERANCE_DISTORT).unwrap_or(false) || w != p.w => {
                (w as f64 / r).round() as i64
            }
            _ if w != p.w && p.w > 0 => p.h * w / p.w,
            _ => p.h,
        };
        let floating = matches!(p.wrap.as_str(), "SQUARE" | "TIGHT" | "THROUGH");
        if w != p.w || h != p.h || floating || (!nested && !p.treat_as_char) {
            out.push_str(&pic::rewrite(x, w, h, p.org_w, p.org_h));
            rep.pictures_fixed += 1;
        } else {
            out.push_str(x);
        }
        i = e;
    }
    out.push_str(&body[i..]);
    out
}
