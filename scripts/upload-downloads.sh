#!/usr/bin/env bash
# Thin release client. Server validation/activation lives in publish.py.
set -euo pipefail
if [[ $# != 4 ]]; then
  printf 'Usage: %s PRODUCT VERSION ARTIFACT MANIFEST\n' "$0" >&2
  exit 2
fi
product=$1 version=$2 artifact=$3 manifest=$4
case "$product" in
  qingxia) expected=QingXia.exe ;;
  remember-desktop) expected=BarrageReminder-Windows-x64.zip ;;
  *) printf 'Unknown product\n' >&2; exit 2 ;;
esac
[[ "$version" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]] || { printf 'Invalid version\n' >&2; exit 2; }
[[ -f "$artifact" && -f "$manifest" && "$(basename -- "$artifact")" == "$expected" ]] || { printf 'Release files missing or misnamed\n' >&2; exit 2; }
deploy_host=${DOWNLOAD_SSH_HOST:?Set DOWNLOAD_SSH_HOST}
deploy_user=${DOWNLOAD_SSH_USER:?Set DOWNLOAD_SSH_USER}
deploy_port=${DOWNLOAD_SSH_PORT:-22}
download_root=${DOWNLOAD_ROOT:-/var/www/downloads}
publisher=${DOWNLOAD_PUBLISHER:-/opt/msfpswlai-downloads/publish.py}
download_origin=${DOWNLOAD_ORIGIN:-https://downloads.msfpswlai.cn}
[[ "$deploy_host" =~ ^[A-Za-z0-9][A-Za-z0-9.-]*$ && "$deploy_user" =~ ^[a-z_][a-z0-9_-]*$ && "$deploy_port" =~ ^[0-9]{1,5}$ ]] || { printf 'Invalid SSH destination\n' >&2; exit 2; }
(( deploy_port >= 1 && deploy_port <= 65535 )) || exit 2
[[ "$download_root" =~ ^/[A-Za-z0-9_/-]+$ && "$publisher" =~ ^/[A-Za-z0-9_./-]+$ && "$download_root" != / && "$download_root" != *..* && "$publisher" != *..* ]] || { printf 'Invalid server path\n' >&2; exit 2; }
[[ "$download_origin" =~ ^https://[A-Za-z0-9][A-Za-z0-9.-]*$ ]] || { printf 'Invalid HTTPS download origin\n' >&2; exit 2; }
[[ -n "${DOWNLOAD_KNOWN_HOSTS:-}" ]] || { printf 'Set verified DOWNLOAD_KNOWN_HOSTS; host-key verification is required\n' >&2; exit 2; }
python3 - "$manifest" "$product" "$version" "$expected" <<'PY'
import json, sys
with open(sys.argv[1], encoding='utf-8') as handle:
    release = json.load(handle)
if release.get('product') != sys.argv[2] or release.get('version') != sys.argv[3]:
    raise SystemExit('Manifest product/version do not match upload arguments')
assets = release.get('assets', [])
if len(assets) != 1 or assets[0].get('file') != sys.argv[4]:
    raise SystemExit('Manifest asset does not match upload file')
PY

stage=$(mktemp -d)
agent_started=false
cleanup() {
  if [[ "$agent_started" == true ]]; then ssh-agent -k >/dev/null 2>&1 || true; fi
  rm -rf -- "$stage"
}
trap cleanup EXIT
chmod 700 "$stage"
printf '%s\n' "$DOWNLOAD_KNOWN_HOSTS" > "$stage/known_hosts"
chmod 600 "$stage/known_hosts"
if [[ -n "${DOWNLOAD_SSH_KEY:-}" ]]; then
  eval "$(ssh-agent -s)" >/dev/null
  agent_started=true
  printf '%s\n' "$DOWNLOAD_SSH_KEY" | tr -d '\r' | ssh-add - >/dev/null
fi
cp -- "$artifact" "$stage/$expected"
cp -- "$manifest" "$stage/release.json"
tar -cf "$stage/release.tar" -C "$stage" "$expected" release.json
nonce=$(basename -- "$stage")
remote_archive="$download_root/.incoming/$product-$version-$nonce.tar"
destination="$deploy_user@$deploy_host"
options=(-o BatchMode=yes -o StrictHostKeyChecking=yes -o "UserKnownHostsFile=$stage/known_hosts" -o ConnectTimeout=15)
ssh -p "$deploy_port" "${options[@]}" "$destination" "mkdir -p '$download_root/.incoming'"
scp -P "$deploy_port" "${options[@]}" "$stage/release.tar" "$destination:$remote_archive"
ssh -p "$deploy_port" "${options[@]}" "$destination" \
  "python3 '$publisher' --root '$download_root' --origin '$download_origin' import --product '$product' --archive '$remote_archive' && rm -f -- '$remote_archive'"
