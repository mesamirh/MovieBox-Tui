# Builds (if needed) and runs the single-user MovieBox web app natively.
# No Docker required.
param(
    [string]$Password = $env:MOVIEBOX_WEB_PASSWORD,
    [string]$Bind = $(if ($env:MOVIEBOX_WEB_BIND) { $env:MOVIEBOX_WEB_BIND } else { "127.0.0.1:8787" }),
    [switch]$RebuildFrontend,
    [switch]$Release
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $root

$dist = Join-Path $root "web\dist\index.html"
if ($RebuildFrontend -or -not (Test-Path $dist)) {
    Write-Host "Building frontend..."
    Push-Location (Join-Path $root "web")
    try {
        npm run build
        if ($LASTEXITCODE -ne 0) { throw "frontend build failed" }
    } finally {
        Pop-Location
    }
}

$profile = if ($Release) { "--release" } else { $null }
$cargoArgs = @("build", "--no-default-features", "--bin", "moviebox-web")
if ($profile) { $cargoArgs += $profile }
Write-Host "Building backend..."
cargo @cargoArgs
if ($LASTEXITCODE -ne 0) { throw "backend build failed" }

$targetDir = if ($Release) { "release" } else { "debug" }
$exe = Join-Path $root "target\$targetDir\moviebox-web.exe"

$env:MOVIEBOX_WEB_BIND = $Bind
$env:MOVIEBOX_WEB_STATIC_DIR = Join-Path $root "web\dist"
$env:MOVIEBOX_CONFIG_DIR = Join-Path $root ".local\config"
$env:MOVIEBOX_DATA_DIR = Join-Path $root ".local\data"
$env:MOVIEBOX_CACHE_DIR = Join-Path $root ".local\cache"
if ($Password) { $env:MOVIEBOX_WEB_PASSWORD = $Password }
if ($env:MOVIEBOX_WEB_PUBLIC_URL) {
    Write-Host "Public URL: $env:MOVIEBOX_WEB_PUBLIC_URL (secure cookies enabled for https)"
}

Write-Host "Starting MovieBox web on http://$Bind"
& $exe
