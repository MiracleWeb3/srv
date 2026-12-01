---
title: "Desktop GPUI re-entrancy, CSI 2K selection, and exit header"
author: Root
date: 2026-12-01
branch: main
cost: { minutes: 13, tokens: 124806 }
id: l-ec5b0c34
scope: repo
status: active
src: agent
touches:
  - desktop/src/views/text_input.rs
  - desktop/src/terminal/emulator.rs
  - desktop/src/views/workspace.rs
  - internal/web/server.go
---

Defer TextInput on_submit/on_escape/on_change via window.defer so callers like submit_new_session do not panic on double-borrow of Entity<TextInput>. Preserve alacritty_terminal Selection across CSI 2K line-clear repaints in feed_bytes. Use HTTP header X-Srv-No-Fallback-Shell: 1 (plus legacy args compat) instead of adding JSON fields because server decode uses DisallowUnknownFields().
