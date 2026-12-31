# Windows of another program that come and go while drive-front.mjs opens the app.
#
#   passing-program.ps1 [-LockTime <ms>]     one window that closes when it is clicked. Before that it sets how long Windows keeps the front
#                                            from other programs after an input. Only a program that has the front may set that
#   passing-program.ps1 -ComesAndGoes        one short window after the other, until the program is ended
#   passing-program.ps1 -LeavesFor <class>   one window after the other, each of which closes the moment a new window of that class is shown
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
  static readonly HashSet<IntPtr> known = new HashSet<IntPtr>();

  static bool IsNewShown(string className) {
    var isNew = false;
    for (var window = FindWindowEx(IntPtr.Zero, IntPtr.Zero, className, null); window != IntPtr.Zero; window = FindWindowEx(IntPtr.Zero, window, className, null)) {
      if (IsWindowVisible(window) && known.Add(window)) isNew = true;
    }
    return isNew;
  }

  // It asks without a pause, because the moment it waits for is shorter than one.
  public static void CloseWhenShown(IntPtr own, string className) {
    IsNewShown(className);
    var thread = new Thread(() => {
      while (!IsNewShown(className)) Thread.Yield();
      PostMessage(own, 0x0010, IntPtr.Zero, IntPtr.Zero);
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
  $form.Add_Shown({ $form.Activate(); [Passing]::CloseWhenShown($form.Handle, $LeavesFor) })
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
