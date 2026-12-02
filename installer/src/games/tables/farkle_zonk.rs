//! Farkle // Zonk — Warm wooden tavern tray with 6 giant scaled rolling/locking pixel dice,
//! automatic scoring-dice highlights, live round-points preview, Hot Dice celebration & clear ZONK alert!

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::font::draw_big_centered;
use crate::engine::kits::draw_die_px;
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_bar_px, draw_gameover_card, draw_help_card, draw_start_card,
    draw_top_stats, draw_turn_banner, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::tables::{draw_signature_table, GOLD_TRIM, WOOD_RAIL};
use crate::term::Key;
use std::f32::consts::PI;

const TARGET_SCORE: i64 = 5_000;

/// Evaluates a set of Farkle dice.
/// Returns `(points, combo_label_ru, all_dice_contribute)`.
fn eval_farkle(vals: &[u8]) -> (i64, String, bool) {
    if vals.is_empty() {
        return (0, String::new(), false);
    }
    let mut cnt = [0usize; 7];
    for &v in vals {
        if (1..=6).contains(&v) {
            cnt[v as usize] += 1;
        }
    }
    let n = vals.len();
    if n == 6 {
        // 6 of a kind
        for v in 1..=6usize {
            if cnt[v] == 6 {
                let pts = if v == 1 { 4000 } else { 3000 };
                return (pts, format!("ШЕСТЁРКА {}! +{}", v, fmt_num(pts)), true);
            }
        }
        // Straight 1-2-3-4-5-6
        if (1..=6).all(|v| cnt[v] == 1) {
            return (1500, "СТРИТ 1–6! +1 500".into(), true);
        }
        // Two triples
        let triples = (1..=6).filter(|&v| cnt[v] == 3).count();
        if triples == 2 {
            return (2500, "ДВЕ ТРОЙКИ! +2 500".into(), true);
        }
        // Three pairs (or 4 + 2, except 4×1 which scores 2000 alone!)
        let pairs = (1..=6).filter(|&v| cnt[v] == 2).count();
        let quads = (1..=6).filter(|&v| cnt[v] == 4).count();
        if pairs == 3 || (quads == 1 && pairs == 1 && cnt[1] != 4) {
            return (1500, "ТРИ ПАРЫ! +1 500".into(), true);
        }
    }

    let mut pts = 0i64;
    let mut dead = 0usize;
    let mut parts: Vec<String> = Vec::new();
    for v in 1..=6usize {
        let c = cnt[v];
        if c == 0 {
            continue;
        }
        match c {
            5 => {
                let p = if v == 1 { 3000 } else { 2000 };
                pts += p;
                parts.push(format!("5×{} (+{})", v, fmt_num(p)));
            }
            4 => {
                let p = if v == 1 { 2000 } else { 1000 };
                pts += p;
                parts.push(format!("4×{} (+{})", v, fmt_num(p)));
            }
            3 => {
                let p = if v == 1 { 1000 } else { v as i64 * 100 };
                pts += p;
                parts.push(format!("3×{} (+{})", v, fmt_num(p)));
            }
            _ => {
                if v == 1 {
                    pts += c as i64 * 100;
                    parts.push(format!("{}×1 (+{})", c, c * 100));
                } else if v == 5 {
                    pts += c as i64 * 50;
                    parts.push(format!("{}×5 (+{})", c, c * 50));
                } else {
                    dead += c;
                }
            }
        }
    }
    let label = if parts.is_empty() {
        String::new()
    } else {
        parts.join(" + ")
    };
    (pts, label, dead == 0 && pts > 0)
}

/// Marks every currently active (unbanked) die that can participate in a scoring combination.
fn compute_scoring_mask(dice: &[u8; 6], locked: &[bool; 6]) -> [bool; 6] {
    let mut mask = [false; 6];
    let active_vals: Vec<u8> = (0..6).filter(|&i| !locked[i]).map(|i| dice[i]).collect();
    if active_vals.len() == 6 {
        let (pts, _, all_ok) = eval_farkle(&active_vals);
        if pts >= 1500 && all_ok {
            return [true; 6];
        }
    }
    let mut cnt = [0usize; 7];
    for &v in &active_vals {
        cnt[v as usize] += 1;
    }
    for i in 0..6 {
        if !locked[i] {
            let v = dice[i] as usize;
            if v == 1 || v == 5 || cnt[v] >= 3 {
                mask[i] = true;
            }
        }
    }
    mask
}

pub fn create_farkle_zonk(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(FarkleGame::new(w, h))
}

struct FarkleGame {
    w: usize,
    h: usize,
    theme: Theme,
    rng: Rng,
    started: bool,
    played: bool,
    show_help: bool,
    t: f32,

    banked_score: i64,
    best: i64,
    turn_banked: i64,
    turns: usize,
    hot_dice_streak: usize,

    dice: [u8; 6],
    disp_dice: [u8; 6],
    locked: [bool; 6],   // Locked from earlier sub-rolls in this turn
    selected: [bool; 6], // Picked by player in current roll
    scoring: [bool; 6],  // Auto-highlighted scoring dice
    cursor: usize,

    rolling: bool,
    roll_t: f32,
    roll_dur: f32,
    flicker_acc: f32,
    zonk: bool,
    won: bool,
    hot_flash_t: f32,

    banner: String,
    banner_col: Rgb,

    particles: ParticlePool,
    popups: PopupManager,
}

impl FarkleGame {
    fn new(w: usize, h: usize) -> Self {
        let th = THEMES[3];
        let mut g = Self {
            w,
            h,
            theme: th,
            rng: Rng::from_time(),
            started: false,
            played: false,
            show_help: false,
            t: 0.0,
            banked_score: 0,
            best: 0,
            turn_banked: 0,
            turns: 1,
            hot_dice_streak: 0,
            dice: [1, 5, 3, 3, 3, 2],
            disp_dice: [1, 5, 3, 3, 3, 2],
            locked: [false; 6],
            selected: [false; 6],
            scoring: [true, true, true, true, true, false],
            cursor: 0,
            rolling: false,
            roll_t: 0.0,
            roll_dur: 0.48,
            flicker_acc: 0.0,
            zonk: false,
            won: false,
            hot_flash_t: 0.0,
            banner: "Отложи очковые кости [1-6], затем бросай [Space] или забери в банк [↓ / X]!".into(),
            banner_col: th.gold,
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
        };
        g.scoring = compute_scoring_mask(&g.dice, &g.locked);
        g
    }

    fn selected_eval(&self) -> (i64, String, bool) {
        let vals: Vec<u8> = (0..6)
            .filter(|&i| !self.locked[i] && self.selected[i])
            .map(|i| self.dice[i])
            .collect();
        eval_farkle(&vals)
    }

    fn any_selected(&self) -> bool {
        (0..6).any(|i| !self.locked[i] && self.selected[i])
    }

    fn live_round_points(&self) -> i64 {
        let (sel_pts, _, valid) = self.selected_eval();
        if valid {
            self.turn_banked + sel_pts
        } else {
            self.turn_banked
        }
    }

    fn first_active_idx(&self) -> usize {
        (0..6).find(|&i| !self.locked[i]).unwrap_or(0)
    }

    fn launch_roll(&mut self, avoid_zonk: bool, sfx: &mut Sfx) {
        self.selected = [false; 6];
        self.zonk = false;
        loop {
            for i in 0..6 {
                if !self.locked[i] {
                    self.dice[i] = self.rng.range_i32(1, 6) as u8;
                }
            }
            if !avoid_zonk || compute_scoring_mask(&self.dice, &self.locked).iter().any(|&b| b) {
                break;
            }
        }
        self.rolling = true;
        self.roll_t = 0.0;
        self.flicker_acc = 0.0;
        sfx.play(SfxKind::Chip);
    }

    fn finish_roll(&mut self, sfx: &mut Sfx) {
        self.rolling = false;
        self.disp_dice = self.dice;
        self.scoring = compute_scoring_mask(&self.dice, &self.locked);
        if self.locked[self.cursor] {
            self.cursor = self.first_active_idx();
        }
        let any_score = self.scoring.iter().any(|&b| b);
        if !any_score {
            self.zonk = true;
            let lost = self.turn_banked;
            self.turn_banked = 0;
            self.hot_dice_streak = 0;
            self.banner = if lost > 0 {
                format!(
                    "ZONK! Ни одной очковой кости — сгорело +{} очков! Жми [Space] для нового хода",
                    fmt_num(lost)
                )
            } else {
                "ZONK! Ни одной очковой кости — ход переходит дальше! [Space] Бросить заново".into()
            };
            self.banner_col = self.theme.bad;
            self.particles.burst(
                &mut self.rng,
                (self.w / 2) as f32,
                self.h as f32,
                26,
                34.0,
                self.theme.bad,
                self.theme.warn,
                20.0,
            );
            sfx.play(SfxKind::Crash);
        } else {
            // Compute best possible preview of active scoring dice for clarity
            let sc_vals: Vec<u8> = (0..6)
                .filter(|&i| !self.locked[i] && self.scoring[i])
                .map(|i| self.dice[i])
                .collect();
            let (pot, lbl, _) = eval_farkle(&sc_vals);
            if self.hot_flash_t > 0.0 {
                self.banner = format!(
                    "★ HOT DICE! Все 6 костей снова в игре! На столе уже +{} (+{} доступно)",
                    fmt_num(self.turn_banked),
                    fmt_num(pot)
                );
                self.banner_col = self.theme.gold;
            } else {
                self.banner = format!(
                    "Выпало: {} · Выбери кости [1-6 / Z], затем [Space] бросить или [↓/X] в банк!",
                    lbl
                );
                self.banner_col = self.theme.good;
            }
            sfx.play(SfxKind::Select);
        }
    }

    fn toggle_die(&mut self, idx: usize, sfx: &mut Sfx) {
        if self.rolling || self.zonk || self.won || idx >= 6 || self.locked[idx] {
            return;
        }
        self.cursor = idx;
        self.selected[idx] = !self.selected[idx];
        let (pts, lbl, valid) = self.selected_eval();
        if !self.any_selected() {
            self.banner = "Выбери хотя бы одну очковую кость ([1-6] или [Z] все очковые)".into();
            self.banner_col = self.theme.gold;
        } else if valid {
            self.banner = format!(
                "Отложено: {} · На столе: +{} · [Space] Бросить дальше · [↓/X] Забрать!",
                lbl,
                fmt_num(self.turn_banked + pts)
            );
            self.banner_col = self.theme.good;
        } else {
            self.banner = "В выборе есть неочковая кость! Оставь только подсвеченные очковые.".into();
            self.banner_col = self.theme.warn;
        }
        sfx.play(SfxKind::Select);
    }

    fn select_all_scoring(&mut self, sfx: &mut Sfx) {
        if self.rolling || self.zonk || self.won {
            return;
        }
        let mut any = false;
        for i in 0..6 {
            if !self.locked[i] {
                self.selected[i] = self.scoring[i];
                any |= self.scoring[i];
            }
        }
        if any {
            let (pts, lbl, _) = self.selected_eval();
            self.banner = format!(
                "Выбраны все очковые: {} · Итого на столе: +{} · [Space] бросить / [↓/X] в банк!",
                lbl,
                fmt_num(self.turn_banked + pts)
            );
            self.banner_col = self.theme.good;
            sfx.play(SfxKind::Chip);
        }
    }

    fn roll_remaining(&mut self, sfx: &mut Sfx) {
        if self.rolling {
            return;
        }
        if self.won {
            self.restart_match(sfx);
            return;
        }
        if self.zonk {
            self.turns += 1;
            self.locked = [false; 6];
            self.turn_banked = 0;
            self.launch_roll(false, sfx);
            return;
        }
        if !self.any_selected() {
            // Friendly first press: highlight all scoring dice so player never loses by mistake!
            self.select_all_scoring(sfx);
            return;
        }
        let (sel_pts, _, valid) = self.selected_eval();
        if !valid || sel_pts <= 0 {
            self.banner = "Сначала сними неочковые кости (подсвечены золотом только очковые)!".into();
            self.banner_col = self.theme.bad;
            sfx.play(SfxKind::Hit);
            return;
        }

        // Lock selected dice into this turn
        self.turn_banked += sel_pts;
        for i in 0..6 {
            if self.selected[i] {
                self.locked[i] = true;
                self.selected[i] = false;
            }
        }

        // Check Hot Dice (all 6 locked!)
        if self.locked.iter().all(|&l| l) {
            self.locked = [false; 6];
            self.hot_dice_streak += 1;
            self.hot_flash_t = 2.0;
            self.particles.burst(
                &mut self.rng,
                (self.w / 2) as f32,
                self.h as f32,
                48,
                46.0,
                self.theme.gold,
                self.theme.good,
                22.0,
            );
            self.popups.push(
                (self.w / 2) as f32,
                (self.h / 2) as f32,
                "★ HOT DICE! ×6 ★",
                self.theme.bg,
                self.theme.gold,
            );
            sfx.play(SfxKind::Win);
        }

        self.launch_roll(false, sfx);
    }

    fn bank_turn(&mut self, sfx: &mut Sfx) {
        if self.rolling || self.zonk || self.won {
            return;
        }
        if !self.any_selected() && self.turn_banked == 0 {
            // Convenience: grab all scoring dice cleanly when banking on first roll
            for i in 0..6 {
                if !self.locked[i] && self.scoring[i] {
                    self.selected[i] = true;
                }
            }
        }
        let (sel_pts, _, valid) = self.selected_eval();
        if self.any_selected() && !valid {
            self.banner = "Убери неочковые кости прежде чем забрать очки в банк!".into();
            self.banner_col = self.theme.bad;
            sfx.play(SfxKind::Hit);
            return;
        }
        let gain = self.turn_banked + if valid { sel_pts } else { 0 };
        if gain <= 0 {
            self.banner = "Нет выбранных очковых костей для сохранения!".into();
            self.banner_col = self.theme.warn;
            sfx.play(SfxKind::Hit);
            return;
        }

        self.banked_score += gain;
        if self.banked_score > self.best {
            self.best = self.banked_score;
        }
        self.turn_banked = 0;
        self.hot_dice_streak = 0;
        self.locked = [false; 6];
        self.selected = [false; 6];

        self.particles.burst(
            &mut self.rng,
            (self.w / 2) as f32,
            (self.h / 2) as f32,
            34,
            38.0,
            self.theme.gold,
            self.theme.good,
            20.0,
        );
        self.popups.push(
            (self.w / 2) as f32,
            (self.h / 2) as f32,
            format!("+{} в банк!", fmt_num(gain)),
            self.theme.bg,
            self.theme.good,
        );

        if self.banked_score >= TARGET_SCORE {
            self.won = true;
            self.banner = format!(
                "ПОБЕДА! Цель {} достигнута за {} ходов! Итого: {}",
                fmt_num(TARGET_SCORE),
                self.turns,
                fmt_num(self.banked_score)
            );
            self.banner_col = self.theme.gold;
            sfx.play(SfxKind::Win);
        } else {
            self.turns += 1;
            self.banner = format!(
                "Забрано +{} в банк! Всего: {} / {} · Новый бросок 6 костей!",
                fmt_num(gain),
                fmt_num(self.banked_score),
                fmt_num(TARGET_SCORE)
            );
            self.banner_col = self.theme.good;
            sfx.play(SfxKind::Coin);
            self.launch_roll(false, sfx);
        }
    }

    fn restart_match(&mut self, sfx: &mut Sfx) {
        self.banked_score = 0;
        self.turn_banked = 0;
        self.turns = 1;
        self.hot_dice_streak = 0;
        self.locked = [false; 6];
        self.selected = [false; 6];
        self.zonk = false;
        self.won = false;
        self.hot_flash_t = 0.0;
        self.launch_roll(true, sfx);
    }
}

impl Game for FarkleGame {
    fn title(&self) -> &str {
        "Farkle // Zonk"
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
                self.launch_roll(true, sfx);
            }
            return;
        }

        self.played = true;
        match key {
            Key::Restart => self.restart_match(sfx),
            Key::Left => {
                if !self.rolling && !self.zonk && !self.won {
                    self.cursor = (self.cursor + 5) % 6;
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Right => {
                if !self.rolling && !self.zonk && !self.won {
                    self.cursor = (self.cursor + 1) % 6;
                    sfx.play(SfxKind::Select);
                }
            }
            Key::Up | Key::Enter => {
                if self.won {
                    self.restart_match(sfx);
                } else if self.zonk {
                    self.roll_remaining(sfx);
                } else {
                    let c = self.cursor;
                    self.toggle_die(c, sfx);
                }
            }
            Key::Digit(d) if (1..=6).contains(&d) => {
                self.toggle_die((d - 1) as usize, sfx);
            }
            Key::Action => self.select_all_scoring(sfx),
            Key::Space => self.roll_remaining(sfx),
            Key::Down | Key::Alt => self.bank_turn(sfx),
            _ => {}
        }
    }

    fn step(&mut self, dt: f32, sfx: &mut Sfx) {
        self.t += dt;
        if self.hot_flash_t > 0.0 {
            self.hot_flash_t = (self.hot_flash_t - dt).max(0.0);
        }
        self.particles.step(dt);
        self.popups.step(dt);

        if self.rolling {
            self.roll_t += dt;
            self.flicker_acc += dt;
            if self.flicker_acc >= 0.048 {
                self.flicker_acc = 0.0;
                for i in 0..6 {
                    if !self.locked[i] {
                        self.disp_dice[i] = self.rng.range_i32(1, 6) as u8;
                    }
                }
            }
            if self.roll_t >= self.roll_dur {
                self.finish_roll(sfx);
            }
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let w = canvas.w;
        let h = canvas.h;
        let th = &self.theme;

        // Warm wooden tavern dice tray
        draw_signature_table(
            canvas,
            th,
            rgb(52, 35, 22),
            rgb(24, 15, 9),
            WOOD_RAIL,
        );

        let on_table = self.live_round_points();
        let stats = [
            ("В БАНКЕ:", format!("{} / {}", fmt_num(self.banked_score), fmt_num(TARGET_SCORE)), th.gold),
            ("НА СТОЛЕ:", format!("+{}", fmt_num(on_table)), if on_table > 0 { th.good } else { th.muted }),
            ("ХОД:", format!("#{}", self.turns), th.accent2),
            ("РЕКОРД:", fmt_num(self.best), th.text),
        ];
        draw_top_stats(canvas, th, "FARKLE // ZONK", &stats, None);

        draw_turn_banner(canvas, th, 2, &self.banner, self.banner_col);

        let stage_top = 4usize;
        let stage_bot = h.saturating_sub(4).max(stage_top + 12);
        let stage_h = stage_bot - stage_top;

        let table_w = w.saturating_sub(8).clamp(58, 236);
        let tx0 = (w.saturating_sub(table_w)) / 2;

        // --- 1. TOP GOAL PROGRESS GAUGE + LIVE TABLE SCORE PREVIEW ---
        let hud_h = if stage_h >= 28 { 6 } else { 4 };
        let hud_bg = lerp_rgb(rgb(38, 26, 18), th.panel, 0.55);
        canvas.draw_panel(tx0, stage_top, table_w, hud_h, hud_bg, GOLD_TRIM, None, false);

        let bar_x = (tx0 + 3) as i32;
        let bar_w = (table_w.saturating_sub(6)) as i32;
        let bar_y = ((stage_top + 1) * 2 + 1) as i32;
        let frac_bank = (self.banked_score as f32 / TARGET_SCORE as f32).clamp(0.0, 1.0);
        let frac_total = ((self.banked_score + on_table) as f32 / TARGET_SCORE as f32).clamp(0.0, 1.0);
        draw_bar_px(canvas, bar_x, bar_y, bar_w, 2, frac_total, th.gold, th.accent, rgb(28, 22, 18));
        draw_bar_px(canvas, bar_x, bar_y, bar_w, 2, frac_bank, th.good, th.gold, rgb(28, 22, 18));
        // Overdraw projected live gain in glowing champagne so user sees banked vs pending!
        if frac_total > frac_bank {
            let x_b = bar_x + ((bar_w as f32) * frac_bank).round() as i32;
            let x_t = bar_x + ((bar_w as f32) * frac_total).round() as i32;
            if x_t > x_b {
                canvas.fill_rect_px(x_b, bar_y, x_t - x_b, 2, th.gold);
            }
        }

        let (sel_pts, sel_lbl, sel_valid) = self.selected_eval();
        let preview_txt = if self.zonk {
            "✖  ZONK! Очки раунда сгорели — жми [Space] для нового хода  ✖".into()
        } else if self.hot_flash_t > 0.0 {
            format!("★  HOT DICE (×{})! На столе уже +{} очков!  ★", self.hot_dice_streak, fmt_num(on_table))
        } else if !sel_lbl.is_empty() && sel_valid {
            format!("На столе: +{}   (выбрано: {})", fmt_num(on_table), sel_lbl)
        } else if self.any_selected() && !sel_valid {
            "⚠  Выбрана неочковая кость — сними её чтобы бросить или забрать!".into()
        } else {
            format!(
                "В банке: {}   ·   На столе: +{}   ·   Осталось до победы: {}",
                fmt_num(self.banked_score),
                fmt_num(on_table),
                fmt_num((TARGET_SCORE - self.banked_score).max(0))
            )
        };
        let prev_col = if self.zonk {
            th.bad
        } else if self.hot_flash_t > 0.0 || (sel_valid && sel_pts > 0) {
            th.gold
        } else {
            th.text
        };
        canvas.put_text_centered(
            tx0 + 2,
            table_w - 4,
            stage_top + hud_h - 2,
            &preview_txt,
            prev_col,
            Some(hud_bg),
            true,
        );

        // --- 2. MAIN WOODEN DICE TRAY WITH 6 GIANT PIXEL DICE ---
        let tray_top = stage_top + hud_h + 1;
        let cheat_h = if stage_h >= 24 { 3 } else { 0 };
        let tray_bot = stage_bot.saturating_sub(cheat_h).max(tray_top + 8);
        let tray_h = tray_bot - tray_top;
        let tray_bg = lerp_rgb(rgb(42, 62, 44), rgb(56, 38, 24), 0.58);
        let tray_bdr = if self.zonk {
            th.bad
        } else if self.hot_flash_t > 0.0 {
            th.gold
        } else {
            GOLD_TRIM
        };
        canvas.draw_panel(
            tx0,
            tray_top,
            table_w,
            tray_h,
            tray_bg,
            tray_bdr,
            Some(("ТАВЕРНЫЙ ЛОТОК · 6 КОСТЕЙ", th.gold)),
            self.zonk || self.hot_flash_t > 0.0,
        );

        // Big sculpted live round score or ZONK banner inside upper tray on tall screens
        let tray_ph = (tray_h.saturating_sub(2) * 2) as i32;
        let show_big = tray_h >= 16 && table_w >= 84;
        if show_big {
            let (big_txt, c_top, c_bot) = if self.zonk {
                ("ZONK!".into(), th.bad, scale_rgb(th.bad, 0.65))
            } else if self.hot_flash_t > 0.0 {
                (format!("HOT DICE +{}", fmt_num(on_table)), th.gold, th.accent)
            } else {
                (
                    format!("+{}", fmt_num(on_table)),
                    if on_table > 0 { th.gold } else { th.muted },
                    if on_table > 0 { th.good } else { scale_rgb(th.muted, 0.7) },
                )
            };
            let sc = if tray_h >= 24 && table_w >= 140 { 2 } else { 1 };
            draw_big_centered(
                canvas,
                (tx0 + table_w / 2) as i32,
                ((tray_top + 2) * 2) as i32,
                &big_txt,
                sc,
                sc,
                c_top,
                c_bot,
                true,
            );
        }

        // 6 GIANT SCALED PIXEL DICE across the tray!
        let inner_w = (table_w as i32 - 8).max(48);
        let die_size = ((tray_ph as f32 * if show_big { 0.38 } else { 0.52 }).round() as i32)
            .min((inner_w / 6) - 3)
            .clamp(8, 22);
        let slot_w = (inner_w / 6).max(die_size + 2);
        let total_span = slot_w * 5;
        let start_cx = (tx0 + table_w / 2) as i32 - total_span / 2;
        let base_cy = if show_big {
            let sc = if tray_h >= 24 && table_w >= 140 { 2 } else { 1 };
            let big_bot_y = ((tray_top + 2) * 2) as i32 + 7 * sc + 4;
            let tray_bot_y = (tray_bot * 2) as i32 - 8;
            (big_bot_y + tray_bot_y) / 2
        } else {
            ((tray_top + 1) * 2) as i32 + tray_ph / 2 - 1
        };

        for i in 0..6 {
            let cx = start_cx + i as i32 * slot_w;
            let is_locked = self.locked[i];
            let is_sel = self.selected[i];
            let is_cur = !self.rolling && !self.zonk && !self.won && self.cursor == i;
            let is_score = !self.rolling && !is_locked && self.scoring[i];

            let cy = if self.rolling && !is_locked {
                let p = (self.roll_t / self.roll_dur).clamp(0.0, 1.0);
                let bounce = ((p * PI * 3.0 + i as f32 * 0.9).sin().abs() * 7.0 * (1.0 - p)).round() as i32;
                base_cy - bounce
            } else if is_locked {
                base_cy - 4
            } else if is_sel {
                base_cy - 3
            } else {
                base_cy
            };

            // Subtle emerald glow underline beneath auto-detected scoring dice!
            if is_score && !is_sel {
                canvas.fill_rect_px(cx - die_size / 2, cy + die_size / 2 + 2, die_size, 1, th.good);
            }
            // Cursor focus bracket frame
            if is_cur {
                canvas.stroke_rect_px(
                    cx - die_size / 2 - 2,
                    cy - die_size / 2 - 2,
                    die_size + 4,
                    die_size + 4,
                    th.accent2,
                );
            }

            let show_gold = is_sel || is_locked;
            draw_die_px(
                canvas,
                cx,
                cy,
                die_size,
                self.disp_dice[i],
                show_gold,
                self.rolling && !is_locked,
            );

            // Crisp status label right below each die!
            let lbl_row = (((base_cy + die_size / 2 + 4) / 2) as usize).min(tray_bot.saturating_sub(2));
            let narrow = slot_w < 12;
            let (tag, tag_fg, tag_bg) = if is_locked {
                (
                    if narrow { format!("[{}]ОК", i + 1) } else { format!("[{}] БАНК", i + 1) },
                    th.bg,
                    th.muted,
                )
            } else if is_sel {
                (
                    if narrow { format!("[{}]★", i + 1) } else { format!("[{}] ВЗЯТА", i + 1) },
                    th.bg,
                    th.gold,
                )
            } else if is_score {
                let hint = if self.dice[i] == 1 {
                    if narrow { format!("[{}]+100", i + 1) } else { format!("[{}] +100", i + 1) }
                } else if self.dice[i] == 5 {
                    if narrow { format!("[{}]+50", i + 1) } else { format!("[{}] +50", i + 1) }
                } else if narrow {
                    format!("[{}]★+", i + 1)
                } else {
                    format!("[{}] КОМБО", i + 1)
                };
                (hint, th.bg, th.good)
            } else {
                (format!("[{}] ···", i + 1), th.muted, tray_bg)
            };
            let tw = tag.chars().count() + 2;
            let lx = (cx as usize).saturating_sub(tw / 2);
            if is_locked || is_sel || is_score {
                canvas.put_pill(lx, lbl_row, &tag, tag_fg, tag_bg, true);
            } else {
                canvas.put_text(lx + 1, lbl_row, &tag, tag_fg, Some(tray_bg), is_cur);
            }
        }

        // --- 3. COMPACT SCORING CHEAT-SHEET STRIP ---
        if cheat_h >= 3 && tray_bot + 2 <= stage_bot {
            let cheat_r = tray_bot + 1;
            let cheat = "ОЧКИ:  1 = 100 · 5 = 50 · 3×1 = 1 000 · 3×N = N×100 · 4× = 1 000 · Стрит 1-6 = 1 500 · 3 пары = 1 500 · 2 тройки = 2 500";
            canvas.put_text_centered(tx0, table_w, cheat_r, cheat, th.muted, None, false);
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        // Action Buttons (ONLY valid actions!)
        let compact = w < 100;
        if self.won {
            let btns = [ActionBtn::primary("Space", "Новая игра", th.good)];
            draw_action_buttons(canvas, th, &btns);
        } else if self.zonk {
            let btns = [ActionBtn::primary("Space", "Новый ход (6 костей)", th.gold)];
            draw_action_buttons(canvas, th, &btns);
        } else if self.rolling {
            let btns = [ActionBtn::disabled("Space", "Бросаем кости...", th.muted)];
            draw_action_buttons(canvas, th, &btns);
        } else {
            let mut btns: Vec<ActionBtn<'_>> = Vec::with_capacity(4);
            btns.push(ActionBtn::normal(
                "1-6/←→",
                if compact { "Отложить" } else { "Отложить кость" },
                th.accent2,
            ));
            btns.push(ActionBtn::primary(
                "Space",
                if self.any_selected() {
                    if compact { "Бросить" } else { "Бросить ост." }
                } else {
                    "Выбрать все"
                },
                th.gold,
            ));
            if on_table > 0 || self.scoring.iter().any(|&b| b) {
                btns.push(ActionBtn::primary(
                    "↓/X",
                    if compact { "В банк" } else { "Забрать в банк" },
                    th.good,
                ));
            }
            if !compact {
                btns.push(ActionBtn::normal("Z", "Все очковые", th.accent));
            }
            draw_action_buttons(canvas, th, &btns);
        }

        if self.won {
            draw_gameover_card(
                canvas,
                th,
                "ПОБЕДА! 5 000 ОЧКОВ!",
                &format!("Ты собрал {} очков за {} ходов!", fmt_num(self.banked_score), self.turns),
                "Отличный расчёт риска — хочешь побить свой рекорд по числу ходов?",
                &format!("Итог: {}  ·  Рекорд: {}", fmt_num(self.banked_score), fmt_num(self.best)),
                true,
                None,
                self.t,
            );
        }

        if !self.started {
            draw_start_card(
                canvas,
                th,
                "FARKLE // ZONK",
                "Набери 5 000 очков на 6 костях — не жадничай и избегай ZONK!",
                &[
                    ("1 / 5", th.good, "Единица = 100, Пятёрка = 50, Тройки и Стрит до 3 000!"),
                    ("HOT×6", th.gold, "Сыграли все 6 костей — бросай все 6 заново с сохранением!"),
                    ("ZONK!", th.bad, "Нет ни одной очковой кости — очки раунда сгорают!"),
                ],
                &[
                    ("1-6 / ←→+↑", "Отложить (выбрать) очковые кости"),
                    ("Z", "Выбрать все очковые кости сразу"),
                    ("Space", "Бросить оставшиеся кости (риск!)"),
                    ("↓ / X", "Забрать очки раунда в банк безопасно"),
                ],
                self.t,
            );
        } else if self.show_help {
            draw_help_card(
                canvas,
                th,
                "ПРАВИЛА: FARKLE // ZONK",
                &[
                    "Цель игры — первым набрать 5 000 очков в банке.",
                    "Очковые кости (подсвечены зелёным): 1 = 100 · 5 = 50 · 3×1 = 1 000 · 3×N = N×100.",
                    "Крупные комбо: 4× = 1 000 · 5× = 2 000 · 6× = 3 000 · Стрит 1–6 = 1 500 · 3 пары = 1 500.",
                    "После каждого броска отложи минимум 1 очковую кость ([1-6] или [Z]).",
                    "Затем выбери: [↓/X] забрать очки в банк ИЛИ [Space] рискнуть и кинуть оставшиеся!",
                    "Если все 6 костей сыграли — HOT DICE (бросаешь снова все 6). Если 0 очковых — ZONK!",
                ],
            );
        }
    }

    fn score(&self) -> i64 {
        self.banked_score
    }

    fn best(&self) -> i64 {
        self.best
    }

    fn ever_played(&self) -> bool {
        self.played
    }
}
