//! report-tidy: 보고서 HWPX 양식 정리 (규칙: docs/report-format.md).

mod style;
mod tidy;

use anyhow::{Result, bail};
use clap::{Parser, Subcommand};
use hwpx_common::{pkg, render};
use std::path::{Path, PathBuf};
use std::time::Duration;

const HANCOM_TIMEOUT: Duration = Duration::from_secs(180);

#[derive(Parser)]
#[command(name = "report-tidy", version, about = "보고서 HWPX 양식 정리")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// 정리본 만들기: 단계별 모양·내어쓰기, 장 쪽 나눔, 빈 문단 정리, 본문부터 쪽번호, 목차 다시 만들기
    Fix {
        file: PathBuf,
        /// 결과 파일 (기본: 원본이름_정리.hwpx)
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// 단계마다 들여쓰는 폭(mm)
        #[arg(long, default_value_t = 3.5)]
        step_mm: f64,
        /// 한글 없이 정리만 (목차 쪽번호는 비워 둠)
        #[arg(long)]
        no_hancom: bool,
        /// 한글로 미리보기 PDF 저장
        #[arg(long)]
        pdf: Option<PathBuf>,
    },
    /// 문서에서 찾은 제목 단계 보기
    Outline { file: PathBuf },
}

fn default_out(input: &Path) -> PathBuf {
    let stem = input.file_stem().unwrap_or_default().to_string_lossy();
    input.with_file_name(format!("{stem}_정리.hwpx"))
}

fn same_file(a: &Path, b: &Path) -> bool {
    matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(x), Ok(y)) if x == y)
}

fn main() {
    let cli = Cli::parse();
    match run(cli) {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("오류: {e:#}");
            std::process::exit(1);
        }
    }
}

fn run(cli: Cli) -> Result<i32> {
    match cli.cmd {
        Cmd::Fix { file, output, step_mm, no_hancom, pdf } => {
            let out = output.unwrap_or_else(|| default_out(&file));
            if same_file(&file, &out) || file == out {
                bail!("원본을 덮어쓸 수 없습니다.");
            }
            let opt = tidy::Options { step: (step_mm * 7200.0 / 25.4).round() as i64 };
            let original = std::fs::read(&file)?;
            let build = |pages: Option<&[Option<u32>]>| -> Result<(pkg::Hwpx, tidy::Report)> {
                let mut p = pkg::Hwpx::from_bytes(&original)?;
                let r = tidy::tidy(&mut p, &opt, pages)?;
                Ok((p, r))
            };
            let (doc, rep) = build(None)?;
            doc.save(&out)?;
            println!(
                "제목 {}개 정리, 빈 문단 {}개 제거, 목차 {}",
                rep.restyled,
                rep.empty_removed,
                if rep.has_toc { format!("{}줄", rep.headings.len()) } else { "없음".into() }
            );
            if no_hancom {
                if rep.has_toc {
                    println!("목차 쪽번호는 비워 두었습니다(--no-hancom). 한글로 열어 채우세요.");
                }
                println!("저장: {}", out.display());
                return Ok(0);
            }
            // 쪽번호: 한글로 출력해 제목이 놓인 쪽을 읽고, 채운 뒤 다시 확인한다(본문 기준이라 대개 한 번에 맞음).
            // 한글이 실패해도 정리본은 이미 저장돼 있으니 오류로 끝내지 않고 확인이 필요하다고 알린다.
            let not_checked = |e: anyhow::Error| -> Result<i32> {
                eprintln!("경고: 한글로 목차 쪽번호를 확인하지 못했습니다: {e:#}");
                println!("저장: {} (목차 쪽번호 확인 필요)", out.display());
                Ok(2)
            };
            let mut pages = match render::hancom_page_texts(&out, None, HANCOM_TIMEOUT) {
                Ok(t) => tidy::heading_pages(&t, &rep.headings),
                Err(e) => return not_checked(e),
            };
            let mut ok = false;
            for _ in 0..3 {
                let (doc, _) = build(Some(&pages))?;
                doc.save(&out)?;
                let check = match render::hancom_page_texts(&out, pdf.as_deref(), HANCOM_TIMEOUT) {
                    Ok(t) => tidy::heading_pages(&t, &rep.headings),
                    Err(e) => return not_checked(e),
                };
                if check == pages {
                    ok = true;
                    break;
                }
                pages = check;
            }
            let missing: Vec<&str> =
                rep.headings.iter().zip(&pages).filter(|(_, p)| p.is_none()).map(|((_, t), _)| t.as_str()).collect();
            if !missing.is_empty() {
                println!("쪽을 찾지 못한 제목: {missing:?}");
            }
            if !ok {
                println!("경고: 목차 쪽번호가 세 번 고쳐도 맞지 않았습니다. 한글에서 확인하세요.");
            }
            println!("저장: {} (목차 쪽번호 {})", out.display(), if ok { "확인됨" } else { "확인 필요" });
            if let Some(p) = pdf {
                println!("PDF: {}", p.display());
            }
            Ok(if ok && missing.is_empty() { 0 } else { 2 })
        }
        Cmd::Outline { file } => {
            let mut p = pkg::Hwpx::open(&file)?;
            let rep = tidy::tidy(&mut p, &tidy::Options::default(), None)?;
            for (lv, t) in &rep.outline {
                println!("{}{}", "  ".repeat(*lv as usize - 1), t);
            }
            Ok(0)
        }
    }
}
