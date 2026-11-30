<#
.SYNOPSIS
  What one Active window poll costs (src/main/foreground-window.js, #62, #127).

.DESCRIPTION
  Runs the exact PowerShell script and arguments that foregroundRect() uses, -Count times, each in
  its own Windows job object. A job counts the processor time of every process that ever ran in it,
  including the ones that already exited, so the compiler Add-Type starts (csc.exe, cvtres.exe) is
  included. Prints the average CPU seconds, wall time and process count for one poll. Multiply the
  CPU by (60 / 0.7) polls a minute to get the cost of Active window mode.
#>
param([int]$Count = 10)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$src = Get-Content (Join-Path $root 'src\main\foreground-window.js') -Raw
if ($src -notmatch '(?s)const SCRIPT = `(.*?)`;') { throw 'could not find SCRIPT in foreground-window.js' }
$script = $Matches[1]

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class T3Job {
  [StructLayout(LayoutKind.Sequential)]
  public struct BASIC { public long User, Kernel, PeriodUser, PeriodKernel; public uint PageFaults, TotalProcesses, ActiveProcesses, Terminated; }
  [DllImport("kernel32.dll")] static extern IntPtr CreateJobObject(IntPtr a, IntPtr name);
  [DllImport("kernel32.dll")] static extern bool AssignProcessToJobObject(IntPtr job, IntPtr proc);
  [DllImport("kernel32.dll")] static extern bool QueryInformationJobObject(IntPtr job, int cls, out BASIC info, int len, IntPtr ret);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
  public static IntPtr Create() { return CreateJobObject(IntPtr.Zero, IntPtr.Zero); }
  public static bool Assign(IntPtr job, IntPtr proc) { return AssignProcessToJobObject(job, proc); }
  public static BASIC Query(IntPtr job) { BASIC b; QueryInformationJobObject(job, 1, out b, Marshal.SizeOf(typeof(BASIC)), IntPtr.Zero); return b; }
  public static void Close(IntPtr job) { CloseHandle(job); }
}
'@

$cpu = @(); $wall = @(); $procs = @()
for ($i = 0; $i -lt $Count; $i++) {
  $psi = [System.Diagnostics.ProcessStartInfo]::new('powershell.exe')
  foreach ($a in @('-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-Command', $script)) { $psi.ArgumentList.Add($a) }
  $psi.UseShellExecute = $false; $psi.RedirectStandardOutput = $true; $psi.CreateNoWindow = $true
  $job = [T3Job]::Create()
  $sw = [System.Diagnostics.Stopwatch]::StartNew()
  $p = [System.Diagnostics.Process]::Start($psi)
  [void][T3Job]::Assign($job, $p.Handle)       # assigned within milliseconds, before Add-Type starts the compiler
  $out = $p.StandardOutput.ReadToEnd().Trim()
  $p.WaitForExit()
  Start-Sleep -Milliseconds 300                # let the compiler children finish being counted
  $sw.Stop()
  $b = [T3Job]::Query($job)
  $cpu += ($b.User + $b.Kernel) / 1e7
  $wall += $sw.Elapsed.TotalSeconds - 0.3
  $procs += $b.TotalProcesses
  [T3Job]::Close($job)
  if ($i -eq 0) { Write-Host "output of one poll (the rectangle): $out" }
}
$avgCpu = ($cpu | Measure-Object -Average).Average
$avgWall = ($wall | Measure-Object -Average).Average
$perMin = 60 / 0.7
[pscustomobject]@{
  polls = $Count
  cpuSecondsPerPoll = [math]::Round($avgCpu, 3)
  wallSecondsPerPoll = [math]::Round($avgWall, 3)
  processesPerPoll = [math]::Round(($procs | Measure-Object -Average).Average, 1)
  pollsPerMinuteAt700ms = [math]::Round($perMin, 1)
  cpuPctOfOneCore = [math]::Round($avgCpu * $perMin / 60 * 100, 1)
} | Format-List
