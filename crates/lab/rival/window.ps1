# Helpers to see and use another program's window on a throw-away machine.
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms, System.Drawing
Add-Type @'
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public static class Win {
  public delegate bool Each(IntPtr h, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] public struct Rect { public int L, T, R, B; }
  [DllImport("user32.dll")] static extern bool EnumWindows(Each e, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr p, Each e, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint id);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out Rect r);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, int d, IntPtr e);
  public static void Click(int x, int y) { SetCursorPos(x, y); System.Threading.Thread.Sleep(200); mouse_event(2,0,0,0,IntPtr.Zero); System.Threading.Thread.Sleep(60); mouse_event(4,0,0,0,IntPtr.Zero); }
  static string Line(IntPtr h, string pad) {
    var t = new StringBuilder(300); var c = new StringBuilder(200); Rect r;
    GetWindowText(h, t, 300); GetClassName(h, c, 200); GetWindowRect(h, out r);
    return pad + h + " [" + c + "] '" + t + "' " + r.L + "," + r.T + " " + (r.R-r.L) + "x" + (r.B-r.T) + (IsWindowVisible(h) ? "" : " hidden");
  }
  public static List<string> List(int pid) {
    var o = new List<string>();
    EnumWindows((h, l) => { uint id; GetWindowThreadProcessId(h, out id);
      if (id == pid) { o.Add(Line(h, "")); EnumChildWindows(h, (k, m) => { o.Add(Line(k, "   ")); return true; }, IntPtr.Zero); } return true; }, IntPtr.Zero);
    return o;
  }
}
'@
function Save-Screen($name) {
  $b = [Windows.Forms.SystemInformation]::VirtualScreen
  $i = New-Object Drawing.Bitmap $b.Width, $b.Height
  $g = [Drawing.Graphics]::FromImage($i); $g.CopyFromScreen($b.Location, [Drawing.Point]::Empty, $b.Size)
  $i.Save("$PWD\shots\$name.png"); $g.Dispose(); $i.Dispose()
}
function Show-Tree($id) {
  $root = [Windows.Automation.AutomationElement]::RootElement
  $c = New-Object Windows.Automation.PropertyCondition([Windows.Automation.AutomationElement]::ProcessIdProperty, $id)
  foreach ($e in $root.FindAll('Children', $c)) {
    foreach ($x in $e.FindAll('Subtree', [Windows.Automation.Condition]::TrueCondition)) {
      "UIA $($x.Current.ControlType.ProgrammaticName) '$($x.Current.Name)' $($x.Current.BoundingRectangle)"
    }
  }
}
