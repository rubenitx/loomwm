# Uses loomwm on a real desktop and checks that windows are where it says they are. It moves and closes
# windows and opens its own: run it on a machine nobody is working on, like the one of the CI.
param([string]$Bin = 'dist', [string]$Out = 'e2e', [int]$Random = 250)
$ErrorActionPreference = 'Stop'
$Bin = (Resolve-Path $Bin).Path; New-Item -ItemType Directory -Force $Out | Out-Null; $Out = (Resolve-Path $Out).Path
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace E2E -Name W -MemberDefinition @"
[DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(System.IntPtr v);
[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern System.IntPtr FindWindowW(string c, string t);
[DllImport("user32.dll")] public static extern System.IntPtr GetForegroundWindow();
[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(System.IntPtr h, System.Text.StringBuilder s, int n);
[DllImport("user32.dll")] public static extern bool ShowWindow(System.IntPtr h, int c);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(System.IntPtr h);
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, int d, System.IntPtr e);
[DllImport("user32.dll")] public static extern bool SetWindowPos(System.IntPtr h, System.IntPtr a, int x, int y, int w, int he, uint f);
[DllImport("user32.dll")] public static extern System.IntPtr GetWindowLongPtrW(System.IntPtr h, int i);
[DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, System.IntPtr extra);
[DllImport("user32.dll")] public static extern bool RegisterHotKey(System.IntPtr h, int id, uint mods, uint vk);
[DllImport("user32.dll")] public static extern bool UnregisterHotKey(System.IntPtr h, int id);
[DllImport("user32.dll")] public static extern bool PostMessageW(System.IntPtr h, uint m, System.IntPtr w, System.IntPtr l);
[DllImport("kernel32.dll")] public static extern System.IntPtr OpenProcess(uint a, bool i, int pid);
[DllImport("kernel32.dll")] public static extern System.IntPtr CreateRemoteThread(System.IntPtr p, System.IntPtr a, System.IntPtr s, System.IntPtr at, System.IntPtr arg, uint f, System.IntPtr id);
"@
[void][E2E.W]::SetProcessDpiAwarenessContext([IntPtr]-4)
$script:failed = 0
function Check([string]$What, [bool]$Ok, $Seen = '') { if ($Ok) { "  ok    $What" } else { $script:failed++; "  FAIL  $What   $Seen" } }
function Loom([string]$Command) { & "$Bin\loomc.exe" $Command | Out-Null; Start-Sleep -Milliseconds 700 }
function Window([string]$Title) { [E2E.W]::FindWindowW([NullString]::Value, $Title) }
function Front { $s = New-Object System.Text.StringBuilder 200; [void][E2E.W]::GetWindowTextW([E2E.W]::GetForegroundWindow(), $s, 200); "$s" }
function Shot([string]$Name) {
  $b = [System.Windows.Forms.SystemInformation]::VirtualScreen; $i = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  $g = [System.Drawing.Graphics]::FromImage($i); $g.CopyFromScreen($b.Left, $b.Top, 0, 0, $i.Size); $i.Save("$Out\$Name.png"); $g.Dispose(); $i.Dispose()
}
function State {
  & "$Bin\loomc.exe" state | Where-Object { $_ -match '^(.) w(\d+) Kind\.(\w+) shown=(\w+) want (-?\d+),(-?\d+) (\d+)x(\d+) real (-?\d+),(-?\d+) (\d+)x(\d+) .*\| (.*)$' } | ForEach-Object {
    $m = $Matches; [pscustomobject]@{ Focus = $m[1] -eq '*'; Space = [int]$m[2]; Kind = $m[3]; Shown = $m[4] -eq 'true'; X = [int]$m[5]; Y = [int]$m[6]; W = [int]$m[7]; H = [int]$m[8]; RX = [int]$m[9]; RY = [int]$m[10]; RW = [int]$m[11]; RH = [int]$m[12]; Title = $m[13] }
  }
}
function Astray {
  $screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  State | Where-Object { $_.Shown -and $_.X -lt $screen.Right -and ($_.X + $_.W) -gt 0 -and ([Math]::Abs($_.X - $_.RX) -gt 3 -or [Math]::Abs($_.Y - $_.RY) -gt 3 -or [Math]::Abs($_.W - $_.RW) -gt 40) }
}
function Order { (State | Where-Object Kind -eq 'Tiled' | Sort-Object X | ForEach-Object Title) -join ' ' }
function Pin($h, [int]$to) { [void][E2E.W]::SetWindowPos($h, [IntPtr]$to, 0, 0, 0, 0, 0x13) }
function On-Top($h) { ([E2E.W]::GetWindowLongPtrW($h, -20).ToInt64() -band 8) -ne 0 }
function Away-And-Back($h, [switch]$Pinned) { [void][E2E.W]::ShowWindow($h, 6); Start-Sleep 1; if ($Pinned) { Pin $h -1 }; [void][E2E.W]::ShowWindow($h, 9); Start-Sleep 2 }
function Win-D { foreach ($k in @(0x5B, 0), @(0x44, 0), @(0x44, 2), @(0x5B, 2)) { [E2E.W]::keybd_event($k[0], 0, $k[1], [IntPtr]::Zero); Start-Sleep -Milliseconds 30 }; Start-Sleep -Seconds 3 }
function Alt-Left-Free { $free = [E2E.W]::RegisterHotKey([IntPtr]::Zero, 1, 1, 0x25); [void][E2E.W]::UnregisterHotKey([IntPtr]::Zero, 1); $free }
function Running { @(Get-Process loomwm -ErrorAction SilentlyContinue).Count }
function Click($X, $Y) { [void][E2E.W]::SetCursorPos($X, $Y); Start-Sleep -Milliseconds 250; foreach ($f in 2, 4) { [E2E.W]::mouse_event($f, 0, 0, 0, [IntPtr]::Zero); Start-Sleep -Milliseconds 60 } }
function Out-Of-Sight {
  foreach ($t in 1..5) { $h = Window "W$t"; if ($h -ne [IntPtr]::Zero -and -not ([System.Windows.Forms.Screen]::FromHandle($h).Bounds.IntersectsWith((Rect $h)))) { "W$t" } }
}
Add-Type -Namespace E2E -Name R -MemberDefinition '[DllImport("user32.dll")] public static extern bool GetWindowRect(System.IntPtr h, int[] r);'
function Rect($h) { $r = [int[]]::new(4); [void][E2E.R]::GetWindowRect($h, $r); New-Object System.Drawing.Rectangle $r[0], $r[1], ($r[2] - $r[0]), ($r[3] - $r[1]) }

(New-Object -ComObject Shell.Application).MinimizeAll()
$forms = "$Out\forms.ps1"
Set-Content $forms @'
Add-Type -AssemblyName System.Windows.Forms
$all = foreach ($i in 1..5) { $f = New-Object System.Windows.Forms.Form; $f.Text = "W$i"; $f.StartPosition = 'Manual'; $f.Size = New-Object System.Drawing.Size 500, 400; $f.Location = New-Object System.Drawing.Point (40 * $i), (60 * $i); $f.Show(); $f }
$t = New-Object System.Windows.Forms.Timer; $t.Interval = 200
$t.Add_Tick({ if (Test-Path "$PSScriptRoot\dialog.txt") { Remove-Item "$PSScriptRoot\dialog.txt"; $d = New-Object System.Windows.Forms.Form; $d.Text = 'Dialog of W5'; $d.Size = New-Object System.Drawing.Size 300, 200; $d.StartPosition = 'CenterScreen'; $d.Show($all[4]) } })
$t.Start()
[System.Windows.Forms.Application]::Run()
'@
# The machines of GitHub may come with this dialog open, which would have a place among the windows of the test.
Get-Process SystemPropertiesPerformance -ErrorAction SilentlyContinue | Stop-Process -Force
$host_ = Start-Process powershell -ArgumentList '-NoProfile', '-WindowStyle', 'Hidden', '-File', $forms -PassThru
foreach ($t in 1..60) { if ((Window 'W5') -ne [IntPtr]::Zero) { break }; Start-Sleep -Milliseconds 500 }
Start-Sleep -Seconds 1
$settings = "$env:APPDATA\loomwm"; New-Item -ItemType Directory -Force $settings | Out-Null; Set-Content "$settings\settings.toml" '[look]'
Start-Process "$Bin\loomwm.exe"; Start-Sleep -Seconds 4

'starting'
Check 'it looks after the five windows' ((State | Where-Object Title -match '^W\d$').Count -eq 5) (Order)
Check 'the top of the monitor is kept for the islands' ([System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea.Top -gt 0)
Check 'every window in sight is where it should be' (-not (Astray)) (Astray | Out-String)
Shot 'start'

'moving around'
Loom focus-first; $first = Front; Loom focus-right; $second = Front
Check 'the keyboard goes to the next window' ($first -ne $second -and $second -eq (State | Where-Object Focus).Title) "$first $second"
$before = Order; Loom move-right; $moved = Order; Loom move-left
Check 'a window is taken along and back' ($moved -ne $before -and (Order) -eq $before) "$before / $moved"
Loom workspace-2; Loom workspace-1
Check 'another workspace and back' (-not (Astray)) (Astray | Out-String)

$bare = Start-Process powershell -ArgumentList '-NoProfile', '-WindowStyle', 'Hidden', '-Command', 'Add-Type -AssemblyName System.Windows.Forms; $f = New-Object System.Windows.Forms.Form; $f.Text = \"Bare\"; $f.FormBorderStyle = \"None\"; $f.Size = New-Object System.Drawing.Size 600, 400; [System.Windows.Forms.Application]::Run($f)' -PassThru
foreach ($t in 1..40) { if ((Window 'Bare') -ne [IntPtr]::Zero) { break }; Start-Sleep -Milliseconds 300 }; Start-Sleep -Seconds 2; $there = (Front) -eq 'Bare' -and (State | Where-Object Title -eq 'Bare').Kind -eq 'Floating'
Loom workspace-2; $gone = -not [System.Windows.Forms.Screen]::PrimaryScreen.Bounds.IntersectsWith((Rect (Window 'Bare'))); Loom workspace-1
Check 'a program that draws its own window has a place too, and goes away with its workspace' ($there -and $gone) "$there $gone $(Front)"
Stop-Process -Id $bare.Id; Start-Sleep -Seconds 1

'habits of Windows'
$shell = New-Object -ComObject Shell.Application; $before = Order
# Not the first: Windows brings back the window that had the keyboard its own way.
Loom focus-first; Loom focus-right
$shell.MinimizeAll(); Start-Sleep -Seconds 2; $gone = @(State).Count; $shell.UndoMinimizeALL(); Start-Sleep -Seconds 3
Check 'everything minimised comes back in order, the keyboard not on the first' ($gone -eq 0 -and (Order) -eq $before) "$gone / $before / $(Order)"
Win-D; $gone = @(State).Count; Win-D
Check 'Win+D twice does the same' ($gone -eq 0 -and (Order) -eq $before) "$gone / $before / $(Order)"
Loom focus-first; Set-Content "$Out\dialog.txt" 1; Start-Sleep -Seconds 2; Loom focus-last; Start-Sleep -Seconds 1; $d = Window 'Dialog of W5'
Check 'a dialog of a window that was out of view is still in sight when that one comes' ($d -ne [IntPtr]::Zero -and [System.Windows.Forms.Screen]::PrimaryScreen.Bounds.IntersectsWith((Rect $d))) "$(Rect $d)"
[void][E2E.W]::PostMessageW($d, 0x10, [IntPtr]::Zero, [IntPtr]::Zero); Start-Sleep -Seconds 1
Loom pause; $free = Alt-Left-Free; Loom pause; Start-Sleep -Seconds 1
Check 'paused it lets go of the shortcuts, and resuming takes them back' ($free -and -not (Alt-Left-Free) -and (Order) -eq $before) "$free $(Alt-Left-Free) / $(Order)"
# Win+D can bring the window you were in back above everything, which it never asked for.
$w = Window (Front); Away-And-Back $w -Pinned
Check 'a window that comes back on top by itself is taken back' ((Order) -eq $before -and -not (On-Top $w)) "$before / $(Order) / on top $(On-Top $w)"
Pin $w -1; Away-And-Back $w
Check 'one that was pinned when it left is left alone' ((On-Top $w) -and @(State).Count -eq 4) "$(Order) / on top $(On-Top $w)"
Pin $w -2; Away-And-Back $w
# With the mouse, and on a window that has been there for a while: nobody is waiting for it to move any more.
Loom focus-first; Start-Sleep -Seconds 5; $w = Rect (Window (Front)); Click ($w.Right - 76) ($w.Top + 15); Start-Sleep -Seconds 2
Check 'the maximise button is full width' ((State | Where-Object Focus).W -gt ([System.Windows.Forms.Screen]::PrimaryScreen.Bounds.Width * 0.9) -and -not (Astray)) (State | Where-Object Focus | Out-String)
Loom wide; Loom fullscreen; $full = (State | Where-Object Focus).Kind; $w = Rect (Window (Front)); Click ($w.Right - 76) ($w.Top + 15); Start-Sleep -Seconds 2
Check 'and in full screen it takes the window back to its column' ($full -eq 'Fullscreen' -and (State | Where-Object Focus).Kind -eq 'Tiled' -and -not (Astray)) "$full / $(State | Where-Object Focus | Out-String)"
$last = Front; [void][E2E.W]::PostMessageW((Window $last), 0x10, [IntPtr]::Zero, [IntPtr]::Zero); Start-Sleep -Seconds 2
Check 'when a window closes the one beside it gets the keyboard' ((Front) -match '^W\d$' -and (Front) -ne $last) (Front)

'islands'
foreach ($c in 'overview', 'search', 'settings') { Loom $c; Start-Sleep -Milliseconds 600; Shot $c; Loom $c }
Check 'they fold again and the window has the keyboard' ((Front) -match '^W\d$' -and (Running) -eq 2) (Front)
function Open { [E2E.W]::IsWindowVisible([E2E.W]::FindWindowW('loomwm', 'loomwm search')) }
Loom clock; Start-Sleep -Milliseconds 600; $was = Open; Click ([System.Windows.Forms.Screen]::PrimaryScreen.Bounds.Width - 101) 486; Start-Sleep -Milliseconds 1200; Shot 'settings-from-clock'
Check 'the button of the settings under the clock opens them' ($was -and (Open) -and (Front) -eq 'loomwm search') "$was $(Open) $(Front)"; Loom settings
Loom search; [System.Windows.Forms.SendKeys]::SendWait('loomwm settings'); Start-Sleep -Milliseconds 600; [System.Windows.Forms.SendKeys]::SendWait('{ENTER}'); Start-Sleep -Milliseconds 1200; Shot 'settings-from-search'
Check 'and so does looking for them' ((Open) -and (Front) -eq 'loomwm search') "$(Open) $(Front)"; if (Open) { [System.Windows.Forms.SendKeys]::SendWait('{ESC}') }; Start-Sleep -Milliseconds 900
$w = @(State | Where-Object Title -match '^W\d$' | Sort-Object X | ForEach-Object Title)
$went = foreach ($to in $w[0], $w[-1], $w[0], $w[-1], $w[0], $w[-1]) { Loom search; [System.Windows.Forms.SendKeys]::SendWait($to); Start-Sleep -Milliseconds 400; [System.Windows.Forms.SendKeys]::SendWait('{ENTER}'); Start-Sleep -Milliseconds 900; "$to=$(Front)" }
Check 'Enter in the search goes to the window, also when it is out of view' (-not ($went | Where-Object { $_ -notmatch '^(.+)=\1$' })) ($went -join ' ')
function Tall { (Rect ([E2E.W]::FindWindowW('loomwm', 'loomwm'))).Height -gt 300 }
$was = Front; [E2E.W]::keybd_event(0x12, 0, 0, [IntPtr]::Zero); Start-Sleep -Milliseconds 1300; $shown = Tall; Shot 'reminder'; [E2E.W]::keybd_event(0x12, 0, 2, [IntPtr]::Zero); Start-Sleep -Milliseconds 1300
Check 'holding Alt shows its shortcuts, and letting go leaves all as it was' ($shown -and -not (Tall) -and (Front) -eq $was) "$shown $(Tall) $was / $(Front)"
# Two fingers on a touchpad: a wheel in pieces, ten for each notch here.
function Fingers([int]$Wheel, [int]$Piece) { foreach ($i in 1..10) { [E2E.W]::mouse_event($Wheel, 0, 0, $Piece, [IntPtr]::Zero); Start-Sleep -Milliseconds 8 }; Start-Sleep -Milliseconds 900; Front }
Loom focus-first; $first = Front; Loom focus-right; $second = Front; Loom focus-first
[void][E2E.W]::SetCursorPos([int]([System.Windows.Forms.Screen]::PrimaryScreen.Bounds.Width / 2), 20); Start-Sleep -Milliseconds 300
$down = Fingers 0x800 -12; $up = Fingers 0x800 12; $right = Fingers 0x1000 12; $left = Fingers 0x1000 -12
Check 'two fingers over the islands go one window at a time' ("$down $up $right $left" -eq "$second $first $second $first") "$down $up $right $left"
Loom search; $other = Start-Process notepad -PassThru; Start-Sleep -Seconds 3
Check 'another program taking the keyboard folds the search' (-not (Open) -and (Front) -ne 'loomwm search') "$(Open) $(Front)"; if (Open) { Loom search }
Stop-Process -Id $other.Id -ErrorAction SilentlyContinue; Start-Sleep -Seconds 1
$mid = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds.Width
Loom welcome; Start-Sleep -Seconds 1; $other = Start-Process notepad -PassThru; Start-Sleep -Seconds 3; $was = "$(Front) $(Open)"; Click ([int]($mid / 2)) 60; Shot 'welcome'
Check 'the welcome waits instead, and a click goes on with it' ($was -notmatch 'loomwm search' -and $was -match 'True' -and (Front) -eq 'loomwm search') "$was / $(Front)"
[System.Windows.Forms.SendKeys]::SendWait('{ESC}'); Stop-Process -Id $other.Id -ErrorAction SilentlyContinue; Start-Sleep -Seconds 1
Click 30 26; Start-Sleep -Milliseconds 900; [System.Windows.Forms.SendKeys]::SendWait('{ESC}'); Start-Sleep -Milliseconds 900
# One move of the pointer, as a touch screen gives: the click still acts on what is under it.
Click ($mid - 78) 26; Start-Sleep -Milliseconds 900
Check 'one click on the clock opens its panel, coming from the mark' ([bool]((& "$Bin\loomc.exe" state) -match '^open clock')) (& "$Bin\loomc.exe" state | Select-String '^open'); if (Open) { Loom clock }
Loom pause; Click ($mid - 78) 26; Start-Sleep -Milliseconds 900; Click ($mid - 101) 486; Start-Sleep -Milliseconds 1200
Check 'paused, the button of the settings under the clock still opens them' ([bool]((& "$Bin\loomc.exe" state) -match '^open settings.*paused')) (& "$Bin\loomc.exe" state | Select-String '^open')
if (Open) { Loom settings }; Loom pause; Start-Sleep -Seconds 1

'anything in any order'
$all = & "$Bin\loomc.exe" list | ForEach-Object { ($_ -split ' ')[0] } | Where-Object { $_ -notin 'quit', 'close', 'pause', 'reload', 'welcome' }
$r = New-Object System.Random 11
foreach ($i in 1..$Random) { & "$Bin\loomc.exe" $all[$r.Next($all.Count)] | Out-Null; Start-Sleep -Milliseconds $r.Next(5, 60) }
foreach ($i in 1..3) { [System.Windows.Forms.SendKeys]::SendWait('{ESC}'); Start-Sleep -Milliseconds 300 }; Loom workspace-1; Start-Sleep -Seconds 2
Check "$Random commands later it is alive and everything is in its place" ((Running) -eq 2 -and -not (Astray)) (Astray | Out-String)

'if it dies'
$main = Get-CimInstance Win32_Process -Filter "Name='loomwm.exe'" | Where-Object { $_.CommandLine -notmatch '--guardian' }
$h = [E2E.W]::OpenProcess(0x1F0FFF, $false, $main.ProcessId); [void][E2E.W]::CreateRemoteThread($h, [IntPtr]::Zero, [IntPtr]::Zero, [IntPtr]1, [IntPtr]::Zero, 0, [IntPtr]::Zero); Start-Sleep -Seconds 5
$again = Get-CimInstance Win32_Process -Filter "Name='loomwm.exe'" | Where-Object { $_.CommandLine -notmatch '--guardian' }
Check 'it is running again after a crash' ($again -and $again.ProcessId -ne $main.ProcessId)
Loom quit; Start-Sleep -Seconds 2
Check 'it leaves nothing running' ((Running) -eq 0)
Check 'and every window where it can be seen' (-not (Out-Of-Sight)) ((Out-Of-Sight) -join ' ')
Check 'and the whole monitor to the others' ([System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea.Top -eq 0)
Shot 'end'
Stop-Process -Id $host_.Id -ErrorAction SilentlyContinue
Copy-Item "$env:LOCALAPPDATA\loomwm\log*.txt" $Out -ErrorAction SilentlyContinue
if ($script:failed) { "$($script:failed) checks failed"; exit 1 } else { 'all good' }
