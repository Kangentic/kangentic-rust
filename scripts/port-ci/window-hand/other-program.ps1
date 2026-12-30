# A small window of another program in the lower right corner, which has the keyboard while at-a-desk.mjs plays a check.
Add-Type -AssemblyName System.Windows.Forms
$form = New-Object System.Windows.Forms.Form
$form.Text = 'another program'
$form.StartPosition = 'Manual'
$form.SetBounds(1600, 800, 240, 160)
[System.Windows.Forms.Application]::Run($form)
