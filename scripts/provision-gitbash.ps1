param([switch]$Offline)
$ErrorActionPreference = 'Stop'
$root = Join-Path $PSScriptRoot '..\runtimes\win32-x64\gitbash'
$files = @(
    @('bash.exe','ad7d4bf5ceb0a28be90abade15ec32cf63f94915','C33C40EBB006CDB5F0F651672D577FDF7C785F1141BA7CCDFF9D6A1E32001417'),
    @('msys-2.0.dll','2b79ea305322a1fc3bbcd0d62626ac0a4c6f9529','7BD333BD9D0993372623CD3386DFCE42F4F470EF554A9C0DD43F87E9F1FF3F1C')
)
foreach ($file in $files) {
    $name,$blob,$hash = $file
    $dest = Join-Path $root $name
    if ((Test-Path -LiteralPath $dest) -and (Get-FileHash -LiteralPath $dest -Algorithm SHA256).Hash -eq $hash) { continue }
    if ($Offline) { throw "Git Bash 文件缺失或校验失败 $name" }
    $null = New-Item -ItemType Directory -Force -Path $root
    $temp = Join-Path $root ([guid]::NewGuid().ToString())
    try {
        Invoke-WebRequest -UseBasicParsing -Headers @{Accept='application/vnd.github.raw+json'} -Uri "https://api.github.com/repos/git-for-windows/git-sdk-64/git/blobs/$blob" -OutFile $temp
        if ((Get-FileHash -LiteralPath $temp -Algorithm SHA256).Hash -ne $hash) { throw "校验失败 $name" }
        Move-Item -LiteralPath $temp -Destination $dest -Force
    } finally {
        if (Test-Path -LiteralPath $temp) { Remove-Item -LiteralPath $temp }
    }
}
