#!/usr/bin/env bash
# Juggernaught OS installer — Ubuntu 24.04+ / Debian 12+ (x86_64, aarch64).
#
#   curl -fsSLO https://github.com/lancesmithcc/juggernaughtos/releases/latest/download/install.sh
#   sudo bash install.sh --domain example.com --email you@example.com
#
# Idempotent: re-running upgrades the release and leaves data, keys and config alone.
# Options:
#   --domain D          apex domain (admin at admin.D). Omit with --tls proxy for tunnels.
#   --email E           Let's Encrypt contact
#   --tls acme|proxy    acme (default): built-in HTTPS on :443. proxy: plain HTTP on
#                       127.0.0.1:8080 for a tunnel/reverse proxy (e.g. Cloudflare Tunnel).
#   --tarball PATH      use a local archive and its adjacent signed release files
#   --version vX.Y.Z    release to download (default: latest)
#   --dev-unsigned      explicitly trust a local --tarball for development only
#   --prefix PATH       install release files only into this absolute directory
#   --ssh-allow CIDR    only allow SSH from this range (repeatable; e.g. 100.64.0.0/10 for Tailscale)
#   --no-firewall       don't touch nftables
#   --no-ssh-hardening  don't touch sshd
#   --no-systemd        skip systemd units and service management
#   --staging           Let's Encrypt staging certificates (testing)
#   --yes               don't prompt
set -euo pipefail

REPO="lancesmithcc/juggernaughtos"
PREFIX=/opt/juggernaught
ETC=/etc/juggernaught
DATA=/var/lib/juggernaught

# scripts/prepare-release.sh fills these pins in the distributed installer.
RELEASE_PUBLIC_KEY='@RELEASE_PUBLIC_KEY@'
RELEASE_VERIFIER_X86_64='@RELEASE_VERIFIER_X86_64@'
RELEASE_VERIFIER_AARCH64='@RELEASE_VERIFIER_AARCH64@'

DOMAIN="" EMAIL="" TLS="acme" TARBALL="" VERSION="latest" YES=0 STAGING=false
FIREWALL=1 SSH_HARDEN=1 SYSTEMD=1
DEV_UNSIGNED=0 FILES_ONLY=0
SSH_ALLOW=()

say()  { printf '\033[1m==>\033[0m %s\n' "$*"; }
warn() { printf '\033[33mwarning:\033[0m %s\n' "$*" >&2; }
die()  { printf '\033[31merror:\033[0m %s\n' "$*" >&2; exit 1; }

while [[ $# -gt 0 ]]; do
  case "$1" in
    --domain) DOMAIN="${2:?}"; shift 2 ;;
    --email) EMAIL="${2:?}"; shift 2 ;;
    --tls) TLS="${2:?}"; shift 2 ;;
    --tarball) TARBALL="${2:?}"; shift 2 ;;
    --version) VERSION="${2:?}"; shift 2 ;;
    --dev-unsigned) DEV_UNSIGNED=1; shift ;;
    --prefix) PREFIX="${2:?}"; FILES_ONLY=1; shift 2 ;;
    --ssh-allow) SSH_ALLOW+=("${2:?}"); shift 2 ;;
    --no-firewall) FIREWALL=0; shift ;;
    --no-ssh-hardening) SSH_HARDEN=0; shift ;;
    --no-systemd) SYSTEMD=0; shift ;;
    --staging) STAGING=true; shift ;;
    --yes|-y) YES=1; shift ;;
    -h|--help) sed -n '2,/^set -euo/{ /^set -euo/!s/^# \{0,1\}//p; }' "$0"; exit 0 ;;
    *) die "unknown option: $1" ;;
  esac
done

release_version() { [[ "$1" =~ ^v?[0-9][0-9A-Za-z._-]*$ ]]; }
sha256() {
  if command -v sha256sum >/dev/null; then sha256sum < "$1"; else shasum -a 256 < "$1"; fi | awk '{print $1}'
}
move_exact() {
  if [[ $(uname -s) == Darwin ]]; then mv -fh "$1" "$2"; else mv -fT "$1" "$2"; fi
}

[[ "$VERSION" == latest ]] || release_version "$VERSION" || die "invalid release version: $VERSION"
[[ $DEV_UNSIGNED -eq 0 || -n "$TARBALL" ]] || die "--dev-unsigned requires a local --tarball"
if [[ $FILES_ONLY -eq 1 ]]; then
  [[ "$PREFIX" = /* && "$PREFIX" != / ]] || die "--prefix requires an absolute directory other than /"
else
  [[ $EUID -eq 0 ]] || die "run as root (sudo bash install.sh …)"
fi

# ------------------------------------------------------------------ verify release before installation
ARCH=$(uname -m)
case "$ARCH" in
  x86_64) VERIFIER_SHA=$RELEASE_VERIFIER_X86_64 ;;
  aarch64|arm64) ARCH=aarch64; VERIFIER_SHA=$RELEASE_VERIFIER_AARCH64 ;;
  *) die "unsupported CPU architecture: $ARCH" ;;
esac
NAME="juggernaught-linux-${ARCH}"
ASSET="$NAME.tar.gz"
VERIFIER="jugg-release-verify-linux-${ARCH}"
WORK=$(mktemp -d)
LOCK='' STAGE=''
cleanup() {
  [[ -z "$STAGE" ]] || rm -rf -- "$STAGE"
  [[ -z "$LOCK" ]] || rm -rf -- "$LOCK"
  rm -rf -- "$WORK"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

if [[ $DEV_UNSIGNED -eq 1 ]]; then
  warn 'UNSIGNED DEVELOPMENT INSTALL: trusting the local archive without a release signature.'
else
  # An ML-DSA-65 public key is 1952 bytes: 2604 base64 characters ending in one '='.
  [[ ${#RELEASE_PUBLIC_KEY} -eq 2604 && "$RELEASE_PUBLIC_KEY" =~ ^[A-Za-z0-9+/]+=$ && "$VERIFIER_SHA" =~ ^[0-9a-f]{64}$ ]] \
    || die "this installer has no release trust pins for $ARCH; use the installer from a signed release"
fi

# Work only with private copies so the bytes checked are also the bytes extracted/executed.
if [[ -n "$TARBALL" ]]; then
  [[ -f "$TARBALL" ]] || die "tarball not found: $TARBALL"
  cp -- "$TARBALL" "$WORK/$ASSET"
  if [[ $DEV_UNSIGNED -eq 0 ]]; then
    SIDE_DIR=$(dirname -- "$TARBALL")
    for file in manifest.json manifest.sig "$VERIFIER"; do
      [[ -f "$SIDE_DIR/$file" ]] || die "missing signed release file: $SIDE_DIR/$file"
      cp -- "$SIDE_DIR/$file" "$WORK/$file"
    done
  elif [[ -f "$TARBALL.sha256" ]]; then
    EXPECTED_SHA=$(awk 'NR == 1 {print $1; exit}' "$TARBALL.sha256")
    [[ $(sha256 "$WORK/$ASSET") == "$EXPECTED_SHA" ]] || die "checksum mismatch for $TARBALL"
  fi
else
  if [[ "$VERSION" == latest ]]; then URL="https://github.com/$REPO/releases/latest/download"; else URL="https://github.com/$REPO/releases/download/$VERSION"; fi
  say "Downloading $ASSET ($VERSION)"
  for file in manifest.json manifest.sig "$VERIFIER" "$ASSET"; do
    curl -fsSL --proto '=https' --tlsv1.2 -o "$WORK/$file" "$URL/$file"
  done
fi

if [[ $DEV_UNSIGNED -eq 0 ]]; then
  [[ $(sha256 "$WORK/$VERIFIER") == "$VERIFIER_SHA" ]] || die 'release verifier checksum mismatch'
  chmod 0500 "$WORK/$VERIFIER"
  printf '%s\n' "$RELEASE_PUBLIC_KEY" > "$WORK/release.pub"
  SIGNED_VERSION=$("$WORK/$VERIFIER" "$WORK/release.pub" "$WORK/manifest.json" "$WORK/manifest.sig" \
    "$WORK/$ASSET" "$NAME" "$VERSION") || die 'signed release rejected'
  release_version "$SIGNED_VERSION" || die 'invalid version in signed manifest'
fi

mkdir "$WORK/extracted"
tar -xzf "$WORK/$ASSET" -C "$WORK/extracted" "$NAME"
SRC="$WORK/extracted/$NAME"
[[ -f "$SRC/VERSION" && -x "$SRC/bin/juggernaught" && -f "$SRC/tools.lock.toml" ]] \
  || die 'tarball does not look like a Juggernaught release'
REL=$(cat "$SRC/VERSION")
release_version "$REL" || die 'invalid archive VERSION'
if [[ $DEV_UNSIGNED -eq 0 ]]; then
  [[ "$REL" == "$SIGNED_VERSION" ]] || die 'archive VERSION does not match the signed manifest'
  say "Signature and artifact verified ($REL)"
elif [[ "$VERSION" != latest ]]; then
  [[ "$REL" == "$VERSION" ]] || die 'archive VERSION does not match the requested version'
fi

install_release() {
  local dest="$PREFIX/releases/$REL" digest
  digest=$(sha256 "$WORK/$ASSET")
  if [[ -e "$dest" || -L "$dest" ]]; then
    [[ -d "$dest" && ! -L "$dest" && -f "$dest/.archive-sha256" && $(cat "$dest/.archive-sha256") == "$digest" ]] \
      || die "release $REL already exists with different or unverified contents; use a new release version"
  else
    STAGE=$(mktemp -d "$PREFIX/releases/.stage.XXXXXXXX")
    cp -a "$SRC/." "$STAGE/"
    printf '%s\n' "$digest" > "$STAGE/.archive-sha256"
    if [[ $FILES_ONLY -eq 0 ]]; then chown -R root:root "$STAGE"; chmod -R go-w "$STAGE"; fi
    chmod 0755 "$STAGE"
    move_exact "$STAGE" "$dest"
    STAGE=''
  fi
  # Keep the prepared link on the same filesystem as current for an atomic rename.
  ln -s "$dest" "$LOCK/current"
  move_exact "$LOCK/current" "$PREFIX/current"
  say "Installed release $REL"
}

mkdir -p "$PREFIX/releases"
mkdir "$PREFIX/.install-lock" || die "an installation already holds $PREFIX/.install-lock"
LOCK="$PREFIX/.install-lock"
if [[ $FILES_ONLY -eq 1 ]]; then
  install_release
  exit 0
fi

# ------------------------------------------------------------------ host preflight
[[ "$TLS" == "acme" || "$TLS" == "proxy" ]] || die "--tls must be acme or proxy"
if [[ "$TLS" == "acme" ]]; then
  [[ -n "$DOMAIN" ]] || die "--domain is required with --tls acme (or use --tls proxy)"
  [[ "$DOMAIN" =~ ^[a-z0-9]([a-z0-9-]*[a-z0-9])?(\.[a-z0-9]([a-z0-9-]*[a-z0-9])?)+$ ]] || die "--domain looks invalid: $DOMAIN"
  [[ -n "$EMAIL" ]] || die "--email is required for Let's Encrypt"
fi

. /etc/os-release
case "$ID:${VERSION_ID%%.*}" in
  ubuntu:2[4-9]|debian:1[2-9]) ;;
  *) [[ $YES -eq 1 ]] || die "unsupported OS ($PRETTY_NAME). Ubuntu 24.04+ or Debian 12+ required (--yes to try anyway)" ;;
esac
MEM_MB=$(awk '/MemTotal/ {print int($2/1024)}' /proc/meminfo)
(( MEM_MB >= 3500 )) || warn "only ${MEM_MB} MB RAM: 4 GB is the minimum; video rendering will struggle"
FREE_GB=$(df -Pk / | awk 'NR==2 {print int($4/1048576)}')
(( FREE_GB >= 20 )) || warn "only ${FREE_GB} GB free disk: 40 GB recommended"

if [[ $SYSTEMD -eq 1 && "$TLS" == "acme" ]]; then
  for p in 80 443; do
    if ss -ltnH "sport = :$p" 2>/dev/null | grep -q . && ! systemctl is-active -q juggernaught 2>/dev/null; then
      die "port $p is already in use (another web server?). Stop it or use --tls proxy."
    fi
  done
fi

say "Installing Juggernaught OS on $PRETTY_NAME ($ARCH, ${MEM_MB} MB RAM)"

# ------------------------------------------------------------------ packages
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -y -qq --no-install-recommends \
  ca-certificates curl tar nftables bubblewrap sqlite3 systemd unattended-upgrades libssl3 >/dev/null \
  || apt-get install -y -qq --no-install-recommends ca-certificates curl tar nftables bubblewrap sqlite3 systemd unattended-upgrades libssl3t64 >/dev/null

# Ubuntu 24.04+ blocks unprivileged user namespaces unless an AppArmor profile
# allows them. Allow them for bubblewrap only (not system-wide), so tools and
# agent CLIs can run in their sandbox (production refuses to run them without it).
if [[ -r /proc/sys/kernel/apparmor_restrict_unprivileged_userns && $(cat /proc/sys/kernel/apparmor_restrict_unprivileged_userns) == 1 && -d /etc/apparmor.d ]]; then
  cat > /etc/apparmor.d/juggernaught-bwrap <<'PROFILE'
abi <abi/4.0>,
include <tunables/global>

profile juggernaught-bwrap /usr/bin/bwrap flags=(unconfined) {
  userns,
  include if exists <local/juggernaught-bwrap>
}
PROFILE
  apparmor_parser -r /etc/apparmor.d/juggernaught-bwrap && say "AppArmor: bubblewrap may create its sandbox"
fi

# ------------------------------------------------------------------ users + dirs
id jugg >/dev/null 2>&1 || useradd --system --home-dir "$DATA" --shell /usr/sbin/nologin --user-group jugg
id jugg-steward >/dev/null 2>&1 || useradd --system --home-dir /var/lib/juggernaught-steward --shell /usr/sbin/nologin --no-create-home --user-group jugg-steward
getent group systemd-journal >/dev/null && usermod -aG systemd-journal jugg-steward

install -d -m 0755 -o root -g root "$PREFIX" "$PREFIX/releases"
install -d -m 0750 -o root -g jugg "$ETC"
install -d -m 0750 -o jugg -g jugg "$DATA" "$DATA/backups"
install -d -m 0700 -o jugg -g jugg "$DATA/keys"
install -d -m 0700 -o jugg-steward -g jugg-steward /var/lib/juggernaught-steward

# ------------------------------------------------------------------ release
install_release
ln -sfn "$PREFIX/current/bin/juggernaught" /usr/local/bin/juggernaught

# ------------------------------------------------------------------ config (never overwritten)
CONF="$ETC/juggernaught.toml"
if [[ ! -f "$CONF" ]]; then
  {
    echo "# Juggernaught OS configuration. No secrets in this file."
    [[ -n "$DOMAIN" ]] && echo "domain = \"$DOMAIN\""
    [[ -n "$EMAIL" ]] && echo "acme_email = \"$EMAIL\""
    echo "data_dir = \"$DATA\""
    echo "keys_dir = \"$DATA/keys\""
    echo "tools_dir = \"$PREFIX/tools\""
    if [[ "$TLS" == "proxy" ]]; then echo 'listen_http = "127.0.0.1:8080"'; else echo 'listen_http = "0.0.0.0:80"'; fi
    echo 'listen_https = "0.0.0.0:443"'
    echo 'steward_socket = "/run/juggernaught/steward.sock"'
    echo 'steward_dir = "/var/lib/juggernaught-steward"'
    echo
    echo "[tls]"
    echo "mode = \"$TLS\""
    echo "staging = $STAGING"
    echo
    echo "[backup]"
    echo "dir = \"$DATA/backups\""
    echo "keep = 7"
    echo "recovery_public_key = \"$ETC/recovery.pub.json\""
    echo "# rclone_remote = \"offsite:bucket/juggernaught\""
  } > "$CONF"
  chown root:jugg "$CONF"; chmod 0640 "$CONF"
  say "Wrote $CONF"
fi

# ------------------------------------------------------------------ creative tools (pinned + hash-verified)
install -d -m 0755 -o root -g root "$PREFIX/tools"
install -m 0644 "$PREFIX/current/tools.lock.toml" "$PREFIX/tools/tools.lock.toml"
if [[ "${JUGG_SKIP_TOOLS:-0}" != 1 ]]; then
  say "Installing creative tools (downloads a few hundred MB; video tools need Node.js 22+)"
  JUGG_CONFIG="$CONF" /usr/local/bin/juggernaught tools install --all 2>&1 | sed 's/^/    /' \
    || warn "some tools could not be installed; run 'sudo JUGG_CONFIG=$CONF juggernaught tools status' later"
fi

# ------------------------------------------------------------------ firewall
if [[ $FIREWALL -eq 1 ]]; then
  SSH_PORT=$( { sshd -T 2>/dev/null || true; } | awk '/^port / {print $2; exit}'); SSH_PORT=${SSH_PORT:-22}
  ARGS=(--ssh-port "$SSH_PORT"); for a in "${SSH_ALLOW[@]}"; do ARGS+=(--ssh-allow "$a"); done
  install -d /etc/nftables.d
  /usr/local/bin/juggernaught firewall "${ARGS[@]}" > "$WORK/juggernaught.nft"
  nft -c -f "$WORK/juggernaught.nft" || die "generated firewall rules failed validation"
  install -m 0640 "$WORK/juggernaught.nft" /etc/nftables.d/juggernaught.nft
  grep -q 'include "/etc/nftables.d/\*.nft"' /etc/nftables.conf 2>/dev/null || echo 'include "/etc/nftables.d/*.nft"' >> /etc/nftables.conf
  nft list table inet juggernaught >/dev/null 2>&1 && nft delete table inet juggernaught
  nft -f /etc/nftables.d/juggernaught.nft
  [[ $SYSTEMD -eq 1 ]] && systemctl enable -q nftables
  say "Firewall: inbound denied except 80/443 and SSH on port $SSH_PORT${SSH_ALLOW:+ from ${SSH_ALLOW[*]}}"
fi

# ------------------------------------------------------------------ SSH hardening (only if keys exist)
if [[ $SSH_HARDEN -eq 1 && -d /etc/ssh/sshd_config.d ]]; then
  if compgen -G "/root/.ssh/authorized_keys" >/dev/null || compgen -G "/home/*/.ssh/authorized_keys" >/dev/null; then
    cat > /etc/ssh/sshd_config.d/10-juggernaught.conf <<'SSHD'
# Installed by Juggernaught OS
PasswordAuthentication no
KbdInteractiveAuthentication no
PermitRootLogin prohibit-password
MaxAuthTries 3
X11Forwarding no
AllowAgentForwarding no
SSHD
    if sshd -t 2>/dev/null; then
      [[ $SYSTEMD -eq 1 ]] && (systemctl reload ssh 2>/dev/null || systemctl reload sshd 2>/dev/null || true)
      say "SSH: key-only sign-in, no passwords"
    else
      rm -f /etc/ssh/sshd_config.d/10-juggernaught.conf
      warn "sshd rejected the hardening drop-in; left SSH unchanged"
    fi
  else
    warn "no SSH keys found for any user; leaving password SSH on so you are not locked out. Add a key, then re-run."
  fi
fi

# ------------------------------------------------------------------ kernel + updates
cat > /etc/sysctl.d/90-juggernaught.conf <<'SYSCTL'
kernel.kptr_restrict = 2
kernel.dmesg_restrict = 1
kernel.unprivileged_bpf_disabled = 1
net.core.bpf_jit_harden = 2
net.ipv4.tcp_syncookies = 1
net.ipv4.conf.all.rp_filter = 1
net.ipv4.conf.default.rp_filter = 1
net.ipv4.conf.all.accept_redirects = 0
net.ipv6.conf.all.accept_redirects = 0
net.ipv4.conf.all.send_redirects = 0
net.ipv4.conf.all.accept_source_route = 0
SYSCTL
sysctl -q --system >/dev/null 2>&1 || true

cat > /etc/apt/apt.conf.d/20auto-upgrades <<'APT'
APT::Periodic::Update-Package-Lists "1";
APT::Periodic::Unattended-Upgrade "1";
APT
cat > /etc/apt/apt.conf.d/52juggernaught-upgrades <<'APT'
Unattended-Upgrade::Automatic-Reboot "true";
Unattended-Upgrade::Automatic-Reboot-Time "04:30";
APT

# ------------------------------------------------------------------ services
if [[ $SYSTEMD -eq 1 ]]; then
  for u in juggernaught.service jugg-steward.service juggernaught-backup.service juggernaught-backup.timer juggernaught-restore-test.service juggernaught-restore-test.timer; do
    install -m 0644 "$PREFIX/current/deploy/systemd/$u" "/etc/systemd/system/$u"
  done
  [[ -d /etc/polkit-1/rules.d ]] && install -m 0644 "$PREFIX/current/deploy/polkit/50-juggernaught.rules" /etc/polkit-1/rules.d/50-juggernaught.rules
  systemctl daemon-reload
  systemctl enable -q --now jugg-steward.service juggernaught.service juggernaught-backup.timer juggernaught-restore-test.timer
  systemctl restart jugg-steward.service juggernaught.service
  say "Services running"
fi

# ------------------------------------------------------------------ done
echo
say "Juggernaught OS is installed."
if [[ "$TLS" == "acme" ]]; then
  echo "    Point DNS A/AAAA records for $DOMAIN, www.$DOMAIN and admin.$DOMAIN at this server."
  echo "    Certificates are issued automatically on first visit."
else
  echo "    Point your tunnel/proxy at http://127.0.0.1:8080 (admin.<domain> and <domain>)."
fi
echo "    Finish setup (one-time link):"
if [[ $SYSTEMD -eq 1 ]]; then
  for _ in $(seq 1 20); do sudo -u jugg JUGG_CONFIG="$CONF" /usr/local/bin/juggernaught setup-url 2>/dev/null | grep -q token && break; sleep 1; done
  sudo -u jugg JUGG_CONFIG="$CONF" /usr/local/bin/juggernaught setup-url || true
else
  echo "    sudo -u jugg JUGG_CONFIG=$CONF juggernaught setup-url"
fi
echo
echo "    Then create the owner's offline recovery key, copy it OFF this server, and delete it here:"
echo "    sudo JUGG_CONFIG=$CONF juggernaught backup init-recovery --out /root/juggernaught-recovery-key.json"
echo
echo "    Then seal the encryption keys into systemd credentials (bound to the TPM2 chip if this machine has one):"
echo "    sudo JUGG_CONFIG=$CONF juggernaught keys seal"
