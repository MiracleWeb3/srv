---
title: GPUI 0.2.2 X11 HasWindowHandle panics; set _NET_WM_ICON via _NET_WM_PID and Windows icon at ID 1
author: MiracleWeb3
date: 2026-11-30
branch: main
id: l-df34c0d9
scope: repo
status: active
src: agent
touches:
  - ".github/workflows/release.yml"
  - README.md
  - desktop/Cargo.toml
  - desktop/src/client.rs
  - desktop/src/config.rs
  - desktop/src/main.rs
  - desktop/src/settings.rs
  - desktop/src/views/settings_view.rs
  - desktop/src/views/workspace.rs
  - install.ps1
---

## Decided
- On Linux X11, set `_NET_WM_ICON` asynchronously via `x11rb` by matching windows whose `_NET_WM_PID` equals `std::process::id()`, and pass `app_id: Some("srv-desktop".into())` in `WindowOptions` so GPUI sets `WM_CLASS`.
- On Windows, embed the multi-resolution `.ico` at resource ID `1` (`1 ICON "srv-desktop.ico"`) via `build.rs` + `embed-resource`; GPUI 0.2.2 automatically loads resource ID `1` in `LoadImageW(..., PCWSTR(1 as _), IMAGE_ICON, ...)`.

## Tried and ruled out
- Calling `raw_window_handle::HasWindowHandle::window_handle(window)` on Linux X11 in GPUI 0.2.2: `X11Window::window_handle()` is literally `unimplemented!()` and panics immediately on window open (`gpui-0.2.2/src/platform/linux/x11/window.rs:316`).

## In the code:
- `desktop/src/window_icon.rs`: decodes `desktop/assets/srv-desktop-64.png` and applies `_NET_WM_ICON` to PID-matched X11 windows.
- `desktop/src/main.rs`: sets `app_id: Some("srv-desktop".into())` and `windows_subsystem = "windows"` on release Windows builds.
- `desktop/build.rs`, `desktop/assets/srv-desktop.rc`, `desktop/assets/srv-desktop.ico`: Windows icon resource ID 1 + VersionInfo.
