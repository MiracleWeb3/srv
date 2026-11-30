package onboard

import "srv.local/launcher/internal/config"

type ProbeRequest struct {
	Target   string `json:"target"`
	Alias    string `json:"alias,omitempty"`
	Password string `json:"password,omitempty"`
}

type ProbeResult struct {
	Alias          string     `json:"alias"`
	Target         string     `json:"target"`
	OSID           string     `json:"os_id"`
	OSPretty       string     `json:"os_pretty"`
	Kernel         string     `json:"kernel"`
	Arch           string     `json:"arch"`
	UID            int        `json:"uid"`
	Username       string     `json:"username"`
	HasSudo        bool       `json:"has_sudo"`
	HasSystemd     bool       `json:"has_systemd"`
	HasUserSystemd bool       `json:"has_user_systemd"`
	HasCaddy       bool       `json:"has_caddy"`
	PortsWebFree   bool       `json:"ports_web_free"`
	HasNft         bool       `json:"has_nft"`
	HasSetfacl     bool       `json:"has_setfacl"`
	HasDtach       bool       `json:"has_dtach"`
	PublicIP       string     `json:"public_ip"`
	SrvPath        string     `json:"srv_path,omitempty"`
	AgentsFound    []string   `json:"agents_found"`
	MemTotalMB     int        `json:"mem_total_mb"`
	CPUs           int        `json:"cpus"`
	DiskFreeGB     int        `json:"disk_free_gb"`
	Recommended    string     `json:"recommended"` // "full-node" | "user-node" | "ssh-only"
	Warnings       []string   `json:"warnings,omitempty"`
	Plan           []StepPlan `json:"plan,omitempty"`
}

type StepPlan struct {
	ID          string `json:"id"`
	Label       string `json:"label"`
	Description string `json:"description"`
	Optional    bool   `json:"optional,omitempty"`
	Enabled     bool   `json:"enabled"`
}

type InstallRequest struct {
	Target          string `json:"target"`
	Alias           string `json:"alias,omitempty"`
	Domain          string `json:"domain,omitempty"`
	Group           string `json:"group,omitempty"`
	Mode            string `json:"mode,omitempty"` // "auto" | "full-node" | "user-node" | "ssh-only"
	InstallPackages bool   `json:"install_packages"`
	Password        string `json:"password,omitempty"`
}

type ProgressEvent struct {
	Step   string         `json:"step"`
	Label  string         `json:"label"`
	Status string         `json:"status"` // "running" | "done" | "warn" | "error"
	Detail string         `json:"detail,omitempty"`
	Server *config.Server `json:"server,omitempty"`
}
