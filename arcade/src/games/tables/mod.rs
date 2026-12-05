//! 6 Casino Table & Dice Games for SRV Arcade V3 (64-bit HD Quadrant Edition):
//! - European Roulette (`create_roulette`)
//! - Vegas Craps (`create_craps`)
//! - Golden Sic Bo (`create_sic_bo`)
//! - Crazy Wheel Show (`create_crazy_tty`)
//! - Liar's Dice / Перудо (`create_liars_dice`)
//! - Farkle // Zonk (`create_farkle_zonk`)

mod crazy_tty;
mod craps;
mod farkle_zonk;
mod liars_dice;
mod roulette;
mod sic_bo;

pub use crazy_tty::create_crazy_tty;
pub use craps::create_craps;
pub use farkle_zonk::create_farkle_zonk;
pub use liars_dice::create_liars_dice;
pub use roulette::create_roulette;
pub use sic_bo::create_sic_bo;

use crate::engine::canvas::PixelCanvas;
use crate::engine::hd::draw_hd_felt_table;
use crate::engine::scene::{AsciiScene, HudAlign, HudBox, HudText};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Rgb, Theme};
use crate::i18n::{tr, Lang};
use crate::input::{HitAction, Key};

pub const CHIP_STEPS: [i64; 6] = [10, 25, 50, 100, 250, 500];

/// Smooth camera zoom controller clamped to `0.65..=1.8`.
#[derive(Clone, Copy, Debug)]
pub struct ZoomCtrl {
    pub current: f32,
    pub target: f32,
}

impl ZoomCtrl {
    pub const fn new(default: f32) -> Self {
        Self {
            current: default,
            target: default,
        }
    }

    pub fn zoom_in(&mut self) {
        self.target = (self.target + 0.14).clamp(0.65, 1.8);
    }

    pub fn zoom_out(&mut self) {
        self.target = (self.target - 0.14).clamp(0.65, 1.8);
    }

    pub fn step(&mut self, dt: f32) {
        let k = (dt * 10.0).clamp(0.0, 1.0);
        self.current += (self.target - self.current) * k;
        self.current = self.current.clamp(0.65, 1.8);
    }
}

/// Casino clay chip body color by denomination (used for 3D `mesh_chip_stack`).
pub fn chip_color(amount: i64) -> Rgb {
    if amount >= 500 {
        rgb(168, 98, 224)
    } else if amount >= 100 {
        rgb(76, 86, 114)
    } else if amount >= 50 {
        rgb(72, 148, 228)
    } else if amount >= 25 {
        rgb(64, 184, 118)
    } else {
        rgb(218, 76, 88)
    }
}

/// Bilingual currency formatting (`1 000 ₽` in RU, `$1 000` in EN).
pub fn fmt_cur(lang: Lang, v: i64) -> String {
    match lang {
        Lang::Ru => fmt_rub(v),
        Lang::En => format!("${}", crate::engine::ui::fmt_num(v)),
    }
}

/// Compact bilingual status banner positioned directly below `CardHud::top_bar`.
pub fn hud_banner(scene: &mut AsciiScene, theme: Theme, text: &str, color: Rgb) {
    scene.hud_box(HudBox {
        x: 0.015,
        y: 0.084,
        w: 0.97,
        h: 0.044,
        bg: theme.panel,
        border: Some(scale_rgb(color, 0.72)),
        alpha: 0.86,
        radius: 5.0,
    });
    scene.hud_text(HudText {
        x: 0.50,
        y: 0.106,
        text: text.to_string(),
        color,
        size: 13.0,
        bold: true,
        align: HudAlign::Center,
    });
}

/// Clickable translucent start overlay card floating cleanly over the live 3D table.
pub fn hud_start_overlay(
    scene: &mut AsciiScene,
    theme: Theme,
    lang: Lang,
    title: &str,
    subtitle: &str,
    bullets: &[&str],
) {
    let bx = 0.21;
    let by = 0.20;
    let bw = 0.58;
    let bh = 0.48;
    scene.hud_box(HudBox {
        x: bx,
        y: by,
        w: bw,
        h: bh,
        bg: theme.bg2,
        border: Some(theme.gold),
        alpha: 0.93,
        radius: 8.0,
    });
    scene.hud_text(HudText {
        x: 0.50,
        y: by + 0.065,
        text: title.to_string(),
        color: theme.gold,
        size: 20.0,
        bold: true,
        align: HudAlign::Center,
    });
    scene.hud_text(HudText {
        x: 0.50,
        y: by + 0.125,
        text: subtitle.to_string(),
        color: theme.text,
        size: 13.5,
        bold: false,
        align: HudAlign::Center,
    });
    for (i, line) in bullets.iter().take(4).enumerate() {
        scene.hud_text(HudText {
            x: bx + 0.04,
            y: by + 0.19 + i as f32 * 0.048,
            text: format!("• {}", line),
            color: theme.accent2,
            size: 12.5,
            bold: false,
            align: HudAlign::Left,
        });
    }
    scene.hud_button(
        0.37,
        by + bh - 0.095,
        0.26,
        0.068,
        tr(lang, "[Space] ИГРАТЬ", "[Space] PLAY"),
        HitAction::Key(Key::Space),
        theme.good,
        true,
    );
}

/// Clickable bilingual help modal floating over the 3D scene.
pub fn hud_help_overlay(
    scene: &mut AsciiScene,
    theme: Theme,
    lang: Lang,
    title: &str,
    lines: &[&str],
) {
    let bx = 0.16;
    let by = 0.16;
    let bw = 0.68;
    let bh = 0.60;
    scene.hud_box(HudBox {
        x: bx,
        y: by,
        w: bw,
        h: bh,
        bg: theme.bg2,
        border: Some(theme.accent),
        alpha: 0.95,
        radius: 8.0,
    });
    scene.hud_text(HudText {
        x: 0.50,
        y: by + 0.055,
        text: title.to_string(),
        color: theme.gold,
        size: 16.0,
        bold: true,
        align: HudAlign::Center,
    });
    for (i, line) in lines.iter().take(7).enumerate() {
        scene.hud_text(HudText {
            x: bx + 0.035,
            y: by + 0.125 + i as f32 * 0.054,
            text: (*line).to_string(),
            color: theme.text,
            size: 12.5,
            bold: false,
            align: HudAlign::Left,
        });
    }
    scene.hud_button(
        0.39,
        by + bh - 0.088,
        0.22,
        0.062,
        tr(lang, "[Esc] ЗАКРЫТЬ", "[Esc] CLOSE"),
        HitAction::Key(Key::Esc),
        theme.accent,
        true,
    );
}

/// Safe `(stage_top, stage_bot)` cell rows sitting cleanly between the top banner and bottom action dock.
#[inline]
pub fn stage_bounds(h: usize) -> (usize, usize) {
    let top = 4usize;
    let bot = if h >= 22 {
        h.saturating_sub(5)
    } else {
        h.saturating_sub(2)
    }
    .max(top + 8);
    (top, bot)
}

/// Luxury 64-bit HD Monte Carlo casino felt table with overhead studio spotlight,
/// polished mahogany wood rail, gilded brass inlay trim, and subtle corner rivets.
pub fn draw_signature_table(
    canvas: &mut PixelCanvas,
    th: &Theme,
    sig_center: Rgb,
    sig_edge: Rgb,
    rail_col: Rgb,
) {
    let center = lerp_rgb(sig_center, th.bg2, 0.20);
    let edge = lerp_rgb(sig_edge, th.bg, 0.30);
    let wood = lerp_rgb(rail_col, WOOD_RAIL, 0.45);
    let gold = lerp_rgb(GOLD_TRIM, th.gold, 0.50);

    canvas.clear(edge);

    let top_hd = 2i32;
    let (_, stage_bot) = stage_bounds(canvas.h);
    let bot_hd = ((stage_bot * 2) as i32).min(canvas.hdh as i32).max(top_hd + 12);

    // Rich overhead-lit baize center + mahogany wood rail + gilded brass inlay trim
    let lit_center = lerp_rgb(center, gold, 0.08);
    draw_hd_felt_table(canvas, top_hd, bot_hd, lit_center, edge, wood, gold);

    let hdw = canvas.hdw as i32;
    let stage_hd_h = (bot_hd - top_hd).max(8);

    // Subtle brass corner rivets & inner rail sheen
    if hdw >= 48 && stage_hd_h >= 20 {
        let rivet = lerp_rgb(gold, rgb(255, 248, 212), 0.35);
        for &(rx, ry) in &[
            (7, top_hd + 4),
            (hdw - 8, top_hd + 4),
            (7, bot_hd - 5),
            (hdw - 8, bot_hd - 5),
        ] {
            canvas.fill_ellipse_hd(rx, ry, 2, 1, rivet);
        }
    }
}

/// Crisp 3D HD casino chip marker placed directly onto a betting cell (`hcx`, `hcy` in HD space).
pub fn draw_mini_chip_hd(canvas: &mut PixelCanvas, hcx: i32, hcy: i32, amount: i64) {
    if amount <= 0 {
        return;
    }
    let (body, stripe) = if amount >= 500 {
        (rgb(154, 88, 206), rgb(252, 224, 134))
    } else if amount >= 100 {
        (rgb(44, 52, 70), rgb(246, 208, 112))
    } else if amount >= 50 {
        (rgb(62, 134, 214), rgb(244, 246, 252))
    } else if amount >= 25 {
        (rgb(52, 168, 108), rgb(244, 248, 238))
    } else {
        (rgb(206, 66, 78), rgb(250, 244, 234))
    };

    // Soft cast shadow + stacked chip edge rim
    canvas.fill_ellipse_hd(hcx + 2, hcy + 2, 5, 2, rgb(7, 10, 12));
    canvas.fill_ellipse_hd(hcx, hcy + 1, 5, 2, scale_rgb(body, 0.52));
    canvas.fill_ellipse_hd(hcx, hcy, 5, 2, lerp_rgb(body, rgb(255, 255, 255), 0.14));
    // Edge clay inlay stripes
    canvas.fill_rect_hd(hcx - 4, hcy, 2, 1, stripe);
    canvas.fill_rect_hd(hcx + 3, hcy, 2, 1, stripe);
    canvas.fill_rect_hd(hcx - 1, hcy - 2, 2, 1, stripe);
    canvas.fill_rect_hd(hcx - 1, hcy + 1, 2, 1, stripe);
    // Center metallic inlay dot
    canvas.fill_rect_hd(hcx - 1, hcy, 2, 1, lerp_rgb(stripe, GOLD_TRIM, 0.4));
}

/// Unicode die pip glyph for crisp inline Russian banners (`⚀..⚅`).
pub fn die_glyph(v: u8) -> &'static str {
    match v {
        1 => "⚀",
        2 => "⚁",
        3 => "⚂",
        4 => "⚃",
        5 => "⚄",
        _ => "⚅",
    }
}

/// Clean ruble formatting (`1 250 ₽`).
pub fn fmt_rub(v: i64) -> String {
    format!("{} ₽", crate::engine::ui::fmt_num(v))
}

/// Soft casino colors that stay calm on all monitors.
pub const CASINO_RED: Rgb = rgb(186, 48, 60);
pub const CASINO_BLACK: Rgb = rgb(28, 32, 42);
pub const CASINO_GREEN: Rgb = rgb(38, 148, 88);
pub const WOOD_RAIL: Rgb = rgb(94, 62, 38);
pub const GOLD_TRIM: Rgb = rgb(228, 190, 96);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::Sfx;
    use crate::engine::{Game, THEMES};

    fn all_table_games() -> Vec<(&'static str, fn(usize, usize) -> Box<dyn Game>)> {
        vec![
            ("roulette", create_roulette),
            ("craps", create_craps),
            ("sic_bo", create_sic_bo),
            ("crazy_tty", create_crazy_tty),
            ("liars_dice", create_liars_dice),
            ("farkle_zonk", create_farkle_zonk),
        ]
    }

    #[test]
    fn zoom_ctrl_clamps_smoothly_in_range() {
        let mut z = ZoomCtrl::new(1.0);
        for _ in 0..30 {
            z.zoom_in();
            z.step(0.05);
        }
        assert!(z.current <= 1.8001 && z.current >= 1.70, "max zoom: {}", z.current);
        for _ in 0..40 {
            z.zoom_out();
            z.step(0.05);
        }
        assert!(z.current >= 0.6499 && z.current <= 0.72, "min zoom: {}", z.current);
    }

    #[test]
    fn all_6_table_games_3d_ascii_ru_en_keys_and_hits() {
        let mut sfx = Sfx::new(false);
        let mut scene = AsciiScene::new();
        let mut canvas = PixelCanvas::new(120, 40);

        for (slug, factory) in all_table_games() {
            for lang in [Lang::Ru, Lang::En] {
                let mut game = factory(120, 40);
                game.set_theme(THEMES[0]);
                game.set_lang(lang);
                assert!(
                    game.supports_ascii_3d(),
                    "{} must return supports_ascii_3d() == true",
                    slug
                );

                // Frame 0 (start overlay visible + 3D backdrop)
                scene.begin_frame(1280.0, 720.0, THEMES[0].bg);
                game.render_scene(&mut scene);
                assert!(!scene.hits.is_empty(), "{} ({:?}) start overlay has no hits", slug, lang);
                let start_hit = scene.hits.last().unwrap().action;
                scene.finalize();
                assert!(
                    scene.glyphs.len() >= 40,
                    "{} ({:?}) start scene glyphs too low: {}",
                    slug,
                    lang,
                    scene.glyphs.len()
                );

                // Click start overlay button via on_hit
                game.on_hit(start_hit, &mut sfx);

                // Step 60 frames while exercising keys, zoom, and clickable hit regions
                for frame in 0..60 {
                    match frame {
                        2 => game.on_key(Key::ZoomIn, &mut sfx),
                        5 => game.on_key(Key::Right, &mut sfx),
                        8 => game.on_key(Key::Up, &mut sfx),
                        10 => game.on_key(Key::Digit(2), &mut sfx),
                        12 => game.on_key(Key::Enter, &mut sfx),
                        15 => game.on_key(Key::Action, &mut sfx),
                        18 => game.on_key(Key::Space, &mut sfx),
                        30 => game.on_key(Key::ZoomOut, &mut sfx),
                        42 => game.on_key(Key::Alt, &mut sfx),
                        50 => game.on_key(Key::Space, &mut sfx),
                        _ => {}
                    }
                    game.step(1.0 / 60.0, &mut sfx);

                    if frame == 25 || frame == 59 {
                        scene.begin_frame(1280.0, 720.0, THEMES[0].bg);
                        game.render_scene(&mut scene);
                        let raw_count = scene.world_cells.len() + scene.glyphs.len();
                        let actions: Vec<HitAction> = scene.hits.iter().map(|h| h.action).collect();
                        scene.finalize();

                        assert!(
                            scene.glyphs.len() >= 40,
                            "{} ({:?}) frame {} rendered too few glyphs: {}",
                            slug,
                            lang,
                            frame,
                            scene.glyphs.len()
                        );
                        assert!(
                            (700..=2200).contains(&raw_count),
                            "{} ({:?}) frame {} raw glyphs+cells outside 700..=2200: {}",
                            slug,
                            lang,
                            frame,
                            raw_count
                        );
                        assert!(
                            !scene.hud_texts.is_empty(),
                            "{} ({:?}) frame {} missing hud_texts",
                            slug,
                            lang,
                            frame
                        );
                        assert!(
                            !actions.is_empty(),
                            "{} ({:?}) frame {} missing hit regions",
                            slug,
                            lang,
                            frame
                        );
                        for g in &scene.glyphs {
                            assert!(
                                (32..=126).contains(&g.ch),
                                "{} ({:?}) emitted non-ASCII glyph byte {}",
                                slug,
                                lang,
                                g.ch
                            );
                        }
                        if frame == 25 {
                            // Exercise clicking multiple real HitRegions emitted by the game
                            for act in actions.into_iter().take(4) {
                                game.on_hit(act, &mut sfx);
                            }
                        }
                    }
                }

                // Verify legacy 2D PixelCanvas render still compiles & runs cleanly
                game.render(&mut canvas);
            }
        }
    }
}
