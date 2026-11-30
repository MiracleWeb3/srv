---
title: Forward OSC 52 from session VT instead of mirroring agent mouse drags
author: MiracleWeb3
date: 2026-11-27
branch: main
id: l-3cba0c16
scope: repo
status: active
src: agent
touches:
  - README.md
  - cmd/srv/main.go
  - deploy/srv-node.sh
  - internal/clipboard/clipboard.go
  - internal/clipboard/clipboard_linux_test.go
  - internal/config/config.go
  - internal/config/config_node_test.go
  - internal/nodeclient/access_cli.go
  - internal/nodeclient/attach.go
  - internal/nodeclient/client.go
---

## Decided
Capture OSC 52 writes in the server-side session VT, ship them on stream frames as `clipboard` to writable clients, re-emit OSC 52 into desktop pane VTs, and decode/copy them via the host clipboard in workspace. In panes where the child enables mouse tracking (1000/1002/1003), forward plain drags (including motion/wheel/release when the pointer enters the top bar) to the child without running a local `srv` selection alongside it.

## Tried and ruled out
- Mirroring an agent drag locally (`mirror()` in workspace input): alt-screen agents like Claude Code scroll their own viewport internally without moving VT scrollback, so the mirrored start row stays pinned on screen, draws a split reverse-video highlight over the agent's blue selection, and copies a truncated screen slice that clobbers the agent's OSC 52 copy.
- Handling OSC 52 only in the client pane VT: persistent sessions terminate the child PTY in the server's `vt.Emulator`, so OSC 52 died on the server before reaching the WebSocket.

## Watch out
- Updating the desktop binary alone does not restore OSC 52 for already-running remote persistent sessions until the server daemon (`srv-personal.service` / `srv-web.service`) is updated and restarted (note: restarting `srv-personal.service` kills active remote PTYs).

In the code: internal/clipboard/clipboard.go DecodeOSC52, internal/web/session.go registerOSC52/screenFrame, internal/web/session_cli.go writeDesktopFrame, internal/nodeclient/attach.go writeDesktopFrame, internal/workspace/pane.go configureVT/forwardMouse, internal/workspace/engine.go, internal/workspace/input.go mouse/copySelection.
