# Incremental build + install for BongChzzk. Usage: pwsh tools/deploy.ps1 [-Clean] [-NoStart]
param([switch]$Clean, [switch]$NoStart)
$ErrorActionPreference = 'Stop'
$src = Split-Path $PSScriptRoot -Parent
$tgt = 'D:\BuildTemp\BongChzzk\target'
$inst = 'D:\Tools\BongChzzk'
$mx = New-Object System.Threading.Mutex($false, 'Global\BongChzzkDeploy')
if (-not $mx.WaitOne(600000)) { throw 'another BongChzzk build is running' }
try {
  $env:CARGO_TARGET_DIR = $tgt
  $env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
  $tools = (rustc --version)
  $stamp = "$tgt\.tools.txt"
  $mode = 'only what changed'
  if ($Clean -or -not (Test-Path $tgt) -or ((Test-Path $stamp) -and ((Get-Content $stamp -Raw).Trim() -ne $tools))) {
    $mode = 'from scratch'; if (Test-Path "$tgt\release") { Remove-Item "$tgt\release" -Recurse -Force }
  }
  $t0 = Get-Date
  Push-Location $src
  cargo build --release
  if ($LASTEXITCODE -ne 0) {
    $mode = 'from scratch (retry)'; Remove-Item "$tgt\release" -Recurse -Force -EA SilentlyContinue
    cargo build --release; if ($LASTEXITCODE -ne 0) { throw 'build failed' }
  }
  Pop-Location
  New-Item -ItemType Directory -Force $tgt | Out-Null; Set-Content $stamp $tools
  $built = "$tgt\release\bongchzzk.exe"
  $sec = [int]((Get-Date) - $t0).TotalSeconds
  "[deploy] build $sec s, mode: $mode"
  if ((Get-Item $built).LastWriteTime -lt (Get-Item "$src\src\ui\mod.rs").LastWriteTime) { throw 'built exe is older than source (stale build)' }
  Get-Process BongChzzk -EA SilentlyContinue | ForEach-Object { $_.Kill(); $_.WaitForExit(5000) | Out-Null }
  New-Item -ItemType Directory -Force "$inst\backup" | Out-Null
  if (Test-Path "$inst\BongChzzk.exe") { Copy-Item "$inst\BongChzzk.exe" "$inst\backup\BongChzzk-$(Get-Date -f yyyyMMdd-HHmmss).exe" }
  Get-ChildItem "$inst\backup" | Sort-Object LastWriteTime -Descending | Select-Object -Skip 3 | Remove-Item -Force
  Copy-Item $built "$inst\BongChzzk.exe" -Force
  if ((Get-FileHash $built).Hash -ne (Get-FileHash "$inst\BongChzzk.exe").Hash) { throw 'installed exe differs from built exe' }
  "[deploy] installed $inst\BongChzzk.exe"
  if (-not $NoStart) { $r = ([wmiclass]'Win32_Process').Create("`"$inst\BongChzzk.exe`"", $inst); "[deploy] start ret=$($r.ReturnValue)" }
} finally { $mx.ReleaseMutex() }
