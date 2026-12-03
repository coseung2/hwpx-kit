//! 보고서 양식 정리. 규칙은 docs/report-format.md.

use anyhow::{Result, bail};
use hwpx_common::{pkg::Hwpx, xml};
use regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

use crate::style::{self, Margin};

/// 제목 단계: 1 Ⅰ. / 2 1. / 3 가. / 4 1) / 5 (1) / 6 ①
static LEVELS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [r"^[ⅠⅡⅢⅣⅤⅥⅦⅧⅨⅩⅪⅫ]+\.(\s|$)", r"^\d{1,2}\.\s", r"^[가-하]\.\s", r"^\d{1,2}\)\s", r"^\(\d{1,2}\)\s", r"^[①-⑳]"]
        .iter()
        .map(|p| Regex::new(p).unwrap())
        .collect()
});
/// 번호 폭(내어쓰기) = 글자 높이 × 비율. 한글 출력으로 맞춘 값.
const HANG: [f64; 7] = [0.0, 0.0, 0.0, 1.68, 1.28, 1.6, 1.3];
const PAGE_NUM_DEFAULT: &str = r#"<hp:pageNum pos="BOTTOM_CENTER" formatType="DIGIT" sideChar="-"/>"#;

/// 날짜처럼 생긴 줄("2026. 4. 20.", "4. 20.")은 제목이 아니다
static DATE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d+\.\s*\d+\.").unwrap());

pub fn level_of(text: &str) -> Option<u8> {
    let t = text.trim();
    if DATE_RE.is_match(t) {
        return None;
    }
    LEVELS.iter().position(|re| re.is_match(t)).map(|i| i as u8 + 1)
}

pub struct Options {
    /// 단계마다 번호 시작을 들이는 폭(HWPUNIT)
    pub step: i64,
}

impl Default for Options {
    fn default() -> Self {
        Self { step: 1000 }
    }
}

#[derive(Debug, Clone)]
struct Para {
    sec: usize,
    start: usize,
    end: usize,
    text: String,
    level: Option<u8>,
    object: bool,
    first_in_sec: bool,
    para_pr: String,
    char_pr: Option<String>,
}

/// 정리 결과
#[derive(Debug, Default)]
pub struct Report {
    /// 목차에 넣은 제목(단계, 글): 장·절
    pub headings: Vec<(u8, String)>,
    /// 본문에서 찾은 모든 단계의 제목(단계, 글)
    pub outline: Vec<(u8, String)>,
    pub empty_removed: usize,
    pub restyled: usize,
    pub has_toc: bool,
}

static TAB_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<hp:tab\b[^>]*/>").unwrap());
static T_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<hp:t(?:\s[^>]*)?>(.*?)</hp:t>").unwrap());
static TAG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>").unwrap());
static PP_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"paraPrIDRef="(\d+)""#).unwrap());
static RUN_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"<hp:run charPrIDRef="(\d+)""#).unwrap());
static PARA_PR_ATTR_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"^(<hp:p [^>]*?)paraPrIDRef="\d+""#).unwrap());
static FIRST_RUN_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(<hp:run charPrIDRef="\d+">)"#).unwrap());
static PAGE_BREAK_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"^<hp:p [^>]*pageBreak="1""#).unwrap());
static PAGE_NUM_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<hp:ctrl><hp:pageNum\b[^>]*/></hp:ctrl>").unwrap());

/// 문단 자기 글자(표·글상자 안 제외). 탭은 \t로.
fn own_text(p: &str) -> String {
    let top = xml::strip_nested(p);
    let top = TAB_RE.replace_all(&top, "\t");
    T_RE.captures_iter(&top).map(|c| xml::unescape(&TAG_RE.replace_all(&c[1], ""))).collect()
}

fn has_object(p: &str) -> bool {
    [
        "<hp:tbl",
        "<hp:pic",
        "<hp:rect",
        "<hp:container",
        "<hp:equation",
        "<hp:secPr",
        "<hp:footNote",
        "<hp:ctrl",
        "<hp:ellipse",
        "<hp:line ",
    ]
    .iter()
    .any(|k| p.contains(k))
}

fn read_paras(secs: &[String]) -> Vec<Para> {
    let mut out = Vec::new();
    for (si, sec) in secs.iter().enumerate() {
        for (k, (s, e)) in xml::top_level_paras(sec).into_iter().enumerate() {
            let p = &sec[s..e];
            let text = own_text(p);
            out.push(Para {
                sec: si,
                start: s,
                end: e,
                level: level_of(&text),
                object: has_object(p),
                first_in_sec: k == 0,
                para_pr: PP_RE.captures(p).map(|c| c[1].to_string()).unwrap_or_else(|| "0".into()),
                char_pr: RUN_RE.captures(p).map(|c| c[1].to_string()),
                text,
            });
        }
    }
    out
}

fn is_blank(p: &Para) -> bool {
    p.text.trim().is_empty() && !p.object
}

fn is_toc_title(t: &str) -> bool {
    let t: String = t.chars().filter(|c| !c.is_whitespace()).collect();
    t == "목차" || t == "차례"
}

/// 목차 줄처럼 생긴 문단: 점선을 손으로 쳤거나 탭+쪽번호가 붙은 제목 줄
fn looks_like_toc_line(p: &Para) -> bool {
    p.text.contains("....") || p.text.contains('…') || (p.level.is_some() && p.text.contains('\t'))
}

/// 목차에 쓸 제목 글: "3. 종합 평가 : 설명" → "3. 종합 평가"
pub fn toc_label(t: &str) -> String {
    let t = t.trim();
    Regex::new(r"\s+:\s+").unwrap().splitn(t, 2).next().unwrap_or(t).to_string()
}

fn mode(v: &[String]) -> Option<String> {
    let mut c: HashMap<&String, usize> = HashMap::new();
    for x in v {
        *c.entry(x).or_default() += 1;
    }
    let mut best: Vec<_> = c.into_iter().collect();
    best.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    best.first().map(|(k, _)| (*k).clone())
}

fn set_first_attr(p: &str, name: &str, value: &str) -> String {
    let gt = p.find('>').unwrap_or(0) + 1;
    format!("{}{}", xml::set_attr(&p[..gt], name, value), &p[gt..])
}

/// 표·글상자 안을 뺀 문단 자기 run들의 글자 모양을 바꾼다.
fn set_top_runs(p: &str, char_pr: &str) -> String {
    let mut nested: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while let Some(off) = p[i..].find("<hp:subList") {
        let s = i + off;
        let e = xml::element_end(p, s, "hp:subList").unwrap_or(p.len());
        nested.push((s, e));
        i = e;
    }
    let mut out = String::with_capacity(p.len());
    let mut last = 0;
    for m in RUN_RE.find_iter(p) {
        if nested.iter().any(|&(s, e)| m.start() >= s && m.start() < e) {
            continue;
        }
        out.push_str(&p[last..m.start()]);
        out.push_str(&format!(r#"<hp:run charPrIDRef="{char_pr}""#));
        last = m.end();
    }
    out.push_str(&p[last..]);
    out
}

/// 보고서를 정리한다. `pages`가 있으면 목차 쪽번호(본문 기준)로 쓴다(제목 순서대로).
pub fn tidy(pkg: &mut Hwpx, opt: &Options, pages: Option<&[Option<u32>]>) -> Result<Report> {
    let names = pkg.section_names();
    let mut secs: Vec<String> = names.iter().map(|n| pkg.text(n)).collect::<Result<_>>()?;
    let mut header = pkg.text("Contents/header.xml")?;
    let paras = read_paras(&secs);

    let toc_title = paras.iter().position(|p| is_toc_title(&p.text));
    let from = toc_title.map(|t| t + 1).unwrap_or(0);
    let Some(body) = (from..paras.len()).find(|&i| paras[i].level == Some(1) && !looks_like_toc_line(&paras[i])) else {
        bail!("본문 장 제목(Ⅰ. …)을 찾지 못했습니다.");
    };

    // 단계별 대표 모양: 본문에서 가장 많이 쓴 문단·글자 모양
    let mut style: HashMap<u8, (String, String)> = HashMap::new();
    for lv in 1..=6u8 {
        let ps: Vec<String> = paras[body..].iter().filter(|p| p.level == Some(lv)).map(|p| p.para_pr.clone()).collect();
        let cs: Vec<String> =
            paras[body..].iter().filter(|p| p.level == Some(lv)).filter_map(|p| p.char_pr.clone()).collect();
        let (Some(pp), Some(cp)) = (mode(&ps), mode(&cs)) else { continue };
        let Some(x) = style::item(&header, "hh:paraPr", &pp) else { continue };
        let m = match lv {
            1 => Margin { prev: Some(0), next: Some(1200), ..Default::default() },
            2 => Margin { prev: Some(900), next: Some(300), ..Default::default() },
            _ => {
                let hang = (style::char_height(&header, &cp) as f64 * HANG[lv as usize]).round() as i64;
                // 한글: 첫 줄은 left에서, 둘째 줄부터 left+|intent|에서 시작한다
                Margin { left: Some(opt.step * (lv as i64 - 2)), intent: Some(-hang), ..Default::default() }
            }
        };
        let x = style::set_margin(&x, m);
        let npp = style::add_item(&mut header, "hh:paraProperties", "hh:paraPr", |i| style::set_id(&x, i))?;
        style.insert(lv, (npp, cp));
    }

    let mut rep = Report { has_toc: toc_title.is_some(), ..Default::default() };
    for p in &paras[body..] {
        if let Some(lv) = p.level {
            rep.outline.push((lv, p.text.trim().to_string()));
            if lv <= 2 {
                rep.headings.push((lv, p.text.trim().to_string()));
            }
        }
    }

    // 목차 줄 모양: 오른쪽 점선 탭, 장 줄·절 줄
    let mut toc_xml = String::new();
    if toc_title.is_some() {
        let first_sec = &secs[paras[body].sec];
        let w = Regex::new(r#"<hp:pagePr[^>]*width="(\d+)"[^>]*>\s*<hp:margin[^>]*left="(\d+)" right="(\d+)""#)
            .unwrap()
            .captures(first_sec)
            .or_else(|| {
                Regex::new(r#"<hp:pagePr[^>]*width="(\d+)"[^>]*>\s*<hp:margin[^>]*left="(\d+)" right="(\d+)""#)
                    .unwrap()
                    .captures(&secs[0])
            })
            .map(|c| {
                c[1].parse::<i64>().unwrap_or(0) - c[2].parse::<i64>().unwrap_or(0) - c[3].parse::<i64>().unwrap_or(0)
            })
            .unwrap_or(48000);
        let tab = style::add_item(&mut header, "hh:tabProperties", "hh:tabPr", |i| style::right_dot_tab(i, w))?;
        let base_pp = style.get(&2).or(style.get(&1)).map(|s| s.0.clone()).unwrap_or_else(|| "0".into());
        let base = style::item(&header, "hh:paraPr", &base_pp).unwrap_or_default();
        let mk = |h: &mut String, left: i64, prev: i64, ls: u32| {
            let x = style::set_line_spacing(&style::set_align(&style::set_tab(&base, &tab), "LEFT"), ls);
            let x =
                style::set_margin(&x, Margin { left: Some(left), intent: Some(0), prev: Some(prev), next: Some(0) });
            style::add_item(h, "hh:paraProperties", "hh:paraPr", |i| style::set_id(&x, i))
        };
        let toc1 = mk(&mut header, 0, 250, 145)?;
        let toc2 = mk(&mut header, 1500, 0, 125)?;
        let ch1 = style.get(&2).or(style.get(&1)).map(|s| s.1.clone()).unwrap_or_else(|| "0".into());
        let ch2 = [4u8, 3, 2].iter().find_map(|l| style.get(l)).map(|s| s.1.clone()).unwrap_or_else(|| ch1.clone());
        for (k, (lv, t)) in rep.headings.iter().enumerate() {
            let (pp, ch) = if *lv == 1 { (&toc1, &ch1) } else { (&toc2, &ch2) };
            let num = pages.and_then(|v| v.get(k).copied().flatten()).map(|n| n.to_string()).unwrap_or_default();
            toc_xml.push_str(&format!(
                r#"<hp:p id="0" paraPrIDRef="{pp}" styleIDRef="0" pageBreak="0" columnBreak="0" merged="0"><hp:run charPrIDRef="{ch}"><hp:t>{}<hp:tab width="1000" leader="3" type="1"/>{num}</hp:t></hp:run></hp:p>"#,
                xml::escape(&toc_label(t)),
            ));
        }
    }

    // 쪽번호 컨트롤: 본문 앞에서는 빼고, 본문 첫 장에서 1로 다시 시작
    let page_num = paras[..body]
        .iter()
        .find_map(|p| PAGE_NUM_RE.find(&secs[p.sec][p.start..p.end]).map(|m| m.as_str().to_string()))
        .map(|c| c.trim_start_matches("<hp:ctrl>").trim_end_matches("</hp:ctrl>").to_string())
        .unwrap_or_else(|| PAGE_NUM_DEFAULT.to_string());

    // 문단 다시 쓰기
    let mut new_paras: Vec<Option<String>> = Vec::with_capacity(paras.len());
    let mut break_next = false;
    let mut i = 0;
    while i < paras.len() {
        let p = &paras[i];
        let mut x = secs[p.sec][p.start..p.end].to_string();
        if i < body {
            x = PAGE_NUM_RE.replace_all(&x, "").into_owned();
            let in_toc = toc_title.is_some_and(|t| i > t);
            if in_toc && (is_blank(p) || looks_like_toc_line(p) || p.level.is_some()) {
                new_paras.push(None);
                i += 1;
                continue;
            }
            if !p.first_in_sec && is_blank(p) {
                // 빈 문단을 여러 개 쌓아 쪽을 채운 곳은 쪽 나눔으로 바꾼다
                let run =
                    paras[i..body].iter().take_while(|q| is_blank(q) && !q.first_in_sec && q.sec == p.sec).count();
                if run >= 5 {
                    new_paras.extend(std::iter::repeat_n(None, run));
                    rep.empty_removed += run;
                    break_next = true;
                    i += run;
                    continue;
                }
            }
            if break_next && !is_blank(p) {
                x = set_first_attr(&x, "pageBreak", "1");
                break_next = false;
            }
            if Some(i) == toc_title {
                if !p.first_in_sec {
                    x = set_first_attr(&x, "pageBreak", "1");
                }
                x.push_str(&toc_xml);
            }
            new_paras.push(Some(x));
            i += 1;
            continue;
        }
        // 본문
        if is_blank(p) && !p.first_in_sec {
            // 빈 문단에 걸린 쪽 나눔은 잃지 않게 다음 문단으로 옮긴다
            if PAGE_BREAK_RE.is_match(&x) {
                break_next = true;
            }
            rep.empty_removed += 1;
            new_paras.push(None);
            i += 1;
            continue;
        }
        if break_next {
            x = set_first_attr(&x, "pageBreak", "1");
            break_next = false;
        }
        if let Some(lv) = p.level
            && let Some((pp, cp)) = style.get(&lv)
        {
            x = PARA_PR_ATTR_RE.replace(&x, format!(r#"${{1}}paraPrIDRef="{pp}""#)).into_owned();
            if lv <= 4 {
                x = set_top_runs(&x, cp);
            }
            rep.restyled += 1;
            if lv == 1 && !p.first_in_sec {
                x = set_first_attr(&x, "pageBreak", "1");
            }
        }
        if i == body {
            x = FIRST_RUN_RE
                .replace(
                    &x,
                    format!(
                        r#"${{1}}<hp:ctrl>{page_num}</hp:ctrl><hp:ctrl><hp:newNum num="1" numType="PAGE"/></hp:ctrl>"#
                    ),
                )
                .into_owned();
        }
        new_paras.push(Some(x));
        i += 1;
    }

    // 구역별로 다시 잇기
    for (si, sec) in secs.iter_mut().enumerate() {
        let idx: Vec<usize> = (0..paras.len()).filter(|&k| paras[k].sec == si).collect();
        let (Some(&f), Some(&l)) = (idx.first(), idx.last()) else { continue };
        let mut s = String::with_capacity(sec.len());
        s.push_str(&sec[..paras[f].start]);
        for (n, &k) in idx.iter().enumerate() {
            if n > 0 {
                s.push_str(&sec[paras[idx[n - 1]].end..paras[k].start]);
            }
            if let Some(x) = &new_paras[k] {
                s.push_str(x);
            }
        }
        s.push_str(&sec[paras[l].end..]);
        *sec = xml::strip_linesegs(&s);
    }
    for (n, s) in names.iter().zip(secs) {
        pkg.set_text(n, s);
    }
    pkg.set_text("Contents/header.xml", header);
    Ok(rep)
}

/// 한글이 읽은 쪽별 글자에서 제목의 본문 기준 쪽번호를 찾는다(제목 순서대로).
pub fn heading_pages(texts: &[String], headings: &[(u8, String)]) -> Vec<Option<u32>> {
    // 공백은 지우되 탭은 남긴다: 목차 줄은 "제목\t쪽번호"라 쪽번호가 비어 있어도 본문 제목 줄과 다르다
    let norm = |s: &str| s.chars().filter(|c| *c == '\t' || !c.is_whitespace()).collect::<String>();
    let lines: Vec<Vec<String>> = texts.iter().map(|t| t.lines().map(norm).collect()).collect();
    let Some((_, first)) = headings.first() else { return vec![] };
    // 본문 첫 쪽: 첫 장 제목과 똑같은 줄이 있는 쪽(목차 줄은 끝에 탭이 붙어 다르다)
    let first = norm(first);
    let Some(start) = lines.iter().position(|ls| ls.contains(&first)) else { return vec![None; headings.len()] };
    let mut from = start;
    headings
        .iter()
        .map(|(_, h)| {
            let h = norm(h);
            let found = (from..lines.len()).find(|&j| lines[j].contains(&h));
            if let Some(j) = found {
                from = j;
            }
            found.map(|j| (j - start + 1) as u32)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        assert_eq!(level_of("Ⅳ. 작품 내용"), Some(1));
        assert_eq!(level_of("3. 종합 평가"), Some(2));
        assert_eq!(level_of("가. 결합 구조"), Some(3));
        assert_eq!(level_of("2) 그립 홀더"), Some(4));
        assert_eq!(level_of("(1) 세부"), Some(5));
        assert_eq!(level_of("① 첫째"), Some(6));
        assert_eq!(level_of("2026. 4. 20."), None);
        assert_eq!(level_of("4. 20."), None);
        assert_eq!(level_of("1. 1차 시제품 — 자석형"), Some(2));
        assert_eq!(level_of("2) 2차 시제품"), Some(4));
        assert_eq!(level_of("본문 글"), None);
    }

    #[test]
    fn label_cuts_explanation() {
        assert_eq!(toc_label("3. 종합 평가 : 세 항목 모두 동작"), "3. 종합 평가");
        assert_eq!(toc_label("Ⅰ. 제작 동기 및 목적"), "Ⅰ. 제작 동기 및 목적");
    }

    #[test]
    fn pages_skip_toc_and_follow_order() {
        let texts = vec![
            "목 차\r\nⅠ. 서론\t1\r\n1. 배경\t1\r\nⅡ. 본론\t2\r\n1. 배경\t2".to_string(),
            "Ⅰ. 서론\r\n1. 배경\r\n글".to_string(),
            "Ⅱ. 본론\r\n글".to_string(),
            "1. 배경\r\n글".to_string(),
        ];
        let hs = vec![(1, "Ⅰ. 서론".into()), (2, "1. 배경".into()), (1, "Ⅱ. 본론".into()), (2, "1. 배경".into())];
        assert_eq!(heading_pages(&texts, &hs), vec![Some(1), Some(1), Some(2), Some(3)]);
    }

    #[test]
    fn pages_toc_without_numbers_is_not_body() {
        // 첫 출력에서는 목차 쪽번호가 비어 있다(제목 뒤 탭만 있음)
        let texts = vec!["목 차\r\nⅠ. 서론\t\r\n1. 배경\t".to_string(), "Ⅰ. 서론\r\n1. 배경".to_string()];
        let hs = vec![(1, "Ⅰ. 서론".into()), (2, "1. 배경".into())];
        assert_eq!(heading_pages(&texts, &hs), vec![Some(1), Some(1)]);
    }

    #[test]
    fn runs_inside_tables_untouched() {
        let p = r#"<hp:p><hp:run charPrIDRef="3"><hp:t>가.</hp:t></hp:run><hp:run charPrIDRef="4"><hp:tbl><hp:subList><hp:p><hp:run charPrIDRef="9"><hp:t>x</hp:t></hp:run></hp:p></hp:subList></hp:tbl></hp:run></hp:p>"#;
        let q = set_top_runs(p, "8");
        assert!(q.contains(r#"<hp:run charPrIDRef="8"><hp:t>가."#));
        assert!(q.contains(r#"charPrIDRef="9""#));
    }
}
