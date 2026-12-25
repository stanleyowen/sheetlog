#!/usr/bin/env bash
# Builds the Office panel and deploys it with the relay, as Docker containers.
#
#   ./deploy/deploy.sh user@server
#
# Hosts named *ssh.stanleyowen.com go through Cloudflare Access (force with USE_CLOUDFLARED=1 or 0).
# The server needs Docker with the compose plugin, rsync, and ~/server/sheetlog/.env (see .env.example).
set -euo pipefail

TARGET="${1:?usage: deploy.sh user@server}"
APP_DIR="${APP_DIR:-server/sheetlog}" # relative to the remote home directory
# It is emptied of anything else on every deploy, so it must be a folder of its own.
[[ "$APP_DIR" =~ ^[A-Za-z0-9_-]+(/[A-Za-z0-9_-]+)+$ ]] || { echo "APP_DIR must look like server/sheetlog" >&2; exit 1; }
ROOT="$(cd "$(dirname "$0")/.." && pwd)"

SSH=(ssh -o ServerAliveInterval=30)
RSYNC_RSH="ssh -o ServerAliveInterval=30"
if [[ "${USE_CLOUDFLARED:-}" == 1 || ( -z "${USE_CLOUDFLARED:-}" && "$TARGET" == *ssh.stanleyowen.com ) ]]; then
  SSH+=(-o "ProxyCommand=cloudflared access ssh --hostname %h")
  RSYNC_RSH+=" -o 'ProxyCommand=cloudflared access ssh --hostname %h'"
fi

echo "==> Building the panel and running the tests"
(cd "$ROOT/../../ui" && npm ci --no-audit --no-fund --silent && npm run --silent build:panel)
(cd "$ROOT" && npm ci --no-audit --no-fund --silent && npm run --silent typecheck && npm test --silent)

echo "==> Uploading to $TARGET:~/$APP_DIR"
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
cp -R "$ROOT/package.json" "$ROOT/package-lock.json" "$ROOT/src" "$ROOT/public" "$ROOT/deploy/Dockerfile" "$ROOT/deploy/docker-compose.yml" "$ROOT/deploy/.env.example" "$STAGE/"
printf '.env\n.env.example\n' > "$STAGE/.dockerignore"
chmod -R u=rwX,go=rX "$STAGE"
chmod 700 "$STAGE"
"${SSH[@]}" "$TARGET" "mkdir -p ~/$APP_DIR && chmod 700 ~/$APP_DIR"
rsync -rlpt --delete --exclude .env -e "$RSYNC_RSH" "$STAGE/" "$TARGET:$APP_DIR/"

echo "==> Starting the containers"
"${SSH[@]}" "$TARGET" APP_DIR="$APP_DIR" bash -s <<'REMOTE'
set -euo pipefail
cd ~/"$APP_DIR"
[[ -f .env ]] || { echo "Missing ~/$APP_DIR/.env: copy .env.example, fill it in, chmod 600." >&2; exit 1; }
chmod 600 .env
docker compose build --pull --quiet
docker compose up -d --remove-orphans --wait --wait-timeout 90
docker compose ps --format 'table {{.Service}}\t{{.Status}}'
grep '^PUBLIC_URL=' .env
REMOTE
echo "Done. Check that PUBLIC_URL/healthz answers ok."
