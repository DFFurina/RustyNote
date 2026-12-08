param(
  [string]$MainDir = 'D:\RustyNote\extracted\EasiNote5_5.2.4.12240\Main',
  [string]$OutRoot = 'D:\RustyNote\decompiled\asm',
  [string]$Ilspy = 'D:\RustyNote\tools\ilspy\ilspycmd.exe',
  [string]$DotNetRoot = 'D:\RustyNote\tools\dotnet'
)

$env:DOTNET_ROOT = $DotNetRoot
New-Item -ItemType Directory -Force -Path $OutRoot | Out-Null

$patterns = @('EasiNote*','Cvte*','Lizhi*','Seewo*','swenserver*','Esp.*','PptxGenerator*','OfficeApi*','WordApi*','ExcelApi*','PowerPointApi*','DotNetCampus.ModelContextProtocol*','Swnet*')

$files = Get-ChildItem $MainDir -Filter *.dll -File | Where-Object {
  $n = $_.Name
  ($patterns | Where-Object { $n -like $_ }).Count -gt 0
}
Write-Output "target assemblies: $($files.Count)"

$log = Join-Path $OutRoot '_decompile.log'
Set-Content -Path $log -Value '' -Encoding utf8
$i = 0
foreach ($f in $files) {
  $i++
  $name = [System.IO.Path]::GetFileNameWithoutExtension($f.Name)
  $dst = Join-Path $OutRoot $name
  $already = Join-Path $dst ($name + '.decompiled.cs')
  if (Test-Path $already) {
    Add-Content -Path $log -Value "[$i/$($files.Count)] SKIP $name"
    continue
  }
  New-Item -ItemType Directory -Force -Path $dst | Out-Null
  $err = Join-Path $OutRoot ("_err_" + $name + ".txt")
  & $Ilspy -o $dst $f.FullName 2> $err | Out-Null
  $ok = Test-Path $already
  Add-Content -Path $log -Value "[$i/$($files.Count)] $name ok=$ok"
  if ($ok) { Remove-Item $err -ErrorAction SilentlyContinue }
}
Add-Content -Path $log -Value 'DONE'
Write-Output 'DONE'
