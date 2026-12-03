//! 쪽 단위 정리: 떠 있는 상자 분리, 전체 쪽수 자동 번호, 쪽번호와 붙은 상자 올리기.

use crate::model::mm;
use anyhow::Result;
use hwpx_common::{pkg::Hwpx, xml};
use regex::Regex;

fn is_page_floating(tbl_open_and_pos: &str) -> bool {
    match xml::first_open_tag(tbl_open_and_pos, "hp:pos") {
        Some((_, pos)) => {
            xml::attr(pos, "treatAsChar") == Some("0")
                && matches!(xml::attr(pos, "vertRelTo"), Some("PAGE") | Some("PAPER"))
        }
        None => false,
    }
}

/// 최상위 문단 안에 다른 내용과 함께 들어 있는 '쪽 기준 떠 있는 표'를 바로 뒤 새 문단으로 뺀다.
/// (예: 마지막 문항 선지 표와 같은 문단에 든 '확인 사항' 상자)
pub fn split_floating(sec: &str) -> (String, usize) {
    let paras = xml::top_level_paras(sec);
    let mut out = String::with_capacity(sec.len());
    let mut last = 0;
    let mut n = 0;
    let charpr_re = Regex::new(r#"<hp:run charPrIDRef="(\d+)""#).unwrap();
    for (s, e) in paras {
        let p = &sec[s..e];
        let direct_tbls = xml::strip_nested(p).matches("<hp:tbl ").count();
        let has_other = direct_tbls > 1 || !xml::text_of(p, false).trim().is_empty();
        if !has_other || p.contains("<hp:secPr ") {
            continue;
        }
        // 최상위 run 안의 떠 있는 표 찾기
        let mut i = 0;
        let mut moved = Vec::new();
        let mut body = p.to_string();
        while let Some(off) = body[i..].find("<hp:tbl ") {
            let st = i + off;
            let before = &body[..st];
            let nested = before.matches("<hp:subList").count() > before.matches("</hp:subList>").count();
            let Some(te) = xml::element_end(&body, st, "hp:tbl") else { break };
            if !nested && is_page_floating(&body[st..te]) {
                moved.push(body[st..te].to_string());
                body.replace_range(st..te, "");
                i = st;
            } else {
                i = te;
            }
        }
        if moved.is_empty() {
            continue;
        }
        let open_end = p.find('>').unwrap() + 1;
        let open = xml::set_attr(&xml::set_attr(&p[..open_end], "pageBreak", "0"), "columnBreak", "0");
        let charpr = charpr_re.captures(p).map(|c| c[1].to_string()).unwrap_or("0".into());
        out.push_str(&sec[last..s]);
        out.push_str(&xml::strip_linesegs(&body));
        for t in moved {
            out.push_str(&format!("{open}<hp:run charPrIDRef=\"{charpr}\">{t}<hp:t/></hp:run></hp:p>"));
            n += 1;
        }
        last = e;
    }
    out.push_str(&sec[last..]);
    (out, n)
}

const TOTAL: &str = r#"<hp:ctrl><hp:autoNum num="1" numType="TOTAL_PAGE"><hp:autoNumFormat type="DIGIT" userChar="" prefixChar="" suffixChar="" supscript="0"/></hp:autoNum></hp:ctrl><hp:t/>"#;

/// 쪽번호(autoNum PAGE)가 든 상자 안에서 숫자만 적힌 글자를 전체 쪽수 자동 번호로 바꾼다.
pub fn total_pages(x: &str) -> (String, usize) {
    let mut out = x.to_string();
    let mut n = 0;
    let mut i = 0;
    let num_re = Regex::new(r"<hp:t>\s*\d{1,3}\s*</hp:t>").unwrap();
    while let Some(off) = out[i..].find("<hp:subList") {
        let st = i + off;
        let Some(e) = xml::element_end(&out, st, "hp:subList") else { break };
        let sub = &out[st..e];
        if sub.contains("numType=\"PAGE\"")
            && !sub.contains("numType=\"TOTAL_PAGE\"")
            && !sub[11..].contains("<hp:subList")
            && let Some(m) = num_re.find(sub)
        {
            let new_sub = format!("{}{}{}", &sub[..m.start()], TOTAL, &sub[m.end()..]);
            out.replace_range(st..e, &new_sub);
            n += 1;
            i = st + new_sub.len();
            continue;
        }
        i = st + 11;
    }
    (out, n)
}

#[derive(Debug, Clone, Copy)]
struct Rect {
    x0: i64,
    x1: i64,
    /// 용지 아래쪽에서 잰 높이
    b0: i64,
    b1: i64,
}

fn num(t: &str, a: &str) -> i64 {
    xml::attr(t, a).and_then(|v| v.parse().ok()).unwrap_or(0)
}

fn horz(pos: &str, w: i64, page_w: i64, left: i64, right: i64) -> (i64, i64) {
    let (x0_area, area_w) = match xml::attr(pos, "horzRelTo") {
        Some("PAPER") => (0, page_w),
        _ => (left, page_w - left - right),
    };
    let off = num(pos, "horzOffset");
    let x0 = match xml::attr(pos, "horzAlign") {
        Some("CENTER") => x0_area + (area_w - w) / 2 + off,
        Some("RIGHT") => x0_area + area_w - w - off,
        _ => x0_area + off,
    };
    (x0, x0 + w)
}

/// 바탕쪽 쪽번호 상자와 붙거나 겹치는, 아래쪽 기준으로 떠 있는 본문 상자를 올린다.
pub fn raise_boxes(pkg: &Hwpx, sec: &str, gap_mm: f64) -> (String, usize) {
    let (page_w, left, right, bottom, footer) = {
        let m = xml::first_open_tag(sec, "hp:margin").map(|(_, t)| t.to_string()).unwrap_or_default();
        let p = xml::first_open_tag(sec, "hp:pagePr").map(|(_, t)| t.to_string()).unwrap_or_default();
        (num(&p, "width"), num(&m, "left"), num(&m, "right"), num(&m, "bottom"), num(&m, "footer"))
    };
    // 쪽번호 상자
    let mut pn: Option<Rect> = None;
    for e in pkg.entries.iter().filter(|e| e.name.starts_with("Contents/masterpage")) {
        let m = String::from_utf8_lossy(&e.data);
        let mut i = 0;
        while let Some(off) = m[i..].find("<hp:tbl ") {
            let st = i + off;
            let Some(te) = xml::element_end(&m, st, "hp:tbl") else { break };
            let t = &m[st..te];
            if t.contains("numType=\"PAGE\"")
                && let (Some((_, pos)), Some((_, sz))) =
                    (xml::first_open_tag(t, "hp:pos"), xml::first_open_tag(t, "hp:sz"))
                && xml::attr(pos, "vertRelTo") == Some("PAPER")
                && xml::attr(pos, "vertAlign") == Some("BOTTOM")
            {
                let (w, h) = (num(sz, "width"), num(sz, "height"));
                let (x0, x1) = horz(pos, w, page_w, left, right);
                let b0 = num(pos, "vertOffset");
                pn = Some(Rect { x0, x1, b0, b1: b0 + h });
            }
            i = te;
        }
    }
    let Some(pn) = pn else { return (sec.to_string(), 0) };
    let gap = mm(gap_mm);
    let mut out = sec.to_string();
    let mut n = 0;
    let mut i = 0;
    while let Some(off) = out[i..].find("<hp:tbl ") {
        let st = i + off;
        let Some(te) = xml::element_end(&out, st, "hp:tbl") else { break };
        let t = out[st..te].to_string();
        let (Some((ps, pos)), Some((_, sz))) = (xml::first_open_tag(&t, "hp:pos"), xml::first_open_tag(&t, "hp:sz"))
        else {
            i = te;
            continue;
        };
        let pos = pos.to_string();
        if xml::attr(&pos, "treatAsChar") == Some("0")
            && xml::attr(&pos, "vertAlign") == Some("BOTTOM")
            && xml::attr(&pos, "vertRelTo") == Some("PAGE")
        {
            let (w, h) = (num(sz, "width"), num(sz, "height"));
            let (x0, x1) = horz(&pos, w, page_w, left, right);
            let base = bottom + footer;
            let b0 = base + num(&pos, "vertOffset");
            let r = Rect { x0, x1, b0, b1: b0 + h };
            let near_x = r.x0 <= pn.x1 + mm(1.0) && pn.x0 <= r.x1 + mm(1.0);
            let near_y = r.b0 < pn.b1 + gap && pn.b0 < r.b1;
            if near_x && near_y {
                let new_off = pn.b1 + gap - base;
                let new_pos = xml::set_attr(&pos, "vertOffset", &new_off.to_string());
                let nt = format!("{}{}{}", &t[..ps], new_pos, &t[ps + pos.len()..]);
                out.replace_range(st..te, &nt);
                n += 1;
                i = st + nt.len();
                continue;
            }
        }
        i = te;
    }
    (out, n)
}

/// 바탕쪽 쪽번호 상자가 본문 영역(단 사이)까지 올라와 있으면 아래 여백 안으로 내린다.
pub fn lower_page_number(pkg: &mut Hwpx, sec: &str) -> Result<usize> {
    let m = xml::first_open_tag(sec, "hp:margin").map(|(_, t)| t.to_string()).unwrap_or_default();
    let body_bottom = num(&m, "bottom") + num(&m, "footer");
    let names: Vec<String> =
        pkg.entries.iter().filter(|e| e.name.starts_with("Contents/masterpage")).map(|e| e.name.clone()).collect();
    let mut n = 0;
    for name in names {
        let mut x = pkg.text(&name)?;
        let mut i = 0;
        let mut changed = false;
        while let Some(off) = x[i..].find("<hp:tbl ") {
            let st = i + off;
            let Some(te) = xml::element_end(&x, st, "hp:tbl") else { break };
            let t = x[st..te].to_string();
            if t.contains("numType=\"PAGE\"")
                && let (Some((ps, pos)), Some((_, sz))) =
                    (xml::first_open_tag(&t, "hp:pos"), xml::first_open_tag(&t, "hp:sz"))
            {
                let h = num(sz, "height");
                let off_v = num(pos, "vertOffset");
                if xml::attr(pos, "vertRelTo") == Some("PAPER")
                    && xml::attr(pos, "vertAlign") == Some("BOTTOM")
                    && off_v + h > body_bottom
                {
                    let new_off = (body_bottom - h - mm(0.5)).max(0);
                    let np = xml::set_attr(pos, "vertOffset", &new_off.to_string());
                    let nt = format!("{}{}{}", &t[..ps], np, &t[ps + pos.len()..]);
                    x.replace_range(st..te, &nt);
                    i = st + nt.len();
                    n += 1;
                    changed = true;
                    continue;
                }
            }
            i = te;
        }
        if changed {
            pkg.set_text(&name, x);
        }
    }
    Ok(n)
}

/// `auto_total_pages`: 쪽번호 옆 고정 숫자를 전체 쪽수 자동 번호로 바꿀지.
/// 수능처럼 여러 과목을 묶은 시험지는 묶음 전체 쪽수(예: 32)를 일부러 고정하므로 기본은 끈다.
pub fn apply(pkg: &mut Hwpx, auto_total_pages: bool) -> Result<(usize, usize)> {
    let mut totals = 0;
    let names: Vec<String> = pkg
        .entries
        .iter()
        .filter(|e| e.name.starts_with("Contents/masterpage") || e.name.starts_with("Contents/section"))
        .map(|e| e.name.clone())
        .collect();
    for name in names.into_iter().filter(|_| auto_total_pages) {
        let (x, n) = total_pages(&pkg.text(&name)?);
        if n > 0 {
            pkg.set_text(&name, x);
            totals += n;
        }
    }
    let sec = pkg.text("Contents/section0.xml")?;
    let lowered = lower_page_number(pkg, &sec)?;
    let (sec, raised) = raise_boxes(pkg, &sec, 1.5);
    let raised = raised + lowered;
    pkg.set_text("Contents/section0.xml", sec);
    Ok((totals, raised))
}
