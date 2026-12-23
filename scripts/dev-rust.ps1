# 在仓库根目录执行 .\scripts\dev-rust.ps1。仅启动独立 Rust 后端和 Vue。
[CmdletBinding()]
param(
    [ValidateRange(1,65535)][int]$BackendPort = 8001,
    [ValidateRange(1,65535)][int]$FrontendPort = 5174,
    [switch]$NoBrowser,
    [switch]$SkipBuild,
    [switch]$Check
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$frontend = Join-Path $root 'frontend'
$project = Join-Path $root 'rust\backend'
$target = Join-Path $project 'target'
$exe = Join-Path $target 'release\alembic-backend.exe'
$vite = Join-Path $frontend 'node_modules\vite\bin\vite.js'
$appData = [Environment]::GetFolderPath('LocalApplicationData')
if (!$appData) { throw '无法定位本地应用数据目录。' }
$dataHome = Join-Path $appData 'Alembic-Rust-Dev'
if ($Check) {
    $dataHome = Join-Path $target ('tmp\startup-' + [guid]::NewGuid().ToString('N'))
}
if ($BackendPort -eq $FrontendPort) { throw '前后端端口不能相同。' }
if (!(Test-Path -LiteralPath $vite -PathType Leaf)) {
    throw '缺少 Vite，请在 frontend 目录执行 npm ci 后重试。'
}
$node = (Get-Command node.exe -CommandType Application -ErrorAction Stop | Select-Object -First 1).Source
# nvm 的 node.exe 可能是转发器，直接启动实际解释器，避免退出时只停止转发器而留下 Vite。
$node = & $node -p "process.execPath"
if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath $node -PathType Leaf)) { throw "无法定位 Node.js 解释器。" }
$backendUrl = "http://127.0.0.1:$BackendPort"
$frontendUrl = "http://127.0.0.1:$FrontendPort"
$token = [guid]::NewGuid().ToString('N') + [guid]::NewGuid().ToString('N')

function Start-AlembicDevProcess($program, $arguments, $directory, $variables) {
    # 仅给子进程设置环境变量，脚本退出后不改变用户终端和 Python 版配置。
    $info = New-Object System.Diagnostics.ProcessStartInfo
    $info.FileName = $program
    $info.Arguments = $arguments
    $info.WorkingDirectory = $directory
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.WindowStyle = 'Hidden'
    foreach ($key in $variables.Keys) {
        if ($null -eq $variables[$key]) {
            $info.EnvironmentVariables.Remove($key)
        } else {
            $info.EnvironmentVariables[$key] = [string]$variables[$key]
        }
    }
    return [System.Diagnostics.Process]::Start($info)
}

function Wait-AlembicEndpoint($process, $url, $label) {
    for ($i = 0; $i -lt 100; $i++) {
        if ($process.HasExited) { throw "$label 启动失败，退出码 $($process.ExitCode)。请检查端口及依赖。" }
        try {
            $health = Invoke-RestMethod "$url/api/health" -TimeoutSec 2 -UseBasicParsing
            if ($health.ok -eq $true) { return }
        } catch {
            # 服务绑定和 Vite 代理初始化期间可能短暂拒绝连接。
        }
        Start-Sleep -Milliseconds 200
    }
    throw "$label 健康检查超时。"
}

if (!$SkipBuild) {
    # VS Code 可能继承了安装 Rust 前的 PATH，先查当前环境，再查 rustup 的安装目录。
    $cargo = Get-Command cargo.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty Source
    if (!$cargo) {
        foreach ($base in @($env:CARGO_HOME, (Join-Path $HOME '.cargo'))) {
            if (!$base -or ![IO.Path]::IsPathRooted($base)) { continue }
            $candidate = Join-Path $base 'bin\cargo.exe'
            if (Test-Path -LiteralPath $candidate -PathType Leaf) {
                $cargo = $candidate
                Write-Host "当前 PATH 未包含 Cargo，使用 $cargo"
                break
            }
        }
    }
    if (!$cargo) { throw '找不到 cargo.exe。请检查 PATH、CARGO_HOME 或用户目录下的 .cargo\bin。' }
    Write-Host '正在编译独立 Rust 后端……'
    $savedPath = $env:Path
    try {
        # Cargo 和依赖的构建脚本也需要通过 PATH 查找 rustc。
        $env:Path = "$(Split-Path -Parent $cargo);$savedPath"
        & $cargo build --manifest-path (Join-Path $project 'Cargo.toml') --locked --release --target-dir $target
    } finally {
        $env:Path = $savedPath
    }
    if ($LASTEXITCODE -ne 0) { throw 'Rust 编译失败。首次使用请确认 Cargo 依赖已下载。' }
}
if (!(Test-Path -LiteralPath $exe -PathType Leaf)) { throw '没有找到 Release 后端，请去掉 -SkipBuild 再运行。' }
# 开发版与安装版都从 EXE 旁读取运行库。只同步本地已准备的文件，不在启动时下载。
if ((Test-Path -LiteralPath (Join-Path $root 'runtimes\win32-x64\installed.json')) -or
    (Test-Path -LiteralPath (Join-Path $target 'release\runtimes\win32-x64'))) {
    & $node (Join-Path $root 'scripts\provision-runtimes.mjs') --dev
    if ($LASTEXITCODE) { throw '开发运行库校验失败。' }
}
foreach ($port in @($BackendPort, $FrontendPort)) {
    $probe = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, $port)
    try { $probe.Start() } catch { throw "端口 $port 已占用或不可用，请用 -BackendPort 或 -FrontendPort 更换端口。" }
    finally { $probe.Stop() }
}

$api = $null
$ui = $null
try {
    $settings = @{ ALEMBIC_HOME = $dataHome; ALEMBIC_TOKEN = $token; WEB_PORT = $BackendPort }
    # 避免旧环境的路径覆盖项把测试写入引向 Python 版数据。
    foreach ($name in @('DATA_DIR','MEMORY_DIR','MODELS_FILE','WORKSPACE_FILE','TOOLS_FILE','PREFERENCES_FILE','PERMISSIONS_FILE','PROMPTS_FILE','ROLES_FILE','EXTENSIONS_FILE')) {
        $settings[$name] = $null
    }
    $api = Start-AlembicDevProcess $exe '--http' $project $settings
    Wait-AlembicEndpoint $api $backendUrl 'Rust 后端'
    $ui = Start-AlembicDevProcess $node "node_modules/vite/bin/vite.js --host 127.0.0.1 --port $FrontendPort --strictPort" $frontend @{
        VITE_BACKEND_URL = $backendUrl
        VITE_API_BASE_URL = ''
        ALEMBIC_TOKEN = $null
        BROWSER = 'none'
    }
    Wait-AlembicEndpoint $ui $frontendUrl 'Vue 前端'
    $bootstrap = Invoke-RestMethod "$frontendUrl/api/bootstrap" -Headers @{ Authorization = "Bearer $token" } -TimeoutSec 15 -UseBasicParsing
    if ($null -eq $bootstrap.first_run) { throw '启动数据格式异常，请检查 Vite 代理。' }
    if ($Check) {
        if (!$bootstrap.first_run) { throw '自检使用的数据目录不为空。' }
        Write-Host '自检通过，Rust 健康检查、Vite 代理和令牌鉴权正常。'
        return
    }
    Write-Host "Rust 后端 $backendUrl"
    Write-Host "Vue 前端 $frontendUrl"
    Write-Host "开发数据 $dataHome"
    Write-Host '按 Ctrl+C 停止前后端。'
    $link = "$frontendUrl/?token=$token"
    if ($NoBrowser) {
        Write-Host "请在本机浏览器打开以下临时链接，勿分享："
        Write-Host $link
    } else {
        Start-Process -FilePath $link
    }
    while (!$api.HasExited -and !$ui.HasExited) { Start-Sleep -Milliseconds 400 }
    throw '前端或后端进程已退出。'
} finally {
    foreach ($process in @($ui, $api)) {
        if ($null -ne $process) {
            try {
                if (!$process.HasExited) { $process.Kill(); $process.WaitForExit() }
            } catch { Write-Warning "停止进程失败：$_" }
            finally { $process.Dispose() }
        }
    }
}
