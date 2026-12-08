# 全量分析 Main 下的程序集：元数据 + 字符串，输出到 analysis/meta/*.json 与 analysis/strings/*.txt
param(
  [string]$MainDir = 'D:\RustyNote\extracted\EasiNote5_5.2.4.12240\Main',
  [string]$OutBase = 'D:\RustyNote\analysis'
)
$meta = Join-Path $OutBase 'meta'
$strs = Join-Path $OutBase 'strings'
New-Item -ItemType Directory -Force -Path $meta, $strs | Out-Null
$files = Get-ChildItem $MainDir -Filter *.dll -File | Sort-Object Length -Descending
$log = Join-Path $OutBase '_meta.log'
Set-Content -Path $log -Value '' -Encoding utf8
$i = 0
foreach ($f in $files) {
  $i++
  $name = [System.IO.Path]::GetFileNameWithoutExtension($f.Name)
  $mj = Join-Path $meta ($name + '.json')
  $st = Join-Path $strs ($name + '.txt')
  if (Test-Path $mj) { Add-Content $log "[$i/$($files.Count)] SKIP $name"; continue }
  & python "$OutBase\..\tools\asm_meta.py" $f.FullName $mj 2>$null | Out-Null
  if (Test-Path $mj) {
    & python "$OutBase\..\tools\us_extract.py" $f.FullName $st 2>$null | Out-Null
    Add-Content $log "[$i/$($files.Count)] $name ok"
  } else {
    Add-Content $log "[$i/$($files.Count)] $name FAIL"
  }
}
Add-Content $log 'DONE'
Write-Output 'DONE'
