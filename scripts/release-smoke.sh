#!/usr/bin/env bash
# Release smoke test (Linux, CI or a clean box): sign a freshly packaged release
# with a throwaway key, pin it into install.sh, install it into a temporary prefix,
# check the binary starts and serves, install a second release, roll back to the
# first, and confirm a tampered archive and an unpinned installer are refused.
#   scripts/release-smoke.sh dist/juggernaught-linux-<arch>.tar.gz
set -euo pipefail
cd "$(dirname "$0")/.."
TARBALL=${1:?release tarball from scripts/package.sh}
ok()   { printf '\033[32mPASS\033[0m %s\n' "$*"; }
fail() { printf '\033[31mFAIL\033[0m %s\n' "$*"; exit 1; }
cargo build -q --release -p jugg-updater --bins
REL=target/release
T=$(mktemp -d); trap 'kill ${SERVE:-} 2>/dev/null || true; rm -rf "$T"' EXIT
A=$(uname -m); [[ $A == arm64 ]] && A=aarch64
NAME=juggernaught-linux-$A
mkdir -p "$T/v1" "$T/v2"
cp "$TARBALL" "$T/v1/$NAME.tar.gz"
"$REL/jugg-release" keygen "$T/release.key" "$T/release.pub" >/dev/null
cp "$REL/jugg-release-verify" "$T/verify"
scripts/prepare-release.sh "$T/release.pub" "$T/verify" "$T/verify" "$T/install.sh" >/dev/null
sign() { # dir version
  "$REL/jugg-release" manifest "$T/release.key" "$1" "$2" https://example.invalid "$1/$NAME.tar.gz" >/dev/null
  cp "$T/verify" "$1/jugg-release-verify-linux-$A"
}
V1=$(tar -xzOf "$T/v1/$NAME.tar.gz" "$NAME/VERSION")
sign "$T/v1" "$V1"
bash "$T/install.sh" --tarball "$T/v1/$NAME.tar.gz" --prefix "$T/opt" >/dev/null && ok "signed release installs ($V1)" || fail "signed install"
[[ "$(readlink "$T/opt/current")" == "$T/opt/releases/$V1" ]] && ok "current points at $V1" || fail "current link"

# Health: the installed binary serves (dev mode in a scratch dir, no config).
(cd "$T" && LEPTOS_SITE_ROOT="$T/opt/current/site" "$T/opt/current/bin/juggernaught" serve >"$T/serve.log" 2>&1) & SERVE=$!
for _ in $(seq 1 30); do curl -sf -o /dev/null http://127.0.0.1:3700/favicon.svg && break; sleep 1; done
curl -sf -o /dev/null http://127.0.0.1:3700/favicon.svg && ok "installed binary serves" || { cat "$T/serve.log"; fail "health"; }
kill "$SERVE"; wait "$SERVE" 2>/dev/null || true; SERVE=

# A second release, then a rollback to the first (the previous release stays on disk).
V2="${V1}-smoke2"
mkdir -p "$T/x" && tar -xzf "$T/v1/$NAME.tar.gz" -C "$T/x" && echo "$V2" > "$T/x/$NAME/VERSION"
tar -C "$T/x" -czf "$T/v2/$NAME.tar.gz" "$NAME"
sign "$T/v2" "$V2"
bash "$T/install.sh" --tarball "$T/v2/$NAME.tar.gz" --prefix "$T/opt" >/dev/null && ok "second release installs ($V2)" || fail "second install"
[[ "$(readlink "$T/opt/current")" == "$T/opt/releases/$V2" ]] || fail "current not on $V2"
ln -sfn "$T/opt/releases/$V1" "$T/opt/current.rollback" && mv -fT "$T/opt/current.rollback" "$T/opt/current"
[[ "$(readlink "$T/opt/current")" == "$T/opt/releases/$V1" && -x "$T/opt/current/bin/juggernaught" ]] && ok "rollback to $V1" || fail "rollback"

# Refusals.
printf 'x' >> "$T/v2/$NAME.tar.gz"
! bash "$T/install.sh" --tarball "$T/v2/$NAME.tar.gz" --prefix "$T/opt3" >/dev/null 2>&1 && ok "tampered archive refused" || fail "tampered archive installed"
! bash install.sh --tarball "$T/v1/$NAME.tar.gz" --prefix "$T/opt4" >/dev/null 2>&1 && ok "unpinned installer refuses signed installs" || fail "unpinned installer"
