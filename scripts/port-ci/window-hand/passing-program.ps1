# Windows of another program that come and go while drive-front.mjs opens the app.
#
#   passing-program.ps1 [-LockTime <ms>]     one window that closes when it is clicked. Before that it sets how long Windows keeps the front
#                                            from other programs after an input. Only a program that has the front may set that
#   passing-program.ps1 -ComesAndGoes        one short window after the other, until the program is ended
#   passing-program.ps1 -LeavesFor <class>   one window after the other. Each closes shortly before a new window of that class is shown, a
#                                            millisecond earlier each time, and says when that was and who had the front then
param([int]$LockTime = -1, [switch]$ComesAndGoes, [string]$LeavesFor = '')
Add-Type -AssemblyName System.Windows.Forms
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Threading;

public static class Passing {
  [DllImport("user32.dll", SetLastError = true)] public static extern bool SystemParametersInfo(uint action, uint number, IntPtr value, uint change);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string className, string title);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
  [DllImport("user32.dll")] static extern bool PostMessage(IntPtr window, uint message, IntPtr first, IntPtr second);
  [DllImport("user32.dll")] static extern bool IsWindow(IntPtr window);
  [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
  static readonly HashSet<IntPtr> known = new HashSet<IntPtr>();
  // From the moment the window is there until it is shown, as the one before the last took, because every other one is a restart. Below 0
  // before there was one.
  static readonly double[] untilShown = { -1, -1 };
  static int turn = 0;

  static IntPtr NewWindow(string className) {
    var found = IntPtr.Zero;
    for (var window = FindWindowEx(IntPtr.Zero, IntPtr.Zero, className, null); window != IntPtr.Zero; window = FindWindowEx(IntPtr.Zero, window, className, null)) {
      if (known.Add(window)) found = window;
    }
    return found;
  }

  // It asks without a pause, because the moment it waits for is shorter than one.
  public static void CloseBeforeShown(IntPtr own, string className) {
    NewWindow(className);
    var thread = new Thread(() => {
      var window = IntPtr.Zero;
      while (window == IntPtr.Zero) { Thread.Yield(); window = NewWindow(className); }
      var clock = System.Diagnostics.Stopwatch.StartNew();
      Func<double> now = () => clock.Elapsed.TotalMilliseconds;
      double asked = -1, gone = -1, shown = -1;
      var front = GetForegroundWindow();
      var story = "";
      var expected = untilShown[turn % 2];
      var closesAt = expected < 0 ? double.MaxValue : expected - (turn / 2) % 20;
      while (now() < 3000 && (shown < 0 || now() < shown + 300)) {
        if (shown < 0 && IsWindowVisible(window)) shown = now();
        if (asked < 0 && (now() >= closesAt || shown >= 0)) { asked = now(); PostMessage(own, 0x0010, IntPtr.Zero, IntPtr.Zero); }
        if (gone < 0 && !IsWindowVisible(own)) gone = now();
        var inFront = GetForegroundWindow();
        if (inFront != front) {
          front = inFront;
          story += string.Format(", at {0:0.0} {1}", now(), front == IntPtr.Zero ? "nobody" : front == window ? "THE NEW WINDOW" : front == own ? "this one" : "another");
        }
      }
      if (asked < 0) PostMessage(own, 0x0010, IntPtr.Zero, IntPtr.Zero);
      Console.WriteLine("the new window is shown at {0:0.0} ms, this one was asked to close at {1:0.0} and gone at {2:0.0}. In front{3}", shown, asked, gone, story == "" ? " nothing changed" : story);
      if (shown >= 0) untilShown[turn % 2] = shown;
      turn += 1;
    });
    thread.IsBackground = true;
    thread.Start();
  }
}
'@

function New-PassingWindow {
  $form = New-Object System.Windows.Forms.Form
  $form.Text = 'a passing program'
  $form.StartPosition = 'Manual'
  $form.SetBounds(1200, 800, 240, 160)
  $form
}

while ($ComesAndGoes) {
  $form = New-PassingWindow
  $timer = New-Object System.Windows.Forms.Timer
  $timer.Interval = 150
  $timer.Add_Tick({ $timer.Stop(); $form.Close() })
  $form.Add_Shown({ $form.Activate(); $timer.Start() })
  [void]$form.ShowDialog()
  $form.Dispose()
  Start-Sleep -Milliseconds 100
}

while ($LeavesFor) {
  $form = New-PassingWindow
  $form.Add_Shown({ $form.Activate(); [Passing]::CloseBeforeShown($form.Handle, $LeavesFor) })
  [void]$form.ShowDialog()
  $form.Dispose()
  # Long enough to see who has the front now.
  Start-Sleep -Milliseconds 1000
}

$form = New-PassingWindow
$form.Add_Click({
  if ($LockTime -ge 0) {
    # SPI_SETFOREGROUNDLOCKTIMEOUT. The number stands where a pointer would.
    $isSet = [Passing]::SystemParametersInfo(0x2001, 0, [System.IntPtr]$LockTime, 0)
    if (-not $isSet) { [Console]::Error.WriteLine("Windows did not take the lock time: error $([System.Runtime.InteropServices.Marshal]::GetLastWin32Error())") }
  }
  $form.Close()
})
[System.Windows.Forms.Application]::Run($form)
