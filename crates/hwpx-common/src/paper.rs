//! 용지 크기 바꾸기. 인쇄할 때 '용지에 맞춤'처럼 글자·여백·표·그림을 모두 한 비율로 늘이거나 줄여
//! 쪽 나눔을 그대로 둔다.
//!
//! 비율은 가로·세로 비율 중 작은 쪽이다. 새 용지가 원래 용지와 가로세로 비율이 달라 남는 폭은
//! 가로는 왼쪽·오른쪽 여백에(원래 비율대로), 세로는 아래 여백에 더한다.

use crate::pkg::Hwpx;
use anyhow::{Result, bail};
use regex::{Captures, Regex};

/// 이름 있는 용지(세로 방향, mm)
pub const NAMED: &[(&str, f64, f64)] = &[
    ("a3", 297.0, 420.0),
    ("a4", 210.0, 297.0),
    ("a5", 148.0, 210.0),
    ("b4", 257.0, 364.0),
    ("b5", 182.0, 257.0),
    ("letter", 215.9, 279.4),
    ("8절", 272.0, 394.0),
    ("16절", 197.0, 272.0),
];

/// "a4", "B4", "8절" 또는 "210x297"(mm)을 HWPUNIT (가로, 세로)로.
pub fn parse_size(s: &str) -> Result<(i64, i64)> {
    let key = s.trim().to_lowercase();
    if let Some(&(_, w, h)) = NAMED.iter().find(|(n, _, _)| *n == key) {
        return Ok((crate::mm(w), crate::mm(h)));
    }
    let parts: Vec<&str> = key.split(['x', '×', '*']).map(str::trim).collect();
    if let [w, h] = parts.as_slice()
        && let (Ok(w), Ok(h)) = (w.parse::<f64>(), h.parse::<f64>())
        && w > 0.0
        && h > 0.0
    {
        return Ok((crate::mm(w), crate::mm(h)));
    }
    let names: Vec<&str> = NAMED.iter().map(|n| n.0).collect();
    bail!("용지 크기 '{s}'를 모릅니다. {} 중 하나이거나 '가로x세로'(mm)로 주세요.", names.join(", "))
}

#[derive(Debug, Clone, Copy)]
pub struct PaperReport {
    pub old_w: i64,
    pub old_h: i64,
    pub new_w: i64,
    pub new_h: i64,
    pub scale: f64,
}

/// 문서 용지를 (w, h) HWPUNIT로 바꾼다. 원래 용지가 가로로 길면 새 용지도 가로로 놓는다.
pub fn resize(pkg: &mut Hwpx, w: i64, h: i64) -> Result<PaperReport> {
    let sec0 = pkg.text("Contents/section0.xml")?;
    let page = Regex::new(r#"<hp:pagePr [^>]*width="(\d+)" height="(\d+)""#).unwrap();
    let Some(c) = page.captures(&sec0) else { bail!("section0.xml에 용지 설정(pagePr)이 없습니다") };
    let (old_w, old_h): (i64, i64) = (c[1].parse()?, c[2].parse()?);
    let (new_w, new_h) = if (old_w > old_h) == (w > h) { (w, h) } else { (h, w) };
    let f = (new_w as f64 / old_w as f64).min(new_h as f64 / old_h as f64);

    let names: Vec<String> = pkg.entries.iter().map(|e| e.name.clone()).collect();
    for name in names {
        if !(name.starts_with("Contents/") && name.ends_with(".xml")) {
            continue;
        }
        let x = pkg.text(&name)?;
        let x = if name == "Contents/header.xml" {
            scale_header(&x, f)
        } else {
            let x = scale_body(&x, f);
            set_page(&x, old_w, old_h, new_w, new_h, f)
        };
        pkg.set_text(&name, x);
    }
    Ok(PaperReport { old_w, old_h, new_w, new_h, scale: f })
}

fn s(v: &str, f: f64) -> String {
    let n: i64 = v.parse().unwrap_or(0);
    ((n as f64) * f).round().to_string()
}

fn sub(x: &str, re: &str, f: impl Fn(&Captures) -> String) -> String {
    Regex::new(re).unwrap().replace_all(x, |c: &Captures| f(c)).into_owned()
}

/// 본문·바탕쪽: 개체 크기·위치, 각종 여백, 탭, 단 간격, 그림·도형 배율, 수식 기본 크기. 줄 배치 정보는 지운다.
fn scale_body(x: &str, f: f64) -> String {
    // 원래 크기(orgSz)는 두고 현재 크기만 바꾼다. 그림·도형은 scaMatrix로 맞춘다.
    let x = sub(x, r#"(<hp:(?:sz|curSz|cellSz) width=")(\d+)"#, |c| format!("{}{}", &c[1], s(&c[2], f)));
    let x = sub(&x, r#"(<hp:(?:sz|curSz|cellSz) width="\d+"(?: widthRelTo="\w+")? height=")(\d+)"#, |c| {
        format!("{}{}", &c[1], s(&c[2], f))
    });
    let x = sub(&x, r#"((?:vertOffset|horzOffset)=")(-?\d+)"#, |c| format!("{}{}", &c[1], s(&c[2], f)));
    let x = sub(&x, r#"<hp:(?:outMargin|inMargin|cellMargin|textMargin) [^>]*/>"#, |c| {
        sub(&c[0], r#"((?:left|right|top|bottom)=")(\d+)"#, |d| format!("{}{}", &d[1], s(&d[2], f)))
    });
    let x = sub(&x, r#"(<hp:tab width=")(\d+)"#, |c| format!("{}{}", &c[1], s(&c[2], f)));
    let x = sub(&x, r#"(sameGap=")(\d+)"#, |c| format!("{}{}", &c[1], s(&c[2], f)));
    let x = sub(&x, r#"(<hp:colSz width=")(\d+)(" gap=")(\d+)"#, |c| {
        format!("{}{}{}{}", &c[1], s(&c[2], f), &c[3], s(&c[4], f))
    });
    let x = sub(&x, r#"(baseUnit=")(\d+)"#, |c| format!("{}{}", &c[1], s(&c[2], f)));
    let x = sub(&x, r#"<hc:scaMatrix [^>]*/>"#, |c| {
        sub(&c[0], r#"((?:e1|e5)=")([-\d.]+)"#, |d| {
            let v: f64 = d[2].parse().unwrap_or(1.0);
            let t = format!("{:.6}", v * f);
            format!("{}{}", &d[1], t.trim_end_matches('0').trim_end_matches('.'))
        })
    });
    sub(&x, r#"(?s)<hp:linesegarray>.*?</hp:linesegarray>"#, |_| String::new())
}

/// 글자 크기, 문단 여백·들여쓰기(HWPUNIT), 고정 줄 간격, 탭 위치.
fn scale_header(x: &str, f: f64) -> String {
    let x = sub(x, r#"(<hh:charPr id="\d+" height=")(\d+)"#, |c| format!("{}{}", &c[1], s(&c[2], f)));
    let x = sub(&x, r#"(<hc:(?:intent|left|right|prev|next) value=")(-?\d+)(" unit="HWPUNIT")"#, |c| {
        format!("{}{}{}", &c[1], s(&c[2], f), &c[3])
    });
    let x = sub(&x, r#"(<hh:lineSpacing type="(\w+)" value=")(\d+)"#, |c| {
        if &c[2] == "PERCENT" { c[0].to_string() } else { format!("{}{}", &c[1], s(&c[3], f)) }
    });
    sub(&x, r#"(<hh:tabItem pos=")(\d+)"#, |c| format!("{}{}", &c[1], s(&c[2], f)))
}

/// 용지 크기와 쪽 여백. 본문 폭·높이는 f배, 남는 폭은 여백에 더한다.
fn set_page(x: &str, old_w: i64, old_h: i64, new_w: i64, new_h: i64, f: f64) -> String {
    let x =
        sub(x, r#"(<hp:pagePr [^>]*width=")\d+(" height=")\d+"#, |c| format!("{}{}{}{}", &c[1], new_w, &c[2], new_h));
    sub(
        &x,
        r#"<hp:margin header="(\d+)" footer="(\d+)" gutter="(\d+)" left="(\d+)" right="(\d+)" top="(\d+)" bottom="(\d+)"/>"#,
        |c| {
            let v: Vec<i64> = (1..=7).map(|i| c[i].parse().unwrap_or(0)).collect();
            let (header, footer, gutter, left, right, top, bottom) = (v[0], v[1], v[2], v[3], v[4], v[5], v[6]);
            let sc = |n: i64| ((n as f64) * f).round() as i64;
            let extra_w = new_w - sc(old_w);
            let lr = left + right;
            let add_left = if lr > 0 { extra_w * left / lr } else { extra_w / 2 };
            let new_left = sc(left) + add_left;
            let new_right = new_w - sc(old_w - left - right - gutter) - sc(gutter) - new_left;
            let new_bottom = sc(bottom) + (new_h - sc(old_h));
            format!(
                r#"<hp:margin header="{}" footer="{}" gutter="{}" left="{new_left}" right="{new_right}" top="{}" bottom="{new_bottom}"/>"#,
                sc(header),
                sc(footer),
                sc(gutter),
                sc(top)
            )
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_names_and_mm() {
        assert_eq!(parse_size("A4").unwrap(), (crate::mm(210.0), crate::mm(297.0)));
        assert_eq!(parse_size("8절").unwrap(), (crate::mm(272.0), crate::mm(394.0)));
        assert_eq!(parse_size("200x300").unwrap(), (crate::mm(200.0), crate::mm(300.0)));
        assert!(parse_size("a9").is_err());
    }

    #[test]
    fn page_fits_and_text_width_scales() {
        let sec = r#"<hp:pagePr landscape="WIDELY" width="77102" height="111685" gutterType="LEFT_ONLY"><hp:margin header="4251" footer="1417" gutter="0" left="4251" right="4251" top="4251" bottom="2834"/></hp:pagePr>"#;
        let (w, h) = parse_size("a4").unwrap();
        let f = (w as f64 / 77102.0).min(h as f64 / 111685.0);
        let out = set_page(sec, 77102, 111685, w, h, f);
        let re = Regex::new(r#"width="(\d+)" height="(\d+)".*left="(\d+)" right="(\d+)""#).unwrap();
        let c = re.captures(&out).unwrap();
        let (pw, l, r): (i64, i64, i64) = (c[1].parse().unwrap(), c[3].parse().unwrap(), c[4].parse().unwrap());
        assert_eq!(pw, w);
        // 본문 폭 = 원래 본문 폭 × f
        let text = pw - l - r;
        assert!((text - ((77102 - 8502) as f64 * f).round() as i64).abs() <= 1);
    }

    #[test]
    fn header_scales_font_but_not_percent_spacing() {
        let h = r#"<hh:charPr id="1" height="1200"><hh:lineSpacing type="PERCENT" value="160" unit="HWPUNIT"/>"#;
        let out = scale_header(h, 0.5);
        assert!(out.contains(r#"height="600""#));
        assert!(out.contains(r#"value="160""#));
    }
}
