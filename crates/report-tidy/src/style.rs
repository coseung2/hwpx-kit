//! header.xml 모양(문단·글자·탭) 복제와 추가. 기존 번호는 건드리지 않고 새 번호를 더한다.

use anyhow::{Context, Result};
use regex::Regex;

/// `id`인 항목(`<tag id=..>…</tag>`)의 XML.
pub fn item(header: &str, tag: &str, id: &str) -> Option<String> {
    let re = Regex::new(&format!(r#"(?s)<{tag} id="{id}"[ >].*?</{tag}>"#)).ok()?;
    re.find(header).map(|m| m.as_str().to_string())
}

/// 목록(`list`) 끝에 항목을 더하고 itemCnt를 늘린다. 새 번호를 돌려준다.
pub fn add_item(header: &mut String, list: &str, tag: &str, make: impl FnOnce(u32) -> String) -> Result<String> {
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

pub fn set_id(x: &str, id: u32) -> String {
    Regex::new(r#"^(<[\w:]+ id=")\d+"#).unwrap().replace(x, format!("${{1}}{id}")).into_owned()
}

/// 문단 모양 여백. 값은 HWPUNIT, None이면 그대로 둔다.
#[derive(Default, Clone, Copy)]
pub struct Margin {
    pub left: Option<i64>,
    pub intent: Option<i64>,
    pub prev: Option<i64>,
    pub next: Option<i64>,
}

/// paraPr 여백을 바꾼다. `hp:case`(HWPUNIT)와 `hp:default`(옛 단위, 2배)를 함께 고친다.
pub fn set_margin(x: &str, m: Margin) -> String {
    let fix = |seg: &str, mul: i64| {
        let mut seg = seg.to_string();
        for (k, v) in [("left", m.left), ("intent", m.intent), ("prev", m.prev), ("next", m.next)] {
            if let Some(v) = v {
                let re = Regex::new(&format!(r#"(<hc:{k} value=")-?\d+"#)).unwrap();
                seg = re.replace_all(&seg, format!("${{1}}{}", v * mul)).into_owned();
            }
        }
        seg
    };
    let case_re = Regex::new(r"(?s)<hp:case.*?</hp:case>").unwrap();
    let default_re = Regex::new(r"(?s)<hp:default>.*?</hp:default>").unwrap();
    if !x.contains("<hp:switch>") {
        return fix(x, 1);
    }
    let x = case_re.replace(x, |c: &regex::Captures| fix(&c[0], 1)).into_owned();
    default_re.replace(&x, |c: &regex::Captures| fix(&c[0], 2)).into_owned()
}

/// 줄 간격(%)을 바꾼다(PERCENT 방식일 때만).
pub fn set_line_spacing(x: &str, percent: u32) -> String {
    Regex::new(r#"(<hh:lineSpacing type="PERCENT" value=")\d+"#)
        .unwrap()
        .replace_all(x, format!("${{1}}{percent}"))
        .into_owned()
}

pub fn set_align(x: &str, horizontal: &str) -> String {
    Regex::new(r#"horizontal="\w+""#).unwrap().replace(x, format!(r#"horizontal="{horizontal}""#)).into_owned()
}

pub fn set_tab(x: &str, tab: &str) -> String {
    Regex::new(r#"tabPrIDRef="\d+""#).unwrap().replace(x, format!(r#"tabPrIDRef="{tab}""#)).into_owned()
}

/// 글자 모양 높이(HWPUNIT, 10pt = 1000).
pub fn char_height(header: &str, id: &str) -> i64 {
    Regex::new(&format!(r#"<hh:charPr id="{id}" height="(\d+)""#))
        .unwrap()
        .captures(header)
        .and_then(|c| c[1].parse().ok())
        .unwrap_or(1000)
}

/// 오른쪽 정렬 점선 탭 하나를 가진 탭 모양.
pub fn right_dot_tab(id: u32, pos: i64) -> String {
    format!(
        r#"<hh:tabPr id="{id}" autoTabLeft="0" autoTabRight="0"><hp:switch><hp:case hp:required-namespace="http://www.hancom.co.kr/hwpml/2016/HwpUnitChar"><hh:tabItem pos="{pos}" type="RIGHT" leader="DOT" unit="HWPUNIT"/></hp:case><hp:default><hh:tabItem pos="{}" type="RIGHT" leader="DOT"/></hp:default></hp:switch></hh:tabPr>"#,
        pos * 2
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn margin_case_and_default() {
        let x = r#"<hh:paraPr id="7"><hp:switch><hp:case a="b"><hh:margin><hc:intent value="0" unit="HWPUNIT"/><hc:left value="2200" unit="HWPUNIT"/></hh:margin></hp:case><hp:default><hh:margin><hc:intent value="0"/><hc:left value="4400"/></hh:margin></hp:default></hp:switch></hh:paraPr>"#;
        let y = set_margin(x, Margin { left: Some(1000), intent: Some(-2300), ..Default::default() });
        assert!(y.contains(r#"<hc:left value="1000" unit"#));
        assert!(y.contains(r#"<hc:intent value="-2300" unit"#));
        assert!(y.contains(r#"<hc:left value="2000"/>"#));
        assert!(y.contains(r#"<hc:intent value="-4600"/>"#));
    }

    #[test]
    fn add_item_counts() {
        let mut h =
            r#"<hh:tabProperties itemCnt="1"><hh:tabPr id="0" autoTabLeft="0" autoTabRight="0"/></hh:tabProperties>"#
                .to_string();
        let id = add_item(&mut h, "hh:tabProperties", "hh:tabPr", |i| right_dot_tab(i, 48000)).unwrap();
        assert_eq!(id, "1");
        assert!(h.contains(r#"itemCnt="2""#));
        assert!(h.contains(r#"pos="96000""#));
    }
}
