---
title: "Terminal 1-click file links, in-app GPU image view, and fast latest.json updater"
author: Root
date: 2026-12-01
branch: main
id: l-e1955f2c
scope: repo
status: active
src: agent
touches:
  - ".github/workflows/release.yml"
  - desktop/Cargo.lock
  - desktop/Cargo.toml
  - desktop/assets/srv-desktop.rc
  - desktop/src/client.rs
  - desktop/src/terminal/emulator.rs
  - desktop/src/updater.rs
  - desktop/src/views/editor_pane.rs
  - desktop/src/views/palette.rs
  - desktop/src/views/settings_view.rs
---

## Decided
- Direct 1-click terminal link opening (`TerminalLink::allows_direct_click`) allows plain clicks on any link when `mouse_mode` is off and on explicit OSC 8 or ANSI-underlined links even inside `mouse_mode` TUIs, while clearing prior selection on link click and allowing 1-cell release slop across `TerminalLink::contains_cell`.
- In `classify_uri`, only call `url::Url::to_file_path()` when `host_str()` is empty or `localhost`; otherwise percent-decode `parsed.path()` so remote Unix `file://srv1/root/...` URIs never become Windows UNC paths (`\\srv1\root\...`).
- Render PNG/JPEG/WebP/GIF/BMP/TIFF/SVG directly inside `EditorPane` via `gpui::img(Arc<Image>)` + `NodeClient::read_file_bytes`, keeping `html`/`svg`/`csv`/images in File View instead of downloading temp files to the user's PC (`Shift+Click` still forces Open on PC).
- Publish a `latest.json` manifest from CI (`publish-manifest` job in `.github/workflows/release.yml`), race Mirror + GitHub with a 1.5s grace window after the first valid hit so blocked GitHub never stalls checks, and carry the pre-replace `target_exe` path in `UpdateStatus::Applied` so Linux `restart_self` strips `/proc/self/exe`'s ` (deleted)` suffix and macOS relaunches `.app` bundles via `open -n`.

## Tried and ruled out
- Calling `std::env::current_exe()` after `std::fs::rename(tmp, target)` on Linux: `/proc/self/exe` resolves with `" (deleted)"` appended and fails to spawn.
- Capturing `session.dir` at tab creation time for terminal link callbacks: stale after directory updates; read live `pane.session.dir` and probe `file_tree.root_path` fallback for relative links.

## In the code
- `desktop/src/terminal/emulator.rs`: `TerminalLink::{contains_cell, allows_direct_click}`, `classify_uri`, `rows_soft_wrapped`
- `desktop/src/views/terminal_pane.rs`: hover preview pill, 1-click link arming/release
- `desktop/src/views/editor_pane.rs`, `desktop/src/client.rs`: `image_format_for_path`, `load_image_preview`, `read_file_bytes`, `pending_reveal_line`
- `desktop/src/updater.rs`, `desktop/src/views/workspace.rs`, `.github/workflows/release.yml`: `latest.json` racing, `restart_self(target_exe)`, titlebar 1-click update pill with 2s cancellable auto-restart
