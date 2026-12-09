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
  # 한글이 뜨면서 창을 띄우므로 무엇보다 먼저 숨긴다(포커스는 Rust 쪽 FocusGuard가 돌려준다)
  try { $hwp.XHwpWindows.Item(0).Visible = $false } catch {}
  $secOk = $false
  try { $secOk = [bool]$hwp.RegisterModule('FilePathCheckDLL', 'FilePathCheckerModule') } catch {}
  # 콘솔 코드 페이지와 상관없게 ASCII 표지만 내보내고, 한국어 문구는 Rust가 붙인다
  if (-not $secOk) { [Console]::Error.WriteLine('WARN: SECMOD_REGISTER_FAILED') }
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

/// 콘솔 창 없이 실행할 명령. GUI 프로그램(에디터·데스크톱 앱)에서 불러도 PowerShell 창이 번쩍이며
/// 포커스를 가져가지 않게 한다. 출력은 모두 파이프로 받으므로 콘솔이 필요 없다.
fn quiet_command(program: &str) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    }
    cmd
}

/// 한글 자동화 중에 사용자 창의 포커스를 지킨다.
///
/// 자동화로 실행되는 Hwp.exe는 뜨면서 자기 창을 활성화해 포커스를 가져간다. 스크립트가 곧바로
/// 창을 숨기지만, 그러면 포커스가 어느 창에도 없는 채로 남아 한글이 끝날 때까지 입력이 사라진다.
/// 시작 전 앞에 있던 창을 기억해 두고, 포커스가 빈 동안에만 그 창으로 돌려준다. 사용자가 다른 창을
/// 고르면 포커스가 비지 않으므로 그 선택을 뒤집지 않는다.
struct FocusGuard {
    #[cfg(windows)]
    prev: windows_sys::Win32::Foundation::HWND,
}

impl FocusGuard {
    fn new() -> Self {
        #[cfg(windows)]
        {
            // SAFETY: 인자 없는 조회
            let prev = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
            Self { prev }
        }
        #[cfg(not(windows))]
        Self {}
    }

    /// 포커스가 비어 있으면 원래 창으로 돌려준다.
    fn tick(&self) {
        #[cfg(windows)]
        {
            use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsWindow, SetForegroundWindow};
            if self.prev.is_null() {
                return;
            }
            // SAFETY: 창 핸들은 값으로만 넘기고, 사라진 창이면 IsWindow가 걸러 낸다.
            unsafe {
                if GetForegroundWindow().is_null() && IsWindow(self.prev) != 0 {
                    SetForegroundWindow(self.prev);
                }
            }
        }
    }
}

/// 자식 프로세스가 끝나기를 기다리며 포커스를 지킨다. 반환: 시간 안에 끝났으면 true(시간이 지나면 죽인다).
fn wait_guarding_focus(child: &mut std::process::Child, timeout: Duration) -> Result<bool> {
    let guard = FocusGuard::new();
    let start = Instant::now();
    loop {
        guard.tick();
        if child.try_wait()?.is_some() {
            guard.tick();
            return Ok(true);
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub fn hancom_available() -> bool {
    quiet_command("reg")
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

/// 레지스트리 REG_SZ 값 하나를 읽는다. `value`가 None이면 기본값.
///
/// 값이나 키가 없으면 `Ok(None)`, 있는데 읽지 못하면 오류. Windows API로 직접 읽어
/// 콘솔 코드 페이지(한국어 Windows는 CP949)와 상관없이 한글 경로를 그대로 받는다.
#[cfg(windows)]
fn reg_sz(key: &str, value: Option<&str>) -> Result<Option<String>> {
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RegGetValueW,
    };
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (root, sub) = key.split_once('\\').unwrap_or((key, ""));
    let hkey = match root {
        "HKCU" => HKEY_CURRENT_USER,
        "HKCR" => HKEY_CLASSES_ROOT,
        _ => bail!("지원하지 않는 레지스트리 루트: {root}"),
    };
    let sub = wide(sub);
    let name = value.map(wide);
    let name_ptr = name.as_ref().map_or(std::ptr::null(), |n| n.as_ptr());
    let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ;
    let mut size = 0u32;
    // SAFETY: 모든 문자열은 NUL로 끝나고, 첫 호출은 크기만 묻는다(버퍼 null).
    let rc = unsafe {
        RegGetValueW(hkey, sub.as_ptr(), name_ptr, flags, std::ptr::null_mut(), std::ptr::null_mut(), &mut size)
    };
    if rc == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if rc != ERROR_SUCCESS {
        bail!("레지스트리 {key} 읽기 실패(오류 {rc})");
    }
    let mut buf = vec![0u16; (size as usize).div_ceil(2) + 1];
    let mut bytes = (buf.len() * 2) as u32;
    // SAFETY: buf는 bytes 바이트만큼 쓸 수 있다.
    let rc = unsafe {
        RegGetValueW(hkey, sub.as_ptr(), name_ptr, flags, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut bytes)
    };
    if rc == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if rc != ERROR_SUCCESS {
        bail!("레지스트리 {key} 읽기 실패(오류 {rc})");
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Ok(Some(String::from_utf16_lossy(&buf[..len])))
}

#[cfg(not(windows))]
fn reg_sz(_key: &str, _value: Option<&str>) -> Result<Option<String>> {
    Ok(None)
}

/// 자동화로 실행되는 Hwp.exe가 64비트인지. 알 수 없으면 32비트로 본다(한글 2022·2024 기본).
fn hwp_is_64bit() -> bool {
    let exe = reg_sz(r"HKCR\HWPFrame.HwpObject\CLSID", None)
        .ok()
        .flatten()
        .and_then(|clsid| reg_sz(&format!(r"HKCR\CLSID\{clsid}\LocalServer32"), None).ok().flatten())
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

/// 이 환경 변수가 있으면 보안 모듈을 등록하지 않는다(값은 상관없음).
pub const NO_SECURITY_MODULE_ENV: &str = "HWPX_KIT_NO_SECURITY_MODULE";

/// 한글 자동화 보안 모듈이 등록돼 있게 한다. 반환: 이번에 새로 풀었거나 등록했으면 그 경로.
///
/// 다른 프로그램이 등록한 모듈(우리 폴더 밖, 파일 있음)이 이미 있으면 그대로 둔다.
/// 등록된 값을 읽지 못하면 덮어쓰지 않고 오류로 돌려준다.
pub fn ensure_security_module() -> Result<Option<std::path::PathBuf>> {
    let home = std::env::var_os("LOCALAPPDATA")
        .map(|d| Path::new(&d).join("hwpx-kit"))
        .context("LOCALAPPDATA 환경 변수가 없습니다")?;
    let registered = reg_sz(MODULES_KEY, Some(MODULE_NAME))
        .context("등록된 보안 모듈을 확인하지 못해 등록을 건너뜁니다")?
        .map(std::path::PathBuf::from);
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
        install_atomically(&dll, bytes)?;
        changed = true;
    }
    if registered.as_deref() != Some(dll.as_path()) {
        let st = quiet_command("reg")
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

/// 임시 파일에 다 쓴 뒤 이름을 바꿔 넣는다. 여러 실행이 겹쳐도 한글이 반쯤 쓴 DLL을 읽지 않는다.
/// 바꿔 넣지 못했어도(한글이 쓰고 있는 등) 이미 같은 내용이면 성공으로 본다.
fn install_atomically(dll: &Path, bytes: &[u8]) -> Result<()> {
    // 프로세스 ID와 호출 번호로 이름을 지어, 같은 프로세스에서 겹쳐 불러도 임시 파일이 겹치지 않게 한다
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = dll.with_extension(format!("{}-{seq}.tmp", std::process::id()));
    std::fs::write(&tmp, bytes).with_context(|| format!("{} 쓰기 실패", tmp.display()))?;
    let renamed = std::fs::rename(&tmp, dll);
    let _ = std::fs::remove_file(&tmp);
    match renamed {
        Ok(()) => Ok(()),
        Err(_) if std::fs::read(dll).ok().as_deref() == Some(bytes) => Ok(()),
        Err(e) => Err(e).with_context(|| format!("{} 쓰기 실패", dll.display())),
    }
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
    let mut cmd = quiet_command("powershell");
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
    let timed_out = !wait_guarding_focus(&mut child, timeout)?;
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

const PS_MEASURE: &str = r#"
param([string]$List, [string]$Out, [int]$BaseUnit)
$ErrorActionPreference = 'Stop'
$scripts = Get-Content -LiteralPath $List -Encoding UTF8
$hwp = New-Object -ComObject HWPFrame.HwpObject
try {
  try { $hwp.XHwpWindows.Item(0).Visible = $false } catch {}
  try { [void]$hwp.RegisterModule('FilePathCheckDLL', 'FilePathCheckerModule') } catch {}
  foreach ($s in $scripts) {
    $a = $hwp.CreateAction('EquationCreate'); $p = $a.CreateSet(); $a.GetDefault($p)
    $p.SetItem('String', $s); $p.SetItem('BaseUnit', $BaseUnit)
    [void]$a.Execute($p)
    [void]$hwp.Run('BreakPara')
  }
  [void]$hwp.SaveAs($Out, 'HWPX', '')
  Write-Output 'MEASURED'
} finally {
  try { [void]$hwp.Clear(1) } catch {}
  try { [void]$hwp.Quit() } catch {}
}
"#;

/// 한글에 수식을 만들게 해서 한글이 정한 크기·기준선을 잰다. 순서는 입력 순서와 같다.
pub fn hancom_measure_equations(
    scripts: &[String],
    base_unit: u32,
    timeout: Duration,
) -> Result<Vec<crate::equation::EqSize>> {
    if !hancom_available() {
        bail!("이 PC에 한글(HWPFrame.HwpObject) 자동화가 없습니다.");
    }
    if scripts.iter().any(|s| s.contains('\n')) {
        bail!("수식 스크립트에 줄바꿈이 있으면 잴 수 없습니다.");
    }
    let dir = std::env::temp_dir().join(format!("exam-tidy-eq-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let ps = dir.join("measure.ps1");
    let list = dir.join("scripts.txt");
    let out = dir.join("measured.hwpx");
    let mut data = vec![0xEF, 0xBB, 0xBF];
    data.extend_from_slice(PS_MEASURE.as_bytes());
    std::fs::write(&ps, data)?;
    let mut l = vec![0xEF, 0xBB, 0xBF];
    l.extend_from_slice(scripts.join("\n").as_bytes());
    std::fs::write(&list, l)?;
    let mut child = quiet_command("powershell")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&ps)
        .arg("-List")
        .arg(&list)
        .arg("-Out")
        .arg(&out)
        .arg("-BaseUnit")
        .arg(base_unit.to_string())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()?;
    if !wait_guarding_focus(&mut child, timeout)? {
        bail!("한글 수식 재기가 {}초 안에 끝나지 않았습니다.", timeout.as_secs());
    }
    let o = child.wait_with_output()?;
    if !String::from_utf8_lossy(&o.stdout).contains("MEASURED") {
        bail!("한글 수식 재기 실패: {}", String::from_utf8_lossy(&o.stderr).trim());
    }
    let pkg = crate::pkg::Hwpx::open(&out)?;
    let sec = pkg.text("Contents/section0.xml")?;
    let sizes: Vec<_> = crate::equation::spans(&sec)
        .into_iter()
        .map(|(s, e)| {
            let i = crate::equation::read(&sec[s..e]);
            crate::equation::EqSize { width: i.width, height: i.height, baseline: i.baseline }
        })
        .collect();
    let _ = std::fs::remove_dir_all(&dir);
    if sizes.len() != scripts.len() {
        bail!("한글이 만든 수식 수({})가 요청({})과 다릅니다.", sizes.len(), scripts.len());
    }
    Ok(sizes)
}
