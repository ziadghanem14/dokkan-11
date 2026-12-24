# Dokkan - build the STANDALONE Windows installer (.exe).
# The installer bundles the UI, dokkan-server, a supervisor and an
# embedded PostgreSQL: the shop installs one file and opens it.
# Prerequisites (one time): Rust (rustup.rs), Node.js 20+, Microsoft
# C++ Build Tools, WebView2 (ships with Windows 11).
# Usage:  powershell -ExecutionPolicy Bypass -File .\build-windows.ps1

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $root
$PgVersion = '16.6-1'

function Require-Command($name, $hint) {
    if (-not (Get-Command $name -ErrorAction SilentlyContinue)) {
        Write-Host "Missing: $name" -ForegroundColor Red
        Write-Host $hint
        exit 1
    }
}

Require-Command cargo 'Install Rust from https://rustup.rs then reopen PowerShell.'
Require-Command node 'Install Node.js 20+ from https://nodejs.org then reopen PowerShell.'
Require-Command npm 'npm ships with Node.js - reinstall Node if this is missing.'

Write-Host '==> Building server + supervisor (release)...' -ForegroundColor Cyan
cargo build --release -p dokkan-server -p dokkan-standalone
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }

$triple = (rustc -vV | Select-String '^host:').ToString().Split(' ')[1]
New-Item -ItemType Directory -Force 'src-tauri\binaries' | Out-Null
Copy-Item 'target\release\dokkan-server.exe' "src-tauri\binaries\dokkan-server-$triple.exe" -Force
Copy-Item 'target\release\dokkan-standalone.exe' "src-tauri\binaries\dokkan-standalone-$triple.exe" -Force

if (-not (Test-Path 'src-tauri\resources\postgres\bin\initdb.exe')) {
    Write-Host "==> Downloading embedded PostgreSQL $PgVersion (one time, ~330MB)..." -ForegroundColor Cyan
    New-Item -ItemType Directory -Force '.pg-download' | Out-Null
    $zip = ".pg-download\postgresql-$PgVersion-windows-x64-binaries.zip"
    if (-not (Test-Path $zip)) {
        Invoke-WebRequest "https://get.enterprisedb.com/postgresql/postgresql-$PgVersion-windows-x64-binaries.zip" -OutFile $zip
    }
    Expand-Archive $zip -DestinationPath '.pg-download\extracted' -Force
    New-Item -ItemType Directory -Force 'src-tauri\resources\postgres' | Out-Null
    foreach ($dir in 'bin', 'lib', 'share') {
        Copy-Item ".pg-download\extracted\pgsql\$dir" "src-tauri\resources\postgres\$dir" -Recurse -Force
    }
    # Trim executables we never ship; keep DLLs, psql and pg_dump (support/backup).
    $keep = 'postgres.exe', 'initdb.exe', 'pg_ctl.exe', 'pg_isready.exe', 'psql.exe', 'pg_dump.exe', 'pg_restore.exe'
    Get-ChildItem 'src-tauri\resources\postgres\bin\*.exe' |
        Where-Object { $keep -notcontains $_.Name } | Remove-Item -Force
    Remove-Item 'src-tauri\resources\postgres\share\doc' -Recurse -Force -ErrorAction SilentlyContinue
    Remove-Item 'src-tauri\resources\postgres\share\man' -Recurse -Force -ErrorAction SilentlyContinue
}

Write-Host '==> Installing frontend dependencies...' -ForegroundColor Cyan
Push-Location web
npm install
if ($LASTEXITCODE -ne 0) { throw 'npm install failed' }
npm run build
if ($LASTEXITCODE -ne 0) { throw 'frontend build failed' }
Pop-Location

# Bundle the web UI so the embedded server can serve it to a phone or
# any browser on the shop network at http://<pc-address>:18080
Write-Host '==> Bundling web UI for phone/browser access...' -ForegroundColor Cyan
if (Test-Path 'src-tauri\resources\web') { Remove-Item 'src-tauri\resources\web' -Recurse -Force }
New-Item -ItemType Directory -Force 'src-tauri\resources\web' | Out-Null
Copy-Item 'web\dist\*' 'src-tauri\resources\web' -Recurse -Force

if (-not (Get-Command cargo-tauri -ErrorAction SilentlyContinue)) {
    Write-Host '==> Installing Tauri CLI (one time, takes a few minutes)...' -ForegroundColor Cyan
    cargo install tauri-cli --version "^2" --locked
    if ($LASTEXITCODE -ne 0) { throw 'tauri-cli install failed' }
}

Write-Host '==> Building Dokkan installer (first build is slow)...' -ForegroundColor Cyan
Push-Location src-tauri
cargo tauri build
$buildExit = $LASTEXITCODE
Pop-Location
if ($buildExit -ne 0) {
    Write-Host 'Build failed. If the error mentions link.exe or MSVC, install' -ForegroundColor Yellow
    Write-Host '"Desktop development with C++" from Visual Studio Build Tools, then rerun.'
    exit $buildExit
}

$installer = Get-ChildItem 'src-tauri\target\release\bundle\nsis\*.exe' |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
$sizeMb = [math]::Round($installer.Length / 1MB)
Write-Host ''
Write-Host "Done: $($installer.FullName) ($sizeMb MB)" -ForegroundColor Green
Write-Host 'Standalone: install it on any Windows PC and open Dokkan -'
Write-Host 'database and server are inside, data lives in %APPDATA%\com.dokkan.app\data'
Start-Process explorer.exe "/select,$($installer.FullName)"
