. "$PSScriptRoot\window.ps1"
New-Item -ItemType Directory shots, rival -Force | Out-Null
choco install winscp.install -y --no-progress | Select-Object -Last 2
Remove-Item C:\ProgramData\chocolatey\lib\winscp* -Recurse -Force
Invoke-WebRequest https://uninstalr.com/Uninstalr_Portable.exe -OutFile rival\u.exe
$p = Start-Process "$PWD\rival\u.exe" -PassThru
function Look($n) { Save-Screen $n; "#### $n"; Parts }
function Parts { [Win]::List($p.Id) | Where-Object { $_ -notlike '* hidden' } }
function Press($like) {
  $l = Parts | Where-Object { $_ -match "'(&?)$like" } | Select-Object -First 1
  if (-not $l) { return $false }
  $null = $l -match "(-?\d+),(-?\d+) (\d+)x(\d+)$"
  [Win]::Click([int]$Matches[1] + [int]$Matches[3] / 2, [int]$Matches[2] + [int]$Matches[4] / 2)
  $true
}
function Wait-List($most) {
  $n = 0
  do { Start-Sleep 3; $n += 3; if (Press 'No''') { "said no at $n s" }; $list = Parts | Where-Object { $_ -like '*Perform Deep*' } } while (-not $list -and $n -lt $most)
  "list after $n s"
}
Wait-List 600
Press 'Perform Deep'; Start-Sleep 4; Look 'a-deep'
Wait-List 900; Look 'b-deeplist'
[Win]::Click(650, 222); Start-Sleep 1; [Windows.Forms.SendKeys]::SendWait('winscp'); Start-Sleep 4; Look 'c-search'
[Win]::Click(27, 297); Start-Sleep 2; Look 'd-ticked'
Press 'Uninstall \.\.\.'
foreach ($i in 1..4) { Start-Sleep 12; Look "e-$i" }
