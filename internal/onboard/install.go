package onboard

import (
	"bytes"
	"context"
	"crypto/sha256"
	"debug/buildinfo"
	"encoding/hex"
	"errors"
	"flag"
	"fmt"
	"io"
	"net"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"runtime"
	"strings"
	"time"

	"srv.local/launcher/deploy"
	"srv.local/launcher/internal/command"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/nodeclient"
	"srv.local/launcher/internal/setup"
	"srv.local/launcher/internal/updater"
)

var (
	domainValidRe = regexp.MustCompile(`^(?:[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?\.)+[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?$`)
	joinURLRe     = regexp.MustCompile(`https://[A-Za-z0-9.-]+/\?key=[A-Za-z0-9._~%-]+`)
)

func parseJoinFromOutput(out string) (string, bool) {
	for _, line := range strings.Split(out, "\n") {
		line = strings.TrimSpace(line)
		if rest, ok := strings.CutPrefix(line, "SRV_NODE_JOIN_URL="); ok {
			rest = strings.TrimSpace(rest)
			if strings.HasPrefix(rest, "https://") {
				return rest, true
			}
		}
	}
	if m := joinURLRe.FindString(out); m != "" {
		return m, true
	}
	return "", false
}

// Install performs end-to-end Smart Server Onboarding with live progress events.
func Install(ctx context.Context, cfgPath string, req InstallRequest, emit func(ProgressEvent)) (config.Server, error) {
	if ctx == nil {
		ctx = context.Background()
	}
	if emit == nil {
		emit = func(ProgressEvent) {}
	}
	req.Target = strings.TrimSpace(req.Target)
	if req.Target == "" {
		return config.Server{}, errors.New("specify server address (user@host[:port] or SSH alias)")
	}
	alias := strings.TrimSpace(req.Alias)
	if alias == "" {
		alias = DeriveAlias(req.Target)
	}
	if !config.Alias.MatchString(alias) {
		return config.Server{}, fmt.Errorf("invalid alias %q", alias)
	}
	if req.Domain != "" && !domainValidRe.MatchString(strings.TrimSpace(req.Domain)) {
		return config.Server{}, errors.New("invalid domain name")
	}

	// 1. Optional one-time SSH key bootstrap if password provided.
	if req.Password != "" {
		emit(ProgressEvent{Step: "ssh-key", Label: "Installing SSH key", Status: "running", Detail: "Generating/copying Ed25519 key"})
		if err := bootstrapSSHKey(ctx, req.Target, req.Password); err != nil {
			emit(ProgressEvent{Step: "ssh-key", Label: "Installing SSH key", Status: "error", Detail: err.Error()})
			return config.Server{}, err
		}
		emit(ProgressEvent{Step: "ssh-key", Label: "Installing SSH key", Status: "done", Detail: "Key installed in authorized_keys"})
	}

	// 2. Register SSH alias in ~/.ssh/srv-hosts.conf if target is host/user@host[:port].
	sshDest := req.Target
	if strings.Contains(req.Target, "@") || strings.Contains(req.Target, ":") || net.ParseIP(req.Target) != nil || req.Target != alias {
		emit(ProgressEvent{Step: "ssh-config", Label: "Registering SSH alias", Status: "running", Detail: alias})
		if err := setup.AddSSHHost(alias, req.Target); err != nil {
			// Already-defined alias is fine; keep going using the alias or target.
			if !strings.Contains(err.Error(), "already exists") {
				emit(ProgressEvent{Step: "ssh-config", Label: "Registering SSH alias", Status: "warn", Detail: err.Error()})
			} else {
				emit(ProgressEvent{Step: "ssh-config", Label: "Registering SSH alias", Status: "done", Detail: "Alias " + alias + " already configured"})
			}
		} else {
			sshDest = alias
			emit(ProgressEvent{Step: "ssh-config", Label: "Registering SSH alias", Status: "done", Detail: alias + " → " + req.Target})
		}
	}

	// 3. Probe system.
	emit(ProgressEvent{Step: "probe", Label: "Probing server", Status: "running", Detail: "Detecting OS, architecture, and services"})
	probe, err := Probe(ctx, sshDest, alias)
	if err != nil {
		emit(ProgressEvent{Step: "probe", Label: "Probing server", Status: "error", Detail: err.Error()})
		return config.Server{}, err
	}
	mode := ResolveMode(probe, req.Mode)
	emit(ProgressEvent{
		Step:   "probe",
		Label:  "Probing server",
		Status: "done",
		Detail: fmt.Sprintf("%s (%s) · %d CPU · %d MB RAM · mode %s", probe.OSPretty, probe.Arch, probe.CPUs, probe.MemTotalMB, mode),
	})

	// 4. Acquire matching Linux binary.
	if probe.Kernel != "Linux" || (probe.Arch != "amd64" && probe.Arch != "arm64") {
		return config.Server{}, fmt.Errorf("server %s (%s/%s): only Linux amd64 and arm64 are supported", alias, probe.Kernel, probe.Arch)
	}
	emit(ProgressEvent{Step: "binary", Label: fmt.Sprintf("Preparing srv binary (linux/%s)", probe.Arch), Status: "running"})
	binPath, cleanupBin, err := acquireLinuxBinary(ctx, probe.Arch)
	if err != nil {
		emit(ProgressEvent{Step: "binary", Label: "Preparing binary", Status: "error", Detail: err.Error()})
		return config.Server{}, err
	}
	defer cleanupBin()

	sudoPrefix := ""
	if probe.UID != 0 {
		sudoPrefix = "sudo -n "
	}

	if mode == "full-node" {
		if !probe.HasSudo || !probe.HasSystemd {
			return config.Server{}, errors.New("full-node mode requires root/sudo and systemd")
		}
		if err := uploadBinary(ctx, sshDest, binPath, sudoPrefix, "/usr/local/lib/srv-web/srv"); err != nil {
			emit(ProgressEvent{Step: "binary", Label: "Uploading srv to server", Status: "error", Detail: err.Error()})
			return config.Server{}, err
		}
		emit(ProgressEvent{Step: "binary", Label: "Uploading srv to server", Status: "done", Detail: "/usr/local/lib/srv-web/srv"})

		// 5. Optional dependency installation (caddy, acl, nftables).
		if req.InstallPackages && (!probe.HasCaddy || !probe.HasNft || !probe.HasSetfacl) {
			emit(ProgressEvent{Step: "packages", Label: "Installing system packages", Status: "running", Detail: "caddy / nftables / acl"})
			if err := installMissingPackages(ctx, sshDest, sudoPrefix, probe); err != nil {
				emit(ProgressEvent{Step: "packages", Label: "Installing packages", Status: "warn", Detail: err.Error()})
			} else {
				emit(ProgressEvent{Step: "packages", Label: "Installing system packages", Status: "done"})
			}
		}

		// 6. Run embedded deploy/srv-node.sh.
		emit(ProgressEvent{Step: "bootstrap", Label: "Deploying HTTPS node", Status: "running", Detail: "srv-personal, srv-public, srv-worker@.service, Caddy"})
		remoteCmd := sudoPrefix + "sh -s --"
		if d := strings.TrimSpace(req.Domain); d != "" {
			remoteCmd += " " + command.Quote(d)
		}
		out, err := runSSHScript(ctx, sshDest, remoteCmd, deploy.NodeScript, 120*time.Second)
		if err != nil {
			emit(ProgressEvent{Step: "bootstrap", Label: "Deploying HTTPS node", Status: "error", Detail: err.Error()})
			return config.Server{}, err
		}
		joinURL, ok := parseJoinFromOutput(out)
		if !ok {
			err := errors.New("setup script did not return SRV_NODE_JOIN_URL")
			emit(ProgressEvent{Step: "bootstrap", Label: "Deploying HTTPS node", Status: "error", Detail: err.Error()})
			return config.Server{}, err
		}
		emit(ProgressEvent{Step: "bootstrap", Label: "Deploying HTTPS node", Status: "done"})

		// 7. Parse join URL, verify /api/catalog, save to config.yaml.
		emit(ProgressEvent{Step: "register", Label: "Connecting and verifying node", Status: "running"})
		baseURL, token, _, err := nodeclient.ParseJoinLink(joinURL)
		if err != nil {
			emit(ProgressEvent{Step: "register", Label: "Connecting node", Status: "error", Detail: err.Error()})
			return config.Server{}, err
		}
		srv := config.Server{
			Host:        alias,
			URL:         baseURL,
			Token:       token,
			Mode:        "node",
			OS:          probe.OSPretty,
			Arch:        probe.Arch,
			Group:       defaultGroup(req.Group),
			WebSessions: true,
		}
		vctx, vcancel := context.WithTimeout(ctx, 12*time.Second)
		_, catErr := nodeclient.For(srv).Catalog(vctx)
		vcancel()
		if catErr != nil {
			emit(ProgressEvent{Step: "register", Label: "Checking HTTPS /api/catalog", Status: "warn", Detail: catErr.Error() + " (node saved, check DNS/TLS)"})
		}
		if err := config.UpsertServer(cfgPath, srv); err != nil {
			emit(ProgressEvent{Step: "register", Label: "Saving config.yaml", Status: "error", Detail: err.Error()})
			return config.Server{}, err
		}
		emit(ProgressEvent{Step: "register", Label: "Server is ready", Status: "done", Detail: baseURL, Server: &srv})
		return srv, nil
	}

	// User-space or SSH-only mode: install to ~/.local/bin/srv.
	if err := uploadBinary(ctx, sshDest, binPath, "", "$HOME/.local/bin/srv"); err != nil {
		emit(ProgressEvent{Step: "binary", Label: "Uploading srv to server", Status: "error", Detail: err.Error()})
		return config.Server{}, err
	}
	emit(ProgressEvent{Step: "binary", Label: "Uploading srv to server", Status: "done", Detail: "~/.local/bin/srv"})

	emit(ProgressEvent{Step: "verify-ssh", Label: "Checking server session daemon", Status: "running"})
	if _, err := runSSHScript(ctx, sshDest, `"$HOME/.local/bin/srv" session list --json >/dev/null`, "", 18*time.Second); err != nil {
		emit(ProgressEvent{Step: "verify-ssh", Label: "Checking session daemon", Status: "warn", Detail: err.Error()})
	} else {
		emit(ProgressEvent{Step: "verify-ssh", Label: "Session daemon running", Status: "done"})
	}

	srv := config.Server{
		Host:        alias,
		Mode:        mode,
		OS:          probe.OSPretty,
		Arch:        probe.Arch,
		Group:       defaultGroup(req.Group),
		Dir:         "~",
		WebSessions: true,
	}
	if err := config.UpsertServer(cfgPath, srv); err != nil {
		emit(ProgressEvent{Step: "register", Label: "Saving config.yaml", Status: "error", Detail: err.Error()})
		return config.Server{}, err
	}
	emit(ProgressEvent{Step: "register", Label: "Server added to config.yaml", Status: "done", Detail: alias + " (" + mode + ")", Server: &srv})
	return srv, nil
}

func defaultGroup(g string) string {
	g = strings.TrimSpace(g)
	if g == "" {
		return "PROD"
	}
	return g
}

func acquireLinuxBinary(ctx context.Context, arch string) (string, func(), error) {
	noop := func() {}
	if exe, err := os.Executable(); err == nil {
		if info, err := buildinfo.ReadFile(exe); err == nil {
			settings := map[string]string{}
			for _, s := range info.Settings {
				settings[s.Key] = s.Value
			}
			if info.Path == "srv.local/launcher/cmd/srv" && settings["GOOS"] == "linux" && settings["GOARCH"] == arch {
				return exe, noop, nil
			}
		}
	}
	asset, ok := updater.AssetName("linux", arch)
	if !ok {
		return "", noop, fmt.Errorf("no build available for linux/%s", arch)
	}
	client := &http.Client{Timeout: 60 * time.Second}
	var lastErr error
	for _, base := range updater.ReleaseBases() {
		base = strings.TrimRight(base, "/")
		sumsReq, err := http.NewRequestWithContext(ctx, http.MethodGet, base+"/SHA256SUMS", nil)
		if err != nil {
			lastErr = err
			continue
		}
		sumsRes, err := client.Do(sumsReq)
		if err != nil {
			lastErr = err
			continue
		}
		sumsBody, _ := io.ReadAll(io.LimitReader(sumsRes.Body, 64<<10))
		sumsRes.Body.Close()
		if sumsRes.StatusCode != http.StatusOK {
			lastErr = fmt.Errorf("%s/SHA256SUMS: HTTP %d", base, sumsRes.StatusCode)
			continue
		}
		wantSum := findChecksum(string(sumsBody), asset)
		if wantSum == "" {
			lastErr = fmt.Errorf("%s not found in SHA256SUMS", asset)
			continue
		}
		binReq, err := http.NewRequestWithContext(ctx, http.MethodGet, base+"/"+asset, nil)
		if err != nil {
			lastErr = err
			continue
		}
		binRes, err := client.Do(binReq)
		if err != nil {
			lastErr = err
			continue
		}
		if binRes.StatusCode != http.StatusOK {
			binRes.Body.Close()
			lastErr = fmt.Errorf("%s/%s: HTTP %d", base, asset, binRes.StatusCode)
			continue
		}
		tmp, err := os.CreateTemp("", "srv-onboard-*")
		if err != nil {
			binRes.Body.Close()
			return "", noop, err
		}
		h := sha256.New()
		_, copyErr := io.Copy(io.MultiWriter(tmp, h), io.LimitReader(binRes.Body, 128<<20))
		binRes.Body.Close()
		closeErr := tmp.Close()
		if copyErr != nil || closeErr != nil {
			os.Remove(tmp.Name())
			lastErr = fmt.Errorf("downloading %s: %v", asset, copyErr)
			continue
		}
		gotSum := hex.EncodeToString(h.Sum(nil))
		if !strings.EqualFold(gotSum, wantSum) {
			os.Remove(tmp.Name())
			lastErr = fmt.Errorf("SHA-256 mismatch for %s", asset)
			continue
		}
		path := tmp.Name()
		return path, func() { _ = os.Remove(path) }, nil
	}
	if lastErr == nil {
		lastErr = errors.New("failed to download srv build for server")
	}
	return "", noop, lastErr
}

func findChecksum(manifest, asset string) string {
	for _, line := range strings.Split(manifest, "\n") {
		fields := strings.Fields(line)
		if len(fields) >= 2 && strings.TrimPrefix(fields[1], "*") == asset && len(fields[0]) == 64 {
			return strings.ToLower(fields[0])
		}
	}
	return ""
}

func uploadBinary(ctx context.Context, target, localPath, sudoPrefix, remotePath string) error {
	f, err := os.Open(localPath)
	if err != nil {
		return err
	}
	defer f.Close()
	args, err := sshTargetArgs(target)
	if err != nil {
		return err
	}
	dir := filepath.ToSlash(filepath.Dir(remotePath))
	installCmd := fmt.Sprintf(
		`set -eu; umask 077; %sinstall -d -m 0755 %s; dst=$(%smktemp %s/.srv.XXXXXXXX); trap '%srm -f -- "$dst"' EXIT; %stee "$dst" >/dev/null; %schmod 755 "$dst"; %smv -- "$dst" %s`,
		sudoPrefix, dir, sudoPrefix, dir, sudoPrefix, sudoPrefix, sudoPrefix, sudoPrefix, remotePath,
	)
	if sudoPrefix == "" {
		installCmd = fmt.Sprintf(
			`set -eu; umask 077; mkdir -p %s; dst=$(mktemp %s/.srv.XXXXXXXX); trap 'rm -f -- "$dst"' EXIT; cat > "$dst"; chmod 755 "$dst"; mv -- "$dst" %s`,
			dir, dir, remotePath,
		)
	}
	uctx, cancel := context.WithTimeout(ctx, 90*time.Second)
	defer cancel()
	args = append(args, installCmd)
	cmd := exec.CommandContext(uctx, args[0], args[1:]...)
	cmd.Stdin = f
	var stderr bytes.Buffer
	cmd.Stderr = &stderr
	if err := cmd.Run(); err != nil {
		if detail := strings.TrimSpace(command.Clean(stderr.String())); detail != "" {
			return fmt.Errorf("binary upload: %s", detail)
		}
		return err
	}
	return nil
}

func installMissingPackages(ctx context.Context, target, sudoPrefix string, probe ProbeResult) error {
	var pkgs []string
	if !probe.HasSetfacl {
		pkgs = append(pkgs, "acl")
	}
	if !probe.HasNft {
		pkgs = append(pkgs, "nftables")
	}
	if !probe.HasCaddy {
		pkgs = append(pkgs, "caddy")
	}
	if len(pkgs) == 0 {
		return nil
	}
	pkgList := strings.Join(pkgs, " ")
	script := fmt.Sprintf(`set -eu
if command -v apt-get >/dev/null 2>&1; then
  DEBIAN_FRONTEND=noninteractive %sapt-get update -qq
  DEBIAN_FRONTEND=noninteractive %sapt-get install -y -qq %s
elif command -v dnf >/dev/null 2>&1; then
  %sdnf install -y -q %s
elif command -v pacman >/dev/null 2>&1; then
  %spacman -Sy --noconfirm --needed %s
else
  echo "unsupported package manager" >&2
  exit 1
fi
`, sudoPrefix, sudoPrefix, pkgList, sudoPrefix, pkgList, sudoPrefix, pkgList)
	_, err := runSSHScript(ctx, target, "sh -s", script, 180*time.Second)
	return err
}

func runSSHScript(ctx context.Context, target, remoteCmd, stdinScript string, timeout time.Duration) (string, error) {
	sctx, cancel := context.WithTimeout(ctx, timeout)
	defer cancel()
	args, err := sshTargetArgs(target)
	if err != nil {
		return "", err
	}
	args = append(args, remoteCmd)
	cmd := exec.CommandContext(sctx, args[0], args[1:]...)
	if stdinScript != "" {
		cmd.Stdin = strings.NewReader(stdinScript)
	}
	var stdout, stderr bytes.Buffer
	cmd.Stdout = &stdout
	cmd.Stderr = &stderr
	if err := cmd.Run(); err != nil {
		if detail := strings.TrimSpace(command.Clean(stderr.String())); detail != "" {
			return stdout.String(), fmt.Errorf("%s", detail)
		}
		return stdout.String(), err
	}
	return stdout.String(), nil
}

// bootstrapSSHKey creates ~/.ssh/id_ed25519 if absent and appends its public key
// to remote ~/.ssh/authorized_keys using an ephemeral SSH_ASKPASS script.
func bootstrapSSHKey(ctx context.Context, target, password string) error {
	if runtime.GOOS == "windows" {
		return errors.New("password-based SSH key install is currently supported on Linux/macOS; add your key manually with ssh-copy-id")
	}
	home, err := os.UserHomeDir()
	if err != nil {
		return err
	}
	keyPath := filepath.Join(home, ".ssh", "id_ed25519")
	pubPath := keyPath + ".pub"
	if _, err := os.Stat(pubPath); os.IsNotExist(err) {
		if err := os.MkdirAll(filepath.Join(home, ".ssh"), 0700); err != nil {
			return err
		}
		if err := exec.CommandContext(ctx, "ssh-keygen", "-t", "ed25519", "-N", "", "-f", keyPath, "-q").Run(); err != nil {
			return fmt.Errorf("generating SSH key: %w", err)
		}
	}
	pubKeyBytes, err := os.ReadFile(pubPath)
	if err != nil {
		return err
	}
	pubKey := strings.TrimSpace(string(pubKeyBytes))
	if pubKey == "" || !config.Valid(pubKey) {
		return errors.New("invalid public key ~/.ssh/id_ed25519.pub")
	}
	// Ephemeral askpass helper reads password from env var; never written to disk.
	askpass, err := os.CreateTemp("", "srv-askpass-*")
	if err != nil {
		return err
	}
	askpassPath := askpass.Name()
	defer os.Remove(askpassPath)
	if _, err := askpass.WriteString("#!/bin/sh\nprintf '%s\\n' \"$SRV_ONBOARD_PASS\"\n"); err != nil {
		askpass.Close()
		return err
	}
	_ = askpass.Chmod(0700)
	askpass.Close()

	userPart, hostPart, hasUser := strings.Cut(strings.TrimSpace(target), "@")
	if !hasUser {
		hostPart = strings.TrimSpace(target)
		userPart = ""
	}
	port := ""
	if h, p, err := net.SplitHostPort(hostPart); err == nil {
		hostPart, port = h, p
	}
	dest := hostPart
	if userPart != "" {
		dest = userPart + "@" + hostPart
	}
	args := []string{
		"-T",
		"-oPreferredAuthentications=password,keyboard-interactive",
		"-oPubkeyAuthentication=no",
		"-oNumberOfPasswordPrompts=1",
		"-oConnectTimeout=10",
		"-oStrictHostKeyChecking=accept-new",
	}
	if port != "" {
		args = append(args, "-p", port)
	}
	remote := `umask 077; mkdir -p ~/.ssh && chmod 700 ~/.ssh && touch ~/.ssh/authorized_keys && chmod 600 ~/.ssh/authorized_keys && key=$(cat) && (grep -qxF "$key" ~/.ssh/authorized_keys || printf '%s\n' "$key" >> ~/.ssh/authorized_keys)`
	args = append(args, "--", dest, remote)

	kctx, cancel := context.WithTimeout(ctx, 20*time.Second)
	defer cancel()
	cmd := exec.CommandContext(kctx, "ssh", args...)
	cmd.Stdin = strings.NewReader(pubKey + "\n")
	cmd.Env = append(os.Environ(),
		"SSH_ASKPASS="+askpassPath,
		"SSH_ASKPASS_REQUIRE=force",
		"DISPLAY=srv-onboard:0",
		"SRV_ONBOARD_PASS="+password,
	)
	var stderr bytes.Buffer
	cmd.Stderr = &stderr
	if err := cmd.Run(); err != nil {
		return errors.New("password authentication failed (check username, password, and PasswordAuthentication on the server)")
	}
	return nil
}

// RunCLI implements `srv add-server user@host[:port] [--alias ...] [--domain ...] [--mode auto|full-node|user-node|ssh-only]`.
func RunCLI(args []string, out io.Writer) error {
	if out == nil {
		out = os.Stdout
	}
	f := flag.NewFlagSet("srv add-server", flag.ContinueOnError)
	f.SetOutput(io.Discard)
	var req InstallRequest
	var noPackages bool
	f.StringVar(&req.Alias, "alias", "", "server alias in config.yaml")
	f.StringVar(&req.Domain, "domain", "", "HTTPS domain (optional)")
	f.StringVar(&req.Group, "group", "PROD", "server group")
	f.StringVar(&req.Mode, "mode", "auto", "mode: auto|full-node|user-node|ssh-only")
	f.BoolVar(&noPackages, "no-packages", false, "do not install caddy/nftables/acl automatically")
	if err := f.Parse(args); err != nil {
		return err
	}
	if f.NArg() != 1 {
		return errors.New("usage: srv add-server [user@]host[:port] [--alias name] [--domain host] [--mode auto|full-node|user-node|ssh-only]")
	}
	req.Target = f.Arg(0)
	req.InstallPackages = !noPackages
	_, err := Install(context.Background(), config.DefaultPath(), req, func(ev ProgressEvent) {
		icon := "…"
		switch ev.Status {
		case "done":
			icon = "✓"
		case "warn":
			icon = "⚠"
		case "error":
			icon = "✕"
		}
		if ev.Detail != "" {
			fmt.Fprintf(out, "%s %s — %s\n", icon, ev.Label, ev.Detail)
		} else {
			fmt.Fprintf(out, "%s %s\n", icon, ev.Label)
		}
	})
	return err
}
