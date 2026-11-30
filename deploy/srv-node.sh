#!/bin/sh
# Idempotent Linux node bootstrap for SRV multi-worker isolation and HTTPS gateway.
# Run as root after installing /usr/local/lib/srv-web/srv.
set -eu
umask 077

domain=${1:-}
bin=${SRV_BIN:-/usr/local/lib/srv-web/srv}
test -x "$bin"
test "$(id -u)" = 0

if [ -z "$domain" ]; then
  ip=""
  if command -v ip >/dev/null 2>&1; then
    ip=$(ip -4 route get 1.1.1.1 2>/dev/null | awk '{for(i=1;i<=NF;i++) if($i=="src"){print $(i+1); exit}}')
  fi
  case "$ip" in
    ""|10.*|127.*|192.168.*|172.1[6-9].*|172.2[0-9].*|172.3[0-1].*|169.254.*)
      if command -v curl >/dev/null 2>&1; then
        ip=$(curl -fsS --max-time 4 https://api4.ipify.org 2>/dev/null || true)
      fi
      ;;
  esac
  case "$ip" in
    ""|*[!0-9.]*)
      echo "srv-node.sh: unable to detect public IPv4; pass domain explicitly" >&2
      exit 2
      ;;
  esac
  domain="srv.${ip}.sslip.io"
fi

case "$domain" in
  ''|*[!a-zA-Z0-9.-]*)
    echo "srv-node.sh: invalid domain: $domain" >&2
    exit 2
    ;;
esac

units=/etc/systemd/system
install -d -m 0755 /etc/srv-zones "$units/srv-web.service.d" /run/srv-workers

if ! getent group srv-tools >/dev/null 2>&1; then
  groupadd --system srv-tools
fi

for usr in srv-web srv-gate srv-owner-gate; do
  if ! id "$usr" >/dev/null 2>&1; then
    useradd --system --user-group --create-home --home-dir "/var/lib/$usr" --shell /usr/sbin/nologin "$usr"
  fi
  test "$(getent passwd "$usr" | cut -d: -f6)" = "/var/lib/$usr"
  chmod 0700 "/var/lib/$usr"
done

setup_user() {
  usr=$1
  home=$2
  host=$3
  runuser -u "$usr" -- env HOME="$home" SHELL=/bin/bash XDG_CONFIG_HOME="$home/.config" "$bin" web setup --team-access --config-only --domain-entry --domain "$host" --listen 127.0.0.1:18787 >/dev/null
}

setup_user srv-gate /var/lib/srv-gate "$domain"

install -d -m 0700 /var/lib/srv-personal-settings
env HOME=/root XDG_CONFIG_HOME=/var/lib/srv-personal-settings "$bin" web setup --config-only --domain-entry --domain "$domain" >/dev/null

if [ ! -f "$units/srv-web.service" ]; then
  cat > "$units/srv-web.service" <<EOF
[Unit]
Description=SRV shared team PTY worker
After=network.target

[Service]
User=srv-web
Group=srv-web
WorkingDirectory=/var/lib/srv-web
ExecStart=$bin web --worker-socket /run/srv-team-ipc/pty.sock
Restart=on-failure
RestartSec=2
UMask=0077

[Install]
WantedBy=multi-user.target
EOF
  chmod 0644 "$units/srv-web.service"
fi

cat > "$units/srv-web.service.d/50-workspaces.conf" <<EOF
[Unit]
Requires=srv-team-net.service
After=srv-team-net.service
[Service]
User=srv-web
Group=srv-web
WorkingDirectory=/var/lib/srv-web
Delegate=yes
Environment=SRV_PTY_CGROUP=1
ProtectProc=invisible
PrivateTmp=yes
NoNewPrivileges=yes
RestrictSUIDSGID=yes
InaccessiblePaths=-/root -/var/lib/srv-gate -/var/lib/srv-owner-gate -/var/lib/srv-personal-settings -/opt -/srv/project-archives
ExecStartPre=+/usr/bin/install -d -o srv-web -g srv-gate -m 2750 /run/srv-team-ipc
ExecStart=
ExecStart=$bin web --worker-socket /run/srv-team-ipc/pty.sock
EOF

cat > "$units/srv-worker@.service" <<EOF
[Unit]
Description=SRV isolated worker PTYs (%i)
Requires=srv-team-net.service
After=srv-team-net.service network.target

[Service]
Type=simple
User=srv-u-%i
Group=srv-u-%i
SupplementaryGroups=srv-tools
WorkingDirectory=/home/srv-u-%i
Delegate=yes
MemoryAccounting=yes
CPUAccounting=yes
Environment=SRV_PTY_CGROUP=1
Environment=HOME=/home/srv-u-%i
Environment=SHELL=/bin/bash
Environment=PATH=/root/.local/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
ProtectProc=invisible
PrivateTmp=yes
NoNewPrivileges=yes
RestrictSUIDSGID=yes
InaccessiblePaths=-/var/lib/srv-gate -/var/lib/srv-owner-gate -/var/lib/srv-personal-settings -/opt -/srv/project-archives
TemporaryFileSystem=/root:mode=0711
BindReadOnlyPaths=-/root/.local/bin -/root/.local/lib -/root/.local/share/uv -/root/.local/share/pi-node -/root/.local/share/pi-tools -/root/.agents -/root/.agent -/root/.secrets/claude_code.oauth_token
BindPaths=-/root/.jcode -/root/.config/jcode -/root/.claude -/root/.claude.json -/root/.codex -/root/.config/codex -/root/.gemini -/root/.config/antigravity -/root/.omc -/root/.config/omc -/root/.omx -/root/.pi -/root/.config/ponytail
ExecStartPre=+/usr/bin/install -d -o root -g root -m 0755 /run/srv-workers
ExecStartPre=+/usr/bin/install -d -o srv-u-%i -g srv-gate -m 2750 /run/srv-workers/%i
ExecStartPre=+/bin/sh -c 'uid=\$(id -u srv-u-%i); /usr/sbin/nft add element inet srv_team_local blocked_uids { "\$uid" } 2>/dev/null || true'
ExecStart=$bin web --worker-socket /run/srv-workers/%i/pty.sock
Restart=on-failure
RestartSec=2
UMask=0077

[Install]
WantedBy=multi-user.target
EOF

cat > "$units/srv-personal.service" <<EOF
[Unit]
Description=SRV personal PTYs and root worker provisioner (private Unix sockets)
After=network.target

[Service]
User=root
Group=root
WorkingDirectory=/root
Delegate=yes
Environment=SRV_PTY_CGROUP=1
Environment=HOME=/root SHELL=/bin/bash SRV_WEB_SETTINGS=/var/lib/srv-personal-settings/srv/web.yaml
Environment=SRV_WEB_CONTROL=/root/.srv-personal/control.sock
ExecStartPre=/usr/bin/install -d -o root -g srv-owner-gate -m 2750 /run/srv-personal-ipc
ExecStart=$bin web --worker-socket /run/srv-personal-ipc/pty.sock --personal --admin-socket /run/srv-personal-ipc/admin.sock
Restart=on-failure
UMask=0077
NoNewPrivileges=yes

[Install]
WantedBy=multi-user.target
EOF

cat > "$units/srv-public.service" <<EOF
[Unit]
Description=SRV web gateway (srv-gate)
Requires=srv-web.service srv-personal.service
After=srv-web.service srv-personal.service network.target

[Service]
User=srv-gate
Group=srv-gate
SupplementaryGroups=srv-owner-gate
WorkingDirectory=/var/lib/srv-gate
Environment=HOME=/var/lib/srv-gate SHELL=/bin/sh
ExecStart=$bin web --upstream /run/srv-team-ipc/pty.sock --owner-upstream /run/srv-personal-ipc/pty.sock --admin-upstream /run/srv-personal-ipc/admin.sock
NoNewPrivileges=yes
PrivateTmp=yes
ProtectSystem=strict
ProtectHome=yes
ProtectProc=invisible
ReadWritePaths=/var/lib/srv-gate
Restart=on-failure
UMask=0077

[Install]
WantedBy=multi-user.target
EOF

blocked_elems=$(id -u srv-web)
worker_uids=$(getent passwd | awk -F: '/^srv-u-[a-z][a-z0-9_-]*:/ { print $3 }')
for wuid in $worker_uids; do
  blocked_elems="${blocked_elems}, ${wuid}"
done

cat > /etc/srv-zones/team.nft <<EOF
table inet srv_team_local {
 set blocked_uids {
  type uid
  elements = { ${blocked_elems} }
 }
 chain output {
  type filter hook output priority 0; policy accept;
  oifname "lo" meta skuid @blocked_uids tcp dport { 2019, 18787 } reject
 }
}
EOF

cat > "$units/srv-team-net.service" <<'EOF'
[Unit]
Description=SRV worker loopback nftables policy
Before=srv-web.service

[Service]
Type=oneshot
RemainAfterExit=yes
ExecStartPre=-/usr/sbin/nft delete table inet srv_team_local
ExecStart=/usr/sbin/nft -f /etc/srv-zones/team.nft

[Install]
WantedBy=multi-user.target
EOF

chmod 0644 \
  "$units/srv-web.service.d/50-workspaces.conf" \
  "$units/srv-worker@.service" \
  "$units/srv-personal.service" \
  "$units/srv-public.service" \
  "$units/srv-team-net.service"

if [ -d /etc/needrestart/conf.d ]; then
  cat > /etc/needrestart/conf.d/99-srv-no-restart.conf <<'EOF'
# Do not auto-restart SRV PTY/session services on apt upgrades; restarting them kills live agent PTYs.
$nrconf{override_rc}{qr(^srv-)} = 0;
EOF
  chmod 0644 /etc/needrestart/conf.d/99-srv-no-restart.conf
fi

systemctl daemon-reload
"$bin" web sync-tools >/dev/null 2>&1 || true
systemctl enable srv-team-net.service srv-web.service srv-personal.service srv-public.service >/dev/null
systemctl restart srv-team-net.service
systemctl restart srv-web.service
systemctl restart srv-personal.service
systemctl restart srv-public.service

for service in srv-web srv-personal srv-public; do
  systemctl is-active --quiet "$service"
done

if command -v caddy >/dev/null 2>&1; then
  if [ ! -f /etc/caddy/Caddyfile ]; then
    install -d -m 0755 /etc/caddy
    touch /etc/caddy/Caddyfile
    chmod 0644 /etc/caddy/Caddyfile
  fi
  "$bin" web apply-proxy "$domain" 127.0.0.1:18787 >/dev/null
fi

owner_key=$(awk -F': *' '$1 == "key" { gsub(/^["'\'']|["'\'']$/, "", $2); print $2; exit }' /var/lib/srv-gate/.config/srv/web.yaml)
if [ -n "$owner_key" ]; then
  printf 'SRV_NODE_JOIN=https://%s/?key=%s\n' "$domain" "$owner_key"
fi
