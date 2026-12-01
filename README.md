<div align="center">

<img src="desktop/assets/srv-desktop.svg" alt="SRV" width="76" height="76" />

<h1>SRV</h1>

<p><strong>Remote desktop workspace for AI coding agents and SSH servers.</strong></p>

<p>
  Native Rust + GPUI desktop client (~70 MB RAM, no Electron), web console, and terminal multiplexer<br />
  for Claude Code, Codex, Agy, OpenCode, Gemini, and shells across your Linux machines.
</p>

<p>
  <a href="https://github.com/MiracleWeb3/srv/releases/latest"><img src="https://img.shields.io/github/v/release/MiracleWeb3/srv?style=flat-square&label=Release&color=0078D4&labelColor=16181D" alt="Latest Release" /></a>
  <a href="desktop/"><img src="https://img.shields.io/badge/Desktop-Rust%20%2B%20GPUI-16181D?style=flat-square&logo=rust&logoColor=F0F2F5&labelColor=111317" alt="Rust + GPUI" /></a>
  <a href="cmd/srv/main.go"><img src="https://img.shields.io/badge/Server%20%26%20CLI-Go%201.24+-16181D?style=flat-square&logo=go&logoColor=00ADD8&labelColor=111317" alt="Go 1.24+" /></a>
  <a href="#install"><img src="https://img.shields.io/badge/OS-Windows%20%7C%20macOS%20%7C%20Linux-16181D?style=flat-square&labelColor=111317" alt="Windows, macOS, Linux" /></a>
</p>

<p>
  <a href="#install">Install</a> &nbsp;·&nbsp;
  <a href="#what-it-does">Features</a> &nbsp;·&nbsp;
  <a href="#themes">Themes</a> &nbsp;·&nbsp;
  <a href="#keyboard-shortcuts">Shortcuts</a> &nbsp;·&nbsp;
  <a href="#cli">CLI</a> &nbsp;·&nbsp;
  <a href="#architecture--development">Architecture</a>
</p>

<br />

<img src="docs/images/srv-workspace.png" alt="SRV Desktop split workspace showing Explorer, live Code View, and remote terminal" width="100%" />

</div>

<br />

## Install

Every installer bundles both **`SRV Desktop`** (with native app shortcuts) and the **`srv`** CLI. Public releases download straight from GitHub with SHA-256 verification.

<table>
  <thead>
    <tr>
      <th align="left">Platform</th>
      <th align="left">Installer</th>
      <th align="left">Notes</th>
    </tr>
  </thead>
  <tbody>
    <tr>
      <td><strong>Windows (x64)</strong></td>
      <td><a href="https://github.com/MiracleWeb3/srv/releases/latest/download/SRV-Desktop-Setup-x64.exe"><strong>Download <code>SRV-Desktop-Setup-x64.exe</code></strong></a></td>
      <td>No admin required. Adds Desktop &amp; Start Menu icons and registers <code>srv</code> in <code>PATH</code>.</td>
    </tr>
    <tr>
      <td><strong>macOS (Apple Silicon)</strong></td>
      <td><a href="https://github.com/MiracleWeb3/srv/releases/latest/download/SRV-Desktop-macos-arm64.dmg"><strong>Download <code>SRV-Desktop-macos-arm64.dmg</code></strong></a></td>
      <td>Open <code>.dmg</code> and drag <code>SRV.app</code> into <code>Applications</code>.</td>
    </tr>
    <tr>
      <td><strong>Linux (Ubuntu / Debian / Mint)</strong></td>
      <td><a href="https://github.com/MiracleWeb3/srv/releases/latest/download/SRV-Desktop-linux-amd64.deb"><strong>Download <code>SRV-Desktop-linux-amd64.deb</code></strong></a></td>
      <td>Double-click or run <code>sudo apt install ./SRV-Desktop-linux-amd64.deb</code>.</td>
    </tr>
    <tr>
      <td><strong>Portable binaries</strong></td>
      <td><a href="https://github.com/MiracleWeb3/srv/releases/latest"><strong>Browse GitHub Releases</strong></a></td>
      <td>Standalone binaries and <code>SHA256SUMS</code> manifests for all architectures.</td>
    </tr>
  </tbody>
</table>

**macOS & Linux (1-line script):** installs to `~/.local/bin` (pass `--cli-only` on headless servers).

```sh
curl -fsSL https://github.com/MiracleWeb3/srv/releases/latest/download/install.sh | sh
```

**Windows (PowerShell):** installs to `%LOCALAPPDATA%\SRV`, verifies SHA-256, and adds `srv` to `PATH`.

```powershell
irm https://github.com/MiracleWeb3/srv/releases/latest/download/install.ps1 | iex
```

<br />

## What It Does

<table>
  <tr>
    <td width="50%" valign="top">
      <strong>Native Rust + GPUI, zero Electron</strong><br />
      Hardware GPU rendering over DirectX, Metal, and Vulkan. Uses ~60–80 MB RAM, ~1% idle CPU, and starts instantly with native OS window icons.
    </td>
    <td width="50%" valign="top">
      <strong>Sessions, files, and live code in one split</strong><br />
      Drag tabs between Code and Agent panes, dock Explorer left or right, auto-sync the file tree to your active session directory, and watch agent edits live with a diff gutter.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <strong>0 ms typing over high ping</strong><br />
      Binary WebSockets with <code>TCP_NODELAY</code>, per-row glyph caching, and Mosh-style predictive local echo keep typing responsive even at 400–600 ms RTT.
    </td>
    <td width="50%" valign="top">
      <strong>Clickable terminal links &amp; Open on PC</strong><br />
      Click URLs, OSC 8 links, or remote file paths straight in the terminal. Images, PDFs, and remote files download and open in your local default app.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <strong>QUIC P2P + Multi-TCP file transfers</strong><br />
      4–16 parallel streams, positional writes under 16 MB RAM, <code>.srvpart</code> resume, and SHA-256 checks. Direct QUIC/UDP with &lt;1.2 s HTTP/1.1 fallback.
    </td>
    <td width="50%" valign="top">
      <strong>1-command server setup &amp; team access</strong><br />
      <code>srv add-server user@host</code> installs the daemon and configures Caddy HTTPS. <code>srv access</code> issues worker quotas, scoped directories, and QR invites.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <strong>Multi-stream self-updater</strong><br />
      Parallel HTTP Range downloads with live MB/s progress, cancel support, automatic mirror fallback, and atomic binary swap with rollback.
    </td>
    <td width="50%" valign="top">
      <strong>Desktop, Web, and Terminal TUI</strong><br />
      Every active agent session stays synced across <code>srv-desktop</code>, the browser/mobile panel, and the built-in <code>srv</code> terminal multiplexer.
    </td>
  </tr>
</table>

<br />

## Themes

Six built-in themes switch live from Settings (`Ctrl+,`) alongside global UI Scale (`75%–135%`) and independent UI, terminal, and editor fonts: **Dark Modern**, **Deus Ex: HR**, **Fallout: New Vegas**, **Katana ZERO**, **Half-Life: Black Mesa**, and **Warm Obsidian**.

<table>
  <tr>
    <td width="50%"><img src="docs/images/srv-theme-deus-ex.png" alt="SRV Desktop Deus Ex HR theme" width="100%" /></td>
    <td width="50%"><img src="docs/images/srv-theme-katana-zero.png" alt="SRV Desktop Katana ZERO theme" width="100%" /></td>
  </tr>
</table>

<br />

## Keyboard Shortcuts

All shortcuts work across both English and Russian keyboard layouts.

<table>
  <thead>
    <tr>
      <th align="left">Area</th>
      <th align="left">Shortcut</th>
      <th align="left">Action</th>
    </tr>
  </thead>
  <tbody>
    <tr>
      <td rowspan="4"><strong>Tabs &amp; Navigation</strong></td>
      <td><code>Ctrl+Tab</code> / <code>Ctrl+Shift+Tab</code></td>
      <td>Next / previous open tab (also <code>Ctrl+PageDown</code> / <code>Ctrl+PageUp</code>, macOS <code>Cmd+Shift+[/]</code>)</td>
    </tr>
    <tr>
      <td><code>Ctrl+1..9</code> / <code>Cmd+1..9</code></td>
      <td>Jump directly to tab 1–9 (<code>9</code> jumps to the last tab)</td>
    </tr>
    <tr>
      <td><code>Ctrl+W</code> / <code>Cmd+W</code></td>
      <td>Close focused tab</td>
    </tr>
    <tr>
      <td><code>Ctrl+K</code> / <code>F1</code></td>
      <td>Open Command Center (servers, sessions, actions)</td>
    </tr>
    <tr>
      <td rowspan="5"><strong>Workspace &amp; Sessions</strong></td>
      <td><code>Ctrl+N</code></td>
      <td>Launch a new AI agent or shell session</td>
    </tr>
    <tr>
      <td><code>Ctrl+\</code> / <code>Ctrl+D</code></td>
      <td>Toggle side-by-side Code &amp; Agent split</td>
    </tr>
    <tr>
      <td><code>Ctrl+B</code></td>
      <td>Toggle Explorer sidebar</td>
    </tr>
    <tr>
      <td><code>Alt+R</code></td>
      <td>Rename active session across Desktop, Web, and TUI</td>
    </tr>
    <tr>
      <td><code>Ctrl+,</code> / <code>Esc</code></td>
      <td>Open or close Settings, Access, and overlays</td>
    </tr>
    <tr>
      <td rowspan="5"><strong>Terminal &amp; Code</strong></td>
      <td><code>Ctrl+Shift+P</code></td>
      <td>Toggle bottom multi-line Prompt Composer</td>
    </tr>
    <tr>
      <td><code>Ctrl+V</code></td>
      <td>Paste text or upload a clipboard screenshot directly to the active agent</td>
    </tr>
    <tr>
      <td><code>Ctrl+Click</code> / <code>Cmd+Click</code></td>
      <td>Open URL in browser or open file path (in Code View or on PC)</td>
    </tr>
    <tr>
      <td><code>Ctrl+S</code> / <code>Ctrl+F</code> / <code>Shift+Wheel</code></td>
      <td>Save file, search in editor, and scroll horizontally</td>
    </tr>
    <tr>
      <td><code>Ctrl+=</code> / <code>Ctrl+-</code> / <code>Ctrl+0</code></td>
      <td>Zoom font size (add <code>Shift</code> to adjust global UI scale)</td>
    </tr>
  </tbody>
</table>

<br />

## CLI

| Command | What it does |
| --- | --- |
| `srv-desktop` | Launch the native GPUI desktop workspace |
| `srv` | Open the built-in terminal TUI multiplexer |
| `srv add-server user@host` | Probe SSH, install `srv`, configure HTTPS, and sync config |
| `srv init` | Initialize local config and SSH host aliases |
| `srv panel` | Run the local multi-server web panel on `127.0.0.1` |
| `srv access --web` | Manage worker accounts, resource quotas, and QR invites |
| `srv deploy-web <host> --apply-caddy` | Deploy `srv web` behind Caddy HTTPS on a remote host |
| `srv update` | Update the `srv` binary with SHA-256 verification |
| `srv doctor` | Check SSH, PTY, clipboard, and node connectivity |

<br />

## Architecture & Development

```mermaid
flowchart LR
  Desktop["SRV Desktop (Rust + GPUI)"]
  Web["Web / Mobile Panel (Browser)"]
  TUI["srv TUI (Terminal)"]
  Hub["srv web Daemon (Go · HTTPS/WS + QUIC)"]
  Agents["Remote PTYs & Files (Claude · Codex · Agy · Shell)"]

  Desktop -- "Binary WS + QUIC / Multi-TCP" --> Hub
  Web -- "HTTPS / WebSocket" --> Hub
  TUI -- "SSH / Local IPC" --> Hub
  Hub --> Agents
```

<details>
<summary><strong>Repository layout</strong></summary>

```text
cmd/srv/               CLI entry point, TUI, web panel, onboarding, updater
internal/
  config/              Shared YAML config (~/.config/srv/config.yaml | %APPDATA%\srv\config.yaml)
  workspace/           Terminal VT/PTY multiplexer (tabs, splits, OSC 52)
  web/                 HTTPS/WS daemon, PTY hub, /api/files/*, QUIC/UDP data-plane
  onboard/             SSH probe and automated srv add-server setup
  updater/             CLI/daemon self-updater with SHA-256 verification
desktop/               Native Rust + GPUI desktop client (alacritty_terminal)
  assets/              App icons (.svg, .png, .ico, .rc, .desktop)
  src/terminal/        Emulator, predictive local echo, hyperlink detection, glyph cache, clipboard
  src/transfer/        Direct QUIC/UDP (quinn) + Multi-TCP parallel HTTP/1.1 + .srvpart resume
  src/views/           Workbench, TerminalPane, live EditorPane, Explorer, Settings, Access, Onboard
  src/updater.rs       Multi-stream Range self-updater + OS file opener
packaging/             Installers: Windows (Inno Setup), Linux (.deb), macOS (.dmg)
```

</details>

<details>
<summary><strong>Build from source &amp; run tests</strong></summary>

**Native Desktop (`srv-desktop`):** requires Rust 1.85+ (on Debian/Ubuntu also `libxkbcommon-dev libxkbcommon-x11-dev libfontconfig1-dev libvulkan-dev`).

```sh
cd desktop
cargo test --release --locked
cargo build --release --locked
```

**Go CLI & Server (`srv`)**:

```sh
go test -race ./internal/web ./internal/config ./internal/updater
go vet ./...
./build.sh
# Cross-compile all release binaries + SHA256SUMS into dist/:
./scripts/build-release.sh
```

</details>
