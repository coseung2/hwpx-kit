//! 시험지 구조 읽기: 쪽·단 치수, 최상위 문단, 문항 블록.

use hwpx_common::xml;
use regex::Regex;
use std::sync::LazyLock;

pub use hwpx_common::{mm, to_mm};

#[derive(Debug, Clone, serde::Serialize)]
pub struct Layout {
    pub page_w: i64,
    pub page_h: i64,
    pub cols: i64,
    pub col_gap: i64,
    pub col_w: i64,
    pub col_h: i64,
}

impl Layout {
    pub fn read(sec: &str) -> Layout {
        let num = |tag: Option<(usize, &str)>, a: &str, d: i64| -> i64 {
            tag.and_then(|(_, t)| xml::attr(t, a)).and_then(|v| v.parse().ok()).unwrap_or(d)
        };
        let page = xml::first_open_tag(sec, "hp:pagePr");
        let margin = xml::first_open_tag(sec, "hp:margin");
        let (w, h) = (num(page, "width", 59528), num(page, "height", 84188));
        let (l, r, t, b) =
            (num(margin, "left", 0), num(margin, "right", 0), num(margin, "top", 0), num(margin, "bottom", 0));
        let (hd, ft) = (num(margin, "header", 0), num(margin, "footer", 0));
        // 본문 단 정의: 첫 문항까지 나온 최상위 colPr 중 마지막 것(제목은 1단, 문항은 2단인 문서).
        // 문항이 없으면 첫 문단의 colPr.
        let paras = read_paras(sec);
        let mut first = paras.first().map(|p| xml::strip_nested(&sec[p.start..p.end])).unwrap_or_default();
        if let Some(q) = paras.iter().position(|p| p.qnum.is_some())
            && let Some(p) = paras[..=q].iter().rev().find(|p| p.top_colpr)
        {
            first = xml::strip_nested(&sec[p.start..p.end]);
        }
        let col = xml::first_open_tag(&first, "hp:colPr");
        let cols = num(col, "colCount", 1).max(1);
        let gap = num(col, "sameGap", 0);
        let body_w = w - l - r;
        Layout {
            page_w: w,
            page_h: h,
            cols,
            col_gap: gap,
            col_w: (body_w - gap * (cols - 1)) / cols,
            col_h: h - t - b - hd - ft,
        }
    }
}

static QNUM_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*(\d{1,2})\.(?:\s|$)").unwrap());
const OBJECT_TAGS: &[&str] = &[
    "<hp:tbl ",
    "<hp:pic ",
    "<hp:rect ",
    "<hp:ellipse ",
    "<hp:line ",
    "<hp:container ",
    "<hp:equation ",
    "<hp:ole ",
    "<hp:ctrl>",
    "<hp:textart ",
    "<hp:polygon ",
    "<hp:curve ",
    "<hp:arc ",
    "<hp:connectLine ",
    "<hp:secPr ",
];

#[derive(Debug, Clone)]
pub struct Para {
    pub start: usize,
    pub end: usize,
    pub text: String,
    pub empty: bool,
    pub col_break: bool,
    pub page_break: bool,
    pub top_colpr: bool,
    pub qnum: Option<u32>,
    /// 이미 블록 표로 감싼 문항인가
    pub wrapped: bool,
    /// 1행 1열·쪼개짐 없음 표 하나뿐인 문단(블록 표)
    pub is_wrapper: bool,
    pub height: Option<i64>,
    /// 구역 정의(secPr)를 품은 문단: 옮기면 안 된다
    pub anchor: bool,
}

pub fn read_paras(sec: &str) -> Vec<Para> {
    xml::top_level_paras(sec)
        .into_iter()
        .map(|(s, e)| {
            let p = &sec[s..e];
            let open = &p[..p.find('>').unwrap() + 1];
            let direct = xml::strip_nested(p);
            let text = xml::text_of(p, false);
            let has_obj = OBJECT_TAGS.iter().any(|t| p.contains(t));
            let mut qnum = QNUM_RE.captures(&text).and_then(|c| c[1].parse().ok());
            let mut wrapped = false;
            let is_wrapper = text.trim().is_empty() && is_wrapper_para(p);
            if qnum.is_none()
                && is_wrapper
                && let Some(n) = wrapper_qnum(p)
            {
                qnum = Some(n);
                wrapped = true;
            }
            let height = xml::para_height(p).or_else(|| Some(estimate_height(p, &text)));
            Para {
                start: s,
                end: e,
                empty: text.trim().is_empty() && !has_obj,
                col_break: xml::attr(open, "columnBreak") == Some("1"),
                page_break: xml::attr(open, "pageBreak") == Some("1"),
                top_colpr: direct.contains("<hp:colPr "),
                text,
                qnum,
                wrapped,
                is_wrapper,
                height,
                anchor: direct.contains("<hp:secPr "),
            }
        })
        .collect()
}

/// 줄 배치 정보가 없을 때 높이 어림: 글자처럼 놓인 표·그림 높이 + 글줄 수 × 줄 높이.
fn estimate_height(p: &str, text: &str) -> i64 {
    let direct = xml::strip_nested(p);
    let mut objs = 0i64;
    for tag in ["hp:tbl", "hp:pic"] {
        let open = format!("<{tag} ");
        let mut i = 0;
        while let Some(off) = p[i..].find(&open) {
            let st = i + off;
            // 최상위(중첩 아님) 개체만
            let before = &p[..st];
            if before.matches("<hp:subList").count() == before.matches("</hp:subList>").count() {
                let h = xml::first_open_tag(&p[st..], "hp:sz")
                    .and_then(|(_, t)| xml::attr(t, "height"))
                    .and_then(|v| v.parse::<i64>().ok())
                    .unwrap_or(0);
                let m = xml::first_open_tag(&p[st..], "hp:outMargin")
                    .map(|(_, t)| {
                        xml::attr(t, "top").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0)
                            + xml::attr(t, "bottom").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0)
                    })
                    .unwrap_or(0);
                objs += h + m;
            }
            i = st + open.len();
        }
    }
    let _ = direct;
    let chars = text.chars().count() as i64;
    let lines = if chars == 0 { if objs > 0 { 0 } else { 1 } } else { (chars * 1000 + 31_000) / 32_000 };
    objs + lines * 1700
}

fn is_wrapper_para(p: &str) -> bool {
    let Some((_, tbl)) = xml::first_open_tag(p, "hp:tbl") else { return false };
    xml::attr(tbl, "rowCnt") == Some("1")
        && xml::attr(tbl, "colCnt") == Some("1")
        && xml::attr(tbl, "pageBreak") == Some("NONE")
        && xml::strip_nested(p).matches("<hp:tbl ").count() == 1
}

/// 문단이 "1행 1열·쪼개짐 없음" 표 하나로 감싼 문항이면 그 번호.
fn wrapper_qnum(p: &str) -> Option<u32> {
    let (s, e) = wrapped_stem(p)?;
    QNUM_RE.captures(&xml::text_of(&p[s..e], false)).and_then(|c| c[1].parse().ok())
}

/// 블록 표로 감싼 문항 문단에서 번호로 시작하는 셀 안 문단의 [시작, 끝) 위치.
/// 앞에 놓인 '5지선다형'·'단답형' 같은 구역 이름 상자 문단은 건너뛴다.
pub fn wrapped_stem(p: &str) -> Option<(usize, usize)> {
    let (st, tbl) = xml::first_open_tag(p, "hp:tbl")?;
    if xml::attr(tbl, "rowCnt") != Some("1")
        || xml::attr(tbl, "colCnt") != Some("1")
        || xml::attr(tbl, "pageBreak") != Some("NONE")
    {
        return None;
    }
    let end = xml::element_end(p, st, "hp:tbl")?;
    let inner = &p[st..end];
    let mut i = inner.find("<hp:subList")?;
    while let Some(off) = inner[i..].find("<hp:p ") {
        let ps = i + off;
        let pe = xml::element_end(inner, ps, "hp:p")?;
        let t = xml::text_of(&inner[ps..pe], false);
        if !t.trim().is_empty() {
            return QNUM_RE.is_match(&t).then_some((st + ps, st + pe));
        }
        if !inner[ps..pe].contains("<hp:tbl ") {
            return None;
        }
        i = pe;
    }
    None
}

#[derive(Debug, Clone)]
pub struct Block {
    pub qnum: u32,
    /// 최상위 문단 번호 구간 [first, last)
    pub first: usize,
    pub last: usize,
}

pub struct Exam {
    pub layout: Layout,
    pub paras: Vec<Para>,
    pub blocks: Vec<Block>,
    pub tail_start: usize,
}

impl Exam {
    pub fn read(sec: &str) -> Exam {
        let layout = Layout::read(sec);
        let paras = read_paras(sec);
        let starts: Vec<usize> = paras.iter().enumerate().filter(|(_, p)| p.qnum.is_some()).map(|(i, _)| i).collect();
        // 꼬리: 마지막 문항 뒤에서 '확인 사항' 상자나 단 정의가 나오는 곳
        let mut tail_start = paras.len();
        if let Some(&last_q) = starts.last() {
            for (i, p) in paras.iter().enumerate().skip(last_q + 1) {
                if p.top_colpr || p.page_break {
                    tail_start = i;
                    break;
                }
            }
            if tail_start == paras.len() {
                // 확인 사항 상자가 따로 있는 문단
                for i in (last_q + 1..paras.len()).rev() {
                    if paras[i].text.is_empty()
                        && hwpx_common::xml::text_of(&sec[paras[i].start..paras[i].end], true).contains("확인 사항")
                    {
                        tail_start = i;
                    }
                }
            }
        }
        let blocks = starts
            .iter()
            .enumerate()
            .map(|(k, &s)| Block {
                qnum: paras[s].qnum.unwrap(),
                first: s,
                last: starts.get(k + 1).copied().unwrap_or(tail_start).min(tail_start).max(s + 1),
            })
            .collect();
        Exam { layout, paras, blocks, tail_start }
    }

    pub fn block_height(&self, b: &Block) -> Option<i64> {
        let mut sum = 0;
        for p in &self.paras[b.first..b.last] {
            if p.empty {
                continue;
            }
            sum += p.height?;
        }
        Some(sum)
    }
}
