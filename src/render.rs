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
param([string]$In, [string]$Pdf, [string]$PngDir)
$ErrorActionPreference = 'Stop'
$hwp = New-Object -ComObject HWPFrame.HwpObject
try {
  try { [void]$hwp.RegisterModule('FilePathCheckDLL', 'FilePathCheckerModule') } catch {}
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

/// 한글로 열어 쪽수를 세고, 원하면 PDF로 저장한다.
pub fn hancom_pages(input: &Path, pdf: Option<&Path>, timeout: Duration) -> Result<u32> {
    hancom_run(input, pdf, None, timeout)
}

/// 한글로 열어 쪽수를 세고, 원하면 PDF와 쪽별 PNG를 저장한다.
pub fn hancom_run(input: &Path, pdf: Option<&Path>, png_dir: Option<&Path>, timeout: Duration) -> Result<u32> {
    if !hancom_available() {
        bail!("이 PC에 한글(HWPFrame.HwpObject) 자동화가 없습니다.");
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
    let mut child = cmd.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn()?;
    let start = Instant::now();
    loop {
        if let Some(_status) = child.try_wait()? {
            break;
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            bail!("한글 자동화가 {}초 안에 끝나지 않았습니다(보안 확인 창이 떠 있을 수 있음).", timeout.as_secs());
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    let out = child.wait_with_output()?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let pages = stdout
        .lines()
        .find_map(|l| l.trim().strip_prefix("PAGES=").and_then(|v| v.parse().ok()))
        .with_context(|| format!("한글 자동화 실패: {}", String::from_utf8_lossy(&out.stderr).trim()))?;
    Ok(pages)
}
