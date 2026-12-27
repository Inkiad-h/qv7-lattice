# Somebody uninstalls an app without OCD. The small window must come by itself.
. $PSScriptRoot\hands.ps1
$notes = "$env:LOCALAPPDATA\OCD\catcher.log"
try {
    Install "WinMerge.WinMerge"
    New-Item -ItemType Directory -Force "$env:APPDATA\WinMerge" | Out-Null
    Set-Content "$env:APPDATA\WinMerge\settings.dat" ("x" * 5000)
    Put-Together
    Start-Process .\ocd-window.exe
    Find-It "ocd-window" "^Start$" 30 | Out-Null
    Snap "1-welcome"
    Tell-Tree "ocd-window"
    Click-On "ocd-window" "^Start$"
    Wait-Until "the catcher runs" 20 { Get-Process ocd-catcher -ErrorAction SilentlyContinue }
    Find-It "ocd-window" "WinMerge" 30 | Out-Null
    Snap "2-apps"
    (Windows-Of "ocd-window")[0].GetCurrentPattern([Windows.Automation.WindowPattern]::Pattern).Close()
    Wait-Until "the window is closed" 10 { -not (Get-Process ocd-window -ErrorAction SilentlyContinue) }
    Wait-Until "everything is noted" 120 { (Get-Content $notes -ErrorAction SilentlyContinue) -match "saved records" }
    $own = Get-ChildItem "$env:LOCALAPPDATA\Programs\WinMerge\unins*.exe", "C:\Program Files\WinMerge\unins*.exe" -ErrorAction SilentlyContinue | Select-Object -First 1
    Start-Process $own.FullName "/VERYSILENT /SUPPRESSMSGBOXES" -Wait
    Say "its own uninstaller has ended"
    Wait-Until "the small window came" 150 { @(Windows-Of "ocd-window").Count -gt 0 }
    Find-It "ocd-window" "^Remove " 20 | Out-Null
    Start-Sleep 1
    Snap "3-ask"
    Tell-Tree "ocd-window"
    Click-On "ocd-window" "^Remove "
    if (-not (Find-It "ocd-window" "^Done$" 90 "Button")) { throw "the removal did not end" }
    Snap "4-done"
    Tell-Tree "ocd-window"
    Say "its settings are gone: $(-not (Test-Path "$env:APPDATA\WinMerge"))"
    [Win.Api]::SetCursorPos(300, 800) | Out-Null # It stays while the pointer is on it.
    Wait-Until "the small window closed by itself" 30 { -not (Get-Process ocd-window -ErrorAction SilentlyContinue) }
    $ok = -not (Test-Path "$env:APPDATA\WinMerge")
} catch {
    Say "PROBLEM: $_ $($_.ScriptStackTrace)"
    Snap "problem"
    $ok = $false
}
Get-Content $notes -ErrorAction SilentlyContinue
if (-not $ok) { "::warning::The small window needs a look." }
exit 0
