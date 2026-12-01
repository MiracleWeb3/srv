---
title: "Desktop multi-stream updater, version scheme 0.8.x, mirror sync, and Settings Esc focus"
author: Root
date: 2026-12-01
branch: main
scope: repo
status: active
src: agent
touches:
  - desktop/Cargo.toml
  - desktop/src/updater.rs
  - desktop/src/views/settings_view.rs
  - desktop/src/views/workspace.rs
  - desktop/src/settings.rs
---

Single-stream reqwest `.timeout(60s)` killed throttled GitHub binary downloads while keeping `UpdateStatus::Checking` stuck with no progress or abort recovery, and `/var/www/srv-release` lacked `srv-desktop-*` binaries. Use parallel HTTP/1.1 Range workers via `PositionalFile`, extract the release tag from GitHub's 302 redirect location, race manifests across Mirror + GitHub (using Mirror only when SHA-256 matches GitHub), retry Windows Defender locks with rollback, re-sign macOS `.app` bundles, and keep version in the `0.8.x` pre-1.0 series (`v0.8.0`). In GPUI, handle `ViewMode != Terminal` in `Workspace::dismiss_top_overlay` and call `root_focus.focus(window)` in `set_view_mode` so `Esc` closes Settings cleanly after unmounting pane tabs.
