//! 수식 점검·정리 (docs/equation-rules.md E1~E4).
//!
//! - 크기(baseUnit)·글꼴이 문서의 대부분과 다른 수식
//! - 글자처럼 취급되지 않은(떠 있는) 수식
//! - 수식이 든 선지 표에서 행 높이가 서로 다른 것
//! - 본문 글자에 `^`, `_`로 흉내 낸 수식

use crate::check::Finding;
use hwpx_common::{equation, xml};
use serde::Serialize;
use std::collections::HashMap;

fn f(code: &'static str, level: &'static str, message: String) -> Finding {
    Finding { code, level, question: None, message }
}

/// 문서에서 가장 많이 쓴 값
fn mode<T: std::hash::Hash + Eq + Clone>(v: impl Iterator<Item = T>) -> Option<T> {
    let mut m: HashMap<T, usize> = HashMap::new();
    for x in v {
        *m.entry(x).or_default() += 1;
    }
    m.into_iter().max_by_key(|(_, n)| *n).map(|(x, _)| x)
}

fn short(s: &str) -> String {
    let t: String = s.chars().take(24).collect();
    if s.chars().count() > 24 { format!("{t}…") } else { t }
}

/// 선지 표 하나: (표 시작 위치, 끝, (행 위치, 행 높이)들)
type ChoiceTable = (usize, usize, Vec<(usize, i64)>);

/// 선지 표: 첫 열에 ①~⑤가 있는 표.
fn choice_tables(sec: &str) -> Vec<ChoiceTable> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(off) = sec[i..].find("<hp:tbl ") {
        let st = i + off;
        let Some(e) = xml::element_end(sec, st, "hp:tbl") else { break };
        let t = &sec[st..e];
        let inner_tables = t[8..].matches("<hp:tbl ").count();
        if inner_tables == 0 && t.contains("<hp:equation ") && ["①", "②", "③"].iter().all(|c| t.contains(c)) {
            // 각 행의 첫 셀 높이 (cellSz 위치, 높이)
            let mut rows = Vec::new();
            let mut j = 0;
            while let Some(o) = t[j..].find("<hp:tr>") {
                let rs = j + o;
                let re = t[rs..].find("</hp:tr>").map(|x| rs + x).unwrap_or(t.len());
                if let Some(c) = t[rs..re].find("<hp:cellSz ") {
                    let cpos = rs + c;
                    let tag_end = t[cpos..].find("/>").map(|x| cpos + x + 2).unwrap_or(cpos);
                    let h = xml::attr(&t[cpos..tag_end], "height").and_then(|v| v.parse().ok()).unwrap_or(0);
                    rows.push((st + cpos, h));
                }
                j = re;
            }
            out.push((st, e, rows));
        }
        i = st + 8;
    }
    out
}

pub fn check(sec: &str) -> Vec<Finding> {
    let mut out = Vec::new();
    let eqs: Vec<equation::EqInfo> =
        equation::spans(sec).into_iter().map(|(s, e)| equation::read(&sec[s..e])).collect();
    if !eqs.is_empty() {
        let unit = mode(eqs.iter().map(|e| e.base_unit)).unwrap_or(1000);
        let font = mode(eqs.iter().map(|e| e.font.clone())).unwrap_or_default();
        let off_size: Vec<_> = eqs.iter().filter(|e| e.base_unit != unit).collect();
        if !off_size.is_empty() {
            out.push(f(
                "L14",
                "warn",
                format!(
                    "수식 {}개의 크기가 다른 수식들({:.1}pt)과 다릅니다. 예: {} ({:.1}pt)",
                    off_size.len(),
                    unit as f64 / 100.0,
                    short(&off_size[0].script),
                    off_size[0].base_unit as f64 / 100.0
                ),
            ));
        }
        let off_font: Vec<_> = eqs.iter().filter(|e| e.font != font).collect();
        if !off_font.is_empty() {
            out.push(f(
                "L15",
                "warn",
                format!(
                    "수식 {}개의 글꼴이 다른 수식들({font})과 다릅니다. 예: {} ({})",
                    off_font.len(),
                    short(&off_font[0].script),
                    off_font[0].font
                ),
            ));
        }
        let floating: Vec<_> = eqs.iter().filter(|e| !e.treat_as_char).collect();
        if !floating.is_empty() {
            out.push(f(
                "L16",
                "error",
                format!(
                    "떠 있는 수식이 {}개 있습니다(글자처럼 취급 아님). 예: {}",
                    floating.len(),
                    short(&floating[0].script)
                ),
            ));
        }
    }
    for (_, _, rows) in choice_tables(sec) {
        let hs: Vec<i64> = rows.iter().map(|r| r.1).collect();
        if let (Some(mx), Some(mn)) = (hs.iter().max(), hs.iter().min())
            && mx - mn > 141
        {
            out.push(f(
                "L17",
                "warn",
                format!(
                    "수식이 든 선지 표의 행 높이가 서로 다릅니다({:.1}~{:.1}mm).",
                    hwpx_common::to_mm(*mn),
                    hwpx_common::to_mm(*mx)
                ),
            ));
        }
    }
    // 글자로 흉내 낸 수식: 본문 글자에 ^ 또는 _ (예: x^2, h_0)
    let re = regex::Regex::new(r"(?s)<hp:t(?:\s[^>]*)?>([^<]*)</hp:t>").unwrap();
    let fake: Vec<String> = re
        .captures_iter(sec)
        .map(|c| c[1].to_string())
        .filter(|t| regex::Regex::new(r"[A-Za-z0-9)]\s?[\^_]\s?[{A-Za-z0-9(]").unwrap().is_match(t))
        .collect();
    if !fake.is_empty() {
        out.push(f(
            "L18",
            "warn",
            format!(
                "본문 글자에 ^ 또는 _로 쓴 수식이 {}곳 있습니다. 수식 개체로 바꾸세요. 예: {}",
                fake.len(),
                short(&fake[0])
            ),
        ));
    }
    out
}

#[derive(Debug, Default, Serialize)]
pub struct EqFixReport {
    pub resized: usize,
    pub refonted: usize,
    pub inlined: usize,
    pub choice_rows: usize,
}

/// 크기·글꼴을 문서 대부분(또는 지정값)에 맞추고, 글자처럼 배치하고, 선지 표 행 높이를 맞춘다.
pub fn fix(sec: &str, base_unit: Option<u32>, font: Option<&str>) -> (String, EqFixReport) {
    let mut rep = EqFixReport::default();
    let spans = equation::spans(sec);
    if spans.is_empty() && choice_tables(sec).is_empty() {
        return (sec.to_string(), rep);
    }
    let infos: Vec<equation::EqInfo> = spans.iter().map(|&(s, e)| equation::read(&sec[s..e])).collect();
    let unit = base_unit.or_else(|| mode(infos.iter().map(|e| e.base_unit))).unwrap_or(1000);
    let font = font
        .map(|s| s.to_string())
        .or_else(|| mode(infos.iter().map(|e| e.font.clone())))
        .unwrap_or(equation::DEFAULT_FONT.into());
    let mut out = String::with_capacity(sec.len());
    let mut last = 0;
    for (k, &(s, e)) in spans.iter().enumerate() {
        out.push_str(&sec[last..s]);
        let info = &infos[k];
        let mut x = sec[s..e].to_string();
        if info.base_unit != unit && info.base_unit > 0 {
            // 크기는 기본 크기에 비례: 폭·높이를 같은 비율로
            let r = unit as f64 / info.base_unit as f64;
            let (w, h) = ((info.width as f64 * r).round() as i64, (info.height as f64 * r).round() as i64);
            x = xml::map_open_tags(&x, "hp:equation", |t| xml::set_attr(t, "baseUnit", &unit.to_string()));
            x = xml::map_open_tags(&x, "hp:sz", |t| {
                xml::set_attr(&xml::set_attr(t, "width", &w.to_string()), "height", &h.to_string())
            });
            rep.resized += 1;
        }
        if info.font != font {
            x = xml::map_open_tags(&x, "hp:equation", |t| xml::set_attr(t, "font", &font));
            rep.refonted += 1;
        }
        if !info.treat_as_char {
            x = xml::map_open_tags(&x, "hp:pos", |t| {
                let t = xml::set_attr(t, "treatAsChar", "1");
                let t = xml::set_attr(&t, "vertRelTo", "PARA");
                let t = xml::set_attr(&t, "vertOffset", "0");
                xml::set_attr(&t, "horzOffset", "0")
            });
            x = xml::map_open_tags(&x, "hp:equation", |t| xml::set_attr(t, "textWrap", "TOP_AND_BOTTOM"));
            rep.inlined += 1;
        }
        out.push_str(&x);
        last = e;
    }
    out.push_str(&sec[last..]);

    // 선지 표 행 높이: 가장 높은 행에 맞춘다 (각 행의 모든 셀)
    let mut s2 = out;
    for (st, en, rows) in choice_tables(&s2.clone()).into_iter().rev() {
        let mx = rows.iter().map(|r| r.1).max().unwrap_or(0);
        if rows.iter().all(|r| r.1 == mx) {
            continue;
        }
        let t = s2[st..en].to_string();
        let nt = xml::map_open_tags(&t, "hp:cellSz", |tag| xml::set_attr(tag, "height", &mx.to_string()));
        s2.replace_range(st..en, &xml::strip_linesegs(&nt));
        rep.choice_rows += 1;
    }
    (s2, rep)
}
