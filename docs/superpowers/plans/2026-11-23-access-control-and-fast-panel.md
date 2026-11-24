# SRV Multi-Node Access Control, Fast Transport & Dashboard Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build per-worker OS-isolated access management (create, grant, pause, kick, rotate, restrict/expand, delete), a blazing-fast unified HTTPS/WS transport for desktop `srv` + mobile web (multi-node ready with `srv join` and `srv deploy-node`), and a responsive real-time web dashboard with cached terminal switching.

**Architecture:** `srv-gate` stays unprivileged and authenticates owner + per-worker tokens (`grants.json`, `0600`) via Cookie or `Authorization: Bearer`, routing each worker to its own `srv-worker@<id>` Unix socket (or fallback team socket) while forwarding signed policy headers (`X-Srv-Policy`). Privileged Linux provisioning (users, systemd `srv-worker@.service`, cgroup2 limits, `nftables` UID set, `setfacl`) lives behind a strictly structured `--admin-socket` in root-owned `srv-personal`. Desktop `srv` uses a persistent HTTP/2+WS `internal/nodeclient` for nodes with `url`+`token` while preserving SSH fallback for plain servers, and the web UI replaces 1.4s polling with `/api/events` WebSocket push plus a pooled xterm cache.

**Tech Stack:** Go 1.24, stdlib `net/http`, `gorilla/websocket`, `gopkg.in/yaml.v3`, `github.com/skip2/go-qrcode`, `charmbracelet/*`, vanilla ES2022 + modern CSS embedded via `//go:embed assets`, Linux systemd 255 / cgroup v2 / nftables / setfacl.

**Spec:** `docs/superpowers/specs/2026-11-23-access-control-and-fast-panel-design.md`

## Global Constraints

- Go 1.24; add ZERO new external Go dependencies (`go.mod` dependencies stay unchanged).
- Zero npm/bundler step for frontend assets; all web UI files stay in `internal/web/assets/` and load via `//go:embed assets`.
- Worker ID slug MUST match `^[a-z][a-z0-9_-]{1,20}$`.
- Non-owner requests to any `/api/admin/*` route MUST return HTTP `404` without touching admin upstream.
- All token comparisons MUST use SHA-256 + `crypto/subtle.ConstantTimeCompare`.
- `grants.json` and any `config.yaml` containing tokens MUST be written atomically with mode `0600`.
- Worker directory enforcement MUST reject path traversal outside `~` and `allowed_dirs` (cleaning paths and resolving symlinks when target exists).
- Existing `team_key` configs, existing SSH-only `config.yaml` servers, and all existing tests MUST remain 100% backwards-compatible.
- Do NOT execute destructive or live-host changes against `srv1` (`95.133.236.222`) during implementation; all verification runs locally in the worktree.

## Review Focus

- **Stale/revoked worker WebSocket stays open:** Pausing, rotating, revoking, or deleting a grant MUST close active WebSockets for that grant immediately (not wait for next HTTP request) — pinned in Task 1 & Task 3 tests.
- **Directory traversal or symlink escape in worker `dirs` / `sessions`:** Relative `..`, prefix-collision paths (`/srv/shared-secret` vs `/srv/shared`), or symlinks escaping `allowed_dirs` MUST be rejected — pinned in Task 1 tests.
- **Owner desktop/CLI `desktop-session` / custom args over HTTPS:** `POST /api/sessions` with `args` MUST honor `allowed_agents` / `allow_shell` for workers (workers cannot bypass agent whitelist via arbitrary `args`) while allowing owner presets (`agy`, `claude`, `codex`, `opencode`, `jcode`) — pinned in Task 1 & Task 4 tests.
- **Admin socket exposure to workers:** A valid worker Bearer token or Cookie calling `/api/admin/grants`, `/api/admin/grants/{id}`, `/api/events` (grant events) MUST get `404` / never receive other workers' data or owner sessions — pinned in Task 3 tests.
- **Config file permissions & multi-server preservation on `srv join`:** Running `srv join` MUST preserve existing servers/presets in `config.yaml`, write with mode `0600`, and work identically for owner and worker URLs — pinned in Task 4 tests.

---

### Task 1: Per-Worker Grant Store, Auth & Policy Enforcement

**Files:**
- Create: `internal/web/grants.go`
- Create: `internal/web/grants_test.go`
- Modify: `internal/web/access.go`
- Modify: `internal/web/server.go`
- Modify: `internal/web/hub.go`
- Modify: `internal/web/dirs.go`
- Modify: `internal/web/cli.go`
- Modify: `internal/web/zones.go`
- Modify: `internal/sessionwire/wire.go`

**Interfaces:**
- Produces:
  - `Grant`, `GrantPolicy`, `GrantStore` in `internal/web/grants.go`:
    - `ValidWorkerID(id string) bool` (`^[a-z][a-z0-9_-]{1,20}$`)
    - `NewGrantStore(path string) (*GrantStore, error)`
    - `(g *GrantStore) List() []Grant`
    - `(g *GrantStore) Get(id string) (Grant, bool)`
    - `(g *GrantStore) MatchToken(token string) (Grant, bool)`
    - `(g *GrantStore) Upsert(gr Grant) error`
    - `(g *GrantStore) Delete(id string) (Grant, bool, error)`
    - `(g *GrantStore) RetireChan(id string) <-chan struct{}`
    - `(g *GrantStore) Retire(id string)` (closes & replaces per-grant channel to disconnect live WS immediately)
  - `viewer` extended in `internal/web/access.go` with `policy *GrantPolicy` and `channel string` (`"web"` | `"desktop"`).
  - `Info.Worker string \`json:"worker,omitempty"\`` in `internal/web/hub.go` and `internal/sessionwire/wire.go`.
  - `server.authViewer(r *http.Request) (viewer, bool)` supporting both `Authorization: Bearer <token>` and signed cookies (`owner:<exp>` or `worker:<exp>:<grantID>:<tokenVersion>` or legacy `team:<exp>:<browserID>`).
  - Dynamic worker proxy pool on `server`: `(s *server) workerProxyFor(id, socket string) *httputil.ReverseProxy` and `(s *server) allWorkerProxies() []namedWorker` so `srv-gate` aggregates `srv-personal` + legacy `s.proxy` + every active grant's dedicated Unix socket.
  - `zones.adminUpstream string` and `zones.adminSocket string` fields in `internal/web/zones.go` (wired to flags in `cli.go` for Task 2).

- [ ] **Step 1: Write failing tests in `internal/web/grants_test.go`**

Test cases to include:
- `TestGrantStoreCRUDAndRetire`: create grant, reload from disk (`0600` mode check), `MatchToken` constant-time match, `Retire("vasya")` closes `RetireChan("vasya")` immediately, `Delete` removes grant.
- `TestBearerAndCookieAuthAndInstantRevoke`: owner Bearer token, worker Bearer token (`allow_desktop` false rejects Bearer; `allow_web` false rejects cookie login), paused/revoked/expired worker rejected with 401, live WS disconnects when `store.Retire(id)` fires.
- `TestWorkerPolicyEnforcement`:
  - `AllowedDirs`: worker allowed `~/work` and `/tmp/proj-a` can list/launch inside them, CANNOT list/launch `/tmp/proj-a-secret`, `~/work/../../etc`, or a symlink pointing outside `allowed_dirs`.
  - `AllowedAgents` & `AllowShell`: worker with `AllowedAgents: ["claude"]`, `AllowShell: false` sees only `claude` in `/api/catalog`, gets 403 launching `codex` or `shell` or `POST .../shell` or arbitrary `desktop` `args`.
  - `MaxSessions`: worker with `MaxSessions: 1` gets 429 on second active session.
  - `ReadOnly`: worker with `ReadOnly: true` can view stream but gets 403/404 on input/close/restart/create.
  - `OwnerVisibility`: owner sees all sessions from personal + all worker sockets tagged with `Info.Worker = grant.ID`, and has `ReadOnly: false` on all of them; worker A cannot see owner or worker B sessions.

- [ ] **Step 2: Run failing tests**

Run: `go test ./internal/web -run 'TestGrantStore|TestBearerAndCookie|TestWorkerPolicy'`
Expected: FAIL (undefined symbols).

- [ ] **Step 3: Implement `internal/web/grants.go` and update `access.go`, `server.go`, `hub.go`, `dirs.go`, `cli.go`, `zones.go`, `sessionwire/wire.go`**

Key design details:
- `grantsPath()` defaults to `filepath.Join(filepath.Dir(settingsPath()), "grants.json")`.
- `Grant` JSON fields: `id`, `label`, `token`, `token_version` (int incremented on rotate), `status` (`active`|`paused`|`revoked`), `read_only`, `allow_desktop`, `allow_web`, `allow_shell`, `allowed_agents`, `allowed_dirs`, `max_sessions`, `memory_mb`, `cpu_percent`, `socket`, `created_at`, `updated_at`, `expires_at`.
- `Grant.Active(now time.Time) bool` returns true iff `Status == "active"` and (`ExpiresAt == 0 || now.Unix() < ExpiresAt`).
- In `server.go`:
  - `authViewer(r *http.Request) (viewer, bool)`:
    1. Check `Authorization: Bearer <tok>` first (sets `channel: "desktop"`): match `s.cfg.Key` -> `owner`, else `s.grants.MatchToken(tok)` (must be `Active` and `AllowDesktop`), else legacy `s.cfg.TeamKey` -> `team`.
    2. Otherwise check cookie (`channel: "web"`): verify HMAC, parse `owner:<exp>`, `worker:<exp>:<id>:<ver>` (verify grant exists, `Active`, `AllowWeb`, and `ver == grant.TokenVersion`), or legacy `team:<exp>:<browserID>`.
  - `authenticate(...)` accepts owner key, any active worker grant token (`AllowWeb` required -> sets `worker:<exp>:<id>:<ver>` cookie and redirects to `/team/`), or legacy `team_key` / pairing token.
  - Same-origin CSRF check applies only to cookie-authenticated requests (requests authenticated via `Authorization: Bearer` bypass Origin check since browsers never attach Bearer automatically).
  - In `stream(...)`: also select on `grantRetire` channel (from `s.grants.RetireChan(vScope.id)` or worker-side retire) so revoking/pausing/rotating a grant closes live WebSockets immediately!
- In `access.go` & `cli.go`:
  - `gateway(...)` routes:
    - For `owner`: `GET /api/sessions` aggregates `s.ownerProxy` (tagged `Worker: ""`) + legacy `s.proxy` (tagged `Worker: "team"` if non-empty) + every grant's dedicated socket proxy (tagged `Worker: grant.ID`). Supports `?worker=<id>` or `?execution=team` on `catalog`/`dirs`/`sessions POST` so owner can launch inside a specific worker's sandbox too.
    - For `worker` (`role == "team"` with grant): routes exclusively to `s.workerProxyFor(grant.ID, grant.Socket)` (falling back to `s.proxy` when `grant.Socket == ""`), attaches `X-Srv-Policy` header (JSON `GrantPolicy`), and NEVER falls back to `s.ownerProxy` unless session is explicitly `Shared` (read-only stream only).
  - Allow `POST /api/sessions` with optional `Args []string` and `CreateDir bool` on `Launch` struct so desktop HTTPS clients can launch custom presets:
    - Owner: allowed.
    - Worker: allowed ONLY if `Args` matches an allowed agent's command from `h.agents` (or `AllowShell` is true for empty args).
- In `dirs.go` & `hub.go`:
  - `pathAllowed(home, target string, allowed []string) bool`: resolves `home` and `target` cleanly (`filepath.Clean`, plus `filepath.EvalSymlinks` on existing path or deepest existing ancestor), checks `isWithin(resolved, resolvedRoot)` using exact match or `root + string(os.PathSeparator)` prefix so `/tmp/proj-a-secret` never matches `/tmp/proj-a`.
  - When `AllowShell == false`, pass `SRV_NO_FALLBACK_SHELL=1` into the PTY command env and make `hub.go`'s shell script exit instead of calling `finish_shell` when `SRV_NO_FALLBACK_SHELL=1`.
- In `zones.go` & `cli.go`: add `--admin-socket` (on worker/personal) and `--admin-upstream` (on gateway) flags to `srv web` so Task 2 plugs straight in.

- [ ] **Step 4: Run tests to verify pass**

Run: `go test -race ./internal/web ./internal/sessionwire`
Expected: PASS (0 failures, pristine output).

- [ ] **Step 5: Commit**

```bash
git add internal/web/grants.go internal/web/grants_test.go internal/web/access.go internal/web/server.go internal/web/hub.go internal/web/dirs.go internal/web/cli.go internal/web/zones.go internal/sessionwire/wire.go
git commit -m "feat(web): add per-worker grants, bearer auth, and policy enforcement"
```

---

### Task 2: Root Admin Provisioner & Multi-Node Deploy (`srv-node.sh` + `srv deploy-node`)

**Files:**
- Create: `internal/web/provision.go`
- Create: `internal/web/provision_linux.go`
- Create: `internal/web/provision_other.go`
- Create: `internal/web/provision_test.go`
- Create: `deploy/srv-node.sh`
- Modify: `internal/web/cli.go`
- Modify: `internal/web/setup.go`
- Modify: `cmd/srv/main.go`

**Interfaces:**
- Consumes: `ValidWorkerID(id string) bool` and `zones.adminSocket` from Task 1.
- Produces:
  - `ProvisionRequest`, `UpdateLimitsRequest`, `DeleteWorkerRequest`, `WorkerStats` in `internal/web/provision.go`.
  - `provisionBackend` interface + `linuxProvisioner` (`provision_linux.go`) + `adminHandler(b provisionBackend) http.Handler`:
    - `POST /admin/workers/ensure` -> `{socket, uid, home}`
    - `POST /admin/workers/update` -> `204`
    - `POST /admin/workers/freeze` -> `204`
    - `POST /admin/workers/unfreeze` -> `204`
    - `POST /admin/workers/kick` -> `204`
    - `POST /admin/workers/delete` -> `204`
    - `GET /admin/workers/stats` -> `map[string]WorkerStats` (`memory_bytes`, `cpu_usec`, `active`, `uid`)
  - `DeployNode(args []string) error` in `internal/web/setup.go` wired to `srv deploy-node` in `cmd/srv/main.go`.
  - `deploy/srv-node.sh` idempotent Linux node bootstrap script (systemd `srv-personal.service` with `--admin-socket`, `srv-worker@.service` template with full sandbox, `srv-public.service` with `--admin-upstream`, `srv-team-net.service` with dynamic `nftables` `blocked_uids` set, Caddy HTTPS).

- [ ] **Step 1: Write failing tests in `internal/web/provision_test.go`**

Test cases:
- `TestAdminHandlerValidation`: invalid worker IDs (`../root`, `UPPER`, `a;rm`, empty) rejected with 400; invalid paths in `AllowedDirs` (relative, containing NUL/control chars, `/root`, `/var/lib/srv-gate`, `/etc`) rejected with 400; negative/absurd `MemoryMB`/`CPUPercent` clamped or rejected with 400.
- `TestAdminHandlerLifecycle`: with fake `provisionBackend`, `ensure` -> `update` -> `freeze` -> `unfreeze` -> `kick` -> `stats` -> `delete` calls exact backend methods with validated fields and returns expected JSON/status codes.
- `TestLinuxProvisionerCommands`: verify `linuxProvisioner` with injected command runner (`runFn`) generates exact safe argv (no shell interpolation!) for `useradd`, `install -d`, `systemctl set-property`, `nft add element inet srv_team_local blocked_uids { <uid> }`, `setfacl`, `systemctl stop/disable`, and rejects protected paths (`/root`, `/etc`, `/var/lib/srv-gate`, `/var/lib/srv-owner-gate`).
- `TestDeployNodeScriptSyntax`: run `sh -n deploy/srv-node.sh` in test to verify POSIX shell syntax.

- [ ] **Step 2: Run failing tests**

Run: `go test ./internal/web -run 'TestAdminHandler|TestLinuxProvisioner|TestDeployNode'`
Expected: FAIL.

- [ ] **Step 3: Implement `provision.go`, `provision_linux.go`, `provision_other.go`, `deploy/srv-node.sh`, wire `--admin-socket` in `cli.go` and `srv deploy-node` in `setup.go` + `cmd/srv/main.go`**

Key design details:
- Linux username for worker `<id>`: `srv-u-<id>`, home `/home/srv-u-<id>` (`0700`), worker socket `/run/srv-workers/<id>/pty.sock` (dir owned `srv-u-<id>:srv-gate`, mode `2750`).
- `linuxProvisioner` runs commands directly via `exec.CommandContext` (NEVER `sh -c`), enforcing strict argument validation on worker ID, UID, limits, and paths.
- `deploy/srv-node.sh`:
  - Uses `//go:embed` or ships at `deploy/srv-node.sh` (also embed `deploy/srv-node.sh` via a tiny helper or embed copy in `internal/web/` so `srv deploy-node` works from any directory!).
  - Creates `srv-worker@.service` template with:
    - `User=srv-u-%i`, `Group=srv-u-%i`, `WorkingDirectory=/home/srv-u-%i`
    - `Delegate=yes`, `Environment=SRV_PTY_CGROUP=1`
    - `ProtectProc=invisible`, `PrivateTmp=yes`, `NoNewPrivileges=yes`, `RestrictSUIDSGID=yes`
    - `InaccessiblePaths=-/root -/var/lib/srv-gate -/var/lib/srv-owner-gate -/opt -/srv/project-archives`
    - `ExecStartPre=+/usr/bin/install -d -o srv-u-%i -g srv-gate -m 2750 /run/srv-workers/%i`
    - `ExecStart=/usr/local/lib/srv-web/srv web --worker-socket /run/srv-workers/%i/pty.sock`
  - Creates `nftables` table `inet srv_team_local` with dynamic `set blocked_uids { type uid; }` blocking loopback TCP ports `2019, 18787` for `meta skuid @blocked_uids`.
  - Updates `srv-personal.service` to pass `--admin-socket /run/srv-personal-ipc/admin.sock` and `srv-public.service` to pass `--admin-upstream /run/srv-personal-ipc/admin.sock`.
  - Prints JSON or key line `SRV_NODE_JOIN=https://<domain>/?key=<owner_key>` so `srv deploy-node HOST` can auto-register the node in local `~/.config/srv/config.yaml`!

- [ ] **Step 4: Run tests to verify pass**

Run: `go test -race ./internal/web && sh -n deploy/srv-node.sh`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add internal/web/provision.go internal/web/provision_linux.go internal/web/provision_other.go internal/web/provision_test.go deploy/srv-node.sh internal/web/cli.go internal/web/setup.go cmd/srv/main.go
git commit -m "feat(web): add root worker provisioner, systemd sandbox template, and deploy-node"
```

---

### Task 3: Gateway Admin API, QR SVG Endpoint & Realtime `/api/events` Push

**Files:**
- Create: `internal/web/admin_api.go`
- Create: `internal/web/events.go`
- Create: `internal/web/admin_api_test.go`
- Modify: `internal/web/server.go`
- Modify: `internal/web/cli.go`
- Modify: `internal/web/access.go`

**Interfaces:**
- Consumes: `GrantStore` (Task 1), `adminHandler` endpoints `/admin/workers/*` (Task 2), `zones.adminUpstream`.
- Produces:
  - Owner-only HTTP API on `srv-gate` (non-owner -> `404`):
    - `GET /api/admin/grants` -> `[]GrantView` (grant fields + `web_url`, `join_cmd`, `sessions` count, `stats *WorkerStats`)
    - `POST /api/admin/grants` -> `GrantView` (creates grant, calls admin provisioner if configured, returns `201`)
    - `PATCH /api/admin/grants/{id}` -> `GrantView` (updates fields, calls provisioner `update`/`freeze`/`unfreeze` if configured, calls `Retire(id)` if paused/revoked)
    - `POST /api/admin/grants/{id}/rotate` -> `GrantView` (new token, `TokenVersion++`, calls `Retire(id)`)
    - `POST /api/admin/grants/{id}/kick` -> `204` (closes all active sessions for that worker + calls `Retire(id)` + calls provisioner `kick` if configured)
    - `GET /api/admin/grants/{id}/qr.svg` -> `image/svg+xml` crisp QR code of `web_url`
    - `DELETE /api/admin/grants/{id}` -> `204` (supports `?purge=1`, closes sessions, calls `Retire(id)`, calls provisioner `delete` if configured, deletes grant)
  - Realtime WebSocket push `GET /api/events` (authenticated owner or worker):
    - Sends initial snapshot `{type: "sessions", sessions: [...]}` (and `{type: "grants", grants: [...]}` for owner), then pushes diffs whenever sessions or grants change (triggered by event hub broadcast + lightweight change watcher), and disconnects immediately on grant `Retire`.
  - 60fps desktop browser stream pacing: in `server.go` `stream(...)`, use `time.Second / 60` when `r.URL.Query().Get("fps") == "60"` or `desktop == true`.

- [ ] **Step 1: Write failing tests in `internal/web/admin_api_test.go`**

Test cases:
- `TestAdminGrantsAuthBoundary`: worker Bearer token & worker cookie calling `GET/POST /api/admin/grants`, `PATCH/DELETE /api/admin/grants/vasya`, `GET /api/admin/grants/vasya/qr.svg` ALL receive `404`.
- `TestAdminGrantsCRUDWithProvisioner`: with a local test Unix socket running `adminHandler(fakeBackend)`, owner creates `vasya` (`201`, gets `web_url`, `join_cmd`, `socket` populated), lists grants (sees live `stats`), updates `memory_mb`/`allowed_dirs`/`status: "paused"` (retires active WS!), rotates token (old token fails immediately, new token works), kicks, fetches `qr.svg` (valid `<svg` response), deletes with `?purge=1`.
- `TestEventsWebSocketPush`: owner connects to `/api/events`, receives initial `sessions` + `grants` frames, creates a grant via `POST /api/admin/grants`, receives pushed `grants` update within 200ms without polling; worker connects to `/api/events`, receives only their own `sessions` (NEVER `grants` or owner sessions), and connection closes immediately when owner pauses that worker.

- [ ] **Step 2: Run failing tests**

Run: `go test ./internal/web -run 'TestAdminGrants|TestEventsWebSocket'`
Expected: FAIL.

- [ ] **Step 3: Implement `admin_api.go`, `events.go`, and wire routes in `server.go`, `cli.go`, `access.go`**

Key design details:
- Keep `qr.svg` dependency-free using `qrcode.New(url, qrcode.Medium)` -> `qr.Bitmap()` rendered to minimal crisp `<svg viewBox="0 0 N N">` path/rects (~20 lines, sharp at any DPI).
- `eventHub` in `events.go`: fan-out pub/sub (`subscribe()` returns channel, `notify()` non-blocking signal) triggered on grant mutations and session lifecycle changes, plus a 1s fallback coalescing check for session `updated`/`waiting` transitions on remote workers so `/api/events` stays accurate with near-zero CPU.
- `join_cmd` format: `srv join '<web_url>'`.

- [ ] **Step 4: Run tests to verify pass**

Run: `go test -race ./internal/web`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add internal/web/admin_api.go internal/web/events.go internal/web/admin_api_test.go internal/web/server.go internal/web/cli.go internal/web/access.go
git commit -m "feat(web): add owner admin grants API, QR SVG, and /api/events WebSocket push"
```

---

### Task 4: Fast HTTPS/WS Node Client, Config Support, `srv join` & `srv access` CLI

**Files:**
- Modify: `internal/config/config.go`
- Create: `internal/config/config_node_test.go`
- Create: `internal/nodeclient/client.go`
- Create: `internal/nodeclient/attach.go`
- Create: `internal/nodeclient/join.go`
- Create: `internal/nodeclient/access_cli.go`
- Create: `internal/nodeclient/client_test.go`
- Modify: `cmd/srv/main.go`

**Interfaces:**
- Consumes: `srv-gate` HTTP + WS APIs (`/api/catalog`, `/api/dirs`, `/api/sessions`, `/api/sessions/{id}/stream?v=2&client=desktop`, `/api/sessions/{id}/png`, `/api/admin/grants/*`) from Tasks 1 & 3; `sessionwire.Info`, `ptyio.Size`.
- Produces:
  - `config.Server.URL string` (`yaml:"url,omitempty"`), `config.Server.Token string` (`yaml:"token,omitempty"`), `(h Server) IsNode() bool`, `config.UpsertNode(path string, srv Server) error` (preserves existing servers/presets, writes `0600`).
  - `nodeclient.For(h config.Server) *Client` (reuses pooled HTTP/2 `http.Client` per URL+Token!).
  - `(c *Client) Catalog(ctx) (Catalog, error)`
  - `(c *Client) ListSessions(ctx, preview bool) ([]sessionwire.Info, error)`
  - `(c *Client) ListDirs(ctx, path string) (FolderListing, error)`
  - `(c *Client) CreateSession(ctx, req CreateRequest) (sessionwire.Info, error)`
  - `(c *Client) ChangeSession(ctx, id, op string) error`
  - `(c *Client) UploadPNG(ctx, sessionID string, data []byte) (string, error)`
  - `(c *Client) AttachSession(id string, size ptyio.Size) (*Attachment, error)` — implements `io.ReadWriteCloser`, `Wait() error`, `PID() int`, `Resize(ptyio.Size) error` (`workspace.paneProcess`!).
  - `nodeclient.Join(args []string, configPath string, out io.Writer) error` -> `srv join <link> [--alias name]`
  - `nodeclient.AccessCLI(args []string, configPath string, out io.Writer) error` -> `srv access list|add|set|pause|resume|kick|rotate|rm`

- [ ] **Step 1: Write failing tests in `internal/config/config_node_test.go` and `internal/nodeclient/client_test.go`**

Test cases:
- `TestUpsertNodePreservesExistingAndMode0600`: adds `srv1` (`url` + `token`), then adds `srv2` (`url` + `token`) -> both present, presets intact, file permissions `0600`, updates existing alias in place if re-joined.
- `TestNodeClientSessionAndAttach`: spins up an `httptest.NewTLSServer` (or `httptest.NewServer` via injectable client) mocking/wrapping the real `web` server handlers -> verifies `Catalog`, `ListSessions`, `ListDirs`, `CreateSession`, `AttachSession` (reads initial snapshot + live output, writes input bytes, resizes, exits cleanly on `Close`), `ChangeSession`, `UploadPNG`, and Bearer header presence.
- `TestJoinParsesQueryAndHashAndSavesConfig`: tests `srv join https://host/?key=tok` and `https://host/#join=tok`, verifies `GET /api/catalog` check, saves node to temp `config.yaml` with `0600`.
- `TestAccessCLILifecycle`: exercises `srv access add`, `list`, `set`, `pause`, `resume`, `rotate`, `kick`, `rm` against test HTTP server.

- [ ] **Step 2: Run failing tests**

Run: `go test ./internal/config ./internal/nodeclient`
Expected: FAIL.

- [ ] **Step 3: Implement `config.go` additions, `internal/nodeclient/*`, and wire `join` + `access` in `cmd/srv/main.go`**

Key design details:
- `Attachment` in `internal/nodeclient/attach.go` connects directly to `ws(s)://<host>/api/sessions/<id>/stream?v=2&client=desktop` with `Authorization: Bearer <token>`, formats incoming desktop frames identically to `writeDesktopFrame` into an `os.Pipe()` reader so `workspace.pane` consumes it natively with zero SSH process overhead!
- Keep `http.Client` pooled in a package-level map keyed by `url` with HTTP/2 + `MaxIdleConnsPerHost: 16` + `IdleConnTimeout: 90s` so repeated calls take single-digit milliseconds.
- `config.Atomic` already writes `0600` (verify in `config.go` and ensure `UpsertNode` uses `WithLock` + `Atomic`).

- [ ] **Step 4: Run tests to verify pass**

Run: `go test -race ./internal/config ./internal/nodeclient ./cmd/srv`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add internal/config/config.go internal/config/config_node_test.go internal/nodeclient/ cmd/srv/main.go
git commit -m "feat(client): add fast HTTPS/WS nodeclient, srv join, and srv access CLI"
```

---

### Task 5: Desktop `srv` Multi-Node Integration (Workspace, UI, Launcher, PNG Upload)

**Files:**
- Modify: `internal/workspace/pane.go`
- Modify: `internal/workspace/engine.go` (or wherever `ssh.KillSession`/`ssh.ChangeSession` are called — check all callers first!)
- Modify: `internal/workspace/input.go` (rebind wizard toggle from `Alt+S` to `Alt+P` so `Alt+S` passes straight through to `agy` swarm board)
- Modify: `internal/workspace/view.go` (`Alt+S · Проекты` -> `Alt+P · Проекты`)
- Modify: `tests/overlay-x11.sh`, `README.md` (`Alt+S` -> `Alt+P`)
- Modify: `internal/workspace/keys_test.go` (test `Alt+P` toggles wizard and `Alt+S` forwards `\x1bs` to active pane)
- Modify: `internal/ui/sessions.go`
- Modify: `internal/ui/model.go`
- Modify: `internal/ui/board.go`
- Modify: `internal/launcher/plan.go`
- Modify: `internal/launcher/image.go`
- Create: `internal/launcher/node_test.go`

**Interfaces:**
- Consumes: `config.Server.IsNode()`, `nodeclient.For(h)` from Task 4; `sessionwire.Info.Worker` from Task 1.
- Produces:
  - Seamless dual-transport dispatch across the desktop app: whenever a `config.Server` has `IsNode() == true`, listing sessions, previews, directory discovery, creating sessions, attaching panes, killing/restarting/shelling sessions, and `Alt+V` PNG paste ALL run over persistent HTTPS/WS (`nodeclient`) with ZERO `ssh` process forks!
  - Legacy SSH servers (`IsNode() == false`) keep using `internal/ssh` untouched.
  - Desktop session list & grid (`ui/sessions.go`, `ui/board.go`) show `[worker]` badge on worker sessions so owner immediately sees which worker owns each session.
  - `terminal.Spec` carries `Host` (already does); `workspace` loads server config (or looks up `config.Load(config.DefaultPath())` once/cached) to pick `nodeclient.AttachSession` vs `ssh.AttachSession`.

- [ ] **Step 1: Grep all call sites of `ssh.ListSessions`, `ssh.PreviewSessions`, `ssh.AttachSession`, `ssh.KillSession`, `ssh.ChangeSession`, `CreateSession`, `ssh.Inspect`, `ssh.Scan` across `internal/workspace`, `internal/ui`, `internal/launcher`, `cmd/srv`**

- [ ] **Step 2: Write failing tests in `internal/launcher/node_test.go` and `internal/ui/sessions_node_test.go`**

Test cases:
- `TestLauncherCreateSessionUsesNodeClient`: verifies creating a session for a `Server{Host: "srv1", URL: ts.URL, Token: "tok"}` hits HTTPS `POST /api/sessions` (not `ssh`) and returns session ID.
- `TestUIActiveOptionsShowsWorkerLabel`: verifies `Model.activeOptions()` renders worker badge (e.g. `vasya`) when `sessionwire.Info.Worker != ""` and omits it for owner sessions.
- `TestNodeScanAndInspect`: verifies `ui` folder browsing / session refresh for an `IsNode()` server calls `nodeclient.ListDirs` / `nodeclient.ListSessions` with zero SSH invocations.

- [ ] **Step 3: Run failing tests**

Run: `go test ./internal/launcher ./internal/ui -run 'TestLauncherCreateSession|TestUIActiveOptions|TestNodeScan'`
Expected: FAIL.

- [ ] **Step 4: Wire `nodeclient` into `workspace`, `ui`, `launcher`, and `cmd/srv` (`srv run`)**

Key design details:
- For `PasteImage` (`internal/launcher/image.go`): if the target window's server `IsNode()`, upload the PNG bytes directly via `nodeclient.For(srv).UploadPNG(win.SessionID, data)` and send the returned remote path to the pane — instant, no `ssh`/`scp`!
- For `workspace/pane.go`: if `h, ok := cfg.Host(s.Host); ok && h.IsNode()`, call `nodeclient.For(h).AttachSession(s.SessionID, size)` instead of `ssh.AttachSession`.
- For `ui/sessions.go` & `ui/model.go`: if `h.IsNode()`, call `nodeclient.For(h).ListSessions`, `ListDirs`, `KillSession`/`ChangeSession` (`close`, `restart`, `shell`).

- [ ] **Step 5: Run tests to verify pass**

Run: `go test -race ./...`
Expected: PASS across entire repository.

- [ ] **Step 6: Commit**

```bash
git add internal/workspace/ internal/ui/ internal/launcher/ cmd/srv/
git commit -m "feat(desktop): route node servers over persistent HTTPS/WS and show worker badges"
```

---

### Task 6: Blazing-Fast Responsive Web Dashboard & Access Control UI

**Files:**
- Create: `internal/web/assets/access.js`
- Modify: `internal/web/assets/index.html`
- Modify: `internal/web/assets/style.css`
- Modify: `internal/web/assets/app.js`
- Modify: `internal/web/server.go` (allow serving `access.js` for authenticated users)
- Create: `internal/web/ui_assets_test.go`

**Interfaces:**
- Consumes:
  - `/api/events` WebSocket push (Task 3)
  - `/api/admin/grants`, `/api/admin/grants/{id}`, `/api/admin/grants/{id}/rotate`, `/api/admin/grants/{id}/kick`, `/api/admin/grants/{id}/qr.svg` (Task 3)
  - `/api/sessions/{id}/stream?v=2&fps=60` (Task 3)
  - `Info.Worker` field on sessions (Task 1)
- Produces:
  - Embedded responsive web dashboard with:
    1. **WebSocket `/api/events` realtime sync** (eliminates 1.4s polling; falls back gracefully on disconnect with exponential backoff).
    2. **Pooled `xterm.Terminal` cache (`termPool` Map of up to 8 live session instances)** so switching between active sessions is instantaneous (0ms, no `dispose()` + reconnect flicker!).
    3. **Desktop sidebar (`>= 900px`) + Mobile responsive layout (`< 900px`)**:
       - Sidebar shows top nav (`Терминалы`, `Сетка`, and owner-only `Доступы`), **Мои (root)** session group, and **Команда** grouped by `s.worker` with live status dot, waiting alert badge, and quick `+` launch.
       - Mobile preserves the ergonomic header pill, bottom sheets, touch trackpad, and composer, plus quick access to **Доступы** from header/menu for owner.
    4. **Owner «Доступы» Access Control Center (`access.js`)**:
       - Live summary header + **«+ Новый доступ»** button.
       - Worker cards with status pill (`Активен` / `Пауза` / `Отозван`), live session count, RAM/CPU usage bar (when stats present), folder & agent tags, and 1-click actions: **Сессии** (jump to worker's live terminal), **Пауза/Включить**, **Кик**, **Права**, **Приглашение / QR**, **Перевыпустить**, **Удалить**.
       - Create/Edit modal: name/ID, label, role quick-presets (`Агенты`, `Полный`, `Только просмотр`), agent toggle chips, shell toggle, desktop/web toggles, allowed dirs editor, max sessions, RAM (MB), CPU (%).
       - Invite modal: inline SVG QR (`/api/admin/grants/{id}/qr.svg`), 1-click copy web link, 1-click copy `srv join '...'` command.
    5. **Visual craft**: dark refined palette (deep slate `#11121a` / surface `#181a24` / elevated `#202331`, crisp hairline borders, violet/emerald/amber semantic accents, tabular numerals, smooth micro-transitions, accessible contrast & focus rings).

- [ ] **Step 1: Write failing tests in `internal/web/ui_assets_test.go`**

Test cases:
- `TestWebAssetsServedAndProtected`: verifies authenticated owner gets `200` for `access.js` and `index.html` containing sidebar + access view containers (`id="sidebar"`, `id="access-view"`), while unauthenticated request gets `404` for `access.js` and `app.js`.
- `TestWebJSNoSyntaxErrors`: if `node --check` is available in PATH, runs `node --check` on `app.js` and `access.js` to catch any JS syntax error automatically.

- [ ] **Step 2: Run failing tests**

Run: `go test ./internal/web -run 'TestWebAssets|TestWebJS'`
Expected: FAIL (`access.js` not found / not served).

- [ ] **Step 3: Implement `access.js`, update `index.html`, `style.css`, `app.js`, and add `"access.js"` to the authenticated asset switch in `server.go`**

- [ ] **Step 4: Run tests & verify build**

Run: `go test -race ./... && go vet ./... && ./build.sh`
Expected: PASS, vet clean, binary builds cleanly.

- [ ] **Step 5: Commit**

```bash
git add internal/web/assets/ internal/web/server.go internal/web/ui_assets_test.go
git commit -m "feat(web-ui): add real-time event push, pooled xterm switching, desktop sidebar, and Access Control UI"
```
