<# Test helper: left-click (or drag) at window-relative coordinates of a process's main window. #>
param([string]$Process = 'TracePix', [int]$X, [int]$Y, [int]$ToX = -1)
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class M {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr e);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
"@
[M]::SetProcessDPIAware() | Out-Null
$p = Get-Process -Name $Process | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
$r = New-Object M+RECT; [M]::GetWindowRect($p.MainWindowHandle, [ref]$r) | Out-Null
[M]::SetForegroundWindow($p.MainWindowHandle) | Out-Null; Start-Sleep -Milliseconds 150
[M]::SetCursorPos($r.L + $X, $r.T + $Y) | Out-Null; Start-Sleep -Milliseconds 80
[M]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
if ($ToX -ge 0) {
  for ($i = 1; $i -le 10; $i++) { [M]::SetCursorPos($r.L + $X + ($ToX - $X) * $i / 10, $r.T + $Y) | Out-Null; Start-Sleep -Milliseconds 30 }
}
Start-Sleep -Milliseconds 60
[M]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
# park the cursor outside the window so hover states don't show in screenshots
Start-Sleep -Milliseconds 100; [M]::SetCursorPos($r.R + 40, $r.B + 40) | Out-Null
