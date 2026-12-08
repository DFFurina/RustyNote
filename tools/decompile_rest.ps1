# 补完剩余程序集的反编译（原脚本跑到 47/93 中断）
# 用法: pwsh -File tools\decompile_rest.ps1
param(
  [string]$MainDir = 'D:\RustyNote\extracted\EasiNote5_5.2.4.12240\Main',
  [string]$OutRoot = 'D:\RustyNote\decompiled\asm',
  [string]$Ilspy = 'D:\RustyNote\tools\ilspy\ilspycmd.exe',
  [string]$DotNetRoot = 'C:\rn-assets\tools-dotnet'
)

$env:DOTNET_ROOT = $DotNetRoot
New-Item -ItemType Directory -Force -Path $OutRoot | Out-Null

$patterns = @('EasiNote*','Cvte*','Lizhi*','Seewo*','swenserver*','Esp.*','PptxGenerator*',
              'OfficeApi*','WordApi*','ExcelApi*','PowerPointApi*',
              'DotNetCampus.ModelContextProtocol*','Swnet*')

$files = Get-ChildItem $MainDir -Filter *.dll -File | Where-Object {
  $n = $_.Name
  ($patterns | Where-Object { $n -like $_ }).Count -gt 0
} | Sort-Object Length -Descending

# 大程序集优先，这样中断也能先拿到核心
$log = Join-Path $OutRoot '_decompile2.log'
Set-Content -Path $log -Value "targets: $($files.Count)" -Encoding utf8
$i = 0
foreach ($f in $files) {
  $i++
  $name = [System.IO.Path]::GetFileNameWithoutExtension($f.Name)
  $dst = Join-Path $OutRoot $name
  $already = Get-ChildItem -Path $dst -Filter *.cs -Recurse -ErrorAction SilentlyContinue
  if ($already.Count -gt 0) {
    Add-Content -Path $log -Value "[$i/$($files.Count)] SKIP $name ($($already.Count) files)"
    continue
  }
  $sw = [System.Diagnostics.Stopwatch]::StartNew()
  $out = & $Ilspy -p -o $dst $f.FullName 2>&1
  $ok = ($LASTEXITCODE -eq 0)
  $sw.Stop()
  $cnt = (Get-ChildItem -Path $dst -Filter *.cs -Recurse -ErrorAction SilentlyContinue).Count
  $mb = [math]::Round($f.Length / 1MB, 2)
  $line = "[$i/$($files.Count)] $name ok=$ok files=$cnt src=${mb}MB $([math]::Round($sw.Elapsed.TotalSeconds,1))s"
  Add-Content -Path $log -Value $line
  Write-Output $line
}
Add-Content -Path $log -Value "DONE"
Write-Output "DONE"
