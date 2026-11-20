---
title: "An agent pane's VT costs ~1µs per byte, so read size is a latency knob"
author: MiracleWeb3
date: 2026-11-20
branch: main
cost: { minutes: 111, tokens: 570306 }
id: l-3e953490
scope: repo
status: active
src: agent
touches:
  - internal/workspace/input.go
  - internal/workspace/pane.go
  - internal/workspace/engine.go
  - internal/workspace/view.go
  - internal/launcher/plan.go
---

## Decided
Read child PTY output in 4 KiB chunks, not 32 KiB. The x/vt emulator spends about 1 µs per byte (60% of it in ultraviolet's `DeleteLineArea` duffcopy), so a 32 KiB read blocks the single event loop for ~27 ms and that is felt as input lag. Throughput is unchanged (~0.8 MB/s either way) because the work per byte is the same; only the stall length between input polls changes. Do not try to fix this by shrinking the scrollback ring: measured, ring size barely matters (0.48 vs 0.50 MB/s at 500 vs 5000 lines).

## Watch out
- `Scrollback.SetMaxLines` flip around every write does not cost anything measurable, so leave it.
- The VT also swallows unknown OSC sequences. A child's OSC 52 copy never reaches the host unless it is registered and replayed.
- In a pane whose child sets 1002/1006 the drag is forwarded to the agent on purpose, so a plain drag selects nothing. Shift+drag is the local selection.

In the code: internal/workspace/pane.go watchProcess read buffer, configureVT osc52 handler, internal/workspace/input.go mouse.
