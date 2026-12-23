# Renders the README screenshots into docs/img/en and docs/img/es without opening a window, using sample data.
# Snapshots need a debug build with the snap feature. Usage: .\scripts\screenshots.ps1
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    cargo build --features snap
    foreach ($lang in "en", "es") {
        $env:NACAR_LANG = $lang
        New-Item -ItemType Directory -Force -Path "docs/img/$lang" | Out-Null
        foreach ($scene in "link", "types", "expanded", "image", "queue", "settings") {
            & .\target\debug\nacar.exe --snap "docs/img/$lang/$scene.png" --scene $scene --scale 1.5 --at 1.5
        }
    }
    Remove-Item Env:NACAR_LANG
} finally {
    Pop-Location
}
