---
title: Terminal WS stream must ignore server JSON ping and accept client JSON pong
author: MiracleWeb3
date: 2026-11-30
branch: main
id: l-3dd7ef29
scope: repo
status: active
src: agent
touches:
  - internal/web/server.go
  - desktop/src/client.rs
  - desktop/src/views/terminal_pane.rs
---

## Decided
Server heartbeat in `internal/web/server.go` sends JSON `{"type":"ping"}` every 15s (distinct from RFC 6455 Ping frames). `desktop/src/client.rs` must NOT send JSON `{"type":"pong"}` back on those keepalives, must wrap `spawn_terminal_stream` in an exponential-backoff reconnect loop, and `internal/web/server.go` now explicitly skips `v.Type == "pong"` before `p.write(v)`.

## Tried and ruled out
- Replying to JSON `ping` with JSON `{"type":"pong","text":""}` from the desktop client: `internal/web/server.go` only matched `"ping"` and `"ack"` before forwarding to `session.write`, which rejected unknown type `"pong"` with `неизвестный тип ввода` and abruptly closed the TCP/WS socket without a close handshake every 15 seconds.
- Leaving transient disconnect toasts sticky in `desktop/src/views/terminal_pane.rs`: old error banners stayed pinned even after reconnect.

## Watch out
Do not restart `srv-personal` on live nodes when a user has an active agent session; fixing the Rust client keeps compatibility with older running servers without killing live PTY sessions.
