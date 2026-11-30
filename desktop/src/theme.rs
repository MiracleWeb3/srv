use gpui::{px, rgb, rgba, Font, FontFallbacks, FontStyle, FontWeight, Hsla, Pixels, Rgba};

// 1:1 Visual Studio Code — Dark Modern (extensions/theme-defaults/themes/dark_modern.json)
pub const HEX_EDITOR_BG: u32 = 0x1F1F1F; // editor.background / tab.activeBackground
pub const HEX_CHROME_BG: u32 = 0x181818; // titleBar / activityBar / sideBar / statusBar / tabsBackground
pub const HEX_SURFACE: u32 = 0x222222; // quickInput.background / commandCenter.background
pub const HEX_ELEVATED: u32 = 0x2A2D2E; // list.hoverBackground / toolbar.hoverBackground
pub const HEX_INPUT_BG: u32 = 0x313131; // input.background / button.secondaryBackground
pub const HEX_INPUT_HOVER: u32 = 0x3C3C3C; // button.secondaryHoverBackground / input.border

pub const HEX_BORDER_SUBTLE: u32 = 0x2B2B2B; // titleBar / activityBar / sideBar / tab / statusBar border
pub const HEX_BORDER_STRONG: u32 = 0x3C3C3C; // input.border / commandCenter.border
pub const HEX_BORDER_WIDGET: u32 = 0x454545; // menu.border / modal border

pub const HEX_LIST_ACTIVE: u32 = 0x04395E; // list.activeSelectionBackground / quickInputList.focusBackground

pub const HEX_ACCENT: u32 = 0x0078D4; // activityBar.activeBorder / tab.activeBorderTop / button.background / remoteBackground
pub const HEX_ACCENT_HOVER: u32 = 0x026EC1; // button.hoverBackground
pub const HEX_ACCENT_LINK: u32 = 0x3794FF; // textLink.foreground / subtle highlight

pub const HEX_INK_PRIMARY: u32 = 0xCCCCCC; // foreground / editor.foreground
pub const HEX_INK_BRIGHT: u32 = 0xFFFFFF; // tab.activeForeground / button.foreground / selection fg
pub const HEX_INK_ACTIVITY: u32 = 0xD7D7D7; // activityBar.foreground
pub const HEX_INK_SECONDARY: u32 = 0x9D9D9D; // tab.inactiveForeground / descriptionForeground
pub const HEX_INK_MUTED: u32 = 0x868686; // activityBar.inactiveForeground / muted labels
pub const HEX_PLACEHOLDER: u32 = 0x989898; // input.placeholderForeground

pub const HEX_READY: u32 = 0x23D18B; // terminal.ansiBrightGreen
pub const HEX_WAITING: u32 = 0xCCA700; // editorWarning.foreground
pub const HEX_DANGER: u32 = 0xF14C4C; // editorError.foreground
pub const HEX_FOLDER: u32 = 0xDCAD5A; // warm explorer folder icon tint
pub const HEX_CURSOR: u32 = 0xAEAFAD; // editorCursor.foreground

// Core surface helpers
pub fn bg_canvas() -> Rgba {
    rgb(HEX_EDITOR_BG)
}
pub fn bg_rail() -> Rgba {
    rgb(HEX_CHROME_BG)
}
pub fn bg_surface() -> Rgba {
    rgb(HEX_SURFACE)
}
pub fn bg_elevated() -> Rgba {
    rgb(HEX_ELEVATED)
}
pub fn bg_input() -> Rgba {
    rgb(HEX_INPUT_BG)
}
pub fn bg_input_hover() -> Rgba {
    rgb(HEX_INPUT_HOVER)
}
pub fn bg_list_active() -> Rgba {
    rgb(HEX_LIST_ACTIVE)
}
pub fn bg_overlay() -> Rgba {
    rgba(0x00000080)
}
pub fn bg_badge() -> Rgba {
    rgb(0x616161)
}

// Borders
pub fn border_subtle() -> Rgba {
    rgb(HEX_BORDER_SUBTLE)
}
pub fn border_strong() -> Rgba {
    rgb(HEX_BORDER_STRONG)
}
pub fn border_widget() -> Rgba {
    rgb(HEX_BORDER_WIDGET)
}

// Ink / foreground
pub fn ink_primary() -> Rgba {
    rgb(HEX_INK_PRIMARY)
}
pub fn ink_bright() -> Rgba {
    rgb(HEX_INK_BRIGHT)
}
pub fn ink_activity() -> Rgba {
    rgb(HEX_INK_ACTIVITY)
}
pub fn ink_secondary() -> Rgba {
    rgb(HEX_INK_SECONDARY)
}
pub fn ink_muted() -> Rgba {
    rgb(HEX_INK_MUTED)
}
pub fn ink_placeholder() -> Rgba {
    rgb(HEX_PLACEHOLDER)
}

// Primary button & VS Code accent (#0078D4)
pub fn btn_primary_bg() -> Rgba {
    rgb(HEX_ACCENT)
}
pub fn btn_primary_hover() -> Rgba {
    rgb(HEX_ACCENT_HOVER)
}
pub fn btn_primary_fg() -> Rgba {
    rgb(HEX_INK_BRIGHT)
}
pub fn accent() -> Rgba {
    rgb(HEX_ACCENT)
}
pub fn accent_hover() -> Rgba {
    rgb(HEX_ACCENT_HOVER)
}
pub fn accent_link() -> Rgba {
    rgb(HEX_ACCENT_LINK)
}

// Operational states
pub fn ready() -> Rgba {
    rgb(HEX_READY)
}
pub fn ready_tint() -> Rgba {
    rgba(0x23D18B22)
}
pub fn waiting() -> Rgba {
    rgb(HEX_WAITING)
}
pub fn focus() -> Rgba {
    rgb(HEX_ACCENT)
}
pub fn selection_tint() -> Rgba {
    rgb(0x264F78)
}
pub fn danger() -> Rgba {
    rgb(HEX_DANGER)
}
pub fn danger_tint() -> Rgba {
    rgba(0xF14C4C26)
}
pub fn folder_tint() -> Rgba {
    rgb(HEX_FOLDER)
}
pub fn terminal_cursor() -> Rgba {
    rgb(HEX_CURSOR)
}

pub fn hsla_from_rgb(r: u8, g: u8, b: u8) -> Hsla {
    let hex = ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
    rgb(hex).into()
}

pub fn terminal_default_bg() -> (u8, u8, u8) {
    (0x1F, 0x1F, 0x1F)
}

pub fn terminal_default_fg() -> (u8, u8, u8) {
    (0xCC, 0xCC, 0xCC)
}

/// Official VS Code Dark+ / Dark Modern ANSI 16 terminal palette.
pub const ANSI_16: [(u8, u8, u8); 16] = [
    (0x00, 0x00, 0x00), // 0 black
    (0xCD, 0x31, 0x31), // 1 red
    (0x0D, 0xBC, 0x79), // 2 green
    (0xE5, 0xE5, 0x10), // 3 yellow
    (0x24, 0x72, 0xC8), // 4 blue
    (0xBC, 0x3F, 0xBC), // 5 magenta
    (0x11, 0xA8, 0xCD), // 6 cyan
    (0xE5, 0xE5, 0xE5), // 7 white
    (0x66, 0x66, 0x66), // 8 bright black
    (0xF1, 0x4C, 0x4C), // 9 bright red
    (0x23, 0xD1, 0x8B), // 10 bright green
    (0xF5, 0xF5, 0x43), // 11 bright yellow
    (0x3B, 0x8E, 0xEA), // 12 bright blue
    (0xD6, 0x70, 0xD6), // 13 bright magenta
    (0x29, 0xB8, 0xDB), // 14 bright cyan
    (0xE5, 0xE5, 0xE5), // 15 bright white
];

pub fn xterm_256_rgb(idx: u8) -> (u8, u8, u8) {
    if idx < 16 {
        return ANSI_16[idx as usize];
    }
    if idx < 232 {
        let v = idx - 16;
        let r = v / 36;
        let g = (v % 36) / 6;
        let b = v % 6;
        let map = |c: u8| if c == 0 { 0 } else { 55 + c * 40 };
        return (map(r), map(g), map(b));
    }
    let gray = 8 + (idx - 232) * 10;
    (gray, gray, gray)
}

pub fn mono_font_with_family(family: &str, bold: bool, italic: bool) -> Font {
    let primary = if family.trim().is_empty() {
        "SFMono Nerd Font"
    } else {
        family.trim()
    };
    Font {
        family: primary.to_string().into(),
        features: Default::default(),
        fallbacks: Some(FontFallbacks::from_fonts(vec![
            "SFMono Nerd Font".into(),
            "JetBrainsMono Nerd Font Mono".into(),
            "FiraCode Nerd Font Mono".into(),
            "DejaVu Sans Mono".into(),
            "Liberation Mono".into(),
            "monospace".into(),
        ])),
        weight: if bold {
            FontWeight::BOLD
        } else {
            FontWeight::NORMAL
        },
        style: if italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        },
    }
}

#[allow(dead_code)]
pub fn mono_font(bold: bool, italic: bool) -> Font {
    mono_font_with_family("SFMono Nerd Font", bold, italic)
}

pub fn ui_px(base: f32, scale: f32) -> Pixels {
    px((base * scale).clamp(8.5, 22.0))
}

pub fn mono_font_family() -> &'static str {
    "SFMono Nerd Font"
}

#[allow(dead_code)]
pub fn code_font_family() -> &'static str {
    "Monocraft"
}

#[allow(dead_code)]
pub fn ui_font_family() -> &'static str {
    "Inter"
}

#[allow(dead_code)]
pub fn term_font_size() -> Pixels {
    px(10.5)
}

#[allow(dead_code)]
pub const MIN_FONT_SIZE: f32 = 7.0;
#[allow(dead_code)]
pub const MAX_FONT_SIZE: f32 = 20.0;
pub const DEFAULT_FONT_SIZE: f32 = 10.5;

// Live Editor Diff Gutter & Line Tints (VS Code Dark Modern)
pub fn diff_added_bar() -> Rgba {
    rgb(0x23D18B)
}
pub fn diff_added_bg() -> Rgba {
    rgba(0x23D18B1A)
}
pub fn diff_modified_bar() -> Rgba {
    rgb(0x3794FF)
}
pub fn diff_modified_bg() -> Rgba {
    rgba(0x3794FF1A)
}
pub fn diff_deleted_bar() -> Rgba {
    rgb(0xF14C4C)
}

// Lightweight VS Code Dark Modern Syntax Tokens
pub fn syn_keyword() -> Rgba {
    rgb(0xC586C0)
}
pub fn syn_type() -> Rgba {
    rgb(0x4EC9B0)
}
pub fn syn_string() -> Rgba {
    rgb(0xCE9178)
}
pub fn syn_comment() -> Rgba {
    rgb(0x6A9955)
}
pub fn syn_number() -> Rgba {
    rgb(0xB5CEA8)
}
pub fn syn_func() -> Rgba {
    rgb(0xDCDCAA)
}
pub fn syn_ident() -> Rgba {
    rgb(0x9CDCFE)
}
