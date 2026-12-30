# A small window of another program, from which window-hand.mjs drags a file or a folder: drag-source.ps1 <path>
param([Parameter(Mandatory)][string]$Path)
Add-Type -AssemblyName System.Windows.Forms
$form = New-Object System.Windows.Forms.Form
$form.Text = 'drag source'
$form.FormBorderStyle = 'None'
$form.StartPosition = 'Manual'
$form.TopMost = $true
$form.SetBounds(20, 20, 120, 60)
$form.Add_MouseDown({
  $files = New-Object System.Collections.Specialized.StringCollection
  [void]$files.Add($Path)
  $data = New-Object System.Windows.Forms.DataObject
  $data.SetFileDropList($files)
  [void]$form.DoDragDrop($data, 'Copy')
})
[System.Windows.Forms.Application]::Run($form)
