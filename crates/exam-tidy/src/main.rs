//! exam-tidy: 시험지 HWPX 생성·조판 점검·정리 도구.

mod answer;
mod build;
mod check;
mod eq;
mod fix;
mod model;
mod page;
mod pic;

use hwpx_common::{pkg, render, replace};

use anyhow::{Result, bail};
use clap::{Parser, Subcommand};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Parser)]
#[command(name = "exam-tidy", version, about = "시험지 HWPX 생성·조판 점검·정리")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// 문항 JSON으로 A4 시험지 HWPX 만들기 (양식 파일 불필요)
    Build {
        /// 문항 명세 JSON (UTF-8)
        spec: PathBuf,
        /// 새 시험지 파일 (.hwpx)
        #[arg(short, long)]
        output: PathBuf,
        /// 기존 시험지의 쪽 모양과 머리말을 보존할 HWPX 틀
        #[arg(long)]
        template: Option<PathBuf>,
        /// 한글로 쪽수를 검증하고 미리보기 PDF 저장
        #[arg(long)]
        hancom: bool,
        #[arg(long)]
        json: bool,
    },
    /// build용 JSON 스키마 출력
    Schema,
    /// 규칙 위반 보기 (오류가 있으면 종료 코드 2)
    Check {
        file: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// 정리본 만들기: 문항 블록화, 빈 문단·수동 나눔 제거, 그림 비율·배치 정리
    Fix {
        file: PathBuf,
        /// 결과 파일 (기본: 원본이름_정리.hwpx)
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// 문항 위 여백 mm (1번 문항은 0)
        #[arg(long, default_value_t = 1.5)]
        gap_top_mm: f64,
        /// 문항 아래 여백 mm
        #[arg(long, default_value_t = 3.0)]
        gap_bottom_mm: f64,
        /// 문항 그림 폭을 이 값(mm)으로 통일
        #[arg(long)]
        pic_width_mm: Option<f64>,
        /// 수동 단/쪽 나눔을 그대로 둔다
        #[arg(long)]
        keep_breaks: bool,
        /// 수식 기본 크기(pt)를 통일 (기본: 문서에서 가장 많이 쓴 크기)
        #[arg(long)]
        eq_pt: Option<f64>,
        /// 수식 글꼴을 통일 (기본: 문서에서 가장 많이 쓴 글꼴)
        #[arg(long)]
        eq_font: Option<String>,
        /// 쪽번호 옆 고정 숫자를 전체 쪽수 자동 번호로 바꾼다 (여러 과목 묶음 시험지는 쓰지 않는다)
        #[arg(long)]
        auto_total_pages: bool,
        /// 한글 2022로 열어 쪽수 확인
        #[arg(long)]
        hancom: bool,
        /// 한글로 미리보기 PDF 저장 (--hancom 필요)
        #[arg(long)]
        pdf: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// 문구 바꾸기: -r 찾을말=바꿀말
    Replace {
        file: PathBuf,
        #[arg(short = 'r', long = "replace", required = true)]
        pairs: Vec<String>,
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(long)]
        hancom: bool,
        #[arg(long)]
        json: bool,
    },
    /// 한글 2022로 쪽수 세기·PDF 저장
    Hancom {
        file: PathBuf,
        #[arg(long)]
        pdf: Option<PathBuf>,
        /// 쪽별 PNG를 저장할 폴더
        #[arg(long)]
        png: Option<PathBuf>,
    },
    /// rhwp로 쪽수 세기·쪽별 SVG
    Render {
        file: PathBuf,
        #[arg(long)]
        svg: Option<PathBuf>,
    },
    /// LaTeX를 한컴 수식 스크립트로 바꾸고 크기를 잰다
    Latex {
        /// LaTeX 식(여러 개 가능)
        #[arg(required = true)]
        exprs: Vec<String>,
        /// 수식 기본 크기(HWPUNIT, 10pt = 1000)
        #[arg(long, default_value_t = 1000)]
        base_unit: u32,
        /// 한글로 실제 크기를 잰다
        #[arg(long)]
        hancom: bool,
        #[arg(long)]
        json: bool,
    },
    /// 글과 $…$ LaTeX 수식으로 HWPX 문단을 만든다 (틀 문서 끝에 덧붙임)
    Compose {
        /// 글 파일(UTF-8, 한 줄이 한 문단)
        input: PathBuf,
        /// 틀 HWPX (한글로 저장한 문서)
        #[arg(long)]
        template: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long, default_value_t = 1000)]
        base_unit: u32,
        /// 수식 크기를 한글로 잰다(없으면 rhwp 어림값)
        #[arg(long)]
        hancom: bool,
        /// 만든 뒤 한글로 PDF 저장
        #[arg(long)]
        pdf: Option<PathBuf>,
    },
    /// 정답지 만들기: 시험지를 틀로 1단 맨 위 정답 상자 + 2단 문항별 풀이(정답·오답 풀이)
    AnswerKey {
        /// 시험지 HWPX (문항 블록화된 것, 틀로 씀)
        exam: PathBuf,
        /// 정답·풀이 JSON ({"items":[{"answer":2,"why":"…","wrong":["① …"]}]})
        #[arg(long)]
        key: PathBuf,
        /// 결과 파일 (기본: 원본이름_정답.hwpx)
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// 한글로 열어 쪽수 확인
        #[arg(long)]
        hancom: bool,
        /// 한글로 미리보기 PDF 저장
        #[arg(long)]
        pdf: Option<PathBuf>,
    },
    /// 용지 크기 바꾸기: 글자·여백·표·그림을 한 비율로 늘이거나 줄여 쪽 나눔은 그대로 (크기는 사용자에게 물어서 정한다)
    Paper {
        file: PathBuf,
        /// 용지: a4, a3, a5, b4, b5, letter, 8절, 16절 또는 가로x세로(mm). 기본값 없음
        #[arg(long)]
        size: String,
        /// 결과 파일 (기본: 원본이름_<크기>.hwpx)
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// 한글로 열어 바꾸기 전후 쪽수 확인
        #[arg(long)]
        hancom: bool,
        /// 한글로 미리보기 PDF 저장
        #[arg(long)]
        pdf: Option<PathBuf>,
    },
    /// 문단·문항 구조 보기 (디버깅)
    Dump { file: PathBuf },
}

const HANCOM_TIMEOUT: Duration = Duration::from_secs(180);

fn default_out(input: &Path, suffix: &str) -> PathBuf {
    let stem = input.file_stem().unwrap_or_default().to_string_lossy();
    input.with_file_name(format!("{stem}_{suffix}.hwpx"))
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

fn print_findings(findings: &[check::Finding]) {
    if findings.is_empty() {
        println!("규칙 위반 없음");
    }
    for f in findings {
        let q = f.question.map(|q| format!("{q}번 ")).unwrap_or_default();
        println!("[{}] {:5} {}{}", f.code, f.level, q, f.message);
    }
}

fn main() {
    match run() {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("오류: {e:#}");
            std::process::exit(1);
        }
    }
}

fn run() -> Result<i32> {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Build { spec, output, template, hancom, json } => {
            build::run(&spec, &output, template.as_deref(), hancom, json)
        }
        Cmd::Schema => {
            print!("{}", build::SCHEMA);
            Ok(0)
        }
        Cmd::Check { file, json } => {
            let pkg = pkg::Hwpx::open(&file)?;
            let sec = pkg.text("Contents/section0.xml")?;
            let (exam, findings) = check::check(&pkg, &sec);
            let errors = findings.iter().filter(|f| f.level == "error").count();
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "questions": exam.blocks.len(), "layout": exam.layout, "findings": findings, "errors": errors
                    }))?
                );
            } else {
                println!(
                    "문항 {}개, 단 {}개(단 폭 {:.0}mm, 단 높이 {:.0}mm)",
                    exam.blocks.len(),
                    exam.layout.cols,
                    model::to_mm(exam.layout.col_w),
                    model::to_mm(exam.layout.col_h)
                );
                print_findings(&findings);
            }
            Ok(if errors > 0 { 2 } else { 0 })
        }
        Cmd::Fix {
            file,
            output,
            gap_top_mm,
            gap_bottom_mm,
            pic_width_mm,
            keep_breaks,
            eq_pt,
            eq_font,
            auto_total_pages,
            hancom,
            pdf,
            json,
        } => {
            let out = output.unwrap_or_else(|| default_out(&file, "정리"));
            if same_file(&file, &out) || file == out {
                bail!("원본을 덮어쓸 수 없습니다. -o로 다른 이름을 주세요.");
            }
            if pdf.is_some() && !hancom {
                bail!("--pdf는 --hancom과 함께 씁니다.");
            }
            let bytes = std::fs::read(&file)?;
            let mut pkg = pkg::Hwpx::from_bytes(&bytes)?;
            let rhwp_before = render::rhwp_pages(&bytes, None).ok();
            let hancom_before = if hancom { Some(render::hancom_pages(&file, None, HANCOM_TIMEOUT)?) } else { None };
            let opt = fix::FixOptions {
                gap_top_mm,
                gap_bottom_mm,
                pic_width_mm,
                keep_breaks,
                eq_pt,
                eq_font,
                auto_total_pages,
            };
            let report = fix::fix(&mut pkg, &opt)?;
            pkg.save(&out)?;
            let saved = std::fs::read(&out)?;
            let sec = pkg.text("Contents/section0.xml")?;
            let (_, mut findings) = check::check(&pkg, &sec);
            let rhwp_after = render::rhwp_pages(&saved, None).map_err(|e| e.to_string());
            let hancom_after =
                if hancom { Some(render::hancom_pages(&out, pdf.as_deref(), HANCOM_TIMEOUT)?) } else { None };
            let (before, after) = match (hancom_before, hancom_after) {
                (Some(b), Some(a)) => (Some(b), Some(a)),
                _ => (rhwp_before, rhwp_after.as_ref().ok().copied()),
            };
            if let (Some(b), Some(a)) = (before, after)
                && a > b
            {
                findings.push(check::Finding {
                    code: "L4",
                    level: "warn",
                    question: None,
                    message: format!("쪽수가 {b}쪽에서 {a}쪽으로 늘었습니다."),
                });
            }
            if let (Some(h), Ok(r)) = (hancom_after, &rhwp_after)
                && h != *r
            {
                findings.push(check::Finding {
                    code: "L10",
                    level: "warn",
                    question: None,
                    message: format!("쪽수가 한글 {h}쪽, rhwp {r}쪽으로 다릅니다. 한글 결과를 기준으로 보세요."),
                });
            }
            let errors = findings.iter().filter(|f| f.level == "error").count();
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "output": out, "report": report, "pages_rhwp_before": rhwp_before,
                        "pages_rhwp": rhwp_after.as_ref().ok(), "rhwp_error": rhwp_after.as_ref().err(),
                        "pages_hancom_before": hancom_before, "pages_hancom": hancom_after,
                        "pdf": pdf, "findings": findings, "errors": errors
                    }))?
                );
            } else {
                println!("저장: {}", out.display());
                println!(
                    "문항 {}개 중 {}개 블록화, 빈 문단 {}개·수동 나눔 {}개 제거, 그림 {}개 정리",
                    report.questions,
                    report.wrapped,
                    report.empty_removed,
                    report.breaks_removed,
                    report.pictures_fixed
                );
                println!(
                    "떠 있는 상자 분리 {}개, 전체 쪽수 자동 번호 {}곳, 쪽번호 상자 내림·옆 상자 올림 {}개",
                    report.floating_split, report.total_page_fields, report.boxes_raised
                );
                let e = &report.equations;
                println!(
                    "수식: 크기 통일 {}개, 글꼴 통일 {}개, 글자처럼 배치 {}개, 선지 표 행 높이 맞춤 {}개",
                    e.resized, e.refonted, e.inlined, e.choice_rows
                );
                if !report.too_tall.is_empty() {
                    println!("단보다 길어 블록화하지 않은 문항(R3): {:?}", report.too_tall);
                }
                println!("쪽수 rhwp: {:?} → {:?}", rhwp_before, rhwp_after.as_ref().ok());
                if hancom {
                    println!("쪽수 한글: {:?} → {:?}", hancom_before, hancom_after);
                }
                print_findings(&findings);
            }
            let warn_pages = findings.iter().any(|f| f.code == "L4");
            Ok(if errors > 0 || warn_pages { 2 } else { 0 })
        }
        Cmd::Replace { file, pairs, output, hancom, json } => {
            let out = output.unwrap_or_else(|| default_out(&file, "수정"));
            if same_file(&file, &out) || file == out {
                bail!("원본을 덮어쓸 수 없습니다. -o로 다른 이름을 주세요.");
            }
            let pairs: Vec<(String, String)> = pairs
                .iter()
                .map(|p| {
                    p.split_once('=')
                        .map(|(a, b)| (a.to_string(), b.to_string()))
                        .ok_or_else(|| anyhow::anyhow!("'{p}': 찾을말=바꿀말 형식이어야 합니다"))
                })
                .collect::<Result<_>>()?;
            let mut pkg = pkg::Hwpx::open(&file)?;
            let results = replace::replace(&mut pkg, &pairs)?;
            pkg.save(&out)?;
            let pages = if hancom { Some(render::hancom_pages(&out, None, HANCOM_TIMEOUT)?) } else { None };
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({"output": out, "results": results, "pages_hancom": pages}))?
                );
            } else {
                println!("저장: {}", out.display());
                for r in &results {
                    println!("'{}' → '{}': {}곳", r.from, r.to, r.replaced);
                    for m in &r.missed {
                        println!("  못 바꾼 곳(글자 모양 경계): {m}…");
                    }
                }
                if let Some(p) = pages {
                    println!("한글 쪽수: {p}");
                }
            }
            Ok(if results.iter().any(|r| !r.missed.is_empty()) { 2 } else { 0 })
        }
        Cmd::Hancom { file, pdf, png } => {
            let n = render::hancom_run(&file, pdf.as_deref(), png.as_deref(), HANCOM_TIMEOUT)?;
            println!("한글 쪽수: {n}");
            if let Some(p) = pdf {
                println!("PDF: {}", p.display());
            }
            Ok(0)
        }
        Cmd::Render { file, svg } => {
            let bytes = std::fs::read(&file)?;
            let n = render::rhwp_pages(&bytes, svg.as_deref())?;
            println!("rhwp 쪽수: {n}");
            Ok(0)
        }
        Cmd::Latex { exprs, base_unit, hancom, json } => {
            let conv: Vec<_> = exprs.iter().map(|e| hwpx_common::latex::to_hancom(e)).collect();
            let scripts: Vec<String> = conv.iter().map(|c| c.script.clone()).collect();
            let est: Vec<_> = scripts.iter().map(|s| hwpx_common::equation::estimate(s, base_unit)).collect();
            let measured = if hancom {
                Some(render::hancom_measure_equations(&scripts, base_unit, HANCOM_TIMEOUT)?)
            } else {
                None
            };
            let rows: Vec<_> = exprs
                .iter()
                .enumerate()
                .map(|(i, e)| {
                    json!({
                        "latex": e, "script": conv[i].script, "unknown": conv[i].unknown,
                        "estimate": est[i], "hancom": measured.as_ref().map(|m| m[i]),
                    })
                })
                .collect();
            if json {
                println!("{}", serde_json::to_string_pretty(&rows)?);
            } else {
                for (i, e) in exprs.iter().enumerate() {
                    println!(
                        "{e}
  → {}",
                        conv[i].script
                    );
                    if !conv[i].unknown.is_empty() {
                        println!("  모르는 명령: {:?}", conv[i].unknown);
                    }
                    let m = measured
                        .as_ref()
                        .map(|m| format!("  한글 {}×{} 기준선 {}%", m[i].width, m[i].height, m[i].baseline))
                        .unwrap_or_default();
                    println!("  rhwp {}×{} 기준선 {}%{}", est[i].width, est[i].height, est[i].baseline, m);
                }
            }
            Ok(if conv.iter().any(|c| !c.unknown.is_empty()) { 2 } else { 0 })
        }
        Cmd::Compose { input, template, output, base_unit, hancom, pdf } => {
            if same_file(&template, &output) || template == output {
                bail!("틀 문서를 덮어쓸 수 없습니다.");
            }
            let text = std::fs::read_to_string(&input)?;
            let lines: Vec<String> = text.trim_start_matches('\u{feff}').lines().map(|l| l.to_string()).collect();
            let (scripts, unknown) = hwpx_common::compose::scripts(&lines);
            let sizes = if hancom {
                render::hancom_measure_equations(&scripts, base_unit, HANCOM_TIMEOUT)?
            } else {
                scripts.iter().map(|s| hwpx_common::equation::estimate(s, base_unit)).collect()
            };
            let mut pkg = pkg::Hwpx::open(&template)?;
            hwpx_common::compose::append(&mut pkg, &lines, &sizes, base_unit)?;
            pkg.save(&output)?;
            println!(
                "저장: {} (문단 {}개, 수식 {}개, 크기: {})",
                output.display(),
                lines.len(),
                scripts.len(),
                if hancom { "한글로 잼" } else { "rhwp 어림" }
            );
            if !unknown.is_empty() {
                println!("모르는 LaTeX 명령: {unknown:?}");
            }
            if let Some(p) = pdf {
                let n = render::hancom_pages(&output, Some(&p), HANCOM_TIMEOUT)?;
                println!("한글 쪽수 {n}, PDF: {}", p.display());
            }
            Ok(if unknown.is_empty() { 0 } else { 2 })
        }
        Cmd::AnswerKey { exam, key, output, hancom, pdf } => {
            let out = output.unwrap_or_else(|| default_out(&exam, "정답"));
            if same_file(&exam, &out) || exam == out {
                bail!("시험지를 덮어쓸 수 없습니다.");
            }
            let text = std::fs::read_to_string(&key)?;
            let parsed: answer::AnswerKey = serde_json::from_str(text.trim_start_matches('\u{feff}'))
                .map_err(|e| anyhow::anyhow!("정답 JSON을 읽지 못함({}): {e}", key.display()))?;
            let mut pkg = pkg::Hwpx::open(&exam)?;
            let rep = answer::build(&mut pkg, &parsed, hancom || pdf.is_some())?;
            pkg.save(&out)?;
            println!("저장: {} (문항 {}개, 쓰지 않는 그림 {}개 뺌)", out.display(), rep.questions, rep.images_removed);
            if !rep.title_found {
                println!("제목 표를 찾지 못해 제목은 그대로 두었습니다.");
            }
            if hancom || pdf.is_some() {
                let n = render::hancom_pages(&out, pdf.as_deref(), HANCOM_TIMEOUT)?;
                println!("한글 쪽수: {n}");
                if let Some(p) = pdf {
                    println!("PDF: {}", p.display());
                }
            }
            Ok(0)
        }
        Cmd::Paper { file, size, output, hancom, pdf } => {
            let (w, h) = hwpx_common::paper::parse_size(&size)?;
            let out = output.unwrap_or_else(|| default_out(&file, &size.to_lowercase()));
            if same_file(&file, &out) || file == out {
                bail!("원본을 덮어쓸 수 없습니다.");
            }
            let mut pkg = pkg::Hwpx::open(&file)?;
            let rep = hwpx_common::paper::resize(&mut pkg, w, h)?;
            pkg.save(&out)?;
            println!(
                "저장: {} (용지 {:.0}×{:.0}mm → {:.0}×{:.0}mm, 비율 {:.3})",
                out.display(),
                hwpx_common::to_mm(rep.old_w),
                hwpx_common::to_mm(rep.old_h),
                hwpx_common::to_mm(rep.new_w),
                hwpx_common::to_mm(rep.new_h),
                rep.scale
            );
            if hancom || pdf.is_some() {
                let before = render::hancom_pages(&file, None, HANCOM_TIMEOUT)?;
                let after = render::hancom_pages(&out, pdf.as_deref(), HANCOM_TIMEOUT)?;
                println!("한글 쪽수: {before} → {after}");
                if let Some(p) = pdf {
                    println!("PDF: {}", p.display());
                }
                if after != before {
                    println!("[L4] warn  쪽수가 바뀌었습니다. 미리보기를 확인하세요.");
                    return Ok(2);
                }
            }
            Ok(0)
        }
        Cmd::Dump { file } => {
            let pkg = pkg::Hwpx::open(&file)?;
            let sec = pkg.text("Contents/section0.xml")?;
            let exam = model::Exam::read(&sec);
            println!("{:?}", exam.layout);
            for (i, p) in exam.paras.iter().enumerate() {
                let t: String = p.text.chars().take(40).collect();
                println!(
                    "{i:3} q={:?} w={} empty={} cb={} colpr={} h={:?} {}",
                    p.qnum,
                    p.wrapped as u8,
                    p.empty as u8,
                    p.col_break as u8,
                    p.top_colpr as u8,
                    p.height.map(|h| format!("{:.1}mm", model::to_mm(h))),
                    t
                );
            }
            println!("tail_start={}", exam.tail_start);
            for b in &exam.blocks {
                println!(
                    "Q{} paras {}..{} h={:?}",
                    b.qnum,
                    b.first,
                    b.last,
                    exam.block_height(b).map(|h| format!("{:.1}mm", model::to_mm(h)))
                );
            }
            Ok(0)
        }
    }
}
