//! 외부 양식 없이 문항 명세를 인쇄용 HWPX로 만든다.

use crate::{check, fix, model::Layout};
use anyhow::{Context, Result, bail, ensure};
use hwpx_common::{mm, pkg::Hwpx, render, xml};
use rhwp::model::style::{Alignment, UnderlineType};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

pub const SCHEMA: &str = include_str!("../exam.schema.json");
const MAX_QUESTIONS: usize = 99;
const CHOICES: [char; 5] = ['①', '②', '③', '④', '⑤'];
const SECTION: &str = "Contents/section0.xml";
const HEADER: &str = "Contents/header.xml";

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    title: Option<String>,
    top: Option<String>,
    period: Option<String>,
    subtitle: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Question {
    stem: String,
    passage: Option<String>,
    source: Option<String>,
    #[serde(default)]
    bogi: Vec<String>,
    choices: Vec<String>,
    answer: usize,
    explanation: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Spec {
    #[serde(default)]
    header: Header,
    questions: Vec<Question>,
}

#[derive(Serialize)]
struct SpecError {
    path: String,
    message: String,
}

fn parse(text: &str) -> Result<Spec, Vec<SpecError>> {
    let spec: Spec = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| vec![SpecError { path: "$".into(), message: e.to_string() }])?;
    let mut errors = Vec::new();
    let mut error = |path: String, message: &str| errors.push(SpecError { path, message: message.into() });
    let mut text_fields = Vec::new();
    for (key, value) in [
        ("title", &spec.header.title),
        ("top", &spec.header.top),
        ("period", &spec.header.period),
        ("subtitle", &spec.header.subtitle),
    ] {
        if let Some(v) = value {
            text_fields.push((format!("header.{key}"), v, false));
        }
    }
    if !(1..=MAX_QUESTIONS).contains(&spec.questions.len()) {
        error("questions".into(), "문항은 1~99개여야 합니다.");
    }
    for (i, q) in spec.questions.iter().enumerate() {
        let path = format!("questions[{i}]");
        text_fields.push((format!("{path}.stem"), &q.stem, false));
        for (key, value, multiline) in
            [("passage", &q.passage, true), ("source", &q.source, false), ("explanation", &q.explanation, true)]
        {
            if let Some(v) = value {
                text_fields.push((format!("{path}.{key}"), v, multiline));
            }
        }
        if !(2..=CHOICES.len()).contains(&q.choices.len()) {
            error(format!("{path}.choices"), "선지는 2~5개여야 합니다.");
        }
        if !(1..=q.choices.len()).contains(&q.answer) {
            error(format!("{path}.answer"), "정답은 첫 선지를 1로 세는 선지 번호여야 합니다.");
        }
        for (j, c) in q.choices.iter().enumerate() {
            let field = format!("{path}.choices[{j}]");
            if c.trim_start().starts_with(CHOICES) {
                error(field.clone(), "선지 번호(①~⑤)는 자동으로 붙습니다.");
            }
            if q.choices[..j].iter().any(|p| p.trim() == c.trim()) {
                error(field.clone(), "앞선 선지와 내용이 같습니다.");
            }
            text_fields.push((field, c, false));
        }
        for (j, v) in q.bogi.iter().enumerate() {
            text_fields.push((format!("{path}.bogi[{j}]"), v, false));
        }
    }
    for (path, value, multiline) in text_fields {
        if value.trim().is_empty() {
            error(path, "빈 문자열은 쓸 수 없습니다. 선택 항목은 생략하세요.");
        } else if !multiline && value.contains(['\n', '\r']) {
            error(path, "이 항목은 한 줄로 입력하세요.");
        } else if value.chars().any(|c| {
            !matches!(c, '\n' | '\r' | '\u{0020}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
        }) {
            error(path, "탭이나 XML에서 사용할 수 없는 제어 문자가 들어 있습니다.");
        } else if !path.ends_with(".explanation")
            && value.lines().any(|line| {
                line.matches("**").count() % 2 != 0 || line.split("**").skip(1).step_by(2).any(|t| t.trim().is_empty())
            })
        {
            error(path, "강조할 글자를 한 줄 안에서 **…**로 감싸 주세요.");
        }
    }
    if errors.is_empty() { Ok(spec) } else { Err(errors) }
}

struct Styles {
    base: usize,
    bold: usize,
    emphasis: usize,
    title: usize,
    center: usize,
    student: usize,
}

fn template() -> Result<(Hwpx, Styles)> {
    // rhwp에 내장된 빈 한글 문서의 글꼴·기본 문서 설정을 사용한다.
    let mut core = rhwp::DocumentCore::new_empty();
    core.create_blank_document_native().map_err(|e| anyhow::anyhow!("내장 빈 문서를 열지 못함: {e:?}"))?;
    let doc = core.document_mut();
    let page = &mut doc.sections[0].section_def.page_def;
    page.margin_left = mm(20.0) as _;
    page.margin_right = mm(20.0) as _;
    let doc_info = &mut doc.doc_info;
    let base = doc_info.char_shapes.len();
    let mut normal = doc_info.char_shapes[0].clone();
    normal.base_size = 1100;
    let bold = rhwp::model::style::CharShape { bold: true, ..normal.clone() };
    let emphasis = rhwp::model::style::CharShape { underline_type: UnderlineType::Bottom, ..bold.clone() };
    let title = rhwp::model::style::CharShape { base_size: 2200, ..bold.clone() };
    doc_info.char_shapes.extend([normal, bold, emphasis, title]);
    let center = doc_info.para_shapes.len();
    let centered = rhwp::model::style::ParaShape { alignment: Alignment::Center, ..doc_info.para_shapes[0].clone() };
    let student = rhwp::model::style::ParaShape { spacing_before: 700, spacing_after: 2800, ..centered.clone() };
    doc_info.para_shapes.extend([centered, student]);
    let styles = Styles { base, bold: base + 1, emphasis: base + 2, title: base + 3, center, student: center + 1 };
    let bytes = rhwp::serializer::hwpx::serialize_hwpx(doc)
        .map_err(|e| anyhow::anyhow!("내장 빈 문서를 HWPX로 만들지 못함: {e:?}"))?;
    Ok((Hwpx::from_bytes(&bytes)?, styles))
}

fn paragraph(text: &str, para: usize, char_pr: usize, emphasis: usize) -> String {
    let mut p = format!(
        r#"<hp:p id="2147483648" paraPrIDRef="{para}" styleIDRef="0" pageBreak="0" columnBreak="0" merged="0">"#
    );
    for (i, t) in text.split("**").enumerate().filter(|(_, t)| !t.is_empty()) {
        let shape = if i % 2 == 0 { char_pr } else { emphasis };
        write!(p, r#"<hp:run charPrIDRef="{shape}"><hp:t>{}</hp:t></hp:run>"#, xml::escape(t)).unwrap();
    }
    p.push_str("</hp:p>");
    p
}

fn generate(spec: &Spec) -> Result<(Hwpx, Vec<check::Finding>)> {
    let (mut pkg, s) = template()?;
    let mut header = pkg.text(HEADER)?;
    let border = fix::borderless_fill(&mut header);
    pkg.set_text(HEADER, header);
    let blank = pkg.text(SECTION)?;
    let paras = xml::top_level_paras(&blank);
    let &(first, first_end) = paras.first().context("내장 문서에 구역 정의 문단이 없습니다.")?;
    let mut sec = blank[..first].to_string();
    sec.push_str(&xml::strip_linesegs(&blank[first..first_end]));
    let layout = Layout::read(&blank);
    let h = &spec.header;
    let top = [h.top.as_deref(), h.period.as_deref()].into_iter().flatten().collect::<Vec<_>>().join("   |   ");
    if !top.is_empty() {
        sec.push_str(&paragraph(&top, s.center, s.base, s.emphasis));
    }
    sec.push_str(&paragraph(h.title.as_deref().unwrap_or("학습 확인 문제"), s.center, s.title, s.emphasis));
    if let Some(subtitle) = &h.subtitle {
        sec.push_str(&paragraph(subtitle, s.center, s.base, s.emphasis));
    }
    let total = spec.questions.len();
    sec.push_str(&paragraph(
        &format!("학년 ______    반 ______    번호 ______    이름 ______________    |    총 {total}문항"),
        s.student,
        s.base,
        s.emphasis,
    ));
    let mut findings = Vec::new();
    let base_ref = s.base.to_string();
    // 본문 11pt의 전각 폭과 기본 줄 간격으로 문항 높이를 가늠한다.
    let chars_per_line = (layout.col_w / 1100 - 2).max(1) as usize;
    let line_count = |text: &str| text.chars().count().div_ceil(chars_per_line).max(1);
    for (i, q) in spec.questions.iter().enumerate() {
        let number = i + 1;
        let stem = format!("{number}. {}", q.stem.trim());
        let mut inner = paragraph(&stem, 0, s.bold, s.emphasis);
        let mut lines = line_count(&stem);
        let mut add_line = |text: &str| {
            let text = text.trim();
            lines += line_count(text);
            inner.push_str(&paragraph(text, 0, s.base, s.emphasis));
        };
        if let Some(passage) = &q.passage {
            for line in passage.lines().filter(|l| !l.trim().is_empty()) {
                add_line(line);
            }
        }
        if let Some(source) = &q.source {
            add_line(&format!("〈{}〉", source.trim()));
        }
        if !q.bogi.is_empty() {
            add_line("〈보기〉");
            for line in &q.bogi {
                add_line(line);
            }
        }
        for (c, text) in CHOICES.iter().zip(&q.choices) {
            add_line(&format!("{c} {}", text.trim()));
        }
        if lines as i64 * 1760 > layout.col_h - mm(5.0) {
            findings.push(check::Finding {
                code: "L1",
                level: "error",
                question: Some(number as u32),
                message: "한 쪽에 묶기에는 문항이 깁니다. 지문이나 선지를 줄여 주세요.".into(),
            });
            continue;
        }
        let gap = (if i == 0 { 0 } else { mm(1.5) }, mm(3.0));
        sec.push_str(&fix::wrap_question(
            &inner,
            layout.col_w,
            gap,
            &border,
            &base_ref,
            1_900_000_001 + i as u64,
            i as u64,
        ));
    }
    sec.push_str(&blank[paras.last().unwrap().1..]);
    pkg.set_text(SECTION, sec);
    if findings.is_empty() {
        findings = check::check(&pkg, &pkg.text(SECTION)?).1;
    }
    Ok((pkg, findings))
}

fn answer_key(spec: &Spec) -> String {
    let title = spec.header.title.as_deref().unwrap_or("학습 확인 문제");
    let mut key = format!("# {title} — 정답\n\n");
    for (i, q) in spec.questions.iter().enumerate() {
        writeln!(key, "{}. {} {}", i + 1, CHOICES[q.answer - 1], q.choices[q.answer - 1].trim()).unwrap();
        if let Some(explanation) = &q.explanation {
            writeln!(key, "\n   {}\n", explanation.trim().replace('\n', "\n   ")).unwrap();
        }
    }
    key
}

fn sidecar(out: &Path, suffix: &str) -> PathBuf {
    let mut name = out.file_stem().unwrap_or_default().to_os_string();
    name.push(suffix);
    out.with_file_name(name)
}

fn save_new(path: &Path, data: &[u8]) -> Result<()> {
    let ctx = || format!("새 파일을 저장하지 못했습니다: {}", path.display());
    OpenOptions::new().write(true).create_new(true).open(path).with_context(ctx)?.write_all(data).with_context(ctx)
}

pub fn run(input: &Path, output: &Path, hancom: bool, as_json: bool) -> Result<i32> {
    let text = fs::read_to_string(input).with_context(|| format!("명세를 읽지 못했습니다: {}", input.display()))?;
    let spec = match parse(&text) {
        Ok(spec) => spec,
        Err(errors) => {
            if as_json {
                println!("{}", serde_json::to_string_pretty(&json!({"errors": errors}))?);
            } else {
                for e in errors {
                    eprintln!("{}: {}", e.path, e.message);
                }
            }
            return Ok(1);
        }
    };
    ensure!(output.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("hwpx")), "-o는 .hwpx 파일이어야 합니다.");
    let key = sidecar(output, "_정답.md");
    let pdf = hancom.then(|| sidecar(output, "_미리보기.pdf"));
    for p in [Some(output), Some(key.as_path()), pdf.as_deref()].into_iter().flatten() {
        match p.symlink_metadata() {
            Ok(_) => bail!("기존 파일을 덮어쓸 수 없습니다: {}", p.display()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(|| format!("출력 경로를 확인하지 못했습니다: {}", p.display())),
        }
    }
    if hancom {
        ensure!(render::hancom_available(), "한글 자동화가 없습니다. --hancom 없이 다시 실행하세요.");
    }
    let (pkg, mut findings) = generate(&spec)?;
    let questions = spec.questions.len();
    let errors = findings.iter().filter(|f| f.level == "error").count();
    if errors > 0 {
        if as_json {
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({"questions": questions, "findings": findings, "errors": errors}))?
            );
        } else {
            crate::print_findings(&findings);
        }
        return Ok(2);
    }
    let bytes = pkg.to_bytes()?;
    let pages_rhwp = render::rhwp_pages(&bytes, None)?;
    ensure!(pages_rhwp > 0, "rhwp에서 본문 쪽을 찾지 못했습니다.");
    save_new(output, &bytes)?;
    save_new(&key, answer_key(&spec).as_bytes())?;
    let pages_hancom = if let Some(p) = &pdf {
        let n = render::hancom_pages(output, Some(p), crate::HANCOM_TIMEOUT).with_context(|| {
            format!("시험지와 정답은 저장했지만 한글 미리보기를 만들지 못했습니다: {}", output.display())
        })?;
        ensure!(
            n > 0 && p.metadata().is_ok_and(|m| m.is_file() && m.len() > 0),
            "시험지와 정답은 저장했지만 한글 쪽수 또는 PDF를 확인하지 못했습니다."
        );
        if n != pages_rhwp {
            findings.push(check::Finding {
                code: "L10",
                level: "warn",
                question: None,
                message: format!("쪽수가 한글 {n}쪽, rhwp {pages_rhwp}쪽으로 다릅니다. 한글 결과를 기준으로 보세요."),
            });
        }
        Some(n)
    } else {
        None
    };
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "output": output, "answer_key": key, "pdf": pdf, "questions": questions,
                "pages_rhwp": pages_rhwp, "pages_hancom": pages_hancom, "findings": findings, "errors": errors
            }))?
        );
    } else {
        println!(
            "시험지 {} ({}문항, {}쪽)\n정답 {}",
            output.display(),
            questions,
            pages_hancom.unwrap_or(pages_rhwp),
            key.display()
        );
        if let Some(p) = pdf {
            println!("미리보기 {}", p.display());
        }
        crate::print_findings(&findings);
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_items_with_paths() {
        let errors = parse(r#"{"questions":[{"stem":" ","choices":["① 하나","① 하나"],"answer":3}]}"#).err().unwrap();
        for field in ["stem", "choices[0]", "choices[1]", "answer"] {
            assert!(errors.iter().any(|e| e.path == format!("questions[0].{field}")));
        }
    }

    #[test]
    fn reports_a_question_that_is_too_tall_to_keep_together() -> Result<()> {
        let text = json!({"questions": [{
            "stem": "다음 자료를 읽고 답하세요.",
            "passage": "가나다라마바사아자차카타파하\n".repeat(50),
            "choices": ["A", "B"], "answer": 2
        }]});
        let spec = parse(&text.to_string()).ok().unwrap();
        let (_, findings) = generate(&spec)?;
        assert_eq!(findings.len(), 1);
        assert_eq!((findings[0].code, findings[0].level, findings[0].question), ("L1", "error", Some(1)));
        Ok(())
    }

    #[test]
    fn builds_twenty_numbered_blocks_without_a_template() -> Result<()> {
        let questions: Vec<_> = (1..=20)
            .map(|n| {
                json!({
                    "stem": format!("<조선>에서 **옳은** 설명은? ({n})"),
                    "passage": "1. 구역으로 착각하면 안 되는 지문\n자료 & 설명",
                    "source": "학습 자료 3쪽", "bogi": ["ㄱ. 전기", "ㄴ. 후기"],
                    "choices": ["정답 예시", "오답 예시"], "answer": 1, "explanation": "지문에 나온다."
                })
            })
            .collect();
        let spec = parse(&json!({"header": {"title":"역사"}, "questions": questions}).to_string()).ok().unwrap();
        let (pkg, findings) = generate(&spec)?;
        assert!(findings.is_empty(), "{findings:?}");
        let sec = pkg.text(SECTION)?;
        let exam = crate::model::Exam::read(&sec);
        assert_eq!(exam.blocks.iter().map(|b| b.qnum).collect::<Vec<_>>(), (1..=20).collect::<Vec<_>>());
        assert!(exam.blocks.iter().all(|b| exam.paras[b.first].wrapped));
        assert!(sec.contains("&lt;조선&gt;") && sec.contains("자료 &amp; 설명") && sec.contains("② 오답 예시"));
        assert!(!sec.contains("**") && !sec.contains("지문에 나온다"));
        assert!(answer_key(&spec).contains("20. ① 정답 예시"));
        assert!(render::rhwp_pages(&pkg.to_bytes()?, None)? > 1);
        Ok(())
    }
}
