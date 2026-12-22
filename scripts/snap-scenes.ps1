<#
.SYNOPSIS
  Renders every headless scene in dark and light.

.DESCRIPTION
  Runs t3pet-app once per scene and theme with T3PET_SCENE and T3PET_THEME set, writing
  target/snaps/<scene>-<theme>.png. Exits non-zero if any run fails or writes nothing, and
  prints the list it wrote.
#>
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$snaps = Join-Path $root 'target\snaps'
New-Item -ItemType Directory -Force -Path $snaps | Out-Null

$scenes = @(
    'idle', 'working', 'waiting', 'expanded-stack', 'swipe-settle', 'swipe-settle-armed',
    'settle-refused', 'snooze-menu', 'snooze-refused', 'live-stop', 'reply-bar', 'live-reply',
    'context-menu',
    'settings-general', 'settings-pets', 'settings-browse', 'settings-browse-list',
    'settings-cards', 'settings-connection', 'settings-keyboard', 'settings-about'
)
$themes = @('dark', 'light')

$written = @()
$failed = @()
Push-Location $root
try {
    foreach ($scene in $scenes) {
        foreach ($theme in $themes) {
            $file = Join-Path $snaps "${scene}-${theme}.png"
            Remove-Item -LiteralPath $file -Force -ErrorAction SilentlyContinue
            $env:T3PET_SCENE = $scene
            $env:T3PET_THEME = $theme
            cargo run -q -p t3pet-app -- --snap $file
            if ($LASTEXITCODE -ne 0) {
                $failed += "${scene} (${theme}): cargo run exited $LASTEXITCODE"
                continue
            }
            if (-not (Test-Path -LiteralPath $file)) {
                $failed += "${scene} (${theme}): no image written"
                continue
            }
            if ((Get-Item -LiteralPath $file).Length -eq 0) {
                $failed += "${scene} (${theme}): the image is empty"
                continue
            }
            $written += $file
        }
    }
} finally {
    Remove-Item Env:\T3PET_SCENE -ErrorAction SilentlyContinue
    Remove-Item Env:\T3PET_THEME -ErrorAction SilentlyContinue
    Pop-Location
}

foreach ($file in $written) { Write-Host $file }
if ($failed.Count -gt 0) {
    foreach ($failure in $failed) { Write-Host "FAILED $failure" }
    exit 1
}
Write-Host "$($written.Count) snapshots written to $snaps"
