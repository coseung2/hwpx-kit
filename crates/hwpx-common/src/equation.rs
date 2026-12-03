//! 한글 수식 개체(`<hp:equation>`) 만들기·읽기.
//!
//! 한글은 문서를 열 때 수식 크기를 다시 계산하지 않고 저장된 `hp:sz`·`baseLine`을 그대로 쓴다.
//! 그래서 수식을 넣을 때 크기를 함께 정해야 한다. 한글이 있으면 [`crate::render::hancom_measure_equations`]로
//! 잰 값을, 없으면 rhwp 조판 엔진으로 어림한 [`estimate`] 값을 쓴다.

use crate::xml;
use serde::Serialize;

/// 한글 2022가 새 수식에 쓰는 기본 글꼴
pub const DEFAULT_FONT: &str = "HancomEQN";

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct EqSize {
    pub width: i64,
    pub height: i64,
    /// 높이 중 기준선 위치(%)
    pub baseline: i64,
}

/// rhwp로 어림한 크기. 기준선은 분수·근호처럼 위아래로 큰 수식이면 낮춘다.
pub fn estimate(script: &str, base_unit: u32) -> EqSize {
    let (w, h) = rhwp::renderer::equation::intrinsic_size_hwp(script, base_unit);
    // 기준선(%)은 한글 2022가 잰 값에 맞춘 어림: 분수 66, 근호 75, 윗줄·벡터 88, 첨자 72, 평평한 식 86
    let s = script.to_ascii_lowercase();
    let baseline = if [" over ", "sum", "int", "lim", "matrix", "cases", "pile"].iter().any(|k| s.contains(k)) {
        66
    } else if s.contains("sqrt") || s.contains("root") {
        75
    } else if ["bar", "vec", "hat", "tilde", "dot"].iter().any(|k| s.contains(k)) {
        88
    } else if s.contains('_') || s.contains('^') {
        72
    } else {
        86
    };
    EqSize { width: w as i64, height: h as i64, baseline }
}

/// 글자처럼 취급하는 수식 개체 XML. 한글이 만드는 모양과 같다.
pub fn xml(id: u64, z_order: u64, script: &str, base_unit: u32, size: EqSize, font: &str) -> String {
    format!(
        r##"<hp:equation id="{id}" zOrder="{z_order}" numberingType="EQUATION" textWrap="TOP_AND_BOTTOM" textFlow="BOTH_SIDES" lock="0" dropcapstyle="None" version="Equation Version 60" baseLine="{bl}" textColor="#000000" baseUnit="{base_unit}" lineMode="CHAR" font="{font}"><hp:sz width="{w}" widthRelTo="ABSOLUTE" height="{h}" heightRelTo="ABSOLUTE" protect="0"/><hp:pos treatAsChar="1" affectLSpacing="0" flowWithText="1" allowOverlap="0" holdAnchorAndSO="0" vertRelTo="PARA" horzRelTo="PARA" vertAlign="TOP" horzAlign="LEFT" vertOffset="0" horzOffset="0"/><hp:outMargin left="56" right="56" top="0" bottom="0"/><hp:shapeComment>수식입니다.</hp:shapeComment><hp:script>{script}</hp:script></hp:equation>"##,
        bl = size.baseline,
        w = size.width,
        h = size.height,
        script = xml::escape(script),
    )
}

/// 문서에 든 수식 하나의 정보
#[derive(Debug, Clone, Serialize)]
pub struct EqInfo {
    pub script: String,
    pub base_unit: u32,
    pub font: String,
    pub treat_as_char: bool,
    pub width: i64,
    pub height: i64,
    pub baseline: i64,
}

pub fn read(eq: &str) -> EqInfo {
    let open = &eq[..eq.find('>').unwrap_or(eq.len() - 1) + 1];
    let num = |t: Option<(usize, &str)>, a: &str| {
        t.and_then(|(_, t)| xml::attr(t, a)).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0)
    };
    let sz = xml::first_open_tag(eq, "hp:sz");
    let script = eq
        .find("<hp:script>")
        .and_then(|s| eq[s + 11..].find("</hp:script>").map(|e| xml::unescape(&eq[s + 11..s + 11 + e])))
        .unwrap_or_default();
    EqInfo {
        script,
        base_unit: xml::attr(open, "baseUnit").and_then(|v| v.parse().ok()).unwrap_or(1000),
        font: xml::attr(open, "font").unwrap_or("").to_string(),
        treat_as_char: xml::first_open_tag(eq, "hp:pos").and_then(|(_, t)| xml::attr(t, "treatAsChar")) == Some("1"),
        width: num(sz, "width"),
        height: num(sz, "height"),
        baseline: xml::attr(open, "baseLine").and_then(|v| v.parse().ok()).unwrap_or(0),
    }
}

/// 문자열 안 모든 수식의 구간
pub fn spans(s: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(off) = s[i..].find("<hp:equation ") {
        let st = i + off;
        match xml::element_end(s, st, "hp:equation") {
            Some(e) => {
                out.push((st, e));
                i = e;
            }
            None => break,
        }
    }
    out
}
