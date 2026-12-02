<#
.SYNOPSIS
  Measures the RAM and CPU of one t3-pet state, per Electron process (docs/performance.md, #127).

.DESCRIPTION
  Starts its own t3-pet with a throwaway user-data folder, a state database that does not exist (so
  the real T3 database is never opened) and ELECTRON_RUN_AS_NODE removed. Forces the state, waits,
  then samples twice (-Runs) for -Seconds each: the working set, private bytes and average CPU of
  every process in that Electron's process tree, plus how many frames the overlay drew. Only the
  processes it started are touched; any other t3-pet or Electron on the machine is left alone.
  CPU is a share of ONE logical core (100 = one core fully busy), from the change in each process's
  total processor time over the window. The machine's total CPU load is sampled beside it, because
  other builds on the machine move these numbers.

.EXAMPLE
  pwsh scripts/measure-resources.ps1 -Name idle
  pwsh scripts/measure-resources.ps1 -Name asleep -Action sleep
  pwsh scripts/measure-resources.ps1 -Name follow -Action move -SettingsJson '{"gravity":true,"follow":true}'
  pwsh scripts/measure-resources.ps1 -Name active-window -SettingsJson '{"display":"window"}' -WatchChildren
#>
param(
  [Parameter(Mandatory)][string]$Name,
  [string]$SettingsJson = '{}',               # written to settings.json in the throwaway user-data folder
  [ValidateSet('none', 'sleep', 'keep-asleep', 'working', 'move', 'settings', 'settings-close', 'browse-list', 'browse-grid', 'cap60', 'cap30')][string]$Action = 'none',
  [int]$Seconds = 60,
  [int]$Runs = 2,
  [int]$Warmup = 20,
  [string]$StateDb = '',                           # '' = a missing file (demo mode). Or the path of a throwaway database.
  [switch]$ChildSqlite,                       # T3PET_SQLITE=child: the system-node poller instead of node:sqlite
  [int]$Port = 9334,                          # inspector port for the forced state
  [switch]$WatchChildren,                     # count the processes the main process starts (Active window mode)
  [string]$OutDir = (Join-Path $env:TEMP 't3pet-measure')
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$electron = Join-Path $root 'node_modules\electron\dist\electron.exe'
$inject = Join-Path $PSScriptRoot 'measure-inject.mjs'
$tag = "$Name-$([guid]::NewGuid().ToString('N').Substring(0, 6))"
$work = Join-Path $OutDir $tag
$userData = Join-Path $work 'userdata'
New-Item -ItemType Directory -Force $userData | Out-Null
Set-Content -Path (Join-Path $userData 'settings.json') -Value $SettingsJson -Encoding utf8

function Get-Tree([int]$RootId) {
  $all = @(Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, Name, CommandLine)
  $ids = [System.Collections.Generic.HashSet[int]]::new()
  [void]$ids.Add($RootId)
  do {
    $added = $false
    foreach ($p in $all) {
      if ($ids.Contains([int]$p.ParentProcessId) -and -not $ids.Contains([int]$p.ProcessId)) { [void]$ids.Add([int]$p.ProcessId); $added = $true }
    }
  } while ($added)
  $all | Where-Object { $ids.Contains([int]$_.ProcessId) }
}

function Get-Role($p, $mainId, $overlayId, $settingsId) {
  $cmd = [string]$p.CommandLine
  if ($p.Name -ne 'electron.exe') { return $p.Name }
  if ($p.ProcessId -eq $mainId) { return 'main' }
  if ($cmd -match '--type=gpu-process') { return 'gpu' }
  if ($cmd -match '--type=utility') { $sub = if ($cmd -match '--utility-sub-type=([\w.]+)') { ($Matches[1] -split '\.')[-1] } else { '' }; return "utility ($sub)" }
  if ($cmd -match '--type=renderer') {
    if ($p.ProcessId -eq $overlayId) { return 'renderer (overlay)' }
    if ($settingsId -and $p.ProcessId -eq $settingsId) { return 'renderer (settings)' }
    return 'renderer (other)'
  }
  if ($cmd -match '--type=(\S+)') { return $Matches[1] }
  return 'electron'
}

function Get-Snapshot($procs) {
  $snap = @{}
  foreach ($p in $procs) {
    try {
      $x = [System.Diagnostics.Process]::GetProcessById([int]$p.ProcessId)
      $snap[[int]$p.ProcessId] = @{ Cpu = $x.TotalProcessorTime.TotalSeconds; Ws = $x.WorkingSet64; Priv = $x.PrivateMemorySize64 }
    } catch { }
  }
  $snap
}

function Invoke-Inject([string]$What) { (& node $inject $Port $What) -join '' }

# ---- start our own instance ---------------------------------------------------------------------
$missing = Join-Path $work 'no-such-state.sqlite'
$saved = @{ ELECTRON_RUN_AS_NODE = $env:ELECTRON_RUN_AS_NODE; T3_STATE_DB = $env:T3_STATE_DB; T3PET_SQLITE = $env:T3PET_SQLITE }
Remove-Item Env:ELECTRON_RUN_AS_NODE -ErrorAction SilentlyContinue
$env:T3_STATE_DB = if ($StateDb) { $StateDb } else { $missing }
if ($ChildSqlite) { $env:T3PET_SQLITE = 'child' } else { Remove-Item Env:T3PET_SQLITE -ErrorAction SilentlyContinue }
try {
  $proc = Start-Process -FilePath $electron -ArgumentList @("`"$root`"", "--user-data-dir=`"$userData`"", "--inspect=$Port") `
    -PassThru -RedirectStandardOutput (Join-Path $work 'stdout.log') -RedirectStandardError (Join-Path $work 'stderr.log')
} finally {
  foreach ($k in $saved.Keys) { if ($null -eq $saved[$k]) { Remove-Item "Env:$k" -ErrorAction SilentlyContinue } else { Set-Item "Env:$k" $saved[$k] } }
}
$mainId = $proc.Id
Write-Host "[$Name] started electron pid $mainId (userdata $userData)"

try {
  # wait for the overlay to exist, then instrument it
  $info = $null
  for ($i = 0; $i -lt 60 -and -not ($info -and $info.overlay); $i++) {
    Start-Sleep -Milliseconds 500
    try { $info = Invoke-Inject 'info' | ConvertFrom-Json } catch { $info = $null }
  }
  if (-not ($info -and $info.overlay)) { throw 'the overlay did not start' }
  Start-Sleep -Seconds 3                       # let the renderer finish loading
  [void](Invoke-Inject 'instrument')
  switch ($Action) {
    'sleep'    { [void](Invoke-Inject 'sleep') }
    'keep-asleep' { [void](Invoke-Inject 'keep-asleep') }
    'cap60'    { [void](Invoke-Inject 'cap60') }
    'cap30'    { [void](Invoke-Inject 'cap30') }
    'settings-close' { [void](Invoke-Inject 'settings'); Start-Sleep -Seconds 6; [void](Invoke-Inject 'settings-close') }
    # Petdex Browse (#163): open Settings, then the Browse tab (list, then grid with ~100 pets
    # scrolled past). browse-grid waits inside its own inject for thumbnails to stream and scroll.
    'browse-list' { [void](Invoke-Inject 'settings'); Start-Sleep -Seconds 6; [void](Invoke-Inject 'browse-open') }
    'browse-grid' { [void](Invoke-Inject 'settings'); Start-Sleep -Seconds 6; [void](Invoke-Inject 'browse-open'); [void](Invoke-Inject 'browse-grid') }
    'working'  { [void](Invoke-Inject 'working') }
    'move'     { [void](Invoke-Inject 'move') }
    'settings' { [void](Invoke-Inject 'settings') }
  }
  Write-Host "[$Name] action '$Action' applied; warming up $Warmup s"
  Start-Sleep -Seconds $Warmup
  $info = Invoke-Inject 'info' | ConvertFrom-Json
  $petState = Invoke-Inject 'state'
  Write-Host "[$Name] pet state: $petState"

  $cores = (Get-CimInstance Win32_ComputerSystem).NumberOfLogicalProcessors
  $result = [ordered]@{ name = $Name; action = $Action; settings = $SettingsJson; cores = $cores; electron = (Get-Content (Join-Path $root 'node_modules\electron\dist\version')); petState = ($petState | ConvertFrom-Json); runs = @() }

  for ($run = 1; $run -le $Runs; $run++) {
    $tree = Get-Tree $mainId
    $cpuJob = Start-ThreadJob { param($n) Get-Counter '\Processor(_Total)\% Processor Time' -SampleInterval 5 -MaxSamples $n | ForEach-Object { $_.CounterSamples[0].CookedValue } } -ArgumentList ([int][math]::Max(1, [math]::Floor($Seconds / 5)))
    $c0 = Invoke-Inject 'counters' | ConvertFrom-Json
    $s0 = Get-Snapshot $tree
    $mem = @{}                                 # pid -> list of (ws, priv) samples
    $children = @{}                            # pid -> name, for -WatchChildren
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $nextMem = 0
    while ($sw.Elapsed.TotalSeconds -lt $Seconds) {
      if ($sw.Elapsed.TotalSeconds -ge $nextMem) {
        foreach ($kv in (Get-Snapshot $tree).GetEnumerator()) { if (-not $mem.ContainsKey($kv.Key)) { $mem[$kv.Key] = @() }; $mem[$kv.Key] += [pscustomobject]@{ Ws = $kv.Value.Ws; Priv = $kv.Value.Priv } }
        $nextMem += 15
      }
      if ($WatchChildren) {
        Get-CimInstance Win32_Process -Filter "ParentProcessId=$mainId" | Where-Object { $_.Name -ne 'electron.exe' } | ForEach-Object { $children[[int]$_.ProcessId] = $_.Name }
        Start-Sleep -Milliseconds 150
      } else { Start-Sleep -Milliseconds 500 }
    }
    $elapsed = $sw.Elapsed.TotalSeconds
    $s1 = Get-Snapshot $tree
    $c1 = Invoke-Inject 'counters' | ConvertFrom-Json
    $sys = @(Receive-Job $cpuJob -Wait -AutoRemoveJob)
    $rows = foreach ($p in $tree) {
      $id = [int]$p.ProcessId
      if (-not ($s0.ContainsKey($id) -and $s1.ContainsKey($id))) { continue }
      $samples = @(if ($mem.ContainsKey($id)) { $mem[$id] } else { [pscustomobject]@{ Ws = $s1[$id].Ws; Priv = $s1[$id].Priv } })
      [ordered]@{
        role = Get-Role $p $mainId $info.overlay $info.settings
        pid = $id
        cpuPctOfOneCore = [math]::Round(($s1[$id].Cpu - $s0[$id].Cpu) / $elapsed * 100, 2)
        workingSetMB = [math]::Round((($samples | Measure-Object -Property Ws -Average).Average) / 1MB, 1)
        privateMB = [math]::Round((($samples | Measure-Object -Property Priv -Average).Average) / 1MB, 1)
      }
    }
    $run1 = [ordered]@{
      run = $run
      seconds = [math]::Round($elapsed, 1)
      machineCpuPctAvg = if ($sys.Count) { [math]::Round(($sys | Measure-Object -Average).Average, 1) } else { $null }
      machineCpuPctMax = if ($sys.Count) { [math]::Round(($sys | Measure-Object -Maximum).Maximum, 1) } else { $null }
      overlayLoopsPerSec = if ($c0 -and $c1) { [math]::Round(($c1.loops - $c0.loops) / $elapsed, 1) } else { $null }
      overlayRafPerSec = if ($c0 -and $c1) { [math]::Round(($c1.raf - $c0.raf) / $elapsed, 1) } else { $null }
      processes = @($rows)
      totalCpuPctOfOneCore = [math]::Round((@($rows | ForEach-Object { $_.cpuPctOfOneCore }) | Measure-Object -Sum).Sum, 2)
      totalWorkingSetMB = [math]::Round((@($rows | ForEach-Object { $_.workingSetMB }) | Measure-Object -Sum).Sum, 1)
      totalPrivateMB = [math]::Round((@($rows | ForEach-Object { $_.privateMB }) | Measure-Object -Sum).Sum, 1)
    }
    if ($WatchChildren) {
      $run1.childProcessesSeen = $children.Count
      $run1.childProcessNames = @($children.Values | Group-Object | ForEach-Object { "$($_.Name) x$($_.Count)" })
    }
    $result.runs += $run1
    Write-Host ("[$Name] run $run : total CPU {0}% of one core, WS {1} MB, private {2} MB, machine CPU {3}% (max {4}%), loops/s {5}, rAF/s {6}" -f $run1.totalCpuPctOfOneCore, $run1.totalWorkingSetMB, $run1.totalPrivateMB, $run1.machineCpuPctAvg, $run1.machineCpuPctMax, $run1.overlayLoopsPerSec, $run1.overlayRafPerSec)
  }
  [void](Invoke-Inject 'stop-move')
  $json = Join-Path $work 'result.json'
  $result | ConvertTo-Json -Depth 8 | Set-Content -Path $json -Encoding utf8
  Write-Host "[$Name] result: $json"
  $result | ConvertTo-Json -Depth 8
} finally {
  # only the tree this script started
  & taskkill.exe /PID $mainId /T /F 2>&1 | Out-Null
}
