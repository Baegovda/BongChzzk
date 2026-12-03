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
  # remember where the old window was, so the new one opens in the same place
  $posArgs = ''
  Add-Type -Namespace W -Name U -MemberDefinition '[DllImport("user32.dll")] public static extern bool GetWindowRect(System.IntPtr h, out RECT r); [DllImport("user32.dll")] public static extern bool IsZoomed(System.IntPtr h); [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }' -EA SilentlyContinue
  $old = Get-Process BongChzzk -EA SilentlyContinue | Where-Object { $_.Path -eq "$inst\BongChzzk.exe" -and $_.MainWindowHandle -ne 0 } | Select-Object -First 1
  if ($old) { $rc = New-Object W.U+RECT; if ([W.U]::GetWindowRect($old.MainWindowHandle, [ref]$rc) -and $rc.L -gt -30000) { $posArgs = " --pos $($rc.L),$($rc.T) --size $($rc.R-$rc.L),$($rc.B-$rc.T)"; Add-Type -AssemblyName System.Windows.Forms; $wa = [System.Windows.Forms.Screen]::FromHandle($old.MainWindowHandle).WorkingArea; if ([W.U]::IsZoomed($old.MainWindowHandle) -or (($rc.R-$rc.L) -ge $wa.Width -and ($rc.B-$rc.T) -ge $wa.Height)) { $posArgs = " --pos $($wa.X),$($wa.Y) --size 1280,720 --maximized" } } }
  Get-Process BongChzzk -EA SilentlyContinue | Where-Object { $_.Path -eq "$inst\BongChzzk.exe" } | ForEach-Object { $_.Kill(); $_.WaitForExit(5000) | Out-Null }
  New-Item -ItemType Directory -Force "$inst\backup" | Out-Null
  if (Test-Path "$inst\BongChzzk.exe") { Copy-Item "$inst\BongChzzk.exe" "$inst\backup\BongChzzk-$(Get-Date -f yyyyMMdd-HHmmss).exe" }
  Get-ChildItem "$inst\backup" | Sort-Object LastWriteTime -Descending | Select-Object -Skip 3 | Remove-Item -Force
  Copy-Item $built "$inst\BongChzzk.exe" -Force
  if ((Get-FileHash $built).Hash -ne (Get-FileHash "$inst\BongChzzk.exe").Hash) { throw 'installed exe differs from built exe' }
  "[deploy] installed $inst\BongChzzk.exe"
  if (-not $NoStart) { $r = ([wmiclass]'Win32_Process').Create("`"$inst\BongChzzk.exe`"$posArgs", $inst); "[deploy] start ret=$($r.ReturnValue)" }
} finally { $mx.ReleaseMutex() }
