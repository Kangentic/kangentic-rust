# Windows of another program that come and go while drive-front.mjs opens the app.
#
#   passing-program.ps1 [-LockTime <ms>]   one window that closes when it is clicked. Before that it sets how long Windows keeps the front
#                                          from other programs after an input. Only a program that has the front may set that
#   passing-program.ps1 -ComesAndGoes      one short window after the other, until the program is ended
param([int]$LockTime = -1, [switch]$ComesAndGoes)
Add-Type -AssemblyName System.Windows.Forms
Add-Type -Namespace Native -Name User -MemberDefinition '[DllImport("user32.dll", SetLastError = true)] public static extern bool SystemParametersInfo(uint action, uint number, System.IntPtr value, uint change);'

function New-PassingWindow {
  $form = New-Object System.Windows.Forms.Form
  $form.Text = 'a passing program'
  $form.StartPosition = 'Manual'
  $form.SetBounds(1200, 800, 240, 160)
  $form
}

if ($ComesAndGoes) {
  while ($true) {
    $form = New-PassingWindow
    $timer = New-Object System.Windows.Forms.Timer
    $timer.Interval = 150
    $timer.Add_Tick({ $timer.Stop(); $form.Close() })
    $form.Add_Shown({ $form.Activate(); $timer.Start() })
    [void]$form.ShowDialog()
    $form.Dispose()
    Start-Sleep -Milliseconds 100
  }
}

$form = New-PassingWindow
$form.Add_Click({
  if ($LockTime -ge 0) {
    # SPI_SETFOREGROUNDLOCKTIMEOUT. The number stands where a pointer would.
    $isSet = [Native.User]::SystemParametersInfo(0x2001, 0, [System.IntPtr]$LockTime, 0)
    if (-not $isSet) { [Console]::Error.WriteLine("Windows did not take the lock time: error $([System.Runtime.InteropServices.Marshal]::GetLastWin32Error())") }
  }
  $form.Close()
})
[System.Windows.Forms.Application]::Run($form)
