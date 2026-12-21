# Clones the pinned revision of Rune into .deps/rune (sparse: crates, vendor, themes, examples).
# Rune declares members we don't clone (www, site, app); the workspace is trimmed to what a
# consumer needs: crates/* and themes/opencode.
# Usage: .\scripts\fetch-rune.ps1
$ErrorActionPreference = "Stop"

$rev = "4918969f04dce020f63b34e024368a86e5e1857d"
$root = Split-Path -Parent $PSScriptRoot
$deps = Join-Path $root ".deps"
$dest = Join-Path $deps "rune"

New-Item -ItemType Directory -Force -Path $deps | Out-Null

if (-not (Test-Path $dest)) {
    git clone --filter=blob:none --no-checkout https://github.com/anomalyco/rune $dest
}

Push-Location $dest
try {
    git fetch --depth 1 origin $rev
    git checkout --detach $rev
    git sparse-checkout set crates vendor themes examples

    $manifest = Get-Content "Cargo.toml" -Raw
    $members = "members = [`n  `"crates/*`",`n  `"themes/opencode`",`n]"
    $manifest = [regex]::Replace($manifest, "(?s)members = \[.*?\]", $members, 1)
    Set-Content -Path "Cargo.toml" -Value $manifest -NoNewline

    $head = git rev-parse HEAD
    if ($head -ne $rev) { throw "Rune checkout mismatch: $head (expected $rev)" }
    Set-Content -Path (Join-Path $dest ".rev") -Value $rev
    Write-Host "Rune ready at $dest ($rev)"
} finally {
    Pop-Location
}

