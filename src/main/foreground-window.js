// The active window's rectangle on Windows (#62), with no native build step. Done by running a short
// PowerShell script that calls GetForegroundWindow and GetWindowRect in user32.dll. PowerShell ships
// with Windows, so nothing has to be compiled or installed, and nothing is added to package.json.
//
// The alternatives were weighed and set aside: a koffi addon drags in a native .node file per ABI and
// platform, which is the build step this avoids; the ELECTRON pure-JS libraries do not call user32
// either. The cost of the PowerShell route is a process launch, so the main process asks at most
// every ACTIVE_POLL_MS (not per cursor tick) and only while the setting is on.
//
// Unlike T3 data, this is the window manager's own state, safe to read: the script returns only the
// rectangle, never a title, process or path.
'use strict';
const { execFile } = require('node:child_process');

const SCRIPT = `
$ErrorActionPreference = 'Stop'
$code = @'
using System;
using System.Runtime.InteropServices;
public struct RECT { public int Left, Top, Right, Bottom; }
public class T3PetWin {
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
}
'@
Add-Type -TypeDefinition $code
$h = [T3PetWin]::GetForegroundWindow()
if ($h -eq [IntPtr]::Zero) { Write-Output 'none'; exit }
$r = New-Object RECT
if ([T3PetWin]::GetWindowRect($h, [ref]$r)) {
  Write-Output ("{0},{1},{2},{3}" -f $r.Left, $r.Top, $r.Right, $r.Bottom)
} else {
  Write-Output 'none'
}
`;

// Runs the script and calls back with the rectangle string on stdout (or null on any failure). The
// caller parses it with src/shared/display-follow.js parseRect. Never throws.
function foregroundRect(cb) {
  if (process.platform !== 'win32') { cb(null); return; }
  const opts = { timeout: 4000, windowsHide: true, shell: false };
  try {
    execFile('powershell.exe', ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-Command', SCRIPT], opts, (err, stdout) => {
      if (err) { cb(null); return; }
      const line = String(stdout || '').trim().split(/\r?\n/).pop();
      cb(line || null);
    });
  } catch {
    cb(null);
  }
}

module.exports = { foregroundRect };
