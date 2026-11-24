# SRV Multi-Node Access Control, Unified Fast Transport & Dashboard Design

Date: 2026-11-23
Branch: `feat/access-control`

## Intent & Why

The server owner (`root` on `srv1`, and future nodes `srv2`, `srv3`, ...) wants to grant workers access to use the server from **both PC (`srv` desktop client) and phone/browser (`https://srv.<ip>.sslip.io`)** under strict asymmetric visibility:
- Workers cannot see or reach the owner's sessions, `/root`, root processes, or other workers' sessions/files.
- The owner sees **everything** workers run (from both web panel and desktop `srv`) and can inspect, type into, restart, or kill any session at any time.
- Managing access (create, grant, pause, kick, rotate token, expand/restrict folders/agents/shell/RAM/CPU, delete) must be effortless and instant (1 click in web UI or 1 CLI command).
- Both desktop `srv` and the web panel must feel blazingly fast and visually polished — eliminating per-action `ssh` forks for managed nodes, replacing 1.4s web polling with WebSocket push, caching terminal instances on switch, and providing a responsive desktop+mobile dashboard.

## Goals

1. **Zero-SSH worker onboarding & unified HTTPS/WS transport:** Workers join in one command (`srv join <link>`) on PC or one tap/QR on mobile. Both use the same revocable per-worker token over HTTPS/WebSocket to `srv-gate`.
2. **Hard OS-level worker isolation:** Each worker maps to a dedicated Linux user (`srv-u-<id>`) and systemd template unit (`srv-worker@<id>.service`) with `ProtectProc=invisible`, `PrivateTmp=yes`, `NoNewPrivileges=yes`, `RestrictSUIDSGID=yes`, `InaccessiblePaths` hiding `/root`, `/var/lib/srv-gate`, `/var/lib/srv-owner-gate`, `/opt`, `/srv/project-archives`, and other workers' homes, plus cgroup v2 `MemoryMax`/`CPUQuota` and an `nftables` blocked-UID set for loopback admin ports (`2019`, `18787`).
3. **Instant fine-grained access control:** Per-worker grants stored in `grants.json` (`0600`) with instant hot enforcement on HTTP & WebSocket: status (`active`/`paused`/`revoked`), `read_only`, `allow_desktop`, `allow_web`, `allow_shell`, `allowed_agents`, `allowed_dirs`, `max_sessions`, `memory_mb`, `cpu_percent`, `expires_at`. Pausing, rotating, or revoking disconnects live WebSockets immediately.
4. **Privilege separation:** `srv-gate` stays unprivileged (`NoNewPrivileges=yes`, `ProtectSystem=strict`). All privileged OS operations run inside a strictly structured root admin listener (`--admin-socket` on `srv-personal`, reachable only by `srv-gate` for authenticated `owner` requests, zero arbitrary shell execution).
5. **Multi-server native support:** Desktop `srv` supports N HTTPS/WS nodes (`url` + `token` in `~/.config/srv/config.yaml`) alongside legacy SSH hosts. `srv deploy-node HOST` provisions any new Linux server and registers it locally.
6. **Fast, polished UI:** Responsive desktop sidebar + mobile sheets, WebSocket event push (`/api/events`), cached xterm instances for 0ms session switching, 60fps desktop frame pacing, and an owner-only **«Доступы»** tab with live RAM/CPU stats, inline SVG QR codes, and 1-click controls.

## Non-Goals

- Raw SSH / SFTP / Cursor Remote access for workers (owner keeps root SSH; workers use `srv` PC + Web).
- Sharing owner's `/root` AI agent tokens with workers (each worker authenticates their own agents in their isolated home directory).
- Multi-node web federation inside a single browser origin in v1 (desktop `srv` aggregates all nodes directly; each node serves its own web UI).

## Approaches Considered

1. **Approach A (Selected): Unified HTTPS/WS Gateway + Per-Worker `srv-worker@<id>` Sandbox.** Drops SSH for workers completely; desktop `srv` and mobile web share one persistent HTTPS/WS protocol with per-worker tokens and structured root provisioning. Delivers fastest UX, 1-command onboarding, instant revocation, strict systemd sandboxing, and seamless multi-node scaling.
2. **Approach B (Rejected): Full Linux SSH accounts + `hidepid=2` + `srv-worker@<id>`.** Allows raw SSH/IDE but loses systemd `InaccessiblePaths`/`PrivateTmp`/`NoNewPrivileges` on direct SSH shells, complicates onboarding (`ssh-keygen`/`authorized_keys`), and retains slow SSH spawning.
3. **Approach C (Rejected): Single shared `srv-web` user + single `team_key`.** Cannot attribute sessions to individuals, isolate workers from each other, or revoke one worker without resetting everyone.

## Constraints

- **Go 1.24, zero new external Go dependencies** (use stdlib + existing `gorilla/websocket`, `gopkg.in/yaml.v3`, `skip2/go-qrcode`, `charmbracelet/*`).
- **Zero npm/bundler step** for web assets; all frontend files remain embedded via `//go:embed assets` in `internal/web`.
- **100% backwards-compatible** with existing `srv` SSH hosts, existing `web.yaml` configs (`team_key` continues to work if present), and all existing tests (`go test -race ./...`).
- **Security invariants:**
  - Worker slug strictly `^[a-z][a-z0-9_-]{1,20}$`.
  - Non-owner requests to `/api/admin/*` ALWAYS return `404`.
  - Constant-time token comparison (SHA-256 + `subtle.ConstantTimeCompare`).
  - Path validation in `dirs.go` & `hub.go` prevents traversal outside `~` and `allowed_dirs`.
  - `config.yaml` written with `0600` whenever any server contains `token`.
  - Live `srv1` host is NOT modified automatically without explicit user confirmation after verification.

## Phased Architecture

1. **Task 1 — Per-Worker Grant Store, Token/Cookie Auth & Policy Enforcement (`internal/web`)**: `grants.go`, Bearer + Cookie auth, per-grant instant WS retirement, `X-Srv-Policy` enforcement in worker (`dirs.go`, `hub.go`, `access.go`, `server.go`), and multi-worker socket routing in `srv-gate`.
2. **Task 2 — Root Admin Provisioner & Multi-Node Deploy (`internal/web/provision*.go`, `deploy/srv-node.sh`)**: Structured `--admin-socket` in `srv-personal`, `provisionBackend` interface + Linux implementation (useradd, `srv-worker@.service`, cgroup2 limits, `nftables` UID set, `setfacl`, live cgroup stats), `deploy/srv-node.sh`, and `srv deploy-node`.
3. **Task 3 — Gateway Admin HTTP API, QR Endpoint & Realtime `/api/events` Push (`internal/web/admin_api.go`, `internal/web/events.go`)**: Full CRUD + rotate + kick + QR SVG on `/api/admin/grants`, realtime WebSocket event broadcaster `/api/events` replacing polling, and 60fps desktop web streaming.
4. **Task 4 — Fast HTTPS/WS Node Client & `srv join` / `srv access` CLI (`internal/nodeclient/`, `internal/config/`, `cmd/srv/`)**: `Server.URL`/`Server.Token` config support, persistent HTTP/2 + WS client implementing `paneProcess`, `srv join <link>`, and `srv access` CLI commands.
5. **Task 5 — Desktop `srv` Multi-Node Integration (`internal/workspace/`, `internal/ui/`, `internal/launcher/`)**: Wire `nodeclient` seamlessly into `workspace/pane.go`, `ui/sessions.go`, `ui/model.go`, `launcher/plan.go`, and `launcher/image.go` (PNG upload over HTTPS), plus worker labels on owner's session list.
6. **Task 6 — Fast Responsive Web Dashboard & Access Control UI (`internal/web/assets/`)**: WebSocket `/api/events` client, cached xterm instance pool for 0ms tab switches, desktop sidebar + mobile sheets layout, and complete **«Доступы»** admin view with create/edit/limits/QR/copy-join/pause/kick/delete.
