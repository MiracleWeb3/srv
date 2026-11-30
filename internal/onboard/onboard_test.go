package onboard

import (
	"slices"
	"strings"
	"testing"
)

func TestParseProbeOutputAndBuildPlan(t *testing.T) {
	t.Run("ubuntu root systemd without caddy recommends full-node with package install", func(t *testing.T) {
		raw := `
OS_ID=ubuntu
OS_PRETTY=Ubuntu 24.04.1 LTS
KERNEL=Linux
MACHINE=x86_64
UID=0
USER=root
HAS_SUDO=1
HAS_SYSTEMD=1
HAS_USER_SYSTEMD=0
HAS_CADDY=0
HAS_NFT=1
HAS_SETFACL=0
HAS_DTACH=1
PORTS_WEB_FREE=1
PUBLIC_IP=95.133.236.10
SRV_PATH=
AGENTS=claude,codex
MEM_MB=8192
CPUS=4
DISK_GB=62
`
		p, err := ParseProbeOutput(raw, "root@95.133.236.10", "")
		if err != nil {
			t.Fatal(err)
		}
		if p.Alias != "srv-95-133-236-10" || p.Arch != "amd64" || p.Recommended != "full-node" {
			t.Fatalf("unexpected probe result: %+v", p)
		}
		if !slices.Equal(p.AgentsFound, []string{"claude", "codex"}) {
			t.Fatalf("agents = %v, want [claude codex]", p.AgentsFound)
		}
		mode, steps := BuildPlan(p, InstallRequest{Mode: "auto", InstallPackages: true})
		if mode != "full-node" {
			t.Fatalf("mode = %q, want full-node", mode)
		}
		foundPkg := false
		for _, st := range steps {
			if st.ID == "packages" && strings.Contains(st.Label, "caddy") && strings.Contains(st.Label, "acl") {
				foundPkg = true
			}
		}
		if !foundPkg {
			t.Fatalf("expected optional package install step in plan: %+v", steps)
		}
	})

	t.Run("non-root user systemd recommends user-node", func(t *testing.T) {
		raw := `
OS_ID=debian
OS_PRETTY=Debian GNU/Linux 12
KERNEL=Linux
MACHINE=aarch64
UID=1000
USER=dev
HAS_SUDO=0
HAS_SYSTEMD=1
HAS_USER_SYSTEMD=1
HAS_CADDY=0
PORTS_WEB_FREE=1
MEM_MB=4096
CPUS=2
DISK_GB=20
`
		p, err := ParseProbeOutput(raw, "dev@mybox.example.com:2222", "mybox")
		if err != nil {
			t.Fatal(err)
		}
		if p.Arch != "arm64" || p.Recommended != "user-node" || p.Alias != "mybox" {
			t.Fatalf("unexpected user-node probe: %+v", p)
		}
	})

	t.Run("container without systemd falls back to ssh-only", func(t *testing.T) {
		raw := `
OS_ID=alpine
OS_PRETTY=Alpine Linux 3.20
KERNEL=Linux
MACHINE=x86_64
UID=0
USER=root
HAS_SUDO=1
HAS_SYSTEMD=0
HAS_USER_SYSTEMD=0
`
		p, err := ParseProbeOutput(raw, "root@box", "alpine1")
		if err != nil {
			t.Fatal(err)
		}
		if p.Recommended != "ssh-only" {
			t.Fatalf("recommended = %q, want ssh-only", p.Recommended)
		}
	})
}

func TestDeriveAliasAndParseJoin(t *testing.T) {
	if got := DeriveAlias("root@1.2.3.4:2222"); got != "srv-1-2-3-4" {
		t.Fatalf("DeriveAlias IP = %q", got)
	}
	if got := DeriveAlias("deploy@prod-eu.example.com"); got != "prod-eu" {
		t.Fatalf("DeriveAlias host = %q", got)
	}
	url, ok := parseJoinFromOutput("done\nSRV_NODE_JOIN_URL=https://srv.1.2.3.4.sslip.io/?key=abc123\n")
	if !ok || url != "https://srv.1.2.3.4.sslip.io/?key=abc123" {
		t.Fatalf("parseJoinFromOutput = %q, %v", url, ok)
	}
}
