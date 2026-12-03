//! OWPML(HWPX) 문자열을 그대로 다루는 작은 도구 모음.
//! 원본 바이트를 최대한 보존하려고 DOM으로 바꾸지 않고 구간(start..end)만 계산한다.

use regex::Regex;
use std::sync::LazyLock;

/// `start`에 있는 여는 태그(`<tag ` 또는 `<tag>`)에 짝이 맞는 닫는 태그 끝 위치.
pub fn element_end(s: &str, start: usize, tag: &str) -> Option<usize> {
    let open_sp = format!("<{tag} ");
    let open_gt = format!("<{tag}>");
    let close = format!("</{tag}>");
    // 자체 종료 태그
    let first_gt = s[start..].find('>')? + start;
    if s[..first_gt].ends_with('/') {
        return Some(first_gt + 1);
    }
    let mut depth = 0usize;
    let mut i = start;
    while i < s.len() {
        let rest = &s[i..];
        let next_open = [rest.find(&open_sp), rest.find(&open_gt)]
            .into_iter()
            .flatten()
            .min();
        let next_close = rest.find(&close);
        match (next_open, next_close) {
            (Some(o), Some(c)) if o < c => {
                // 자체 종료 여는 태그는 깊이에 넣지 않는다
                let gt = rest[o..].find('>').map(|g| o + g)?;
                if !rest[..gt].ends_with('/') {
                    depth += 1;
                }
                i += gt + 1;
            }
            (_, Some(c)) => {
                depth = depth.checked_sub(1)?;
                i += c + close.len();
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => return None,
        }
    }
    None
}

/// 구역(`<hs:sec>`)의 바로 아래 문단 구간들.
pub fn top_level_paras(sec: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let Some(sec_open) = sec.find("<hs:sec") else { return out };
    let Some(gt) = sec[sec_open..].find('>') else { return out };
    let mut i = sec_open + gt + 1;
    loop {
        let Some(off) = sec[i..].find('<') else { break };
        let p = i + off;
        if sec[p..].starts_with("<hp:p ") {
            match element_end(sec, p, "hp:p") {
                Some(e) => {
                    out.push((p, e));
                    i = e;
                }
                None => break,
            }
        } else {
            break;
        }
    }
    out
}

/// 중첩된 subList(표 셀·글상자 내부)를 지운 문자열.
pub fn strip_nested(p: &str) -> String {
    let mut out = String::with_capacity(p.len());
    let mut i = 0;
    while let Some(off) = p[i..].find("<hp:subList") {
        let s = i + off;
        out.push_str(&p[i..s]);
        match element_end(p, s, "hp:subList") {
            Some(e) => i = e,
            None => {
                i = p.len();
                break;
            }
        }
    }
    out.push_str(&p[i..]);
    out
}

static T_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<hp:t(?:\s[^>]*)?>(.*?)</hp:t>").unwrap());
static TAG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>").unwrap());

/// 문단 글자(중첩 제외 여부 선택).
pub fn text_of(p: &str, include_nested: bool) -> String {
    let src = if include_nested { p.to_string() } else { strip_nested(p) };
    T_RE.captures_iter(&src)
        .map(|c| unescape(&TAG_RE.replace_all(&c[1], "")))
        .collect::<Vec<_>>()
        .join("")
}

pub fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}
pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// 여는 태그 문자열에서 속성값.
pub fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let key = format!(" {name}=\"");
    let s = tag.find(&key)? + key.len();
    let e = tag[s..].find('"')? + s;
    Some(&tag[s..e])
}

/// 여는 태그 문자열의 속성값을 바꾼(없으면 추가한) 새 태그.
pub fn set_attr(tag: &str, name: &str, value: &str) -> String {
    let key = format!(" {name}=\"");
    if let Some(s) = tag.find(&key) {
        let vs = s + key.len();
        let ve = tag[vs..].find('"').unwrap() + vs;
        format!("{}{}{}", &tag[..vs], value, &tag[ve..])
    } else {
        let end = if tag.ends_with("/>") { tag.len() - 2 } else { tag.len() - 1 };
        format!("{} {}=\"{}\"{}", &tag[..end], name, value, &tag[end..])
    }
}

/// `s` 안의 모든 `<tag ...>` 여는 태그에 함수를 적용한다.
pub fn map_open_tags(s: &str, tag: &str, mut f: impl FnMut(&str) -> String) -> String {
    let open = format!("<{tag} ");
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while let Some(off) = s[i..].find(&open) {
        let st = i + off;
        let gt = s[st..].find('>').unwrap() + st + 1;
        out.push_str(&s[i..st]);
        out.push_str(&f(&s[st..gt]));
        i = gt;
    }
    out.push_str(&s[i..]);
    out
}

/// 첫 번째 `<tag ...>` 여는 태그(위치, 문자열).
pub fn first_open_tag<'a>(s: &'a str, tag: &str) -> Option<(usize, &'a str)> {
    let open = format!("<{tag} ");
    let st = s.find(&open)?;
    let gt = s[st..].find('>')? + st + 1;
    Some((st, &s[st..gt]))
}

static LINESEG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<hp:linesegarray>.*?</hp:linesegarray>").unwrap());
static SEG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"<hp:lineseg textpos="\d+" vertpos="(-?\d+)" vertsize="(\d+)" textheight="\d+" baseline="\d+" spacing="(-?\d+)""#).unwrap()
});

pub fn strip_linesegs(s: &str) -> String {
    LINESEG_RE.replace_all(s, "").into_owned()
}

/// 최상위 문단의 줄 배치 정보로 잰 높이(HWPUNIT). 줄 정보가 없으면 None.
pub fn para_height(p: &str) -> Option<i64> {
    let top = strip_nested(p);
    let seg = LINESEG_RE.find_iter(&top).last()?;
    let mut lo = i64::MAX;
    let mut hi = i64::MIN;
    for c in SEG_RE.captures_iter(seg.as_str()) {
        let v: i64 = c[1].parse().ok()?;
        let h: i64 = c[2].parse().ok()?;
        let sp: i64 = c[3].parse().ok()?;
        lo = lo.min(v);
        hi = hi.max(v + h + sp.max(0));
    }
    (hi > lo).then_some(hi - lo)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_end() {
        let s = r#"<hp:p a="1"><hp:run><hp:tbl><hp:tc><hp:subList><hp:p b="2"><hp:t>x</hp:t></hp:p></hp:subList></hp:tc></hp:tbl></hp:run></hp:p><hp:p c="3"/>"#;
        let e = element_end(s, 0, "hp:p").unwrap();
        assert!(s[..e].ends_with("</hp:run></hp:p>"));
        assert_eq!(text_of(&s[..e], false), "");
        assert_eq!(text_of(&s[..e], true), "x");
    }
    #[test]
    fn attrs() {
        let t = r#"<hp:pos treatAsChar="0" a="b"/>"#;
        assert_eq!(attr(t, "treatAsChar"), Some("0"));
        assert_eq!(set_attr(t, "treatAsChar", "1"), r#"<hp:pos treatAsChar="1" a="b"/>"#);
        assert_eq!(set_attr(t, "z", "9"), r#"<hp:pos treatAsChar="0" a="b" z="9"/>"#);
    }
}
