//! 조판 규칙 위반 찾기 (구성 검사). 최종 판정은 렌더(hancom/render)로 한다.

use crate::model::{Exam, to_mm};
use crate::pic;
use hwpx_common::{pkg::Hwpx, xml};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    pub code: &'static str,
    pub level: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub question: Option<u32>,
    pub message: String,
}

fn f(code: &'static str, level: &'static str, q: Option<u32>, message: String) -> Finding {
    Finding { code, level, question: q, message }
}

pub const TOLERANCE_DISTORT: f64 = 0.02;

pub fn check(pkg: &Hwpx, sec: &str) -> (Exam, Vec<Finding>) {
    let exam = Exam::read(sec);
    let mut out = Vec::new();
    let lay = &exam.layout;
    out.extend(crate::eq::check(sec));
    if exam.blocks.is_empty() {
        out.push(f("L0", "error", None, "문항 번호(예: '1.')로 시작하는 문단을 찾지 못했습니다.".into()));
        return (exam, out);
    }
    // 번호 연속
    for (k, b) in exam.blocks.iter().enumerate() {
        if b.qnum != k as u32 + 1 {
            out.push(f("L0", "warn", Some(b.qnum), format!("문항 번호가 {}번째인데 {}번입니다.", k + 1, b.qnum)));
        }
    }
    for b in &exam.blocks {
        let q = Some(b.qnum);
        let paras = &exam.paras[b.first..b.last];
        // R1 블록화
        let anchored = paras[0].anchor && paras.len() == 2 && paras[1].is_wrapper;
        if !paras[0].wrapped && !anchored {
            let msg = match exam.block_height(b) {
                Some(h) if h > lay.col_h => format!(
                    "블록으로 묶여 있지 않습니다. 높이 약 {:.0}mm로 단 높이({:.0}mm)보다 커서 R3 예외 대상입니다.",
                    to_mm(h),
                    to_mm(lay.col_h)
                ),
                _ => "문항이 블록(쪼개짐 없는 1×1 표)으로 묶여 있지 않아 단·쪽 경계에서 쪼개질 수 있습니다.".into(),
            };
            out.push(f("L1", "error", q, msg));
        }
        // R4 빈 문단·수동 나눔
        let empties = paras.iter().filter(|p| p.empty).count();
        if empties > 0 {
            out.push(f("L2", "warn", q, format!("빈 문단 {empties}개로 여백을 만들고 있습니다.")));
        }
        let breaks = paras.iter().filter(|p| p.col_break || p.page_break).count();
        if breaks > 0 {
            out.push(f("L3", "warn", q, format!("수동 단/쪽 나눔 {breaks}개가 있습니다.")));
        }
        // 구역 정의 문단(머리 개체의 기준 문단)은 검사에서 뺀다
        let body_from = if paras[0].anchor && paras.len() > 1 { paras[1].start } else { paras[0].start };
        let block_xml = &sec[body_from..paras[paras.len() - 1].end];
        // R2 자동 번호
        if block_xml.contains("numType=\"PARA") || block_xml.contains("<hp:autoNum num=\"1\" numType=\"PARAGRAPH\"") {
            out.push(f("L8", "error", q, "문항 안에 자동 번호가 있습니다. 번호는 글자로 넣어야 합니다.".into()));
        }
        // R5·R6 그림
        for (s, e) in pic::spans(block_xml) {
            let p = pic::Pic::read(&block_xml[s..e], pkg);
            if matches!(p.wrap.as_str(), "SQUARE" | "TIGHT" | "THROUGH") {
                out.push(f(
                    "L5",
                    "error",
                    q,
                    format!("그림 {}이 글자 감싸기({})로 놓여 선지 줄바꿈을 흔듭니다.", p.name, p.wrap),
                ));
            } else if !p.treat_as_char {
                out.push(f("L5", "warn", q, format!("그림 {}이 글자처럼 취급되지 않습니다(떠 있는 그림).", p.name)));
            }
            if let Some(d) = p.distortion()
                && d > TOLERANCE_DISTORT
            {
                out.push(f(
                    "L6",
                    "warn",
                    q,
                    format!("그림 {}의 가로세로 비율이 원본과 {:.0}% 다릅니다.", p.name, d * 100.0),
                ));
            }
            if p.w > lay.col_w {
                out.push(f(
                    "L7",
                    "error",
                    q,
                    format!("그림 {} 폭 {:.0}mm가 단 폭 {:.0}mm보다 큽니다.", p.name, to_mm(p.w), to_mm(lay.col_w)),
                ));
            }
        }
        // 표 폭
        let mut i = 0;
        while let Some(off) = block_xml[i..].find("<hp:tbl ") {
            let st = i + off;
            let inline = xml::first_open_tag(&block_xml[st..], "hp:pos").and_then(|(_, t)| xml::attr(t, "treatAsChar"))
                == Some("1");
            let sz = if !inline { None } else { xml::first_open_tag(&block_xml[st..], "hp:sz") }
                .and_then(|(_, t)| xml::attr(t, "width"))
                .and_then(|v| v.parse::<i64>().ok());
            if let Some(w) = sz
                && w > lay.col_w + 10
            {
                out.push(f(
                    "L7",
                    "error",
                    q,
                    format!("표 폭 {:.0}mm가 단 폭 {:.0}mm보다 큽니다.", to_mm(w), to_mm(lay.col_w)),
                ));
            }
            i = st + 8;
        }
    }
    // 블록 간 여백 일관성
    let gaps: Vec<(i64, i64)> = exam
        .blocks
        .iter()
        .skip(1)
        .filter(|b| exam.paras[b.first].wrapped)
        .filter_map(|b| {
            let p = &sec[exam.paras[b.first].start..exam.paras[b.first].end];
            let (_, t) = xml::first_open_tag(p, "hp:outMargin")?;
            Some((xml::attr(t, "top")?.parse().ok()?, xml::attr(t, "bottom")?.parse().ok()?))
        })
        .collect();
    if let Some(first) = gaps.first()
        && gaps.iter().any(|g| (g.0 - first.0).abs() > 142 || (g.1 - first.1).abs() > 142)
    {
        out.push(f("L9", "warn", None, "문항 블록마다 위아래 여백이 다릅니다(허용 ±0.5mm).".into()));
    }
    // 쪽 단위
    for e in pkg
        .entries
        .iter()
        .filter(|e| e.name.starts_with("Contents/masterpage") || e.name.starts_with("Contents/section"))
    {
        let x = String::from_utf8_lossy(&e.data);
        if crate::page::total_pages(&x).1 > 0 {
            out.push(f("L11", "info", None, format!(
                "쪽번호 옆 전체 쪽수가 숫자로 고정돼 있습니다({}). 여러 과목을 묶은 시험지라면 그대로 두고, 아니면 fix --auto-total-pages로 자동 번호로 바꾸세요.",
                e.name.trim_start_matches("Contents/")
            )));
        }
    }
    let (split_sec, _) = crate::page::split_floating(sec);
    if crate::page::raise_boxes(pkg, &split_sec, 1.5).1 > 0 {
        out.push(f("L12", "warn", None, "쪽 아래 상자가 쪽번호 상자와 붙어 있거나 겹칩니다.".into()));
    }
    {
        let mut probe = Hwpx {
            entries: pkg
                .entries
                .iter()
                .map(|e| hwpx_common::pkg::Entry { name: e.name.clone(), data: e.data.clone(), stored: e.stored })
                .collect(),
        };
        if crate::page::lower_page_number(&mut probe, sec).unwrap_or(0) > 0 {
            out.push(f(
                "L12",
                "warn",
                None,
                "쪽번호 상자가 본문 영역까지 올라와 단 아래쪽 글과 겹칠 수 있습니다.".into(),
            ));
        }
    }
    if split_sec.len() != sec.len() {
        out.push(f("L13", "warn", None, "쪽 기준 상자가 문항 내용과 같은 문단에 들어 있습니다.".into()));
    }
    (exam, out)
}
