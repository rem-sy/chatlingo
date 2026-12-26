param([Parameter(Mandatory)][string]$ReadyFile)

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'The synthetic screen is restricted to a disposable GitHub-hosted runner.'
}
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;

public static class QuickbarHotkeyProbe
{
    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool RegisterHotKey(IntPtr window, int id, uint modifiers, uint key);

    [DllImport("user32.dll")]
    public static extern bool UnregisterHotKey(IntPtr window, int id);
}
"@
if ([QuickbarHotkeyProbe]::RegisterHotKey([IntPtr]::Zero, 1, 5, 0x78)) {
    [void][QuickbarHotkeyProbe]::UnregisterHotKey([IntPtr]::Zero, 1)
    throw 'The upgraded application did not register the synthetic Alt+Shift+F9 shortcut.'
}
if ([Runtime.InteropServices.Marshal]::GetLastWin32Error() -ne 1409) {
    throw 'The global shortcut registration could not be verified.'
}

Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
$form = New-Object Windows.Forms.Form
try {
    $form.FormBorderStyle = 'None'
    $form.StartPosition = 'Manual'
    $form.Bounds = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $form.TopMost = $true
    $form.BackColor = [Drawing.Color]::White
    $label = New-Object Windows.Forms.Label
    $label.Text = 'SYNTHETIC OCR SCREEN'
    $label.TextAlign = 'MiddleCenter'
    $label.ForeColor = [Drawing.Color]::Black
    $label.Font = New-Object Drawing.Font 'Segoe UI', 40
    $label.Dock = 'Fill'
    $form.Controls.Add($label)
    $form.Add_Shown({
        $form.Refresh()
        [IO.File]::WriteAllText($ReadyFile, 'ready')
    })
    [void]$form.ShowDialog()
} finally {
    $form.Dispose()
}
