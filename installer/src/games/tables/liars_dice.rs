//! Liar's Dice / Перудо — Warm pirate tavern table vs 2 distinct AI opponents with pixel-art portraits,
//! remaining dice cups, your 5 giant pixel dice, crystal-clear Russian bid controls & dramatic table reveal!

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::font::draw_big_centered;
use crate::engine::kits::draw_die_px;
use crate::engine::sprite::{blit_sprite_centered, ParticlePool, PopupManager, OUTLINE_DARK};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_start_card, draw_top_stats,
    draw_turn_banner, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::tables::{die_glyph, draw_signature_table, GOLD_TRIM, WOOD_RAIL};
use crate::term::Key;
use std::f32::consts::PI;

const PORTRAIT_PAL: &[(char, Rgb)] = &[
    ('H', rgb(48, 34, 28)),   // dark hat / hair
    ('G', rgb(236, 196, 94)), // gold trim / earring
    ('S', rgb(228, 184, 146)),// warm skin
    ('E', rgb(24, 26, 34)),   // eye / eyepatch
    ('W', rgb(244, 240, 232)),// white highlight
    ('B', rgb(104, 66, 44)),  // beard
    ('R', rgb(188, 56, 68)),  // crimson bandana / coat
    ('C', rgb(72, 124, 168)), // sea coat
    ('M', rgb(144, 62, 118)), // plum hat
];

// Captain Vorn (bearded pirate captain with eyepatch & tricorn hat)
const VORN_SPRITE: &[&str] = &[
    "..HHHHHH..",
    ".HHGGGGHH.",
    "HHHHHHHHHH",
    "..SSSSSS..",
    ".SSEESWSS.",
    "..SSSSSS..",
    ".BBBBBBBB.",
    "..BBBBBB..",
    ".CCGGCCCC.",
    ".CCCCCCCC.",
];

// Lady Mara (sharp-eyed adventurer with crimson-plum hat & gold trim)
const MARA_SPRITE: &[&str] = &[
    "...MMMM...",
    ".MMGGGGMM.",
    "RRRRRRRRRR",
    "..HSSSSH..",
    ".HSWSSWSH.",
    ".HSSSSSSH.",
    "..HSRSSH..",
    ".G.RRRR.G.",
    ".RRGGGGRR.",
    ".RRRRRRRR.",
];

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
        actual: usize,
        loser: usize,
    },
    MatchOver { won: bool },
}

struct Seat {
    name: &'static str,
    style: &'static str,
    dice: Vec<u8>,
    speech: String,
    boldness: f32,
}

pub fn create_liars_dice(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(LiarsDiceGame::new(w, h))
}

struct LiarsDiceGame {
    w: usize,
    h: usize,
    theme: Theme,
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
    banner_col: Rgb,

    particles: ParticlePool,
    popups: PopupManager,
}

impl LiarsDiceGame {
    fn new(w: usize, h: usize) -> Self {
        let th = THEMES[3]; // Warm Sandstone tavern default
        let mut g = Self {
            w,
            h,
            theme: th,
            rng: Rng::from_time(),
            started: false,
            played: false,
            show_help: false,
            t: 0.0,
            seats: [
                Seat {
                    name: "Вы",
                    style: "Игрок",
                    dice: vec![1; 5],
                    speech: "Готов к блефу".into(),
                    boldness: 0.0,
                },
                Seat {
                    name: "Капитан Ворн",
                    style: "Осторожный тактик",
                    dice: vec![1; 5],
                    speech: "Жду ставку...".into(),
                    boldness: 0.95,
                },
                Seat {
                    name: "Леди Мара",
                    style: "Дерзкий блеф",
                    dice: vec![1; 5],
                    speech: "Кто рискнёт?".into(),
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
            banner: "Сделай первую ставку или поймай соперников на блефе!".into(),
            banner_col: th.gold,
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
        };
        g.roll_new_round(0, false);
        g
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
                self.draft_face = 1;
            }
        } else {
            // Suggest player's strongest face!
            let mut best_f = 4u8;
            let mut best_c = 0usize;
            for f in 1..=6u8 {
                let c = self.seats[0].dice.iter().filter(|&&d| d == f).count();
                if c >= best_c {
                    best_c = c;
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
                s.speech = "ВЫБЫЛ".into();
            } else {
                s.speech = "Кости под стаканом".into();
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
            self.banner = format!(
                "Раунд {} · Встряхиваем стаканы (всего {} костей на столе)...",
                self.round,
                self.total_dice()
            );
            self.banner_col = self.theme.accent;
        } else {
            self.enter_turn();
        }
    }

    fn enter_turn(&mut self) {
        if self.turn == 0 {
            self.prepare_player_draft();
            self.phase = Phase::PlayerTurn;
            if let Some(b) = self.current_bid {
                self.banner = format!(
                    "Твой ход! Текущая ставка: {} × [{}] — подними [Space] или кричи НЕ ВЕРЮ [X]!",
                    b.qty,
                    die_glyph(b.face)
                );
            } else {
                self.banner = format!(
                    "Твой ход! Назови первую ставку ([←/→] номинал · [↑/↓] кол-во · [Space] поставить)"
                );
            }
            self.banner_col = self.theme.gold;
        } else {
            self.seats[self.turn].speech = "Обдумывает ход...".into();
            self.phase = Phase::AiThink {
                who: self.turn,
                t: 0.0,
            };
            self.banner = format!("Ходит {}...", self.seats[self.turn].name);
            self.banner_col = self.theme.accent2;
        }
    }

    fn commit_bid(&mut self, who: usize, qty: usize, face: u8, sfx: &mut Sfx) {
        self.current_bid = Some(Bid { qty, face, by: who });
        self.seats[who].speech = format!("Ставлю {} × [{}]", qty, die_glyph(face));
        sfx.play(SfxKind::Chip);
        self.turn = self.next_alive(who);
        self.enter_turn();
    }

    fn call_liar(&mut self, challenger: usize, sfx: &mut Sfx) {
        let Some(bid) = self.current_bid else {
            return;
        };
        self.seats[challenger].speech = "НЕ ВЕРЮ!! Вскрываем!".into();
        let actual: usize = self
            .seats
            .iter()
            .flat_map(|s| s.dice.iter())
            .filter(|&&d| d == bid.face)
            .count();

        let loser = if actual >= bid.qty { challenger } else { bid.by };
        self.phase = Phase::Reveal {
            bid,
            challenger,
            actual,
            loser,
        };

        let cx = (self.w / 2) as f32;
        let cy = (self.h / 2) as f32;
        if loser != 0 {
            self.score += 150;
            if self.score > self.best {
                self.best = self.score;
            }
            self.banner = format!(
                "ВСКРЫТИЕ: На столе {} × [{}] (ставка {}) — {} теряет кость! [Space] далее",
                actual,
                die_glyph(bid.face),
                bid.qty,
                self.seats[loser].name
            );
            self.banner_col = self.theme.good;
            self.particles.burst(
                &mut self.rng,
                cx,
                cy * 2.0,
                34,
                40.0,
                self.theme.gold,
                self.theme.good,
                22.0,
            );
            self.popups.push(cx, cy, "+150 очков!", self.theme.bg, self.theme.good);
            sfx.play(SfxKind::Win);
        } else {
            self.banner = format!(
                "ВСКРЫТИЕ: На столе {} × [{}] (ставка {}) — Вы теряете 1 кость! [Space] далее",
                actual,
                die_glyph(bid.face),
                bid.qty
            );
            self.banner_col = self.theme.bad;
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
            self.banner = "У тебя не осталось костей — таверна победила!".into();
            self.banner_col = self.theme.bad;
            sfx.play(SfxKind::Crash);
        } else if enemies_dead {
            self.score += 500 + self.seats[0].dice.len() as i64 * 100;
            if self.score > self.best {
                self.best = self.score;
            }
            self.phase = Phase::MatchOver { won: true };
            self.banner = "ПОБЕДА ЗА СТОЛОМ! Все соперники обыграны!".into();
            self.banner_col = self.theme.gold;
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
            let own_match = self.seats[who]
                .dice
                .iter()
                .filter(|&&d| d == cur.face)
                .count() as f32;
            let expected = own_match + unknown / 6.0;
            let must_call = cur.qty >= tot && cur.face == 6;
            let suspicion = cur.qty as f32 - expected;
            if must_call || suspicion > boldness + self.rng.range_f32(-0.25, 0.35) {
                self.call_liar(who, sfx);
                return;
            }

            // Pick best legal raise (prefer a face AI actually holds!)
            let mut best_choice: Option<(usize, u8, f32)> = None;
            for f in 1..=6u8 {
                let min_q = if f > cur.face { cur.qty } else { cur.qty + 1 };
                if min_q > tot {
                    continue;
                }
                let own_f = self.seats[who].dice.iter().filter(|&&d| d == f).count() as f32;
                let exp_f = own_f + unknown / 6.0;
                let score = exp_f - min_q as f32 + self.rng.range_f32(-0.35, 0.35);
                if best_choice.map_or(true, |b| score > b.2) {
                    best_choice = Some((min_q, f, score));
                }
            }
            if let Some((q, f, sc)) = best_choice {
                if sc > -boldness - 0.6 {
                    self.commit_bid(who, q, f, sfx);
                    return;
                }
            }
            self.call_liar(who, sfx);
        } else {
            // Opening bid
            let mut counts = [0usize; 7];
            for &d in &self.seats[who].dice {
                counts[d as usize] += 1;
            }
            let mut best_f = self.rng.range_i32(2, 6) as u8;
            let mut best_c = 0usize;
            for f in 1..=6u8 {
                if counts[f as usize] >= best_c {
                    best_c = counts[f as usize];
                    best_f = f;
                }
            }
            let qty = (best_c + (unknown / 6.0).round() as usize).clamp(1, tot.max(1));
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

    fn on_key(&mut self, key: Key, sfx: &mut Sfx) {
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
                        // Snap automatically to minimum legal raise if user tapped Space on a too-low draft
                        self.prepare_player_draft();
                        self.banner = format!(
                            "Ставка должна быть выше текущей! Предлагаю: {} × [{}]",
                            self.draft_qty,
                            die_glyph(self.draft_face)
                        );
                        self.banner_col = self.theme.warn;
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
        self.particles.step(dt);
        self.popups.step(dt);

        let mut next_enter = false;
        let mut next_ai: Option<usize> = None;
        match &mut self.phase {
            Phase::Rolling { t } => {
                *t += dt;
                if *t >= 0.52 {
                    next_enter = true;
                }
            }
            Phase::AiThink { who, t } => {
                *t += dt;
                if *t >= 0.85 {
                    next_ai = Some(*who);
                }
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

        // Warm candle-lit tavern table
        draw_signature_table(
            canvas,
            th,
            rgb(48, 32, 22),
            rgb(22, 14, 10),
            WOOD_RAIL,
        );

        let stats = [
            ("РАУНД:", format!("{}", self.round), th.accent2),
            ("ТВОИ КОСТИ:", format!("{} / 5", self.seats[0].dice.len()), th.gold),
            ("ВСЕГО НА СТОЛЕ:", format!("{}", self.total_dice()), th.text),
            ("СЧЁТ:", fmt_num(self.score), th.good),
        ];
        draw_top_stats(canvas, th, "LIAR'S DICE // ПЕРУДО", &stats, None);

        draw_turn_banner(canvas, th, 2, &self.banner, self.banner_col);

        let stage_top = 4usize;
        let stage_bot = h.saturating_sub(4).max(stage_top + 12);
        let stage_h = stage_bot - stage_top;

        let table_w = w.saturating_sub(8).clamp(58, 236);
        let tx0 = (w.saturating_sub(table_w)) / 2;

        let revealed_face = match self.phase {
            Phase::Reveal { bid, .. } => Some(bid.face),
            _ => None,
        };
        let is_reveal = matches!(self.phase, Phase::Reveal { .. });

        // --- 1. TOP OPPONENT CARDS (Капитан Ворн & Леди Мара) ---
        let opp_h = if stage_h >= 40 {
            16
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
                lerp_rgb(th.panel, th.bad, 0.24)
            } else if active_ai {
                lerp_rgb(th.panel, th.gold, 0.16)
            } else {
                lerp_rgb(rgb(36, 25, 19), th.panel, 0.55)
            };
            let bdr = if is_loser {
                th.bad
            } else if active_ai {
                th.gold
            } else if alive {
                th.border
            } else {
                scale_rgb(th.border, 0.45)
            };

            let title = format!("{} · {}", seat.name, seat.style);
            if active_ai || is_loser {
                canvas.draw_focus_panel(ox, stage_top, opp_w, opp_h, bg, bdr);
                canvas.put_text_clipped(ox + 2, stage_top, opp_w.saturating_sub(4), &format!(" {} ", title), if is_loser { th.bad } else { th.gold }, Some(bg), true);
            } else {
                canvas.draw_panel(ox, stage_top, opp_w, opp_h, bg, bdr, Some((&title, if alive { th.gold } else { th.muted })), false);
            }

            // Pixel-art pirate portrait on left of opponent card when tall enough
            let mut info_x = ox + 2;
            if opp_h >= 7 && opp_w >= 28 {
                let spr = if seat_idx == 1 { VORN_SPRITE } else { MARA_SPRITE };
                let sc: f32 = if opp_h >= 13 && opp_w >= 54 { 1.6 } else if opp_h >= 9 { 1.1 } else { 0.85 };
                let p_w = (10.0_f32 * sc).round() as usize + 4;
                let pcx = (ox + 2 + p_w / 2) as i32;
                let pcy = ((stage_top + opp_h / 2) * 2) as i32;
                blit_sprite_centered(
                    canvas,
                    spr,
                    PORTRAIT_PAL,
                    pcx,
                    pcy,
                    sc,
                    sc,
                    slot == 1,
                    Some(OUTLINE_DARK),
                    None,
                );
                info_x = ox + p_w + 3;
            }

            let rem_w = (ox + opp_w - 2).saturating_sub(info_x);

            if is_reveal && alive {
                // Show ALL opponent dice openly with matching face highlighted!
                if opp_h >= 6 {
                    let n = seat.dice.len();
                    let die_sz = (((opp_h as i32 - 3) * 2).min((rem_w as i32 - 4) / n.max(1) as i32)).clamp(7, 13);
                    let step = (die_sz + 2).min((rem_w as i32) / n.max(1) as i32);
                    let start_x = info_x as i32 + die_sz / 2 + 1;
                    let dy = ((stage_top + opp_h / 2) * 2) as i32;
                    for (di, &val) in seat.dice.iter().enumerate() {
                        let hit = revealed_face == Some(val);
                        draw_die_px(canvas, start_x + di as i32 * step, dy, die_sz, val, hit, false);
                    }
                } else {
                    let mut dx = info_x;
                    for &val in &seat.dice {
                        let hit = revealed_face == Some(val);
                        let lbl = format!("{}({})", die_glyph(val), val);
                        let used = canvas.put_pill(
                            dx,
                            stage_top + 1,
                            &lbl,
                            if hit { th.bg } else { th.text },
                            if hit { th.gold } else { th.panel },
                            hit,
                        );
                        dx += used + 1;
                        if dx + 6 >= ox + opp_w {
                            break;
                        }
                    }
                }
            } else {
                // Leather cup indicator + remaining dice count + speech bubble
                let cups_r = if opp_h <= 5 { stage_top + 1 } else { stage_top + 2 };
                let cups = if alive {
                    format!("Стакан: {} ({} шт.)", "● ".repeat(seat.dice.len()).trim(), seat.dice.len())
                } else {
                    "ВЫБЫЛ ИЗ ИГРЫ".into()
                };
                canvas.put_text_clipped(info_x, cups_r, rem_w, &cups, if alive { th.gold } else { th.muted }, Some(bg), true);

                let sp_row = (stage_top + opp_h.saturating_sub(2)).min(stage_top + opp_h - 1);
                if sp_row > cups_r {
                    canvas.put_text_clipped(
                        info_x,
                        sp_row,
                        rem_w,
                        &format!("«{}»", seat.speech),
                        if active_ai { th.text } else { th.muted },
                        Some(bg),
                        active_ai,
                    );
                }
            }
        }

        // --- 2. MIDDLE LIVE CURRENT BID & DRAFT PANEL ---
        let mid_top = stage_top + opp_h + gap_v;
        let mid_bg = lerp_rgb(rgb(34, 24, 18), th.panel, 0.5);
        let mid_bdr = if is_reveal { th.good } else { GOLD_TRIM };
        canvas.draw_panel(tx0, mid_top, table_w, mid_h, mid_bg, mid_bdr, None, is_reveal);

        match self.phase {
            Phase::Reveal {
                bid,
                challenger,
                actual,
                loser,
            } => {
                let line1 = format!(
                    "{} сказал «НЕ ВЕРЮ!» ставке {} ({} × [{}])",
                    self.seats[challenger].name,
                    self.seats[bid.by].name,
                    bid.qty,
                    die_glyph(bid.face)
                );
                let line2 = format!(
                    "НА СТОЛЕ ОКАЗАЛОСЬ: {} × [{}]  ·  {} теряет 1 кость!",
                    actual,
                    die_glyph(bid.face),
                    self.seats[loser].name
                );
                canvas.put_text_centered(tx0 + 2, table_w - 4, mid_top + 1, &line1, th.text, Some(mid_bg), true);
                canvas.put_text_centered(
                    tx0 + 2,
                    table_w - 4,
                    (mid_top + mid_h / 2 + 1).min(mid_top + mid_h - 2),
                    &line2,
                    if loser == 0 { th.bad } else { th.good },
                    Some(mid_bg),
                    true,
                );
            }
            _ => {
                let cur_line = match self.current_bid {
                    Some(b) => format!(
                        "ТЕКУЩАЯ СТАВКА:  {} × [{}]  (поставил: {})",
                        b.qty,
                        die_glyph(b.face),
                        self.seats[b.by].name
                    ),
                    None => format!(
                        "СТОЛ ОТКРЫТ — Сделай первую ставку! (На столе {} костей)",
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
                    canvas.put_text_centered(tx0 + 2, table_w - 4, mid_top + 1, &cur_line, th.gold, Some(mid_bg), true);
                }

                if matches!(self.phase, Phase::PlayerTurn) && mid_h >= 4 {
                    let valid = self.is_valid_raise(self.draft_qty, self.draft_face);
                    let draft_s = format!(
                        "ТВОЯ СТАВКА:  [↑/↓] {}  ×  [←/→] [{}] ({})   {}",
                        self.draft_qty,
                        die_glyph(self.draft_face),
                        self.draft_face,
                        if valid { "✓ МОЖНО ПОДНЯТЬ [Space]" } else { "✗ НУЖНО ВЫШЕ" }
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

        // --- 3. BOTTOM STAGE: YOUR 5 GIANT PIXEL DICE ---
        let bot_top = mid_top + mid_h + gap_v;
        let bot_h = stage_bot.saturating_sub(bot_top).max(4);
        let my_dice = &self.seats[0].dice;
        let focus_face = match self.phase {
            Phase::Reveal { bid, .. } => bid.face,
            Phase::PlayerTurn => self.draft_face,
            _ => self.current_bid.map(|b| b.face).unwrap_or(self.draft_face),
        };
        let my_match_cnt = my_dice.iter().filter(|&&d| d == focus_face).count();
        let tray_title = format!(
            "ТВОИ КОСТИ ({} шт.) · Совпадает с [{}]: {}",
            my_dice.len(),
            die_glyph(focus_face),
            my_match_cnt
        );
        let tray_bg = lerp_rgb(rgb(52, 36, 24), th.bg2, 0.25);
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

        let n = my_dice.len().max(1);
        let bot_ph = (bot_h.saturating_sub(2) * 2) as i32;
        let die_size = ((bot_ph as f32 * 0.68).round() as i32)
            .min(((table_w as i32 - 12) / n as i32 - 3).max(8))
            .clamp(9, 20);
        let spacing = (die_size + (table_w as i32 / 18).clamp(4, 12)).min((table_w as i32 - 8) / n as i32);
        let total_span = spacing * (n as i32 - 1);
        let start_cx = (tx0 + table_w / 2) as i32 - total_span / 2;
        let die_cy = ((bot_top + 1) * 2) as i32 + bot_ph / 2;
        let rolling_now = matches!(self.phase, Phase::Rolling { .. });

        for (i, &val) in my_dice.iter().enumerate() {
            let cx = start_cx + i as i32 * spacing;
            let (dy, disp_v) = if let Phase::Rolling { t } = self.phase {
                let p = (t / 0.52).clamp(0.0, 1.0);
                let hop = ((p * PI * 3.0 + i as f32).sin().abs() * 5.0 * (1.0 - p)).round() as i32;
                (die_cy - hop, (((self.t * 25.0) as u8 + i as u8) % 6) + 1)
            } else {
                (die_cy, val)
            };
            let hi = !rolling_now && val == focus_face;
            draw_die_px(canvas, cx, dy, die_size, disp_v, hi, rolling_now);
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        // Action Buttons (ONLY valid actions!)
        let compact = w < 100;
        match self.phase {
            Phase::PlayerTurn => {
                let mut btns: Vec<ActionBtn<'_>> = Vec::with_capacity(4);
                btns.push(ActionBtn::normal("←/→", "Номинал", th.accent2));
                btns.push(ActionBtn::normal("↑/↓", "Кол-во", th.accent));
                btns.push(ActionBtn::primary(
                    "Space",
                    if self.current_bid.is_some() { "Поднять" } else { "Поставить" },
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
                "Подсказка: в среднем каждого номинала на столе ~ 1/6 от всех костей.",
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
                "Пиратский блеф на костях против Капитана Ворна и Леди Мары!",
                &[
                    ("СТАВКА", th.gold, "Назови, сколько костей нужного номинала на ВСЁМ столе"),
                    ("ПОВЫШАЙ", th.good, "Либо больше количество, либо выше номинал [←→↑↓]"),
                    ("НЕ ВЕРЮ", th.bad, "Жми [X] если соперник блефует — вскрываем все стаканы!"),
                ],
                &[
                    ("← / → / 1-6", "Выбор номинала кости (⚀–⚅)"),
                    ("↑ / ↓", "Количество костей на всём столе"),
                    ("Space / Enter", "Поднять ставку"),
                    ("X / C", "Крикнуть «НЕ ВЕРЮ!» и вскрыть стол"),
                ],
                self.t,
            );
        } else if self.show_help {
            draw_help_card(
                canvas,
                th,
                "ПРАВИЛА: LIAR'S DICE (ПЕРУДО)",
                &[
                    "У каждого игрока по 5 костей под стаканом (ты видишь только свои).",
                    "По очереди называйте ставку: сколько костей данного номинала на ВСЁМ столе.",
                    "Новая ставка должна быть выше по количеству ИЛИ выше по номиналу при том же кол-ве.",
                    "Если думаешь, что ставка преувеличена — нажми [X] «НЕ ВЕРЮ!».",
                    "Все кости открываются: если их хватило — кость теряет проверяющий; иначе — блефующий!",
                    "Останься последним игроком с костями чтобы выиграть партию!",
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
