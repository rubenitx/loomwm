# Builds loomwm.exe and loomc.exe on Windows. Needs Blood (https://blood-lang.org), Clang and the Visual Studio build tools.
param([string]$Out = 'dist')
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot)
New-Item -ItemType Directory -Force $Out | Out-Null
foreach ($b in @(@('app.main', 'loomwm.exe'), @('cli.main', 'loomc.exe'))) {
  blood build $b[0] --release -o (Join-Path $Out $b[1])
  if ($LASTEXITCODE) { throw "could not build $($b[1])" }
}
Copy-Item tools/install.ps1 $Out
Get-ChildItem $Out | Format-Table Name, Length
