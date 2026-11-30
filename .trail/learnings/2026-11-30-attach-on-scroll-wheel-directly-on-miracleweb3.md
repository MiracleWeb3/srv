---
title: Attach on_scroll_wheel directly on GPUI uniform_list for horizontal editor scroll
author: MiracleWeb3
date: 2026-11-30
branch: main
id: l-f08e317b
scope: repo
status: active
src: agent
touches:
  - desktop/src/views/editor_pane.rs
---

## Decided
In `desktop/src/views/editor_pane.rs`, attach `.on_scroll_wheel(cx.listener(Self::on_scroll_wheel))` directly onto `uniform_list(...)` (which implements `InteractiveElement`), and shift each row's inner code container with `.ml(px(-scroll_x))` inside an `overflow_hidden()` flex-1 viewport so line numbers stay pinned.

## Tried and ruled out
- Putting `.on_scroll_wheel(...)` on the outer `EditorPane` container div: GPUI's `on_scroll_wheel` checks `hitbox.should_handle_scroll(window)`, which returns false for ancestors behind a scrollable `uniform_list`, silently dropping `Shift+Wheel` and touchpad horizontal scroll events.

## Watch out
On X11, GPUI (`platform/linux/x11/client.rs`) converts `Shift + vertical wheel` into `ScrollDelta::Lines(Point { x: y, y: 0.0 })`; handle both non-zero `delta.x` and `modifiers.shift && delta.y` so Linux X11, Wayland, and macOS all scroll horizontally.
