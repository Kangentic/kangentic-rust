# What a screen reader finds in a window, in a list of names: page-by-names.ps1 <the number of the window> [-Press <the name of a button>]
# With a name it presses that button and says nothing.
param([Parameter(Mandatory)][long]$Window, [string]$Press)
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$root = [System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]$Window)
$all = [System.Windows.Automation.Condition]::TrueCondition
$ofButton = [System.Windows.Automation.ControlType]::Button
# The page says what is in it only once somebody has asked.
for ($turn = 0; $turn -lt 40; $turn += 1) {
  $found = @($root.FindAll('Descendants', $all) | Where-Object { $_.Current.Name })
  if ($found.Count -gt 20) { break }
  Start-Sleep -Milliseconds 250
}
if ($Press) {
  $button = $found | Where-Object { $_.Current.Name -eq $Press -and $_.Current.ControlType -eq $ofButton } | Select-Object -First 1
  if (-not $button) { throw "no button is called $Press" }
  $button.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
  exit 0
}
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
ConvertTo-Json -Compress -InputObject @($found | ForEach-Object { $_.Current.Name })
