<#
.SYNOPSIS
  Prepares, and optionally starts, an isolated native preview profile (#217).

.DESCRIPTION
  The native Rust build can be shown against synthetic data, without touching the running Electron
  pet or any of the owner's T3 data. This launcher builds a throwaway profile under the temporary
  folder: a marker file, a synthetic T3 database and environment id, empty pet folders, and a
  fake settings and cards file. Every path the child sees points inside that profile.

  -PrepareOnly creates and checks the profile and prints the exact launch instruction, but never
  starts the native app. Build the preview bundle on hosted CI and run it only when the owner has
  approved a local native run (docs/native-preview.md).

  -SetScenario rewrites the sample data of an existing marked profile, without restarting the app:
  the running preview picks the change up on its next poll.

  Nothing here installs anything, starts at login, writes to the owner's T3 folder, or stops an
  existing process. Profiles are left in place after the app quits.

.PARAMETER Scenario
  idle, completed, working, waiting, sleeping, woken, seen or mixed. Default working.

.PARAMETER PrepareOnly
  Create and validate the profile, print how to launch it, and exit without starting the app.

.PARAMETER Root
  An existing marked preview profile to reuse. Without it, a fresh t3pet-native-preview-<guid>
  folder is made under %TEMP%.

.PARAMETER ExePath
  The native executable to copy into the profile. Defaults to t3pet-app.exe beside this script.

.PARAMETER SetScenario
  Update the sample data of the -Root profile only; never start the app.

.PARAMETER RepoRoot
  A checkout root holding assets/pets/pip. Optional: without it, Pip's art is taken from the
  bundle's own pets/pip beside this script. Defaults to two folders above this script.
#>
[CmdletBinding()]
param(
  [ValidateSet('idle', 'completed', 'working', 'waiting', 'sleeping', 'woken', 'seen', 'mixed')]
  [string]$Scenario,
  [switch]$PrepareOnly,
  [string]$Root,
  [string]$ExePath,
  [switch]$SetScenario,
  [string]$RepoRoot
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

# A scenario given here wins for a new profile or a rewrite; a plain launch or -PrepareOnly of an
# existing profile keeps the scenario already in its database. `ScenarioWasGiven` is read before
# the default below, because a switch sets and clears its variable as it runs.
$ScenarioWasGiven = $PSBoundParameters.ContainsKey('Scenario')
if (-not $Scenario) { $Scenario = 'working' }

$MinimumNode = 24
$ProfileNamePrefix = 't3pet-native-preview-'
$GuidPattern = '^t3pet-native-preview-[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$'

$seedScript = Join-Path $PSScriptRoot 'seed-preview-fixtures.js'
$tempRoot = [System.IO.Path]::GetFullPath([System.IO.Path]::GetTempPath())
$tempRoot = $tempRoot.TrimEnd('\', '/')

function Fail([string]$message) {
  Write-Host "FAILED: $message"
  exit 1
}

function Get-NodeInfo {
  $command = Get-Command node -ErrorAction SilentlyContinue
  if (-not $command) {
    Fail "Node.js $MinimumNode or later is required to build preview fixtures and none was found on PATH. Install Node $MinimumNode (this repository already needs it for npm) and run this script again. This script never installs it."
  }
  $raw = (& node --version) 2>$null
  if ($LASTEXITCODE -ne 0 -or -not $raw) {
    Fail "Could not read the Node.js version from '$($command.Source)'. Run 'node --version' yourself and fix PATH, then try again. This script never installs Node."
  }
  $text = ([string]$raw).Trim().TrimStart('v')
  $major = 0
  if (-not [int]::TryParse(($text -split '\.')[0], [ref]$major)) {
    Fail "Could not understand the Node.js version '$raw'. Node $MinimumNode or later is required for node:sqlite. This script never installs it."
  }
  if ($major -lt $MinimumNode) {
    Fail "Node.js $text is too old: the fixture generator needs the built-in node:sqlite in Node $MinimumNode or later. Install Node $MinimumNode, or run this script with that Node on PATH. This script never installs it."
  }
  return [pscustomobject]@{ Path = $command.Source; Version = $text }
}

# Refuse anything that is not a marked preview profile directly under the temporary folder, and
# anything reached through a symlink or junction. This runs before any write. The .NET path calls
# are used instead of Split-Path, which reads some characters as wildcards.
function Assert-PreviewRoot([string]$candidate, [switch]$MustExist) {
  if (-not [System.IO.Path]::IsPathRooted($candidate)) {
    Fail "The preview root must be an absolute path, not '$candidate'."
  }
  $full = [System.IO.Path]::GetFullPath($candidate).TrimEnd('\', '/')
  $parent = [System.IO.Path]::GetDirectoryName($full)
  if (-not $parent -or $parent.TrimEnd('\', '/') -ne $tempRoot) {
    Fail "The preview root must sit directly under the temporary folder ($tempRoot), not $full."
  }
  $leaf = [System.IO.Path]::GetFileName($full)
  if ($leaf -notmatch $GuidPattern) {
    Fail "The preview root folder must be named ${ProfileNamePrefix}<guid>, not '$leaf'."
  }
  if (Test-Path -LiteralPath $full) {
    $item = Get-Item -LiteralPath $full -Force
    if ($item.Attributes -band [System.IO.FileAttributes]::ReparsePoint) {
      Fail "The preview root $full is a symlink or junction; refusing it."
    }
    if (-not $item.PSIsContainer) { Fail "The preview root $full is not a folder." }
  } elseif ($MustExist) {
    Fail "The preview profile $full does not exist."
  }
  if ($MustExist) {
    $marker = Join-Path $full 'preview-profile.json'
    if (-not (Test-Path -LiteralPath $marker -PathType Leaf)) {
      Fail "$full is not a marked preview profile (no preview-profile.json); refusing to write."
    }
    try {
      $parsed = Get-Content -LiteralPath $marker -Raw | ConvertFrom-Json
      $version = $parsed.version
      $purpose = $parsed.purpose
    } catch {
      Fail "The marker in $full is not readable JSON with the expected keys; refusing to write."
    }
    if ($version -ne 1 -or $purpose -ne 't3-pet-native-preview') {
      Fail "The marker in $full is not a t3-pet native preview marker; refusing to write."
    }
  }
  return $full
}

function Invoke-Seed([string]$nodePath, [string]$profileRoot, [string]$mode) {
  $arguments = @($seedScript, "--root=$profileRoot", "--scenario=$Scenario", "--$mode")
  # The generator no longer reads a checkout (the pet folders stay empty); the flag is kept.
  if ($RepoRoot) { $arguments += "--repo=$RepoRoot" }
  & $nodePath @arguments
  if ($LASTEXITCODE -ne 0) { Fail "The fixture generator exited $LASTEXITCODE for $profileRoot." }
}

# The child's environment, built per launch: nothing here changes this PowerShell session or the
# owner's shell. Overrides that would point a preview at real data or a fixed scene are dropped.
# `$homeDir`, not `$home`: PowerShell's own $HOME is read-only and variables are case-insensitive.
function New-PreviewEnvironment([string]$profileRoot) {
  $homeDir = Join-Path $profileRoot 'home'
  $userdata = Join-Path $homeDir '.t3\userdata'
  $appdata = Join-Path $profileRoot 'appdata'
  return [ordered]@{
    'T3PET_PREVIEW_ROOT'     = $profileRoot
    'HOME'                   = $homeDir
    'USERPROFILE'            = $homeDir
    'APPDATA'                = $appdata
    'LOCALAPPDATA'           = (Join-Path $profileRoot 'localappdata')
    'T3PET_PETDEX_DIR'       = (Join-Path $profileRoot 'pets')
    'T3_STATE_DB'            = (Join-Path $userdata 'statev2.sqlite')
    'T3_ENVIRONMENT_ID_FILE' = (Join-Path $userdata 'environment-id')
    'TEMP'                   = (Join-Path $profileRoot 'temp')
    'TMP'                    = (Join-Path $profileRoot 'temp')
    'T3PET_NO_UPDATE'        = '1'
    'T3PET_OPEN_SETTINGS'    = '1'
  }
}

# Inherited variables that must not leak into a preview child (a real token, a forced scene or
# theme, a fixed pet, the demo hotkeys, the Electron-as-node switch).
$ClearedVariables = @(
  'T3PET_T3_TOKEN', 'T3PET_T3_URL', 'T3PET_T3_DEBUG', 'T3PET_SCENE', 'T3PET_THEME',
  'T3PET_PET', 'T3PET_TEST_KEYS', 'T3PET_SQLITE', 'T3PET_SCHEME', 'ELECTRON_RUN_AS_NODE'
)

$node = Get-NodeInfo

if ($SetScenario) {
  if (-not $Root) { Fail "-SetScenario needs -Root pointing at an existing marked preview profile." }
  $profileRoot = Assert-PreviewRoot $Root -MustExist
  Invoke-Seed $node.Path $profileRoot 'update'
  Write-Host "Scenario '$Scenario' written to $profileRoot."
  Write-Host 'A running preview picks this up on its next poll; nothing was started or stopped.'
  exit 0
}

if ($Root) {
  $profileRoot = Assert-PreviewRoot $Root -MustExist
  if ($ScenarioWasGiven) { Invoke-Seed $node.Path $profileRoot 'update' }
} else {
  # A brand-new GUID almost always names a free folder; retry a fresh one if it did not.
  $profileRoot = $null
  for ($attempt = 1; $attempt -le 5 -and -not $profileRoot; $attempt++) {
    $candidate = Join-Path $tempRoot ($ProfileNamePrefix + [guid]::NewGuid().ToString())
    if (Test-Path -LiteralPath $candidate) { continue }
    $profileRoot = Assert-PreviewRoot $candidate
  }
  if (-not $profileRoot) { Fail "Could not find a free preview profile name under $tempRoot." }
  Invoke-Seed $node.Path $profileRoot 'create'
}
$paths = [ordered]@{
  Root = $profileRoot
  Home = Join-Path $profileRoot 'home'
  AppData = Join-Path $profileRoot 'appdata'
  LocalAppData = Join-Path $profileRoot 'localappdata'
  Pets = Join-Path $profileRoot 'pets'
  Database = Join-Path $profileRoot 'home\.t3\userdata\statev2.sqlite'
  EnvironmentId = Join-Path $profileRoot 'home\.t3\userdata\environment-id'
  Exe = Join-Path $profileRoot 'app\t3pet-app.exe'
  App = Join-Path $profileRoot 'app'
}

# The exe lives inside the profile, so its command line and process path name the preview root.
$sourceExe = if ($ExePath) { $ExePath } else { Join-Path $PSScriptRoot 't3pet-app.exe' }
$copied = $false
if (Test-Path -LiteralPath $sourceExe -PathType Leaf) {
  $sourceFull = (Resolve-Path -LiteralPath $sourceExe).Path
  $appDir = Join-Path $profileRoot 'app'
  if (-not (Test-Path -LiteralPath $appDir)) { New-Item -ItemType Directory -Path $appDir | Out-Null }
  $appItem = Get-Item -LiteralPath $appDir -Force
  if ($appItem.Attributes -band [System.IO.FileAttributes]::ReparsePoint) {
    Fail "The profile's app folder $appDir is a symlink or junction; refusing to write."
  }
  # A running preview keeps its exe open, so a second launch cannot overwrite it. When the copy
  # already there is identical there is nothing to do; when it differs and is in use, say so.
  $upToDate = (Test-Path -LiteralPath $paths.Exe -PathType Leaf) -and
    ((Get-FileHash -LiteralPath $sourceFull -Algorithm SHA256).Hash -eq
      (Get-FileHash -LiteralPath $paths.Exe -Algorithm SHA256).Hash)
  if (-not $upToDate) {
    try {
      Copy-Item -LiteralPath $sourceFull -Destination $paths.Exe -Force -ErrorAction Stop
    } catch {
      Fail "Could not replace $($paths.Exe). If a preview from this profile is still running, quit it from its tray menu and try again. ($($_.Exception.Message))"
    }
  }
  $copied = $true
} elseif (-not $PrepareOnly) {
  Fail "No native executable at $sourceExe. Unpack the preview bundle first (README.md beside this script, or docs/native-preview.md in the repository) or pass -ExePath."
}

Write-Host ''
Write-Host "Preview profile: $profileRoot"
if ($ScenarioWasGiven -or -not $Root) { Write-Host "  scenario     $Scenario" }
Write-Host "  database     $($paths.Database)"
Write-Host "  environment  $($paths.EnvironmentId)"
Write-Host "  pets         $($paths.Pets) (empty; Pip is built in)"
Write-Host "  appdata      $($paths.AppData)"
Write-Host "  exe          $(if ($copied) { $paths.Exe } else { 'not copied (no executable yet)' })"
Write-Host ''

# Relaunching a prepared profile must not rewrite its data, so -Scenario is only repeated when it
# was given on this run.
$launch = "pwsh -File `"$PSCommandPath`" -Root `"$profileRoot`""
if ($ScenarioWasGiven -or -not $Root) { $launch += " -Scenario $Scenario" }
if ($PrepareOnly) {
  Write-Host 'Prepared only; the native app was not started.'
  Write-Host "To launch it (once the owner has approved a local native run): $launch"
  Write-Host 'Quit it from its tray menu; the profile is left in place.'
  exit 0
}

$environment = New-PreviewEnvironment $profileRoot
$start = [System.Diagnostics.ProcessStartInfo]::new()
$start.FileName = $paths.Exe
$start.WorkingDirectory = $paths.App
$start.UseShellExecute = $false
foreach ($name in $environment.Keys) { $start.EnvironmentVariables[$name] = [string]$environment[$name] }
foreach ($name in $ClearedVariables) { [void]$start.EnvironmentVariables.Remove($name) }

Write-Host "Launching $($paths.Exe)"
Write-Host 'Quit it from its tray menu. Nothing is installed and no existing process is touched.'
$process = [System.Diagnostics.Process]::Start($start)
if (-not $process) { Fail "Windows did not start $($paths.Exe)." }
Write-Host "Preview process $($process.Id) started for $profileRoot."
