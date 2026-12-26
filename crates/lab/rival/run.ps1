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
# Not as output, or it would become part of what a function returns.
function Say($t) { Write-Host "RIVAL $([int]$clock.Elapsed.TotalSeconds) s: $t" }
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
$asked = 0
function Wait-For($pattern, $most, $answer = 'No') {
  $end = $clock.Elapsed.TotalSeconds + $most
  while ($clock.Elapsed.TotalSeconds -lt $end) {
    Start-Sleep 2
    if (Parts | Where-Object { $_ -match "\[Button\] '&?No'" }) {
      # While listing it asks to send data to its maker. Later it warns of apps that
      # belong together, and asks whether to go on.
      $script:asked++; Save-Screen "q-$asked"
      Say "asked: $((Parts | Where-Object { $_ -match '\[(Static|#32770)\]' }) -join ' / '), answered $answer"
      $null = At "\[Button\] '&?$answer'"; continue
    }
    if (Parts | Where-Object { $_ -match $pattern }) { return $true }
  }
  $false
}
if (-not (Wait-For "'New Software Mon" 900)) { Say 'NO LIST'; Save-Screen 'x-nolist'; exit 4 }
Say 'first list'
if (At "'Perform Deep") { Start-Sleep 6; if (-not (Wait-For "'New Software Mon" 900)) { Say 'NO DEEP LIST'; exit 4 }; Say 'deep list' }
$n = 0; $chosen = 0
function Type-In($t) { [Windows.Forms.SendKeys]::SendWait(($t -replace '[+^%~(){}\[\]]', '{$0}')) }
function Rows { @(Parts | Where-Object { $_ -match '\[TAppListVirtualCheckBox\]' } | Sort-Object { $null = $_ -match ',(-?\d+) \d+x\d+$'; [int]$Matches[1] }) }
function Search-For($t) {
  $null = At '\[TEdit\]'; Start-Sleep 1
  [Windows.Forms.SendKeys]::SendWait('{END}{BACKSPACE 90}'); Start-Sleep 1
  Type-In $t; Start-Sleep 4
}
foreach ($name in $Names.Split('|')) {
  # Its list can show another name than Windows does. So from the end, word by word, less.
  # Never Ctrl+A here: that ticks every app in its list.
  $typed = $name; Search-For $typed
  while ((Rows).Count -eq 0 -and $typed.Contains(' ')) { $typed = $typed.Substring(0, $typed.LastIndexOf(' ')); Search-For $typed }
  if ((Rows).Count -ne 1) {
    # One word of the name can say it better than its beginning, as in "Oracle VirtualBox".
    foreach ($word in $name.Split(' ') | Where-Object { $_.Length -gt 3 -and $_ -notmatch '^[\d(]' }) {
      Search-For $word
      if ((Rows).Count -eq 1) { $typed = $word; break }
    }
    if ((Rows).Count -ne 1) { Search-For $typed }
  }
  $found = At '\[TAppListVirtualCheckBox\]'
  Start-Sleep 2
  # Another app with a longer name can stand above it.
  $boxes = Rows
  for ($k = 1; $found -and $chosen -eq 0 -and $k -lt $boxes.Count; $k++) {
    $button = Parts | Where-Object { $_ -match "'Uninstall (.+?) \.\.\.'" } | Select-Object -First 1
    if ($button -match "'Uninstall (.+?) \.\.\.'" -and $name.StartsWith($Matches[1], 'OrdinalIgnoreCase')) { break }
    Say "not this one: $button"
    Press-Line $boxes[$k - 1]; Start-Sleep 2; Press-Line $boxes[$k]; Start-Sleep 2
  }
  $n++; $chosen += [int]$found; Save-Screen "a-chosen$n"
  $button = Parts | Where-Object { $_ -match "'Uninstall " } | Select-Object -First 1
  Say "looked for '$name' as '$typed', found $found, button $button"
  Search-For ''
}
$first = [regex]::Escape($Names.Split('|')[0].Split(' ')[0])
if ($chosen -eq 0 -or ($chosen -eq 1 -and $button -notmatch "'Uninstall ($first|one app|.*$([regex]::Escape($typed)))") -or ($chosen -gt 1 -and $button -notmatch "'Uninstall $chosen ")) {
  Say 'WRONG CHOICE'
  # Does it hide the app among the kinds it does not show?
  [Win]::Click(116, 171); Start-Sleep 3; Save-Screen 'x-kinds'
  exit 5
}
$null = At "'Uninstall "
if (-not (Wait-For "'Start Normal" 600 'Yes')) { Say 'NO PREVIEW'; Save-Screen 'x-nopreview'; exit 6 }
Say 'preview'
# Its box for a silent uninstall is drawn, not a control we can press by name.
# It also doubts whoever reads its list in less than four seconds.
[Win]::Click(16, 541); Start-Sleep 8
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
    if ($q.Id -ne $p.Id -and $lines -match '(?i)(restart|reboot)' -and ($no = $lines | Where-Object { $_ -match "Button\] '&?No" } | Select-Object -First 1)) { Say "no: $no"; Press-Line $no; continue }
    $yes = $lines | Where-Object { $_ -match "Button\] '&?(Yes|OK|Uninstall|Next|Finish|Close|Remove|Continue)" -and $_ -notmatch 'Glyph' } | Select-Object -First 1
    if ($yes) { Say "yes: $($q.Name) $yes"; Press-Line $yes }
  }
}
Say "ended by itself: $($p.HasExited)"
Save-Screen 'd-end'
if (-not $p.HasExited) { $p.Kill() }
Get-ChildItem $dir -Filter *.log | ForEach-Object { "RIVAL log $($_.Name)"; Get-Content $_.FullName }
exit 0
