package onboard

import (
	"context"
	"errors"
	"fmt"
	"net"
	"os/exec"
	"regexp"
	"strconv"
	"strings"
	"time"

	"srv.local/launcher/internal/command"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/ssh"
)

const probeScript = `set -u
os_id=unknown
os_pretty="$(uname -s)"
if [ -r /etc/os-release ]; then
  os_id=$(awk -F= '/^ID=/{gsub(/"/,"",$2); print $2; exit}' /etc/os-release)
  os_pretty=$(awk -F= '/^PRETTY_NAME=/{gsub(/"/,"",$2); print $2; exit}' /etc/os-release)
fi
printf 'OS_ID=%s\n' "$os_id"
printf 'OS_PRETTY=%s\n' "$os_pretty"
printf 'KERNEL=%s\n' "$(uname -s)"
printf 'MACHINE=%s\n' "$(uname -m)"
printf 'UID=%s\n' "$(id -u)"
printf 'USER=%s\n' "$(id -un 2>/dev/null || whoami 2>/dev/null || true)"
if [ "$(id -u)" = "0" ]; then
  printf 'HAS_SUDO=1\n'
elif command -v sudo >/dev/null 2>&1 && sudo -n true >/dev/null 2>&1; then
  printf 'HAS_SUDO=1\n'
else
  printf 'HAS_SUDO=0\n'
fi
if [ -d /run/systemd/system ] && command -v systemctl >/dev/null 2>&1; then
  printf 'HAS_SYSTEMD=1\n'
else
  printf 'HAS_SYSTEMD=0\n'
fi
if command -v systemctl >/dev/null 2>&1 && systemctl --user status >/dev/null 2>&1; then
  printf 'HAS_USER_SYSTEMD=1\n'
else
  printf 'HAS_USER_SYSTEMD=0\n'
fi
command -v caddy >/dev/null 2>&1 && printf 'HAS_CADDY=1\n' || printf 'HAS_CADDY=0\n'
command -v nft >/dev/null 2>&1 && printf 'HAS_NFT=1\n' || printf 'HAS_NFT=0\n'
command -v setfacl >/dev/null 2>&1 && printf 'HAS_SETFACL=1\n' || printf 'HAS_SETFACL=0\n'
command -v dtach >/dev/null 2>&1 && printf 'HAS_DTACH=1\n' || printf 'HAS_DTACH=0\n'
ports_free=1
if command -v ss >/dev/null 2>&1; then
  listeners=$(ss -tlnp 2>/dev/null | awk '$4 ~ /:(80|443)$/ && $0 !~ /caddy/ {print $4}')
  [ -n "$listeners" ] && ports_free=0
fi
printf 'PORTS_WEB_FREE=%s\n' "$ports_free"
ip=""
if command -v ip >/dev/null 2>&1; then
  ip=$(ip -4 route get 1.1.1.1 2>/dev/null | awk '{for(i=1;i<=NF;i++) if($i=="src"){print $(i+1); exit}}')
fi
case "$ip" in
  ""|10.*|127.*|192.168.*|172.1[6-9].*|172.2[0-9].*|172.3[0-1].*|169.254.*)
    if command -v curl >/dev/null 2>&1; then
      ip=$(curl -fsS --max-time 3 https://api4.ipify.org 2>/dev/null || true)
    fi
    ;;
esac
printf 'PUBLIC_IP=%s\n' "$ip"
srv_path=""
if command -v srv >/dev/null 2>&1; then
  srv_path=$(command -v srv)
elif [ -x "$HOME/.local/bin/srv" ]; then
  srv_path="$HOME/.local/bin/srv"
elif [ -x /usr/local/lib/srv-web/srv ]; then
  srv_path=/usr/local/lib/srv-web/srv
fi
printf 'SRV_PATH=%s\n' "$srv_path"
agents=""
for a in claude codex opencode jcode agy gemini cursor aider copilot cline kiro pi vibe junie; do
  if command -v "$a" >/dev/null 2>&1 || [ -x "$HOME/.local/bin/$a" ]; then
    agents="${agents}${agents:+,}${a}"
  fi
done
printf 'AGENTS=%s\n' "$agents"
mem_mb=$(awk '/^MemTotal:/{printf "%d", $2/1024; exit}' /proc/meminfo 2>/dev/null || echo 0)
printf 'MEM_MB=%s\n' "${mem_mb:-0}"
cpus=$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null || echo 1)
printf 'CPUS=%s\n' "${cpus:-1}"
disk_gb=$(df -BG / 2>/dev/null | awk 'NR==2{gsub(/G/,"",$4); print $4; exit}')
printf 'DISK_GB=%s\n' "${disk_gb:-0}"
`

var aliasCleanRe = regexp.MustCompile(`[^A-Za-z0-9_.-]+`)

// DeriveAlias converts "root@1.2.3.4:2222" or "srv2.example.com" into a valid srv config alias.
func DeriveAlias(target string) string {
	s := strings.TrimSpace(target)
	if _, after, ok := strings.Cut(s, "@"); ok {
		s = after
	}
	if host, _, err := net.SplitHostPort(s); err == nil {
		s = host
	}
	s = strings.Trim(s, "[]")
	if ip := net.ParseIP(s); ip != nil {
		s = "srv-" + strings.NewReplacer(".", "-", ":", "-").Replace(s)
	} else {
		if first, _, ok := strings.Cut(s, "."); ok && first != "" {
			s = first
		}
	}
	s = strings.Trim(aliasCleanRe.ReplaceAllString(s, "-"), "-._")
	if s == "" || !config.Alias.MatchString(s) {
		return "server"
	}
	if len(s) > 32 {
		s = s[:32]
	}
	return s
}

func sshTargetArgs(target string) ([]string, error) {
	target = strings.TrimSpace(target)
	if target == "" || !config.Valid(target) || strings.HasPrefix(target, "-") {
		return nil, errors.New("укажите корректный SSH-адрес (user@host[:port] или алиас)")
	}
	userPart, hostPart, hasUser := strings.Cut(target, "@")
	if !hasUser {
		hostPart = target
		userPart = ""
	}
	port := ""
	if h, p, err := net.SplitHostPort(hostPart); err == nil {
		hostPart = h
		port = p
	}
	args := append([]string{}, ssh.ClientArgs()...)
	args = append(args, "-T", "-oBatchMode=yes", "-oConnectTimeout=8", "-oClearAllForwardings=yes", "-oStrictHostKeyChecking=accept-new")
	if port != "" {
		args = append(args, "-p", port)
	}
	dest := hostPart
	if userPart != "" {
		dest = userPart + "@" + hostPart
	}
	args = append(args, "--", dest)
	return args, nil
}

// Probe connects to target via SSH (read-only) and inspects OS, arch, privileges,
// systemd, Caddy, ports, hardware resources, and installed AI agents.
func Probe(ctx context.Context, target, alias string) (ProbeResult, error) {
	if ctx == nil {
		ctx = context.Background()
	}
	pctx, cancel := context.WithTimeout(ctx, 18*time.Second)
	defer cancel()
	args, err := sshTargetArgs(target)
	if err != nil {
		return ProbeResult{}, err
	}
	args = append(args, "sh -s")
	cmd := exec.CommandContext(pctx, args[0], args[1:]...)
	cmd.Stdin = strings.NewReader(probeScript)
	out, err := cmd.Output()
	if err != nil {
		detail := ""
		if ee, ok := err.(*exec.ExitError); ok {
			detail = strings.TrimSpace(command.Clean(string(ee.Stderr)))
		}
		if detail != "" {
			return ProbeResult{}, fmt.Errorf("SSH %s: %s", target, detail)
		}
		return ProbeResult{}, fmt.Errorf("SSH %s: %w", target, err)
	}
	return ParseProbeOutput(string(out), target, alias)
}

func ParseProbeOutput(raw, target, alias string) (ProbeResult, error) {
	if strings.TrimSpace(alias) == "" {
		alias = DeriveAlias(target)
	}
	res := ProbeResult{
		Alias:        alias,
		Target:       strings.TrimSpace(target),
		PortsWebFree: true,
		AgentsFound:  []string{},
	}
	kv := map[string]string{}
	for _, line := range strings.Split(raw, "\n") {
		k, v, ok := strings.Cut(strings.TrimSpace(line), "=")
		if !ok {
			continue
		}
		kv[k] = strings.TrimSpace(v)
	}
	res.OSID = kv["OS_ID"]
	res.OSPretty = kv["OS_PRETTY"]
	res.Kernel = kv["KERNEL"]
	res.Username = kv["USER"]
	res.UID, _ = strconv.Atoi(kv["UID"])
	res.HasSudo = kv["HAS_SUDO"] == "1" || res.UID == 0
	res.HasSystemd = kv["HAS_SYSTEMD"] == "1"
	res.HasUserSystemd = kv["HAS_USER_SYSTEMD"] == "1"
	res.HasCaddy = kv["HAS_CADDY"] == "1"
	res.PortsWebFree = kv["PORTS_WEB_FREE"] != "0"
	res.HasNft = kv["HAS_NFT"] == "1"
	res.HasSetfacl = kv["HAS_SETFACL"] == "1"
	res.HasDtach = kv["HAS_DTACH"] == "1"
	res.PublicIP = kv["PUBLIC_IP"]
	res.SrvPath = kv["SRV_PATH"]
	res.MemTotalMB, _ = strconv.Atoi(kv["MEM_MB"])
	res.CPUs, _ = strconv.Atoi(kv["CPUS"])
	res.DiskFreeGB, _ = strconv.Atoi(kv["DISK_GB"])
	if rawAgents := kv["AGENTS"]; rawAgents != "" {
		for _, a := range strings.Split(rawAgents, ",") {
			if a = strings.TrimSpace(a); a != "" {
				res.AgentsFound = append(res.AgentsFound, a)
			}
		}
	}
	switch strings.ToLower(kv["MACHINE"]) {
	case "x86_64", "amd64":
		res.Arch = "amd64"
	case "aarch64", "arm64":
		res.Arch = "arm64"
	default:
		res.Arch = kv["MACHINE"]
	}

	if res.Kernel != "Linux" {
		res.Recommended = "ssh-only"
		res.Warnings = append(res.Warnings, "Полный HTTPS-узел с изоляцией воркеров поддерживается только на Linux")
	} else if res.Arch != "amd64" && res.Arch != "arm64" {
		res.Recommended = "ssh-only"
		res.Warnings = append(res.Warnings, fmt.Sprintf("Архитектура %q не поддерживается готовыми сборками srv", res.Arch))
	} else if res.HasSudo && res.HasSystemd {
		res.Recommended = "full-node"
		if !res.HasCaddy {
			res.Warnings = append(res.Warnings, "Caddy не установлен — может быть установлен автоматически для HTTPS")
		}
		if !res.PortsWebFree {
			res.Warnings = append(res.Warnings, "Порты 80/443 заняты другим процессом — проверьте обратный прокси")
		}
		if !res.HasNft || !res.HasSetfacl {
			res.Warnings = append(res.Warnings, "Для изоляции воркеров понадобятся пакеты nftables и acl (setfacl)")
		}
	} else if res.HasUserSystemd {
		res.Recommended = "user-node"
		res.Warnings = append(res.Warnings, "Нет прав root/sudo — изоляция воркеров недоступна, будет настроен личный режим")
	} else {
		res.Recommended = "ssh-only"
		res.Warnings = append(res.Warnings, "systemd недоступен — сервер будет подключён в режиме SSH-сессий")
	}

	_, res.Plan = BuildPlan(res, InstallRequest{Mode: "auto", InstallPackages: true})
	return res, nil
}

func ResolveMode(p ProbeResult, requested string) string {
	switch strings.ToLower(strings.TrimSpace(requested)) {
	case "full-node", "user-node", "ssh-only":
		return strings.ToLower(strings.TrimSpace(requested))
	default:
		if p.Recommended != "" {
			return p.Recommended
		}
		return "ssh-only"
	}
}

func BuildPlan(p ProbeResult, req InstallRequest) (string, []StepPlan) {
	mode := ResolveMode(p, req.Mode)
	steps := []StepPlan{
		{ID: "ssh-config", Label: "Регистрация SSH-алиаса", Description: "Записать хост в ~/.ssh/srv-hosts.conf для быстрого доступа", Enabled: true},
		{ID: "binary", Label: fmt.Sprintf("Установка srv (linux/%s)", p.Arch), Description: "Скачать/загрузить бинарник srv с проверкой SHA-256", Enabled: true},
	}
	switch mode {
	case "full-node":
		needPkgs := !p.HasCaddy || !p.HasNft || !p.HasSetfacl
		if needPkgs {
			var missing []string
			if !p.HasCaddy {
				missing = append(missing, "caddy")
			}
			if !p.HasNft {
				missing = append(missing, "nftables")
			}
			if !p.HasSetfacl {
				missing = append(missing, "acl")
			}
			steps = append(steps, StepPlan{
				ID:          "packages",
				Label:       "Установка пакетов: " + strings.Join(missing, ", "),
				Description: "Через системный пакетный менеджер (apt/dnf/pacman)",
				Optional:    true,
				Enabled:     req.InstallPackages,
			})
		}
		domain := strings.TrimSpace(req.Domain)
		if domain == "" && p.PublicIP != "" {
			domain = "srv." + p.PublicIP + ".sslip.io"
		}
		steps = append(steps,
			StepPlan{ID: "bootstrap", Label: "Настройка HTTPS-узла и воркеров", Description: "Службы srv-personal, srv-public, srv-worker@.service, nftables и Caddy (" + domain + ")", Enabled: true},
			StepPlan{ID: "register", Label: "Подключение в config.yaml", Description: "Сохранить URL и owner-токен узла (0600) и проверить /api/catalog", Enabled: true},
		)
	case "user-node":
		steps = append(steps,
			StepPlan{ID: "user-daemon", Label: "Запуск пользовательского демона сессий", Description: "Установить ~/.local/bin/srv и проверить srv session list", Enabled: true},
			StepPlan{ID: "register", Label: "Сохранение сервера в config.yaml", Description: "Добавить сервер в локальный пульт в пользовательском режиме", Enabled: true},
		)
	default:
		steps = append(steps,
			StepPlan{ID: "verify-ssh", Label: "Проверка сессий по SSH", Description: "Проверить работу ~/.local/bin/srv session list по SSH", Enabled: true},
			StepPlan{ID: "register", Label: "Сохранение сервера в config.yaml", Description: "Добавить сервер в локальный пульт в режиме SSH", Enabled: true},
		)
	}
	return mode, steps
}
