# The window with a contrast theme of Windows, and with text that grows while it is open.
. $PSScriptRoot\hands.ps1
$W = "ocd-window"
Add-Type -Namespace Win -Name Contrast -MemberDefinition @'
[StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] public struct Info { public uint Size; public uint Flags; public string Scheme; }
[DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "SystemParametersInfoW")] public static extern bool Set(uint what, uint size, ref Info info, uint how);
'@
function Set-Contrast($is_on) {
    $info = New-Object Win.Contrast+Info
    $info.Size = [Runtime.InteropServices.Marshal]::SizeOf($info)
    $info.Flags = [uint32]$(if ($is_on) { 1 } else { 0 })
    $info.Scheme = "High Contrast Black"
    Say "contrast $is_on`: $([Win.Contrast]::Set(0x43, $info.Size, [ref]$info, 3))"
}
$ok = $true
try {
    Put-Together
    Start-Process .\ocd-window.exe
    Click-On $W "^Start$"
    if (-not (Find-It $W "^\d+ apps" 40)) { throw "the list did not come" }
    Snap "1-plain"
    Set-Contrast $true
    Start-Sleep 4
    Snap "2-contrast"
    Click-On $W "^Settings$"
    Start-Sleep 1
    Snap "3-contrast-settings"
    Set-Contrast $false
    Start-Sleep 3
    Snap "4-plain-again"
    New-Item HKCU:\Software\Microsoft\Accessibility -Force | Out-Null
    Set-ItemProperty HKCU:\Software\Microsoft\Accessibility TextScaleFactor 175 -Type DWord
    Get-Process ocd-window | Stop-Process
    Start-Sleep 1
    Start-Process .\ocd-window.exe
    # With large text there is no room for the number of apps.
    if (-not (Find-It $W "^7-Zip" 40)) { throw "the list did not come again" }
    Start-Sleep 1
    Snap "5-text-175"
} catch {
    Say "PROBLEM: $_ $($_.ScriptStackTrace)"
    Snap "problem"
    "::warning::The window needs a look with other settings of Windows."
}
exit 0
