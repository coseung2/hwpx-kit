//! 렌더 검증: rhwp(내장 조판 엔진)와 한글 2022 자동화(설치된 경우).

use anyhow::{Context, Result, bail};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

/// rhwp로 쪽수를 세고, 원하면 쪽마다 SVG를 쓴다.
pub fn rhwp_pages(bytes: &[u8], svg_dir: Option<&Path>) -> Result<u32> {
    let core = std::panic::catch_unwind(|| rhwp::DocumentCore::from_bytes(bytes))
        .map_err(|_| anyhow::anyhow!("rhwp가 문서를 여는 중 멈췄습니다"))?
        .map_err(|e| anyhow::anyhow!("rhwp가 문서를 열지 못함: {e:?}"))?;
    let n = core.page_count();
    if let Some(dir) = svg_dir {
        std::fs::create_dir_all(dir)?;
        for i in 0..n {
            let svg = core.render_page_svg_native(i).map_err(|e| anyhow::anyhow!("{e:?}"))?;
            std::fs::write(dir.join(format!("page{:02}.svg", i + 1)), svg)?;
        }
    }
    Ok(n)
}

const PS: &str = r#"
param([string]$In, [string]$Pdf, [string]$PngDir, [switch]$Texts)
$ErrorActionPreference = 'Stop'
$hwp = New-Object -ComObject HWPFrame.HwpObject
try {
  $secOk = $false
  try { $secOk = [bool]$hwp.RegisterModule('FilePathCheckDLL', 'FilePathCheckerModule') } catch {}
  # 콘솔 코드 페이지와 상관없게 ASCII 표지만 내보내고, 한국어 문구는 Rust가 붙인다
  if (-not $secOk) { [Console]::Error.WriteLine('WARN: SECMOD_REGISTER_FAILED') }
  try { $hwp.XHwpWindows.Item(0).Visible = $false } catch {}
  if (-not $hwp.Open($In, 'HWPX', 'forceopen:true;suspendpassword:true')) { throw "open failed" }
  $pages = $hwp.PageCount
  if ($Pdf) { [void]$hwp.SaveAs($Pdf, 'PDF', '') }
  if ($PngDir) {
    New-Item -ItemType Directory -Force $PngDir | Out-Null
    for ($i = 0; $i -lt $pages; $i++) {
      $f = Join-Path $PngDir ('page{0:D2}.png' -f ($i + 1))
      [void]$hwp.CreatePageImage($f, $i, 110, 24, 'png')
    }
  }
  if ($Texts) {
    # 쪽마다 글자(머리말·꼬리말 제외)를 16진수 UTF-8로 내보낸다
    for ($i = 0; $i -lt $pages; $i++) {
      $t = [string]$hwp.GetPageText($i, 0)
      $hex = [BitConverter]::ToString([Text.Encoding]::UTF8.GetBytes($t)).Replace('-', '')
      Write-Output "TEXT=$i=$hex"
    }
  }
  Write-Output "PAGES=$pages"
} finally {
  try { [void]$hwp.Clear(1) } catch {}
  try { [void]$hwp.Quit() } catch {}
}
"#;

pub fn hancom_available() -> bool {
    Command::new("reg")
        .args(["query", r"HKCR\HWPFrame.HwpObject\CLSID"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

// ---------- 한글 자동화 보안 승인 모듈 ----------
//
// 한글은 자동화로 파일을 열 때 등록된 보안 모듈이 없으면 매번 보안 알림 창을 띄운다.
// 저장소의 crates/hancom-security로 만든 DLL(x86·x64)을 실행 파일에 넣어 두고,
// 처음 한글을 쓸 때 %LOCALAPPDATA%\hwpx-kit에 풀어 HKCU에 등록한다. 관리자 권한은 필요 없다.

const MODULES_KEY: &str = r"HKCU\Software\HNC\HwpAutomation\Modules";
/// `RegisterModule("FilePathCheckDLL", MODULE_NAME)`에 쓰는 레지스트리 값 이름
const MODULE_NAME: &str = "FilePathCheckerModule";
const DLL_X86: &[u8] = include_bytes!("../../../assets/hancom-security/hancom-security-x86.dll");
const DLL_X64: &[u8] = include_bytes!("../../../assets/hancom-security/hancom-security-x64.dll");

/// `reg query`로 REG_SZ 값 하나를 읽는다. `value`가 None이면 기본값.
fn reg_sz(key: &str, value: Option<&str>) -> Option<String> {
    let mut cmd = Command::new("reg");
    cmd.args(["query", key]);
    match value {
        Some(v) => cmd.args(["/v", v]),
        None => cmd.arg("/ve"),
    };
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.lines().find_map(|l| l.split_once("REG_SZ").map(|(_, v)| v.trim().to_string()))
}

/// 자동화로 실행되는 Hwp.exe가 64비트인지. 알 수 없으면 32비트로 본다(한글 2022·2024 기본).
fn hwp_is_64bit() -> bool {
    let exe = reg_sz(r"HKCR\HWPFrame.HwpObject\CLSID", None)
        .and_then(|clsid| reg_sz(&format!(r"HKCR\CLSID\{clsid}\LocalServer32"), None))
        .map(|cmd| {
            let cmd = cmd.trim();
            if let Some(rest) = cmd.strip_prefix('"') {
                rest.split('"').next().unwrap_or("").to_string()
            } else {
                let lower = cmd.to_lowercase();
                lower.find(".exe").map(|i| cmd[..i + 4].to_string()).unwrap_or_else(|| cmd.to_string())
            }
        });
    let Some(head) = exe.and_then(|p| std::fs::read(p).ok()) else { return false };
    let Some(pe) = head.get(0x3c..0x40).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize) else {
        return false;
    };
    head.get(pe + 4..pe + 6).map(|m| u16::from_le_bytes([m[0], m[1]]) == 0x8664).unwrap_or(false)
}

/// 한글 자동화 보안 모듈이 등록돼 있게 한다. 반환: 이번에 새로 풀었거나 등록했으면 그 경로.
///
/// 다른 프로그램이 등록한 모듈(우리 폴더 밖, 파일 있음)이 이미 있으면 그대로 둔다.
/// 이 환경 변수가 있으면 보안 모듈을 등록하지 않는다(값은 상관없음).
pub const NO_SECURITY_MODULE_ENV: &str = "HWPX_KIT_NO_SECURITY_MODULE";

pub fn ensure_security_module() -> Result<Option<std::path::PathBuf>> {
    let home = std::env::var_os("LOCALAPPDATA")
        .map(|d| Path::new(&d).join("hwpx-kit"))
        .context("LOCALAPPDATA 환경 변수가 없습니다")?;
    let registered = reg_sz(MODULES_KEY, Some(MODULE_NAME)).map(std::path::PathBuf::from);
    if let Some(r) = &registered
        && r.is_file()
        && !r.starts_with(&home)
    {
        return Ok(None);
    }
    let (name, bytes) =
        if hwp_is_64bit() { ("hancom-security-x64.dll", DLL_X64) } else { ("hancom-security-x86.dll", DLL_X86) };
    let dll = home.join(name);
    let mut changed = false;
    if std::fs::read(&dll).ok().as_deref() != Some(bytes) {
        std::fs::create_dir_all(&home)?;
        std::fs::write(&dll, bytes).with_context(|| format!("{} 쓰기 실패", dll.display()))?;
        changed = true;
    }
    if registered.as_deref() != Some(dll.as_path()) {
        let st = Command::new("reg")
            .args(["add", MODULES_KEY, "/v", MODULE_NAME, "/t", "REG_SZ", "/d"])
            .arg(&dll)
            .arg("/f")
            .output()?;
        if !st.status.success() {
            bail!("보안 모듈 레지스트리 등록 실패: {}", String::from_utf8_lossy(&st.stderr).trim());
        }
        changed = true;
    }
    Ok(changed.then_some(dll))
}

/// 한글로 열어 쪽수를 세고, 원하면 PDF로 저장한다.
pub fn hancom_pages(input: &Path, pdf: Option<&Path>, timeout: Duration) -> Result<u32> {
    hancom_run(input, pdf, None, timeout)
}

/// 한글로 열어 쪽수를 세고, 원하면 PDF와 쪽별 PNG를 저장한다.
pub fn hancom_run(input: &Path, pdf: Option<&Path>, png_dir: Option<&Path>, timeout: Duration) -> Result<u32> {
    Ok(run_hancom(input, pdf, png_dir, false, timeout)?.0)
}

/// 한글로 열어 쪽마다 본문 글자(머리말·꼬리말 제외)를 읽는다. 원하면 PDF도 저장한다.
pub fn hancom_page_texts(input: &Path, pdf: Option<&Path>, timeout: Duration) -> Result<Vec<String>> {
    Ok(run_hancom(input, pdf, None, true, timeout)?.1)
}

fn run_hancom(
    input: &Path,
    pdf: Option<&Path>,
    png_dir: Option<&Path>,
    texts: bool,
    timeout: Duration,
) -> Result<(u32, Vec<String>)> {
    if !hancom_available() {
        bail!("이 PC에 한글(HWPFrame.HwpObject) 자동화가 없습니다.");
    }
    // HWPX_KIT_NO_SECURITY_MODULE가 있으면 등록하지 않는다(한글 보안 알림이 뜰 수 있음)
    if std::env::var_os(NO_SECURITY_MODULE_ENV).is_none() {
        match ensure_security_module() {
            Ok(Some(p)) => eprintln!("한글 보안 모듈을 등록했습니다: {}", p.display()),
            Ok(None) => {}
            Err(e) => eprintln!("경고: {e:#} (한글 보안 알림이 뜰 수 있습니다)"),
        }
    }
    let script = std::env::temp_dir().join("exam-tidy-hancom.ps1");
    // PowerShell 5는 BOM 있는 UTF-8이어야 한글 경로를 읽는다
    let mut data = vec![0xEF, 0xBB, 0xBF];
    data.extend_from_slice(PS.as_bytes());
    std::fs::write(&script, data)?;
    let abs = std::fs::canonicalize(input).with_context(|| format!("{} 없음", input.display()))?;
    let abs = abs.to_string_lossy().trim_start_matches(r"\\?\").to_string();
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]).arg(&script).arg("-In").arg(&abs);
    if let Some(p) = pdf {
        let full = if p.is_absolute() { p.to_path_buf() } else { std::env::current_dir()?.join(p) };
        cmd.arg("-Pdf").arg(full);
    }
    if let Some(d) = png_dir {
        let full = if d.is_absolute() { d.to_path_buf() } else { std::env::current_dir()?.join(d) };
        cmd.arg("-PngDir").arg(full);
    }
    if texts {
        cmd.arg("-Texts");
    }
    let mut child = cmd.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn()?;
    // 출력이 파이프 버퍼보다 커도 막히지 않게 따로 읽는다
    let read_all = |mut r: Box<dyn std::io::Read + Send>| {
        std::thread::spawn(move || {
            let mut b = Vec::new();
            let _ = r.read_to_end(&mut b);
            String::from_utf8_lossy(&b).into_owned()
        })
    };
    let out_t = read_all(Box::new(child.stdout.take().context("stdout")?));
    let err_t = read_all(Box::new(child.stderr.take().context("stderr")?));
    let start = Instant::now();
    let timed_out = loop {
        if child.try_wait()?.is_some() {
            break false;
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            break true;
        }
        std::thread::sleep(Duration::from_millis(300));
    };
    let stdout = out_t.join().unwrap_or_default();
    let stderr = err_t.join().unwrap_or_default();
    for w in stderr.lines().filter_map(|l| l.trim().strip_prefix("WARN: ")) {
        match w {
            "SECMOD_REGISTER_FAILED" => eprintln!("경고: 보안 모듈 등록 실패 - 한글 보안 알림이 뜰 수 있습니다"),
            other => eprintln!("경고: {other}"),
        }
    }
    if timed_out {
        bail!("한글 자동화가 {}초 안에 끝나지 않았습니다(보안 확인 창이 떠 있을 수 있음).", timeout.as_secs());
    }
    let pages = stdout
        .lines()
        .find_map(|l| l.trim().strip_prefix("PAGES=").and_then(|v| v.parse().ok()))
        .with_context(|| format!("한글 자동화 실패: {}", stderr.trim()))?;
    let mut page_texts = vec![String::new(); pages as usize];
    for l in stdout.lines() {
        if let Some(rest) = l.trim().strip_prefix("TEXT=")
            && let Some((i, hex)) = rest.split_once('=')
            && let Ok(i) = i.parse::<usize>()
            && i < page_texts.len()
        {
            page_texts[i] = String::from_utf8_lossy(&from_hex(hex)).into_owned();
        }
    }
    Ok((pages, page_texts))
}

fn from_hex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).filter_map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()).collect()
}
