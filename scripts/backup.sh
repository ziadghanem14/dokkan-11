#!/usr/bin/env bash
# Dokkan database backup: compressed pg_dump with a dated filename.
# Usage:
#   DATABASE_URL=postgres://dokkan:secret@localhost:5432/dokkan ./scripts/backup.sh [output-dir]
# Schedule daily (cron / Task Scheduler) and copy backups off the server.
set -euo pipefail

: "${DATABASE_URL:?DATABASE_URL is required}"
OUT_DIR="${1:-./backups}"
mkdir -p "$OUT_DIR"
STAMP="$(date +%Y%m%d-%H%M%S)"
FILE="$OUT_DIR/dokkan-$STAMP.dump"

pg_dump "$DATABASE_URL" --format=custom --no-owner --file="$FILE"
echo "Backup written: $FILE"

# Keep the newest 30 backups in this directory.
ls -1t "$OUT_DIR"/dokkan-*.dump 2>/dev/null | tail -n +31 | while read -r old; do
  rm -f "$old"
  echo "Removed old backup: $old"
done
