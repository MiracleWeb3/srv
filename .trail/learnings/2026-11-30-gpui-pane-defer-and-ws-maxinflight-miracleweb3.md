---
title: GPUI pane defer and WS maxInFlight ack cap
author: MiracleWeb3
date: 2026-11-30
branch: main
id: l-151a8389
scope: repo
status: active
src: agent
touches:
  - desktop/src/views/workspace.rs
  - desktop/src/client.rs
  - internal/web/server.go
---

Two non-obvious bugs solved in v2.1.0:
1. GPUI 0.2.2 entity re-entrancy panic: when a child pane's cx.listener (TerminalPane or EditorPane on_context_menu) synchronously calls a parent Workspace callback that calls pane.read(cx), GPUI panics ('cannot read ... while it is already being updated') because the child entity is still leased. Always wrap the parent ws_ctx.update(...) callback in window.defer(cx, ...) so the child borrow ends before the parent reads the pane.
2. High-RTT WebSocket frame throttling: server-side maxInFlight = 2 ack flow control in internal/web/server.go caps 500ms-RTT TUI harnesses (Claude Code / Ink) to ~4 fps when the desktop client sends per-frame acks. Raising maxInFlight to 24 in server.go and avoiding per-frame blocking acks in desktop/src/client.rs removes the 4 fps stall.
