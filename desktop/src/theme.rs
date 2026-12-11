use gpui::{
    div, prelude::*, px, rgb, rgba, Animation, AnimationExt, AnyElement, Font, FontFallbacks,
    FontStyle, FontWeight, Hsla, Pixels, Rgba, SharedString, WindowAppearance,
    WindowBackgroundAppearance,
};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::time::Duration;

pub const AUTO_THEME_KEY: &str = "auto";

/// Built-in color themes: Apple Liquid Glass, Warm Obsidian, VS Code classic & iconic game palettes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ThemeId {
    DarkModern = 0,
    DeusEx = 1,
    FalloutNewVegas = 2,
    KatanaZero = 3,
    BlackMesa = 4,
    WarmObsidian = 5,
    AppleGlass = 6,
    AppleLight = 7,
}

#[derive(Debug, Clone, Copy)]
pub struct ThemeMeta {
    pub id: ThemeId,
    pub key: &'static str,
    pub name: &'static str,
    pub subtitle: &'static str,
}

pub const ALL_THEMES: &[ThemeMeta] = &[
    ThemeMeta {
        id: ThemeId::DarkModern,
        key: "dark-modern",
        name: "Dark Modern",
        subtitle: "VS Code classic charcoal & azure",
    },
    ThemeMeta {
        id: ThemeId::DeusEx,
        key: "deus-ex",
        name: "Deus Ex: HR",
        subtitle: "Sarif obsidian & cyber-gold HUD",
    },
    ThemeMeta {
        id: ThemeId::FalloutNewVegas,
        key: "fallout-nv",
        name: "Fallout: New Vegas",
        subtitle: "Mojave Pip-Boy 3000 warm amber",
    },
    ThemeMeta {
        id: ThemeId::KatanaZero,
        key: "katana-zero",
        name: "Katana ZERO",
        subtitle: "New Mecca neo-noir cyan & magenta",
    },
    ThemeMeta {
        id: ThemeId::BlackMesa,
        key: "black-mesa",
        name: "Half-Life: Black Mesa",
        subtitle: "HEV Mark IV slate & lambda orange",
    },
    ThemeMeta {
        id: ThemeId::WarmObsidian,
        key: "warm-obsidian",
        name: "Warm Obsidian",
        subtitle: "Matte charcoal & sandstone, zero blue",
    },
    ThemeMeta {
        id: ThemeId::AppleGlass,
        key: "apple-glass",
        name: "Apple Dark",
        subtitle: "macOS Tahoe dark surfaces & system blue",
    },
    ThemeMeta {
        id: ThemeId::AppleLight,
        key: "apple-light",
        name: "Apple Light",
        subtitle: "macOS Tahoe light surfaces & system blue",
    },
];

impl ThemeId {
    pub fn from_key(key: &str) -> Self {
        match key.trim().to_ascii_lowercase().as_str() {
            "deus-ex" | "deusex" => Self::DeusEx,
            "fallout-nv" | "fallout" | "new-vegas" => Self::FalloutNewVegas,
            "katana-zero" | "katana" => Self::KatanaZero,
            "black-mesa" | "half-life" | "halflife" => Self::BlackMesa,
            "warm-obsidian" | "obsidian" => Self::WarmObsidian,
            "apple-glass" | "apple" | "apple-dark" | "liquid-glass" | "glass" => Self::AppleGlass,
            "apple-light" | "light" => Self::AppleLight,
            _ => Self::DarkModern,
        }
    }

    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::DeusEx,
            2 => Self::FalloutNewVegas,
            3 => Self::KatanaZero,
            4 => Self::BlackMesa,
            5 => Self::WarmObsidian,
            6 => Self::AppleGlass,
            7 => Self::AppleLight,
            _ => Self::DarkModern,
        }
    }

    pub fn key(self) -> &'static str {
        ALL_THEMES[self as usize].key
    }

    pub fn meta(self) -> &'static ThemeMeta {
        &ALL_THEMES[self as usize]
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub editor_bg: u32,
    pub chrome_bg: u32,
    pub surface: u32,
    pub elevated: u32,
    pub input_bg: u32,
    pub input_hover: u32,
    pub list_active: u32,

    pub border_subtle: u32,
    pub border_strong: u32,
    pub border_widget: u32,

    pub accent: u32,
    pub accent_hover: u32,
    pub accent_fg: u32,
    pub accent_link: u32,

    pub ink_primary: u32,
    pub ink_bright: u32,
    #[allow(dead_code)]
    pub ink_activity: u32,
    pub ink_secondary: u32,
    pub ink_muted: u32,
    pub ink_placeholder: u32,

    pub ready: u32,
    pub waiting: u32,
    pub danger: u32,
    pub danger_btn_bg: u32,
    pub danger_btn_hover: u32,
    pub danger_btn_fg: u32,
    pub folder: u32,
    pub cursor: u32,
    pub selection: u32,
    pub active_line: u32,

    pub diff_added: u32,
    pub diff_modified: u32,
    pub diff_deleted: u32,

    pub syn_keyword: u32,
    pub syn_type: u32,
    pub syn_string: u32,
    pub syn_comment: u32,
    pub syn_number: u32,
    pub syn_func: u32,
    pub syn_ident: u32,

    pub ansi_16: [(u8, u8, u8); 16],
}

const PALETTE_DARK_MODERN: ThemePalette = ThemePalette {
    editor_bg: 0x1F1F1F,
    chrome_bg: 0x181818,
    surface: 0x222222,
    elevated: 0x2A2D2E,
    input_bg: 0x313131,
    input_hover: 0x3C3C3C,
    list_active: 0x04395E,
    border_subtle: 0x2B2B2B,
    border_strong: 0x3C3C3C,
    border_widget: 0x454545,
    accent: 0x0078D4,
    accent_hover: 0x026EC1,
    accent_fg: 0xFFFFFF,
    accent_link: 0x56A8FF,
    ink_primary: 0xCCCCCC,
    ink_bright: 0xFFFFFF,
    ink_activity: 0xE0E0E0,
    ink_secondary: 0xADADAD,
    ink_muted: 0x939393,
    ink_placeholder: 0x9A9A9A,
    ready: 0x23D18B,
    waiting: 0xCCA700,
    danger: 0xF76868,
    danger_btn_bg: 0xC62828,
    danger_btn_hover: 0xAD2020,
    danger_btn_fg: 0xFFFFFF,
    folder: 0xDCAD5A,
    cursor: 0xAEAFAD,
    selection: 0x264F78,
    active_line: 0x282828,
    diff_added: 0x23D18B,
    diff_modified: 0x56A8FF,
    diff_deleted: 0xF76868,
    syn_keyword: 0xC586C0,
    syn_type: 0x4EC9B0,
    syn_string: 0xCE9178,
    syn_comment: 0x76A960,
    syn_number: 0xB5CEA8,
    syn_func: 0xDCDCAA,
    syn_ident: 0x9CDCFE,
    ansi_16: [
        (0x00, 0x00, 0x00),
        (0xCD, 0x31, 0x31),
        (0x0D, 0xBC, 0x79),
        (0xE5, 0xE5, 0x10),
        (0x24, 0x72, 0xC8),
        (0xBC, 0x3F, 0xBC),
        (0x11, 0xA8, 0xCD),
        (0xE5, 0xE5, 0xE5),
        (0x66, 0x66, 0x66),
        (0xF1, 0x4C, 0x4C),
        (0x23, 0xD1, 0x8B),
        (0xF5, 0xF5, 0x43),
        (0x3B, 0x8E, 0xEA),
        (0xD6, 0x70, 0xD6),
        (0x29, 0xB8, 0xDB),
        (0xE5, 0xE5, 0xE5),
    ],
};

// Deus Ex: Human Revolution — Sarif Industries Obsidian & Cyber-Gold
const PALETTE_DEUS_EX: ThemePalette = ThemePalette {
    editor_bg: 0x0E0D0B,
    chrome_bg: 0x090807,
    surface: 0x161410,
    elevated: 0x211D16,
    input_bg: 0x262118,
    input_hover: 0x332B1E,
    list_active: 0x3D2D12,
    border_subtle: 0x241F16,
    border_strong: 0x3A301F,
    border_widget: 0x524228,
    accent: 0xE4A535,
    accent_hover: 0xF2B544,
    accent_fg: 0x0C0A07,
    accent_link: 0xF6C96E,
    ink_primary: 0xDFD5C3,
    ink_bright: 0xFFF7E8,
    ink_activity: 0xF4C462,
    ink_secondary: 0xB4A790,
    ink_muted: 0x90846F,
    ink_placeholder: 0x9B8E77,
    ready: 0x4EC98A,
    waiting: 0xF2B544,
    danger: 0xE96557,
    danger_btn_bg: 0xBA2F24,
    danger_btn_hover: 0xA1261D,
    danger_btn_fg: 0xFFFFFF,
    folder: 0xE4A535,
    cursor: 0xF6C96E,
    selection: 0x4A3818,
    active_line: 0x181510,
    diff_added: 0x4EC98A,
    diff_modified: 0xE4A535,
    diff_deleted: 0xE96557,
    syn_keyword: 0xE4A535,
    syn_type: 0x6DC5B8,
    syn_string: 0xC99E67,
    syn_comment: 0x867B67,
    syn_number: 0xF2C76E,
    syn_func: 0xEFE1BE,
    syn_ident: 0xC7BBA5,
    ansi_16: [
        (0x14, 0x12, 0x0E),
        (0xD6, 0x52, 0x45),
        (0x4E, 0xC9, 0x8A),
        (0xE4, 0xA5, 0x35),
        (0x5E, 0x9C, 0xB8),
        (0xC2, 0x7A, 0x9C),
        (0x6D, 0xC5, 0xB8),
        (0xDF, 0xD5, 0xC3),
        (0x5C, 0x53, 0x44),
        (0xF0, 0x6D, 0x5E),
        (0x6A, 0xDC, 0x9F),
        (0xF6, 0xC9, 0x6E),
        (0x7B, 0xB8, 0xD4),
        (0xD8, 0x94, 0xB4),
        (0x88, 0xDB, 0xCE),
        (0xFF, 0xF7, 0xE8),
    ],
};

// Fallout: New Vegas — Mojave Pip-Boy 3000 Amber Phosphor
const PALETTE_FALLOUT_NV: ThemePalette = ThemePalette {
    editor_bg: 0x120E08,
    chrome_bg: 0x0C0905,
    surface: 0x1A140B,
    elevated: 0x261C0F,
    input_bg: 0x2C2012,
    input_hover: 0x3B2B17,
    list_active: 0x47300F,
    border_subtle: 0x2C2011,
    border_strong: 0x47341A,
    border_widget: 0x624722,
    accent: 0xFFB642,
    accent_hover: 0xFFC566,
    accent_fg: 0x110C05,
    accent_link: 0xFFD07A,
    ink_primary: 0xECCE9A,
    ink_bright: 0xFFF2D6,
    ink_activity: 0xFFB642,
    ink_secondary: 0xBEA172,
    ink_muted: 0x9C8259,
    ink_placeholder: 0xA88D62,
    ready: 0x7BD66D,
    waiting: 0xFFB642,
    danger: 0xF06855,
    danger_btn_bg: 0xC23121,
    danger_btn_hover: 0xA8281A,
    danger_btn_fg: 0xFFFFFF,
    folder: 0xFFB642,
    cursor: 0xFFB642,
    selection: 0x543812,
    active_line: 0x1D160C,
    diff_added: 0x7BD66D,
    diff_modified: 0xFFB642,
    diff_deleted: 0xF06855,
    syn_keyword: 0xFFB642,
    syn_type: 0x9FD47A,
    syn_string: 0xE89D5A,
    syn_comment: 0x937B54,
    syn_number: 0xFFD479,
    syn_func: 0xF7DEB0,
    syn_ident: 0xD9BC89,
    ansi_16: [
        (0x17, 0x11, 0x09),
        (0xDF, 0x54, 0x42),
        (0x7B, 0xD6, 0x6D),
        (0xFF, 0xB6, 0x42),
        (0x6D, 0xA8, 0xB8),
        (0xD4, 0x7D, 0x8F),
        (0x78, 0xC6, 0xA8),
        (0xEC, 0xCE, 0x9A),
        (0x66, 0x53, 0x36),
        (0xF5, 0x72, 0x5E),
        (0x98, 0xE6, 0x8B),
        (0xFF, 0xD4, 0x79),
        (0x8A, 0xC2, 0xD1),
        (0xE8, 0x9A, 0xAA),
        (0x94, 0xDC, 0xC0),
        (0xFF, 0xF2, 0xD6),
    ],
};

// Katana ZERO — New Mecca Neo-Noir Synthwave
const PALETTE_KATANA_ZERO: ThemePalette = ThemePalette {
    editor_bg: 0x0E0C17,
    chrome_bg: 0x090710,
    surface: 0x161224,
    elevated: 0x221C36,
    input_bg: 0x261F3D,
    input_hover: 0x342B52,
    list_active: 0x183850,
    border_subtle: 0x231D38,
    border_strong: 0x382E58,
    border_widget: 0x4C3F76,
    accent: 0x2CE6FF,
    accent_hover: 0x5CEEFF,
    accent_fg: 0x080710,
    accent_link: 0xFF6BB5,
    ink_primary: 0xE2DFF0,
    ink_bright: 0xFFFFFF,
    ink_activity: 0x2CE6FF,
    ink_secondary: 0xABA4C7,
    ink_muted: 0x8982A8,
    ink_placeholder: 0x958DB5,
    ready: 0x35E8A8,
    waiting: 0xFFD15C,
    danger: 0xFF5C8D,
    danger_btn_bg: 0xC41E54,
    danger_btn_hover: 0xA81746,
    danger_btn_fg: 0xFFFFFF,
    folder: 0xFF5CA8,
    cursor: 0x2CE6FF,
    selection: 0x273B5E,
    active_line: 0x171326,
    diff_added: 0x35E8A8,
    diff_modified: 0x2CE6FF,
    diff_deleted: 0xFF5C8D,
    syn_keyword: 0xFF4FA7,
    syn_type: 0x2CE6FF,
    syn_string: 0xFFD15C,
    syn_comment: 0x847BA8,
    syn_number: 0xB88CFF,
    syn_func: 0x7EF4FF,
    syn_ident: 0xDCD7F2,
    ansi_16: [
        (0x13, 0x0F, 0x20),
        (0xFF, 0x42, 0x7B),
        (0x35, 0xE8, 0xA8),
        (0xFF, 0xD1, 0x5C),
        (0x4E, 0x9C, 0xFF),
        (0xFF, 0x4F, 0xA7),
        (0x2C, 0xE6, 0xFF),
        (0xE2, 0xDF, 0xF0),
        (0x57, 0x4E, 0x75),
        (0xFF, 0x6B, 0x98),
        (0x63, 0xF5, 0xC0),
        (0xFF, 0xE0, 0x85),
        (0x78, 0xB5, 0xFF),
        (0xFF, 0x7A, 0xBE),
        (0x6E, 0xF1, 0xFF),
        (0xFF, 0xFF, 0xFF),
    ],
};

// Half-Life: Black Mesa — HEV Mark IV Industrial Slate & Lambda Orange
const PALETTE_BLACK_MESA: ThemePalette = ThemePalette {
    editor_bg: 0x141518,
    chrome_bg: 0x0E0F11,
    surface: 0x1C1E22,
    elevated: 0x26292F,
    input_bg: 0x2B2F36,
    input_hover: 0x373C45,
    list_active: 0x422A14,
    border_subtle: 0x25282E,
    border_strong: 0x3A3F48,
    border_widget: 0x4E5460,
    accent: 0xF28C28,
    accent_hover: 0xFA9E42,
    accent_fg: 0x101113,
    accent_link: 0xFFAA4F,
    ink_primary: 0xD8DCE3,
    ink_bright: 0xF7F9FC,
    ink_activity: 0xF28C28,
    ink_secondary: 0xA6ADB8,
    ink_muted: 0x8A909C,
    ink_placeholder: 0x959CA8,
    ready: 0x42C97D,
    waiting: 0xF2B438,
    danger: 0xF3685F,
    danger_btn_bg: 0xC22C24,
    danger_btn_hover: 0xA8231C,
    danger_btn_fg: 0xFFFFFF,
    folder: 0xF28C28,
    cursor: 0xF28C28,
    selection: 0x4A331C,
    active_line: 0x1D1F24,
    diff_added: 0x42C97D,
    diff_modified: 0xF28C28,
    diff_deleted: 0xF3685F,
    syn_keyword: 0xF28C28,
    syn_type: 0x6EC4B5,
    syn_string: 0xD6A96E,
    syn_comment: 0x7F8896,
    syn_number: 0xF5BD65,
    syn_func: 0xE8DEC8,
    syn_ident: 0xBDC6D4,
    ansi_16: [
        (0x16, 0x18, 0x1B),
        (0xDC, 0x4C, 0x44),
        (0x42, 0xC9, 0x7D),
        (0xF2, 0x8C, 0x28),
        (0x5A, 0x94, 0xC2),
        (0xBC, 0x78, 0xB8),
        (0x5E, 0xBC, 0xB8),
        (0xD8, 0xDC, 0xE3),
        (0x55, 0x5B, 0x66),
        (0xF0, 0x68, 0x5E),
        (0x63, 0xDC, 0x98),
        (0xFF, 0xAA, 0x4F),
        (0x78, 0xB0, 0xDC),
        (0xD4, 0x94, 0xD0),
        (0x7A, 0xD4, 0xD0),
        (0xF7, 0xF9, 0xFC),
    ],
};

// Warm Obsidian — Matte Charcoal & Sandstone (matches user's Zed theme, zero blue glare)
const PALETTE_WARM_OBSIDIAN: ThemePalette = ThemePalette {
    editor_bg: 0x121110,
    chrome_bg: 0x0C0B0A,
    surface: 0x191816,
    elevated: 0x23211E,
    input_bg: 0x292623,
    input_hover: 0x34302C,
    list_active: 0x352C21,
    border_subtle: 0x252320,
    border_strong: 0x36332E,
    border_widget: 0x47423B,
    accent: 0xC49E72,
    accent_hover: 0xD4B085,
    accent_fg: 0x11100E,
    accent_link: 0xD6B48B,
    ink_primary: 0xD8D1C7,
    ink_bright: 0xF2ECE4,
    ink_activity: 0xD6B48B,
    ink_secondary: 0xABA295,
    ink_muted: 0x90887C,
    ink_placeholder: 0x9B9286,
    ready: 0x7DAE7A,
    waiting: 0xD4A968,
    danger: 0xD9786E,
    danger_btn_bg: 0xB33830,
    danger_btn_hover: 0x9B2E27,
    danger_btn_fg: 0xFFFFFF,
    folder: 0xC49E72,
    cursor: 0xC49E72,
    selection: 0x3D3327,
    active_line: 0x1B1917,
    diff_added: 0x7DAE7A,
    diff_modified: 0xC49E72,
    diff_deleted: 0xD9786E,
    syn_keyword: 0xC9986E,
    syn_type: 0x8CB09E,
    syn_string: 0xB8A674,
    syn_comment: 0x867E72,
    syn_number: 0xD4A968,
    syn_func: 0xE2D3BC,
    syn_ident: 0xC9C0B4,
    ansi_16: [
        (0x18, 0x16, 0x14),
        (0xC9, 0x66, 0x5C),
        (0x7D, 0xAE, 0x7A),
        (0xD4, 0xA9, 0x68),
        (0x7D, 0x96, 0xA3),
        (0xB3, 0x83, 0x96),
        (0x7E, 0xA8, 0x9E),
        (0xD8, 0xD1, 0xC7),
        (0x5E, 0x57, 0x4E),
        (0xDC, 0x80, 0x76),
        (0x96, 0xC4, 0x93),
        (0xE3, 0xBD, 0x82),
        (0x96, 0xAF, 0xBC),
        (0xC9, 0x9B, 0xAD),
        (0x98, 0xC2, 0xB8),
        (0xF2, 0xEC, 0xE4),
    ],
};

// Apple Dark — macOS Tahoe Dark Graphite (#1E1E1E canvas, #252528 floating sidebar, #2A2A2E grouped cards, WCAG AA verified)
const PALETTE_APPLE_GLASS: ThemePalette = ThemePalette {
    editor_bg: 0x1E1E1E,
    chrome_bg: 0x252528,
    surface: 0x2A2A2E,
    elevated: 0x313135,
    input_bg: 0x2C2C30,
    input_hover: 0x38383D,
    list_active: 0x203552,
    border_subtle: 0x38383C,
    border_strong: 0x45454A,
    border_widget: 0x525258,
    accent: 0x0A74E6,
    accent_hover: 0x0864CC,
    accent_fg: 0xFFFFFF,
    accent_link: 0x52A8FF,
    ink_primary: 0xF5F5F7,
    ink_bright: 0xFFFFFF,
    ink_activity: 0x52A8FF,
    ink_secondary: 0xAEAEB2,
    ink_muted: 0x98989D,
    ink_placeholder: 0x98989D,
    ready: 0x30D158,
    waiting: 0xFF9F0A,
    danger: 0xFF7068,
    danger_btn_bg: 0xC92A22,
    danger_btn_hover: 0xB3221B,
    danger_btn_fg: 0xFFFFFF,
    folder: 0x52A8FF,
    cursor: 0x0A84FF,
    selection: 0x26446B,
    active_line: 0x262629,
    diff_added: 0x30D158,
    diff_modified: 0x52A8FF,
    diff_deleted: 0xFF7068,
    syn_keyword: 0xFF7AB2,
    syn_type: 0x6BDFFF,
    syn_string: 0xFF8170,
    syn_comment: 0x8E8E94,
    syn_number: 0xD9C97C,
    syn_func: 0x4EB0CC,
    syn_ident: 0xF5F5F7,
    ansi_16: [
        (0x1E, 0x1E, 0x1E),
        (0xFF, 0x45, 0x3A),
        (0x30, 0xD1, 0x58),
        (0xFF, 0xD6, 0x0A),
        (0x0A, 0x84, 0xFF),
        (0xBF, 0x5A, 0xF2),
        (0x64, 0xD2, 0xFF),
        (0xF5, 0xF5, 0xF7),
        (0x6E, 0x6E, 0x73),
        (0xFF, 0x69, 0x61),
        (0x4C, 0xE0, 0x70),
        (0xFF, 0xE1, 0x4D),
        (0x40, 0x9C, 0xFF),
        (0xDA, 0x8F, 0xFF),
        (0x70, 0xD7, 0xFF),
        (0xFF, 0xFF, 0xFF),
    ],
};

// Apple Light — macOS Tahoe Light (#F5F5F7 canvas, #EAEAEF floating sidebar, #FFFFFF grouped cards, WCAG AA verified)
const PALETTE_APPLE_LIGHT: ThemePalette = ThemePalette {
    editor_bg: 0xF5F5F7,
    chrome_bg: 0xEAEAEF,
    surface: 0xFFFFFF,
    elevated: 0xE8E8ED,
    input_bg: 0xE5E5EA,
    input_hover: 0xD8D8DF,
    list_active: 0xD9EBFF,
    border_subtle: 0xE2E2E7,
    border_strong: 0xD2D2D8,
    border_widget: 0xB8B8C2,
    accent: 0x0071EC,
    accent_hover: 0x005EC4,
    accent_fg: 0xFFFFFF,
    accent_link: 0x0052B4,
    ink_primary: 0x1D1D1F,
    ink_bright: 0x000000,
    ink_activity: 0x0052B4,
    ink_secondary: 0x424247,
    ink_muted: 0x525258,
    ink_placeholder: 0x525258,
    ready: 0x1F8A3B,
    waiting: 0xC46500,
    danger: 0xBE1622,
    danger_btn_bg: 0xBE1622,
    danger_btn_hover: 0xA3121C,
    danger_btn_fg: 0xFFFFFF,
    folder: 0x007AFF,
    cursor: 0x007AFF,
    selection: 0xB8D8FF,
    active_line: 0xEFEFF4,
    diff_added: 0x1F8A3B,
    diff_modified: 0x0071EC,
    diff_deleted: 0xBE1622,
    syn_keyword: 0xAD3DA4,
    syn_type: 0x0B4F79,
    syn_string: 0xC41A16,
    syn_comment: 0x56606B,
    syn_number: 0x1C00CF,
    syn_func: 0x326D74,
    syn_ident: 0x1D1D1F,
    ansi_16: [
        (0x1D, 0x1D, 0x1F),
        (0xC4, 0x1A, 0x16),
        (0x1F, 0x8A, 0x3B),
        (0x9C, 0x62, 0x00),
        (0x00, 0x58, 0xBD),
        (0x89, 0x44, 0xAB),
        (0x00, 0x71, 0xA4),
        (0x8E, 0x8E, 0x93),
        (0x63, 0x63, 0x66),
        (0xD7, 0x00, 0x15),
        (0x24, 0x8A, 0x3D),
        (0xB2, 0x50, 0x00),
        (0x00, 0x71, 0xEC),
        (0xAD, 0x3D, 0xA4),
        (0x0B, 0x7A, 0xB3),
        (0x00, 0x00, 0x00),
    ],
};

pub const MIN_UI_SCALE: f32 = 0.50;
pub const MAX_UI_SCALE: f32 = 1.80;
pub const DEFAULT_UI_SCALE: f32 = 1.0;

static ACTIVE_THEME: AtomicU8 = AtomicU8::new(ThemeId::AppleGlass as u8);
static ACTIVE_UI_SCALE: AtomicU32 = AtomicU32::new(0x3F80_0000); // 1.0f32.to_bits()
static SYSTEM_DARK: AtomicBool = AtomicBool::new(true);
static THEME_PREF_AUTO: AtomicBool = AtomicBool::new(true);
static USER_REDUCED_MOTION: AtomicBool = AtomicBool::new(false);
static OS_REDUCED_MOTION: AtomicBool = AtomicBool::new(false);
static OS_REDUCED_TRANSPARENCY: AtomicBool = AtomicBool::new(false);
static OS_INCREASED_CONTRAST: AtomicBool = AtomicBool::new(false);
static MACOS_HAS_SF_MONO: AtomicBool = AtomicBool::new(false);

/// Detects whether Apple's optional `SF Mono` font family is installed on the system;
/// otherwise macOS monospace defaults safely to `/System/Library/Fonts/Menlo.ttc` so GPUI
/// never falls back to proportional Helvetica when SF Mono is absent.
pub fn init_platform_fonts(available_fonts: &[String]) {
    let has_sf_mono = available_fonts
        .iter()
        .any(|name| name.eq_ignore_ascii_case("SF Mono"));
    MACOS_HAS_SF_MONO.store(has_sf_mono, Ordering::Relaxed);
}

#[allow(dead_code)]
pub(crate) fn macos_mono_font_for(has_sf_mono: bool) -> &'static str {
    if has_sf_mono {
        "SF Mono"
    } else {
        "Menlo"
    }
}

pub fn reduced_motion() -> bool {
    USER_REDUCED_MOTION.load(Ordering::Relaxed) || OS_REDUCED_MOTION.load(Ordering::Relaxed)
}

pub fn reduced_transparency() -> bool {
    OS_REDUCED_TRANSPARENCY.load(Ordering::Relaxed)
}

pub fn increased_contrast() -> bool {
    OS_INCREASED_CONTRAST.load(Ordering::Relaxed)
}

pub fn set_user_reduced_motion(enabled: bool) {
    USER_REDUCED_MOTION.store(enabled, Ordering::Relaxed);
}

#[allow(dead_code)]
pub fn set_os_accessibility(
    reduce_motion: bool,
    reduce_transparency: bool,
    increase_contrast: bool,
) {
    OS_REDUCED_MOTION.store(reduce_motion, Ordering::Relaxed);
    OS_REDUCED_TRANSPARENCY.store(reduce_transparency, Ordering::Relaxed);
    OS_INCREASED_CONTRAST.store(increase_contrast, Ordering::Relaxed);
}

/// Reads OS accessibility display preferences (Reduce Motion, Reduce Transparency, Increase Contrast)
/// so macOS and desktop sessions honor system accessibility settings automatically at startup.
pub fn refresh_os_accessibility() {
    #[cfg(target_os = "macos")]
    {
        fn read_ua_bool(key: &str) -> bool {
            std::process::Command::new("defaults")
                .args(["read", "com.apple.universalaccess", key])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .map(|s| matches!(s.trim(), "1" | "true" | "YES"))
                .unwrap_or(false)
        }
        set_os_accessibility(
            read_ua_bool("reduceMotion"),
            read_ua_bool("reduceTransparency"),
            read_ua_bool("increaseContrast"),
        );
    }
    #[cfg(target_os = "linux")]
    {
        let reduce_motion = std::env::var("GTK_ENABLE_ANIMATIONS")
            .ok()
            .is_some_and(|v| v.trim() == "0")
            || std::process::Command::new("gsettings")
                .args(["get", "org.gnome.desktop.interface", "enable-animations"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .is_some_and(|s| s.trim() == "false");
        let high_contrast = std::process::Command::new("gsettings")
            .args(["get", "org.gnome.desktop.a11y.interface", "high-contrast"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .is_some_and(|s| s.trim() == "true");
        set_os_accessibility(reduce_motion, false, high_contrast);
    }
}

/// Returns native blurred window backdrop on macOS when transparency is enabled,
/// falling back cleanly to opaque when Reduce Transparency is active or on non-macOS.
pub fn preferred_window_background() -> WindowBackgroundAppearance {
    #[cfg(target_os = "macos")]
    {
        if reduced_transparency() {
            WindowBackgroundAppearance::Opaque
        } else {
            WindowBackgroundAppearance::Blurred
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        WindowBackgroundAppearance::Opaque
    }
}

pub fn is_auto_theme_key(key: &str) -> bool {
    matches!(key.trim().to_ascii_lowercase().as_str(), "" | "auto" | "system")
}

pub fn normalize_theme_pref(key: &str) -> &'static str {
    if is_auto_theme_key(key) {
        AUTO_THEME_KEY
    } else {
        ThemeId::from_key(key).key()
    }
}

pub fn is_system_dark() -> bool {
    SYSTEM_DARK.load(Ordering::Relaxed)
}

pub fn appearance_is_dark(appearance: WindowAppearance) -> bool {
    matches!(
        appearance,
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

pub fn resolve_theme_key(key: &str, system_dark: bool) -> ThemeId {
    if is_auto_theme_key(key) {
        if system_dark {
            ThemeId::AppleGlass
        } else {
            ThemeId::AppleLight
        }
    } else {
        ThemeId::from_key(key)
    }
}

/// Updates the tracked OS Light/Dark appearance. When the active preference is `auto`,
/// resolves immediately to `AppleLight` or `AppleGlass` and returns `true` if the palette changed.
pub fn set_system_appearance(appearance: WindowAppearance) -> bool {
    let dark = appearance_is_dark(appearance);
    SYSTEM_DARK.store(dark, Ordering::Relaxed);
    if THEME_PREF_AUTO.load(Ordering::Relaxed) {
        let prev = current_theme();
        let next = resolve_theme_key(AUTO_THEME_KEY, dark);
        if next != prev {
            set_theme(next);
            return true;
        }
    }
    false
}

pub fn is_light_theme() -> bool {
    current_theme() == ThemeId::AppleLight
}

pub fn palette_for(id: ThemeId) -> &'static ThemePalette {
    match id {
        ThemeId::DarkModern => &PALETTE_DARK_MODERN,
        ThemeId::DeusEx => &PALETTE_DEUS_EX,
        ThemeId::FalloutNewVegas => &PALETTE_FALLOUT_NV,
        ThemeId::KatanaZero => &PALETTE_KATANA_ZERO,
        ThemeId::BlackMesa => &PALETTE_BLACK_MESA,
        ThemeId::WarmObsidian => &PALETTE_WARM_OBSIDIAN,
        ThemeId::AppleGlass => &PALETTE_APPLE_GLASS,
        ThemeId::AppleLight => &PALETTE_APPLE_LIGHT,
    }
}

pub fn current_theme() -> ThemeId {
    ThemeId::from_u8(ACTIVE_THEME.load(Ordering::Relaxed))
}

pub fn set_theme(id: ThemeId) {
    ACTIVE_THEME.store(id as u8, Ordering::Relaxed);
}

pub fn set_theme_by_key(key: &str) {
    let is_auto = is_auto_theme_key(key);
    THEME_PREF_AUTO.store(is_auto, Ordering::Relaxed);
    set_theme(resolve_theme_key(key, is_system_dark()));
}

pub fn ui_scale() -> f32 {
    let v = f32::from_bits(ACTIVE_UI_SCALE.load(Ordering::Relaxed));
    if v.is_finite() {
        v.clamp(MIN_UI_SCALE, MAX_UI_SCALE)
    } else {
        DEFAULT_UI_SCALE
    }
}

pub fn set_ui_scale(scale: f32) {
    let clamped = if scale.is_finite() {
        scale.clamp(MIN_UI_SCALE, MAX_UI_SCALE)
    } else {
        DEFAULT_UI_SCALE
    };
    ACTIVE_UI_SCALE.store(clamped.to_bits(), Ordering::Relaxed);
}

pub fn apply_settings(settings: &crate::settings::DesktopSettings) {
    set_ui_scale(settings.ui_scale);
    set_theme_by_key(&settings.theme);
    set_user_reduced_motion(settings.reduced_motion);
}

/// Global UI scale helpers so 100% of chrome elements scale uniformly.
pub fn sf(base: f32) -> f32 {
    base * ui_scale()
}

pub fn s(base: f32) -> Pixels {
    px((base * ui_scale()).round().max(1.0))
}

pub fn st(base: f32) -> Pixels {
    px((base * ui_scale()).clamp(6.5, 32.0))
}

/// Smooth cubic ease-out curve for crisp, responsive GPUI transitions.
pub fn ease_out_cubic(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

/// Velvety decelerating curve for floating notification cards and soft reveals.
pub fn ease_out_quart(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u * u
}

/// Apple fluid sheet curve (~cubic-bezier(0.32, 0.72, 0, 1)): fast launch, calm zero-bounce settle.
pub fn ease_apple_spring(t: f32) -> f32 {
    ease_spring_critically_damped(t)
}

/// Analytical critically-damped harmonic spring (`damping = 1.0`, `omega = 9.0`),
/// normalized to land cleanly on 1.0 with zero artificial overshoot (Apple default UI spring).
pub fn ease_spring_critically_damped(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    const OMEGA: f32 = 9.0;
    let raw = 1.0 - (1.0 + OMEGA * t) * (-OMEGA * t).exp();
    let end = 1.0 - (1.0 + OMEGA) * (-OMEGA).exp();
    (raw / end).clamp(0.0, 1.0)
}

/// Tracks current + outgoing hovered item for zero-reflow GPU crossfade highlights.
/// Entering (0 -> 1) and leaving (1 -> 0) items animate concurrently with zero
/// idle background timers once the ~145ms transition settles.
#[derive(Debug, Clone)]
pub struct HoverCrossfade<K: Eq + Clone> {
    current: Option<(K, u64)>,
    previous: Option<(K, u64)>,
    seq: u64,
}

impl<K: Eq + Clone> Default for HoverCrossfade<K> {
    fn default() -> Self {
        Self {
            current: None,
            previous: None,
            seq: 0,
        }
    }
}

impl<K: Eq + Clone> HoverCrossfade<K> {
    pub fn set(&mut self, key: K, entered: bool) -> bool {
        if entered {
            if self.current.as_ref().map(|(k, _)| k) == Some(&key) {
                return false;
            }
            self.seq = self.seq.wrapping_add(1);
            if let Some((prev_k, _)) = self.current.take() {
                self.previous = Some((prev_k, self.seq));
            }
            self.current = Some((key, self.seq));
            true
        } else if self.current.as_ref().map(|(k, _)| k) == Some(&key) {
            self.seq = self.seq.wrapping_add(1);
            self.current = None;
            self.previous = Some((key, self.seq));
            true
        } else {
            false
        }
    }

    pub fn is_hovered(&self, key: &K) -> bool {
        self.current.as_ref().map(|(k, _)| k) == Some(key)
    }

    pub fn entering(&self, key: &K) -> Option<u64> {
        self.current
            .as_ref()
            .and_then(|(k, s)| (k == key).then_some(*s))
    }

    pub fn leaving(&self, key: &K) -> Option<u64> {
        self.previous
            .as_ref()
            .and_then(|(k, s)| (k == key).then_some(*s))
    }
}

/// Renders an absolute GPU hover highlight layer that smoothly fades in on enter
/// and softly fades out on leave, eliminating GPUI's abrupt 0ms `.hover()` snap.
pub fn hover_backdrop(
    id_prefix: &str,
    entering_seq: Option<u64>,
    leaving_seq: Option<u64>,
    bg_color: Rgba,
    radius: Pixels,
) -> Option<AnyElement> {
    if reduced_motion() {
        return entering_seq.map(|_| {
            div()
                .absolute()
                .inset_0()
                .rounded(radius)
                .bg(bg_color)
                .into_any_element()
        });
    }
    if let Some(seq) = entering_seq {
        Some(
            div()
                .absolute()
                .inset_0()
                .rounded(radius)
                .bg(bg_color)
                .with_animation(
                    SharedString::from(format!("{id_prefix}-in-{seq}")),
                    Animation::new(Duration::from_millis(150)).with_easing(ease_out_cubic),
                    |el, d| el.opacity(d),
                )
                .into_any_element(),
        )
    } else {
        leaving_seq.map(|seq| {
            div()
                .absolute()
                .inset_0()
                .rounded(radius)
                .bg(bg_color)
                .with_animation(
                    SharedString::from(format!("{id_prefix}-out-{seq}")),
                    Animation::new(Duration::from_millis(140)).with_easing(ease_out_cubic),
                    |el, d| el.opacity(1.0 - d),
                )
                .into_any_element()
        })
    }
}

#[inline]
fn pal() -> &'static ThemePalette {
    palette_for(current_theme())
}

#[inline]
fn with_alpha(hex: u32, alpha: u8) -> Rgba {
    rgba(((hex & 0x00FF_FFFF) << 8) | (alpha as u32))
}

#[inline]
fn hex_to_rgb_tuple(hex: u32) -> (u8, u8, u8) {
    (
        ((hex >> 16) & 0xFF) as u8,
        ((hex >> 8) & 0xFF) as u8,
        (hex & 0xFF) as u8,
    )
}

// Core surface helpers
pub fn bg_canvas() -> Rgba {
    rgb(pal().editor_bg)
}
pub fn bg_rail() -> Rgba {
    rgb(pal().chrome_bg)
}
/// Translucent sidebar backing on macOS when vibrancy is enabled; opaque when Reduce Transparency is on.
pub fn bg_rail_vibrant() -> Rgba {
    #[cfg(target_os = "macos")]
    {
        if !reduced_transparency() {
            return with_alpha(pal().chrome_bg, 0xD8);
        }
    }
    bg_rail()
}
/// Window root backdrop: transparent on macOS when vibrancy is active so `WindowBackgroundAppearance::Blurred`
/// actually shines through the floating sidebar and titlebar; opaque canvas elsewhere or under Reduce Transparency.
pub fn bg_window_root() -> Rgba {
    #[cfg(target_os = "macos")]
    {
        if !reduced_transparency() {
            return rgba(0x00000000);
        }
    }
    bg_canvas()
}
/// Translucent unified titlebar fill on macOS when vibrancy is active; opaque canvas otherwise.
pub fn bg_titlebar_vibrant() -> Rgba {
    #[cfg(target_os = "macos")]
    {
        if !reduced_transparency() {
            return with_alpha(pal().editor_bg, 0xD8);
        }
    }
    bg_canvas()
}
pub fn bg_surface() -> Rgba {
    rgb(pal().surface)
}
pub fn bg_elevated() -> Rgba {
    rgb(pal().elevated)
}
pub fn bg_input() -> Rgba {
    rgb(pal().input_bg)
}
pub fn bg_input_hover() -> Rgba {
    rgb(pal().input_hover)
}
pub fn bg_list_active() -> Rgba {
    rgb(pal().list_active)
}
pub fn bg_overlay() -> Rgba {
    rgba(0x0000008C)
}
pub fn bg_active_line() -> Rgba {
    rgb(pal().active_line)
}
pub fn bg_watermark() -> Rgba {
    rgb(pal().elevated)
}

/// Floating Liquid Glass surface for modals & command palette (~93% opacity preserves legibility;
/// solid opaque fill when OS Reduce Transparency is active).
pub fn glass_surface() -> Rgba {
    if reduced_transparency() {
        bg_surface()
    } else {
        with_alpha(pal().surface, 0xEE)
    }
}

/// Specular 1px glass catch-light rim for floating surfaces and brand badges.
pub fn glass_rim() -> Rgba {
    if increased_contrast() {
        return border_widget();
    }
    match current_theme() {
        ThemeId::AppleGlass => with_alpha(0xFFFFFF, 0x14), // rgba(255,255,255,0.08)
        ThemeId::AppleLight => with_alpha(0x000000, 0x14), // rgba(0,0,0,0.08)
        _ => with_alpha(0xFFFFFF, 0x20),
    }
}

/// Distinct, Apple HIG semantic (badge background, icon foreground) tints for Quick Launch agents.
pub fn agent_semantic_colors(agent_id: &str) -> (Rgba, Rgba) {
    let is_light = current_theme() == ThemeId::AppleLight;
    let k = agent_id.trim().to_ascii_lowercase();
    let palette = |dark_bg: u32, dark_a: u8, dark_fg: u32, light_bg: u32, light_a: u8, light_fg: u32| {
        if is_light {
            (with_alpha(light_bg, light_a), rgb(light_fg))
        } else {
            (with_alpha(dark_bg, dark_a), rgb(dark_fg))
        }
    };

    if k.contains("claude") {
        // Anthropic Terracotta Orange
        palette(0xD97757, 0x2E, 0xE68A6A, 0xD97757, 0x24, 0xB8532F)
    } else if k.contains("codex") || k.contains("openai") || k.contains("gpt") {
        // OpenAI Emerald
        palette(0x30D158, 0x29, 0x54D88A, 0x10A37F, 0x22, 0x0D8A6B)
    } else if k.contains("agy") || k.contains("antigravity") {
        // Antigravity Indigo
        palette(0x5E5CE6, 0x36, 0x8E8CFF, 0x5856D6, 0x22, 0x4B49C8)
    } else if k.contains("gemini") {
        // Gemini Azure
        palette(0x0A84FF, 0x30, 0x5AA9FF, 0x007AFF, 0x20, 0x0066D6)
    } else if k.contains("opencode") {
        // OpenCode Slate
        palette(0x8E8E93, 0x2E, 0xD4D4D8, 0x71717A, 0x22, 0x3F3F46)
    } else if k.contains("jcode") {
        // Apple System Purple
        palette(0xBF5AF2, 0x2E, 0xCA74F7, 0xAF52DE, 0x21, 0x8944AB)
    } else if k.is_empty() || k.contains("shell") || k.contains("bash") || k.contains("zsh") || k == "sh" {
        // macOS Graphite
        palette(0x98989D, 0x26, 0xAEAEB2, 0x8E8E93, 0x20, 0x555558)
    } else if k == "pi" || k.starts_with("pi-") || k.ends_with("-pi") {
        // Apple System Pink
        palette(0xFF375F, 0x29, 0xFF6482, 0xFF2D55, 0x21, 0xC71D44)
    } else {
        // Theme accent fallback for custom catalog agents
        (accent_tint(), accent_link())
    }
}

/// Active toggle track fill: authentic Apple systemGreen in Apple Dark & Apple Light.
pub fn switch_on_bg() -> Rgba {
    if matches!(current_theme(), ThemeId::AppleGlass | ThemeId::AppleLight) {
        ready()
    } else {
        btn_primary_bg()
    }
}

// Borders
pub fn border_subtle() -> Rgba {
    if increased_contrast() {
        return rgb(pal().border_strong);
    }
    match current_theme() {
        ThemeId::AppleGlass => with_alpha(0xFFFFFF, 0x14), // rgba(255,255,255,0.08)
        ThemeId::AppleLight => with_alpha(0x000000, 0x12), // rgba(0,0,0,0.07)
        _ => rgb(pal().border_subtle),
    }
}
pub fn border_strong() -> Rgba {
    if increased_contrast() {
        rgb(pal().border_widget)
    } else {
        rgb(pal().border_strong)
    }
}
pub fn border_widget() -> Rgba {
    rgb(pal().border_widget)
}
pub fn tree_indent_guide() -> Rgba {
    with_alpha(pal().border_strong, 0x99)
}

// Ink / foreground
pub fn ink_primary() -> Rgba {
    rgb(pal().ink_primary)
}
pub fn ink_bright() -> Rgba {
    rgb(pal().ink_bright)
}
#[allow(dead_code)]
pub fn ink_activity() -> Rgba {
    rgb(pal().ink_activity)
}
pub fn ink_secondary() -> Rgba {
    rgb(pal().ink_secondary)
}
pub fn ink_muted() -> Rgba {
    if increased_contrast() {
        rgb(pal().ink_secondary)
    } else {
        rgb(pal().ink_muted)
    }
}
pub fn ink_placeholder() -> Rgba {
    rgb(pal().ink_placeholder)
}

// Primary button & theme accent
pub fn btn_primary_bg() -> Rgba {
    rgb(pal().accent)
}
pub fn btn_primary_hover() -> Rgba {
    rgb(pal().accent_hover)
}
pub fn btn_primary_fg() -> Rgba {
    rgb(pal().accent_fg)
}
pub fn accent() -> Rgba {
    rgb(pal().accent)
}
#[allow(dead_code)]
pub fn accent_hover() -> Rgba {
    rgb(pal().accent_hover)
}
pub fn accent_fg() -> Rgba {
    rgb(pal().accent_fg)
}
pub fn accent_link() -> Rgba {
    rgb(pal().accent_link)
}

// Operational states
pub fn ready() -> Rgba {
    rgb(pal().ready)
}
pub fn ready_tint() -> Rgba {
    with_alpha(pal().ready, 0x24)
}
pub fn accent_tint() -> Rgba {
    with_alpha(pal().accent, 0x24)
}
pub fn waiting() -> Rgba {
    rgb(pal().waiting)
}
pub fn waiting_tint() -> Rgba {
    with_alpha(pal().waiting, 0x26)
}
pub fn focus() -> Rgba {
    // High-luminance accent ring so focused controls exceed WCAG non-text contrast on bg_input.
    rgb(pal().accent_link)
}
pub fn selection_tint() -> Rgba {
    rgb(pal().selection)
}
pub fn selection_match_tint() -> Rgba {
    with_alpha(pal().selection, 0x66)
}
pub fn danger() -> Rgba {
    rgb(pal().danger)
}
pub fn danger_btn_bg() -> Rgba {
    rgb(pal().danger_btn_bg)
}
pub fn danger_btn_hover() -> Rgba {
    rgb(pal().danger_btn_hover)
}
pub fn danger_btn_fg() -> Rgba {
    rgb(pal().danger_btn_fg)
}
pub fn danger_tint() -> Rgba {
    with_alpha(pal().danger, 0x26)
}

fn blend_opaque(bg: u32, fg: u32, num: u32, den: u32) -> Rgba {
    let br = (bg >> 16) & 0xFF;
    let bgc = (bg >> 8) & 0xFF;
    let bb = bg & 0xFF;
    let fr = (fg >> 16) & 0xFF;
    let fgc = (fg >> 8) & 0xFF;
    let fb = fg & 0xFF;
    let r = ((br * (den - num) + fr * num) / den).min(255);
    let g = ((bgc * (den - num) + fgc * num) / den).min(255);
    let b = ((bb * (den - num) + fb * num) / den).min(255);
    rgb((r << 16) | (g << 8) | b)
}

/// Opaque dark crimson card fill so floating error toasts never let underlying terminal text bleed through.
pub fn danger_surface() -> Rgba {
    blend_opaque(pal().surface, pal().danger, 22, 100)
}

/// High-contrast rose-white foreground paired with `danger_surface()`.
pub fn danger_ink() -> Rgba {
    blend_opaque(pal().ink_bright, pal().danger, 28, 100)
}
pub fn folder_tint() -> Rgba {
    rgb(pal().folder)
}
pub fn terminal_cursor() -> Rgba {
    rgb(pal().cursor)
}

pub fn hsla_from_rgb(r: u8, g: u8, b: u8) -> Hsla {
    let hex = ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
    rgb(hex).into()
}

pub fn terminal_default_bg() -> (u8, u8, u8) {
    hex_to_rgb_tuple(pal().editor_bg)
}

pub fn terminal_default_fg() -> (u8, u8, u8) {
    hex_to_rgb_tuple(pal().ink_primary)
}

pub fn terminal_cursor_rgb() -> (u8, u8, u8) {
    hex_to_rgb_tuple(pal().cursor)
}

pub fn ansi_color(idx: usize) -> (u8, u8, u8) {
    pal().ansi_16[idx.min(15)]
}

pub fn xterm_256_rgb(idx: u8) -> (u8, u8, u8) {
    if idx < 16 {
        return ansi_color(idx as usize);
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
        mono_font_family()
    } else {
        family.trim()
    };
    #[cfg(target_os = "macos")]
    let fallbacks = vec![
        "SF Mono".into(),
        "Menlo".into(),
        "SFMono Nerd Font".into(),
        "JetBrainsMono Nerd Font Mono".into(),
        "FiraCode Nerd Font Mono".into(),
        "monospace".into(),
    ];
    #[cfg(not(target_os = "macos"))]
    let fallbacks = vec![
        "SFMono Nerd Font".into(),
        "JetBrainsMono Nerd Font Mono".into(),
        "FiraCode Nerd Font Mono".into(),
        "DejaVu Sans Mono".into(),
        "Liberation Mono".into(),
        "monospace".into(),
    ];
    Font {
        family: primary.to_string().into(),
        features: Default::default(),
        fallbacks: Some(FontFallbacks::from_fonts(fallbacks)),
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
    mono_font_with_family(mono_font_family(), bold, italic)
}

#[allow(dead_code)]
pub fn ui_px(base: f32, scale: f32) -> Pixels {
    px((base * scale).clamp(6.5, 32.0))
}

pub fn mono_font_family() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        macos_mono_font_for(MACOS_HAS_SF_MONO.load(Ordering::Relaxed))
    }
    #[cfg(not(target_os = "macos"))]
    {
        "SFMono Nerd Font"
    }
}

#[allow(dead_code)]
pub fn code_font_family() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        macos_mono_font_for(MACOS_HAS_SF_MONO.load(Ordering::Relaxed))
    }
    #[cfg(not(target_os = "macos"))]
    {
        "Monocraft"
    }
}

#[allow(dead_code)]
pub fn ui_font_family() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        ".SystemUIFont"
    }
    #[cfg(target_os = "windows")]
    {
        "Segoe UI"
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        "Inter"
    }
}

#[allow(dead_code)]
pub fn term_font_size() -> Pixels {
    px(DEFAULT_FONT_SIZE)
}

#[allow(dead_code)]
pub const MIN_FONT_SIZE: f32 = 7.0;
#[allow(dead_code)]
pub const MAX_FONT_SIZE: f32 = 20.0;
#[cfg(target_os = "macos")]
pub const DEFAULT_FONT_SIZE: f32 = 13.0;
#[cfg(not(target_os = "macos"))]
pub const DEFAULT_FONT_SIZE: f32 = 10.5;

// Live Editor Diff Gutter & Line Tints
pub fn diff_added_bar() -> Rgba {
    rgb(pal().diff_added)
}
pub fn diff_added_bg() -> Rgba {
    with_alpha(pal().diff_added, 0x1A)
}
pub fn diff_modified_bar() -> Rgba {
    rgb(pal().diff_modified)
}
pub fn diff_modified_bg() -> Rgba {
    with_alpha(pal().diff_modified, 0x1A)
}
pub fn diff_deleted_bar() -> Rgba {
    rgb(pal().diff_deleted)
}

// Lightweight Syntax Tokens
pub fn syn_keyword() -> Rgba {
    rgb(pal().syn_keyword)
}
pub fn syn_type() -> Rgba {
    rgb(pal().syn_type)
}
pub fn syn_string() -> Rgba {
    rgb(pal().syn_string)
}
pub fn syn_comment() -> Rgba {
    rgb(pal().syn_comment)
}
pub fn syn_number() -> Rgba {
    rgb(pal().syn_number)
}
pub fn syn_func() -> Rgba {
    rgb(pal().syn_func)
}
pub fn syn_ident() -> Rgba {
    rgb(pal().syn_ident)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn themes_have_distinct_palettes_and_scale_clamps() {
        let mut accents = std::collections::HashSet::new();
        for meta in ALL_THEMES {
            assert_eq!(ThemeId::from_key(meta.key), meta.id);
            let p = palette_for(meta.id);
            assert_ne!(p.editor_bg, p.ink_primary);
            assert_ne!(p.accent, p.accent_fg);
            accents.insert(p.accent);
        }
        assert_eq!(accents.len(), ALL_THEMES.len());

        set_ui_scale(0.3);
        assert_eq!(ui_scale(), MIN_UI_SCALE);
        assert_eq!(f32::from(s(24.0)), 12.0);
        assert_eq!(f32::from(st(12.0)), 6.5);

        set_ui_scale(0.75);
        assert_eq!(ui_scale(), 0.75);
        assert_eq!(f32::from(s(24.0)), 18.0);
        assert_eq!(f32::from(st(12.0)), 9.0);
        assert!(f32::from(st(11.0)) < f32::from(st(12.0)));

        set_ui_scale(2.0);
        assert_eq!(ui_scale(), MAX_UI_SCALE);

        set_ui_scale(DEFAULT_UI_SCALE);
        assert_eq!(ui_scale(), 1.0);
        assert_eq!(f32::from(st(13.0)), 13.0);
        assert_eq!(f32::from(st(10.0)), 10.0);
        assert_eq!(f32::from(s(20.0)), 20.0);
        set_theme(ThemeId::DarkModern);
        assert_eq!(danger_surface().a, 1.0);
        assert_eq!(danger_ink().a, 1.0);
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert!(ease_out_cubic(0.5) > 0.8);
        assert_eq!(ease_out_quart(0.0), 0.0);
        assert_eq!(ease_out_quart(1.0), 1.0);
        assert!(ease_out_quart(0.5) > 0.9);
        assert_eq!(ease_apple_spring(0.0), 0.0);
        assert_eq!(ease_apple_spring(1.0), 1.0);
        assert!(ease_apple_spring(0.5) > 0.90);

        // macOS monospace font selection falls back to Menlo when SF Mono is not globally installed.
        init_platform_fonts(&["Menlo".to_string(), "Helvetica".to_string()]);
        assert_eq!(
            macos_mono_font_for(MACOS_HAS_SF_MONO.load(Ordering::Relaxed)),
            "Menlo"
        );
        init_platform_fonts(&["SF Mono".to_string(), "Menlo".to_string()]);
        assert_eq!(
            macos_mono_font_for(MACOS_HAS_SF_MONO.load(Ordering::Relaxed)),
            "SF Mono"
        );
        init_platform_fonts(&[]);

        // OS accessibility preferences (Reduce Motion, Reduce Transparency, Increase Contrast)
        set_os_accessibility(true, true, true);
        assert!(reduced_motion());
        assert!(reduced_transparency());
        assert!(increased_contrast());
        assert_eq!(glass_surface().a, 1.0);
        assert_eq!(ink_muted(), ink_secondary());
        set_os_accessibility(false, false, false);
        set_user_reduced_motion(false);
        assert!(!reduced_motion());
        assert_eq!(normalize_theme_pref("auto"), "auto");
        assert_eq!(normalize_theme_pref("SYSTEM"), "auto");
        assert_eq!(normalize_theme_pref("apple-light"), "apple-light");
        assert_eq!(resolve_theme_key("auto", true), ThemeId::AppleGlass);
        assert_eq!(resolve_theme_key("auto", false), ThemeId::AppleLight);
        set_theme_by_key("auto");
        let _ = set_system_appearance(WindowAppearance::Light);
        assert_eq!(current_theme(), ThemeId::AppleLight);
        assert!(set_system_appearance(WindowAppearance::Dark));
        assert_eq!(current_theme(), ThemeId::AppleGlass);
        set_theme_by_key("apple-light");
        assert!(!set_system_appearance(WindowAppearance::Dark));
        assert_eq!(current_theme(), ThemeId::AppleLight);
        set_theme(ThemeId::AppleGlass);
        assert_eq!(switch_on_bg(), ready());
        set_theme(ThemeId::DarkModern);

        let mut hc: HoverCrossfade<&str> = HoverCrossfade::default();
        assert!(hc.set("a", true));
        assert!(!hc.set("a", true)); // idempotent
        assert!(hc.entering(&"a").is_some());
        assert!(hc.set("b", true));
        assert!(hc.entering(&"b").is_some());
        assert!(hc.leaving(&"a").is_some());
        // Stale leave from "a" must not disturb active "b".
        assert!(!hc.set("a", false));
        assert!(hc.is_hovered(&"b"));
        // Leaving "b" cleanly fades "b" out.
        assert!(hc.set("b", false));
        assert!(!hc.is_hovered(&"b"));
        assert!(hc.leaving(&"b").is_some());
    }

    fn srgb_channel_to_linear(channel: u8) -> f64 {
        let c = channel as f64 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }

    fn relative_luminance(hex: u32) -> f64 {
        let (r, g, b) = hex_to_rgb_tuple(hex);
        0.2126 * srgb_channel_to_linear(r)
            + 0.7152 * srgb_channel_to_linear(g)
            + 0.0722 * srgb_channel_to_linear(b)
    }

    fn contrast_ratio(a: u32, b: u32) -> f64 {
        let la = relative_luminance(a);
        let lb = relative_luminance(b);
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn all_themes_meet_wcag_aa_contrast_on_core_surfaces() {
        for meta in ALL_THEMES {
            let p = palette_for(meta.id);
            let name = meta.key;

            // Muted labels on surface, rail, canvas, and elevated panels.
            for (surf_name, bg) in [
                ("surface", p.surface),
                ("chrome_bg", p.chrome_bg),
                ("editor_bg", p.editor_bg),
                ("elevated", p.elevated),
            ] {
                let cr = contrast_ratio(p.ink_muted, bg);
                assert!(
                    cr >= 4.5,
                    "{name}: ink_muted (#{:06X}) on {surf_name} (#{bg:06X}) = {cr:.2}:1 (< 4.5:1)",
                    p.ink_muted
                );
            }

            // Placeholder text inside input boxes.
            let cr_placeholder = contrast_ratio(p.ink_placeholder, p.input_bg);
            assert!(
                cr_placeholder >= 4.5,
                "{name}: ink_placeholder on input_bg = {cr_placeholder:.2}:1 (< 4.5:1)"
            );

            // Syntax comments on editor canvas.
            let cr_comment = contrast_ratio(p.syn_comment, p.editor_bg);
            assert!(
                cr_comment >= 4.5,
                "{name}: syn_comment on editor_bg = {cr_comment:.2}:1 (< 4.5:1)"
            );

            // Danger ink on surface and elevated surfaces.
            for (surf_name, bg) in [("surface", p.surface), ("elevated", p.elevated)] {
                let cr = contrast_ratio(p.danger, bg);
                assert!(
                    cr >= 4.5,
                    "{name}: danger on {surf_name} = {cr:.2}:1 (< 4.5:1)"
                );
            }

            // Accent link on active list rows and standard surfaces.
            for (surf_name, bg) in [("list_active", p.list_active), ("surface", p.surface)] {
                let cr = contrast_ratio(p.accent_link, bg);
                assert!(
                    cr >= 4.5,
                    "{name}: accent_link on {surf_name} = {cr:.2}:1 (< 4.5:1)"
                );
            }

            // Primary button foreground on idle & hover button fills.
            let cr_btn = contrast_ratio(p.accent_fg, p.accent);
            assert!(
                cr_btn >= 4.5,
                "{name}: btn_primary_fg on btn_primary_bg = {cr_btn:.2}:1 (< 4.5:1)"
            );
            let cr_btn_hover = contrast_ratio(p.accent_fg, p.accent_hover);
            assert!(
                cr_btn_hover >= 4.5,
                "{name}: btn_primary_fg on btn_primary_hover = {cr_btn_hover:.2}:1 (< 4.5:1)"
            );

            // Destructive filled button foreground on idle & hover button fills (WCAG AA >= 4.5:1).
            let cr_danger_btn = contrast_ratio(p.danger_btn_fg, p.danger_btn_bg);
            assert!(
                cr_danger_btn >= 4.5,
                "{name}: danger_btn_fg on danger_btn_bg = {cr_danger_btn:.2}:1 (< 4.5:1)"
            );
            let cr_danger_btn_hover = contrast_ratio(p.danger_btn_fg, p.danger_btn_hover);
            assert!(
                cr_danger_btn_hover >= 4.5,
                "{name}: danger_btn_fg on danger_btn_hover = {cr_danger_btn_hover:.2}:1 (< 4.5:1)"
            );

            // Focus ring (uses accent_link) vs input background >= 3.0:1 (WCAG 1.4.11).
            let cr_focus = contrast_ratio(p.accent_link, p.input_bg);
            assert!(
                cr_focus >= 3.0,
                "{name}: focus ring on input_bg = {cr_focus:.2}:1 (< 3.0:1)"
            );
        }
    }

    #[test]
    fn quick_launch_agents_have_distinct_semantic_tints() {
        let agents = ["claude", "opencode", "jcode", "agy", "codex", "shell"];
        for theme_id in [ThemeId::AppleGlass, ThemeId::AppleLight] {
            set_theme(theme_id);
            let fgs: std::collections::HashSet<(u8, u8, u8)> = agents
                .iter()
                .map(|id| {
                    let (_, fg) = agent_semantic_colors(id);
                    (
                        (fg.r * 255.0).round() as u8,
                        (fg.g * 255.0).round() as u8,
                        (fg.b * 255.0).round() as u8,
                    )
                })
                .collect();
            assert_eq!(fgs.len(), agents.len(), "expected 6 distinct tints in {theme_id:?}");
        }
        set_theme(ThemeId::AppleGlass);
    }
}
