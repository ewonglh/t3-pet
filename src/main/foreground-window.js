// The active window's rectangle on Windows (#62), with no native build step. Done in PowerShell that
// calls GetForegroundWindow and GetWindowRect in user32.dll. PowerShell ships with Windows, so
// nothing has to be compiled or installed, and nothing is added to package.json.
//
// The alternatives were weighed and set aside: a koffi addon drags in a native .node file per ABI and
// platform, which is the build step this avoids; the ELECTRON pure-JS libraries do not call user32
// either.
//
// Since #156 the script is not run once a poll. A launch of powershell.exe that compiles the C# with
// csc.exe costs about 0.7 CPU seconds (docs/performance.md), which at 80 polls a minute is about a
// core; a long-lived helper costs about 1.5% of one. So one helper is started on first use, compiles
// once, and answers one line per line on its stdin (src/main/foreground-helper.js holds the loop, the
// one-request-at-a-time rule and the restart back-off). If it dies or cannot start, the one-shot
// execFile below still answers, so the pet keeps following.
//
// Unlike T3 data, this is the window manager's own state, safe to read: the script returns only the
// rectangle, never a title, process or path.
'use strict';
const { execFile, spawn } = require('node:child_process');
const { createForegroundReader } = require('./foreground-helper');

// The user32 wrapper, compiled once by the long-lived helper. Reads the rectangle only.
const DEFINE = `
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
`;

// The one-shot: the behaviour before #156, kept as the fallback. A launch and a compile, then one
// answer. Kept as one literal, C# included, because scripts/measure-foreground-poll.ps1 reads it out
// of this file by that name to time a poll.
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

// The helper: compile once, then a rectangle per line read on stdin. Console.Out with an explicit
// Flush, because stdout is a pipe here and PowerShell buffers it; Console.In because Read-Host and
// the pipeline would echo. End of stdin ends the loop, so the helper exits when the app closes it.
const HELPER_SCRIPT = `
$ErrorActionPreference = 'Stop'
${DEFINE}
$out = [Console]::Out
$in = [Console]::In
while ($null -ne ($line = $in.ReadLine())) {
  $h = [T3PetWin]::GetForegroundWindow()
  if ($h -eq [IntPtr]::Zero) { $out.WriteLine('none'); $out.Flush(); continue }
  $r = New-Object RECT
  if ([T3PetWin]::GetWindowRect($h, [ref]$r)) {
    $out.WriteLine(("{0},{1},{2},{3}" -f $r.Left, $r.Top, $r.Right, $r.Bottom))
  } else {
    $out.WriteLine('none')
  }
  $out.Flush()
}
`;

// One launch, one answer. Calls back with the rectangle line, or null on any failure. Never throws.
function oneShot(cb) {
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

// Starts the long-lived helper. -EncodedCommand is base64 of the UTF-16LE script, so no shell
// quoting is involved. stderr is ignored: a module progress record there is not a failure.
function spawnHelper() {
  const encoded = Buffer.from(HELPER_SCRIPT, 'utf16le').toString('base64');
  return spawn('powershell.exe', ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-EncodedCommand', encoded], {
    windowsHide: true,
    stdio: ['pipe', 'pipe', 'ignore'],
  });
}

// The process behind foregroundRect: one reader, made on first use. Requiring this file starts
// nothing; the helper starts on the first read.
let reader = null;
function getReader() {
  if (!reader) reader = createForegroundReader({ spawn: spawnHelper, oneShot });
  return reader;
}

// Reads the foreground rectangle and calls back cb(line): the line, or null on any failure. The
// caller parses it with src/shared/display-follow.js parseRect. Never throws. Returns false when a
// read is already in flight (or the fallback is still running): no callback happens, and the caller
// missed this poll. The reader answers (err, line); only the line is passed on.
function foregroundRect(cb) {
  if (process.platform !== 'win32') { cb(null); return true; }
  return getReader().read((_err, line) => cb(line));
}

// Stops the helper, so no powershell.exe outlives the app or the mode (no orphan process).
function stopForegroundHelper() {
  if (reader) reader.stop();
}

module.exports = { foregroundRect, stopForegroundHelper, SCRIPT, HELPER_SCRIPT };
