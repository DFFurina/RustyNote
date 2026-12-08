# RustyNote 构建脚本（Windows PowerShell 5.1 / PowerShell 7+）
#
# 用法：
#   powershell -File scripts/build.ps1              # release 构建（默认）
#   pwsh scripts/build.ps1                          # PowerShell 7+
#   powershell -File scripts/build.ps1 -Mode debug  # debug 构建
#   powershell -File scripts/build.ps1 -Help
#   powershell -File scripts/build.ps1 --help
#
# 目标目录：优先环境变量 RUSTYNOTE_TARGET_DIR；否则 D:\RustyNote\target-<mode>（该目录存在时）；
# 再否则仓库内的 target-<mode>。
# 构建完成后把 rustynote.exe / rnote.exe 复制到 dist\<os>-<arch>\。

[CmdletBinding()]
param(
    [Parameter(Position = 0)]
    [string]$Mode = 'release',

    [Parameter()]
    [switch]$Help,

    # 兜住 --help / -h / help 这类非常规写法
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$Extra
)

function Show-Usage {
    Write-Host 'RustyNote 构建脚本（Windows）'
    Write-Host ''
    Write-Host '用法:'
    Write-Host '  powershell -File scripts/build.ps1 [-Mode debug|release] [-Help]'
    Write-Host ''
    Write-Host '参数:'
    Write-Host '  -Mode    构建模式，debug 或 release，默认 release'
    Write-Host '  -Help    打印本帮助'
    Write-Host ''
    Write-Host '环境变量:'
    Write-Host '  RUSTYNOTE_TARGET_DIR   指定 CARGO_TARGET_DIR；不设时用 target-<mode> 独立目录'
    Write-Host ''
    Write-Host '产物:'
    Write-Host '  <target>/<profile>/rustynote.exe、rnote.exe'
    Write-Host '  dist\<os>-<arch>\rustynote.exe、rnote.exe（构建成功后自动复制）'
}

function Fail([string]$msg, [int]$code = 1) {
    Write-Host "[ERROR] $msg" -ForegroundColor Red
    exit $code
}

$helpFlags = @('--help', '-h', '-help', '--h', 'help', '/?')
if ($Help -or $helpFlags -contains $Mode.ToLower()) {
    Show-Usage
    exit 0
}
if ($Extra) {
    foreach ($e in $Extra) {
        if ($helpFlags -contains $e.ToLower()) { Show-Usage; exit 0 }
    }
}

$Mode = $Mode.ToLower()
if ($Mode -ne 'debug' -and $Mode -ne 'release') {
    Fail "未知的构建模式 '$Mode'：只接受 debug 或 release（-Help 查看用法）" 2
}

# 仓库根目录：脚本所在目录的上一级
$repo = Split-Path -Parent $PSScriptRoot
if (-not (Test-Path $repo)) {
    Fail "定位仓库根目录失败: $repo"
}

# 目标目录：环境变量优先，其次 D:\RustyNote\target-<mode>，最后仓库内 target-<mode>
$targetName = "target-$Mode"
if ($env:RUSTYNOTE_TARGET_DIR) {
    $targetDir = $env:RUSTYNOTE_TARGET_DIR
} elseif (Test-Path 'D:\RustyNote') {
    $targetDir = Join-Path 'D:\RustyNote' $targetName
} else {
    $targetDir = Join-Path $repo $targetName
}

# 主机三元组 -> dist 目录名（<os>-<arch>）
$triple = ''
$rv = & rustc -vV 2>$null
if ($LASTEXITCODE -eq 0 -and $rv) {
    $line = $rv | Where-Object { $_ -like 'host:*' } | Select-Object -First 1
    if ($line) { $triple = ($line -replace '^host:\s*', '').Trim() }
}
if (-not $triple) {
    # rustc 不可用时按环境变量推断
    switch ($env:PROCESSOR_ARCHITECTURE) {
        'AMD64' { $triple = 'x86_64-pc-windows-msvc' }
        'ARM64' { $triple = 'aarch64-pc-windows-msvc' }
        default { Fail "识别不出主机架构：rustc 不可用且 PROCESSOR_ARCHITECTURE 为 '$env:PROCESSOR_ARCHITECTURE'" }
    }
}

$arch = ($triple -split '-')[0]
if ($arch -eq 'aarch64') { $arch = 'arm64' }

$osTag = 'unknown'
if ($triple -match 'windows') { $osTag = 'windows' }
elseif ($triple -match 'apple-darwin') { $osTag = 'macos' }
elseif ($triple -match 'linux') { $osTag = 'linux' }
else { Fail "识别不出主机三元组 '$triple' 判断操作系统" }

$distDir = Join-Path $repo "dist\$osTag-$arch"

$env:CARGO_TARGET_DIR = $targetDir

Write-Host 'RustyNote build'
Write-Host "  mode        : $Mode"
Write-Host "  target dir  : $targetDir"
Write-Host "  host triple : $triple"
Write-Host "  dist dir    : $distDir"

# 构建
$cargoArgs = @('build', '--workspace')
if ($Mode -eq 'release') { $cargoArgs += '--release' }
Write-Host ''
Write-Host ("> cargo " + ($cargoArgs -join ' '))
& cargo @cargoArgs
if ($LASTEXITCODE -ne 0) {
    Fail "cargo 构建失败（退出码 $LASTEXITCODE），mode=$Mode，target=$targetDir"
}

# 收集二进制
$profileDir = if ($Mode -eq 'release') { 'release' } else { 'debug' }
$bins = @('rustynote.exe', 'rnote.exe')
if (-not (Test-Path $distDir)) { New-Item -ItemType Directory -Force $distDir | Out-Null }

$copied = @()
foreach ($b in $bins) {
    $src = Join-Path (Join-Path $targetDir $profileDir) $b
    if (-not (Test-Path $src)) {
        $pkg = $b -replace '\.exe$', ''
        Fail "找不到构建产物 $src（工作区里是否有 $pkg 这个 bin 目标？）"
    }
    Copy-Item $src (Join-Path $distDir $b) -Force
    $copied += (Join-Path $distDir $b)
}

Write-Host ''
Write-Host "构建完成：$Mode"
foreach ($p in $copied) { Write-Host "  $p" }
exit 0
