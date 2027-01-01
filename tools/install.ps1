# Installs loomwm for the current user: no administrator, nothing outside your profile.
#   irm https://github.com/rubenitx/loomwm/releases/latest/download/install.ps1 | iex
# From a folder with loomwm.exe and loomc.exe (a build, or the zip already open): .\install.ps1 -From .
# To take it away, settings included: .\install.ps1 -Remove
param([string]$From = '', [switch]$Remove, [switch]$DoNotStart)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$home_ = Join-Path $env:LOCALAPPDATA 'Programs\loomwm'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'loomwm.lnk'

function Stop-Loom {
  # Asked to leave, it gives every window back; killed, its guardian would.
  $loomc = Join-Path $home_ 'loomc.exe'
  if (Test-Path $loomc) { & $loomc quit 2>$null | Out-Null }
  foreach ($i in 1..30) { if (-not (Get-Process loomwm -ErrorAction SilentlyContinue)) { return }; Start-Sleep -Milliseconds 200 }
  Get-Process loomwm -ErrorAction SilentlyContinue | Stop-Process -Force
  Start-Sleep -Seconds 1
}
function Set-UserPath([scriptblock]$Change) {
  $now = @([Environment]::GetEnvironmentVariable('Path', 'User') -split ';' | Where-Object { $_ })
  [Environment]::SetEnvironmentVariable('Path', ((& $Change $now) -join ';'), 'User')
}

if ($Remove) {
  Stop-Loom
  Remove-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name loomwm -ErrorAction SilentlyContinue
  Set-UserPath { param($p) $p | Where-Object { $_ -ne $home_ } }
  foreach ($f in $shortcut, $home_, (Join-Path $env:APPDATA 'loomwm'), (Join-Path $env:LOCALAPPDATA 'loomwm')) { if (Test-Path $f) { Remove-Item $f -Recurse -Force } }
  'loomwm is gone. Your windows stay where they were.'
  return
}

if (-not $From) {
  $url = 'https://github.com/rubenitx/loomwm/releases/latest/download'
  $tmp = Join-Path ([IO.Path]::GetTempPath()) ('loomwm-' + [Guid]::NewGuid().ToString('N')); New-Item -ItemType Directory $tmp | Out-Null
  $zip = Join-Path $tmp 'loomwm-windows-x64.zip'
  Invoke-WebRequest "$url/loomwm-windows-x64.zip" -OutFile $zip -UseBasicParsing
  $sums = (Invoke-WebRequest "$url/SHA256SUMS.txt" -UseBasicParsing).Content; if ($sums -is [byte[]]) { $sums = [Text.Encoding]::ASCII.GetString($sums) }
  if (($sums -split '\s+')[0] -ne (Get-FileHash $zip -Algorithm SHA256).Hash) { throw 'The download does not match its checksum. Nothing has been installed.' }
  Expand-Archive $zip $tmp -Force
  $From = $tmp
}
foreach ($f in 'loomwm.exe', 'loomc.exe') { if (-not (Test-Path (Join-Path $From $f))) { throw "There is no $f in $From" } }

Stop-Loom
New-Item -ItemType Directory -Force $home_ | Out-Null
foreach ($f in 'loomwm.exe', 'loomc.exe') {
  $to = Join-Path $home_ $f
  # One that is still ending cannot be written over, but it can be renamed.
  Remove-Item "$to.old" -Force -ErrorAction SilentlyContinue
  if (Test-Path $to) { Move-Item $to "$to.old" -Force }
  Copy-Item (Join-Path $From $f) $to; Unblock-File $to
  Remove-Item "$to.old" -Force -ErrorAction SilentlyContinue
}
$link = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut)
$link.TargetPath = Join-Path $home_ 'loomwm.exe'; $link.WorkingDirectory = $home_; $link.Description = 'Your windows, on a strip'; $link.Save()
Set-UserPath { param($p) if ($p -contains $home_) { $p } else { $p + $home_ } }
"loomwm is in $home_ and in the Start menu. loomc works in any new terminal."
if (-not $DoNotStart) { Start-Process (Join-Path $home_ 'loomwm.exe') }
