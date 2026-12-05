//! Farkle // Zonk — 64-bit HD wooden tavern dice tray with 6 gleaming 3D beveled dice,
//! golden HD lock frames, live scoring combo badges above selected dice ("ТРОЙКА 5 = 500",
//! "СТРИТ = 1 500"), clear Russian bank-vs-risk meter with ZONK risk %,
//! and dedicated right-side live scoring cheat-sheet panel!

use crate::audio::{Sfx, SfxKind};
use crate::engine::builders::{CardHud, Table3D};
use crate::engine::canvas::PixelCanvas;
use crate::engine::font::draw_big_centered;
use crate::engine::kits::draw_die_px;
use crate::engine::lighting::{MaterialRamp, PointLight, ShadowCaster, Vec3};
use crate::engine::mesh3d::{mesh_box, mesh_chip_stack, mesh_die};
use crate::engine::particles::ParticlePool3D;
use crate::engine::scene::{AsciiScene, HudAlign, HudBox, HudText};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_bar_px, draw_gameover_card, draw_help_card, draw_start_card,
    draw_top_stats, draw_turn_banner, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::tables::{
    die_glyph, draw_signature_table, hud_banner, hud_help_overlay, hud_start_overlay, stage_bounds,
    ZoomCtrl, GOLD_TRIM, WOOD_RAIL,
};
use crate::i18n::{tr, Lang};
use crate::input::{HitAction, HitRegion};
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
    lang: Lang,
    zoom: ZoomCtrl,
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
    banner_en: String,
    banner_col: Rgb,

    particles: ParticlePool,
    particles3d: ParticlePool3D,
    popups: PopupManager,
}

impl FarkleGame {
    fn new(w: usize, h: usize) -> Self {
        let th = THEMES[3];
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
            banner_en: "Click scoring dice [1-6 / Z] to hold, then [Space] Roll or [X] Bank!".into(),
            banner_col: th.gold,
            particles: ParticlePool::new(),
            particles3d: ParticlePool3D::new(),
            popups: PopupManager::new(),
        };
        g.scoring = compute_scoring_mask(&g.dice, &g.locked);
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
            if lost > 0 {
                self.set_banner(
                    format!("ZONK! Ни одной очковой кости — сгорело +{} очков! Жми [Space] для нового хода", fmt_num(lost)),
                    format!("ZONK! No scoring dice — lost +{} turn points! Press [Space] for next turn", fmt_num(lost)),
                    self.theme.bad,
                );
            } else {
                self.set_banner(
                    "ZONK! Ни одной очковой кости — ход переходит дальше! [Space] Бросить заново",
                    "ZONK! No scoring dice — turn busted! Press [Space] to roll again",
                    self.theme.bad,
                );
            }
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
            self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(0.0, 0.85, 0.4), 28, self.theme.bad);
            sfx.play(SfxKind::Crash);
        } else {
            let sc_vals: Vec<u8> = (0..6)
                .filter(|&i| !self.locked[i] && self.scoring[i])
                .map(|i| self.dice[i])
                .collect();
            let (pot, lbl, _, _) = eval_farkle(&sc_vals);
            if self.hot_flash_t > 0.0 {
                self.set_banner(
                    format!("★ HOT DICE! Все 6 костей снова в игре! В раунде +{} (доступно +{})", fmt_num(self.turn_banked), fmt_num(pot)),
                    format!("★ HOT DICE! All 6 dice unlocked! Turn pot +{} (available +{})", fmt_num(self.turn_banked), fmt_num(pot)),
                    self.theme.gold,
                );
            } else {
                self.set_banner(
                    format!("Доступно: {} · Выбери [1-6 / Z], затем [Space] Бросить или [X/↓] Забрать!", lbl),
                    format!("Available: +{} pts · Click dice [1-6 / Z], then [Space] Roll or [X] Bank!", fmt_num(pot)),
                    self.theme.good,
                );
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
            self.set_banner(
                "Выбери хотя бы одну очковую кость ([1-6] или [Z] все очковые)",
                "Select at least one scoring die (click dice [1-6] or [Z] all scoring)",
                self.theme.gold,
            );
        } else if valid {
            self.set_banner(
                format!("Выбрано: {} · В раунде: +{} · [Space] Бросить · [X/↓] Забрать!", lbl, fmt_num(self.turn_banked + pts)),
                format!("Held: +{} pts · Turn total: +{} · [Space] Roll · [X] Bank!", fmt_num(pts), fmt_num(self.turn_banked + pts)),
                self.theme.good,
            );
        } else {
            self.set_banner(
                "В выборе есть неочковая кость! Оставь только подсвеченные очковые.",
                "Selection includes a non-scoring die! Keep only highlighted scoring dice.",
                self.theme.warn,
            );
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
            self.set_banner(
                format!("Отложены все очковые: {} · В раунде: +{} · [Space] Бросить / [X/↓] Забрать!", lbl, fmt_num(self.turn_banked + pts)),
                format!("Held all scoring dice (+{}) · Turn pot: +{} · [Space] Roll / [X] Bank!", fmt_num(pts), fmt_num(self.turn_banked + pts)),
                self.theme.good,
            );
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
            self.set_banner(
                "Сначала сними неочковые кости (очковые подсвечены зелёным)!",
                "Unselect non-scoring dice first (scoring dice glow emerald/gold)!",
                self.theme.bad,
            );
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
            self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(0.0, 1.1, 0.0), 40, self.theme.gold);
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
            self.set_banner(
                "Убери неочковые кости прежде чем забрать очки в банк!",
                "Remove non-scoring dice before banking your turn score!",
                self.theme.bad,
            );
            sfx.play(SfxKind::Hit);
            return;
        }
        let gain = self.turn_banked + if valid { sel_pts } else { 0 };
        if gain <= 0 {
            self.set_banner(
                "Нет выбранных очковых костей для сохранения!",
                "No scoring dice selected to bank!",
                self.theme.warn,
            );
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
        self.particles3d.spawn_sparks(&mut self.rng, Vec3::new(0.0, 0.9, -0.4), 32, self.theme.gold);
        self.popups.push(
            (self.w / 2) as f32,
            (self.h / 2) as f32,
            format!("+{} в банк!", fmt_num(gain)),
            self.theme.bg,
            self.theme.good,
        );

        if self.banked_score >= TARGET_SCORE {
            self.won = true;
            self.set_banner(
                format!("ПОБЕДА! Цель {} достигнута за {} ходов! Итого: {}", fmt_num(TARGET_SCORE), self.turns, fmt_num(self.banked_score)),
                format!("VICTORY! Reached {} target in {} turns! Final: {}", fmt_num(TARGET_SCORE), self.turns, fmt_num(self.banked_score)),
                self.theme.gold,
            );
            sfx.play(SfxKind::Win);
        } else {
            self.turns += 1;
            self.set_banner(
                format!("Забрано +{} в банк! Всего: {} / {} · Новый бросок 6 костей!", fmt_num(gain), fmt_num(self.banked_score), fmt_num(TARGET_SCORE)),
                format!("Banked +{}! Total: {} / {} · Rolling 6 fresh dice!", fmt_num(gain), fmt_num(self.banked_score), fmt_num(TARGET_SCORE)),
                self.theme.good,
            );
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
                    self.launch_roll(true, sfx);
                    return;
                }
                self.played = true;
                if (10..=15).contains(&id) {
                    self.toggle_die((id - 10) as usize, sfx);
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
        self.zoom.step(dt);
        if self.hot_flash_t > 0.0 {
            self.hot_flash_t = (self.hot_flash_t - dt).max(0.0);
        }
        self.particles.step(dt);
        self.particles3d.step(dt);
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

    fn render_scene(&self, scene: &mut AsciiScene) {
        let th = self.theme;
        let lang = self.lang;
        let pulse = 0.5 + 0.5 * (self.t * 5.0).sin();

        // Warm tavern felt 3D dice tray with oak rails & amber lantern light
        Table3D::setup(
            scene,
            th,
            if self.zonk { rgb(82, 34, 38) } else { rgb(42, 86, 56) },
            rgb(122, 74, 42),
            if self.zonk { rgb(252, 114, 114) } else { rgb(255, 214, 132) },
            11,
            6,
        );
        scene.camera.zoom = self.zoom.current;
        scene.camera.target = Vec3::new(0.0, 0.25, 0.35);

        let p = if self.rolling {
            (self.roll_t / self.roll_dur).clamp(0.0, 1.0)
        } else {
            1.0
        };

        // Six volumetric 3D `mesh_die` dice with glowing golden highlight under held/selected dice + cast shadows!
        let mut die_hit_rects: [(f32, f32); 6] = [(0.5, 0.5); 6];
        for i in 0..6 {
            let x = -4.25 + i as f32 * 1.70;
            let locked = self.locked[i];
            let selected = self.selected[i];
            let scoring = !locked && self.scoring[i] && !self.rolling;
            let focused = self.cursor == i && !locked;

            let (y, z, rx, ry, rz) = if locked {
                (0.46, -1.65, 0.0, 0.0, 0.0)
            } else if self.rolling {
                let phase = p * PI * 3.2 + i as f32 * 0.85;
                let hop = phase.sin().abs() * 1.85 * (1.0 - p);
                let sp = (1.0 - p) * 14.0;
                (0.50 + hop, 0.65 + phase.cos() * 0.45 * (1.0 - p), sp + i as f32, sp * 1.3, sp * 0.85)
            } else if selected {
                (0.74 + 0.05 * pulse, -0.25, 0.0, (self.t * 0.8 + i as f32).sin() * 0.08, 0.0)
            } else {
                (0.48, 0.85, 0.0, ((i as f32 - 2.5) * 0.10), 0.0)
            };

            let dp = Vec3::new(x, y, z);

            // Golden glowing pedestal pad underneath held / selected / locked dice!
            if selected || locked || focused {
                let pad_col = if selected {
                    lerp_rgb(GOLD_TRIM, rgb(255, 250, 210), 0.35 * pulse)
                } else if locked {
                    rgb(176, 138, 66)
                } else {
                    th.accent2
                };
                let pad = mesh_box(1.16, 0.08, 1.16, 2, pad_col, MaterialRamp::Emissive, if selected { 0.80 } else { 0.38 });
                scene.emit_mesh(&pad, Vec3::new(x, 0.05, z), 0.0, 1.0, 0.72, None);
                if selected {
                    scene.add_light(PointLight {
                        pos: Vec3::new(x, 1.15, z),
                        color: GOLD_TRIM,
                        radius: 2.8,
                        intensity: 1.15 + 0.35 * pulse,
                    });
                    scene.emit_world_glow(dp, 1.45, GOLD_TRIM, 0.34 + 0.10 * pulse);
                }
            } else if scoring {
                scene.emit_world_glow(dp, 1.15, th.good, 0.22);
            }

            scene.add_shadow(ShadowCaster {
                pos: Vec3::new(x, 0.0, z),
                radius: (0.68 - (y - 0.48).max(0.0) * 0.14).clamp(0.32, 0.72),
                height: 0.95 + (y - 0.48).max(0.0) * 0.4,
            });

            let body_col = if self.zonk && !locked {
                rgb(218, 138, 146)
            } else if selected {
                rgb(255, 246, 206)
            } else if locked {
                rgb(176, 174, 168)
            } else if scoring {
                rgb(236, 252, 232)
            } else {
                rgb(242, 234, 218)
            };
            let pip_col = if self.disp_dice[i] == 1 || self.disp_dice[i] == 5 {
                rgb(206, 52, 64)
            } else {
                rgb(36, 42, 58)
            };
            let dmesh = mesh_die(self.disp_dice[i], rx, ry, rz, body_col, pip_col);
            scene.emit_mesh(&dmesh, dp, 0.0, 1.05, 0.76, None);

            // Project 3D die screen position for direct mouse click hit-testing!
            let (sx, sy, _) = scene.camera.project(dp, scene.view_w, scene.view_h);
            die_hit_rects[i] = (
                (sx / scene.view_w.max(1.0)).clamp(0.04, 0.96),
                (sy / scene.view_h.max(1.0)).clamp(0.18, 0.70),
            );
        }

        // Banked progress chip stack in back-right tray corner
        let prog_layers = ((self.banked_score / 500).clamp(1, 9)) as usize;
        if self.banked_score > 0 || self.turn_banked > 0 {
            let sp = Vec3::new(5.15, 0.05, -2.05);
            scene.add_shadow(ShadowCaster { pos: sp, radius: 0.45, height: 0.25 + prog_layers as f32 * 0.11 });
            let stack = mesh_chip_stack(prog_layers, GOLD_TRIM);
            scene.emit_mesh(&stack, sp, 0.0, 1.0, 0.74, None);
        }

        self.particles3d.render(scene);

        // Register direct 3D die click regions (below HUD buttons so HUD wins on overlap)
        if self.started && !self.show_help && !self.rolling && !self.zonk && !self.won {
            for (i, &(nx, ny)) in die_hit_rects.iter().enumerate() {
                if !self.locked[i] {
                    scene.push_hit(HitRegion {
                        x: (nx - 0.055).clamp(0.0, 0.89),
                        y: (ny - 0.075).clamp(0.14, 0.60),
                        w: 0.11,
                        h: 0.15,
                        action: HitAction::Custom(10 + i as u32),
                        hover_label: Some(format!("[{}] {}", i + 1, die_glyph(self.disp_dice[i]))),
                    });
                }
            }
        }

        // --- CRISP BILINGUAL HUD & CLICKABLE HIT REGIONS ---
        let on_table = self.live_round_points();
        let next_dice = self.next_roll_dice_count();
        let risk = zonk_risk_pct(next_dice);
        CardHud::top_bar(
            scene,
            th,
            "FARKLE // ZONK",
            format!(
                "{}: {} / {}  ·  {}: +{}",
                tr(lang, "БАНК", "BANK"),
                fmt_num(self.banked_score),
                fmt_num(TARGET_SCORE),
                tr(lang, "РАУНД", "TURN"),
                fmt_num(on_table)
            ),
            format!(
                "{} #{}  ·  ZONK: {}%",
                tr(lang, "ХОД", "TURN"),
                self.turns,
                risk
            ),
        );
        hud_banner(scene, th, self.banner_text(), self.banner_col);

        // Compact scoring cheat-sheet strip (top-left)
        scene.hud_box(HudBox {
            x: 0.015,
            y: 0.138,
            w: 0.56,
            h: 0.052,
            bg: th.panel,
            border: Some(th.border),
            alpha: 0.84,
            radius: 5.0,
        });
        scene.hud_text(HudText {
            x: 0.028,
            y: 0.164,
            text: tr(
                lang,
                "⚀=100 · ⚄=50 · 3×⚀=1000 · 3×N=N00 · Стрит=1500 · 3 пары=1500",
                "⚀=100 · ⚄=50 · 3×⚀=1000 · 3×N=N00 · Straight=1500 · 3 Pairs=1500",
            )
            .into(),
            color: th.gold,
            size: 11.5,
            bold: false,
            align: HudAlign::Left,
        });

        // Row 1 (y = 0.735): 6 individual clickable die hold toggle buttons!
        let dw = 0.155;
        for i in 0..6 {
            let locked = self.locked[i];
            let selected = self.selected[i];
            let scoring = !locked && self.scoring[i];
            let tag = if locked {
                tr(lang, "ЗАКР", "LOCK")
            } else if selected {
                tr(lang, "ОТЛ ★", "HELD ★")
            } else if scoring {
                tr(lang, "ОЧКИ", "SCORE")
            } else {
                "—"
            };
            let lbl = format!("[{}] {} {}", i + 1, die_glyph(self.disp_dice[i]), tag);
            let accent = if locked {
                th.muted
            } else if selected {
                th.gold
            } else if scoring {
                th.good
            } else {
                th.border
            };
            scene.hud_button(
                0.016 + i as f32 * (dw + 0.007),
                0.735,
                dw,
                0.066,
                lbl,
                HitAction::Custom(10 + i as u32),
                accent,
                selected || self.cursor == i,
            );
        }

        // Row 2 (y = 0.825): Select All Scoring [Z] · Roll [Space] · Bank [X]
        if self.won {
            scene.hud_button(
                0.28,
                0.85,
                0.44,
                0.076,
                tr(lang, "[Space] НОВАЯ ПАРТИЯ", "[Space] NEW MATCH"),
                HitAction::Key(Key::Space),
                th.gold,
                true,
            );
        } else if self.zonk {
            scene.hud_button(
                0.26,
                0.85,
                0.48,
                0.076,
                tr(lang, "[Space] ZONK — НОВЫЙ ХОД", "[Space] ZONK — NEXT TURN"),
                HitAction::Key(Key::Space),
                th.bad,
                true,
            );
        } else {
            scene.hud_button(
                0.016,
                0.84,
                0.28,
                0.072,
                tr(lang, "[Z] ВСЕ ОЧКОВЫЕ", "[Z] HOLD SCORING"),
                HitAction::Key(Key::Action),
                th.accent2,
                false,
            );
            scene.hud_button(
                0.312,
                0.84,
                0.35,
                0.072,
                if self.any_selected() {
                    format!(
                        "[Space] {} ({})",
                        tr(lang, "БРОСИТЬ", "ROLL"),
                        next_dice
                    )
                } else {
                    tr(lang, "[Space] БРОСИТЬ / ВЫБРАТЬ", "[Space] ROLL / SELECT").into()
                },
                HitAction::Key(Key::Space),
                th.gold,
                true,
            );
            scene.hud_button(
                0.678,
                0.84,
                0.306,
                0.072,
                format!(
                    "[X] {} (+{})",
                    tr(lang, "ЗАБРАТЬ", "BANK"),
                    fmt_num(on_table)
                ),
                HitAction::Key(Key::Alt),
                th.good,
                on_table > 0,
            );
        }

        if !self.started {
            hud_start_overlay(
                scene,
                th,
                lang,
                "FARKLE // ZONK",
                tr(
                    lang,
                    "Шесть 3D-костей на тёплом сукне — собери 5 000 очков и избегай ZONK!",
                    "Six 3D dice on warm tavern felt — lock scoring combos to reach 5,000 without Zonking!",
                ),
                &[
                    tr(lang, "⚀=100 · ⚄=50 · Тройки, Четвёрки, Стрит 1–6 до 4 000!", "⚀=100 · ⚄=50 · Triples, Quads & 1–6 Straight up to 4,000!"),
                    tr(lang, "HOT DICE: сыграли все 6 костей — бросай все 6 заново!", "HOT DICE: score all 6 dice to unlock a fresh 6-die roll!"),
                    tr(lang, "Кликай отдельные кости чтобы отложить, [Space] Бросить, [X] Забрать", "Click individual dice to hold, [Space] Roll, [X] Bank score"),
                ],
            );
        } else if self.show_help {
            hud_help_overlay(
                scene,
                th,
                lang,
                tr(lang, "ПРАВИЛА: FARKLE // ZONK", "RULES: FARKLE // ZONK"),
                &[
                    tr(lang, "Цель: набрать 5 000 очков в банке за минимум ходов.", "Goal: bank 5,000 points in as few turns as possible."),
                    tr(lang, "Отложи минимум 1 очковую кость ([1-6] / клик или [Z] все).", "Hold at least 1 scoring die ([1-6] / click or [Z] all)."),
                    tr(lang, "Реши: [X] ЗАБРАТЬ в банк или [Space] рискнуть оставшимися!", "Decide: [X] BANK safely or [Space] risk rolling remaining dice!"),
                    tr(lang, "0 очковых на броске = ZONK (очки текущего хода сгорают).", "No scoring dice rolled = ZONK (current turn points lost)."),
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
