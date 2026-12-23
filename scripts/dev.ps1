[CmdletBinding()]
param(
    [ValidateRange(1,65535)][int]$BackendPort = 8000,
    [ValidateRange(1,65535)][int]$FrontendPort = 5173,
    [switch]$NoBrowser,
    [switch]$SkipInstall,
    [switch]$SkipBuild,
    [switch]$Check
)
$ErrorActionPreference = 'Stop'
$frontend = Join-Path (Split-Path -Parent $PSScriptRoot) 'frontend'
if (!$SkipInstall -and !(Test-Path -LiteralPath (Join-Path $frontend 'node_modules\vite\bin\vite.js'))) {
    $options = @('ci', '--ignore-scripts', '--prefix', $frontend)
    if ($env:ALEMBIC_NPM_REGISTRY) { $options += @('--registry', $env:ALEMBIC_NPM_REGISTRY) }
    & npm.cmd @options
    if ($LASTEXITCODE) { throw '前端依赖安装失败。' }
}
& (Join-Path $PSScriptRoot 'dev-rust.ps1') -BackendPort $BackendPort -FrontendPort $FrontendPort -NoBrowser:$NoBrowser -SkipBuild:$SkipBuild -Check:$Check
