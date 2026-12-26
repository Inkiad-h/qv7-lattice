. "$PSScriptRoot\window.ps1"
New-Item -ItemType Directory shots -Force | Out-Null
choco install winscp.install -y --no-progress | Select-Object -Last 3
New-Item -ItemType Directory rival -Force | Out-Null
Invoke-WebRequest https://uninstalr.com/Uninstalr_Portable.exe -OutFile rival\u.exe
Get-FileHash rival\u.exe | ForEach-Object Hash
$s = Get-AuthenticodeSignature rival\u.exe; "$($s.Status) $($s.SignerCertificate.Subject)"
(Get-Item rival\u.exe).VersionInfo | Format-List FileVersion, ProductName
$p = Start-Process "$PWD\rival\u.exe" -PassThru
foreach ($t in 5, 20, 45, 80) {
  while (((Get-Date) - $p.StartTime).TotalSeconds -lt $t) { Start-Sleep 1 }
  Save-Screen "t$t"
}
"exited: $($p.HasExited)"
Get-Process | Where-Object { $_.Path -like '*rival*' } | ForEach-Object { "== $($_.Id) $($_.Path)"; [Win]::List($_.Id); Show-Tree $_.Id | Select-Object -First 200 }
Get-ChildItem rival
