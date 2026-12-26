. "$PSScriptRoot\window.ps1"
New-Item -ItemType Directory shots, rival -Force | Out-Null
choco install winscp.install -y --no-progress | Select-Object -Last 2
Invoke-WebRequest https://uninstalr.com/Uninstalr_Portable.exe -OutFile rival\u.exe
$p = Start-Process "$PWD\rival\u.exe" -PassThru
function Look($n) { Save-Screen $n; "#### $n"; [Win]::List($p.Id) | Where-Object { $_ -notlike '* hidden' } }
$n = 0
do { Start-Sleep 5; $n += 5; $busy = [Win]::List($p.Id) | Where-Object { $_ -like '*alignWaitImg*' -and $_ -notlike '* hidden' } } while (($busy -or $n -lt 15) -and $n -lt 900)
"scan took $n s"
Look 'a-list'
[Win]::Click(850, 18); Start-Sleep 3; Look 'b-settings'
[Windows.Forms.SendKeys]::SendWait('{ESC}'); Start-Sleep 2; Look 'c-back'
Get-ChildItem rival
