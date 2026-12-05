//! Liar's Dice / Перудо — Atmospheric 64-bit HD dark wood pirate tavern table with warm candlelight,
//! sculpted HD pirate portraits, stitched HD leather dice cups (`fill_poly_grad_hd`),
//! player's 5 gleaming 3D HD dice, Wild 1s (⚀ = джокер!), crystal-clear Russian bid builder,
//! and dramatic cup-lift reveal animation highlighting matching dice & wild 1s!

use crate::audio::{Sfx, SfxKind};
use crate::engine::builders::{CardHud, Table3D};
use crate::engine::canvas::PixelCanvas;
use crate::engine::font::draw_big_centered;
use crate::engine::hd::HD_OUTLINE;
use crate::engine::kits::draw_die_px;
use crate::engine::lighting::{MaterialRamp, PointLight, ShadowCaster, Vec3};
use crate::engine::mesh3d::{mesh_box, mesh_die};
use crate::engine::particles::ParticlePool3D;
use crate::engine::scene::{AsciiScene, HudAlign, HudBox, HudText, MeshPoint};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_start_card, draw_top_stats,
    draw_turn_banner, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::tables::{
    die_glyph, draw_signature_table, hud_banner, hud_help_overlay, hud_start_overlay, stage_bounds,
    ZoomCtrl, GOLD_TRIM, WOOD_RAIL,
};
use crate::i18n::{tr, Lang};
use crate::input::HitAction;
use crate::term::Key;
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy)]
struct Bid {
    qty: usize,
    face: u8,
    by: usize,
}

#[derive(Clone, Copy)]
enum Phase {
    Rolling { t: f32 },
    PlayerTurn,
    AiThink { who: usize, t: f32 },
    Reveal {
        bid: Bid,
        challenger: usize,
        exact_cnt: usize,
        wild_cnt: usize,
        loser: usize,
        reveal_t: f32,
    },
    MatchOver { won: bool },
}

struct Seat {
    name: &'static str,
    name_en: &'static str,
    style: &'static str,
    dice: Vec<u8>,
    speech: String,
    speech_en: String,
    boldness: f32,
}

impl Seat {
    fn seat_name(&self, lang: Lang) -> &'static str {
        match lang {
            Lang::Ru => self.name,
            Lang::En => self.name_en,
        }
    }

    fn seat_speech(&self, lang: Lang) -> &str {
        match lang {
            Lang::Ru => &self.speech,
            Lang::En => &self.speech_en,
        }
    }

    fn set_speech(&mut self, ru: impl Into<String>, en: impl Into<String>) {
        self.speech = ru.into();
        self.speech_en = en.into();
    }
}

/// Compact 3D stitched-leather dice cup (conical cylinder + brass band, ~88 pts).
fn mesh_leather_cup(body_col: Rgb, trim_col: Rgb) -> Vec<MeshPoint> {
    let mut pts = Vec::with_capacity(96);
    for layer in 0..7 {
        let t = layer as f32 / 6.0;
        let y = 0.08 + t * 1.48;
        let r = 0.88 - t * 0.24;
        let steps = 12;
        let is_band = layer == 1 || layer == 6;
        for i in 0..steps {
            let a = (i as f32 / steps as f32) * TAU;
            let (s, c) = a.sin_cos();
            pts.push(MeshPoint {
                pos: Vec3::new(c * r, y, s * r),
                normal: Vec3::new(c, 0.22, s).normalize(),
                color: if is_band { trim_col } else { body_col },
                ramp: if is_band { MaterialRamp::Metal } else { MaterialRamp::Masonry },
                emissive: if is_band { 0.32 } else { 0.06 },
                scale_mul: 0.82,
                glyph_override: None,
            });
        }
    }
    // Top cap center
    pts.push(MeshPoint {
        pos: Vec3::new(0.0, 1.58, 0.0),
        normal: Vec3::UP,
        color: body_col,
        ramp: MaterialRamp::Masonry,
        emissive: 0.08,
        scale_mul: 0.90,
        glyph_override: Some(b'#'),
    });
    pts
}

/// Compact 3D shaded opponent die (~60 pts) used during multi-cup Reveal so total glyphs stay fast.
fn mesh_compact_die(face: u8, body_col: Rgb, pip_col: Rgb) -> Vec<MeshPoint> {
    let mut pts = mesh_box(0.68, 0.68, 0.68, 3, body_col, MaterialRamp::Cloth, 0.16);
    let pips: &[(f32, f32)] = match face.clamp(1, 6) {
        1 => &[(0.0, 0.0)],
        2 => &[(-0.18, -0.18), (0.18, 0.18)],
        3 => &[(-0.18, -0.18), (0.0, 0.0), (0.18, 0.18)],
        4 => &[(-0.18, -0.18), (0.18, -0.18), (-0.18, 0.18), (0.18, 0.18)],
        5 => &[(-0.18, -0.18), (0.18, -0.18), (0.0, 0.0), (-0.18, 0.18), (0.18, 0.18)],
        _ => &[
            (-0.18, -0.20),
            (0.18, -0.20),
            (-0.18, 0.0),
            (0.18, 0.0),
            (-0.18, 0.20),
            (0.18, 0.20),
        ],
    };
    for &(px, pz) in pips {
        pts.push(MeshPoint {
            pos: Vec3::new(px, 0.38, pz),
            normal: Vec3::UP,
            color: pip_col,
            ramp: MaterialRamp::Emissive,
            emissive: 0.92,
            scale_mul: 0.92,
            glyph_override: Some(b'@'),
        });
    }
    pts
}

/// Counts `(exact_matches, wild_ones)` for a given bid face under Perudo Wild 1s rules.
fn count_matches_slice(dice: &[u8], face: u8) -> (usize, usize) {
    let mut exact = 0usize;
    let mut wilds = 0usize;
    for &d in dice {
        if d == face {
            exact += 1;
        } else if face != 1 && d == 1 {
            wilds += 1;
        }
    }
    (exact, wilds)
}

#[inline]
fn die_is_wild_match(val: u8, face: u8) -> bool {
    face != 1 && val == 1
}

#[inline]
fn die_matches(val: u8, face: u8) -> bool {
    val == face || die_is_wild_match(val, face)
}

pub fn create_liars_dice(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(LiarsDiceGame::new(w, h))
}

struct LiarsDiceGame {
    w: usize,
    h: usize,
    theme: Theme,
    lang: Lang,
    zoom: ZoomCtrl,
    rng: Rng,
    started: bool,
    played: bool,
    show_help: bool,
    t: f32,

    seats: [Seat; 3],
    round: usize,
    turn: usize,
    current_bid: Option<Bid>,
    draft_qty: usize,
    draft_face: u8,
    phase: Phase,

    score: i64,
    best: i64,
    banner: String,
    banner_en: String,
    banner_col: Rgb,

    particles: ParticlePool,
    particles3d: ParticlePool3D,
    popups: PopupManager,
}

impl LiarsDiceGame {
    fn new(w: usize, h: usize) -> Self {
        let th = THEMES[3]; // Warm Sandstone tavern default
        let mut g = Self {
            w,
            h,
            theme: th,
            lang: Lang::Ru,
            zoom: ZoomCtrl::new(1.0),
            rng: Rng::from_time(),
            started: false,
            played: false,
            show_help: false,
            t: 0.0,
            seats: [
                Seat {
                    name: "Вы",
                    name_en: "You",
                    style: "Игрок",
                    dice: vec![1; 5],
                    speech: "Готов к блефу".into(),
                    speech_en: "Ready to bluff".into(),
                    boldness: 0.0,
                },
                Seat {
                    name: "Капитан Ворн",
                    name_en: "Captain Vorn",
                    style: "Осторожный тактик",
                    dice: vec![1; 5],
                    speech: "Жду ставку...".into(),
                    speech_en: "Waiting for bid...".into(),
                    boldness: 0.95,
                },
                Seat {
                    name: "Леди Мара",
                    name_en: "Lady Mara",
                    style: "Дерзкий блеф",
                    dice: vec![1; 5],
                    speech: "Кто рискнёт?".into(),
                    speech_en: "Who dares raise?".into(),
                    boldness: 1.55,
                },
            ],
            round: 1,
            turn: 0,
            current_bid: None,
            draft_qty: 2,
            draft_face: 4,
            phase: Phase::PlayerTurn,
            score: 0,
            best: 0,
            banner: "Сделай первую ставку или поймай соперников на блефе! (⚀ = ДЖОКЕР)".into(),
            banner_en: "Make the opening bid or call LIAR! to expose a bluff! (⚀ = WILD)".into(),
            banner_col: th.gold,
            particles: ParticlePool::new(),
            particles3d: ParticlePool3D::new(),
            popups: PopupManager::new(),
        };
        g.roll_new_round(0, false);
        g
    }

    fn set_banner(&mut self, ru: impl Into<String>, en: impl Into<String>, col: Rgb) {
        self.banner = ru.into();
        self.banner_en = en.into();
        self.banner_col = col;
    }

    fn banner_text(&self) -> &str {
        match self.lang {
            Lang::Ru => &self.banner,
            Lang::En => &self.banner_en,
        }
    }

    fn total_dice(&self) -> usize {
        self.seats.iter().map(|s| s.dice.len()).sum()
    }

    fn next_alive(&self, from: usize) -> usize {
        for step in 1..=3 {
            let idx = (from + step) % 3;
            if !self.seats[idx].dice.is_empty() {
                return idx;
            }
        }
        0
    }

    fn is_valid_raise(&self, qty: usize, face: u8) -> bool {
        let tot = self.total_dice().max(1);
        if qty == 0 || qty > tot || !(1..=6).contains(&face) {
            return false;
        }
        match self.current_bid {
            None => true,
            Some(b) => qty > b.qty || (qty == b.qty && face > b.face),
        }
    }

    fn prepare_player_draft(&mut self) {
        let tot = self.total_dice().max(1);
        if let Some(b) = self.current_bid {
            if b.face < 6 {
                self.draft_qty = b.qty.min(tot);
                self.draft_face = b.face + 1;
            } else {
                self.draft_qty = (b.qty + 1).min(tot);
                self.draft_face = 2;
            }
        } else {
            // Suggest player's strongest face (including Wild 1s!)
            let mut best_f = 5u8;
            let mut best_c = 0usize;
            for f in 2..=6u8 {
                let (ex, wi) = count_matches_slice(&self.seats[0].dice, f);
                if ex + wi >= best_c {
                    best_c = ex + wi;
                    best_f = f;
                }
            }
            self.draft_face = best_f;
            self.draft_qty = (best_c + 1).clamp(2, tot);
        }
    }

    fn roll_new_round(&mut self, starter: usize, animate: bool) {
        for s in &mut self.seats {
            for d in &mut s.dice {
                *d = self.rng.range_i32(1, 6) as u8;
            }
            s.dice.sort_unstable();
            if s.dice.is_empty() {
                s.set_speech("ВЫБЫЛ", "ELIMINATED");
            } else {
                s.set_speech("Кости под стаканом", "Dice under cup");
            }
        }
        self.current_bid = None;
        self.turn = if !self.seats[starter].dice.is_empty() {
            starter
        } else {
            self.next_alive(starter)
        };
        self.prepare_player_draft();
        if animate {
            self.phase = Phase::Rolling { t: 0.0 };
            let tot = self.total_dice();
            self.set_banner(
                format!("Раунд {} · Встряхиваем кожаные стаканы (всего {} костей на столе)...", self.round, tot),
                format!("Round {} · Shaking leather dice cups ({} dice on table)...", self.round, tot),
                self.theme.accent,
            );
        } else {
            self.enter_turn();
        }
    }

    fn enter_turn(&mut self) {
        if self.turn == 0 {
            self.prepare_player_draft();
            self.phase = Phase::PlayerTurn;
            if let Some(b) = self.current_bid {
                let g = die_glyph(b.face);
                self.set_banner(
                    format!("ТЕКУЩАЯ СТАВКА: {}× {}  ·  [↑/↓] Поднять  ·  [Space] Сказать  ·  [X] НЕ ВЕРЮ!", b.qty, g),
                    format!("CURRENT BID: {}× {}  ·  [↑/↓] Raise  ·  [Space] Bid  ·  [X] LIAR!", b.qty, g),
                    self.theme.gold,
                );
            } else {
                self.set_banner(
                    "ТВОЙ ХОД! Назови первую ставку: [↑/↓] Кол-во · [←/→] Грань · [Space] Сказать (⚀ = джокер)",
                    "YOUR TURN! Set opening bid: [↑/↓] Qty · [←/→] Face · [Space] Bid (⚀ = WILD)",
                    self.theme.gold,
                );
            }
        } else {
            self.seats[self.turn].set_speech("Вглядывается в стакан...", "Peeking under cup...");
            self.phase = Phase::AiThink {
                who: self.turn,
                t: 0.0,
            };
            let n_ru = self.seats[self.turn].name;
            let n_en = self.seats[self.turn].name_en;
            self.set_banner(
                format!("Ходит {}...", n_ru),
                format!("{} is thinking...", n_en),
                self.theme.accent2,
            );
        }
    }

    fn commit_bid(&mut self, who: usize, qty: usize, face: u8, sfx: &mut Sfx) {
        self.current_bid = Some(Bid { qty, face, by: who });
        let g = die_glyph(face);
        self.seats[who].set_speech(format!("Ставлю {}× {}", qty, g), format!("I bid {}× {}", qty, g));
        sfx.play(SfxKind::Chip);
        self.turn = self.next_alive(who);
        self.enter_turn();
    }

    fn call_liar(&mut self, challenger: usize, sfx: &mut Sfx) {
        let Some(bid) = self.current_bid else {
            return;
        };
        self.seats[challenger].set_speech("НЕ ВЕРЮ!! Вскрываем стаканы!", "LIAR!! Lift the cups!");
        let mut exact_cnt = 0usize;
        let mut wild_cnt = 0usize;
        for s in &self.seats {
            let (e, w) = count_matches_slice(&s.dice, bid.face);
            exact_cnt += e;
            wild_cnt += w;
        }
        let actual = exact_cnt + wild_cnt;
        let loser = if actual >= bid.qty { challenger } else { bid.by };
        self.phase = Phase::Reveal {
            bid,
            challenger,
            exact_cnt,
            wild_cnt,
            loser,
            reveal_t: 0.0,
        };

        let cx = (self.w / 2) as f32;
        let cy = (self.h / 2) as f32;
        let g = die_glyph(bid.face);
        let (tally_ru, tally_en) = if wild_cnt > 0 {
            (
                format!("{}× {} + {}× ⚀(джокер) = {}", exact_cnt, g, wild_cnt, actual),
                format!("{}× {} + {}× ⚀(wild) = {}", exact_cnt, g, wild_cnt, actual),
            )
        } else {
            (format!("{}× {}", actual, g), format!("{}× {}", actual, g))
        };
        if loser != 0 {
            self.score += 150;
            if self.score > self.best {
                self.best = self.score;
            }
            let ln_ru = self.seats[loser].name;
            let ln_en = self.seats[loser].name_en;
            self.set_banner(
                format!("ВСКРЫТИЕ: {} (ставка {}) — {} теряет кость! [Space] далее", tally_ru, bid.qty, ln_ru),
                format!("REVEAL: {} (bid {}) — {} loses a die! [Space] continue", tally_en, bid.qty, ln_en),
                self.theme.good,
            );
            self.particles.burst(
                &mut self.rng,
                cx,
                cy * 2.0,
                38,
                42.0,
                self.theme.gold,
                self.theme.good,
                22.0,
            );
            self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(0.0, 1.2, -0.5), 32, self.theme.gold);
            self.popups.push(cx, cy, "+150 очков!", self.theme.bg, self.theme.good);
            sfx.play(SfxKind::Win);
        } else {
            self.set_banner(
                format!("ВСКРЫТИЕ: {} (ставка {}) — Вы теряете 1 кость! [Space] далее", tally_ru, bid.qty),
                format!("REVEAL: {} (bid {}) — You lose 1 die! [Space] continue", tally_en, bid.qty),
                self.theme.bad,
            );
            self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(0.0, 0.9, 1.2), 26, self.theme.bad);
            sfx.play(SfxKind::Crash);
        }
    }

    fn finish_reveal(&mut self, loser: usize, sfx: &mut Sfx) {
        if !self.seats[loser].dice.is_empty() {
            self.seats[loser].dice.pop();
        }
        let player_dead = self.seats[0].dice.is_empty();
        let enemies_dead = self.seats[1].dice.is_empty() && self.seats[2].dice.is_empty();

        if player_dead {
            self.phase = Phase::MatchOver { won: false };
            self.set_banner(
                "У тебя не осталось костей — пиратская таверна победила!",
                "No dice left — the tavern pirates win this match!",
                self.theme.bad,
            );
            sfx.play(SfxKind::Crash);
        } else if enemies_dead {
            self.score += 500 + self.seats[0].dice.len() as i64 * 100;
            if self.score > self.best {
                self.best = self.score;
            }
            self.phase = Phase::MatchOver { won: true };
            self.set_banner(
                "ПОБЕДА ЗА СТОЛОМ! Все соперники обыграны!",
                "TAVERN VICTORY! You out-bluffed every rival!",
                self.theme.gold,
            );
            self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(0.0, 1.2, 0.0), 40, self.theme.gold);
            sfx.play(SfxKind::Win);
        } else {
            self.round += 1;
            let starter = if !self.seats[loser].dice.is_empty() {
                loser
            } else {
                self.next_alive(loser)
            };
            self.roll_new_round(starter, true);
            sfx.play(SfxKind::Confirm);
        }
    }

    fn run_ai_decision(&mut self, who: usize, sfx: &mut Sfx) {
        let tot = self.total_dice();
        let own_len = self.seats[who].dice.len();
        let unknown = tot.saturating_sub(own_len) as f32;
        let boldness = self.seats[who].boldness;

        if let Some(cur) = self.current_bid {
            let (ex, wi) = count_matches_slice(&self.seats[who].dice, cur.face);
            let prob = if cur.face == 1 { 1.0 / 6.0 } else { 2.0 / 6.0 };
            let expected = (ex + wi) as f32 + unknown * prob;
            let must_call = cur.qty >= tot && cur.face == 6;
            let suspicion = cur.qty as f32 - expected;
            if must_call || suspicion > boldness + self.rng.range_f32(-0.25, 0.40) {
                self.call_liar(who, sfx);
                return;
            }

            let mut best_choice: Option<(usize, u8, f32)> = None;
            for f in 1..=6u8 {
                let min_q = if f > cur.face { cur.qty } else { cur.qty + 1 };
                if min_q > tot {
                    continue;
                }
                let (e_f, w_f) = count_matches_slice(&self.seats[who].dice, f);
                let p_f = if f == 1 { 1.0 / 6.0 } else { 2.0 / 6.0 };
                let exp_f = (e_f + w_f) as f32 + unknown * p_f;
                let score = exp_f - min_q as f32 + self.rng.range_f32(-0.35, 0.35);
                if best_choice.map_or(true, |b| score > b.2) {
                    best_choice = Some((min_q, f, score));
                }
            }
            if let Some((q, f, sc)) = best_choice {
                if sc > -boldness - 0.55 {
                    self.commit_bid(who, q, f, sfx);
                    return;
                }
            }
            self.call_liar(who, sfx);
        } else {
            let mut best_f = self.rng.range_i32(2, 6) as u8;
            let mut best_c = 0usize;
            for f in 2..=6u8 {
                let (e, w) = count_matches_slice(&self.seats[who].dice, f);
                if e + w >= best_c {
                    best_c = e + w;
                    best_f = f;
                }
            }
            let qty = (best_c + (unknown / 3.0).round() as usize).clamp(1, tot.max(1));
            self.commit_bid(who, qty, best_f, sfx);
        }
    }

    fn restart_match(&mut self, sfx: &mut Sfx) {
        for s in &mut self.seats {
            s.dice = vec![1; 5];
        }
        self.round = 1;
        self.score = 0;
        self.roll_new_round(0, true);
        sfx.play(SfxKind::Confirm);
    }

    /// 32-bit/64-bit HD stitched leather dice cup rendered with `fill_poly_grad_hd` + brass trim!
    fn draw_hd_leather_cup(
        canvas: &mut PixelCanvas,
        hcx: f32,
        base_hy: f32,
        size: f32,
        shake_x: f32,
        lift_y: f32,
    ) {
        let s = size.clamp(5.0, 14.0);
        let sx = s * 2.0;
        let cx = hcx + shake_x;
        let cy = base_hy - lift_y;

        // Ground shadow on tavern wood
        let sh_scale = (1.0 - lift_y / 14.0).clamp(0.45, 1.0);
        canvas.fill_ellipse_hd(
            hcx as i32 + 2,
            base_hy as i32 + 1,
            (sx * 0.54 * sh_scale) as i32,
            2,
            rgb(10, 7, 5),
        );

        // Inverted conical leather cup body (`fill_poly_grad_hd`)
        let cup_poly = [
            (cx - sx * 0.34, cy - s * 1.12),
            (cx + sx * 0.34, cy - s * 1.12),
            (cx + sx * 0.50, cy),
            (cx - sx * 0.50, cy),
        ];
        canvas.fill_poly_grad_hd(&cup_poly, rgb(148, 86, 48), rgb(76, 42, 24), Some(HD_OUTLINE));

        // Left warm specular highlight & vertical leather stitching line
        canvas.aa_line_hd(
            cx - sx * 0.24,
            cy - s * 1.02,
            cx - sx * 0.36,
            cy - s * 0.12,
            rgb(206, 138, 86),
            0.65,
        );
        // Brass top & lower reinforcement bands
        let band_w = (sx * 0.86) as i32;
        canvas.fill_rect_grad_h_hd(
            (cx - sx * 0.43) as i32,
            (cy - s * 0.26) as i32,
            band_w,
            2,
            rgb(172, 126, 48),
            rgb(246, 212, 118),
        );
        // Cup top cap & bottom rim lip
        canvas.fill_ellipse_hd(cx as i32, (cy - s * 1.12) as i32, (sx * 0.34) as i32, 2, rgb(124, 70, 38));
        canvas.stroke_ellipse_hd(cx as i32, cy as i32, (sx * 0.50) as i32, 2, rgb(42, 22, 14));
    }

    /// 32-bit/64-bit HD Pirate Portrait (seat 1 = Captain Vorn, seat 2 = Lady Mara) — zero legacy blocks!
    fn draw_hd_pirate_portrait(
        canvas: &mut PixelCanvas,
        hcx: f32,
        hcy: f32,
        size: f32,
        is_mara: bool,
        alive: bool,
        active: bool,
    ) {
        let s = size.clamp(6.0, 14.0);
        let sx = s * 2.0;

        if active && alive {
            canvas.radial_glow_hd(hcx as i32, hcy as i32, (sx * 0.95) as i32, (s * 0.95) as i32, rgb(246, 186, 86), 0.25);
        }

        let dim = if alive { 1.0 } else { 0.42 };
        let skin = scale_rgb(rgb(232, 192, 160), dim);
        let coat_hi = scale_rgb(if is_mara { rgb(188, 52, 74) } else { rgb(56, 108, 156) }, dim);
        let coat_lo = scale_rgb(if is_mara { rgb(104, 24, 38) } else { rgb(26, 52, 82) }, dim);
        let gold = scale_rgb(GOLD_TRIM, dim);

        // Coat shoulders
        let coat = [
            (hcx - sx * 0.56, hcy + s * 0.78),
            (hcx - sx * 0.42, hcy + s * 0.30),
            (hcx + sx * 0.42, hcy + s * 0.30),
            (hcx + sx * 0.56, hcy + s * 0.78),
        ];
        canvas.fill_poly_grad_hd(&coat, coat_hi, coat_lo, Some(HD_OUTLINE));
        // Gold lapel clasp
        canvas.fill_rect_hd((hcx - 2.0) as i32, (hcy + s * 0.38) as i32, 4, 2, gold);

        // Sculpted 3D head
        let head_y = hcy - s * 0.04;
        canvas.fill_sphere_hd(
            hcx as i32,
            head_y as i32,
            s * 0.38,
            skin,
            rgb(255, 236, 214),
            scale_rgb(rgb(132, 92, 72), dim),
            Some(HD_OUTLINE),
        );

        if is_mara {
            // Sweeping dark hair + plum/crimson feathered hat + sharp emerald eyes
            let hair = [
                (hcx - sx * 0.46, head_y - s * 0.16),
                (hcx - sx * 0.52, head_y + s * 0.44),
                (hcx - sx * 0.28, head_y + s * 0.36),
            ];
            let hair_r = [
                (hcx + sx * 0.46, head_y - s * 0.16),
                (hcx + sx * 0.52, head_y + s * 0.44),
                (hcx + sx * 0.28, head_y + s * 0.36),
            ];
            canvas.fill_poly_grad_hd(&hair, scale_rgb(rgb(48, 30, 38), dim), HD_OUTLINE, None);
            canvas.fill_poly_grad_hd(&hair_r, scale_rgb(rgb(48, 30, 38), dim), HD_OUTLINE, None);

            // Wide crimson-plum adventurer hat + gold feather
            let brim = [
                (hcx - sx * 0.68, head_y - s * 0.28),
                (hcx + sx * 0.68, head_y - s * 0.28),
                (hcx + sx * 0.46, head_y - s * 0.42),
                (hcx - sx * 0.46, head_y - s * 0.42),
            ];
            let crown = [
                (hcx - sx * 0.34, head_y - s * 0.72),
                (hcx + sx * 0.34, head_y - s * 0.72),
                (hcx + sx * 0.40, head_y - s * 0.34),
                (hcx - sx * 0.40, head_y - s * 0.34),
            ];
            canvas.fill_poly_grad_hd(&crown, scale_rgb(rgb(148, 52, 108), dim), scale_rgb(rgb(74, 24, 58), dim), Some(HD_OUTLINE));
            canvas.fill_poly_grad_hd(&brim, scale_rgb(rgb(184, 54, 82), dim), scale_rgb(rgb(96, 26, 44), dim), Some(HD_OUTLINE));
            // Gold hat feather plume
            canvas.aa_line_hd(hcx + sx * 0.22, head_y - s * 0.42, hcx + sx * 0.64, head_y - s * 0.80, gold, 0.95);
            // Expressive emerald eyes
            for side in [-1.0f32, 1.0] {
                let ex = (hcx + side * sx * 0.14) as i32;
                let ey = (head_y - s * 0.04) as i32;
                canvas.fill_rect_hd(ex - 1, ey, 3, 2, scale_rgb(rgb(88, 206, 152), dim));
                canvas.set_hd(ex, ey, rgb(20, 26, 30));
            }
        } else {
            // Captain Vorn: thick sea beard + eyepatch + tricorn captain's hat + gold earring!
            let beard = [
                (hcx - sx * 0.38, head_y + s * 0.06),
                (hcx + sx * 0.38, head_y + s * 0.06),
                (hcx + sx * 0.28, head_y + s * 0.46),
                (hcx, head_y + s * 0.56),
                (hcx - sx * 0.28, head_y + s * 0.46),
            ];
            canvas.fill_poly_grad_hd(&beard, scale_rgb(rgb(112, 72, 46), dim), scale_rgb(rgb(54, 34, 22), dim), Some(HD_OUTLINE));

            // Tricorn Captain Hat with gold piping
            let hat = [
                (hcx - sx * 0.66, head_y - s * 0.26),
                (hcx - sx * 0.34, head_y - s * 0.72),
                (hcx, head_y - s * 0.56),
                (hcx + sx * 0.34, head_y - s * 0.72),
                (hcx + sx * 0.66, head_y - s * 0.26),
            ];
            canvas.fill_poly_grad_hd(&hat, scale_rgb(rgb(58, 44, 38), dim), scale_rgb(rgb(26, 20, 18), dim), Some(HD_OUTLINE));
            canvas.line_hd((hcx - sx * 0.54) as i32, (head_y - s * 0.28) as i32, (hcx + sx * 0.54) as i32, (head_y - s * 0.28) as i32, gold);

            // Black pirate eye patch on left eye + strap + sharp right eye
            let ey = (head_y - s * 0.05) as i32;
            canvas.line_hd((hcx - sx * 0.32) as i32, (head_y - s * 0.22) as i32, (hcx + sx * 0.26) as i32, ey + 1, HD_OUTLINE);
            canvas.fill_rect_hd((hcx - sx * 0.22) as i32, ey - 1, 5, 3, HD_OUTLINE);
            let rex = (hcx + sx * 0.14) as i32;
            canvas.fill_rect_hd(rex - 1, ey, 3, 2, rgb(244, 240, 232));
            canvas.set_hd(rex, ey, rgb(20, 24, 32));
            // Gold earring
            canvas.fill_circle_hd((hcx - sx * 0.40) as i32, (head_y + s * 0.08) as i32, 1, gold);
        }
    }
}

impl Game for LiarsDiceGame {
    fn title(&self) -> &str {
        "Liar's Dice // Перудо"
    }

    fn resize(&mut self, w: usize, h: usize) {
        self.w = w;
        self.h = h;
    }

    fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
    }

    fn set_lang(&mut self, lang: Lang) {
        self.lang = lang;
    }

    fn supports_ascii_3d(&self) -> bool {
        true
    }

    fn on_hit(&mut self, action: HitAction, sfx: &mut Sfx) {
        match action {
            HitAction::Key(k) => self.on_key(k, sfx),
            HitAction::Custom(id) => {
                if self.show_help {
                    return;
                }
                if !self.started {
                    self.started = true;
                    self.played = true;
                }
                self.played = true;
                match id {
                    1..=6 => self.on_key(Key::Digit(id as u8), sfx),
                    10 => self.on_key(Key::Down, sfx),
                    11 => self.on_key(Key::Up, sfx),
                    _ => {}
                }
            }
            HitAction::Cell(_, _) => {}
        }
    }

    fn on_key(&mut self, key: Key, sfx: &mut Sfx) {
        match key {
            Key::ZoomIn => {
                self.zoom.zoom_in();
                return;
            }
            Key::ZoomOut => {
                self.zoom.zoom_out();
                return;
            }
            _ => {}
        }
        if self.show_help {
            if matches!(key, Key::Help | Key::Space | Key::Enter | Key::Esc) {
                self.show_help = false;
                sfx.play(SfxKind::Select);
            }
            return;
        }
        if key == Key::Help {
            self.show_help = true;
            sfx.play(SfxKind::Select);
            return;
        }
        if !self.started {
            if matches!(key, Key::Space | Key::Enter) {
                self.started = true;
                self.played = true;
                sfx.play(SfxKind::Confirm);
            }
            return;
        }

        self.played = true;
        if key == Key::Restart {
            self.restart_match(sfx);
            return;
        }

        match self.phase {
            Phase::MatchOver { .. } => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.restart_match(sfx);
                }
            }
            Phase::Reveal { loser, .. } => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.finish_reveal(loser, sfx);
                }
            }
            Phase::PlayerTurn => match key {
                Key::Left => {
                    self.draft_face = if self.draft_face <= 1 { 6 } else { self.draft_face - 1 };
                    sfx.play(SfxKind::Select);
                }
                Key::Right => {
                    self.draft_face = if self.draft_face >= 6 { 1 } else { self.draft_face + 1 };
                    sfx.play(SfxKind::Select);
                }
                Key::Up => {
                    let tot = self.total_dice().max(1);
                    self.draft_qty = (self.draft_qty + 1).min(tot);
                    sfx.play(SfxKind::Select);
                }
                Key::Down => {
                    self.draft_qty = self.draft_qty.saturating_sub(1).max(1);
                    sfx.play(SfxKind::Select);
                }
                Key::Digit(d) if (1..=6).contains(&d) => {
                    self.draft_face = d;
                    sfx.play(SfxKind::Select);
                }
                Key::Space | Key::Enter => {
                    if self.is_valid_raise(self.draft_qty, self.draft_face) {
                        self.commit_bid(0, self.draft_qty, self.draft_face, sfx);
                    } else if self.current_bid.is_some() {
                        self.prepare_player_draft();
                        let g = die_glyph(self.draft_face);
                        self.set_banner(
                            format!("Ставка должна быть выше текущей! Предлагаю: {}× {}", self.draft_qty, g),
                            format!("Bid must beat current bid! Suggested: {}× {}", self.draft_qty, g),
                            self.theme.warn,
                        );
                        sfx.play(SfxKind::Hit);
                    }
                }
                Key::Alt => {
                    if self.current_bid.is_some() {
                        self.call_liar(0, sfx);
                    }
                }
                _ => {}
            },
            Phase::Rolling { .. } | Phase::AiThink { .. } => {}
        }
    }

    fn step(&mut self, dt: f32, sfx: &mut Sfx) {
        self.t += dt;
        self.zoom.step(dt);
        self.particles.step(dt);
        self.particles3d.step(dt);
        self.popups.step(dt);

        let mut next_enter = false;
        let mut next_ai: Option<usize> = None;
        match &mut self.phase {
            Phase::Rolling { t } => {
                *t += dt;
                if *t >= 0.56 {
                    next_enter = true;
                }
            }
            Phase::AiThink { who, t } => {
                *t += dt;
                if *t >= 0.85 {
                    next_ai = Some(*who);
                }
            }
            Phase::Reveal { reveal_t, .. } => {
                *reveal_t = (*reveal_t + dt).min(10.0);
            }
            _ => {}
        }
        if next_enter {
            self.enter_turn();
        } else if let Some(idx) = next_ai {
            self.run_ai_decision(idx, sfx);
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let w = canvas.w;
        let h = canvas.h;
        let th = &self.theme;
        let pulse = 0.5 + 0.5 * (self.t * 5.2).sin();

        // Atmospheric dark oak pirate tavern table
        draw_signature_table(
            canvas,
            th,
            rgb(52, 34, 22),
            rgb(20, 12, 8),
            WOOD_RAIL,
        );

        // Warm flickering corner candlelight glow on tavern oak
        let flicker = 0.88 + 0.12 * (self.t * 9.0).sin();
        canvas.radial_glow_hd(24, 14, 48, 22, rgb(252, 166, 72), 0.14 * flicker);
        canvas.radial_glow_hd(canvas.hdw as i32 - 24, 14, 48, 22, rgb(252, 166, 72), 0.14 * flicker);

        let stats = [
            ("РАУНД:", format!("{}", self.round), th.accent2),
            ("ТВОИ КОСТИ:", format!("{} / 5", self.seats[0].dice.len()), th.gold),
            ("ВСЕГО НА СТОЛЕ:", format!("{}", self.total_dice()), th.text),
            ("СЧЁТ:", fmt_num(self.score), th.good),
        ];
        draw_top_stats(canvas, th, "LIAR'S DICE // ПЕРУДО", &stats, None);

        draw_turn_banner(canvas, th, 2, &self.banner, self.banner_col);

        let (stage_top, stage_bot) = stage_bounds(h);
        let stage_h = stage_bot - stage_top;

        let table_w = w.saturating_sub(8).clamp(58, 236);
        let tx0 = (w.saturating_sub(table_w)) / 2;

        let (revealed_face, reveal_prog) = match self.phase {
            Phase::Reveal { bid, reveal_t, .. } => (Some(bid.face), (reveal_t / 0.55).clamp(0.0, 1.0)),
            _ => (None, 0.0),
        };
        let is_reveal = matches!(self.phase, Phase::Reveal { .. });
        let rolling_shake = if let Phase::Rolling { t } = self.phase {
            (t * 42.0).sin() * 4.5
        } else {
            0.0
        };

        // --- 1. TOP OPPONENT CARDS (HD Portraits + Leather Dice Cups + Dramatic Reveal!) ---
        let opp_h = if stage_h >= 40 {
            15
        } else if stage_h >= 28 {
            10
        } else if stage_h >= 20 {
            7
        } else {
            4
        };
        let mid_h = if stage_h >= 40 {
            10
        } else if stage_h >= 28 {
            7
        } else if stage_h >= 20 {
            5
        } else {
            4
        };
        let gap_v = if stage_h >= 22 { 1 } else { 0 };
        let opp_gap = 2usize;
        let opp_w = (table_w.saturating_sub(opp_gap)) / 2;

        for slot in 0..2 {
            let seat_idx = slot + 1;
            let seat = &self.seats[seat_idx];
            let ox = tx0 + slot * (opp_w + opp_gap);
            let alive = !seat.dice.is_empty();
            let active_ai = matches!(self.phase, Phase::AiThink { who, .. } if who == seat_idx);
            let is_loser = matches!(self.phase, Phase::Reveal { loser, .. } if loser == seat_idx);

            let bg = if !alive {
                scale_rgb(th.panel, 0.65)
            } else if is_loser {
                lerp_rgb(th.panel, th.bad, 0.24 + 0.08 * pulse)
            } else if active_ai {
                lerp_rgb(th.panel, th.gold, 0.16)
            } else {
                lerp_rgb(rgb(36, 24, 18), th.panel, 0.50)
            };
            let bdr = if is_loser {
                th.bad
            } else if active_ai {
                th.gold
            } else if alive {
                scale_rgb(GOLD_TRIM, 0.72)
            } else {
                scale_rgb(th.border, 0.45)
            };

            let title = format!("{} · {}", seat.name, seat.style);
            if active_ai || is_loser {
                canvas.draw_focus_panel(ox, stage_top, opp_w, opp_h, bg, bdr);
                canvas.put_text_clipped(
                    ox + 2,
                    stage_top,
                    opp_w.saturating_sub(4),
                    &format!(" {} ", title),
                    if is_loser { th.bad } else { th.gold },
                    Some(bg),
                    true,
                );
            } else {
                canvas.draw_panel(
                    ox,
                    stage_top,
                    opp_w,
                    opp_h,
                    bg,
                    bdr,
                    Some((&title, if alive { th.gold } else { th.muted })),
                    false,
                );
            }

            // 32-bit/64-bit HD Pirate Portrait on left of opponent card!
            let mut info_x = ox + 2;
            if opp_h >= 7 && opp_w >= 30 {
                let p_size = ((opp_h as f32) * 0.85).clamp(6.0, 12.0);
                let p_cells = (p_size * 1.4).round() as usize + 3;
                let pcx = ((ox + 2 + p_cells / 2) * 2) as f32;
                let pcy = ((stage_top + opp_h / 2) * 2 + 1) as f32;
                Self::draw_hd_pirate_portrait(
                    canvas,
                    pcx,
                    pcy,
                    p_size,
                    seat_idx == 2,
                    alive,
                    active_ai,
                );
                info_x = ox + p_cells + 3;
            }

            let rem_w = (ox + opp_w - 2).saturating_sub(info_x);

            if is_reveal && alive {
                // Dramatic cup-lift reveal: opponent's HD dice emerge with glowing matching & wild 1s halos!
                if opp_h >= 6 {
                    let n = seat.dice.len();
                    let die_sz = (((opp_h as i32 - 3) * 2).min((rem_w as i32 - 4) / n.max(1) as i32)).clamp(7, 13);
                    let step = (die_sz + 2).min((rem_w as i32) / n.max(1) as i32);
                    let start_x = info_x as i32 + die_sz / 2 + 1;
                    let dy = ((stage_top + opp_h / 2) * 2 + 1) as i32;
                    let show_dice = reveal_prog >= 0.25;
                    for (di, &val) in seat.dice.iter().enumerate() {
                        let dcx = start_x + di as i32 * step;
                        if show_dice {
                            let is_exact = revealed_face == Some(val);
                            let is_wild = revealed_face.is_some_and(|f| die_is_wild_match(val, f));
                            if is_exact {
                                canvas.radial_glow_hd(
                                    dcx * 2 + 1,
                                    dy,
                                    die_sz + 6,
                                    die_sz / 2 + 4,
                                    rgb(252, 214, 92),
                                    0.38 + 0.16 * pulse,
                                );
                            } else if is_wild {
                                canvas.radial_glow_hd(
                                    dcx * 2 + 1,
                                    dy,
                                    die_sz + 6,
                                    die_sz / 2 + 4,
                                    rgb(96, 226, 248),
                                    0.42 + 0.16 * pulse,
                                );
                            }
                            draw_die_px(canvas, dcx, dy, die_sz, val, is_exact || is_wild, false);
                            if is_wild && opp_h >= 9 {
                                canvas.put_pill(
                                    (dcx as usize).saturating_sub(2),
                                    (stage_top + opp_h - 2).min(h - 1),
                                    "★1",
                                    th.bg,
                                    rgb(96, 226, 248),
                                    true,
                                );
                            }
                        }
                    }
                    // Lifting leather cup rising out of frame during reveal animation
                    if reveal_prog < 0.95 {
                        let lift = reveal_prog * 14.0;
                        let cup_x = ((info_x + rem_w / 2) * 2) as f32;
                        let cup_y = ((stage_top + opp_h - 2) * 2) as f32;
                        Self::draw_hd_leather_cup(canvas, cup_x, cup_y, 7.5, 0.0, lift);
                    }
                } else {
                    let mut dx = info_x;
                    for &val in &seat.dice {
                        let hit = revealed_face.is_some_and(|f| die_matches(val, f));
                        let wild = revealed_face.is_some_and(|f| die_is_wild_match(val, f));
                        let lbl = if wild {
                            "⚀★".into()
                        } else {
                            format!("{}({})", die_glyph(val), val)
                        };
                        let used = canvas.put_pill(
                            dx,
                            stage_top + 1,
                            &lbl,
                            if hit { th.bg } else { th.text },
                            if wild { rgb(96, 226, 248) } else if hit { th.gold } else { th.panel },
                            hit,
                        );
                        dx += used + 1;
                        if dx + 6 >= ox + opp_w {
                            break;
                        }
                    }
                }
            } else {
                // Stitched HD leather dice cup icon + remaining die count + speech bubble!
                let mut text_x = info_x;
                if alive && opp_h >= 7 && rem_w >= 18 {
                    let cup_hcx = ((info_x + 5) * 2) as f32;
                    let cup_base_y = ((stage_top + opp_h - 2) * 2) as f32;
                    let cup_sz = ((opp_h as f32) * 0.72).clamp(5.5, 9.5);
                    Self::draw_hd_leather_cup(canvas, cup_hcx, cup_base_y, cup_sz, rolling_shake, 0.0);
                    text_x = info_x + 12;
                }
                let text_w = (ox + opp_w - 2).saturating_sub(text_x);

                let cups_r = if opp_h <= 5 { stage_top + 1 } else { stage_top + 2 };
                let cups = if alive {
                    format!("Кости: {} ({} шт.)", "● ".repeat(seat.dice.len()).trim(), seat.dice.len())
                } else {
                    "ВЫБЫЛ ИЗ ИГРЫ".into()
                };
                canvas.put_text_clipped(
                    text_x,
                    cups_r,
                    text_w,
                    &cups,
                    if alive { th.gold } else { th.muted },
                    Some(bg),
                    true,
                );

                let sp_row = (stage_top + opp_h.saturating_sub(2)).min(stage_top + opp_h - 1);
                if sp_row > cups_r {
                    canvas.put_text_clipped(
                        text_x,
                        sp_row,
                        text_w,
                        &format!("«{}»", seat.speech),
                        if active_ai { th.text } else { th.muted },
                        Some(bg),
                        active_ai,
                    );
                }
            }
        }

        // --- 2. MIDDLE LIVE CURRENT BID & RUSSIAN BID BUILDER ---
        let mid_top = stage_top + opp_h + gap_v;
        let mid_bg = lerp_rgb(rgb(34, 23, 17), th.panel, 0.48);
        let mid_bdr = if is_reveal { th.good } else { GOLD_TRIM };
        canvas.draw_panel(tx0, mid_top, table_w, mid_h, mid_bg, mid_bdr, None, is_reveal);

        match self.phase {
            Phase::Reveal {
                bid,
                challenger,
                exact_cnt,
                wild_cnt,
                loser,
                ..
            } => {
                let actual = exact_cnt + wild_cnt;
                let line1 = format!(
                    "{} крикнул «НЕ ВЕРЮ!» ставке {} ({}× {})",
                    self.seats[challenger].name,
                    self.seats[bid.by].name,
                    bid.qty,
                    die_glyph(bid.face)
                );
                let breakdown = if wild_cnt > 0 {
                    format!(
                        "НА СТОЛЕ: {}× {} + {}× ⚀(джокер) = {}  ·  {} теряет 1 кость!",
                        exact_cnt,
                        die_glyph(bid.face),
                        wild_cnt,
                        actual,
                        self.seats[loser].name
                    )
                } else {
                    format!(
                        "НА СТОЛЕ: {}× {}  ·  {} теряет 1 кость!",
                        actual,
                        die_glyph(bid.face),
                        self.seats[loser].name
                    )
                };
                canvas.put_text_centered(tx0 + 2, table_w - 4, mid_top + 1, &line1, th.text, Some(mid_bg), true);
                canvas.put_text_centered(
                    tx0 + 2,
                    table_w - 4,
                    (mid_top + mid_h / 2 + 1).min(mid_top + mid_h - 2),
                    &breakdown,
                    if loser == 0 { th.bad } else { th.good },
                    Some(mid_bg),
                    true,
                );
            }
            _ => {
                let cur_line = match self.current_bid {
                    Some(b) => format!(
                        "ТЕКУЩАЯ СТАВКА: {}× {}  (от: {})  ·  [↑/↓] Поднять  ·  [Space] Сказать  ·  [X] НЕ ВЕРЮ!",
                        b.qty,
                        die_glyph(b.face),
                        self.seats[b.by].name
                    ),
                    None => format!(
                        "СТОЛ ОТКРЫТ ({} костей) · ⚀ = ДЖОКЕР для ⚁–⚅! Сделай первую ставку!",
                        self.total_dice()
                    ),
                };

                if mid_h >= 8 && table_w >= 86 {
                    if let Some(b) = self.current_bid {
                        let big_s = format!("{} × {}", b.qty, b.face);
                        draw_big_centered(
                            canvas,
                            (tx0 + table_w / 2) as i32,
                            ((mid_top + 1) * 2) as i32,
                            &big_s,
                            1,
                            1,
                            th.gold,
                            scale_rgb(th.gold, 0.72),
                            true,
                        );
                    }
                    canvas.put_text_centered(
                        tx0 + 2,
                        table_w - 4,
                        mid_top + mid_h - 4,
                        &cur_line,
                        th.gold,
                        Some(mid_bg),
                        true,
                    );
                } else {
                    canvas.put_text_centered(
                        tx0 + 2,
                        table_w - 4,
                        mid_top + 1,
                        &cur_line,
                        th.gold,
                        Some(mid_bg),
                        true,
                    );
                }

                if matches!(self.phase, Phase::PlayerTurn) && mid_h >= 4 {
                    let valid = self.is_valid_raise(self.draft_qty, self.draft_face);
                    let draft_s = format!(
                        "ТВОЙ ВЫБОР:  [↑/↓] {}  ×  [←/→] {} ({})   {}   (⚀ = джокер)",
                        self.draft_qty,
                        die_glyph(self.draft_face),
                        self.draft_face,
                        if valid { "✓ СКАЗАТЬ [Space]" } else { "✗ НУЖНО ВЫШЕ" }
                    );
                    canvas.put_text_centered(
                        tx0 + 2,
                        table_w - 4,
                        mid_top + mid_h - 2,
                        &draft_s,
                        if valid { th.good } else { th.bad },
                        Some(mid_bg),
                        true,
                    );
                }
            }
        }

        // --- 3. BOTTOM STAGE: PLAYER'S 5 GLEAMING HD 3D DICE + LEATHER CUP ---
        let bot_top = mid_top + mid_h + gap_v;
        let bot_h = stage_bot.saturating_sub(bot_top).max(4);
        let my_dice = &self.seats[0].dice;
        let focus_face = match self.phase {
            Phase::Reveal { bid, .. } => bid.face,
            Phase::PlayerTurn => self.draft_face,
            _ => self.current_bid.map(|b| b.face).unwrap_or(self.draft_face),
        };
        let (my_ex, my_wi) = count_matches_slice(my_dice, focus_face);
        let tray_title = if my_wi > 0 {
            format!(
                "ТВОИ КОСТИ ({} шт.) · Подходят к {}: {} ({} + {} джокер ⚀)",
                my_dice.len(),
                die_glyph(focus_face),
                my_ex + my_wi,
                my_ex,
                my_wi
            )
        } else {
            format!(
                "ТВОИ КОСТИ ({} шт.) · Подходят к {}: {}",
                my_dice.len(),
                die_glyph(focus_face),
                my_ex
            )
        };
        let tray_bg = lerp_rgb(rgb(54, 36, 24), th.bg2, 0.24);
        canvas.draw_panel(
            tx0,
            bot_top,
            table_w,
            bot_h,
            tray_bg,
            GOLD_TRIM,
            Some((&tray_title, th.gold)),
            false,
        );

        // Decorative player leather cup parked on far-left of wooden tray when roomy
        if table_w >= 88 && bot_h >= 7 {
            let cup_sz = ((bot_h as f32) * 0.75).clamp(6.0, 10.5);
            Self::draw_hd_leather_cup(
                canvas,
                ((tx0 + 9) * 2) as f32,
                ((bot_top + bot_h - 2) * 2) as f32,
                cup_sz,
                rolling_shake,
                0.0,
            );
        }

        let n = my_dice.len().max(1);
        let bot_ph = (bot_h.saturating_sub(2) * 2) as i32;
        let die_size = ((bot_ph as f32 * 0.64).round() as i32)
            .min(((table_w as i32 - 22) / n as i32 - 3).max(8))
            .clamp(9, 19);
        let spacing = (die_size + (table_w as i32 / 18).clamp(4, 12))
            .min((table_w as i32 - 14) / n as i32);
        let total_span = spacing * (n as i32 - 1);
        let start_cx = (tx0 + table_w / 2) as i32 - total_span / 2;
        let die_cy = ((bot_top + 1) * 2) as i32 + bot_ph / 2;
        let rolling_now = matches!(self.phase, Phase::Rolling { .. });

        for (i, &val) in my_dice.iter().enumerate() {
            let cx = start_cx + i as i32 * spacing;
            let (dy, disp_v) = if let Phase::Rolling { t } = self.phase {
                let p = (t / 0.56).clamp(0.0, 1.0);
                let hop = ((p * PI * 3.0 + i as f32).sin().abs() * 5.0 * (1.0 - p)).round() as i32;
                (die_cy - hop, (((self.t * 25.0) as u8 + i as u8) % 6) + 1)
            } else {
                (die_cy, val)
            };
            let is_exact = !rolling_now && val == focus_face;
            let is_wild = !rolling_now && die_is_wild_match(val, focus_face);
            if is_exact {
                canvas.radial_glow_hd(
                    cx * 2 + 1,
                    dy,
                    die_size + 6,
                    die_size / 2 + 4,
                    rgb(252, 214, 92),
                    0.26 + 0.14 * pulse,
                );
            } else if is_wild {
                canvas.radial_glow_hd(
                    cx * 2 + 1,
                    dy,
                    die_size + 6,
                    die_size / 2 + 4,
                    rgb(96, 226, 248),
                    0.32 + 0.14 * pulse,
                );
            }
            draw_die_px(canvas, cx, dy, die_size, disp_v, is_exact || is_wild, rolling_now);
            if is_wild && bot_h >= 7 {
                let tag_r = (((dy + die_size / 2 + 2) / 2) as usize).min(bot_top + bot_h - 2);
                canvas.put_pill(
                    (cx as usize).saturating_sub(4),
                    tag_r,
                    "★ДЖОКЕР",
                    th.bg,
                    rgb(96, 226, 248),
                    true,
                );
            }
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        // Action Buttons (honest keys matching term.rs!)
        let compact = w < 100;
        match self.phase {
            Phase::PlayerTurn => {
                let mut btns: Vec<ActionBtn<'_>> = Vec::with_capacity(4);
                btns.push(ActionBtn::normal("←/→", "Номинал", th.accent2));
                btns.push(ActionBtn::normal("↑/↓", "Кол-во", th.accent));
                btns.push(ActionBtn::primary(
                    "Space",
                    if self.current_bid.is_some() { "Сказать" } else { "Поставить" },
                    th.good,
                ));
                if self.current_bid.is_some() {
                    btns.push(ActionBtn::primary(
                        "X",
                        if compact { "НЕ ВЕРЮ!" } else { "НЕ ВЕРЮ! (Вскрыть)" },
                        th.bad,
                    ));
                }
                draw_action_buttons(canvas, th, &btns);
            }
            Phase::Reveal { .. } => {
                let btns = [ActionBtn::primary("Space", "Следующий раунд", th.gold)];
                draw_action_buttons(canvas, th, &btns);
            }
            Phase::MatchOver { .. } => {
                let btns = [ActionBtn::primary("Space", "Новая партия", th.good)];
                draw_action_buttons(canvas, th, &btns);
            }
            Phase::AiThink { .. } | Phase::Rolling { .. } => {
                let btns = [ActionBtn::disabled("...", "Ход соперника...", th.muted)];
                draw_action_buttons(canvas, th, &btns);
            }
        }

        if let Phase::MatchOver { won } = self.phase {
            draw_gameover_card(
                canvas,
                th,
                if won { "ПОБЕДА В ТАВЕРНЕ!" } else { "КОСТИ ЗАКОНЧИЛИСЬ" },
                if won {
                    "Ты перехитрил Капитана Ворна и Леди Мару!"
                } else {
                    "Соперники поймали тебя на блефе — последняя кость потеряна."
                },
                "Подсказка: единицы (⚀) — ДЖОКЕРЫ, поэтому каждого номинала ⚁–⚅ на столе ~ 1/3 от всех костей!",
                &format!("Счёт: {}  ·  Рекорд: {}", fmt_num(self.score), fmt_num(self.best)),
                won,
                None,
                self.t,
            );
        }

        if !self.started {
            draw_start_card(
                canvas,
                th,
                "LIAR'S DICE // ПЕРУДО",
                "Пиратский блеф на костях в таверне против Капитана Ворна и Леди Мары!",
                &[
                    ("СТАВКА", th.gold, "Назови, сколько костей нужного номинала на ВСЁМ столе"),
                    ("⚀ ДЖОКЕР", rgb(96, 226, 248), "Единицы считаются за любую грань ⚁–⚅ при вскрытии!"),
                    ("НЕ ВЕРЮ!", th.bad, "Жми [X] если соперник блефует — поднимаем кожаные стаканы!"),
                ],
                &[
                    ("← / → / 1-6", "Выбор номинала кости (⚀–⚅)"),
                    ("↑ / ↓", "Количество костей на всём столе"),
                    ("Space / Enter", "Сказать / поднять ставку"),
                    ("X / C", "Крикнуть «НЕ ВЕРЮ!» и вскрыть стаканы"),
                ],
                self.t,
            );
        } else if self.show_help {
            draw_help_card(
                canvas,
                th,
                "ПРАВИЛА: LIAR'S DICE (ПЕРУДО)",
                &[
                    "У каждого игрока по 5 костей под кожаным стаканом (ты видишь только свои).",
                    "Единицы (⚀) — ДЖОКЕРЫ: при ставке на ⚁–⚅ они прибавляются к совпадениям!",
                    "Новая ставка должна быть выше по количеству ИЛИ выше по номиналу.",
                    "Если думаешь, что ставка завышена — нажми [X] «НЕ ВЕРЮ!».",
                    "Все стаканы поднимаются: совпало ≥ ставки — кость теряет проверяющий; иначе блефующий!",
                    "Останься последним игроком с костями чтобы выиграть партию!",
                ],
            );
        }
    }

    fn render_scene(&self, scene: &mut AsciiScene) {
        let th = self.theme;
        let lang = self.lang;
        let flicker = 0.88 + 0.12 * (self.t * 9.0).sin();

        // Candlelit wooden pirate tavern 3D tabletop
        Table3D::setup(
            scene,
            th,
            rgb(96, 62, 36),
            rgb(58, 34, 20),
            rgb(252, 184, 92),
            11,
            6,
        );
        scene.camera.zoom = self.zoom.current;
        scene.camera.target = Vec3::new(0.0, 0.25, 0.35);
        scene.light_rig.key_dir = Vec3::new(-0.55, 0.72, 0.42).normalize();
        scene.light_rig.shadow_tint = rgb(78, 42, 32);

        // Twin flickering tavern candles flanking the back rail
        for &cx in &[-5.35f32, 5.35] {
            let candle_pos = Vec3::new(cx, 0.45, -2.35);
            let candle = mesh_box(0.36, 0.85, 0.36, 2, rgb(238, 224, 188), MaterialRamp::Cloth, 0.16);
            scene.add_shadow(ShadowCaster { pos: Vec3::new(cx, 0.0, -2.35), radius: 0.42, height: 1.15 });
            scene.emit_mesh(&candle, candle_pos, 0.0, 1.0, 0.72, None);
            let flame_pos = Vec3::new(cx, 1.02, -2.35);
            scene.add_light(PointLight {
                pos: flame_pos,
                color: rgb(255, 174, 72),
                radius: 6.8,
                intensity: 1.35 * flicker,
            });
            scene.emit_world_glow(flame_pos, 1.85, rgb(255, 168, 68), 0.28 * flicker);
        }

        let (revealed_face, reveal_prog) = match self.phase {
            Phase::Reveal { bid, reveal_t, .. } => (Some(bid.face), (reveal_t / 0.55).clamp(0.0, 1.0)),
            _ => (None, 0.0),
        };
        let is_reveal = matches!(self.phase, Phase::Reveal { .. });
        let roll_shake = if let Phase::Rolling { t } = self.phase {
            (t * 42.0).sin() * 0.28
        } else {
            0.0
        };

        // Opponent leather dice cups (Captain Vorn left, Lady Mara right) + dramatic cup lift on Reveal!
        let cup_defs = [
            (1usize, -3.05f32, -1.35f32, rgb(124, 76, 46)),
            (2usize, 3.05f32, -1.35f32, rgb(148, 66, 74)),
        ];
        for &(seat_i, cx, cz, cup_col) in &cup_defs {
            let seat = &self.seats[seat_i];
            if seat.dice.is_empty() {
                continue;
            }
            let lift = if is_reveal { reveal_prog * 2.15 } else { 0.0 };
            let cup_pos = Vec3::new(cx + roll_shake, lift, cz);
            scene.add_shadow(ShadowCaster {
                pos: Vec3::new(cx, 0.0, cz),
                radius: (1.05 - lift * 0.14).clamp(0.55, 1.1),
                height: 1.85 + lift * 0.5,
            });
            let cup_mesh = mesh_leather_cup(cup_col, GOLD_TRIM);
            scene.emit_mesh(&cup_mesh, cup_pos, 0.0, 1.0, 0.78, None);

            // Highlight active AI speaker's cup with warm amber rim glow
            if matches!(self.phase, Phase::AiThink { who, .. } if who == seat_i) {
                scene.emit_world_glow(Vec3::new(cx, 0.9, cz), 1.7, th.gold, 0.25);
            }

            // During Reveal, display opponent's dice arrayed cleanly beneath the lifted cup!
            if is_reveal {
                let n = seat.dice.len();
                let span = (n.saturating_sub(1) as f32) * 0.85;
                for (di, &val) in seat.dice.iter().enumerate() {
                    let dx = cx - span * 0.5 + di as f32 * 0.85;
                    let dz = cz + 0.15;
                    let matched = revealed_face.map_or(false, |f| die_matches(val, f));
                    let wild = revealed_face.map_or(false, |f| die_is_wild_match(val, f));
                    let body = if wild {
                        rgb(122, 232, 248)
                    } else if matched {
                        rgb(164, 242, 182)
                    } else {
                        rgb(214, 206, 194)
                    };
                    let pip = if wild || matched { rgb(34, 40, 56) } else { rgb(98, 48, 52) };
                    let dp = Vec3::new(dx, 0.38, dz);
                    if matched {
                        scene.emit_world_glow(dp, 0.95, body, 0.28);
                    }
                    let dmesh = mesh_compact_die(val, body, pip);
                    scene.emit_mesh(&dmesh, dp, 0.0, 0.95, 0.72, None);
                }
            }
        }

        // Player's foreground 3D `mesh_die` array (up to 5 gleaming shaded dice with cast shadows!)
        let my_dice = &self.seats[0].dice;
        let my_n = my_dice.len();
        let my_span = (my_n.saturating_sub(1) as f32) * 1.55;
        let check_face = revealed_face.or_else(|| self.current_bid.map(|b| b.face));
        for (i, &val) in my_dice.iter().enumerate() {
            let dx = -my_span * 0.5 + i as f32 * 1.55;
            let hop = if let Phase::Rolling { t } = self.phase {
                let p = (t / 0.56).clamp(0.0, 1.0);
                (p * PI * 3.0 + i as f32 * 0.9).sin().abs() * 1.35 * (1.0 - p)
            } else {
                0.0
            };
            let dp = Vec3::new(dx, 0.48 + hop, 1.35);
            let (rx, ry, rz) = if let Phase::Rolling { t } = self.phase {
                let p = 1.0 - (t / 0.56).clamp(0.0, 1.0);
                (p * 12.0 + i as f32, p * 14.0, p * 9.0)
            } else {
                (0.0, ((i as f32 - 2.0) * 0.12), 0.0)
            };
            let is_wild = val == 1;
            let is_match = check_face.map_or(false, |f| die_matches(val, f));
            let body = if is_wild {
                rgb(198, 244, 255)
            } else if is_match {
                rgb(255, 246, 206)
            } else {
                rgb(244, 236, 220)
            };
            let pip = if is_wild { rgb(46, 148, 224) } else { rgb(198, 52, 64) };
            scene.add_shadow(ShadowCaster {
                pos: Vec3::new(dx, 0.0, 1.35),
                radius: (0.68 - hop * 0.12).clamp(0.34, 0.72),
                height: 1.0 + hop * 0.4,
            });
            if is_wild || is_match {
                scene.emit_world_glow(dp, 1.15, if is_wild { rgb(98, 218, 248) } else { th.gold }, 0.22);
            }
            let dmesh = mesh_die(val, rx, ry, rz, body, pip);
            scene.emit_mesh(&dmesh, dp, 0.0, 1.08, 0.76, None);
        }

        self.particles3d.render(scene);

        // --- CRISP BILINGUAL HUD & CLICKABLE HIT REGIONS ---
        CardHud::top_bar(
            scene,
            th,
            "LIAR'S DICE // ПЕРУДО",
            format!(
                "{} #{}  ·  {}: {}/5  ·  {}: {}",
                tr(lang, "РАУНД", "ROUND"),
                self.round,
                tr(lang, "КОСТИ", "YOUR DICE"),
                self.seats[0].dice.len(),
                tr(lang, "ВСЕГО", "TABLE DICE"),
                self.total_dice()
            ),
            format!("{}: {}  ·  {}: {}", tr(lang, "СЧЁТ", "SCORE"), fmt_num(self.score), tr(lang, "РЕК", "BEST"), fmt_num(self.best)),
        );
        hud_banner(scene, th, self.banner_text(), self.banner_col);

        // Opponent HUD cards (top-left & top-right, clear of center)
        for &(seat_i, bx) in &[(1usize, 0.015f32), (2usize, 0.705f32)] {
            let s = &self.seats[seat_i];
            let active = matches!(self.phase, Phase::AiThink { who, .. } if who == seat_i);
            scene.hud_box(HudBox {
                x: bx,
                y: 0.138,
                w: 0.28,
                h: 0.092,
                bg: th.panel,
                border: Some(if active { th.gold } else { th.border }),
                alpha: 0.88,
                radius: 6.0,
            });
            scene.hud_text(HudText {
                x: bx + 0.014,
                y: 0.165,
                text: format!("{} · {} {}", s.seat_name(lang), s.dice.len(), tr(lang, "шт.", "dice")),
                color: if s.dice.is_empty() { th.muted } else { th.gold },
                size: 13.0,
                bold: true,
                align: HudAlign::Left,
            });
            scene.hud_text(HudText {
                x: bx + 0.014,
                y: 0.205,
                text: s.seat_speech(lang).to_string(),
                color: th.text,
                size: 12.0,
                bold: false,
                align: HudAlign::Left,
            });
        }

        // Center Current Bid medallion
        if let Some(b) = self.current_bid {
            scene.hud_box(HudBox {
                x: 0.355,
                y: 0.138,
                w: 0.29,
                h: 0.072,
                bg: scale_rgb(th.gold, 0.24),
                border: Some(th.gold),
                alpha: 0.92,
                radius: 6.0,
            });
            scene.hud_text(HudText {
                x: 0.50,
                y: 0.174,
                text: format!(
                    "{}: {}× {} ({})",
                    tr(lang, "СТАВКА", "BID"),
                    b.qty,
                    die_glyph(b.face),
                    self.seats[b.by].seat_name(lang)
                ),
                color: rgb(255, 248, 224),
                size: 14.0,
                bold: true,
                align: HudAlign::Center,
            });
        }

        // Bottom clickable controls (y = 0.735..0.96)
        match self.phase {
            Phase::PlayerTurn => {
                // Row 1 (y = 0.735): Face selector 1..6 (`⚀..⚅`)
                let fw = 0.155;
                for f in 1..=6u8 {
                    let lbl = if f == 1 {
                        format!("{} 1 {}", die_glyph(f), tr(lang, "ДЖОК", "WILD"))
                    } else {
                        format!("{} {}", die_glyph(f), f)
                    };
                    scene.hud_button(
                        0.016 + (f - 1) as f32 * (fw + 0.007),
                        0.735,
                        fw,
                        0.062,
                        lbl,
                        HitAction::Custom(f as u32),
                        if f == 1 { rgb(98, 218, 248) } else { th.gold },
                        self.draft_face == f,
                    );
                }

                // Row 2 (y = 0.812): Quantity stepper + Bid Preview
                scene.hud_button(0.18, 0.812, 0.09, 0.058, "−", HitAction::Custom(10), th.accent2, false);
                let valid = self.is_valid_raise(self.draft_qty, self.draft_face);
                scene.hud_box(HudBox {
                    x: 0.285,
                    y: 0.812,
                    w: 0.43,
                    h: 0.058,
                    bg: th.panel,
                    border: Some(if valid { th.good } else { th.warn }),
                    alpha: 0.90,
                    radius: 5.0,
                });
                scene.hud_text(HudText {
                    x: 0.50,
                    y: 0.841,
                    text: format!(
                        "{}: {}× {}  {}",
                        tr(lang, "ТВОЯ СТАВКА", "YOUR BID"),
                        self.draft_qty,
                        die_glyph(self.draft_face),
                        if valid { "✓" } else { tr(lang, "(нужно выше)", "(must raise)") }
                    ),
                    color: if valid { th.gold } else { th.warn },
                    size: 13.5,
                    bold: true,
                    align: HudAlign::Center,
                });
                scene.hud_button(0.73, 0.812, 0.09, 0.058, "+", HitAction::Custom(11), th.accent2, false);

                // Row 3 (y = 0.888): Bid / Raise & LIAR! ("НЕ ВЕРЮ!" / "LIAR!")
                if self.current_bid.is_some() {
                    scene.hud_button(
                        0.12,
                        0.888,
                        0.36,
                        0.068,
                        tr(lang, "[Space] ПОДНЯТЬ СТАВКУ", "[Space] RAISE BID"),
                        HitAction::Key(Key::Space),
                        th.good,
                        valid,
                    );
                    scene.hud_button(
                        0.52,
                        0.888,
                        0.36,
                        0.068,
                        tr(lang, "[X] НЕ ВЕРЮ! (ВСКРЫТЬ)", "[X] LIAR! (CHALLENGE)"),
                        HitAction::Key(Key::Alt),
                        th.bad,
                        true,
                    );
                } else {
                    scene.hud_button(
                        0.28,
                        0.888,
                        0.44,
                        0.068,
                        tr(lang, "[Space] СДЕЛАТЬ СТАВКУ", "[Space] PLACE BID"),
                        HitAction::Key(Key::Space),
                        th.good,
                        true,
                    );
                }
            }
            Phase::Reveal { .. } => {
                scene.hud_button(
                    0.28,
                    0.86,
                    0.44,
                    0.074,
                    tr(lang, "[Space] СЛЕДУЮЩИЙ РАУНД", "[Space] NEXT ROUND"),
                    HitAction::Key(Key::Space),
                    th.gold,
                    true,
                );
            }
            Phase::MatchOver { won } => {
                scene.hud_box(HudBox {
                    x: 0.25,
                    y: 0.34,
                    w: 0.50,
                    h: 0.22,
                    bg: th.bg2,
                    border: Some(if won { th.gold } else { th.bad }),
                    alpha: 0.93,
                    radius: 8.0,
                });
                scene.hud_text(HudText {
                    x: 0.50,
                    y: 0.42,
                    text: if won {
                        tr(lang, "ПОБЕДА В ТАВЕРНЕ!", "TAVERN VICTORY!")
                    } else {
                        tr(lang, "КОСТИ ЗАКОНЧИЛИСЬ", "OUT OF DICE")
                    }
                    .into(),
                    color: if won { th.gold } else { th.bad },
                    size: 19.0,
                    bold: true,
                    align: HudAlign::Center,
                });
                scene.hud_button(
                    0.30,
                    0.86,
                    0.40,
                    0.074,
                    tr(lang, "[Space] НОВАЯ ПАРТИЯ", "[Space] NEW MATCH"),
                    HitAction::Key(Key::Space),
                    th.good,
                    true,
                );
            }
            Phase::AiThink { .. } | Phase::Rolling { .. } => {
                scene.hud_button(
                    0.32,
                    0.88,
                    0.36,
                    0.064,
                    tr(lang, "ХОД СОПЕРНИКА...", "OPPONENT'S TURN..."),
                    HitAction::Key(Key::Space),
                    th.muted,
                    false,
                );
            }
        }

        if !self.started {
            hud_start_overlay(
                scene,
                th,
                lang,
                "LIAR'S DICE // ПЕРУДО",
                tr(
                    lang,
                    "Пиратский 3D-блеф при свечах против Капитана Ворна и Леди Мары!",
                    "Candlelit 3D tavern dice bluffing duel against Captain Vorn & Lady Mara!",
                ),
                &[
                    tr(lang, "У каждого по 5 костей под кожаным стаканом (видишь только свои)", "Each pirate hides 5 dice under a leather cup (you only see yours)"),
                    tr(lang, "Единицы (⚀) — ДЖОКЕРЫ, считаются за любую грань ⚁–⚅!", "Ones (⚀) are WILD and count as any face ⚁–⚅!"),
                    tr(lang, "Поднимай ставку или жми «НЕ ВЕРЮ!» [X] чтобы вскрыть стаканы", "Raise the bid or shout LIAR! [X] to lift all cups"),
                ],
            );
        } else if self.show_help {
            hud_help_overlay(
                scene,
                th,
                lang,
                tr(lang, "ПРАВИЛА: LIAR'S DICE (ПЕРУДО)", "RULES: LIAR'S DICE (PERUDO)"),
                &[
                    tr(lang, "Назови сколько костей одной грани лежит на ВСЁМ столе.", "Bid the total count of a die face hidden across ALL cups."),
                    tr(lang, "Единицы (⚀) — джокеры при ставке на ⚁–⚅.", "Ones (⚀) are wild for any bid on faces ⚁–⚅."),
                    tr(lang, "Каждая новая ставка должна быть выше по количеству или грани.", "Each bid must raise either the quantity or the face."),
                    tr(lang, "Если соперник блефует — жми [X] НЕ ВЕРЮ! Проигравший теряет кость.", "Suspect a bluff? Press [X] LIAR! The loser forfeits 1 die."),
                ],
            );
        }
    }

    fn score(&self) -> i64 {
        self.score
    }

    fn best(&self) -> i64 {
        self.best
    }

    fn ever_played(&self) -> bool {
        self.played
    }
}
