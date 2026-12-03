//! 문구 바꾸기. 한 글자 모양(hp:t) 안에 있는 문구만 바꾸고, 글자 모양 경계에 걸린 곳은 알린다.

use crate::{pkg::Hwpx, xml};
use anyhow::Result;
use regex::Regex;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct ReplaceResult {
    pub from: String,
    pub to: String,
    pub replaced: usize,
    /// 글자 모양 경계에 걸려 못 바꾼 문단 글자(앞부분)
    pub missed: Vec<String>,
}

pub fn replace(pkg: &mut Hwpx, pairs: &[(String, String)]) -> Result<Vec<ReplaceResult>> {
    let t_re = Regex::new(r"(?s)(<hp:t(?:\s[^>]*)?>)(.*?)(</hp:t>)").unwrap();
    let mut results: Vec<ReplaceResult> = pairs
        .iter()
        .map(|(a, b)| ReplaceResult { from: a.clone(), to: b.clone(), replaced: 0, missed: vec![] })
        .collect();
    for name in pkg.section_names() {
        let mut sec = pkg.text(&name)?;
        for (k, (from, to)) in pairs.iter().enumerate() {
            let (ef, et) = (xml::escape(from), xml::escape(to));
            let mut count = 0;
            sec = t_re
                .replace_all(&sec, |c: &regex::Captures| {
                    let n = c[2].matches(&ef).count();
                    count += n;
                    format!("{}{}{}", &c[1], c[2].replace(&ef, &et), &c[3])
                })
                .into_owned();
            results[k].replaced += count;
            // 경계에 걸린 곳: 문단 글자에는 있는데 hp:t 하나에는 없는 경우
            let mut i = if to.contains(from.as_str()) { sec.len() } else { 0 };
            while let Some(off) = sec[i..].find("<hp:p ") {
                let st = i + off;
                let Some(e) = xml::element_end(&sec, st, "hp:p") else { break };
                let p = &sec[st..e];
                if !p[6..].contains("<hp:p ") {
                    let t = xml::text_of(p, false);
                    if t.contains(from.as_str()) {
                        let preview: String = t.chars().take(30).collect();
                        results[k].missed.push(preview);
                    }
                }
                i = st + 6;
            }
        }
        pkg.set_text(&name, sec);
    }
    Ok(results)
}
