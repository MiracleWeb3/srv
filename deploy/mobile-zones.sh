#!/bin/sh
# Run as root on the Linux host after installing the binary. Existing Caddy
# site continues to point to 127.0.0.1:18787. Only the device CA is uploaded.
set -eu
umask 077
domain=${1:?HTTPS host}
ca=${2:?public client CA PEM}
cert=${3:?public ACME certificate}
key=${4:?matching ACME server key}
case "$domain" in ''|*[!a-zA-Z0-9.-]*) exit 2;; esac
for file in "$ca" "$cert" "$key"; do case "$file" in /*) ;; *) exit 2;; esac; test -s "$file"; done
bin=/usr/local/lib/srv-web/srv
test -x "$bin"
test "$(id -u)" = 0
id srv-web >/dev/null
openssl verify -CAfile "$ca" "$ca" >/dev/null
openssl x509 -in "$cert" -checkhost "$domain" -noout | grep -q 'does match'
units=/etc/systemd/system
install -d -m 0755 /etc/srv-zones "$units/srv-web.service.d"
install -m 0644 "$ca" /etc/srv-zones/owner-ca.pem
for usr in srv-gate srv-owner-gate; do
  if ! id "$usr" >/dev/null 2>&1; then
    useradd --system --user-group --create-home --home-dir "/var/lib/$usr" --shell /usr/sbin/nologin "$usr"
  fi
  test "$(getent passwd "$usr" | cut -d: -f6)" = "/var/lib/$usr"
  chmod 0700 "/var/lib/$usr"
done
setup_user(){
  usr=$1; home=$2; host=$3
  runuser -u "$usr" -- env HOME="$home" SHELL=/bin/bash XDG_CONFIG_HOME="$home/.config" "$bin" web setup --config-only --domain-entry --domain "$host" --listen 127.0.0.1:18787 >/dev/null
}
setup_user srv-gate /var/lib/srv-gate "$domain"
setup_user srv-owner-gate /var/lib/srv-owner-gate "$domain:18443"
# Keep root's normal project and agent configuration. Give the worker its own
# srv web settings, independent from any interactive srv web installation.
install -d -m 0700 /var/lib/srv-personal-settings
env HOME=/root XDG_CONFIG_HOME=/var/lib/srv-personal-settings "$bin" web setup --config-only --domain-entry --domain "$domain:18443" >/dev/null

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
InaccessiblePaths=-/root -/var/lib/srv-gate -/var/lib/srv-owner-gate
NoNewPrivileges=yes
ExecStartPre=+/usr/bin/install -d -o srv-web -g srv-gate -m 2750 /run/srv-team-ipc
ExecStart=
ExecStart=$bin web --worker-socket /run/srv-team-ipc/pty.sock
EOF
cat > "$units/srv-personal.service" <<EOF
[Unit]
Description=SRV personal PTYs (private Unix socket)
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
ExecStart=$bin web --worker-socket /run/srv-personal-ipc/pty.sock --team-invites /var/lib/srv-gate/.srv-web/sessions.sock
Restart=on-failure
UMask=0077
NoNewPrivileges=yes
[Install]
WantedBy=multi-user.target
EOF

gateway(){
  name=$1; usr=$2; worker=$3; socket=$4; extra=$5
  cat > "$units/$name.service" <<EOF
[Unit]
Description=SRV web gateway ($usr)
Requires=$worker.service
After=$worker.service network.target
[Service]
User=$usr
Group=$usr
WorkingDirectory=/var/lib/$usr
Environment=HOME=/var/lib/$usr SHELL=/bin/sh
ExecStart=$bin web --upstream $socket $extra
NoNewPrivileges=yes
PrivateTmp=yes
ProtectSystem=strict
ProtectHome=yes
ProtectProc=invisible
ReadWritePaths=/var/lib/$usr
Restart=on-failure
UMask=0077
[Install]
WantedBy=multi-user.target
EOF
}
gateway srv-public srv-gate srv-web /run/srv-team-ipc/pty.sock ''
gateway srv-device srv-owner-gate srv-personal /run/srv-personal-ipc/pty.sock '--device-listen 0.0.0.0:18443 --device-credentials %d'
cat >> "$units/srv-device.service" <<EOF
[Service]
LoadCredential=server.crt:$cert
LoadCredential=server.key:$key
LoadCredential=client-ca.pem:/etc/srv-zones/owner-ca.pem
EOF
cat > "$units/srv-device-renew.path" <<EOF
[Path]
PathChanged=$cert
PathChanged=$key
Unit=srv-device-renew.service
[Install]
WantedBy=multi-user.target
EOF
cat > "$units/srv-device-renew.service" <<'EOF'
[Service]
Type=oneshot
ExecStart=/usr/bin/systemctl try-restart srv-device.service
EOF
# A shared shell must not be able to administer the host's Caddy instance
# or bypass the gateway by opening the loopback backend directly.
uid=$(id -u srv-web)
cat > /etc/srv-zones/team.nft <<EOF
table inet srv_team_local {
 chain output {
  type filter hook output priority 0; policy accept;
  oifname "lo" meta skuid $uid tcp dport { 2019, 18787 } reject
 }
}
EOF
cat > "$units/srv-team-net.service" <<'EOF'
[Service]
Type=oneshot
RemainAfterExit=yes
ExecStartPre=-/usr/sbin/nft delete table inet srv_team_local
ExecStart=/usr/sbin/nft -f /etc/srv-zones/team.nft
EOF
chmod 0644 "$units/srv-web.service.d/50-workspaces.conf" "$units"/srv-personal.service "$units"/srv-public.service "$units"/srv-device.service "$units/srv-device-renew.path" "$units/srv-device-renew.service" "$units"/srv-team-net.service
systemctl daemon-reload
systemctl enable srv-public.service srv-personal.service srv-device.service srv-device-renew.path >/dev/null
systemctl restart srv-team-net.service
systemctl restart srv-web.service
systemctl restart srv-personal.service srv-public.service srv-device.service
systemctl start srv-device-renew.path
for service in srv-web srv-public srv-personal srv-device; do systemctl is-active --quiet "$service"; done
if command -v ufw >/dev/null && ufw status | grep -q '^Status: active'; then
  ufw allow 18443/tcp comment 'SRV device mutual TLS' >/dev/null
fi
