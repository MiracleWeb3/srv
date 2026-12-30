use gpui::{
    div, prelude::*, px, rgb, rgba, Animation, AnimationExt, AnyElement, Font, FontFallbacks,
    FontStyle, FontWeight, Hsla, Pixels, Rgba, SharedString, WindowAppearance,
    WindowBackgroundAppearance,
};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::{OnceLock, RwLock};
use std::time::{Duration, Instant};

pub const AUTO_THEME_KEY: &str = "auto";

/// Built-in color themes: Apple Liquid Glass, Anodized Obsidian, Swiss Ceramic, Warm Obsidian, VS Code classic & iconic game palettes.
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
    AnodizedObsidian = 8,
    SwissCeramic = 9,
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
    ThemeMeta {
        id: ThemeId::AnodizedObsidian,
        key: "anodized-obsidian",
        name: "Anodized Obsidian",
        subtitle: "Machined obsidian slate & warm amber signal",
    },
    ThemeMeta {
        id: ThemeId::SwissCeramic,
        key: "swiss-ceramic",
        name: "Swiss Ceramic",
        subtitle: "Warm alabaster ceramic, carbon ink & Braun vermilion",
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
            "anodized-obsidian" | "anodized" | "obsidian-pro" | "bet-a" => Self::AnodizedObsidian,
            "swiss-ceramic" | "ceramic" | "swiss" | "daylight" | "bet-b" => Self::SwissCeramic,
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
            8 => Self::AnodizedObsidian,
            9 => Self::SwissCeramic,
            _ => Self::DarkModern,
        }
    }

    #[inline]
    pub fn is_light(self) -> bool {
        matches!(self, Self::AppleLight | Self::SwissCeramic)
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

// Anodized Obsidian — SRV flagship dark instrument (#0A0B0E OLED bay, #111318 machined rail, warm amber signal, WCAG AA verified)
const PALETTE_ANODIZED_OBSIDIAN: ThemePalette = ThemePalette {
    editor_bg: 0x0A0B0E,
    chrome_bg: 0x111318,
    surface: 0x161820,
    elevated: 0x1E212B,
    input_bg: 0x222530,
    input_hover: 0x2C3040,
    list_active: 0x2D2418,
    border_subtle: 0x232632,
    border_strong: 0x34394A,
    border_widget: 0x4A5066,
    accent: 0xF0B45A,
    accent_hover: 0xF7C474,
    accent_fg: 0x0B0C10,
    accent_link: 0xF5C270,
    ink_primary: 0xECEEF2,
    ink_bright: 0xFFFFFF,
    ink_activity: 0xF5C270,
    ink_secondary: 0xB4BAC6,
    ink_muted: 0x959DAE,
    ink_placeholder: 0x9BA3B4,
    ready: 0x34D399,
    waiting: 0xF0B45A,
    danger: 0xFF7068,
    danger_btn_bg: 0xC82829,
    danger_btn_hover: 0xAF2021,
    danger_btn_fg: 0xFFFFFF,
    folder: 0xF0B45A,
    cursor: 0xF0B45A,
    selection: 0x3A2D1B,
    active_line: 0x14161D,
    diff_added: 0x34D399,
    diff_modified: 0xF0B45A,
    diff_deleted: 0xFF7068,
    syn_keyword: 0xF0B45A,
    syn_type: 0x5AD2C8,
    syn_string: 0x8EE0A8,
    syn_comment: 0x8690A2,
    syn_number: 0xF6C97E,
    syn_func: 0x8AB4FF,
    syn_ident: 0xE6E9F0,
    ansi_16: [
        (0x14, 0x16, 0x1C),
        (0xF0, 0x54, 0x54),
        (0x34, 0xD3, 0x99),
        (0xF0, 0xB4, 0x5A),
        (0x60, 0xA5, 0xFA),
        (0xC0, 0x84, 0xFC),
        (0x38, 0xBD, 0xF8),
        (0xEC, 0xEE, 0xF2),
        (0x62, 0x6A, 0x7E),
        (0xFF, 0x70, 0x68),
        (0x5E, 0xE8, 0xB5),
        (0xF7, 0xC9, 0x78),
        (0x8A, 0xBF, 0xFF),
        (0xD8, 0xA6, 0xFF),
        (0x67, 0xD4, 0xFF),
        (0xFF, 0xFF, 0xFF),
    ],
};

// Swiss Ceramic — Braun / Teenage Engineering daylight studio (#FAF8F3 proof paper, #ECE8DF ceramic rail, carbon ink & Braun vermilion, WCAG AA verified)
const PALETTE_SWISS_CERAMIC: ThemePalette = ThemePalette {
    editor_bg: 0xFAF8F3,
    chrome_bg: 0xECE8DF,
    surface: 0xFFFFFF,
    elevated: 0xF1EDE5,
    input_bg: 0xE7E2D8,
    input_hover: 0xDCD6CA,
    list_active: 0xF6E4DC,
    border_subtle: 0xE2DDD3,
    border_strong: 0xCFC8BC,
    border_widget: 0xB5AEA2,
    accent: 0xC83A10,
    accent_hover: 0xB0300B,
    accent_fg: 0xFFFFFF,
    accent_link: 0xB02F0A,
    ink_primary: 0x161614,
    ink_bright: 0x0A0A09,
    ink_activity: 0xB02F0A,
    ink_secondary: 0x3E3D39,
    ink_muted: 0x52504A,
    ink_placeholder: 0x52504A,
    ready: 0x1A7F37,
    waiting: 0xB85D00,
    danger: 0xB91C1C,
    danger_btn_bg: 0xB91C1C,
    danger_btn_hover: 0x991B1B,
    danger_btn_fg: 0xFFFFFF,
    folder: 0xC86B14,
    cursor: 0xC83A10,
    selection: 0xF3D4C8,
    active_line: 0xF2EEE6,
    diff_added: 0x1A7F37,
    diff_modified: 0xC83A10,
    diff_deleted: 0xB91C1C,
    syn_keyword: 0xB02F0A,
    syn_type: 0x0F5D6B,
    syn_string: 0x1B6E3A,
    syn_comment: 0x5A574F,
    syn_number: 0x7A3BA8,
    syn_func: 0x1E4E8C,
    syn_ident: 0x161614,
    ansi_16: [
        (0x16, 0x16, 0x14),
        (0xB9, 0x1C, 0x1C),
        (0x1A, 0x7F, 0x37),
        (0x9A, 0x58, 0x00),
        (0x1E, 0x4E, 0x8C),
        (0x7A, 0x3B, 0xA8),
        (0x0F, 0x5D, 0x6B),
        (0x6E, 0x6B, 0x63),
        (0x52, 0x50, 0x4A),
        (0xC8, 0x3A, 0x10),
        (0x1F, 0x8A, 0x3B),
        (0xB8, 0x5D, 0x00),
        (0x25, 0x63, 0xEB),
        (0x93, 0x33, 0xEA),
        (0x0E, 0x74, 0x90),
        (0x0A, 0x0A, 0x09),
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
static ADAPTIVE_CHROME_MODE: AtomicU8 = AtomicU8::new(AdaptiveChromeMode::Subtle as u8);
static AMBIENT_ACTIVE: AtomicBool = AtomicBool::new(false);
static AMBIENT_ANIMATING: AtomicBool = AtomicBool::new(false);
static AMBIENT_EPOCH: AtomicU64 = AtomicU64::new(1);
static AMBIENT: OnceLock<RwLock<AmbientState>> = OnceLock::new();

#[inline]
fn bump_ambient_epoch() {
    AMBIENT_EPOCH.fetch_add(1, Ordering::Release);
}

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
    current_theme().is_light()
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
        ThemeId::AnodizedObsidian => &PALETTE_ANODIZED_OBSIDIAN,
        ThemeId::SwissCeramic => &PALETTE_SWISS_CERAMIC,
    }
}

pub fn current_theme() -> ThemeId {
    ThemeId::from_u8(ACTIVE_THEME.load(Ordering::Acquire))
}

pub fn set_theme(id: ThemeId) {
    ACTIVE_THEME.store(id as u8, Ordering::Release);
    if let Some(lock) = AMBIENT.get() {
        let mut guard = lock.write().unwrap_or_else(|e| e.into_inner());
        guard.cached_key = None;
        guard.cached = None;
        guard.from_chrome = None;
        guard.to_chrome = None;
        guard.blend_key = None;
    }
    bump_ambient_epoch();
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
    set_adaptive_chrome_mode(AdaptiveChromeMode::from_key(&settings.adaptive_chrome));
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

// ============================================================================
// Chameleon Chrome — dynamic Oklab adaptive chrome & WCAG AA calibration
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum AdaptiveChromeMode {
    Off = 0,
    Subtle = 1,
    Vivid = 2,
    /// Decoupled signal-only chameleon: keeps chassis/rail/surface/editor paper 100% pure base material
    /// while morphing only keycap accents, active row indicators, focus rings & optical rims in Oklab.
    Keycaps = 3,
    /// Decoupled anodized cartridge: pure base chassis + keycap accents + recessed dark OLED terminal
    /// cartridge subtly pigmented per active agent (on Light themes, terminal sits inside a dark OLED bay).
    Cartridge = 4,
}

impl AdaptiveChromeMode {
    pub fn from_key(key: &str) -> Self {
        match key.trim().to_ascii_lowercase().as_str() {
            "off" | "none" | "disabled" => Self::Off,
            "vivid" | "rich" | "strong" => Self::Vivid,
            "keycaps" | "keycap" | "signals" | "accent" => Self::Keycaps,
            "cartridge" | "deck" | "oled" => Self::Cartridge,
            _ => Self::Subtle,
        }
    }

    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Off,
            2 => Self::Vivid,
            3 => Self::Keycaps,
            4 => Self::Cartridge,
            _ => Self::Subtle,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Subtle => "subtle",
            Self::Vivid => "vivid",
            Self::Keycaps => "keycaps",
            Self::Cartridge => "cartridge",
        }
    }

    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Subtle => "Subtle",
            Self::Vivid => "Vivid",
            Self::Keycaps => "Keycaps",
            Self::Cartridge => "Cartridge",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServerAccentPreset {
    pub key: &'static str,
    pub label: &'static str,
    pub hex: u32,
}

#[allow(dead_code)]
pub const SERVER_ACCENT_PRESETS: &[ServerAccentPreset] = &[
    ServerAccentPreset {
        key: "crimson",
        label: "Crimson (Prod)",
        hex: 0xE5484D,
    },
    ServerAccentPreset {
        key: "amber",
        label: "Amber (Staging)",
        hex: 0xF5A623,
    },
    ServerAccentPreset {
        key: "emerald",
        label: "Emerald",
        hex: 0x30D158,
    },
    ServerAccentPreset {
        key: "azure",
        label: "Azure",
        hex: 0x0A84FF,
    },
    ServerAccentPreset {
        key: "indigo",
        label: "Indigo",
        hex: 0x5E5CE6,
    },
    ServerAccentPreset {
        key: "terracotta",
        label: "Terracotta",
        hex: 0xD97757,
    },
    ServerAccentPreset {
        key: "violet",
        label: "Violet",
        hex: 0xBF5AF2,
    },
];

fn parse_hex_color(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    let hex_part = trimmed
        .strip_prefix('#')
        .or_else(|| trimmed.strip_prefix("0x"))
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if hex_part.len() == 6 && hex_part.bytes().all(|b| b.is_ascii_hexdigit()) {
        u32::from_str_radix(hex_part, 16).ok()
    } else {
        None
    }
}

#[allow(dead_code)]
pub fn parse_accent_color(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(preset) = SERVER_ACCENT_PRESETS
        .iter()
        .find(|p| p.key.eq_ignore_ascii_case(trimmed))
    {
        return Some(preset.hex);
    }
    parse_hex_color(trimmed)
}

pub fn normalize_accent_pref(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(preset) = SERVER_ACCENT_PRESETS
        .iter()
        .find(|p| p.key.eq_ignore_ascii_case(trimmed))
    {
        return Some(preset.key.to_string());
    }
    parse_hex_color(trimmed).map(|hex| format!("#{hex:06X}"))
}

#[allow(dead_code)]
pub fn agent_ambient_seed(agent_id: &str) -> Option<u32> {
    let k = agent_id.trim().to_ascii_lowercase();
    if k.is_empty() || k.contains("shell") || k.contains("bash") || k.contains("zsh") || k == "sh" {
        None
    } else if k.contains("claude") {
        Some(0xD97757)
    } else if k.contains("codex") || k.contains("openai") || k.contains("gpt") {
        Some(0x30D158)
    } else if k.contains("agy") || k.contains("antigravity") {
        Some(0x5E5CE6)
    } else if k.contains("gemini") {
        Some(0x0A84FF)
    } else if k.contains("jcode") {
        Some(0xBF5AF2)
    } else if k.contains("opencode") {
        Some(0x6E829C)
    } else if k == "pi" || k.starts_with("pi-") || k.ends_with("-pi") {
        Some(0xFF375F)
    } else {
        None
    }
}

#[inline]
fn srgb_lut_f64() -> &'static [f64; 256] {
    static LUT: OnceLock<[f64; 256]> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut t = [0.0_f64; 256];
        for i in 0..256 {
            let c = i as f64 / 255.0;
            t[i] = if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            };
        }
        t
    })
}

#[inline]
fn srgb_lut_f32() -> &'static [f32; 256] {
    static LUT: OnceLock<[f32; 256]> = OnceLock::new();
    LUT.get_or_init(|| {
        let src = srgb_lut_f64();
        let mut t = [0.0_f32; 256];
        for i in 0..256 {
            t[i] = src[i] as f32;
        }
        t
    })
}

#[inline]
fn srgb_channel_to_linear(channel: u8) -> f64 {
    srgb_lut_f64()[channel as usize]
}

#[inline]
fn relative_luminance(hex: u32) -> f64 {
    let (r, g, b) = hex_to_rgb_tuple(hex);
    0.2126 * srgb_channel_to_linear(r)
        + 0.7152 * srgb_channel_to_linear(g)
        + 0.0722 * srgb_channel_to_linear(b)
}

#[inline]
fn contrast_ratio(a: u32, b: u32) -> f64 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Oklab {
    l: f32,
    a: f32,
    b: f32,
}

#[inline]
fn linear_to_srgb_f32(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

fn rgb_u32_to_oklab(hex: u32) -> Oklab {
    let lut = srgb_lut_f32();
    let r = lut[((hex >> 16) & 0xFF) as usize];
    let g = lut[((hex >> 8) & 0xFF) as usize];
    let b = lut[(hex & 0xFF) as usize];

    let l = 0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_995 * b;
    let m = 0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b;
    let s = 0.088_302_46 * r + 0.281_718_84 * g + 0.629_978_7 * b;

    let l_ = l.cbrt();
    let m_ = m.cbrt();
    let s_ = s.cbrt();

    Oklab {
        l: 0.210_454_26 * l_ + 0.793_617_8 * m_ - 0.004_072_047 * s_,
        a: 1.977_998_5 * l_ - 2.428_592_2 * m_ + 0.450_593_7 * s_,
        b: 0.025_904_037 * l_ + 0.782_771_77 * m_ - 0.808_675_77 * s_,
    }
}

#[inline]
fn oklab_to_linear_rgb(c: Oklab) -> (f32, f32, f32) {
    let l_ = c.l + 0.396_337_78 * c.a + 0.215_803_76 * c.b;
    let m_ = c.l - 0.105_561_35 * c.a - 0.063_854_17 * c.b;
    let s_ = c.l - 0.089_484_18 * c.a - 1.291_485_5 * c.b;

    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;

    let r = 4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_93 * s;
    let g = -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s;
    let b = -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s;
    (r, g, b)
}

#[inline]
fn linear_rgb_in_gamut(r: f32, g: f32, b: f32) -> bool {
    const EPS: f32 = 1e-4;
    (-EPS..=1.0 + EPS).contains(&r)
        && (-EPS..=1.0 + EPS).contains(&g)
        && (-EPS..=1.0 + EPS).contains(&b)
}

fn oklab_to_rgb_u32(c: Oklab) -> u32 {
    let l = c.l.clamp(0.0, 1.0);
    let (mut r, mut g, mut b) = oklab_to_linear_rgb(Oklab { l, a: c.a, b: c.b });
    // Preserve exact Oklab hue & lightness when shifting L pushes chroma outside sRGB.
    if !linear_rgb_in_gamut(r, g, b) {
        let mut lo = 0.0_f32;
        let mut hi = 1.0_f32;
        for _ in 0..14 {
            let mid = 0.5 * (lo + hi);
            let (rr, gg, bb) = oklab_to_linear_rgb(Oklab {
                l,
                a: c.a * mid,
                b: c.b * mid,
            });
            if linear_rgb_in_gamut(rr, gg, bb) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        (r, g, b) = oklab_to_linear_rgb(Oklab {
            l,
            a: c.a * lo,
            b: c.b * lo,
        });
    }
    let ru = (linear_to_srgb_f32(r) * 255.0).round().clamp(0.0, 255.0) as u32;
    let gu = (linear_to_srgb_f32(g) * 255.0).round().clamp(0.0, 255.0) as u32;
    let bu = (linear_to_srgb_f32(b) * 255.0).round().clamp(0.0, 255.0) as u32;
    (ru << 16) | (gu << 8) | bu
}

/// Extracts a vivid, balanced dominant accent color (`0xRRGGBB`) from a decoded BGRA image buffer
/// in O(1) strided samples (<= 256 samples regardless of cover resolution, < 15 microseconds).
/// Uses Oklab perceptual chroma × balanced lightness scoring to reject washed-out whites, dark blacks,
/// and muddy grays while preserving authentic album-art color identity.
pub fn extract_dominant_accent_bgra(bgra: &[u8], width: usize, height: usize) -> Option<u32> {
    if width == 0 || height == 0 || bgra.len() < width.saturating_mul(height).saturating_mul(4) {
        return None;
    }
    const GRID: usize = 16;
    let step_x = (width / GRID).max(1);
    let step_y = (height / GRID).max(1);

    // 12 hue buckets around the Oklab chroma wheel (30 deg each), weighted by chroma * lightness balance.
    let mut bucket_w = [0.0_f32; 12];
    let mut bucket_l = [0.0_f32; 12];
    let mut bucket_a = [0.0_f32; 12];
    let mut bucket_b = [0.0_f32; 12];

    let mut y = step_y / 2;
    while y < height {
        let row_off = y * width * 4;
        let mut x = step_x / 2;
        while x < width {
            let off = row_off + x * 4;
            let a_ch = bgra[off + 3];
            if a_ch >= 180 {
                let b_ch = bgra[off] as u32;
                let g_ch = bgra[off + 1] as u32;
                let r_ch = bgra[off + 2] as u32;
                let hex = (r_ch << 16) | (g_ch << 8) | b_ch;
                let lab = rgb_u32_to_oklab(hex);
                let chroma = lab.a.hypot(lab.b);
                // Ignore near-achromatic grays, crushed blacks, and blown-out whites.
                if chroma > 0.035 && lab.l > 0.16 && lab.l < 0.92 {
                    let l_balance = 1.0 - ((lab.l - 0.58).abs() / 0.50).min(0.85);
                    let weight = chroma * chroma * (0.35 + l_balance);
                    let angle = lab.b.atan2(lab.a); // -PI..=PI
                    let norm = (angle + std::f32::consts::PI) / std::f32::consts::TAU;
                    let idx = ((norm * 12.0).floor() as usize).min(11);
                    bucket_w[idx] += weight;
                    bucket_l[idx] += lab.l * weight;
                    bucket_a[idx] += lab.a * weight;
                    bucket_b[idx] += lab.b * weight;
                }
            }
            x += step_x;
        }
        y += step_y;
    }

    let mut best_idx = None;
    let mut best_w = 0.0_f32;
    for i in 0..12 {
        if bucket_w[i] > best_w {
            best_w = bucket_w[i];
            best_idx = Some(i);
        }
    }
    let idx = best_idx?;
    let w = bucket_w[idx];
    if w <= 1e-6 {
        return None;
    }
    let avg_l = (bucket_l[idx] / w).clamp(0.56, 0.78);
    let mut avg_a = bucket_a[idx] / w;
    let mut avg_b = bucket_b[idx] / w;
    let c = avg_a.hypot(avg_b);
    // Lift subtly muted artwork hues so the 2px optical catchlight & spectrum bars read crisp.
    if c > 1e-4 && c < 0.13 {
        let boost = (0.13 / c).min(1.65);
        avg_a *= boost;
        avg_b *= boost;
    }
    Some(oklab_to_rgb_u32(Oklab {
        l: avg_l,
        a: avg_a,
        b: avg_b,
    }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ResolvedChrome {
    chrome_bg: u32,
    titlebar_bg: u32,
    surface: u32,
    elevated: u32,
    input_bg: u32,
    input_hover: u32,
    list_active: u32,
    selection: u32,
    terminal_bg: u32,
    terminal_cursor: u32,
    terminal_selection: u32,
    terminal_is_dark_cartridge: bool,
    border_subtle: u32,
    border_strong: u32,
    border_widget: u32,
    apple_hairline_rgb: u32,
    apple_hairline_alpha: u8,
    glass_rim_rgb: u32,
    glass_rim_alpha: u8,
    accent: u32,
    accent_hover: u32,
    accent_fg: u32,
    accent_link: u32,
    folder: u32,
}

impl ResolvedChrome {
    #[inline]
    fn from_palette(id: ThemeId) -> Self {
        let p = palette_for(id);
        let is_light = id.is_light();
        Self {
            chrome_bg: p.chrome_bg,
            titlebar_bg: p.editor_bg,
            surface: p.surface,
            elevated: p.elevated,
            input_bg: p.input_bg,
            input_hover: p.input_hover,
            list_active: p.list_active,
            selection: p.selection,
            terminal_bg: p.editor_bg,
            terminal_cursor: p.cursor,
            terminal_selection: p.selection,
            terminal_is_dark_cartridge: false,
            border_subtle: p.border_subtle,
            border_strong: p.border_strong,
            border_widget: p.border_widget,
            apple_hairline_rgb: if is_light { 0x000000 } else { 0xFFFFFF },
            apple_hairline_alpha: if is_light { 0x12 } else { 0x14 },
            glass_rim_rgb: if is_light { 0x000000 } else { 0xFFFFFF },
            glass_rim_alpha: match id {
                ThemeId::AppleGlass | ThemeId::AppleLight => 0x14,
                ThemeId::AnodizedObsidian | ThemeId::SwissCeramic => 0x18,
                _ => 0x20,
            },
            accent: p.accent,
            accent_hover: p.accent_hover,
            accent_fg: p.accent_fg,
            accent_link: p.accent_link,
            folder: p.folder,
        }
    }
}

fn tint_surface(
    base_hex: u32,
    seed_lab: Oklab,
    strength: f32,
    blend: f32,
    max_chroma: f32,
    is_light: bool,
    lock_luminance: bool,
) -> u32 {
    let base_lab = rgb_u32_to_oklab(base_hex);
    // Derive target chroma directly from `seed_lab` (not blended against `base_lab.a/b`)
    // so strongly tinted base tokens (e.g. DarkModern's blue `#04395E`) never cancel warm
    // complementary seeds (e.g. Claude `#D97757`) into muddy grey, while `strength == 0`
    // remains byte-identical to `base_hex`.
    let mut ta = seed_lab.a * blend;
    let mut tb = seed_lab.b * blend;
    let tc = ta.hypot(tb);
    if tc > max_chroma && tc > 1e-6 {
        let scale = max_chroma / tc;
        ta *= scale;
        tb *= scale;
    }
    let a = base_lab.a + (ta - base_lab.a) * strength;
    let b = base_lab.b + (tb - base_lab.b) * strength;

    // Pure white cards (0xFFFFFF on AppleLight) sit at the tip of sRGB with 0 chroma;
    // step L down ~1-2% so elevated light cards pick up a whisper tint while keeping > 5:1 CR.
    let cand_l = if is_light && base_hex == 0xFFFFFF {
        let dip = if max_chroma <= 0.020 { 0.012 } else { 0.020 };
        1.0 - dip * strength
    } else {
        base_lab.l
    };

    let mut hex = oklab_to_rgb_u32(Oklab { l: cand_l, a, b });
    if !lock_luminance {
        return hex;
    }

    let base_lum = relative_luminance(base_hex);
    if !is_light {
        if relative_luminance(hex) > base_lum {
            let mut lo = 0.0_f32;
            let mut hi = cand_l;
            for _ in 0..16 {
                let mid = 0.5 * (lo + hi);
                let cand = oklab_to_rgb_u32(Oklab { l: mid, a, b });
                if relative_luminance(cand) <= base_lum {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            hex = oklab_to_rgb_u32(Oklab { l: lo, a, b });
        }
    } else if base_hex != 0xFFFFFF && relative_luminance(hex) < base_lum {
        let mut lo = cand_l;
        let mut hi = 1.0_f32;
        for _ in 0..16 {
            let mid = 0.5 * (lo + hi);
            let cand = oklab_to_rgb_u32(Oklab { l: mid, a, b });
            if relative_luminance(cand) >= base_lum {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        hex = oklab_to_rgb_u32(Oklab { l: hi, a, b });
    }
    hex
}

fn tint_specular_edge(
    is_dark_edge: bool,
    seed_lab: Oklab,
    strength: f32,
    blend: f32,
    max_chroma: f32,
) -> u32 {
    let mut ta = seed_lab.a * blend;
    let mut tb = seed_lab.b * blend;
    let tc = ta.hypot(tb);
    if tc > max_chroma && tc > 1e-6 {
        let scale = max_chroma / tc;
        ta *= scale;
        tb *= scale;
    }
    let a = ta * strength;
    let b = tb * strength;
    let l = if is_dark_edge {
        0.28 * strength
    } else {
        1.0 - 0.10 * strength
    };
    oklab_to_rgb_u32(Oklab { l, a, b })
}

fn solve_accent_pair(blended: Oklab) -> (u32, u32, u32) {
    const WHITE_INK: u32 = 0xFFFFFF;
    const DARK_INK: u32 = 0x101012;

    let mut prefer_dark = blended.l > 0.72;
    let mut accent = 0_u32;
    let mut chosen_l = blended.l.clamp(0.0, 1.0);
    let mut fg = WHITE_INK;

    if !prefer_dark {
        let cand = oklab_to_rgb_u32(blended);
        if contrast_ratio(WHITE_INK, cand) >= 4.70 {
            accent = cand;
        } else {
            let mut lo = 0.0_f32;
            let mut hi = chosen_l;
            for _ in 0..18 {
                let mid = 0.5 * (lo + hi);
                let c = oklab_to_rgb_u32(Oklab {
                    l: mid,
                    a: blended.a,
                    b: blended.b,
                });
                if contrast_ratio(WHITE_INK, c) >= 4.70 {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            if lo >= 0.44 {
                chosen_l = lo;
                accent = oklab_to_rgb_u32(Oklab {
                    l: lo,
                    a: blended.a,
                    b: blended.b,
                });
            } else {
                prefer_dark = true;
            }
        }
    }

    if prefer_dark {
        fg = DARK_INK;
        let cand = oklab_to_rgb_u32(blended);
        if contrast_ratio(DARK_INK, cand) >= 4.70 {
            accent = cand;
        } else {
            let mut lo = chosen_l;
            let mut hi = 1.0_f32;
            for _ in 0..18 {
                let mid = 0.5 * (lo + hi);
                let c = oklab_to_rgb_u32(Oklab {
                    l: mid,
                    a: blended.a,
                    b: blended.b,
                });
                if contrast_ratio(DARK_INK, c) >= 4.70 {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            chosen_l = hi;
            accent = oklab_to_rgb_u32(Oklab {
                l: hi,
                a: blended.a,
                b: blended.b,
            });
        }
    }

    let accent_hover = if fg == WHITE_INK {
        let hl = (chosen_l - 0.04).max(0.0);
        let mut h = oklab_to_rgb_u32(Oklab {
            l: hl,
            a: blended.a,
            b: blended.b,
        });
        if contrast_ratio(fg, h) < 4.65 {
            let mut lo = 0.0_f32;
            let mut hi = hl;
            for _ in 0..16 {
                let mid = 0.5 * (lo + hi);
                let c = oklab_to_rgb_u32(Oklab {
                    l: mid,
                    a: blended.a,
                    b: blended.b,
                });
                if contrast_ratio(fg, c) >= 4.65 {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            h = oklab_to_rgb_u32(Oklab {
                l: lo,
                a: blended.a,
                b: blended.b,
            });
        }
        h
    } else {
        let hl = (chosen_l + 0.04).min(1.0);
        let mut h = oklab_to_rgb_u32(Oklab {
            l: hl,
            a: blended.a,
            b: blended.b,
        });
        if contrast_ratio(fg, h) < 4.65 {
            let mut lo = hl;
            let mut hi = 1.0_f32;
            for _ in 0..16 {
                let mid = 0.5 * (lo + hi);
                let c = oklab_to_rgb_u32(Oklab {
                    l: mid,
                    a: blended.a,
                    b: blended.b,
                });
                if contrast_ratio(fg, c) >= 4.65 {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            h = oklab_to_rgb_u32(Oklab {
                l: hi,
                a: blended.a,
                b: blended.b,
            });
        }
        h
    };

    (accent, accent_hover, fg)
}

fn solve_accent_link(
    blended: Oklab,
    list_active: u32,
    surface: u32,
    input_bg: u32,
    is_light: bool,
) -> u32 {
    let ok = |hex: u32| -> bool {
        contrast_ratio(hex, list_active) >= 4.65
            && contrast_ratio(hex, surface) >= 4.65
            && contrast_ratio(hex, input_bg) >= 3.15
    };
    let start = oklab_to_rgb_u32(blended);
    if ok(start) {
        return start;
    }
    if !is_light {
        let mut lo = blended.l.clamp(0.0, 1.0);
        let mut hi = 1.0_f32;
        for _ in 0..18 {
            let mid = 0.5 * (lo + hi);
            let cand = oklab_to_rgb_u32(Oklab {
                l: mid,
                a: blended.a,
                b: blended.b,
            });
            if ok(cand) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        oklab_to_rgb_u32(Oklab {
            l: hi,
            a: blended.a,
            b: blended.b,
        })
    } else {
        let mut lo = 0.0_f32;
        let mut hi = blended.l.clamp(0.0, 1.0);
        for _ in 0..18 {
            let mid = 0.5 * (lo + hi);
            let cand = oklab_to_rgb_u32(Oklab {
                l: mid,
                a: blended.a,
                b: blended.b,
            });
            if ok(cand) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        oklab_to_rgb_u32(Oklab {
            l: lo,
            a: blended.a,
            b: blended.b,
        })
    }
}

fn resolve_ambient_chrome(
    id: ThemeId,
    mode: AdaptiveChromeMode,
    seed_lab: Oklab,
    strength: f32,
) -> ResolvedChrome {
    let strength = strength.clamp(0.0, 1.0);
    if mode == AdaptiveChromeMode::Off {
        return ResolvedChrome::from_palette(id);
    }
    let is_light = id.is_light();
    // In Cartridge mode on Light themes, the recessed dark anodized OLED terminal bay stays active
    // even when viewing a neutral shell session (strength == 0) so the studio contrast never flickers.
    if strength <= 1e-4 && !(mode == AdaptiveChromeMode::Cartridge && is_light) {
        return ResolvedChrome::from_palette(id);
    }

    let p = palette_for(id);

    // Decoupled pure-material modes (`Keycaps` & `Cartridge`):
    // Base chassis, rail, cards, inputs & editor paper remain 100% pure — zero pastel/muddy wash.
    if matches!(
        mode,
        AdaptiveChromeMode::Keycaps | AdaptiveChromeMode::Cartridge
    ) {
        let base = ResolvedChrome::from_palette(id);
        let active_blend = 0.64_f32;
        let active_chroma = if is_light { 0.048 } else { 0.082 };
        let border_blend = 0.44_f32;
        let border_chroma = 0.064_f32;

        let list_active = if strength > 1e-4 {
            tint_surface(
                p.list_active,
                seed_lab,
                strength,
                active_blend,
                active_chroma,
                is_light,
                true,
            )
        } else {
            p.list_active
        };
        let selection = if strength > 1e-4 {
            tint_surface(
                p.selection,
                seed_lab,
                strength,
                active_blend,
                active_chroma,
                is_light,
                true,
            )
        } else {
            p.selection
        };
        let border_widget = if strength > 1e-4 {
            tint_surface(
                p.border_widget,
                seed_lab,
                strength,
                border_blend,
                border_chroma,
                is_light,
                false,
            )
        } else {
            p.border_widget
        };
        let glass_rim_rgb = if strength > 1e-4 {
            tint_specular_edge(is_light, seed_lab, strength, border_blend, border_chroma)
        } else {
            base.glass_rim_rgb
        };
        let (accent, accent_hover, accent_fg, accent_link) = if strength > 1e-4 {
            let base_acc = rgb_u32_to_oklab(p.accent);
            let tb = 0.96 * strength;
            let blended_acc = Oklab {
                l: base_acc.l + (seed_lab.l - base_acc.l) * tb,
                a: base_acc.a + (seed_lab.a - base_acc.a) * tb,
                b: base_acc.b + (seed_lab.b - base_acc.b) * tb,
            };
            let (a, ah, af) = solve_accent_pair(blended_acc);
            let al = solve_accent_link(blended_acc, list_active, p.surface, p.input_bg, is_light);
            (a, ah, af, al)
        } else {
            (p.accent, p.accent_hover, p.accent_fg, p.accent_link)
        };

        let (terminal_bg, terminal_cursor, terminal_selection, terminal_is_dark_cartridge) =
            if mode == AdaptiveChromeMode::Cartridge {
                if is_light {
                    // Recessed matte anodized OLED bay inside Swiss Ceramic / Apple Light chassis.
                    const OLED_BASE: u32 = 0x131418;
                    const OLED_SEL: u32 = 0x26324A;
                    let t_bg = if strength > 1e-4 {
                        tint_surface(OLED_BASE, seed_lab, strength, 0.24, 0.026, false, true)
                    } else {
                        OLED_BASE
                    };
                    let t_sel = if strength > 1e-4 {
                        tint_surface(OLED_SEL, seed_lab, strength, 0.60, 0.072, false, true)
                    } else {
                        OLED_SEL
                    };
                    let t_cur = if strength > 1e-4 {
                        solve_accent_link(seed_lab, t_sel, t_bg, t_bg, false)
                    } else {
                        PALETTE_ANODIZED_OBSIDIAN.cursor
                    };
                    (t_bg, t_cur, t_sel, true)
                } else {
                    // Subtle recessed anodized bay on Dark themes (luminance locked <= editor_bg).
                    let t_bg = tint_surface(p.editor_bg, seed_lab, strength, 0.16, 0.018, false, true);
                    let t_cur = solve_accent_link(seed_lab, selection, t_bg, t_bg, false);
                    (t_bg, t_cur, selection, false)
                }
            } else {
                let t_cur = if strength > 1e-4 {
                    accent_link
                } else {
                    p.cursor
                };
                (p.editor_bg, t_cur, selection, false)
            };

        let folder = if strength > 1e-4 {
            lerp_hex_oklab(p.folder, accent_link, 0.85 * strength)
        } else {
            p.folder
        };

        return ResolvedChrome {
            chrome_bg: p.chrome_bg,
            titlebar_bg: p.editor_bg,
            surface: p.surface,
            elevated: p.elevated,
            input_bg: p.input_bg,
            input_hover: p.input_hover,
            list_active,
            selection,
            terminal_bg,
            terminal_cursor,
            terminal_selection,
            terminal_is_dark_cartridge,
            border_subtle: p.border_subtle,
            border_strong: p.border_strong,
            border_widget,
            apple_hairline_rgb: base.apple_hairline_rgb,
            apple_hairline_alpha: base.apple_hairline_alpha,
            glass_rim_rgb,
            glass_rim_alpha: base.glass_rim_alpha,
            accent,
            accent_hover,
            accent_fg,
            accent_link,
            folder,
        };
    }

    let (
        l1_blend,
        l1_chroma,
        l2_blend,
        l2_chroma,
        border_blend,
        border_chroma,
        active_blend,
        active_chroma,
        accent_blend,
        glass_alpha_boost,
    ) = match mode {
        AdaptiveChromeMode::Off
        | AdaptiveChromeMode::Keycaps
        | AdaptiveChromeMode::Cartridge => unreachable!(),
        AdaptiveChromeMode::Subtle => (
            0.20,
            if is_light { 0.026 } else { 0.036 },
            0.14,
            if is_light { 0.020 } else { 0.028 },
            0.34,
            0.052,
            0.56,
            if is_light { 0.052 } else { 0.078 },
            0.94,
            6.0_f32,
        ),
        AdaptiveChromeMode::Vivid => (
            0.30,
            if is_light { 0.040 } else { 0.056 },
            0.22,
            if is_light { 0.034 } else { 0.046 },
            0.50,
            0.078,
            0.84,
            if is_light { 0.068 } else { 0.104 },
            1.00,
            12.0_f32,
        ),
    };

    // Layer 1: Structural chrome (sidebar & titlebar; editor_bg/bg_canvas stays pure)
    let chrome_bg = tint_surface(p.chrome_bg, seed_lab, strength, l1_blend, l1_chroma, is_light, true);
    let titlebar_bg = tint_surface(p.editor_bg, seed_lab, strength, l1_blend, l1_chroma, is_light, true);

    // Layer 2: Cards, elevated surfaces, inputs, borders & active rows
    let surface = tint_surface(p.surface, seed_lab, strength, l2_blend, l2_chroma, is_light, true);
    let elevated = tint_surface(p.elevated, seed_lab, strength, l2_blend, l2_chroma, is_light, true);
    let input_bg = tint_surface(p.input_bg, seed_lab, strength, l2_blend, l2_chroma, is_light, true);
    let input_hover = tint_surface(p.input_hover, seed_lab, strength, l2_blend, l2_chroma, is_light, true);
    let list_active = tint_surface(p.list_active, seed_lab, strength, active_blend, active_chroma, is_light, true);
    let selection = tint_surface(p.selection, seed_lab, strength, active_blend, active_chroma, is_light, true);

    let border_subtle = tint_surface(p.border_subtle, seed_lab, strength, border_blend, border_chroma, is_light, false);
    let border_strong = tint_surface(p.border_strong, seed_lab, strength, border_blend, border_chroma, is_light, false);
    let border_widget = tint_surface(p.border_widget, seed_lab, strength, border_blend, border_chroma, is_light, false);

    let specular_rgb = tint_specular_edge(is_light, seed_lab, strength, border_blend, border_chroma);
    let alpha_boost = (glass_alpha_boost * strength).round().clamp(0.0, 16.0) as u8;
    let apple_hairline_alpha = if is_light {
        0x12_u8.saturating_add(alpha_boost.min(8))
    } else {
        0x14_u8.saturating_add(alpha_boost)
    };
    let glass_rim_alpha = match id {
        ThemeId::AppleGlass => 0x14_u8.saturating_add(alpha_boost),
        ThemeId::AppleLight => 0x14_u8.saturating_add(alpha_boost.min(8)),
        ThemeId::AnodizedObsidian | ThemeId::SwissCeramic => 0x18_u8.saturating_add(alpha_boost.min(8)),
        _ => 0x20_u8.saturating_add(alpha_boost.min(6)),
    };

    // Layer 3: Focal accents (primary buttons, links & focus rings)
    let base_acc = rgb_u32_to_oklab(p.accent);
    let tb = accent_blend * strength;
    let blended_acc = Oklab {
        l: base_acc.l + (seed_lab.l - base_acc.l) * tb,
        a: base_acc.a + (seed_lab.a - base_acc.a) * tb,
        b: base_acc.b + (seed_lab.b - base_acc.b) * tb,
    };
    let (accent, accent_hover, accent_fg) = solve_accent_pair(blended_acc);
    let accent_link = solve_accent_link(blended_acc, list_active, surface, input_bg, is_light);
    let folder = lerp_hex_oklab(p.folder, accent_link, 0.85 * strength);

    ResolvedChrome {
        chrome_bg,
        titlebar_bg,
        surface,
        elevated,
        input_bg,
        input_hover,
        list_active,
        selection,
        terminal_bg: p.editor_bg,
        terminal_cursor: p.cursor,
        terminal_selection: selection,
        terminal_is_dark_cartridge: false,
        border_subtle,
        border_strong,
        border_widget,
        apple_hairline_rgb: specular_rgb,
        apple_hairline_alpha,
        glass_rim_rgb: specular_rgb,
        glass_rim_alpha,
        accent,
        accent_hover,
        accent_fg,
        accent_link,
        folder,
    }
}

fn lerp_hex_oklab(a: u32, b: u32, t: f32) -> u32 {
    if a == b || t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    let la = rgb_u32_to_oklab(a);
    let lb = rgb_u32_to_oklab(b);
    oklab_to_rgb_u32(Oklab {
        l: la.l + (lb.l - la.l) * t,
        a: la.a + (lb.a - la.a) * t,
        b: la.b + (lb.b - la.b) * t,
    })
}

#[inline]
fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    (a as f32 + (b as f32 - a as f32) * t)
        .round()
        .clamp(0.0, 255.0) as u8
}

/// Smoothly interpolates every resolved chrome token directly in perceptual Oklab space.
/// Avoids intermediate chroma-clamp kinks and zero-crossing snaps when crossing opposing hues.
fn lerp_chrome_oklab(a: &ResolvedChrome, b: &ResolvedChrome, t: f32) -> ResolvedChrome {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return *a;
    }
    if t >= 1.0 {
        return *b;
    }
    ResolvedChrome {
        chrome_bg: lerp_hex_oklab(a.chrome_bg, b.chrome_bg, t),
        titlebar_bg: lerp_hex_oklab(a.titlebar_bg, b.titlebar_bg, t),
        surface: lerp_hex_oklab(a.surface, b.surface, t),
        elevated: lerp_hex_oklab(a.elevated, b.elevated, t),
        input_bg: lerp_hex_oklab(a.input_bg, b.input_bg, t),
        input_hover: lerp_hex_oklab(a.input_hover, b.input_hover, t),
        list_active: lerp_hex_oklab(a.list_active, b.list_active, t),
        selection: lerp_hex_oklab(a.selection, b.selection, t),
        terminal_bg: lerp_hex_oklab(a.terminal_bg, b.terminal_bg, t),
        terminal_cursor: lerp_hex_oklab(a.terminal_cursor, b.terminal_cursor, t),
        terminal_selection: lerp_hex_oklab(a.terminal_selection, b.terminal_selection, t),
        terminal_is_dark_cartridge: if t < 0.5 {
            a.terminal_is_dark_cartridge
        } else {
            b.terminal_is_dark_cartridge
        },
        border_subtle: lerp_hex_oklab(a.border_subtle, b.border_subtle, t),
        border_strong: lerp_hex_oklab(a.border_strong, b.border_strong, t),
        border_widget: lerp_hex_oklab(a.border_widget, b.border_widget, t),
        apple_hairline_rgb: lerp_hex_oklab(a.apple_hairline_rgb, b.apple_hairline_rgb, t),
        apple_hairline_alpha: lerp_u8(a.apple_hairline_alpha, b.apple_hairline_alpha, t),
        glass_rim_rgb: lerp_hex_oklab(a.glass_rim_rgb, b.glass_rim_rgb, t),
        glass_rim_alpha: lerp_u8(a.glass_rim_alpha, b.glass_rim_alpha, t),
        accent: lerp_hex_oklab(a.accent, b.accent, t),
        accent_hover: lerp_hex_oklab(a.accent_hover, b.accent_hover, t),
        accent_fg: if t < 0.5 { a.accent_fg } else { b.accent_fg },
        accent_link: lerp_hex_oklab(a.accent_link, b.accent_link, t),
        folder: lerp_hex_oklab(a.folder, b.folder, t),
    }
}

const AMBIENT_SPRING_RESPONSE: f32 = 0.62;
const AMBIENT_SPRING_OMEGA: f32 = std::f32::consts::TAU / AMBIENT_SPRING_RESPONSE;
const AMBIENT_TRANSITION_SECS: f32 = 0.56;
const AMBIENT_SETTLE_EPS: f32 = 1e-4;

fn step_critically_damped(x: &mut f32, v: &mut f32, target: f32, omega: f32, dt: f32) {
    let dx = *x - target;
    let e = (-omega * dt).exp();
    let c = *v + omega * dx;
    *x = target + (dx + c * dt) * e;
    *v = (c - omega * (dx + c * dt)) * e;
}

struct AmbientState {
    cur: Oklab,
    vel: Oklab,
    target: Oklab,
    strength: f32,
    v_strength: f32,
    target_strength: f32,
    target_seed: Option<u32>,
    animating: bool,
    last_tick: Instant,
    cached_key: Option<(ThemeId, AdaptiveChromeMode)>,
    cached: Option<ResolvedChrome>,
    from_chrome: Option<ResolvedChrome>,
    to_chrome: Option<ResolvedChrome>,
    blend_key: Option<(ThemeId, AdaptiveChromeMode)>,
    blend_progress: f32,
}

impl AmbientState {
    fn new() -> Self {
        let neutral = Oklab {
            l: 0.5,
            a: 0.0,
            b: 0.0,
        };
        Self {
            cur: neutral,
            vel: Oklab {
                l: 0.0,
                a: 0.0,
                b: 0.0,
            },
            target: neutral,
            strength: 0.0,
            v_strength: 0.0,
            target_strength: 0.0,
            target_seed: None,
            animating: false,
            last_tick: Instant::now(),
            cached_key: None,
            cached: None,
            from_chrome: None,
            to_chrome: None,
            blend_key: None,
            blend_progress: 1.0,
        }
    }

    fn is_settled(&self) -> bool {
        (self.cur.l - self.target.l).abs() < AMBIENT_SETTLE_EPS
            && (self.cur.a - self.target.a).abs() < AMBIENT_SETTLE_EPS
            && (self.cur.b - self.target.b).abs() < AMBIENT_SETTLE_EPS
            && (self.strength - self.target_strength).abs() < AMBIENT_SETTLE_EPS
            && self.vel.l.abs() < AMBIENT_SETTLE_EPS
            && self.vel.a.abs() < AMBIENT_SETTLE_EPS
            && self.vel.b.abs() < AMBIENT_SETTLE_EPS
            && self.v_strength.abs() < AMBIENT_SETTLE_EPS
            && self.blend_progress >= 1.0 - 1e-4
    }

    fn snap_to_target(&mut self) {
        self.cur = self.target;
        self.vel = Oklab {
            l: 0.0,
            a: 0.0,
            b: 0.0,
        };
        self.strength = self.target_strength;
        self.v_strength = 0.0;
        self.blend_progress = 1.0;
        self.from_chrome = None;
        self.to_chrome = None;
        self.blend_key = None;
        self.animating = false;
    }

    fn recompute_cache(&mut self, theme: ThemeId, mode: AdaptiveChromeMode) {
        let resolved = if self.animating
            && self.blend_key == Some((theme, mode))
            && self.blend_progress < 1.0
        {
            if let (Some(from), Some(to)) = (self.from_chrome, self.to_chrome) {
                let eased = ease_out_cubic(self.blend_progress);
                lerp_chrome_oklab(&from, &to, eased)
            } else {
                resolve_ambient_chrome(theme, mode, self.cur, self.strength)
            }
        } else {
            resolve_ambient_chrome(theme, mode, self.cur, self.strength)
        };
        self.cached_key = Some((theme, mode));
        self.cached = Some(resolved);
    }

    fn set_target(
        &mut self,
        seed: Option<u32>,
        instant: bool,
        theme: ThemeId,
        mode: AdaptiveChromeMode,
        is_reduced_motion: bool,
    ) -> bool {
        let snap = instant || is_reduced_motion || mode == AdaptiveChromeMode::Off;
        if seed == self.target_seed {
            if snap && self.animating {
                self.snap_to_target();
                self.recompute_cache(theme, mode);
                return false;
            }
            return self.animating && !snap;
        }

        // Snapshot exact current rendered chrome BEFORE changing target so interruptions
        // glide seamlessly from the exact on-screen pixel color with zero snap or jump.
        let prev_chrome = if self.cached_key == Some((theme, mode)) {
            self.cached
                .unwrap_or_else(|| resolve_ambient_chrome(theme, mode, self.cur, self.strength))
        } else {
            resolve_ambient_chrome(theme, mode, self.cur, self.strength)
        };

        self.target_seed = seed;
        match seed {
            Some(hex) => {
                let seed_lab = rgb_u32_to_oklab(hex);
                self.target = seed_lab;
                self.target_strength = 1.0;
                // Bloom cleanly from base theme without sweeping through a stale hue.
                if self.strength < 0.01 {
                    self.cur = seed_lab;
                    self.vel = Oklab {
                        l: 0.0,
                        a: 0.0,
                        b: 0.0,
                    };
                }
            }
            None => {
                // Hold hue steady while springing strength smoothly back to 0.0.
                self.target = self.cur;
                self.vel = Oklab {
                    l: 0.0,
                    a: 0.0,
                    b: 0.0,
                };
                self.target_strength = 0.0;
            }
        }

        let next_chrome = resolve_ambient_chrome(theme, mode, self.target, self.target_strength);
        if snap || (prev_chrome == next_chrome && self.is_settled()) {
            self.snap_to_target();
            self.cached_key = Some((theme, mode));
            self.cached = Some(next_chrome);
            return false;
        }

        self.from_chrome = Some(prev_chrome);
        self.to_chrome = Some(next_chrome);
        self.blend_key = Some((theme, mode));
        self.blend_progress = 0.0;
        if !self.animating {
            self.last_tick = Instant::now();
        }
        self.animating = true;
        self.cached_key = Some((theme, mode));
        self.cached = Some(prev_chrome);
        true
    }

    fn tick_with_dt(&mut self, dt: f32, theme: ThemeId, mode: AdaptiveChromeMode) -> bool {
        if !self.animating {
            return false;
        }
        if mode == AdaptiveChromeMode::Off {
            self.snap_to_target();
            self.recompute_cache(theme, mode);
            return false;
        }
        let dt = dt.clamp(0.001, 0.05);
        step_critically_damped(
            &mut self.cur.l,
            &mut self.vel.l,
            self.target.l,
            AMBIENT_SPRING_OMEGA,
            dt,
        );
        step_critically_damped(
            &mut self.cur.a,
            &mut self.vel.a,
            self.target.a,
            AMBIENT_SPRING_OMEGA,
            dt,
        );
        step_critically_damped(
            &mut self.cur.b,
            &mut self.vel.b,
            self.target.b,
            AMBIENT_SPRING_OMEGA,
            dt,
        );
        step_critically_damped(
            &mut self.strength,
            &mut self.v_strength,
            self.target_strength,
            AMBIENT_SPRING_OMEGA,
            dt,
        );
        self.blend_progress = (self.blend_progress + dt / AMBIENT_TRANSITION_SECS).min(1.0);
        if self.blend_key != Some((theme, mode)) {
            let start = self
                .cached
                .unwrap_or_else(|| ResolvedChrome::from_palette(theme));
            let end = resolve_ambient_chrome(theme, mode, self.target, self.target_strength);
            self.from_chrome = Some(start);
            self.to_chrome = Some(end);
            self.blend_key = Some((theme, mode));
        }
        if self.is_settled() {
            let final_chrome = self
                .to_chrome
                .filter(|_| self.blend_key == Some((theme, mode)))
                .unwrap_or_else(|| resolve_ambient_chrome(theme, mode, self.target, self.target_strength));
            self.snap_to_target();
            self.cached_key = Some((theme, mode));
            self.cached = Some(final_chrome);
        } else {
            self.recompute_cache(theme, mode);
        }
        self.animating
    }
}

#[inline]
fn ambient_lock() -> &'static RwLock<AmbientState> {
    AMBIENT.get_or_init(|| RwLock::new(AmbientState::new()))
}

thread_local! {
    static CHROME_TLS_CACHE: Cell<(u64, u8, ResolvedChrome, f32)> =
        Cell::new((0, 255, ResolvedChrome::from_palette(ThemeId::DarkModern), 0.0));
}

#[inline]
fn resolved_chrome_with_strength(theme: ThemeId) -> (ResolvedChrome, f32) {
    let epoch = AMBIENT_EPOCH.load(Ordering::Acquire);
    let tid = theme as u8;
    if let Some(hit) = CHROME_TLS_CACHE.with(|c| {
        let (e, t, ch, s) = c.get();
        (e == epoch && t == tid).then_some((ch, s))
    }) {
        return hit;
    }
    let res = resolved_chrome_with_strength_slow(theme);
    CHROME_TLS_CACHE.with(|c| c.set((epoch, tid, res.0, res.1)));
    res
}

fn resolved_chrome_with_strength_slow(theme: ThemeId) -> (ResolvedChrome, f32) {
    let mode = adaptive_chrome_mode();
    let persistent_cartridge = mode == AdaptiveChromeMode::Cartridge && theme.is_light();
    if mode == AdaptiveChromeMode::Off || (!AMBIENT_ACTIVE.load(Ordering::Acquire) && !persistent_cartridge) {
        return (ResolvedChrome::from_palette(theme), 0.0);
    }
    let lock = ambient_lock();
    {
        let guard = lock.read().unwrap_or_else(|e| e.into_inner());
        if !guard.animating && guard.strength <= 1e-4 && !persistent_cartridge {
            return (ResolvedChrome::from_palette(theme), 0.0);
        }
        if guard.cached_key == Some((theme, mode)) {
            if let Some(cached) = guard.cached {
                return (cached, guard.strength);
            }
        }
    }
    let mut guard = lock.write().unwrap_or_else(|e| e.into_inner());
    if !guard.animating && guard.strength <= 1e-4 && !persistent_cartridge {
        return (ResolvedChrome::from_palette(theme), 0.0);
    }
    let resolved = resolve_ambient_chrome(theme, mode, guard.cur, guard.strength);
    guard.cached_key = Some((theme, mode));
    guard.cached = Some(resolved);
    (resolved, guard.strength)
}

#[cfg(test)]
pub(crate) fn test_global_lock() -> std::sync::MutexGuard<'static, ()> {
    tests::TEST_GLOBAL_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
pub(crate) fn bench_theme_tls_vs_uncached(t0_iters: usize, t1_iters: usize) -> (f64, f64) {
    use std::hint::black_box;
    let _guard = tests::TEST_GLOBAL_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let prev_mode = adaptive_chrome_mode();
    let prev_seed = current_ambient_seed();

    set_adaptive_chrome_mode(AdaptiveChromeMode::Vivid);
    set_ambient_target(Some(0xD97757), true);
    let _warm_tls = resolved_chrome_with_strength(ThemeId::AppleGlass);

    let t0_start = Instant::now();
    for _ in 0..t0_iters {
        let mode = adaptive_chrome_mode();
        let g = ambient_lock().read().unwrap_or_else(|e| e.into_inner());
        black_box(resolve_ambient_chrome(ThemeId::AppleGlass, mode, g.cur, g.strength).accent);
    }
    let t0_ns = t0_start.elapsed().as_nanos() as f64 / t0_iters as f64;

    let t1_start = Instant::now();
    for _ in 0..t1_iters {
        black_box(resolved_chrome_with_strength(ThemeId::AppleGlass).0.accent);
    }
    let t1_ns = t1_start.elapsed().as_nanos() as f64 / t1_iters as f64;

    set_adaptive_chrome_mode(prev_mode);
    set_ambient_target(prev_seed, true);
    (t0_ns, t1_ns)
}

#[cfg(test)]
pub(crate) fn bench_relative_luminance_lut_vs_powf(hex: u32) -> (f64, f64) {
    let lut_lum = relative_luminance(hex);
    let (r, g, b) = hex_to_rgb_tuple(hex);
    let pow_ch = |ch: u8| {
        let c = ch as f64 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let naive = 0.2126 * pow_ch(r) + 0.7152 * pow_ch(g) + 0.0722 * pow_ch(b);
    (lut_lum, naive)
}

#[inline]
fn resolved_chrome() -> ResolvedChrome {
    resolved_chrome_with_strength(current_theme()).0
}

pub fn adaptive_chrome_mode() -> AdaptiveChromeMode {
    AdaptiveChromeMode::from_u8(ADAPTIVE_CHROME_MODE.load(Ordering::Acquire))
}

pub fn set_adaptive_chrome_mode(mode: AdaptiveChromeMode) {
    ADAPTIVE_CHROME_MODE.store(mode as u8, Ordering::Release);
    if let Some(lock) = AMBIENT.get() {
        let mut guard = lock.write().unwrap_or_else(|e| e.into_inner());
        guard.cached_key = None;
        guard.cached = None;
        guard.from_chrome = None;
        guard.to_chrome = None;
        guard.blend_key = None;
        if mode == AdaptiveChromeMode::Off && guard.animating {
            guard.snap_to_target();
            AMBIENT_ANIMATING.store(false, Ordering::Release);
            AMBIENT_ACTIVE.store(guard.strength > 1e-4, Ordering::Release);
        }
    }
    bump_ambient_epoch();
}

#[allow(dead_code)]
pub fn set_ambient_target(seed: Option<u32>, instant: bool) -> bool {
    let theme = current_theme();
    let mode = adaptive_chrome_mode();
    let rm = reduced_motion();
    let mut guard = ambient_lock().write().unwrap_or_else(|e| e.into_inner());
    let animating = guard.set_target(seed, instant, theme, mode, rm);
    AMBIENT_ANIMATING.store(animating, Ordering::Release);
    AMBIENT_ACTIVE.store(animating || guard.strength > 1e-4, Ordering::Release);
    bump_ambient_epoch();
    animating
}

#[allow(dead_code)]
pub fn tick_ambient_chrome() -> bool {
    if !AMBIENT_ANIMATING.load(Ordering::Acquire) {
        return false;
    }
    let theme = current_theme();
    let mode = adaptive_chrome_mode();
    let mut guard = ambient_lock().write().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    let dt = now.saturating_duration_since(guard.last_tick).as_secs_f32();
    guard.last_tick = now;
    let animating = guard.tick_with_dt(dt, theme, mode);
    AMBIENT_ANIMATING.store(animating, Ordering::Release);
    AMBIENT_ACTIVE.store(animating || guard.strength > 1e-4, Ordering::Release);
    bump_ambient_epoch();
    animating
}

#[allow(dead_code)]
pub fn ambient_is_animating() -> bool {
    AMBIENT_ANIMATING.load(Ordering::Acquire)
}

#[allow(dead_code)]
pub fn current_ambient_seed() -> Option<u32> {
    if adaptive_chrome_mode() == AdaptiveChromeMode::Off
        || !AMBIENT_ACTIVE.load(Ordering::Acquire)
    {
        return None;
    }
    let guard = ambient_lock().read().unwrap_or_else(|e| e.into_inner());
    if guard.strength <= 0.01 {
        return None;
    }
    if !guard.animating {
        if let Some(seed) = guard.target_seed {
            return Some(seed);
        }
    }
    Some(oklab_to_rgb_u32(guard.cur))
}

#[allow(dead_code)]
pub fn ambient_accent_glow(alpha: u8) -> Rgba {
    if alpha == 0 {
        return rgba(0);
    }
    let (chrome, strength) = resolved_chrome_with_strength(current_theme());
    if strength <= 1e-4 {
        return rgba(0);
    }
    let eff_alpha = ((alpha as f32) * strength.clamp(0.0, 1.0))
        .round()
        .clamp(0.0, 255.0) as u8;
    if eff_alpha == 0 {
        rgba(0)
    } else {
        with_alpha(chrome.accent, eff_alpha)
    }
}

// Core surface helpers
pub fn bg_canvas() -> Rgba {
    rgb(pal().editor_bg)
}
/// Terminal bay background: matches `bg_canvas()` in Off/Subtle/Vivid/Keycaps, or becomes the
/// recessed matte anodized OLED cartridge in `Cartridge` Chameleon mode.
pub fn bg_terminal() -> Rgba {
    rgb(resolved_chrome().terminal_bg)
}
pub fn bg_rail() -> Rgba {
    rgb(resolved_chrome().chrome_bg)
}
/// Translucent sidebar backing on macOS when vibrancy is enabled; opaque when Reduce Transparency is on.
pub fn bg_rail_vibrant() -> Rgba {
    #[cfg(target_os = "macos")]
    {
        if !reduced_transparency() {
            return with_alpha(resolved_chrome().chrome_bg, 0xD8);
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
/// Translucent unified titlebar fill on macOS when vibrancy is active; opaque titlebar chrome otherwise.
pub fn bg_titlebar_vibrant() -> Rgba {
    let titlebar_bg = resolved_chrome().titlebar_bg;
    #[cfg(target_os = "macos")]
    {
        if !reduced_transparency() {
            return with_alpha(titlebar_bg, 0xD8);
        }
    }
    rgb(titlebar_bg)
}
pub fn bg_surface() -> Rgba {
    rgb(resolved_chrome().surface)
}
pub fn bg_elevated() -> Rgba {
    rgb(resolved_chrome().elevated)
}
pub fn bg_input() -> Rgba {
    rgb(resolved_chrome().input_bg)
}
pub fn bg_input_hover() -> Rgba {
    rgb(resolved_chrome().input_hover)
}
pub fn bg_list_active() -> Rgba {
    rgb(resolved_chrome().list_active)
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
        with_alpha(resolved_chrome().surface, 0xEE)
    }
}

/// Specular 1px glass catch-light rim for floating surfaces and brand badges.
pub fn glass_rim() -> Rgba {
    if increased_contrast() {
        return border_widget();
    }
    let c = resolved_chrome();
    with_alpha(c.glass_rim_rgb, c.glass_rim_alpha)
}

/// Distinct, Apple HIG semantic (badge background, icon foreground) tints for Quick Launch agents.
pub fn agent_semantic_colors(agent_id: &str) -> (Rgba, Rgba) {
    let is_light = current_theme().is_light();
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
    let theme = current_theme();
    let c = resolved_chrome_with_strength(theme).0;
    if increased_contrast() {
        return rgb(c.border_strong);
    }
    match theme {
        ThemeId::AppleGlass | ThemeId::AppleLight => {
            with_alpha(c.apple_hairline_rgb, c.apple_hairline_alpha)
        }
        _ => rgb(c.border_subtle),
    }
}
pub fn border_strong() -> Rgba {
    let c = resolved_chrome();
    if increased_contrast() {
        rgb(c.border_widget)
    } else {
        rgb(c.border_strong)
    }
}
pub fn border_widget() -> Rgba {
    rgb(resolved_chrome().border_widget)
}
pub fn tree_indent_guide() -> Rgba {
    with_alpha(resolved_chrome().border_strong, 0x99)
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
    rgb(resolved_chrome().accent)
}
pub fn btn_primary_hover() -> Rgba {
    rgb(resolved_chrome().accent_hover)
}
pub fn btn_primary_fg() -> Rgba {
    rgb(resolved_chrome().accent_fg)
}
pub fn accent() -> Rgba {
    rgb(resolved_chrome().accent)
}
#[allow(dead_code)]
pub fn accent_hover() -> Rgba {
    rgb(resolved_chrome().accent_hover)
}
pub fn accent_fg() -> Rgba {
    rgb(resolved_chrome().accent_fg)
}
pub fn accent_link() -> Rgba {
    rgb(resolved_chrome().accent_link)
}

// Operational states
pub fn ready() -> Rgba {
    rgb(pal().ready)
}
pub fn ready_tint() -> Rgba {
    with_alpha(pal().ready, 0x24)
}
pub fn accent_tint() -> Rgba {
    with_alpha(resolved_chrome().accent, 0x24)
}
pub fn waiting() -> Rgba {
    rgb(pal().waiting)
}
pub fn waiting_tint() -> Rgba {
    with_alpha(pal().waiting, 0x26)
}
pub fn focus() -> Rgba {
    // High-luminance accent ring so focused controls exceed WCAG non-text contrast on bg_input.
    rgb(resolved_chrome().accent_link)
}
pub fn selection_tint() -> Rgba {
    rgb(resolved_chrome().selection)
}
pub fn terminal_selection_tint() -> Rgba {
    rgb(resolved_chrome().terminal_selection)
}
pub fn selection_match_tint() -> Rgba {
    with_alpha(resolved_chrome().selection, 0x66)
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
    rgb(resolved_chrome().folder)
}
pub fn terminal_cursor() -> Rgba {
    rgb(resolved_chrome().terminal_cursor)
}

pub fn hsla_from_rgb(r: u8, g: u8, b: u8) -> Hsla {
    let hex = ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
    rgb(hex).into()
}

pub fn terminal_default_bg() -> (u8, u8, u8) {
    hex_to_rgb_tuple(resolved_chrome().terminal_bg)
}

pub fn terminal_default_fg() -> (u8, u8, u8) {
    let c = resolved_chrome();
    if c.terminal_is_dark_cartridge {
        hex_to_rgb_tuple(PALETTE_ANODIZED_OBSIDIAN.ink_primary)
    } else {
        hex_to_rgb_tuple(pal().ink_primary)
    }
}

pub fn terminal_cursor_rgb() -> (u8, u8, u8) {
    hex_to_rgb_tuple(resolved_chrome().terminal_cursor)
}

pub fn ansi_color(idx: usize) -> (u8, u8, u8) {
    let c = resolved_chrome();
    if c.terminal_is_dark_cartridge {
        PALETTE_ANODIZED_OBSIDIAN.ansi_16[idx.min(15)]
    } else {
        pal().ansi_16[idx.min(15)]
    }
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

    pub(super) static TEST_GLOBAL_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn themes_have_distinct_palettes_and_scale_clamps() {
        let _guard = TEST_GLOBAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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
        let _guard = TEST_GLOBAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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

    #[test]
    fn oklab_roundtrip_accuracy() {
        let samples = [
            0x000000, 0xFFFFFF, 0x808080, 0x1E1E1E, 0xF5F5F7,
            0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0x00FFFF, 0xFF00FF,
            0xE5484D, 0xF5A623, 0x30D158, 0x0A84FF, 0x5E5CE6, 0xD97757,
            0xBF5AF2, 0xFF375F, 0x6E829C,
        ];
        for hex in samples {
            let rt = oklab_to_rgb_u32(rgb_u32_to_oklab(hex));
            let (r0, g0, b0) = hex_to_rgb_tuple(hex);
            let (r1, g1, b1) = hex_to_rgb_tuple(rt);
            assert!(
                r0.abs_diff(r1) <= 1 && g0.abs_diff(g1) <= 1 && b0.abs_diff(b1) <= 1,
                "Oklab roundtrip drift > 1 for #{hex:06X}: got #{rt:06X}"
            );
        }
    }

    #[test]
    fn accent_parsing_and_agent_ambient_seeds() {
        assert_eq!(AdaptiveChromeMode::from_key("off"), AdaptiveChromeMode::Off);
        assert_eq!(AdaptiveChromeMode::from_key("NONE"), AdaptiveChromeMode::Off);
        assert_eq!(AdaptiveChromeMode::from_key("disabled"), AdaptiveChromeMode::Off);
        assert_eq!(AdaptiveChromeMode::from_key("vivid"), AdaptiveChromeMode::Vivid);
        assert_eq!(AdaptiveChromeMode::from_key("RICH"), AdaptiveChromeMode::Vivid);
        assert_eq!(AdaptiveChromeMode::from_key("strong"), AdaptiveChromeMode::Vivid);
        assert_eq!(AdaptiveChromeMode::from_key("keycaps"), AdaptiveChromeMode::Keycaps);
        assert_eq!(AdaptiveChromeMode::from_key("cartridge"), AdaptiveChromeMode::Cartridge);
        assert_eq!(AdaptiveChromeMode::from_key("deck"), AdaptiveChromeMode::Cartridge);
        assert_eq!(AdaptiveChromeMode::from_key("subtle"), AdaptiveChromeMode::Subtle);
        assert_eq!(AdaptiveChromeMode::from_key("unknown"), AdaptiveChromeMode::Subtle);
        assert_eq!(AdaptiveChromeMode::Off.key(), "off");
        assert_eq!(AdaptiveChromeMode::Subtle.key(), "subtle");
        assert_eq!(AdaptiveChromeMode::Vivid.key(), "vivid");
        assert_eq!(AdaptiveChromeMode::Keycaps.key(), "keycaps");
        assert_eq!(AdaptiveChromeMode::Cartridge.key(), "cartridge");
        assert_eq!(AdaptiveChromeMode::Off.label(), "Off");
        assert_eq!(AdaptiveChromeMode::Subtle.label(), "Subtle");
        assert_eq!(AdaptiveChromeMode::Vivid.label(), "Vivid");
        assert_eq!(AdaptiveChromeMode::Keycaps.label(), "Keycaps");
        assert_eq!(AdaptiveChromeMode::Cartridge.label(), "Cartridge");

        assert_eq!(SERVER_ACCENT_PRESETS.len(), 7);
        for preset in SERVER_ACCENT_PRESETS {
            assert_eq!(parse_accent_color(preset.key), Some(preset.hex));
            assert_eq!(
                parse_accent_color(&preset.key.to_ascii_uppercase()),
                Some(preset.hex)
            );
            assert_eq!(
                normalize_accent_pref(&preset.key.to_ascii_uppercase()).as_deref(),
                Some(preset.key)
            );
        }
        assert_eq!(parse_accent_color("#d97757"), Some(0xD97757));
        assert_eq!(parse_accent_color("0x0A84ff"), Some(0x0A84FF));
        assert_eq!(parse_accent_color("30d158"), Some(0x30D158));
        assert_eq!(parse_accent_color("#fff"), None);
        assert_eq!(parse_accent_color("+12345"), None);
        assert_eq!(parse_accent_color("not-a-color"), None);
        assert_eq!(normalize_accent_pref("  #a1b2c3 "), Some("#A1B2C3".into()));
        assert_eq!(normalize_accent_pref("0x00ffaa"), Some("#00FFAA".into()));
        assert_eq!(normalize_accent_pref("bad"), None);

        assert_eq!(agent_ambient_seed("claude"), Some(0xD97757));
        assert_eq!(agent_ambient_seed("Claude-Code"), Some(0xD97757));
        assert_eq!(agent_ambient_seed("codex"), Some(0x30D158));
        assert_eq!(agent_ambient_seed("openai"), Some(0x30D158));
        assert_eq!(agent_ambient_seed("gpt-5"), Some(0x30D158));
        assert_eq!(agent_ambient_seed("agy"), Some(0x5E5CE6));
        assert_eq!(agent_ambient_seed("antigravity"), Some(0x5E5CE6));
        assert_eq!(agent_ambient_seed("gemini"), Some(0x0A84FF));
        assert_eq!(agent_ambient_seed("pi"), Some(0xFF375F));
        assert_eq!(agent_ambient_seed("pi-agent"), Some(0xFF375F));
        assert_eq!(agent_ambient_seed("mini-pi"), Some(0xFF375F));
        assert_eq!(agent_ambient_seed("pip"), None);
        assert_eq!(agent_ambient_seed("jcode"), Some(0xBF5AF2));
        assert_eq!(agent_ambient_seed("opencode"), Some(0x6E829C));
        assert_eq!(agent_ambient_seed("shell"), None);
        assert_eq!(agent_ambient_seed("bash"), None);
        assert_eq!(agent_ambient_seed("zsh"), None);
        assert_eq!(agent_ambient_seed("sh"), None);
        assert_eq!(agent_ambient_seed(""), None);
        assert_eq!(agent_ambient_seed("custom-tool"), None);
    }

    #[test]
    fn chameleon_spring_converges_without_overshoot_and_interrupts_cleanly() {
        let theme = ThemeId::AppleGlass;
        let mode = AdaptiveChromeMode::Vivid;
        let seed_a = 0xD97757; // Terracotta
        let seed_b = 0x0A84FF; // Azure
        let seed_c = 0x30D158; // Emerald
        let lab_a = rgb_u32_to_oklab(seed_a);
        let lab_c = rgb_u32_to_oklab(seed_c);

        // 1. None -> Some(a): snaps color immediately to a and blooms strength 0 -> 1 monotonically.
        let mut st = AmbientState::new();
        assert!(st.set_target(Some(seed_a), false, theme, mode, false));
        assert!((st.cur.l - lab_a.l).abs() < 1e-6);
        assert!((st.cur.a - lab_a.a).abs() < 1e-6);
        assert!((st.cur.b - lab_a.b).abs() < 1e-6);
        assert_eq!(st.strength, 0.0);

        let mut prev_strength = 0.0_f32;
        let mut ticks = 0;
        while st.tick_with_dt(1.0 / 60.0, theme, mode) {
            ticks += 1;
            assert!(
                st.strength >= prev_strength - 1e-6,
                "strength decreased during bloom: {} < {prev_strength}",
                st.strength
            );
            assert!(
                st.strength <= 1.0 + 1e-5,
                "strength overshot 1.0: {}",
                st.strength
            );
            prev_strength = st.strength;
            assert!(ticks < 240, "spring failed to converge within 4s");
        }
        assert!(!st.animating);
        assert_eq!(st.strength, 1.0);
        assert!(ticks > 15 && ticks < 120);

        // 2. Some(a) -> Some(b) interrupted mid-flight by Some(c): continuous velocity, no jump.
        assert!(st.set_target(Some(seed_b), false, theme, mode, false));
        for _ in 0..8 {
            assert!(st.tick_with_dt(1.0 / 60.0, theme, mode));
        }
        let mid_before = st.cur;
        let vel_before = st.vel;
        assert!(vel_before.a.abs() > 1e-3 || vel_before.b.abs() > 1e-3);

        assert!(st.set_target(Some(seed_c), false, theme, mode, false));
        // Retargeting must not jump position or discard velocity.
        assert_eq!(st.cur, mid_before);
        assert_eq!(st.vel, vel_before);
        assert!(st.tick_with_dt(1.0 / 60.0, theme, mode));
        assert!((st.cur.a - mid_before.a).abs() < 0.08);
        assert!((st.cur.b - mid_before.b).abs() < 0.08);

        let mut retarget_ticks = 0;
        while st.tick_with_dt(1.0 / 60.0, theme, mode) {
            retarget_ticks += 1;
            assert!(retarget_ticks < 240, "retargeted spring failed to converge");
        }
        assert!(!st.animating);
        assert!((st.cur.l - lab_c.l).abs() < 1e-5);
        assert!((st.cur.a - lab_c.a).abs() < 1e-5);
        assert!((st.cur.b - lab_c.b).abs() < 1e-5);

        // 3. Some(c) -> None: holds hue steady while fading strength monotonically 1 -> 0.
        assert!(st.set_target(None, false, theme, mode, false));
        let mut prev_fade = 1.0_f32;
        let mut fade_ticks = 0;
        while st.tick_with_dt(1.0 / 60.0, theme, mode) {
            fade_ticks += 1;
            assert!(st.strength <= prev_fade + 1e-6);
            assert!(st.strength >= -1e-5);
            assert!((st.cur.a - lab_c.a).abs() < 1e-5);
            assert!((st.cur.b - lab_c.b).abs() < 1e-5);
            prev_fade = st.strength;
            assert!(fade_ticks < 240, "fade-out spring failed to converge");
        }
        assert!(!st.animating);
        assert_eq!(st.strength, 0.0);

        // 4. reduced_motion, instant, and Off mode snap immediately without animating.
        let mut rm = AmbientState::new();
        assert!(!rm.set_target(Some(seed_a), false, theme, mode, true));
        assert!(!rm.animating);
        assert_eq!(rm.strength, 1.0);
        assert!((rm.cur.a - lab_a.a).abs() < 1e-5);

        let mut inst = AmbientState::new();
        assert!(!inst.set_target(Some(seed_b), true, theme, mode, false));
        assert!(!inst.animating);
        assert_eq!(inst.strength, 1.0);

        let mut off = AmbientState::new();
        assert!(!off.set_target(Some(seed_c), false, theme, AdaptiveChromeMode::Off, false));
        assert!(!off.animating);
    }

    #[test]
    fn chameleon_wcag_aa_matrix_all_themes_and_seeds() {
        let mut seeds: Vec<(&str, u32)> = SERVER_ACCENT_PRESETS
            .iter()
            .map(|p| (p.key, p.hex))
            .collect();
        for agent in ["claude", "codex", "agy", "gemini", "pi", "jcode", "opencode"] {
            let hex = agent_ambient_seed(agent).expect("known agent must have ambient seed");
            seeds.push((agent, hex));
        }

        for meta in ALL_THEMES {
            let p = palette_for(meta.id);
            let base_resolved = ResolvedChrome::from_palette(meta.id);

            for &(seed_name, seed_hex) in &seeds {
                let seed_lab = rgb_u32_to_oklab(seed_hex);

                // Off mode and zero strength return exact byte-identical base palette.
                assert_eq!(
                    resolve_ambient_chrome(meta.id, AdaptiveChromeMode::Off, seed_lab, 1.0),
                    base_resolved,
                    "{}/{seed_name}: Off mode drifted from base palette",
                    meta.key
                );
                assert_eq!(
                    resolve_ambient_chrome(meta.id, AdaptiveChromeMode::Vivid, seed_lab, 0.0),
                    base_resolved,
                    "{}/{seed_name}: strength=0 drifted from base palette",
                    meta.key
                );

                for mode in [
                    AdaptiveChromeMode::Subtle,
                    AdaptiveChromeMode::Vivid,
                    AdaptiveChromeMode::Keycaps,
                    AdaptiveChromeMode::Cartridge,
                ] {
                    let c = resolve_ambient_chrome(meta.id, mode, seed_lab, 1.0);

                    // Protected editor_bg / bg_canvas invariant (never modified by Chameleon Chrome).
                    assert_eq!(palette_for(meta.id).editor_bg, p.editor_bg);

                    // Decoupled pure-material invariant: Keycaps & Cartridge never tint chassis/rail/surface/input.
                    if matches!(mode, AdaptiveChromeMode::Keycaps | AdaptiveChromeMode::Cartridge) {
                        assert_eq!(c.chrome_bg, p.chrome_bg, "{}/{mode:?}: chrome_bg must stay pure", meta.key);
                        assert_eq!(c.titlebar_bg, p.editor_bg, "{}/{mode:?}: titlebar_bg must stay pure", meta.key);
                        assert_eq!(c.surface, p.surface, "{}/{mode:?}: surface must stay pure", meta.key);
                        assert_eq!(c.elevated, p.elevated, "{}/{mode:?}: elevated must stay pure", meta.key);
                        assert_eq!(c.input_bg, p.input_bg, "{}/{mode:?}: input_bg must stay pure", meta.key);
                    }

                    // Recessed dark OLED cartridge on Light themes keeps > 10:1 terminal text contrast.
                    if mode == AdaptiveChromeMode::Cartridge && meta.id.is_light() {
                        assert!(c.terminal_is_dark_cartridge);
                        let cr_term = contrast_ratio(PALETTE_ANODIZED_OBSIDIAN.ink_primary, c.terminal_bg);
                        assert!(
                            cr_term >= 10.0,
                            "{}/{seed_name}: dark OLED cartridge fg contrast = {cr_term:.2}:1 (< 10.0)",
                            meta.key
                        );
                    }

                    // Muted ink on all chrome & card surfaces >= 4.5:1.
                    for (surf_name, bg) in [
                        ("chrome_bg", c.chrome_bg),
                        ("titlebar_bg", c.titlebar_bg),
                        ("surface", c.surface),
                        ("elevated", c.elevated),
                        ("editor_bg", p.editor_bg),
                    ] {
                        let cr = contrast_ratio(p.ink_muted, bg);
                        assert!(
                            cr >= 4.5,
                            "{}/{seed_name}/{mode:?}: ink_muted (#{:06X}) on {surf_name} (#{bg:06X}) = {cr:.2}:1 (< 4.5)",
                            meta.key, p.ink_muted
                        );
                    }

                    // Placeholder on tinted input_bg >= 4.5:1.
                    let cr_placeholder = contrast_ratio(p.ink_placeholder, c.input_bg);
                    assert!(
                        cr_placeholder >= 4.5,
                        "{}/{seed_name}/{mode:?}: ink_placeholder on input_bg (#{:06X}) = {cr_placeholder:.2}:1 (< 4.5)",
                        meta.key, c.input_bg
                    );

                    // Danger ink on tinted surface & elevated >= 4.5:1.
                    for (surf_name, bg) in [("surface", c.surface), ("elevated", c.elevated)] {
                        let cr = contrast_ratio(p.danger, bg);
                        assert!(
                            cr >= 4.5,
                            "{}/{seed_name}/{mode:?}: danger on {surf_name} (#{bg:06X}) = {cr:.2}:1 (< 4.5)",
                            meta.key
                        );
                    }

                    // Accent link on tinted list_active & surface >= 4.5:1.
                    for (surf_name, bg) in [("list_active", c.list_active), ("surface", c.surface)] {
                        let cr = contrast_ratio(c.accent_link, bg);
                        assert!(
                            cr >= 4.5,
                            "{}/{seed_name}/{mode:?}: accent_link (#{:06X}) on {surf_name} (#{bg:06X}) = {cr:.2}:1 (< 4.5)",
                            meta.key, c.accent_link
                        );
                    }

                    // Focus ring (accent_link) on tinted input_bg >= 3.0:1 (WCAG 1.4.11).
                    let cr_focus = contrast_ratio(c.accent_link, c.input_bg);
                    assert!(
                        cr_focus >= 3.0,
                        "{}/{seed_name}/{mode:?}: focus (#{:06X}) on input_bg (#{:06X}) = {cr_focus:.2}:1 (< 3.0)",
                        meta.key, c.accent_link, c.input_bg
                    );

                    // Primary button fg on accent & accent_hover >= 4.5:1.
                    let cr_btn = contrast_ratio(c.accent_fg, c.accent);
                    assert!(
                        cr_btn >= 4.5,
                        "{}/{seed_name}/{mode:?}: accent_fg (#{:06X}) on accent (#{:06X}) = {cr_btn:.2}:1 (< 4.5)",
                        meta.key, c.accent_fg, c.accent
                    );
                    let cr_btn_hover = contrast_ratio(c.accent_fg, c.accent_hover);
                    assert!(
                        cr_btn_hover >= 4.5,
                        "{}/{seed_name}/{mode:?}: accent_fg (#{:06X}) on accent_hover (#{:06X}) = {cr_btn_hover:.2}:1 (< 4.5)",
                        meta.key, c.accent_fg, c.accent_hover
                    );
                }
            }
        }
    }

    #[test]
    fn chameleon_global_getters_respect_mode_and_protect_canvas() {
        let _guard = TEST_GLOBAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_theme(ThemeId::AppleGlass);
        set_adaptive_chrome_mode(AdaptiveChromeMode::Vivid);
        assert!(!set_ambient_target(Some(0xD97757), true));
        assert!(!ambient_is_animating());
        assert_eq!(current_ambient_seed(), Some(0xD97757));
        assert!(ambient_accent_glow(0x40).a > 0.0);

        let dark_pal = palette_for(ThemeId::AppleGlass);
        assert_eq!(bg_canvas(), rgb(dark_pal.editor_bg));
        assert_ne!(bg_rail(), rgb(dark_pal.chrome_bg));
        assert_ne!(accent(), rgb(dark_pal.accent));

        // Switching themes invalidates cached chrome immediately.
        set_theme(ThemeId::AppleLight);
        let light_pal = palette_for(ThemeId::AppleLight);
        assert_eq!(bg_canvas(), rgb(light_pal.editor_bg));
        assert_ne!(bg_rail(), rgb(light_pal.chrome_bg));

        // Off mode returns exact byte-identical base palette colors.
        set_adaptive_chrome_mode(AdaptiveChromeMode::Off);
        assert_eq!(current_ambient_seed(), None);
        assert_eq!(ambient_accent_glow(0x40), rgba(0));
        assert_eq!(bg_rail(), rgb(light_pal.chrome_bg));
        assert_eq!(bg_surface(), rgb(light_pal.surface));
        assert_eq!(bg_elevated(), rgb(light_pal.elevated));
        assert_eq!(bg_input(), rgb(light_pal.input_bg));
        assert_eq!(bg_list_active(), rgb(light_pal.list_active));
        assert_eq!(accent(), rgb(light_pal.accent));
        assert_eq!(accent_link(), rgb(light_pal.accent_link));

        // Cleanly restore default global state for sibling tests.
        set_ambient_target(None, true);
        set_adaptive_chrome_mode(AdaptiveChromeMode::Subtle);
        set_theme(ThemeId::AppleGlass);
    }

    #[test]
    fn chameleon_crossfade_is_smooth_zero_kink_and_interruptible() {
        let theme = ThemeId::DarkModern;
        let mode = AdaptiveChromeMode::Subtle;
        let agy = 0x5E5CE6;
        let claude = 0xD97757;
        let codex = 0x30D158;

        let mut st = AmbientState::new();
        assert!(!st.set_target(Some(agy), true, theme, mode, false));
        let start_chrome = st.cached.expect("settled agy chrome");

        // Trigger opposing-hue transition Agy -> Claude: frame 0 must stay at exact start color (zero snap).
        assert!(st.set_target(Some(claude), false, theme, mode, false));
        assert_eq!(st.cached, Some(start_chrome));

        // Step frame-by-frame at 60Hz: verify small smooth Oklab deltas (no sudden 2-frame kink)
        // and verify actual intermediate colors differ from both endpoints.
        let end_chrome = resolve_ambient_chrome(theme, mode, rgb_u32_to_oklab(claude), 1.0);
        let mut prev_list = rgb_u32_to_oklab(start_chrome.list_active);
        let total_dist = (rgb_u32_to_oklab(end_chrome.list_active).a - prev_list.a)
            .hypot(rgb_u32_to_oklab(end_chrome.list_active).b - prev_list.b);
        let mut distinct_mid_colors = 0usize;
        for _ in 0..16 {
            assert!(st.tick_with_dt(1.0 / 60.0, theme, mode));
            let cur_c = st.cached.unwrap();
            let cur_lab = rgb_u32_to_oklab(cur_c.list_active);
            let step_dist = (cur_lab.a - prev_list.a).hypot(cur_lab.b - prev_list.b);
            assert!(
                step_dist < total_dist * 0.14,
                "single-frame hue jump too abrupt: {step_dist:.4} vs total {total_dist:.4}"
            );
            if cur_c.list_active != start_chrome.list_active
                && cur_c.list_active != end_chrome.list_active
            {
                distinct_mid_colors += 1;
            }
            prev_list = cur_lab;
        }
        assert!(distinct_mid_colors >= 12, "transition must smoothly traverse intermediate hues");

        // Interrupt mid-flight toward Codex: frame 0 must keep exact mid-flight pixel color (zero jump).
        let mid_chrome = st.cached.unwrap();
        assert!(st.set_target(Some(codex), false, theme, mode, false));
        assert_eq!(st.cached, Some(mid_chrome));
        while st.tick_with_dt(1.0 / 60.0, theme, mode) {}
        assert_eq!(
            st.cached,
            Some(resolve_ambient_chrome(theme, mode, rgb_u32_to_oklab(codex), 1.0))
        );
    }
}
