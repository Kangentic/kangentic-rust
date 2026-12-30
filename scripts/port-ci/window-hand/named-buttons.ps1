# The names of the buttons that a screen reader finds in a window: named-buttons.ps1 <the number of the window>
param([Parameter(Mandatory)][long]$Window)
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$root = [System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]$Window)
$isButton = New-Object System.Windows.Automation.PropertyCondition(
  [System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button)
# The page says what is in it only once somebody has asked.
for ($turn = 0; $turn -lt 40; $turn += 1) {
  $names = @($root.FindAll('Descendants', $isButton) | ForEach-Object { $_.Current.Name } | Where-Object { $_ })
  if ($names.Count -gt 5) { break }
  Start-Sleep -Milliseconds 250
}
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
ConvertTo-Json -Compress -InputObject @($names)
