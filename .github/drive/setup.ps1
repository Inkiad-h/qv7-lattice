# Installs OCD, uses it for a moment, and uninstalls it. Nothing may stay.
. $PSScriptRoot\hands.ps1
$W = "ocd-window"
$places = "$env:ProgramFiles\OCD", "$env:LOCALAPPDATA\OCD", "$env:ProgramData\OCD", "$env:ProgramData\Microsoft\Windows\Start Menu\Programs\OCD.lnk"
$bad = 0
# Start-Process -Wait also waits for programs that it has started, and the catcher
# that the installer starts again stays.
function Run-It($program, $words) {
    $one = [Diagnostics.Process]::Start((Resolve-Path $program).Path, $words)
    if (-not $one.WaitForExit(120000)) { Snap "hangs"; throw "$program does not end" }
    Say "$(Split-Path $program -Leaf) ended with $($one.ExitCode)"
}
function Check($what, $is) { if ($is) { Say "ok: $what" } else { Say "WRONG: $what"; $script:bad++ } }
try {
    Run-It out\ocd-setup.exe "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /LOG=$PWD\install.log"
    Check "it is installed" (Test-Path "$env:ProgramFiles\OCD\ocd-window.exe")
    Check "it is in the Start menu" (Test-Path $places[3])
    $own = Get-ItemProperty HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\* | Where-Object DisplayName -eq "OCD"
    Say "$($own.DisplayName) | $($own.DisplayVersion) | $($own.DisplayIcon) | $($own.EstimatedSize) KB"
    $since = $script:Clock.Elapsed.TotalSeconds
    Start-Process "$env:ProgramFiles\OCD\ocd-window.exe"
    Click-On $W "^Start$"
    Check "the catcher runs" (Find-It $W "^Apps$" 20)
    Start-Sleep 3
    Snap "1-apps"
    Get-Process ocd-* | ForEach-Object { Say "$($_.Name): $([int]($_.WorkingSet64 / 1MB)) MB, private $([int]($_.PrivateMemorySize64 / 1MB)) MB, $([math]::Round($_.TotalProcessorTime.TotalSeconds, 1)) s of processor time" }
    # An update while everything is open.
    Run-It out\ocd-setup.exe "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART"
    Start-Sleep 2
    Check "the catcher goes on after an update" (Get-Process ocd-catcher -ErrorAction SilentlyContinue)
    # The window is open, and the background program notes the apps right now.
    Start-Process "$env:ProgramFiles\OCD\ocd-window.exe"
    Find-It $W "^Apps$" 20 | Out-Null
    Run-It "$env:ProgramFiles\OCD\unins000.exe" "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART"
    Wait-Until "its uninstaller is done" 30 { -not (Get-Process _iu* -ErrorAction SilentlyContinue) }
    Start-Sleep 1
    Check "nothing runs any more" (-not (Get-Process ocd-* -ErrorAction SilentlyContinue))
    foreach ($p in $places) { Check "$p is gone" (-not (Test-Path $p)) }
    Check "it does not start with Windows any more" (-not (Get-ItemProperty HKCU:\Software\Microsoft\Windows\CurrentVersion\Run).OCD)
    foreach ($root in "HKCU\Software", "HKLM\SOFTWARE\Microsoft\Windows", "HKLM\SOFTWARE\Classes") {
        $key = ""
        foreach ($line in (reg query $root /s /f "ocd-window" 2>$null)) { if ($line -match "^HKEY") { $key = $line } elseif ($line -match "ocd-window") { Say "other trace: $key | $($line.Trim())" } }
    }
    # The copy without an installer, and what happens when its folder is moved.
    $run = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
    Expand-Archive out\ocd-portable.zip C:\Tools\OCD
    Start-Process C:\Tools\OCD\ocd-window.exe
    Click-On $W "^Start$"
    Check "the portable copy opens" (Find-It $W "^Apps$" 20)
    Wait-Until "the portable catcher runs" 20 { Get-Process ocd-catcher -ErrorAction SilentlyContinue }
    Check "it starts from its folder" ((Get-ItemProperty $run).OCD -eq '"C:\Tools\OCD\ocd-catcher.exe"')
    Get-Process ocd-* | Stop-Process -Force
    Start-Sleep 1
    Move-Item C:\Tools\OCD C:\Tools\Moved
    Start-Process C:\Tools\Moved\ocd-window.exe
    Check "it opens after it was moved" (Find-It $W "^Apps$" 20)
    Wait-Until "the moved catcher runs" 20 { Get-Process ocd-catcher -ErrorAction SilentlyContinue }
    Check "it starts from its new folder" ((Get-ItemProperty $run).OCD -eq '"C:\Tools\Moved\ocd-catcher.exe"')
    Snap "2-portable"
} catch {
    Say "PROBLEM: $_ $($_.ScriptStackTrace)"
    Snap "problem"
    $bad++
}
if ($bad) { "::error::$bad things are wrong"; exit 1 }
exit 0
