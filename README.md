<div align="center">

<img src="desktop/assets/srv-desktop.svg" alt="SRV" width="80" height="80" />

# SRV

**Native GPU workspace (Rust + GPUI), web console, and TUI multiplexer for remote AI coding agents and SSH servers**

[![Release](https://img.shields.io/github/v/release/MiracleWeb3/srv?style=flat-square&color=0078D4&label=Release)](https://github.com/MiracleWeb3/srv/releases/latest)
[![Rust GPUI](https://img.shields.io/badge/Desktop-Rust%20%2B%20GPUI-0078D4?style=flat-square&logo=rust&logoColor=white)](desktop/)
[![Go](https://img.shields.io/badge/Server%20%26%20CLI-Go%201.24+-00ADD8?style=flat-square&logo=go&logoColor=white)](cmd/srv/main.go)
[![Platforms](https://img.shields.io/badge/OS-Windows%20%7C%20Linux%20%7C%20macOS-333333?style=flat-square)](#1-click-install)

</div>

`SRV` is a unified **VS Code-style workspace** for managing remote servers and live PTY sessions of AI coding agents (**Claude Code**, **Agy**, **OpenCode**, **JCode**, **Codex**, **Gemini**, **Shell**).

It ships with a **native `srv-desktop` client built in Rust + GPUI** (~60–80 MB RAM, hardware GPU rendering via Vulkan / DirectX / Metal, zero Electron or WebView), a **web/mobile control panel**, and the **`srv` terminal TUI multiplexer**.

---

## 1-Click Install

This repository is public — all installers and binaries download directly from GitHub Releases with no login required. Every installer includes **both** the native `SRV Desktop` app (with desktop, menu, and taskbar icons) and the `srv` CLI.

| Platform | Installer (1–2 clicks) | How to install |
|---|---|---|
| **Windows (x64)** | [**Download `SRV-Desktop-Setup-x64.exe`**](https://github.com/MiracleWeb3/srv/releases/latest/download/SRV-Desktop-Setup-x64.exe) | Run `.exe` → Next → Done (no admin required; creates Desktop & Start Menu shortcuts and adds `srv` to `PATH`). |
| **Linux (Ubuntu / Debian / Mint)** | [**Download `SRV-Desktop-linux-amd64.deb`**](https://github.com/MiracleWeb3/srv/releases/latest/download/SRV-Desktop-linux-amd64.deb) | Double-click `.deb` or run `sudo apt install ./SRV-Desktop-linux-amd64.deb`. |
| **macOS (Apple Silicon)** | [**Download `SRV-Desktop-macos-arm64.dmg`**](https://github.com/MiracleWeb3/srv/releases/latest/download/SRV-Desktop-macos-arm64.dmg) | Open `.dmg` and drag **SRV.app** into `Applications`. |
| **All release assets** | [**GitHub Releases**](https://github.com/MiracleWeb3/srv/releases/latest) | Portable binaries and `SHA-256` checksum manifests. |

### One-Line Terminal Install

**Linux / macOS:**
```sh
curl -fsSL https://github.com/MiracleWeb3/srv/releases/latest/download/install.sh | sh
```
Installs `srv` and `srv-desktop` to `~/.local/bin`, verifies `SHA-256`, and creates app menu & `~/Desktop` icons on Linux. Pass `--cli-only` on headless servers.

**Windows (PowerShell):**
```powershell
irm https://github.com/MiracleWeb3/srv/releases/latest/download/install.ps1 | iex
```
Installs `srv.exe` and `srv-desktop.exe` to `%LOCALAPPDATA%\SRV`, verifies `SHA-256`, adds to `PATH`, and creates Desktop & Start Menu shortcuts.

---

## Interface

<p align="center">
  <img src="docs/images/srv-workspace.png" alt="SRV Desktop — Code & Agent Split Workspace" width="100%" />
</p>

<p align="center">
  <img src="docs/images/srv-theme-deus-ex.png" alt="SRV Desktop — Built-in Game & Studio Themes" width="49%" />
  <img src="docs/images/srv-theme-katana-zero.png" alt="SRV Desktop — Katana ZERO Theme" width="49%" />
</p>

---

## Features

- **Native Rust + GPUI engine**: single lightweight process with hardware GPU rendering (Vulkan / DirectX / Metal), ~1% idle CPU, instant startup, and native window/taskbar icons on Windows, Linux (X11 `_NET_WM_ICON` + `WM_CLASS` + `.desktop`), and macOS.
- **Fully draggable VS Code workbench**:
  - Drag code and agent tabs freely within a group, between left and right panes, or to the right edge for instant auto-split.
  - Drag the empty tab bar area to swap left and right panes, dock **EXPLORER** left/right, reorder `SERVERS` / `SESSIONS` / `FILES` sections, and smoothly resize width/height splitters. Layout persists automatically.
- **Nested VS Code file explorer**:
  - Lazy directory loading, file-type icons, inline editable path bar, New File / New Folder / Rename / Duplicate / Delete actions, context menus, downloads, and drag-and-drop uploads straight into any remote directory.
- **Live code editor (`EditorPane`)**:
  - WebSocket `/api/files/watch` streams AI agent edits in real time (green/blue/red diff gutter + `Follow Edits` mode), syntax highlighting, `Ctrl+F` search, atomic `Ctrl+S` save, and smooth horizontal scrolling (`Shift + wheel`, trackpad, bottom scrollbar, fixed line-number gutter).
- **Zero-latency typing over high ping**:
  - Binary WebSocket (`TCP_NODELAY`), automatic reconnect, per-row glyph shaping cache, and Mosh-style **Predictive Local Echo** (0 ms visual feedback even at 400–600+ ms RTT).
- **6 built-in themes + global UI Scale (`75%–135%`)**:
  - `Dark Modern`, `Deus Ex: HR`, `Fallout: New Vegas`, `Katana ZERO`, `Half-Life: Black Mesa`, `Warm Obsidian` — switch live with no restart (`Ctrl+,`). Independent fonts and sizes for UI, terminal, and editor.
- **Multi-stream Rust file transfer engine (`desktop/src/transfer/`)**:
  - `1–8 MB` chunks, work-stealing across `4–16` streams, positional `pwrite`/`seek_write` with low RAM (<16 MB), `.srvpart` resume, and `SHA-256` verification.
  - **Direct QUIC/UDP P2P** (`quinn`, UDP `60000–61000` bypassing reverse proxies) with automatic `<1.2s` fallback to **Multi-TCP Parallel HTTP/1.1**.
- **Auto-updates**: background GitHub Releases check with `SHA-256` verification and atomic binary swap for `srv-desktop` and `srv` (`srv update`).
- **One-command server onboarding (`srv add-server`)**: SSH probe, remote `srv` installation, Caddy HTTPS setup, and config sync across Linux, Windows (`%APPDATA%\srv\config.yaml`), and macOS.
- **Team access control (`srv access`)**: isolated workers, CPU/RAM quotas, allowed directories, QR invites, and instant token revocation.

---

## Keyboard Shortcuts (`srv-desktop`)

| Shortcut | Action |
|---|---|
| `Ctrl+K` / `F1` | Command Center (search servers, sessions, and commands) |
| `Ctrl+N` | Start new AI agent or shell session |
| `Ctrl+B` | Toggle Explorer (`SERVERS`, `SESSIONS`, `FILES`) |
| `Ctrl+\` / `Ctrl+D` | Toggle split view (code side-by-side with agent) |
| `Ctrl+Shift+P` | Toggle bottom multi-line Prompt Composer |
| `Ctrl+V` | Paste text or instantly upload clipboard screenshot into active agent |
| `Alt+R` | Rename active session (synced across desktop, web, and TUI) |
| `Ctrl+S` / `Ctrl+Shift+S` | Save open file to server |
| `Ctrl+F` | Find in open file |
| `Shift + wheel` | Horizontal scroll in code editor |
| `Ctrl+,` | Settings (themes, UI Scale, fonts, transfer streams, auto-updates) |
| `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | Zoom active terminal / editor font size |
| `Ctrl+Shift+=` / `Ctrl+Shift+-` | Adjust global UI scale (`75%–135%`) |

---

## CLI Commands

| Command | Description |
|---|---|
| `srv-desktop` | Launch native GPUI desktop workspace |
| `srv` | Open terminal TUI multiplexer |
| `srv add-server user@host` | Onboard a new remote server (probe → install → config) |
| `srv init` | Initial setup for config and SSH aliases |
| `srv panel` | Run local multi-server web panel (`127.0.0.1`) |
| `srv access --web` | Manage workers, quotas, and invites |
| `srv deploy-web srv1 --apply-caddy` | Deploy `srv web` with Caddy HTTPS on a remote server |
| `srv update` | Update `srv` to the latest release with `SHA-256` verification |
| `srv doctor` | Diagnose SSH, PTY, clipboard, and node connectivity |

---

## Building from Source

### Native Desktop (`srv-desktop`)

Requires Rust 1.85+. On Linux also install: `libxkbcommon-dev libxkbcommon-x11-dev libfontconfig1-dev libvulkan-dev`.

```sh
cd desktop
cargo test
cargo build --release
```

### Go CLI & Server (`srv`)

```sh
./build.sh
# or cross-compile all platforms into dist/ with SHA256SUMS:
./scripts/build-release.sh
```

---

## Architecture

```text
cmd/srv/               CLI entry point, TUI, panel, web, onboard, update
internal/
  config/              Shared config (~/.config/srv/config.yaml | %APPDATA%\srv\config.yaml)
  workspace/           Built-in VT/PTY multiplexer (tabs, splits, OSC 52)
  web/                 HTTPS/WS server, PTY hub, /api/files/*, QUIC/UDP P2P data-plane
  onboard/             SSH probe and automated srv add-server setup
  updater/             CLI/server self-updater with SHA-256 verification
desktop/               Native desktop app in Rust + GPUI + alacritty_terminal
  assets/              Icons (.svg, .png, .ico, .rc, .desktop)
  src/terminal/        Emulator, Predictive Local Echo, row glyph cache, clipboard
  src/transfer/        Multi-TCP parallel + Direct QUIC/UDP P2P (quinn) + positional pwrite/resume
  src/views/           VS Code workbench, TerminalPane, live EditorPane, Settings, Access, Onboard
  src/window_icon.rs   X11 _NET_WM_ICON and native window integration
packaging/             1-click package builders: Windows (Inno Setup), Linux (.deb), macOS (.dmg)
```

---

## Testing

```sh
go test -race ./internal/web ./internal/config ./internal/updater
go vet ./...
cd desktop && cargo test
```
