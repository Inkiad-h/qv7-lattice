# Eyes and hands for a real window: finds things by the name that a screen reader
# says, clicks on them with the pointer, and takes pictures of the screen.
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms, System.Drawing
Add-Type -Namespace Win -Name Api -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint x, uint y, uint data, System.UIntPtr more);
[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
'@
[Win.Api]::SetProcessDPIAware() | Out-Null
$A = [Windows.Automation.AutomationElement]
$script:Shots = "$env:GITHUB_WORKSPACE\pictures"
New-Item -ItemType Directory -Force $script:Shots | Out-Null
$script:Clock = [Diagnostics.Stopwatch]::StartNew()

function Say($text) { Write-Host ("{0,6:n1} s  {1}" -f $script:Clock.Elapsed.TotalSeconds, $text) }

function Snap($name) {
    $b = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $picture = New-Object Drawing.Bitmap $b.Width, $b.Height
    $g = [Drawing.Graphics]::FromImage($picture)
    $g.CopyFromScreen(0, 0, 0, 0, $picture.Size)
    $picture.Save("$script:Shots\$name.png")
    $g.Dispose(); $picture.Dispose()
    Say "picture $name"
}

# The windows of a program, by the name of its process.
function Windows-Of($process) {
    $ids = @(Get-Process $process -ErrorAction SilentlyContinue | ForEach-Object Id)
    $all = $A::RootElement.FindAll([Windows.Automation.TreeScope]::Children, [Windows.Automation.Condition]::TrueCondition)
    @($all | Where-Object { $ids -contains $_.Current.ProcessId })
}

function All-In($process) {
    foreach ($w in Windows-Of $process) {
        $w
        $w.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)
    }
}

function Tell-Tree($process) {
    foreach ($e in All-In $process) {
        try {
            $c = $e.Current; $r = $c.BoundingRectangle
            if ($c.Name -or $c.ControlType.ProgrammaticName -notmatch "Group|Pane|Custom") {
                Write-Host ("      {0} | {1} | {2:n0},{3:n0} {4:n0}x{5:n0}{6}" -f $c.ControlType.ProgrammaticName.Replace("ControlType.", ""), $c.Name, $r.X, $r.Y, $r.Width, $r.Height, $(if ($c.IsEnabled) { "" } else { " off" }))
            }
        } catch { }
    }
}

# Waits for something whose name fits. Nothing when it does not come.
function Find-It($process, $pattern, $seconds = 30, $kind = "") {
    $end = $script:Clock.Elapsed.TotalSeconds + $seconds
    do {
        foreach ($e in All-In $process) {
            try {
                if ($e.Current.Name -match $pattern -and $e.Current.ControlType.ProgrammaticName -match $kind -and -not $e.Current.BoundingRectangle.IsEmpty) { return $e }
            } catch { }
        }
        Start-Sleep -Milliseconds 200
    } while ($script:Clock.Elapsed.TotalSeconds -lt $end)
    $null
}

function Click-On($process, $pattern, $seconds = 30, $kind = "") {
    $e = Find-It $process $pattern $seconds $kind
    if (-not $e) {
        Say "NOT FOUND: $pattern"
        Tell-Tree $process
        Snap "missing"
        throw "nothing is named $pattern"
    }
    $r = $e.Current.BoundingRectangle
    [Win.Api]::SetCursorPos([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2)) | Out-Null
    Start-Sleep -Milliseconds 150
    [Win.Api]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 40
    [Win.Api]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
    Say "clicked $($e.Current.Name)"
}

function Wait-Until($what, $seconds, [scriptblock]$is) {
    $end = $script:Clock.Elapsed.TotalSeconds + $seconds
    while (-not (& $is)) {
        if ($script:Clock.Elapsed.TotalSeconds -gt $end) { Snap "waiting"; throw "waited $seconds s for: $what" }
        Start-Sleep -Milliseconds 200
    }
    Say $what
}

function Install($id) {
    winget install --exact --id $id --accept-source-agreements --accept-package-agreements --disable-interactivity --silent | Select-Object -Last 1 | Write-Host
    Say "installed $id"
}

# The programs beside each other, as after an installation.
function Put-Together {
    New-Item -ItemType Directory -Force C:\OCD-test | Out-Null
    Copy-Item "$env:GITHUB_WORKSPACE\target\debug\ocd-*.exe", "$env:GITHUB_WORKSPACE\target\debug\*.winmd" C:\OCD-test
    Set-Location C:\OCD-test
}
