# Installs loomwm for the current user: no administrator, nothing outside your profile.
#   irm https://github.com/rubenitx/loomwm/releases/latest/download/install.ps1 | iex
# From a folder with loomwm.exe and loomc.exe (a build, or the zip already open): .\install.ps1 -From .
# To take it away, settings included: .\install.ps1 -Remove
param([string]$From = '', [switch]$Remove, [switch]$DoNotStart)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$home_ = Join-Path $env:LOCALAPPDATA 'Programs\loomwm'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'loomwm.lnk'

function Test-Gone { foreach ($i in 1..30) { if (-not (Get-Process loomwm -ErrorAction SilentlyContinue)) { return $true }; Start-Sleep -Milliseconds 200 }; $false }
function Stop-Loom {
  # Asked to leave, it gives every window back. It may be running from a folder that is not the installed one.
  foreach ($d in $home_, $From) { if ($d -and (Test-Path "$d\loomc.exe")) { Start-Process "$d\loomc.exe" quit -WindowStyle Hidden -Wait } }
  if (Test-Gone) { return }
  # It does not answer: it is ended, but not its guardian, another loomwm.exe that gives them back and leaves.
  Get-CimInstance Win32_Process -Filter "Name='loomwm.exe'" | Where-Object { $_.CommandLine -notmatch '--guardian' } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force }
  if (-not (Test-Gone)) { throw 'loomwm is still running. End it in the Task Manager and try again.' }
}
function Set-UserPath([scriptblock]$Change) {
  # In the registry itself: [Environment] would write the variables it has as what they are worth today.
  $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
  $now = @("$($key.GetValue('Path', '', 'DoNotExpandEnvironmentNames'))" -split ';' | Where-Object { $_ })
  $key.SetValue('Path', ((& $Change $now) -join ';'), 'ExpandString'); $key.Close()
  # Clearing a variable that is not there changes nothing, and tells everybody to read them again.
  [Environment]::SetEnvironmentVariable('loomwm', $null, 'User')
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
