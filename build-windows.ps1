# Dokkan - build the Windows installer (.exe) on this machine.
# Prerequisites (one time): Rust (rustup.rs), Node.js 20+, Microsoft
# C++ Build Tools, WebView2 (ships with Windows 11).
# Usage:  powershell -ExecutionPolicy Bypass -File .\build-windows.ps1

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $root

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

Write-Host '==> Installing frontend dependencies...' -ForegroundColor Cyan
Push-Location web
npm install
if ($LASTEXITCODE -ne 0) { throw 'npm install failed' }
Pop-Location

if (-not (Get-Command cargo-tauri -ErrorAction SilentlyContinue)) {
    Write-Host '==> Installing Tauri CLI (one time, takes a few minutes)...' -ForegroundColor Cyan
    cargo install tauri-cli --version "^2" --locked
    if ($LASTEXITCODE -ne 0) { throw 'tauri-cli install failed' }
}

Write-Host '==> Building Dokkan.exe installer (first build is slow)...' -ForegroundColor Cyan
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
Write-Host ''
Write-Host "Done: $($installer.FullName)" -ForegroundColor Green
Write-Host 'Note: the app UI connects to dokkan-server on 127.0.0.1:8080 -'
Write-Host 'start PostgreSQL and the server first (see README), then open Dokkan.'
Start-Process explorer.exe "/select,$($installer.FullName)"
