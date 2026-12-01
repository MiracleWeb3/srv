use gpui::{
    div, prelude::*, px, rgb, rgba, Animation, AnimationExt, AnyElement, Font, FontFallbacks,
    FontStyle, FontWeight, Hsla, Pixels, Rgba, SharedString,
};
use std::sync::atomic::{AtomicU32, AtomicU8, Ordering};
use std::time::Duration;

/// Built-in color themes: VS Code classic + iconic video game & warm matte palettes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ThemeId {
    DarkModern = 0,
    DeusEx = 1,
    FalloutNewVegas = 2,
    KatanaZero = 3,
    BlackMesa = 4,
    WarmObsidian = 5,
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
];

impl ThemeId {
    pub fn from_key(key: &str) -> Self {
        match key.trim().to_ascii_lowercase().as_str() {
            "deus-ex" | "deusex" => Self::DeusEx,
            "fallout-nv" | "fallout" | "new-vegas" => Self::FalloutNewVegas,
            "katana-zero" | "katana" => Self::KatanaZero,
            "black-mesa" | "half-life" | "halflife" => Self::BlackMesa,
            "warm-obsidian" | "obsidian" => Self::WarmObsidian,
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
    pub badge_bg: u32,

    pub border_subtle: u32,
    pub border_strong: u32,
    pub border_widget: u32,

    pub accent: u32,
    pub accent_hover: u32,
    pub accent_fg: u32,
    pub accent_link: u32,

    pub ink_primary: u32,
    pub ink_bright: u32,
    pub ink_activity: u32,
    pub ink_secondary: u32,
    pub ink_muted: u32,
    pub ink_placeholder: u32,

    pub ready: u32,
    pub waiting: u32,
    pub danger: u32,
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
    badge_bg: 0x4E4E4E,
    border_subtle: 0x2B2B2B,
    border_strong: 0x3C3C3C,
    border_widget: 0x454545,
    accent: 0x0078D4,
    accent_hover: 0x1686DD,
    accent_fg: 0xFFFFFF,
    accent_link: 0x3794FF,
    ink_primary: 0xCCCCCC,
    ink_bright: 0xFFFFFF,
    ink_activity: 0xE0E0E0,
    ink_secondary: 0x9D9D9D,
    ink_muted: 0x868686,
    ink_placeholder: 0x8E8E8E,
    ready: 0x23D18B,
    waiting: 0xCCA700,
    danger: 0xF14C4C,
    folder: 0xDCAD5A,
    cursor: 0xAEAFAD,
    selection: 0x264F78,
    active_line: 0x282828,
    diff_added: 0x23D18B,
    diff_modified: 0x3794FF,
    diff_deleted: 0xF14C4C,
    syn_keyword: 0xC586C0,
    syn_type: 0x4EC9B0,
    syn_string: 0xCE9178,
    syn_comment: 0x6A9955,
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
    badge_bg: 0x3B301E,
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
    ink_secondary: 0xA89B84,
    ink_muted: 0x796E5B,
    ink_placeholder: 0x6D6250,
    ready: 0x4EC98A,
    waiting: 0xF2B544,
    danger: 0xE5594B,
    folder: 0xE4A535,
    cursor: 0xF6C96E,
    selection: 0x4A3818,
    active_line: 0x181510,
    diff_added: 0x4EC98A,
    diff_modified: 0xE4A535,
    diff_deleted: 0xE5594B,
    syn_keyword: 0xE4A535,
    syn_type: 0x6DC5B8,
    syn_string: 0xC99E67,
    syn_comment: 0x6F6554,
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
    badge_bg: 0x443117,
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
    ink_secondary: 0xB69868,
    ink_muted: 0x846C46,
    ink_placeholder: 0x765F3D,
    ready: 0x7BD66D,
    waiting: 0xFFB642,
    danger: 0xEE5B47,
    folder: 0xFFB642,
    cursor: 0xFFB642,
    selection: 0x543812,
    active_line: 0x1D160C,
    diff_added: 0x7BD66D,
    diff_modified: 0xFFB642,
    diff_deleted: 0xEE5B47,
    syn_keyword: 0xFFB642,
    syn_type: 0x9FD47A,
    syn_string: 0xE89D5A,
    syn_comment: 0x7A6544,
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
    badge_bg: 0x352954,
    border_subtle: 0x231D38,
    border_strong: 0x382E58,
    border_widget: 0x4C3F76,
    accent: 0x2CE6FF,
    accent_hover: 0x5CEEFF,
    accent_fg: 0x080710,
    accent_link: 0xFF4FA7,
    ink_primary: 0xE2DFF0,
    ink_bright: 0xFFFFFF,
    ink_activity: 0x2CE6FF,
    ink_secondary: 0xA099BD,
    ink_muted: 0x70698C,
    ink_placeholder: 0x665F82,
    ready: 0x35E8A8,
    waiting: 0xFFD15C,
    danger: 0xFF427B,
    folder: 0xFF5CA8,
    cursor: 0x2CE6FF,
    selection: 0x273B5E,
    active_line: 0x171326,
    diff_added: 0x35E8A8,
    diff_modified: 0x2CE6FF,
    diff_deleted: 0xFF427B,
    syn_keyword: 0xFF4FA7,
    syn_type: 0x2CE6FF,
    syn_string: 0xFFD15C,
    syn_comment: 0x6B628A,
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
    badge_bg: 0x3D414A,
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
    ink_secondary: 0x969DA8,
    ink_muted: 0x6D737F,
    ink_placeholder: 0x666C77,
    ready: 0x42C97D,
    waiting: 0xF2B438,
    danger: 0xEC534A,
    folder: 0xF28C28,
    cursor: 0xF28C28,
    selection: 0x4A331C,
    active_line: 0x1D1F24,
    diff_added: 0x42C97D,
    diff_modified: 0xF28C28,
    diff_deleted: 0xEC534A,
    syn_keyword: 0xF28C28,
    syn_type: 0x6EC4B5,
    syn_string: 0xD6A96E,
    syn_comment: 0x68707C,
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
    badge_bg: 0x3A352F,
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
    ink_secondary: 0x9A9185,
    ink_muted: 0x70695F,
    ink_placeholder: 0x696259,
    ready: 0x7DAE7A,
    waiting: 0xD4A968,
    danger: 0xD17066,
    folder: 0xC49E72,
    cursor: 0xC49E72,
    selection: 0x3D3327,
    active_line: 0x1B1917,
    diff_added: 0x7DAE7A,
    diff_modified: 0xC49E72,
    diff_deleted: 0xD17066,
    syn_keyword: 0xC9986E,
    syn_type: 0x8CB09E,
    syn_string: 0xB8A674,
    syn_comment: 0x6D665C,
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

static ACTIVE_THEME: AtomicU8 = AtomicU8::new(ThemeId::DarkModern as u8);
static ACTIVE_UI_SCALE: AtomicU32 = AtomicU32::new(0x3F6B851F); // 0.92f32.to_bits()

pub fn palette_for(id: ThemeId) -> &'static ThemePalette {
    match id {
        ThemeId::DarkModern => &PALETTE_DARK_MODERN,
        ThemeId::DeusEx => &PALETTE_DEUS_EX,
        ThemeId::FalloutNewVegas => &PALETTE_FALLOUT_NV,
        ThemeId::KatanaZero => &PALETTE_KATANA_ZERO,
        ThemeId::BlackMesa => &PALETTE_BLACK_MESA,
        ThemeId::WarmObsidian => &PALETTE_WARM_OBSIDIAN,
    }
}

pub fn current_theme() -> ThemeId {
    ThemeId::from_u8(ACTIVE_THEME.load(Ordering::Relaxed))
}

pub fn set_theme(id: ThemeId) {
    ACTIVE_THEME.store(id as u8, Ordering::Relaxed);
}

pub fn set_theme_by_key(key: &str) {
    set_theme(ThemeId::from_key(key));
}

pub fn ui_scale() -> f32 {
    let v = f32::from_bits(ACTIVE_UI_SCALE.load(Ordering::Relaxed));
    if v.is_finite() {
        v.clamp(0.75, 1.35)
    } else {
        0.92
    }
}

pub fn set_ui_scale(scale: f32) {
    let clamped = if scale.is_finite() {
        scale.clamp(0.75, 1.35)
    } else {
        0.92
    };
    ACTIVE_UI_SCALE.store(clamped.to_bits(), Ordering::Relaxed);
}

pub fn apply_settings(settings: &crate::settings::DesktopSettings) {
    set_ui_scale(settings.ui_scale);
    set_theme_by_key(&settings.theme);
}

/// Global UI scale helpers so 100% of chrome elements scale uniformly.
pub fn sf(base: f32) -> f32 {
    base * ui_scale()
}

pub fn s(base: f32) -> Pixels {
    px((base * ui_scale()).round().max(1.0))
}

pub fn st(base: f32) -> Pixels {
    px((base * ui_scale()).clamp(8.0, 26.0))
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
    } else if let Some(seq) = leaving_seq {
        Some(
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
                .into_any_element(),
        )
    } else {
        None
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
pub fn bg_badge() -> Rgba {
    rgb(pal().badge_bg)
}
pub fn bg_active_line() -> Rgba {
    rgb(pal().active_line)
}
pub fn bg_watermark() -> Rgba {
    rgb(pal().elevated)
}

// Borders
pub fn border_subtle() -> Rgba {
    rgb(pal().border_subtle)
}
pub fn border_strong() -> Rgba {
    rgb(pal().border_strong)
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
pub fn ink_activity() -> Rgba {
    rgb(pal().ink_activity)
}
pub fn ink_secondary() -> Rgba {
    rgb(pal().ink_secondary)
}
pub fn ink_muted() -> Rgba {
    rgb(pal().ink_muted)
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
    rgb(pal().accent)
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

#[allow(dead_code)]
pub fn ui_px(base: f32, scale: f32) -> Pixels {
    px((base * scale).clamp(8.0, 26.0))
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

        set_ui_scale(0.5);
        assert_eq!(ui_scale(), 0.75);
        assert_eq!(f32::from(s(24.0)), 18.0);

        set_ui_scale(2.0);
        assert_eq!(ui_scale(), 1.35);

        set_ui_scale(0.92);
        set_theme(ThemeId::DarkModern);
        assert_eq!(danger_surface().a, 1.0);
        assert_eq!(danger_ink().a, 1.0);
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert!(ease_out_cubic(0.5) > 0.8);
        assert_eq!(ease_out_quart(0.0), 0.0);
        assert_eq!(ease_out_quart(1.0), 1.0);
        assert!(ease_out_quart(0.5) > 0.9);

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
}
