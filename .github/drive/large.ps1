# Uninstalls an app with the large window, the way a person does it.
. $PSScriptRoot\hands.ps1
$W = "ocd-window"
try {
    Install "Notepad++.Notepad++"
    New-Item -ItemType Directory -Force "$env:APPDATA\Notepad++" | Out-Null
    Set-Content "$env:APPDATA\Notepad++\settings.dat" ("x" * 5000)
    Put-Together
    Start-Process .\ocd-window.exe
    Click-On $W "^Start$"
    if (-not (Find-It $W "^\d+ apps" 40)) { throw "the list did not come" }
    Snap "1-apps"
    Tell-Tree $W
    [Windows.Forms.SendKeys]::SendWait("notepad")
    Start-Sleep -Milliseconds 700
    if (-not (Find-It $W "Notepad\+\+" 10)) { throw "the list has no Notepad++" }
    Snap "2-typed"
    Click-On $W "Notepad\+\+"
    Start-Sleep 1
    Snap "3-details-after-1-s"
    Start-Sleep 9
    Snap "4-details-after-10-s"
    Tell-Tree $W
    Click-On $W "^Uninstall$" 5 "Button"
    Start-Sleep 1
    Snap "5-confirm"
    Tell-Tree $W
    $buttons = @(All-In $W | Where-Object { $_.Current.Name -match "^Uninstall$" -and $_.Current.ControlType.ProgrammaticName -match "Button" })
    Say "$($buttons.Count) buttons say Uninstall"
    $r = $buttons[-1].Current.BoundingRectangle
    [Win.Api]::SetCursorPos([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2)) | Out-Null
    Start-Sleep -Milliseconds 150
    [Win.Api]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); [Win.Api]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep 6
    Snap "6-uninstalling"
    if (Find-It $W "still installed" 0) { throw "it did not wait for the uninstaller" }
    # Its own uninstaller asks its own questions.
    foreach ($top in $A::RootElement.FindAll([Windows.Automation.TreeScope]::Children, [Windows.Automation.Condition]::TrueCondition)) {
        try { Say "window '$($top.Current.Name)' of $((Get-Process -Id $top.Current.ProcessId).Name)" } catch { }
    }
    foreach ($n in 1..12) {
        $asks = $null
        $own = $A::RootElement.FindAll([Windows.Automation.TreeScope]::Children, [Windows.Automation.Condition]::TrueCondition) | Where-Object { $_.Current.Name -match "^Notepad\+\+.*Uninstall" } | Select-Object -First 1
        if ($own) {
            $all = $own.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)
            if ($n -eq 1) { foreach ($e in $all) { Say "  $($e.Current.ControlType.ProgrammaticName) '$($e.Current.Name)'" } }
            $asks = $all | Where-Object { $_.Current.Name -match "^&?(Uninstall|Next.*|Yes|Finish|Close|OK)$" -and $_.Current.ClassName -eq "Button" } | Select-Object -First 1
        }
        if ($asks -and $asks.Current.IsEnabled) {
            $r = $asks.Current.BoundingRectangle
            [Win.Api]::SetCursorPos([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2)) | Out-Null
            Start-Sleep -Milliseconds 150
            [Win.Api]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); [Win.Api]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
            Say "answered its uninstaller"
        }
        if (Find-It $W "^Remove \d+" 1 "Button") { break }
    }
    if (-not (Find-It $W "^Remove \d+" 90 "Button")) { throw "no leftovers were shown" }
    Snap "7-review"
    Tell-Tree $W
    Click-On $W "^Remove \d+" 5 "Button"
    if (-not (Find-It $W "^Done$" 60 "Button")) { throw "the removal did not end" }
    Snap "8-done"
    Tell-Tree $W
    $gone = -not (Test-Path "$env:APPDATA\Notepad++")
    Say "its settings are gone: $gone"
    Click-On $W "^Undo$" 5 "Button"
    Start-Sleep 4
    Snap "9-undone"
    $back = Test-Path "$env:APPDATA\Notepad++\settings.dat"
    Say "its settings are back: $back"
    Click-On $W "^History$"
    Start-Sleep 1
    Snap "10-history"
    Tell-Tree $W
    Click-On $W "^Leftovers"
    Start-Sleep 1
    Snap "11-leftovers"
    Click-On $W "^Settings$"
    Start-Sleep 1
    Snap "12-settings"
    Tell-Tree $W
    $ok = $gone -and $back
} catch {
    Say "PROBLEM: $_ $($_.ScriptStackTrace)"
    Snap "problem"
    Tell-Tree $W
    $ok = $false
}
if (-not $ok) { "::warning::The large window needs a look." }
exit 0
