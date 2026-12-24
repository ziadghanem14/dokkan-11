#!/usr/bin/env bash
# One-time setup on a fresh Ubuntu VM (Azure student B2ts_v2 included).
# Usage: bash deploy/server-setup.sh <domain>
#   e.g. bash deploy/server-setup.sh mvp-dokkan.westeurope.cloudapp.azure.com
# Idempotent: existing .env secrets are kept.
set -euo pipefail
DOMAIN="${1:?usage: server-setup.sh <domain>}"
cd "$(dirname "$0")"

# 4 GiB swap so the Rust build fits in a 1 GiB RAM VM.
if [ ! -f /swapfile ]; then
  sudo fallocate -l 4G /swapfile
  sudo chmod 600 /swapfile
  sudo mkswap /swapfile
  sudo swapon /swapfile
  echo '/swapfile none swap sw 0 0' | sudo tee -a /etc/fstab >/dev/null
fi

if ! command -v docker >/dev/null; then
  curl -fsSL https://get.docker.com | sudo sh
  sudo usermod -aG docker "$USER"
fi

if [ ! -f .env ]; then
  cat > .env <<EOF
DOMAIN=$DOMAIN
POSTGRES_PASSWORD=$(openssl rand -hex 24)
JWT_SECRET=$(openssl rand -hex 32)
DOKKAN_DISABLE_REGISTRATION=1
DOKKAN_SYNC_KEY=$(openssl rand -hex 32)
DOKKAN_MIRROR_READONLY=1
EOF
  chmod 600 .env
  echo "Created deploy/.env with fresh secrets."
else
  echo "Keeping existing deploy/.env"
fi

sudo docker compose up -d --build
echo
echo "Dokkan is starting at https://$DOMAIN"
echo "Sync key for the shop program (Settings -> cloud sync):"
grep '^DOKKAN_SYNC_KEY=' .env | cut -d= -f2
