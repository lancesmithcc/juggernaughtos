#!/usr/bin/env bash
# Pin the release trust into a copy of install.sh: the release public key and the
# SHA-256 of each architecture's verifier binary. The pinned installer is what you
# publish (and sign into the manifest's release notes); an unpinned one refuses to
# install anything except --dev-unsigned local archives.
#   scripts/prepare-release.sh <release.pub> <verifier-x86_64> <verifier-aarch64> <out/install.sh>
set -euo pipefail
PUB=${1:?release.pub}; VX=${2:?verifier x86_64}; VA=${3:?verifier aarch64}; OUT=${4:?output install.sh}
ROOT=$(cd "$(dirname "$0")/.." && pwd)
sha() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | awk '{print $1}'; }
KEY=$(tr -d '[:space:]' < "$PUB")
[[ ${#KEY} -eq 2604 && "$KEY" =~ ^[A-Za-z0-9+/]+=$ ]] || { echo "not an ML-DSA-65 public key: $PUB" >&2; exit 1; }
SX=$(sha "$VX"); SA=$(sha "$VA")
mkdir -p "$(dirname "$OUT")"
sed -e "s|@RELEASE_PUBLIC_KEY@|$KEY|" -e "s|@RELEASE_VERIFIER_X86_64@|$SX|" -e "s|@RELEASE_VERIFIER_AARCH64@|$SA|" "$ROOT/install.sh" > "$OUT"
chmod 0755 "$OUT"
grep -q '@RELEASE_' "$OUT" && { echo "a pin was left unfilled" >&2; exit 1; }
echo "pinned installer: $OUT (verifiers: x86_64 $SX, aarch64 $SA)"
