//! 글(줄마다 한 문단)과 `$…$` LaTeX 수식을 HWPX 문단으로 만든다.
//!
//! 틀 HWPX(한글이 저장한 문서)의 마지막 문단 모양을 그대로 써서, 본문 끝에 문단을 덧붙인다.
//! 수식 크기는 호출한 쪽이 정한다(한글로 잰 값 또는 rhwp 어림값).

use crate::equation::{self, EqSize};
use crate::{latex, pkg::Hwpx, xml};
use anyhow::{Result, bail};
use regex::Regex;

/// 한 줄을 글 조각과 수식 조각으로 나눈다. `\$`는 글자 $.
#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    Text(String),
    Math(String),
}

pub fn split_math(line: &str) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut in_math = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && chars.peek() == Some(&'$') {
            buf.push('$');
            chars.next();
        } else if c == '$' {
            if !buf.is_empty() {
                out.push(if in_math {
                    Piece::Math(std::mem::take(&mut buf))
                } else {
                    Piece::Text(std::mem::take(&mut buf))
                });
            }
            in_math = !in_math;
        } else {
            buf.push(c);
        }
    }
    if !buf.is_empty() {
        out.push(if in_math { Piece::Math(buf) } else { Piece::Text(buf) });
    }
    out
}

/// 모든 줄의 수식을 한컴 스크립트로 바꾼 목록(재기용). 모르는 LaTeX 명령도 함께 돌려준다.
pub fn scripts(lines: &[String]) -> (Vec<String>, Vec<String>) {
    let mut s = Vec::new();
    let mut unknown = Vec::new();
    for l in lines {
        for p in split_math(l) {
            if let Piece::Math(m) = p {
                let c = latex::to_hancom(&m);
                for u in c.unknown {
                    if !unknown.contains(&u) {
                        unknown.push(u);
                    }
                }
                s.push(c.script);
            }
        }
    }
    (s, unknown)
}

/// 틀 문서 끝에 문단들을 붙인다. `sizes`는 [`scripts`] 순서의 수식 크기.
pub fn append(pkg: &mut Hwpx, lines: &[String], sizes: &[EqSize], base_unit: u32) -> Result<()> {
    let (s, _) = scripts(lines);
    if s.len() != sizes.len() {
        bail!("수식 {}개에 크기 {}개", s.len(), sizes.len());
    }
    let mut sec = pkg.text("Contents/section0.xml")?;
    let paras = xml::top_level_paras(&sec);
    let Some(&(ls, le)) = paras.last() else { bail!("틀 문서에 문단이 없음") };
    let last = &sec[ls..le];
    let open = last[..last.find('>').unwrap() + 1].to_string();
    let open = xml::set_attr(&xml::set_attr(&open, "pageBreak", "0"), "columnBreak", "0");
    let charpr = Regex::new(r#"<hp:run charPrIDRef="(\d+)""#)
        .unwrap()
        .captures(last)
        .map(|c| c[1].to_string())
        .unwrap_or("0".into());
    let id_re = Regex::new(r#"<hp:(?:tbl|pic|equation|rect) id="(\d+)""#).unwrap();
    let mut next_id =
        id_re.captures_iter(&sec).filter_map(|c| c[1].parse::<u64>().ok()).max().unwrap_or(1_263_000_000) + 1;
    let z_re = Regex::new(r#"zOrder="(\d+)""#).unwrap();
    let mut next_z =
        z_re.captures_iter(&sec).filter_map(|c| c[1].parse::<u64>().ok()).max().map(|z| z + 1).unwrap_or(0);
    // 틀의 마지막 문단이 빈 문단이면 그 자리에 넣는다
    let last_empty =
        xml::text_of(last, true).trim().is_empty() && !last.contains("<hp:ctrl>") && !last.contains("<hp:tbl ");
    let mut k = 0;
    let mut built = String::new();
    for l in lines {
        let mut run = String::new();
        for p in split_math(l) {
            match p {
                Piece::Text(t) => run.push_str(&format!("<hp:t>{}</hp:t>", xml::escape(&t))),
                Piece::Math(_) => {
                    run.push_str(&equation::xml(next_id, next_z, &s[k], base_unit, sizes[k], equation::DEFAULT_FONT));
                    next_id += 1;
                    next_z += 1;
                    k += 1;
                }
            }
        }
        if run.is_empty() {
            built.push_str(&format!("{open}<hp:run charPrIDRef=\"{charpr}\"/></hp:p>"));
        } else {
            built.push_str(&format!("{open}<hp:run charPrIDRef=\"{charpr}\">{run}<hp:t/></hp:run></hp:p>"));
        }
    }
    if last_empty && !last.contains("<hp:secPr ") {
        sec.replace_range(ls..le, &built);
    } else {
        sec.insert_str(le, &built);
    }
    pkg.set_text("Contents/section0.xml", sec);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn split() {
        assert_eq!(
            split_math(r"질량 $2m$인 물체, 값 \$5"),
            vec![Piece::Text("질량 ".into()), Piece::Math("2m".into()), Piece::Text("인 물체, 값 $5".into())]
        );
    }
}
