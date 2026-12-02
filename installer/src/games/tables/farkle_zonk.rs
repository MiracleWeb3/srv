//! Farkle // Zonk — 64-bit HD wooden tavern dice tray with 6 gleaming 3D beveled dice,
//! golden HD lock frames, live scoring combo badges above selected dice ("ТРОЙКА 5 = 500",
//! "СТРИТ = 1 500"), clear Russian bank-vs-risk meter with ZONK risk %,
//! and dedicated right-side live scoring cheat-sheet panel!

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
use crate::games::tables::{die_glyph, draw_signature_table, stage_bounds, GOLD_TRIM, WOOD_RAIL};
use crate::term::Key;
use std::f32::consts::PI;

const TARGET_SCORE: i64 = 5_000;

/// Exact empirical Farkle (ZONK) probability (%) when rolling `n` dice.
fn zonk_risk_pct(dice_to_roll: usize) -> u8 {
    match dice_to_roll {
        0 | 6 => 2,
        5 => 8,
        4 => 16,
        3 => 28,
        2 => 44,
        _ => 67,
    }
}

/// Evaluates a set of Farkle dice.
/// Returns `(points, combo_label_ru, all_dice_contribute, active_cheat_mask)`.
fn eval_farkle(vals: &[u8]) -> (i64, String, bool, u16) {
    if vals.is_empty() {
        return (0, String::new(), false, 0);
    }
    let mut cnt = [0usize; 7];
    for &v in vals {
        if (1..=6).contains(&v) {
            cnt[v as usize] += 1;
        }
    }
    let n = vals.len();
    if n == 6 {
        for v in 1..=6usize {
            if cnt[v] == 6 {
                let pts = if v == 1 { 4000 } else { 3000 };
                return (
                    pts,
                    format!("ШЕСТЁРКА {} = {}", v, fmt_num(pts)),
                    true,
                    1 << 6,
                );
            }
        }
        if (1..=6).all(|v| cnt[v] == 1) {
            return (1500, "СТРИТ 1–6 = 1 500".into(), true, 1 << 7);
        }
        let triples = (1..=6).filter(|&v| cnt[v] == 3).count();
        if triples == 2 {
            return (2500, "ДВЕ ТРОЙКИ = 2 500".into(), true, 1 << 9);
        }
        let pairs = (1..=6).filter(|&v| cnt[v] == 2).count();
        let quads = (1..=6).filter(|&v| cnt[v] == 4).count();
        if pairs == 3 || (quads == 1 && pairs == 1 && cnt[1] != 4) {
            return (1500, "ТРИ ПАРЫ = 1 500".into(), true, 1 << 8);
        }
    }

    let mut pts = 0i64;
    let mut dead = 0usize;
    let mut mask = 0u16;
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
                mask |= 1 << 5;
                parts.push(format!("ПЯТЁРКА {} = {}", v, fmt_num(p)));
            }
            4 => {
                let p = if v == 1 { 2000 } else { 1000 };
                pts += p;
                mask |= 1 << 4;
                parts.push(format!("ЧЕТВЁРКА {} = {}", v, fmt_num(p)));
            }
            3 => {
                let p = if v == 1 { 1000 } else { v as i64 * 100 };
                pts += p;
                mask |= if v == 1 { 1 << 2 } else { 1 << 3 };
                parts.push(format!("ТРОЙКА {} = {}", v, fmt_num(p)));
            }
            _ => {
                if v == 1 {
                    pts += c as i64 * 100;
                    mask |= 1 << 0;
                    parts.push(format!("{}×⚀ = {}", c, c * 100));
                } else if v == 5 {
                    pts += c as i64 * 50;
                    mask |= 1 << 1;
                    parts.push(format!("{}×⚄ = {}", c, c * 50));
                } else {
                    dead += c;
                }
            }
        }
    }
    let label = if parts.is_empty() {
        String::new()
    } else {
        parts.join("  +  ")
    };
    (pts, label, dead == 0 && pts > 0, mask)
}

/// Marks every currently active (unbanked) die that can participate in a scoring combination.
fn compute_scoring_mask(dice: &[u8; 6], locked: &[bool; 6]) -> [bool; 6] {
    let mut mask = [false; 6];
    let active_vals: Vec<u8> = (0..6).filter(|&i| !locked[i]).map(|i| dice[i]).collect();
    if active_vals.len() == 6 {
        let (pts, _, all_ok, _) = eval_farkle(&active_vals);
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
    locked: [bool; 6],
    selected: [bool; 6],
    scoring: [bool; 6],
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
            dice: [1, 5, 5, 5, 3, 2],
            disp_dice: [1, 5, 5, 5, 3, 2],
            locked: [false; 6],
            selected: [false; 6],
            scoring: [true, true, true, true, false, false],
            cursor: 0,
            rolling: false,
            roll_t: 0.0,
            roll_dur: 0.50,
            flicker_acc: 0.0,
            zonk: false,
            won: false,
            hot_flash_t: 0.0,
            banner: "Отложи очковые кости [1-6 / Z], затем [Space] Бросить или [X/↓] Забрать!".into(),
            banner_col: th.gold,
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
        };
        g.scoring = compute_scoring_mask(&g.dice, &g.locked);
        g
    }

    fn selected_eval(&self) -> (i64, String, bool, u16) {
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
        let (sel_pts, _, valid, _) = self.selected_eval();
        if valid {
            self.turn_banked + sel_pts
        } else {
            self.turn_banked
        }
    }

    fn next_roll_dice_count(&self) -> usize {
        let rem = (0..6).filter(|&i| !self.locked[i] && !self.selected[i]).count();
        if rem == 0 { 6 } else { rem }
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
            let sc_vals: Vec<u8> = (0..6)
                .filter(|&i| !self.locked[i] && self.scoring[i])
                .map(|i| self.dice[i])
                .collect();
            let (pot, lbl, _, _) = eval_farkle(&sc_vals);
            if self.hot_flash_t > 0.0 {
                self.banner = format!(
                    "★ HOT DICE! Все 6 костей снова в игре! В раунде +{} (доступно +{})",
                    fmt_num(self.turn_banked),
                    fmt_num(pot)
                );
                self.banner_col = self.theme.gold;
            } else {
                self.banner = format!(
                    "Доступно: {} · Выбери [1-6 / Z], затем [Space] Бросить или [X/↓] Забрать!",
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
        let (pts, lbl, valid, _) = self.selected_eval();
        if !self.any_selected() {
            self.banner = "Выбери хотя бы одну очковую кость ([1-6] или [Z] все очковые)".into();
            self.banner_col = self.theme.gold;
        } else if valid {
            self.banner = format!(
                "Выбрано: {} · В раунде: +{} · [Space] Бросить · [X/↓] Забрать!",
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
            let (pts, lbl, _, _) = self.selected_eval();
            self.banner = format!(
                "Отложены все очковые: {} · В раунде: +{} · [Space] Бросить / [X/↓] Забрать!",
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
            self.select_all_scoring(sfx);
            return;
        }
        let (sel_pts, _, valid, _) = self.selected_eval();
        if !valid || sel_pts <= 0 {
            self.banner = "Сначала сними неочковые кости (очковые подсвечены зелёным)!".into();
            self.banner_col = self.theme.bad;
            sfx.play(SfxKind::Hit);
            return;
        }

        self.turn_banked += sel_pts;
        for i in 0..6 {
            if self.selected[i] {
                self.locked[i] = true;
                self.selected[i] = false;
            }
        }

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
            for i in 0..6 {
                if !self.locked[i] && self.scoring[i] {
                    self.selected[i] = true;
                }
            }
        }
        let (sel_pts, _, valid, _) = self.selected_eval();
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

    /// Renders the dedicated right-side scoring cheat-sheet panel, highlighting active combos in gold!
    fn render_cheat_panel(
        &self,
        canvas: &mut PixelCanvas,
        rx: usize,
        top: usize,
        rw: usize,
        rh: usize,
        active_mask: u16,
        next_dice: usize,
    ) {
        let th = &self.theme;
        let bg = lerp_rgb(rgb(38, 26, 18), th.panel, 0.52);
        canvas.draw_panel(rx, top, rw, rh, bg, GOLD_TRIM, Some(("ТАБЛИЦА ОЧКОВ", th.gold)), false);

        let entries: [(u16, &str, &str); 10] = [
            (1 << 0, "⚀  Единица", "100"),
            (1 << 1, "⚄  Пятёрка", "50"),
            (1 << 2, "3× ⚀  Тройка 1", "1 000"),
            (1 << 3, "3× N  Тройка N", "N×100"),
            (1 << 4, "4× N  Четвёрка", "1 000"),
            (1 << 5, "5× N  Пятёрка", "2 000"),
            (1 << 6, "6× N  Шестёрка", "3 000"),
            (1 << 7, "1-2-3-4-5-6 Стрит", "1 500"),
            (1 << 8, "3 пары (напр. 224466)", "1 500"),
            (1 << 9, "2 тройки сразу", "2 500"),
        ];

        let inner_w = rw.saturating_sub(4);
        let mut row = top + 2;
        for &(bit, name, pts) in &entries {
            if row + 3 >= top + rh {
                break;
            }
            let hit = (active_mask & bit) != 0;
            let row_bg = if hit { lerp_rgb(bg, th.gold, 0.25) } else { bg };
            if hit {
                canvas.fill_cell_rect(rx + 1, row, rw.saturating_sub(2), 1, row_bg);
            }
            let name_trim = if rw < 32 {
                match bit {
                    b if b == (1 << 8) => "3 пары",
                    b if b == (1 << 7) => "Стрит 1–6",
                    _ => name,
                }
            } else {
                name
            };
            canvas.put_text_clipped(
                rx + 2,
                row,
                inner_w.saturating_sub(pts.chars().count() + 1),
                name_trim,
                if hit { th.gold } else { th.text },
                Some(row_bg),
                hit,
            );
            let px = (rx + rw - 2).saturating_sub(pts.chars().count());
            canvas.put_text(
                px,
                row,
                pts,
                if hit { rgb(255, 250, 224) } else { th.gold },
                Some(row_bg),
                true,
            );
            row += if rh >= 28 { 2 } else { 1 };
        }

        // Bottom risk & Hot Dice box inside cheat-sheet panel
        if top + rh >= row + 3 {
            let risk = zonk_risk_pct(next_dice);
            let risk_col = if risk >= 44 {
                th.bad
            } else if risk >= 25 {
                th.warn
            } else {
                th.good
            };
            let hot_r = (top + rh).saturating_sub(3);
            let risk_r = (top + rh).saturating_sub(2);
            canvas.put_text_centered(
                rx + 1,
                rw.saturating_sub(2),
                hot_r,
                "★ HOT DICE: все 6 → снова 6!",
                th.gold,
                Some(bg),
                true,
            );
            let risk_s = format!("Бросок {} шт. · Риск ZONK: {}%", next_dice, risk);
            canvas.put_text_centered(
                rx + 1,
                rw.saturating_sub(2),
                risk_r,
                &risk_s,
                risk_col,
                Some(bg),
                true,
            );
        }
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
        let pulse = 0.5 + 0.5 * (self.t * 5.0).sin();

        // Warm oak & mahogany tavern dice tray backdrop
        draw_signature_table(
            canvas,
            th,
            rgb(56, 37, 23),
            rgb(22, 14, 9),
            WOOD_RAIL,
        );

        let on_table = self.live_round_points();
        let stats = [
            ("В БАНКЕ:", format!("{} / {}", fmt_num(self.banked_score), fmt_num(TARGET_SCORE)), th.gold),
            ("В РАУНДЕ:", format!("+{}", fmt_num(on_table)), if on_table > 0 { th.good } else { th.muted }),
            ("ХОД:", format!("#{}", self.turns), th.accent2),
            ("РЕКОРД:", fmt_num(self.best), th.text),
        ];
        draw_top_stats(canvas, th, "FARKLE // ZONK", &stats, None);

        draw_turn_banner(canvas, th, 2, &self.banner, self.banner_col);

        let (stage_top, stage_bot) = stage_bounds(h);
        let stage_h = stage_bot - stage_top;

        let table_w = w.saturating_sub(8).clamp(58, 240);
        let tx0 = (w.saturating_sub(table_w)) / 2;

        // Balanced zoomed-out 2-column split on medium/wide screens: Left Tray + Right Scoring Cheat-Sheet!
        let show_side_panel = table_w >= 92 && stage_h >= 16;
        let side_w = if show_side_panel {
            ((table_w * 28) / 100).clamp(28, 42)
        } else {
            0
        };
        let main_w = if show_side_panel {
            table_w.saturating_sub(side_w + 2)
        } else {
            table_w
        };

        let (sel_pts, sel_lbl, sel_valid, sel_mask) = self.selected_eval();
        let next_dice = self.next_roll_dice_count();
        let risk = zonk_risk_pct(next_dice);

        // --- 1. TOP BANK-VS-RISK METER PANEL ---
        let hud_h = if stage_h >= 28 { 6 } else { 4 };
        let hud_bg = lerp_rgb(rgb(38, 26, 18), th.panel, 0.55);
        canvas.draw_panel(tx0, stage_top, main_w, hud_h, hud_bg, GOLD_TRIM, None, false);

        let bar_x = (tx0 + 3) as i32;
        let bar_w = (main_w.saturating_sub(6)) as i32;
        let bar_y = ((stage_top + 1) * 2 + 1) as i32;
        let frac_bank = (self.banked_score as f32 / TARGET_SCORE as f32).clamp(0.0, 1.0);
        let frac_total = ((self.banked_score + on_table) as f32 / TARGET_SCORE as f32).clamp(0.0, 1.0);
        draw_bar_px(canvas, bar_x, bar_y, bar_w, 2, frac_total, th.gold, th.accent, rgb(28, 20, 16));
        draw_bar_px(canvas, bar_x, bar_y, bar_w, 2, frac_bank, th.good, th.gold, rgb(28, 20, 16));
        if frac_total > frac_bank {
            let x_b = bar_x + ((bar_w as f32) * frac_bank).round() as i32;
            let x_t = bar_x + ((bar_w as f32) * frac_total).round() as i32;
            if x_t > x_b {
                let pend_col = lerp_rgb(th.gold, rgb(255, 248, 204), 0.35 * pulse);
                canvas.fill_rect_px(x_b, bar_y, x_t - x_b, 2, pend_col);
            }
        }

        // Clear Russian Bank-vs-Risk line!
        let meter_txt = if self.zonk {
            "✖  ZONK! Очки раунда сгорели — жми [Space] для нового хода  ✖".into()
        } else if self.hot_flash_t > 0.0 {
            format!("★  HOT DICE (×{})! В РАУНДЕ: +{}  ·  ВСЕ 6 КОСТЕЙ В ИГРЕ!  ★", self.hot_dice_streak, fmt_num(on_table))
        } else if self.any_selected() && !sel_valid {
            "⚠  Выбрана неочковая кость — сними её чтобы бросить или забрать!".into()
        } else if main_w >= 76 {
            format!(
                "В БАНКЕ: {} · В РАУНДЕ: +{} · РИСК ZONK: {}% · [Space] Бросить · [X/↓] Забрать",
                fmt_num(self.banked_score),
                fmt_num(on_table),
                risk
            )
        } else {
            format!(
                "В БАНКЕ: {} · В РАУНДЕ: +{} · [Space] Бросить · [X/↓] Забрать",
                fmt_num(self.banked_score),
                fmt_num(on_table)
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
            main_w.saturating_sub(4),
            stage_top + hud_h - 2,
            &meter_txt,
            prev_col,
            Some(hud_bg),
            true,
        );

        // --- 2. SPACIOUS WOODEN DICE TRAY WITH 6 GLEAMING 3D HD DICE ---
        let tray_top = stage_top + hud_h + 1;
        let bottom_cheat_h = if !show_side_panel && stage_h >= 24 { 3 } else { 0 };
        let tray_bot = stage_bot.saturating_sub(bottom_cheat_h).max(tray_top + 8);
        let tray_h = tray_bot - tray_top;
        let tray_bg = lerp_rgb(rgb(36, 62, 42), rgb(52, 34, 22), 0.48);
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
            main_w,
            tray_h,
            tray_bg,
            tray_bdr,
            Some(("ДУБОВЫЙ ЛОТОК · 6 КОСТЕЙ", th.gold)),
            self.zonk || self.hot_flash_t > 0.0,
        );

        // Warm tavern lantern spotlight across the wooden dice tray
        let tray_hcx = ((tx0 + main_w / 2) * 2) as i32;
        let tray_hcy = ((tray_top + tray_h / 2) * 2) as i32;
        canvas.radial_glow_hd(
            tray_hcx,
            tray_hcy,
            (main_w as i32 * 55) / 100,
            (tray_h as i32 * 55) / 100,
            rgb(236, 186, 102),
            0.14,
        );

        let tray_ph = (tray_h.saturating_sub(2) * 2) as i32;
        let show_big = tray_h >= 16 && main_w >= 68;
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
            let sc = if tray_h >= 24 && main_w >= 118 { 2 } else { 1 };
            draw_big_centered(
                canvas,
                (tx0 + main_w / 2) as i32,
                ((tray_top + 2) * 2) as i32,
                &big_txt,
                sc,
                sc,
                c_top,
                c_bot,
                true,
            );
        }

        // 6 GLEAMING HD 3D BEVELED DICE across the tray!
        let inner_w = (main_w as i32 - 8).max(46);
        let die_size = ((tray_ph as f32 * if show_big { 0.36 } else { 0.48 }).round() as i32)
            .min((inner_w / 6) - 3)
            .clamp(8, 20);
        let slot_w = (inner_w / 6).max(die_size + 2);
        let total_span = slot_w * 5;
        let start_cx = (tx0 + main_w / 2) as i32 - total_span / 2;
        let base_cy = if show_big {
            let sc = if tray_h >= 24 && main_w >= 118 { 2 } else { 1 };
            let big_bot_y = ((tray_top + 2) * 2) as i32 + 7 * sc + 6;
            let tray_bot_y = (tray_bot * 2) as i32 - 8;
            (big_bot_y + tray_bot_y) / 2
        } else {
            ((tray_top + 1) * 2) as i32 + tray_ph / 2 + 1
        };

        // Live scoring combo badge centered directly above selected dice!
        if !self.rolling && !self.zonk && sel_valid && !sel_lbl.is_empty() {
            let mut sum_x = 0i32;
            let mut sel_n = 0i32;
            for i in 0..6 {
                if !self.locked[i] && self.selected[i] {
                    sum_x += start_cx + i as i32 * slot_w;
                    sel_n += 1;
                }
            }
            if sel_n > 0 {
                let mid_x = (sum_x / sel_n) as usize;
                let badge = format!("★ {} ★", sel_lbl);
                let bw = badge.chars().count() + 2;
                let bx = mid_x
                    .saturating_sub(bw / 2)
                    .clamp(tx0 + 2, (tx0 + main_w).saturating_sub(bw + 2).max(tx0 + 2));
                let badge_r = (((base_cy - die_size / 2 - 7).max(((tray_top + 1) * 2) as i32)) / 2) as usize;
                canvas.put_pill(bx, badge_r, &badge, th.bg, th.gold, true);
            }
        }

        for i in 0..6 {
            let cx = start_cx + i as i32 * slot_w;
            let hcx = cx * 2 + 1;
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

            let sw = die_size * 2;
            // Golden HD lock frames & volumetric glow halos around selected/locked dice!
            if is_sel || is_locked {
                let glow_c = if is_sel && !sel_valid { th.bad } else { rgb(252, 214, 96) };
                canvas.radial_glow_hd(
                    hcx,
                    cy,
                    sw / 2 + 7,
                    die_size / 2 + 4,
                    glow_c,
                    if is_sel { 0.30 + 0.14 * pulse } else { 0.16 },
                );
                let frame_c = if is_sel && !sel_valid {
                    th.bad
                } else if is_sel {
                    lerp_rgb(GOLD_TRIM, rgb(255, 250, 212), pulse)
                } else {
                    scale_rgb(GOLD_TRIM, 0.72)
                };
                canvas.stroke_rect_hd(
                    hcx - sw / 2 - 3,
                    cy - die_size / 2 - 2,
                    sw + 6,
                    die_size + 4,
                    frame_c,
                );
                canvas.stroke_rect_hd(
                    hcx - sw / 2 - 4,
                    cy - die_size / 2 - 2,
                    sw + 8,
                    die_size + 4,
                    scale_rgb(frame_c, 0.55),
                );
            } else if is_score {
                // Soft emerald glow bar beneath auto-detected scoring dice
                canvas.fill_rect_hd(hcx - sw / 2, cy + die_size / 2 + 2, sw, 1, th.good);
            }

            // Crisp cyan cursor focus frame
            if is_cur {
                canvas.stroke_rect_hd(
                    hcx - sw / 2 - 5,
                    cy - die_size / 2 - 3,
                    sw + 10,
                    die_size + 6,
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
                    if narrow { format!("[{}]★", i + 1) } else { format!("[{}] ОТЛОЖ", i + 1) },
                    th.bg,
                    if sel_valid { th.gold } else { th.bad },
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
                (format!("[{}] {}", i + 1, die_glyph(self.disp_dice[i])), th.muted, tray_bg)
            };
            let tw = tag.chars().count() + 2;
            let lx = (cx as usize).saturating_sub(tw / 2);
            if is_locked || is_sel || is_score {
                canvas.put_pill(lx, lbl_row, &tag, tag_fg, tag_bg, true);
            } else {
                canvas.put_text(lx + 1, lbl_row, &tag, tag_fg, Some(tray_bg), is_cur);
            }
        }

        // --- 3. RIGHT-SIDE SCORING CHEAT-SHEET PANEL (or compact bottom strip on narrow terminals) ---
        if show_side_panel {
            let rx = tx0 + main_w + 2;
            self.render_cheat_panel(canvas, rx, stage_top, side_w, stage_h, sel_mask, next_dice);
        } else if bottom_cheat_h >= 3 && tray_bot + 2 <= stage_bot {
            let cheat_r = tray_bot + 1;
            let cheat = "ОЧКИ: ⚀=100 · ⚄=50 · 3×⚀=1 000 · 3×N=N×100 · 4×=1 000 · Стрит 1–6=1 500 · 3 пары=1 500 · 2 тройки=2 500";
            canvas.put_text_centered(tx0, table_w, cheat_r, cheat, th.muted, None, false);
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        // Action Buttons (honest keys matching term.rs!)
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
                    "X/↓",
                    if compact { "Забрать" } else { "Забрать в банк" },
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
                    ("X / ↓", "Забрать очки раунда в банк безопасно"),
                ],
                self.t,
            );
        } else if self.show_help {
            draw_help_card(
                canvas,
                th,
                "ПРАВИЛА: FARKLE // ZONK",
                &[
                    "Цель игры — набрать 5 000 очков в банке за минимальное число ходов.",
                    "Очковые кости (подсвечены зелёным): ⚀=100 · ⚄=50 · 3×⚀=1 000 · 3×N=N×100.",
                    "Крупные комбо: 4×=1 000 · 5×=2 000 · 6×=3 000 · Стрит 1–6=1 500 · 3 пары=1 500.",
                    "После броска отложи минимум 1 очковую кость ([1-6] или [Z]).",
                    "Затем выбери: [X/↓] забрать в банк ИЛИ [Space] рискнуть и кинуть оставшиеся!",
                    "Если все 6 костей сыграли — HOT DICE (снова 6 костей). Если 0 очковых — ZONK!",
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
