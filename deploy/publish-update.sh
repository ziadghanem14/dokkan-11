#!/usr/bin/env bash
# Publish a PC update to the online host so shop PCs can self-update.
# Usage: bash deploy/publish-update.sh <installer.exe> <version> [notes]
#   e.g. bash deploy/publish-update.sh Dokkan_0.1.0_x64-setup.exe 2026-12-25.1 "دمج الصفحات"
# Needs SSH access to the Azure VM (key + proxy helper in dokkan-cloud).
set -euo pipefail
INSTALLER="${1:?installer path}"
VERSION="${2:?version stamp, e.g. 2026-12-25.1}"
NOTES="${3:-}"
HOST="dokkan@mvp-dokkan.spaincentral.cloudapp.azure.com"
KEY="$HOME/workspace/dokkan-cloud/azure_key"
PROXY="python3 $HOME/workspace/dokkan-cloud/proxy-connect.py %h %p"
NAME="Dokkan_${VERSION}_setup.exe"
SHA="$(sha256sum "$INSTALLER" | cut -d' ' -f1)"
MANIFEST="$(mktemp)"
cat > "$MANIFEST" <<EOF
{
  "version": "$VERSION",
  "notes": "$NOTES",
  "installer_url": "https://mvp-dokkan.spaincentral.cloudapp.azure.com/updates/files/$NAME",
  "sha256": "$SHA",
  "published_at": "$(date -Iseconds)"
}
EOF
scp -i "$KEY" -o ProxyCommand="$PROXY" "$INSTALLER" "$HOST:~/$NAME"
scp -i "$KEY" -o ProxyCommand="$PROXY" "$MANIFEST" "$HOST:~/manifest.json"
ssh -i "$KEY" -o ProxyCommand="$PROXY" "$HOST" \
  "sudo docker exec deploy-app-1 mkdir -p /data/updates && \
   sudo docker cp ~/$NAME deploy-app-1:/data/updates/$NAME && \
   sudo docker cp ~/manifest.json deploy-app-1:/data/updates/manifest.json && \
   rm -f ~/$NAME ~/manifest.json"
rm -f "$MANIFEST"
echo "Published $VERSION ($SHA)"
echo "Shop PCs: Settings -> check for updates -> update now."
