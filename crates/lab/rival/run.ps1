# Lets Uninstalr 3.2 remove apps the way a person would: deep analysis first, then
# everything it ticks by itself. It has no command line, so this uses its window.
# Runs only on GitHub's throw-away machines. $Names: the apps, separated by |
param([string]$Names, [string]$Work)
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') { 'Only on GitHub.'; exit 2 }
. "$PSScriptRoot\window.ps1"
$ErrorActionPreference = 'Continue'
$dir = "$Work\rival"; $exe = "$dir\u.exe"
New-Item -ItemType Directory $dir, shots -Force | Out-Null
foreach ($try in 1..3) { try { Invoke-WebRequest https://uninstalr.com/Uninstalr_Portable.exe -OutFile $exe -UseBasicParsing; break } catch { Start-Sleep 20 } }
if ((Get-FileHash $exe).Hash -ne '137932CECE0FDEA0EFDBE221325DDD57D7ADDAC7FACD3D6587A55F665135F851') { 'RIVAL another file than expected'; exit 3 }
$p = Start-Process $exe -PassThru
$clock = [Diagnostics.Stopwatch]::StartNew()
function Say($t) { "RIVAL $([int]$clock.Elapsed.TotalSeconds) s: $t" }
function Parts { [Win]::List($p.Id) | Where-Object { $_ -notlike '* hidden' } }
function Press-Line($l) {
  $null = $l -match "(-?\d+),(-?\d+) (\d+)x(\d+)$"
  [Win]::Click([int]$Matches[1] + [Math]::Min([int]$Matches[3], 300) / 2, [int]$Matches[2] + [int]$Matches[4] / 2)
}
function At($pattern) {
  $l = Parts | Where-Object { $_ -match $pattern } | Sort-Object { $null = $_ -match ',(-?\d+) \d+x\d+$'; [int]$Matches[1] } | Select-Object -First 1
  if (-not $l) { return $false }
  Press-Line $l; $true
}
function Wait-For($pattern, $most) {
  $end = $clock.Elapsed.TotalSeconds + $most
  while ($clock.Elapsed.TotalSeconds -lt $end) {
    Start-Sleep 2
    if (At "\[Button\] '&?No'") { continue }   # It asks to send data to its maker.
    if (Parts | Where-Object { $_ -match $pattern }) { return $true }
  }
  $false
}
if (-not (Wait-For "'New Software Mon" 900)) { Say 'NO LIST'; Save-Screen 'x-nolist'; exit 4 }
Say 'first list'
if (At "'Perform Deep") { Start-Sleep 6; if (-not (Wait-For "'New Software Mon" 900)) { Say 'NO DEEP LIST'; exit 4 }; Say 'deep list' }
$n = 0
foreach ($name in $Names.Split('|')) {
  $words = @(($name -replace '[^\p{L}\p{N}\. ]', ' ').Split(' ', [StringSplitOptions]::RemoveEmptyEntries) | Where-Object { $_ -notmatch '^\d+\.' })
  $found = $false
  for ($k = $words.Count; $k -ge 1 -and -not $found; $k--) {
    $null = At '\[TEdit\]'; Start-Sleep 1
    [Windows.Forms.SendKeys]::SendWait('^a'); [Windows.Forms.SendKeys]::SendWait(($words[0..($k - 1)] -join ' ')); Start-Sleep 4
    $found = At '\[TAppListVirtualCheckBox\]'
  }
  Start-Sleep 2; $n++; Save-Screen "a-chosen$n"
  Say "looked for '$name', found $found, button $(Parts | Where-Object { $_ -match "'Uninstall" })"
}
if (-not (At "'Uninstall")) { Say 'NOTHING CHOSEN'; exit 5 }
if (-not (Wait-For "'Start Normal" 900)) { Say 'NO PREVIEW'; Save-Screen 'x-nopreview'; exit 6 }
Say 'preview'
# Its box for a silent uninstall is drawn, not a control we can press by name.
[Win]::Click(16, 541); Start-Sleep 2
Save-Screen 'b-preview'
"RIVAL buttons: $(Parts | Where-Object { $_ -match "'Start" })"
$null = At "'Start "; Start-Sleep 3
$null = At "\[Button\] '&?Yes'"; Say 'started'
$end = $clock.Elapsed.TotalSeconds + 600; $shot = 0
while (-not $p.HasExited -and $clock.Elapsed.TotalSeconds -lt $end) {
  Start-Sleep 5
  if (++$shot % 12 -eq 1) { Save-Screen ('c-{0:d3}' -f $shot) }
  # Questions of the app's own uninstaller. It is a person's job to say yes.
  foreach ($q in Get-Process | Where-Object { $_.MainWindowHandle -ne 0 -and $_.Name -notmatch 'powershell|pwsh|explorer|conhost|WindowsTerminal|Runner|SearchHost|StartMenu|TextInput|provjob|cmd' }) {
    $lines = [Win]::List($q.Id) | Where-Object { $_ -notlike '* hidden' }
    if ($lines -match '(?i)(restart|reboot)' -and ($no = $lines | Where-Object { $_ -match "Button\] '&?No" } | Select-Object -First 1)) { Say "no: $no"; Press-Line $no; continue }
    $yes = $lines | Where-Object { $_ -match "Button\] '&?(Yes|OK|Uninstall|Next|Finish|Close|Remove|Continue)" -and $_ -notmatch 'Glyph' } | Select-Object -First 1
    if ($yes) { Say "yes: $($q.Name) $yes"; Press-Line $yes }
  }
}
Say "ended by itself: $($p.HasExited)"
Save-Screen 'd-end'
if (-not $p.HasExited) { $p.Kill() }
Get-ChildItem $dir -Filter *.log | ForEach-Object { "RIVAL log $($_.Name)"; Get-Content $_.FullName }
exit 0
