//! Core SRV Arcade 3D ASCII engine types, palettes, fast xorshift RNG, and Game trait.

pub mod builders;
pub mod canvas;
pub mod catalog_art;
pub mod font;
pub mod hd;
pub mod hd_atlas;
pub mod kits;
pub mod lighting;
pub mod lobby;
pub mod mesh3d;
pub mod particles;
pub mod scene;
pub mod sprite;
pub mod tty_render;
pub mod ui;

use crate::audio::Sfx;
use crate::engine::scene::{project_canvas_to_scene, AsciiScene};
use crate::i18n::Lang;
use crate::input::{HitAction, Key};
use canvas::PixelCanvas;

/// Packed 24-bit TrueColor RGB (`0x00RRGGBB`).
pub type Rgb = u32;

#[inline]
pub const fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
}

#[inline]
pub const fn unpack(c: Rgb) -> (u8, u8, u8) {
    (((c >> 16) & 0xFF) as u8, ((c >> 8) & 0xFF) as u8, (c & 0xFF) as u8)
}

#[inline]
pub fn lerp_rgb(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    let (r0, g0, b0) = unpack(a);
    let (r1, g1, b1) = unpack(b);
    let r = (r0 as f32 + (r1 as f32 - r0 as f32) * t) as u8;
    let g = (g0 as f32 + (g1 as f32 - g0 as f32) * t) as u8;
    let bl = (b0 as f32 + (b1 as f32 - b0 as f32) * t) as u8;
    rgb(r, g, bl)
}

#[inline]
pub fn scale_rgb(c: Rgb, k: f32) -> Rgb {
    let (r, g, b) = unpack(c);
    rgb(
        ((r as f32 * k).clamp(0.0, 255.0)) as u8,
        ((g as f32 * k).clamp(0.0, 255.0)) as u8,
        ((b as f32 * k).clamp(0.0, 255.0)) as u8,
    )
}

#[allow(dead_code)]
#[inline]
pub fn add_rgb(base: Rgb, add: Rgb, k: f32) -> Rgb {
    let (r0, g0, b0) = unpack(base);
    let (r1, g1, b1) = unpack(add);
    rgb(
        ((r0 as f32 + r1 as f32 * k).clamp(0.0, 255.0)) as u8,
        ((g0 as f32 + g1 as f32 * k).clamp(0.0, 255.0)) as u8,
        ((b0 as f32 + b1 as f32 * k).clamp(0.0, 255.0)) as u8,
    )
}

/// Curated calm, restful, low-glare studio palettes (zero retina-burning neon flicker).
#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub key: &'static str,
    pub name: &'static str,
    pub bg: Rgb,       // Deep calm backdrop (L ~ 8%)
    pub bg2: Rgb,      // Secondary surface (L ~ 12%)
    pub panel: Rgb,    // Elevated UI card / bar (L ~ 16%)
    pub border: Rgb,   // Restful subtle divider (L ~ 30%)
    pub text: Rgb,     // Warm crisp primary text (never harsh pure white)
    pub muted: Rgb,    // Secondary hints & labels
    pub accent: Rgb,   // Primary interactive highlight
    pub accent2: Rgb,  // Secondary complementary highlight
    pub good: Rgb,     // Soft mint emerald (success / win / HP)
    pub warn: Rgb,     // Warm amber (caution / action)
    pub bad: Rgb,      // Controlled coral crimson (danger / bust)
    pub gold: Rgb,     // Soft warm champagne gold (score / jackpot)
}

pub const THEMES: &[Theme] = &[
    Theme {
        key: "ronin-ink",
        name: "RONIN INK",
        bg: rgb(9, 9, 13),
        bg2: rgb(14, 15, 22),
        panel: rgb(20, 22, 32),
        border: rgb(58, 64, 84),
        text: rgb(240, 236, 226),
        muted: rgb(138, 144, 166),
        accent: rgb(252, 184, 86),
        accent2: rgb(118, 224, 188),
        good: rgb(104, 218, 168),
        warn: rgb(252, 184, 86),
        bad: rgb(236, 98, 112),
        gold: rgb(255, 214, 116),
    },
    Theme {
        key: "obsidian",
        name: "OBSIDIAN GOLD",
        bg: rgb(14, 15, 19),
        bg2: rgb(20, 22, 28),
        panel: rgb(27, 30, 38),
        border: rgb(64, 70, 86),
        text: rgb(238, 236, 228),
        muted: rgb(142, 148, 164),
        accent: rgb(230, 186, 94),
        accent2: rgb(110, 196, 228),
        good: rgb(98, 206, 146),
        warn: rgb(236, 178, 82),
        bad: rgb(228, 96, 108),
        gold: rgb(242, 206, 112),
    },
    Theme {
        key: "velvet",
        name: "MONTE CARLO",
        bg: rgb(11, 24, 20),
        bg2: rgb(16, 36, 29),
        panel: rgb(22, 46, 37),
        border: rgb(64, 102, 86),
        text: rgb(242, 238, 226),
        muted: rgb(144, 172, 158),
        accent: rgb(234, 196, 102),
        accent2: rgb(114, 208, 198),
        good: rgb(104, 214, 152),
        warn: rgb(238, 184, 86),
        bad: rgb(224, 94, 104),
        gold: rgb(246, 212, 116),
    },
    Theme {
        key: "slate",
        name: "TWILIGHT SLATE",
        bg: rgb(13, 17, 26),
        bg2: rgb(19, 25, 38),
        panel: rgb(26, 34, 52),
        border: rgb(62, 82, 114),
        text: rgb(234, 240, 248),
        muted: rgb(138, 156, 184),
        accent: rgb(108, 206, 242),
        accent2: rgb(196, 148, 238),
        good: rgb(102, 214, 158),
        warn: rgb(242, 192, 92),
        bad: rgb(232, 98, 118),
        gold: rgb(246, 214, 112),
    },
    Theme {
        key: "warm",
        name: "WARM SANDSTONE",
        bg: rgb(20, 17, 15),
        bg2: rgb(29, 24, 21),
        panel: rgb(39, 33, 28),
        border: rgb(92, 78, 66),
        text: rgb(244, 236, 222),
        muted: rgb(166, 150, 134),
        accent: rgb(236, 168, 92),
        accent2: rgb(126, 196, 176),
        good: rgb(122, 204, 138),
        warn: rgb(242, 186, 84),
        bad: rgb(224, 98, 92),
        gold: rgb(246, 210, 118),
    },
    Theme {
        key: "arctic",
        name: "ARCTIC MIST",
        bg: rgb(12, 19, 27),
        bg2: rgb(18, 28, 40),
        panel: rgb(25, 39, 54),
        border: rgb(68, 98, 128),
        text: rgb(236, 244, 250),
        muted: rgb(138, 166, 192),
        accent: rgb(118, 214, 236),
        accent2: rgb(126, 224, 186),
        good: rgb(106, 218, 172),
        warn: rgb(240, 196, 98),
        bad: rgb(232, 108, 118),
        gold: rgb(246, 218, 128),
    },
    Theme {
        key: "noir",
        name: "NOIR ROSE",
        bg: rgb(18, 13, 20),
        bg2: rgb(26, 19, 30),
        panel: rgb(36, 27, 42),
        border: rgb(88, 66, 98),
        text: rgb(244, 238, 244),
        muted: rgb(164, 146, 172),
        accent: rgb(236, 118, 148),
        accent2: rgb(118, 208, 232),
        good: rgb(108, 214, 158),
        warn: rgb(242, 190, 92),
        bad: rgb(236, 92, 110),
        gold: rgb(246, 212, 120),
    },
];

pub fn theme_index_by_key(key: &str) -> usize {
    THEMES.iter().position(|t| t.key == key).unwrap_or(0)
}

/// Fast zero-dependency xorshift64* PRNG.
#[derive(Clone, Copy)]
pub struct Rng(u64);

impl Rng {
    pub fn from_seed(seed: u64) -> Self {
        Self(if seed == 0 { 0x9e37_79b9_7f4a_7c15 } else { seed })
    }

    pub fn from_time() -> Self {
        use std::time::{SystemTime, UNIX_EPOCH};
        let ns = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x1234_5678_9abc_def0);
        Self::from_seed(ns ^ (std::process::id() as u64).wrapping_mul(0x517c_c1b7_2722_0a95))
    }

    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    #[inline]
    pub fn f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32)
    }

    #[inline]
    pub fn range_f32(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.f32()
    }

    #[inline]
    pub fn range_usize(&mut self, lo: usize, hi_excl: usize) -> usize {
        if hi_excl <= lo {
            return lo;
        }
        lo + (self.next_u64() as usize) % (hi_excl - lo)
    }

    #[inline]
    pub fn range_i32(&mut self, lo: i32, hi_incl: i32) -> i32 {
        if hi_incl <= lo {
            return lo;
        }
        let span = (hi_incl - lo + 1) as u64;
        lo + (self.next_u64() % span) as i32
    }

    pub fn shuffle<T>(&mut self, slice: &mut [T]) {
        for i in (1..slice.len()).rev() {
            let j = self.range_usize(0, i + 1);
            slice.swap(i, j);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Category {
    All,
    Arcade,
    Strategy,
    Cards,
    Tables,
    Crypto,
}

impl Category {
    pub const ALL: &'static [Category] = &[
        Category::All,
        Category::Arcade,
        Category::Strategy,
        Category::Cards,
        Category::Tables,
        Category::Crypto,
    ];

    pub fn label(self) -> &'static str {
        self.label_lang(Lang::Ru)
    }

    pub fn label_lang(self, lang: Lang) -> &'static str {
        match (self, lang) {
            (Category::All, Lang::Ru) => "Все",
            (Category::Arcade, Lang::Ru) => "Аркада",
            (Category::Strategy, Lang::Ru) => "Рогалики",
            (Category::Cards, Lang::Ru) => "Карты",
            (Category::Tables, Lang::Ru) => "Столы",
            (Category::Crypto, Lang::Ru) => "Крипто",
            (Category::All, Lang::En) => "All",
            (Category::Arcade, Lang::En) => "Arcade",
            (Category::Strategy, Lang::En) => "Strategy",
            (Category::Cards, Lang::En) => "Cards",
            (Category::Tables, Lang::En) => "Tables",
            (Category::Crypto, Lang::En) => "Crypto",
        }
    }

    pub fn badge_rgb(self) -> Rgb {
        match self {
            Category::All => rgb(110, 196, 228),
            Category::Arcade => rgb(104, 210, 238),
            Category::Strategy => rgb(114, 210, 152),
            Category::Cards => rgb(236, 192, 98),
            Category::Tables => rgb(228, 118, 128),
            Category::Crypto => rgb(186, 146, 236),
        }
    }
}

pub struct GameMeta {
    pub slug: &'static str,
    pub category: Category,
    pub default_theme: &'static str,
    pub title: &'static str,
    pub badge: &'static str,
    pub short_hook: &'static str,
    pub long_desc: &'static [&'static str],
    pub controls: &'static [(&'static str, &'static str)],
    pub icon_palette: &'static [(char, Rgb)],
    pub icon_pixels: &'static [&'static str], // 12 wide × 8 tall half-block pixels!
}

pub trait Game: Send {
    fn title(&self) -> &str;
    fn resize(&mut self, w: usize, h: usize);
    fn set_theme(&mut self, theme: Theme);
    fn set_lang(&mut self, _lang: Lang) {}
    fn set_held_keys(&mut self, _held: crate::input::HeldKeys) {}
    fn on_stage_aim(&mut self, _nx: f32, _ny: f32) {}
    fn on_key(&mut self, key: Key, sfx: &mut Sfx);
    fn on_hit(&mut self, action: HitAction, sfx: &mut Sfx) {
        if let HitAction::Key(k) = action {
            self.on_key(k, sfx);
        }
    }
    fn step(&mut self, dt: f32, sfx: &mut Sfx);
    fn render(&self, canvas: &mut PixelCanvas);
    fn supports_ascii_3d(&self) -> bool {
        false
    }
    fn render_scene(&self, scene: &mut AsciiScene) {
        let cw = (scene.view_w / 10.0).round().clamp(80.0, 140.0) as usize;
        let ch = (scene.view_h / 18.0).round().clamp(26.0, 48.0) as usize;
        let mut tmp = PixelCanvas::new(cw, ch);
        self.render(&mut tmp);
        project_canvas_to_scene(&tmp, scene, THEMES[0]);
    }
    #[allow(dead_code)]
    fn score(&self) -> i64;
    fn best(&self) -> i64;
    fn ever_played(&self) -> bool;
}
