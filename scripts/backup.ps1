# Dokkan database backup for Windows (run where pg_dump is installed).
# Usage:
#   $env:DATABASE_URL = "postgres://dokkan:secret@localhost:5432/dokkan"
#   .\scripts\backup.ps1 [-OutDir .\backups]
# Schedule daily in Task Scheduler and copy backups off the server.
param([string]$OutDir = ".\backups")

if (-not $env:DATABASE_URL) { throw "DATABASE_URL is required" }
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$stamp = Get-Date -Format "yyyyMMdd-HHmmss"
$file = Join-Path $OutDir "dokkan-$stamp.dump"

pg_dump $env:DATABASE_URL --format=custom --no-owner --file=$file
if ($LASTEXITCODE -ne 0) { throw "pg_dump failed with exit code $LASTEXITCODE" }
Write-Host "Backup written: $file"

# Keep the newest 30 backups in this directory.
Get-ChildItem -Path $OutDir -Filter "dokkan-*.dump" |
  Sort-Object LastWriteTime -Descending |
  Select-Object -Skip 30 |
  ForEach-Object { Remove-Item $_.FullName; Write-Host "Removed old backup: $($_.FullName)" }
