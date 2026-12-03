# 도구의 릴리스 실행 파일·README·라이선스 고지를 npm/<도구>/ 에 모은다.
# 사용: scripts/pack-npm.ps1 exam-tidy   → 그다음 npm/exam-tidy 에서 `npm pack` 또는 `npm publish`
param([Parameter(Mandatory = $true)][string]$Tool)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
$crate = Join-Path $root "crates\$Tool"
$npm = Join-Path $root "npm\$Tool"
if (-not (Test-Path $crate)) { throw "crates\$Tool 이 없습니다." }
if (-not (Test-Path (Join-Path $npm 'package.json'))) { throw "npm\$Tool\package.json 이 없습니다." }

Push-Location $root
try {
    cargo build --release -p $Tool
    if ($LASTEXITCODE -ne 0) { throw 'cargo build 실패' }
} finally { Pop-Location }

$vendor = Join-Path $npm 'vendor\win32-x64'
New-Item -ItemType Directory -Force $vendor | Out-Null
Copy-Item (Join-Path $target "release\$Tool.exe") $vendor -Force
Copy-Item (Join-Path $root 'LICENSE') $npm -Force
Copy-Item (Join-Path $crate 'README.md') $npm -Force
# robocopy는 긴 경로(260자 초과)에서도 동작한다. 종료 코드 8 미만이 성공.
robocopy (Join-Path $root 'licenses') (Join-Path $npm 'licenses') /MIR /NFL /NDL /NJH /NJS /NP | Out-Null
if ($LASTEXITCODE -ge 8) { throw "licenses 복사 실패 (robocopy $LASTEXITCODE)" }
$global:LASTEXITCODE = 0

# 작업공간 버전과 package.json 버전이 같은지 확인
$cargoVer = (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$pkgVer = (Get-Content (Join-Path $npm 'package.json') -Raw | ConvertFrom-Json).version
if ($cargoVer -ne $pkgVer) { throw "버전 불일치: Cargo.toml $cargoVer / package.json $pkgVer" }
Write-Output "npm\$Tool 준비 완료 (v$pkgVer)"
