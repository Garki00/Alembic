param([switch]$Offline)
$ErrorActionPreference = 'Stop'
$root = Join-Path $PSScriptRoot '..\runtimes\win32-x64\network'
$curl = 'curl-8.24.0_3-win64-mingw'
$files = @{
    'curl\curl.exe' = @("$curl\bin\curl.exe", '5875C4A424F76B9688E9CE54DD07928A775AC7E49F903DF5E0C2F552FD85CB31')
    'curl\COPYING.txt' = @("$curl\COPYING.txt", '82F2F4427D6545EE5AAAC4F0B80428DA6CC8BA41C2CF5DA3A03680EC327B9681')
    'pasta' = @('usr\bin\passt', '2EDCF1D787B21564045045F27DEF85E6397B930557CE5884ED8BFA8D0C77E048')
    'passt-copyright' = @('usr\share\doc\passt\copyright', '022249EDD39DE46DFA82ABE4EA02AC99FB6B6E28AB1537AF7B6CB3A8B7DBBA88')
}
function Test-TerminalResource($Path, $Hash) {
    return (Test-Path -LiteralPath $Path -PathType Leaf) -and ((Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash -eq $Hash)
}
$missing = @($files.Keys | Where-Object { -not (Test-TerminalResource (Join-Path $root $_) $files[$_][1]) })
if (!$missing.Count) { return }
if ($Offline) { throw "终端网络组件缺失或校验失败 $missing" }

$stage = Join-Path $PSScriptRoot ("..\.tmp\net-" + [guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $stage -Force
function Expand-TerminalArchive($Archive, $Members) {
    & "$env:SystemRoot\System32\tar.exe" -xf $Archive -C $stage @Members
    if ($LASTEXITCODE) { throw "无法解压 $Archive" }
}
$zip = Join-Path $stage 'curl.zip'
$deb = Join-Path $stage 'passt.deb'
Invoke-WebRequest -UseBasicParsing -Uri "https://curl.se/windows/dl-8.24.0_3/$curl.zip" -OutFile $zip
if (!(Test-TerminalResource $zip 'bb0c8b1cfd86738ec66486a307f03b3cdeb0ec22483136e108816a391d5840a5')) { throw 'curl 压缩包校验失败' }
Expand-TerminalArchive $zip @("$curl/bin/curl.exe", "$curl/COPYING.txt")
Invoke-WebRequest -UseBasicParsing -Uri 'https://mirrors.tuna.tsinghua.edu.cn/ubuntu/pool/universe/p/passt/passt_0.0~git20240220.1e6f92b-1_amd64.deb' -OutFile $deb
if (!(Test-TerminalResource $deb 'de07c44dcae84b58107cdf47e58f7d6ca2fdd466b193a10aea8a7115cf97bead')) { throw 'passt 安装包校验失败' }
Expand-TerminalArchive $deb @('data.tar.zst')
Expand-TerminalArchive (Join-Path $stage 'data.tar.zst') @('./usr/bin/passt','./usr/share/doc/passt/copyright')
foreach ($name in $files.Keys) {
    if (!(Test-TerminalResource (Join-Path $stage $files[$name][0]) $files[$name][1])) { throw "文件校验失败 $name" }
}
$null = New-Item -ItemType Directory -Force -Path (Join-Path $root 'curl')
foreach ($name in $missing) {
    Copy-Item -LiteralPath (Join-Path $stage $files[$name][0]) -Destination (Join-Path $root $name) -Force
}
