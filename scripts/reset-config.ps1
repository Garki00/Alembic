# scripts/reset-config.ps1
# 清除当前 Rust 版 Alembic 的配置数据，方便重新查看初始化向导。
#
# 默认只删除配置目录（data/），保留会话历史（memory/）；
# 需要连会话一起清空时加 -IncludeSessions。
#
# 用法（仓库根目录）：
#   .\scripts\reset-config.ps1 -DryRun                 # 只列出将删除的目录
#   .\scripts\reset-config.ps1 -Backup                 # 删除前备份到 %TEMP%
#   .\scripts\reset-config.ps1 -Force                  # 不询问，直接删除
#   .\scripts\reset-config.ps1 -IncludeSessions -Force # 连会话历史一起清空
#
# 代码、.env、工作区里的文件都不会被改动。

param(
    [switch]$Force,
    [switch]$DryRun,
    [switch]$IncludeSessions,
    [switch]$KeepRepoSeed,
    [switch]$Backup
)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent $PSScriptRoot

function Get-EnvValue([string]$Name) {
    $value = [Environment]::GetEnvironmentVariable($Name)
    if ([string]::IsNullOrWhiteSpace($value)) { return "" }
    return $value.Trim()
}

function Get-RoamingRoot {
    if (-not [string]::IsNullOrWhiteSpace($env:APPDATA)) { return $env:APPDATA }
    if (-not [string]::IsNullOrWhiteSpace($env:USERPROFILE)) {
        return Join-Path $env:USERPROFILE "AppData\Roaming"
    }
    return [IO.Path]::GetTempPath()
}

function Get-AppHome([string]$EnvName, [string]$DefaultLeaf) {
    $custom = Get-EnvValue $EnvName
    if ($custom) {
        if (-not [IO.Path]::IsPathRooted($custom)) { $custom = Join-Path $repoRoot $custom }
        return [IO.Path]::GetFullPath($custom)
    }
    return [IO.Path]::GetFullPath((Join-Path (Get-RoamingRoot) $DefaultLeaf))
}

$alembicHome = Get-AppHome "ALEMBIC_HOME" "Alembic-Rust"
# Rust 开发数据与旧版数据隔离，防止误删旧版历史和仓库种子。
$homePath = $alembicHome.TrimEnd('\','/')
if ($homePath -in @($repoRoot, (Join-Path (Get-RoamingRoot) 'Alembic'), (Join-Path (Get-RoamingRoot) 'SmartAgent'))) {
    throw '拒绝重置仓库或旧版数据目录。'
}
$script:targets = @()

function Add-Target([string]$Path) {
    if ([string]::IsNullOrWhiteSpace($Path)) { return }
    $full = [IO.Path]::GetFullPath($Path)
    $leaf = Split-Path -Leaf $full
    if ($leaf -notin @("data", "memory", "logs")) { return }
    $parent = Split-Path -Parent $full
    if ([string]::IsNullOrWhiteSpace($parent)) { return }
    if ($parent -match '^[A-Za-z]:\\?$') { return }  # 拒绝 C:\data 这类危险目标
    if ($script:targets -notcontains $full) { $script:targets += $full }
}

# 只处理当前 Rust 数据目录，保留归档后端的数据与仓库种子。
Add-Target (Join-Path $alembicHome "data")
if ($IncludeSessions) { Add-Target (Join-Path $alembicHome "memory") }
$existing = @($script:targets | Where-Object { Test-Path -LiteralPath $_ -PathType Container })

foreach ($target in $existing) {
    for ($dir = Get-Item -LiteralPath $target -Force; $null -ne $dir; $dir = $dir.Parent) {
        if ($dir.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "拒绝通过重解析点重置配置 $dir" }
    }
}

function Get-DirInfo([string]$Path) {
    $files = @(Get-ChildItem -LiteralPath $Path -Recurse -File -Force -ErrorAction SilentlyContinue)
    $size = 0
    foreach ($file in $files) { $size += $file.Length }
    return @{ Size = $size; Files = $files.Count }
}

function Format-Size([double]$Bytes) {
    if ($Bytes -ge 1GB) { return ("{0:N1} GB" -f ($Bytes / 1GB)) }
    if ($Bytes -ge 1MB) { return ("{0:N1} MB" -f ($Bytes / 1MB)) }
    if ($Bytes -ge 1KB) { return ("{0:N1} KB" -f ($Bytes / 1KB)) }
    return ("{0} B" -f [int]$Bytes)
}

Write-Host ""
Write-Host "ALEMBIC 配置重置" -ForegroundColor Cyan
Write-Host "将清除以下配置目录（代码、.env、工作区文件不受影响）："
if (-not $existing.Count) {
    Write-Host "  （没有找到需要清理的配置目录）" -ForegroundColor DarkGray
    exit 0
}
foreach ($target in $existing) {
    $info = Get-DirInfo $target
    Write-Host ("  - {0}  [{1}, {2} 个文件]" -f $target, (Format-Size $info.Size), $info.Files)
}
if (-not $IncludeSessions) {
    Write-Host "  会话历史（memory/）默认保留；要一起清空请加 -IncludeSessions。" -ForegroundColor DarkGray
}

Write-Host ""
Write-Host "提示：请先停止正在运行的后端/前端；运行中的进程可能把配置重新写回。" -ForegroundColor Yellow

if ($DryRun) {
    Write-Host ""
    Write-Host "DryRun：未删除任何文件。" -ForegroundColor Cyan
    exit 0
}

if (-not $Force) {
    $answer = Read-Host "确认永久删除以上目录？输入 YES 继续"
    if ($answer -ne "YES") {
        Write-Host "已取消。"
        exit 0
    }
}

$backupPath = $null
if ($Backup) {
    $temp = $env:TEMP
    if ([string]::IsNullOrWhiteSpace($temp)) { $temp = [IO.Path]::GetTempPath() }
    $backupPath = Join-Path $temp ("alembic-config-backup-" + (Get-Date -Format "yyyyMMdd-HHmmss"))
    New-Item -ItemType Directory -Path $backupPath -Force | Out-Null
    $index = 0
    foreach ($target in $existing) {
        $index += 1
        $parentLeaf = Split-Path -Leaf (Split-Path -Parent $target)
        $targetLeaf = Split-Path -Leaf $target
        $dest = Join-Path $backupPath ("{0:00}-{1}-{2}" -f $index, $parentLeaf, $targetLeaf)
        Copy-Item -LiteralPath $target -Destination $dest -Recurse -Force
    }
    Write-Host "已备份到：$backupPath" -ForegroundColor DarkYellow
    Write-Host "（备份包含 API Key，请妥善保管）" -ForegroundColor DarkYellow
}

$failed = 0
foreach ($target in $existing) {
    try {
        Remove-Item -LiteralPath $target -Recurse -Force -ErrorAction Stop
        Write-Host ("  [OK] 已删除 {0}" -f $target) -ForegroundColor Green
    } catch {
        $failed += 1
        Write-Warning ("删除失败：{0} — {1}" -f $target, $_.Exception.Message)
    }
}

if ($failed) {
    Write-Warning ("有 {0} 个目录删除失败；请停止占用这些文件的进程后重试。" -f $failed)
    exit 1
}

Write-Host ""
Write-Host "完成。" -ForegroundColor Green
Write-Host "下次启动后端/前端时，如果 data 目录为空，就会显示初始化向导。"
