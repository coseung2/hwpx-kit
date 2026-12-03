# 릴리스 실행 파일과 라이선스 고지를 npm/ 에 모은다. 그다음 npm/ 에서 `npm pack` 또는 `npm publish`.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }

Push-Location $root
try {
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw 'cargo build 실패' }
} finally { Pop-Location }

$npm = Join-Path $root 'npm'
$vendor = Join-Path $npm 'vendor\win32-x64'
New-Item -ItemType Directory -Force $vendor | Out-Null
Copy-Item (Join-Path $target 'release\exam-tidy.exe') $vendor -Force
Copy-Item (Join-Path $root 'LICENSE') $npm -Force
Copy-Item (Join-Path $root 'README.md') $npm -Force
if (Test-Path (Join-Path $npm 'licenses')) { Remove-Item -Recurse -Force (Join-Path $npm 'licenses') }
Copy-Item -Recurse (Join-Path $root 'licenses') (Join-Path $npm 'licenses')

# Cargo.toml 과 package.json 버전이 같은지 확인
$cargoVer = (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$pkgVer = (Get-Content (Join-Path $npm 'package.json') -Raw | ConvertFrom-Json).version
if ($cargoVer -ne $pkgVer) { throw "버전 불일치: Cargo.toml $cargoVer / package.json $pkgVer" }
Write-Output "npm/ 준비 완료 (v$pkgVer)"
