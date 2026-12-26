. "$PSScriptRoot\window.ps1"
New-Item -ItemType Directory shots, rival -Force | Out-Null
choco install winscp.install -y --no-progress | Select-Object -Last 2
Remove-Item C:\ProgramData\chocolatey\lib\winscp* -Recurse -Force
Invoke-WebRequest https://uninstalr.com/Uninstalr_Portable.exe -OutFile rival\u.exe
$p = Start-Process "$PWD\rival\u.exe" -PassThru
function Parts { [Win]::List($p.Id) | Where-Object { $_ -notlike '* hidden' } }
function Look($n) { Save-Screen $n; "#### $n"; Parts }
function At($pattern) {
  $l = Parts | Where-Object { $_ -match $pattern } | Select-Object -First 1
  if (-not $l) { return $false }
  $null = $l -match "(-?\d+),(-?\d+) (\d+)x(\d+)$"
  [Win]::Click([int]$Matches[1] + [Math]::Min([int]$Matches[3], 300) / 2, [int]$Matches[2] + [int]$Matches[4] / 2)
  $true
}
function Wait-List($most) {
  $n = 0
  do {
    Start-Sleep 3; $n += 3
    if (At "\[Button\] '&?No'") { "said no at $n s" }
    $list = Parts | Where-Object { $_ -like '*New Software Mon*' }
  } while (-not $list -and $n -lt $most)
  "list after $n s"
}
Wait-List 600
At "'Perform Deep"; Start-Sleep 6
Wait-List 600
At '\[TEdit\]'; Start-Sleep 1; [Windows.Forms.SendKeys]::SendWait('winscp'); Start-Sleep 4
At '\[TAppListVirtualCheckBox\]'; Start-Sleep 2; Look 'd-ticked'
"started: $(At "'Uninstall WinSCP")"
foreach ($i in 1..3) { Start-Sleep 8; Look "e-$i" }
foreach ($i in 1..6) {
  $b = Parts | Where-Object { $_ -match "(Button|GlyphButton)\] '&?(Uninstall|Yes|Start|Continue|Next|Proceed|OK|Confirm|Remove)" } | Select-Object -First 1
  "pressing $b"
  if ($b -match "('.+?')") { At ([regex]::Escape($Matches[1])) }
  Start-Sleep 15; Look "f-$i"
}
Start-Sleep 40; Look 'g-end'
Get-ChildItem 'C:\Program Files (x86)\WinSCP' -ErrorAction SilentlyContinue | Select-Object -First 5
