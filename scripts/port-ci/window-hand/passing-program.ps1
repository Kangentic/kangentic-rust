# A window of another program that comes in front of drive-front.mjs and closes when it is clicked. Before that it sets how long Windows
# keeps the front from other programs after an input. Only a program that has the front may set that.
#
#   passing-program.ps1 -LockTime <ms>
param([Parameter(Mandatory)][int]$LockTime)
Add-Type -AssemblyName System.Windows.Forms
Add-Type -Namespace Native -Name User -MemberDefinition '[DllImport("user32.dll", SetLastError = true)] public static extern bool SystemParametersInfo(uint action, uint number, System.IntPtr value, uint change);'

$form = New-Object System.Windows.Forms.Form
$form.Text = 'a passing program'
$form.StartPosition = 'Manual'
$form.SetBounds(1200, 800, 240, 160)
$form.Add_Click({
  # SPI_SETFOREGROUNDLOCKTIMEOUT. The number stands where a pointer would.
  $isSet = [Native.User]::SystemParametersInfo(0x2001, 0, [System.IntPtr]$LockTime, 0)
  if (-not $isSet) { [Console]::Error.WriteLine("Windows did not take the lock time: error $([System.Runtime.InteropServices.Marshal]::GetLastWin32Error())") }
  $form.Close()
})
[System.Windows.Forms.Application]::Run($form)
