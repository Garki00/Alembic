#Requires -Version 5.1
param([switch]$Clean)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
$manifest = Join-Path $root "rust\backend\Cargo.toml"
if ($Clean) {
    & cargo clean --manifest-path $manifest --release -p alembic-backend
    if ($LASTEXITCODE) { throw "清理 Rust 后端失败" }
}
& cargo build --manifest-path $manifest --release --locked --offline
if ($LASTEXITCODE) { throw "Rust 编译失败，请先执行 cargo fetch --manifest-path rust/backend/Cargo.toml --locked" }
& ".\.venv\Scripts\python.exe" scripts/provision_runtimes.py --offline --verify
if ($LASTEXITCODE) { throw "请先运行 scripts/provision_runtimes.py 准备内置运行时" }
$dest = Join-Path $root "dist\alembic-rust"
New-Item -ItemType Directory -Path $dest -Force | Out-Null
& node packaging/tools/rust-notices.mjs $dest
if ($LASTEXITCODE) { throw "生成 Rust 依赖清单失败" }
Write-Host "Rust 后端已生成 $dest，运行时由 Electron 打包时复制。"
