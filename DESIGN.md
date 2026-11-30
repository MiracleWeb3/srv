---
name: SRV — VS Code Dark Modern (1:1)
description: 1:1 Visual Studio Code Dark Modern workbench design system shared across SRV's native Rust GPUI desktop application and web/mobile workspace.
colors:
  editor-bg: "#1F1F1F"
  chrome-bg: "#181818"
  surface: "#222222"
  hover: "#2A2D2E"
  input-bg: "#313131"
  input-hover: "#3C3C3C"
  border-subtle: "#2B2B2B"
  border-strong: "#3C3C3C"
  border-widget: "#454545"
  list-active: "#04395E"
  accent: "#0078D4"
  accent-hover: "#026EC1"
  accent-link: "#3794FF"
  ink-primary: "#CCCCCC"
  ink-bright: "#FFFFFF"
  ink-activity: "#D7D7D7"
  ink-secondary: "#9D9D9D"
  ink-muted: "#868686"
  ready: "#23D18B"
  waiting: "#CCA700"
  danger: "#F14C4C"
  folder: "#DCAD5A"
  cursor: "#AEAFAD"
typography:
  ui-sans: "Inter, -apple-system, BlinkMacSystemFont, 'Segoe UI', system-ui, sans-serif"
  mono: "'JetBrainsMonoNL Nerd Font Mono', 'JetBrains Mono', 'FiraCode Nerd Font Mono', ui-monospace, monospace"
---

# Design System: SRV — Visual Studio Code Dark Modern (1:1)

## Overview

SRV mirrors Visual Studio Code's **Dark Modern** workbench (`dark_modern.json`) 1:1 across both the native Rust GPUI desktop shell (`desktop/src/`) and the web workspace (`internal/web/assets/`).

### Workbench Anatomy (Desktop GPUI)
1. **Title Bar (`35px`, `#181818`, `1px` `#2B2B2B` bottom border):**
   - Left (`flex_1`): Approved **SRV Blade Conduit S** SVG mark (`#3794FF`) + compact single-line menubar items (`New Session`, `Add Server`, `Access`).
   - Center: Truly centered responsive **VS Code Command Center** pill (`max 460×22px`, `#222222`, `1px` `#3C3C3C`, `6px` radius) with `search` Codicon and `Ctrl+K` shortcut hint.
   - Right (`flex_1 justify_end`): Iconic VS Code Layout Control toggles (Primary Side Bar, Bottom Prompt Panel, Secondary Side Bar / Remote Files, and Split Horizontal).
2. **Activity Bar (`48px`, `#181818`, `1px` `#2B2B2B` right border):**
   - Top `48×48` items with `24px` Codicons (Explorer/Sessions, Remote Files, Search/Palette, Access Control), hover highlight (`#2A2D2E`), `2px` `#0078D4` active left bar, and `#0078D4` badges.
   - Bottom utility icons (New Session, Add Server).
3. **Primary Side Bar (`240px`, `#181818`, `1px` `#2B2B2B` right border):**
   - `35px` `EXPLORER` header with Codicon action buttons.
   - Collapsible `22px` section headers (`SERVERS`, `SESSIONS`, `TEAM SESSIONS`) with chevron Codicons, `#616161` count pills, and inline `+` triggers.
   - Flush `0px`-radius tree rows: `#04395E` active selection (`#FFFFFF` ink), `#2A2D2E` hover, Codicon icons (`server`, `terminal`), and hover-revealed inline `edit`/`close` row actions so subtitles never clip at rest.
4. **Editor / Terminal Stage (`#1F1F1F`):**
   - `35px` flush square Editor Tab Strip (shown when tabs are open): `#181818` strip, `#1F1F1F` active tab with `2px` `#0078D4` top border seamlessly merged into `#1F1F1F` below (no bottom seam), middle-click close, Codicon close buttons, and right-aligned editor group actions.
   - `22px` Breadcrumbs Bar (`server › dir › session`) with single-line segments and subtle inline agent commands (`/compact`, `/clear`, `/model`, `^C`).
   - Edge-to-edge GPU terminal (`#1F1F1F` canvas, `#AEAFAD` cursor, official VS Code Dark+ ANSI-16 palette) with optional side-by-side split (`1px` `#2B2B2B` divider, per-pane `24px` split headers with `2px` `#0078D4` focused top hairline).
   - Empty Editor Watermark: muted `136×136` SRV Blade Conduit S SVG (`#262626`) + classic two-column VS Code shortcut legend (right-aligned labels + split `<kbd>` keycaps) + `#0078D4` primary CTA.
   - Collapsible Bottom Panel (`PROMPT COMPOSER`, toggled via `Ctrl+Shift+P` or Title Bar icon) with `1.5px` `#0078D4` active tab underline.
5. **Secondary Side Bar (`268px`, Remote Files, `#181818`, `1px` `#2B2B2B` left border):**
   - `35px` `REMOTE FILES` header with Codicon toolbar (`arrow-up`, `eye`, `cloud-upload`, `refresh`, `close`).
   - `24px` flush tree rows with `folder` (`#DCAD5A`) and `file` (`#9D9D9D`) Codicon SVGs.
6. **Status Bar (`22px`, `#181818`, `1px` `#2B2B2B` top border):**
   - Far-left solid `#0078D4` Remote Host badge (`>< SSH: host`) matching VS Code Remote-SSH.
   - Single-line connection indicator, active session & latency on the left; live host CPU/RAM/Disk telemetry, Composer toggle, and notification bell on the right.
7. **Quick Open / Command Palette (`Ctrl+K` / `F1`):**
   - Top-anchored (`38px` from top, `600px` wide, `#222222`, `1px` `#454545` border, `6px` radius) with `#04395E` active row selection, per-action Codicons, and split `<kbd>` keybinding caps.
8. **Access Control (`Shield`):**
   - `35px` header aligned with Explorer/Tab Strip, VS Code Dark Modern worker cards and `6px` modals (`#181818` `38px` header + `#1F1F1F` body + `#454545` border + Codicon folder picker).

### Iconography
- Embedded static SVG `AssetSource` (`desktop/src/icons.rs`) providing the approved SRV Blade Conduit S mark and 29 VS Code Codicons on the `16×16` grid rendered on GPU via `gpui::svg()`.
- Zero ASCII/text stand-ins (`[`, `Ren`, `x`, `D`, `F`, `..`) anywhere in chrome.
