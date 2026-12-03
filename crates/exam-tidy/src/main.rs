//! exam-tidy: 시험지 HWPX 조판 점검·정리 도구 (exam-paper-layout-rules v1 기준).

mod check;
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
#[command(name = "exam-tidy", version, about = "시험지 HWPX 조판 점검·정리")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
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
        Cmd::Fix { file, output, gap_top_mm, gap_bottom_mm, pic_width_mm, keep_breaks, hancom, pdf, json } => {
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
            let opt = fix::FixOptions { gap_top_mm, gap_bottom_mm, pic_width_mm, keep_breaks };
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
