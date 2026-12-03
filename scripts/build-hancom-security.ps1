# 한글 자동화 보안 승인 모듈(crates/hancom-security)을 x86·x64로 빌드해 assets/hancom-security/에 넣는다.
# hwpx-common이 이 DLL들을 실행 파일에 넣으므로, 모듈 소스를 바꿨으면 이 스크립트를 돌리고 결과 DLL을 함께 커밋한다.
# 필요: rustup target add i686-pc-windows-msvc
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
$out = Join-Path $root 'assets\hancom-security'
New-Item -ItemType Directory -Force $out | Out-Null

foreach ($t in @(@{ triple = 'i686-pc-windows-msvc'; arch = 'x86' }, @{ triple = 'x86_64-pc-windows-msvc'; arch = 'x64' })) {
    cargo build --release -p hancom-security --target $t.triple
    if ($LASTEXITCODE -ne 0) { throw "빌드 실패: $($t.triple)" }
    Copy-Item (Join-Path $target "$($t.triple)\release\hancom_security.dll") (Join-Path $out "hancom-security-$($t.arch).dll") -Force
}
Get-ChildItem $out | Select-Object Name, Length
