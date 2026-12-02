//! Symbolic Debt — 5×4 Roguelike Slot-Deckbuilder (Luck Be a Landlord style):
//! Native 32/64-bit HD Phong-shaded icons (`draw_hd_icon`), beveled luxury slot reels,
//! glowing anti-aliased synergy beams (`aa_line_hd` + `radial_glow_hd`) with animated energy sparks,
//! 13 deep combo symbols, rent progress gauge, and 3-card Russian HD symbol draft.

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::hd::{draw_hd_icon, HD_OUTLINE};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_start_card, draw_top_stats,
    fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
use crate::games::cards::{draw_beveled_box_hd, draw_felt_backdrop, play_bottom_row, FeltStyle};
use crate::term::Key;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sym {
    Coin,
    Key,
    Chest,
    Cat,
    Milk,
    Diamond,
    Emerald,
    Crown,
    Star,
    Bee,
    Flower,
    Skull,
    Bomb,
}

impl Sym {
    const ALL: [Sym; 13] = [
        Sym::Coin,
        Sym::Key,
        Sym::Chest,
        Sym::Cat,
        Sym::Milk,
        Sym::Diamond,
        Sym::Emerald,
        Sym::Crown,
        Sym::Star,
        Sym::Bee,
        Sym::Flower,
        Sym::Skull,
        Sym::Bomb,
    ];

    fn icon_key(self) -> &'static str {
        match self {
            Sym::Coin => "coin",
            Sym::Key => "key",
            Sym::Chest => "chest",
            Sym::Cat => "cat",
            Sym::Milk => "milk",
            Sym::Diamond => "diamond",
            Sym::Emerald => "emerald",
            Sym::Crown => "crown",
            Sym::Star => "star",
            Sym::Bee => "bee",
            Sym::Flower => "flower",
            Sym::Skull => "skull",
            Sym::Bomb => "bomb",
        }
    }

    fn name_ru(self) -> &'static str {
        match self {
            Sym::Coin => "Монета",
            Sym::Key => "Ключ",
            Sym::Chest => "Сундук",
            Sym::Cat => "Кот",
            Sym::Milk => "Молоко",
            Sym::Diamond => "Алмаз",
            Sym::Emerald => "Изумруд",
            Sym::Crown => "Корона",
            Sym::Star => "Звезда",
            Sym::Bee => "Пчела",
            Sym::Flower => "Цветок",
            Sym::Skull => "Череп",
            Sym::Bomb => "Бомба",
        }
    }

    fn synergy_tag(self) -> &'static str {
        match self {
            Sym::Coin => "БАЗА · КОРОНА",
            Sym::Key => "ПАРА: СУНДУК",
            Sym::Chest => "ПАРА: КЛЮЧ",
            Sym::Cat => "ПАРА: МОЛОКО",
            Sym::Milk => "ПАРА: КОТ",
            Sym::Diamond => "РЕЗОНАНС: КАМНИ",
            Sym::Emerald => "ПАРА: АЛМАЗ",
            Sym::Crown => "АУРА: ЗОЛОТО",
            Sym::Star => "АУРА: СОСЕДИ",
            Sym::Bee => "ПАРА: ЦВЕТОК",
            Sym::Flower => "ПАРА: ПЧЕЛА",
            Sym::Skull => "РИСК · БОМБА",
            Sym::Bomb => "ВЗРЫВ: ЧЕРЕП/КАМНИ",
        }
    }

    fn base_val(self) -> i64 {
        match self {
            Sym::Coin => 3,
            Sym::Key => 2,
            Sym::Chest => 3,
            Sym::Cat => 4,
            Sym::Milk => 2,
            Sym::Diamond => 7,
            Sym::Emerald => 6,
            Sym::Crown => 8,
            Sym::Star => 5,
            Sym::Bee => 3,
            Sym::Flower => 2,
            Sym::Skull => 12,
            Sym::Bomb => 5,
        }
    }

    fn desc_ru(self) -> &'static str {
        match self {
            Sym::Coin => "Стабильный доход +3 ₽; усиливается Короной",
            Sym::Key => "Открывает соседний Сундук: клад +85 ₽!",
            Sym::Chest => "Ждёт соседний Ключ ради клада +85 ₽",
            Sym::Cat => "Пьёт соседнее Молоко: бонус +38 ₽!",
            Sym::Milk => "Кормит соседнего Кота (+38 ₽)",
            Sym::Diamond => "+6 ₽ за каждый другой Алмаз на поле!",
            Sym::Emerald => "Резонирует с соседним Алмазом: +24 ₽!",
            Sym::Crown => "+12 ₽ всем соседним Монетам, Камням и Звёздам",
            Sym::Star => "+8 ₽ каждому соседнему символу по кресту",
            Sym::Bee => "Опыляет соседний Цветок: +20 ₽ каждый спин",
            Sym::Flower => "Даёт +20 ₽ рядом с Пчелой каждый спин",
            Sym::Skull => "+12 ₽ сам, но тянет -2 ₽ с соседних Монет",
            Sym::Bomb => "Взрывает Череп (+55 ₽) или добывает Камни (+22 ₽)",
        }
    }

    fn accent(self) -> Rgb {
        match self {
            Sym::Coin => rgb(246, 208, 96),
            Sym::Key => rgb(246, 198, 86),
            Sym::Chest => rgb(218, 148, 72),
            Sym::Cat => rgb(246, 162, 82),
            Sym::Milk => rgb(224, 240, 252),
            Sym::Diamond => rgb(104, 224, 252),
            Sym::Emerald => rgb(96, 228, 152),
            Sym::Crown => rgb(252, 218, 98),
            Sym::Star => rgb(252, 206, 112),
            Sym::Bee => rgb(250, 214, 74),
            Sym::Flower => rgb(240, 114, 148),
            Sym::Skull => rgb(216, 210, 226),
            Sym::Bomb => rgb(242, 112, 86),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Start,
    Spinning,
    SpinDone,
    Draft,
    GameOver,
}

#[derive(Clone)]
struct SynergyLink {
    c0: usize,
    r0: usize,
    c1: usize,
    r1: usize,
    col: Rgb,
    label: &'static str,
}

const COLS: usize = 5;
const ROWS: usize = 4;

pub struct SymbolicDebtGame {
    w: usize,
    h: usize,
    theme: Theme,
    rng: Rng,
    bag: Vec<Sym>,
    grid: [[Option<Sym>; COLS]; ROWS],
    cell_gain: [[i64; COLS]; ROWS],
    spin_preview: [[Option<Sym>; COLS]; ROWS],
    links: Vec<SynergyLink>,
    phase: Phase,
    spin_t: f32,
    reel_stopped: [bool; COLS],
    coins: i64,
    last_spin_gain: i64,
    total_earned: i64,
    best_score: i64,
    rent: i64,
    rent_cycle: i32,
    spins_left: i32,
    last_synergy_msg: String,
    draft_choices: [Sym; 3],
    draft_cursor: usize,
    ever_played: bool,
    show_help: bool,
    t: f32,
    particles: ParticlePool,
    popups: PopupManager,
}

impl SymbolicDebtGame {
    pub fn new(w: usize, h: usize) -> Self {
        let th = THEMES[theme_index_by_key("obsidian")];
        let mut g = Self {
            w,
            h,
            theme: th,
            rng: Rng::from_time(),
            bag: Vec::new(),
            grid: [[None; COLS]; ROWS],
            cell_gain: [[0; COLS]; ROWS],
            spin_preview: [[None; COLS]; ROWS],
            links: Vec::new(),
            phase: Phase::Start,
            spin_t: 0.0,
            reel_stopped: [true; COLS],
            coins: 0,
            last_spin_gain: 0,
            total_earned: 0,
            best_score: 0,
            rent: 65,
            rent_cycle: 1,
            spins_left: 5,
            last_synergy_msg: String::new(),
            draft_choices: [Sym::Cat, Sym::Key, Sym::Emerald],
            draft_cursor: 0,
            ever_played: false,
            show_help: false,
            t: 0.0,
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
        };
        g.reset_run();
        g.populate_demo_board();
        g.phase = Phase::Start;
        g
    }

    fn reset_run(&mut self) {
        self.bag = vec![
            Sym::Coin,
            Sym::Coin,
            Sym::Cat,
            Sym::Milk,
            Sym::Key,
            Sym::Chest,
            Sym::Bee,
            Sym::Flower,
            Sym::Diamond,
            Sym::Emerald,
        ];
        self.coins = 0;
        self.last_spin_gain = 0;
        self.total_earned = 0;
        self.rent = 65;
        self.rent_cycle = 1;
        self.spins_left = 5;
        self.last_synergy_msg.clear();
        self.links.clear();
        self.particles.clear();
        self.popups.clear();
    }

    fn populate_demo_board(&mut self) {
        self.grid = [[None; COLS]; ROWS];
        let demo = [
            (0, 0, Sym::Key),
            (1, 0, Sym::Chest),
            (3, 0, Sym::Diamond),
            (4, 0, Sym::Emerald),
            (0, 1, Sym::Crown),
            (1, 1, Sym::Coin),
            (2, 1, Sym::Cat),
            (3, 1, Sym::Milk),
            (1, 2, Sym::Bee),
            (2, 2, Sym::Flower),
            (4, 2, Sym::Bomb),
            (3, 3, Sym::Skull),
            (0, 3, Sym::Star),
            (1, 3, Sym::Diamond),
        ];
        for (c, r, s) in demo {
            self.grid[r][c] = Some(s);
        }
        self.spin_preview = self.grid;
    }

    fn start_spin(&mut self, sfx: &mut Sfx) {
        self.ever_played = true;
        self.links.clear();
        self.cell_gain = [[0; COLS]; ROWS];
        self.last_spin_gain = 0;
        self.last_synergy_msg.clear();

        let mut indices: Vec<usize> = (0..self.bag.len()).collect();
        self.rng.shuffle(&mut indices);
        let mut cells: Vec<(usize, usize)> = Vec::with_capacity(COLS * ROWS);
        for r in 0..ROWS {
            for c in 0..COLS {
                cells.push((c, r));
            }
        }
        self.rng.shuffle(&mut cells);

        self.grid = [[None; COLS]; ROWS];
        for (&bi, &(c, r)) in indices.iter().take(COLS * ROWS).zip(cells.iter()) {
            self.grid[r][c] = Some(self.bag[bi]);
        }

        self.spin_t = 0.0;
        self.reel_stopped = [false; COLS];
        self.phase = Phase::Spinning;
        self.randomize_preview(0);
        sfx.play(SfxKind::Chip);
    }

    fn randomize_preview(&mut self, from_col: usize) {
        for r in 0..ROWS {
            for c in from_col..COLS {
                if !self.reel_stopped[c] {
                    if self.rng.f32() < 0.74 {
                        let pick = Sym::ALL[self.rng.range_usize(0, Sym::ALL.len())];
                        self.spin_preview[r][c] = Some(pick);
                    } else {
                        self.spin_preview[r][c] = None;
                    }
                }
            }
        }
    }

    fn grid_geometry(&self, w: usize, h: usize) -> (usize, usize, usize, usize) {
        let top_y = if h >= 28 { 5 } else if h >= 24 { 4 } else { 3 };
        let bot_y = play_bottom_row(h);
        let avail_h = bot_y.saturating_sub(top_y + 1).max(ROWS * 3);
        let avail_w = (w * 82 / 100).max(COLS * 10).min(w.saturating_sub(8));
        let cell_w = (avail_w / COLS).clamp(10, 40);
        let cell_h = (avail_h / ROWS).clamp(3, 12);
        let total_w = cell_w * COLS;
        let total_h = cell_h * ROWS;
        let gx = w.saturating_sub(total_w) / 2;
        let gy = top_y + avail_h.saturating_sub(total_h) / 2;
        (gx, gy, cell_w, cell_h)
    }

    fn cell_center_hd(&self, w: usize, h: usize, c: usize, r: usize) -> (i32, i32) {
        let (gx, gy, cw, ch) = self.grid_geometry(w, h);
        let hcx = ((gx + c * cw) * 2 + cw) as i32;
        let hcy = ((gy + r * ch) * 2 + ch) as i32;
        let y_shift = if ch >= 5 { -1 } else { 0 };
        (hcx, hcy + y_shift)
    }

    fn evaluate_board(&mut self, sfx: &mut Sfx) {
        let mut gain = 0i64;
        let mut used_cell = [[false; COLS]; ROWS];
        let mut remove_syms: Vec<Sym> = Vec::new();
        let mut diamond_coords: Vec<(usize, usize)> = Vec::new();

        // 1. Base symbol payouts
        for r in 0..ROWS {
            for c in 0..COLS {
                if let Some(s) = self.grid[r][c] {
                    let v = s.base_val();
                    self.cell_gain[r][c] = v;
                    gain += v;
                    if s == Sym::Diamond {
                        diamond_coords.push((c, r));
                    }
                }
            }
        }

        // 2. Global Diamond resonance (+6 per extra Diamond)
        if diamond_coords.len() > 1 {
            let extra = (diamond_coords.len() as i64 - 1) * 6;
            for &(c, r) in &diamond_coords {
                self.cell_gain[r][c] += extra;
                gain += extra;
            }
            for i in 0..(diamond_coords.len() - 1) {
                let (c0, r0) = diamond_coords[i];
                let (c1, r1) = diamond_coords[i + 1];
                self.links.push(SynergyLink {
                    c0,
                    r0,
                    c1,
                    r1,
                    col: Sym::Diamond.accent(),
                    label: "АЛМАЗНЫЙ РЕЗОНАНС",
                });
            }
        }

        // 3. Adjacent 8-neighbor & orthogonal synergies
        let dirs: [(i32, i32); 8] = [
            (-1, -1), (0, -1), (1, -1),
            (-1, 0),           (1, 0),
            (-1, 1),  (0, 1),  (1, 1),
        ];

        for r in 0..ROWS {
            for c in 0..COLS {
                let Some(s) = self.grid[r][c] else { continue };
                for &(dc, dr) in &dirs {
                    let nc = c as i32 + dc;
                    let nr = r as i32 + dr;
                    if nc < 0 || nr < 0 || nc >= COLS as i32 || nr >= ROWS as i32 {
                        continue;
                    }
                    let (nc, nr) = (nc as usize, nr as usize);
                    let Some(other) = self.grid[nr][nc] else { continue };
                    let ortho = dc == 0 || dr == 0;

                    match (s, other) {
                        (Sym::Key, Sym::Chest) if !used_cell[r][c] && !used_cell[nr][nc] => {
                            used_cell[r][c] = true;
                            used_cell[nr][nc] = true;
                            let b = 85;
                            self.cell_gain[nr][nc] += b;
                            gain += b;
                            remove_syms.push(Sym::Key);
                            remove_syms.push(Sym::Chest);
                            self.links.push(SynergyLink {
                                c0: c, r0: r, c1: nc, r1: nr,
                                col: rgb(252, 214, 92), label: "+85 КЛЮЧ+СУНДУК",
                            });
                        }
                        (Sym::Cat, Sym::Milk) if !used_cell[nr][nc] => {
                            used_cell[nr][nc] = true;
                            let b = 38;
                            self.cell_gain[r][c] += b;
                            gain += b;
                            remove_syms.push(Sym::Milk);
                            self.links.push(SynergyLink {
                                c0: c, r0: r, c1: nc, r1: nr,
                                col: rgb(246, 174, 96), label: "+38 КОТ+МОЛОКО",
                            });
                        }
                        (Sym::Bee, Sym::Flower) => {
                            let b = 20;
                            self.cell_gain[r][c] += b / 2;
                            self.cell_gain[nr][nc] += b / 2;
                            gain += b;
                            self.links.push(SynergyLink {
                                c0: c, r0: r, c1: nc, r1: nr,
                                col: rgb(116, 232, 152), label: "+20 ПЧЕЛА+ЦВЕТОК",
                            });
                        }
                        (Sym::Emerald, Sym::Diamond) => {
                            let b = 24;
                            self.cell_gain[r][c] += 12;
                            self.cell_gain[nr][nc] += 12;
                            gain += b;
                            self.links.push(SynergyLink {
                                c0: c, r0: r, c1: nc, r1: nr,
                                col: rgb(96, 238, 212), label: "+24 ИЗУМРУД+АЛМАЗ",
                            });
                        }
                        (Sym::Crown, Sym::Coin | Sym::Diamond | Sym::Emerald | Sym::Star) => {
                            let b = 12;
                            self.cell_gain[nr][nc] += b;
                            gain += b;
                            self.links.push(SynergyLink {
                                c0: c, r0: r, c1: nc, r1: nr,
                                col: rgb(252, 222, 104), label: "+12 КОРОНА",
                            });
                        }
                        (Sym::Star, _) if ortho => {
                            let b = 8;
                            self.cell_gain[nr][nc] += b;
                            gain += b;
                            self.links.push(SynergyLink {
                                c0: c, r0: r, c1: nc, r1: nr,
                                col: rgb(248, 202, 128), label: "+8 ЗВЕЗДА",
                            });
                        }
                        (Sym::Bomb, Sym::Skull) if !used_cell[r][c] && !used_cell[nr][nc] => {
                            used_cell[r][c] = true;
                            used_cell[nr][nc] = true;
                            let b = 55;
                            self.cell_gain[r][c] += b;
                            gain += b;
                            remove_syms.push(Sym::Skull);
                            self.links.push(SynergyLink {
                                c0: c, r0: r, c1: nc, r1: nr,
                                col: rgb(248, 124, 88), label: "+55 БОМБА+ЧЕРЕП",
                            });
                        }
                        (Sym::Bomb, Sym::Diamond | Sym::Emerald) if !used_cell[r][c] => {
                            used_cell[r][c] = true;
                            let b = 22;
                            self.cell_gain[nr][nc] += b;
                            gain += b;
                            self.links.push(SynergyLink {
                                c0: c, r0: r, c1: nc, r1: nr,
                                col: rgb(124, 224, 250), label: "+22 ДОБЫЧА КАМНЯ",
                            });
                        }
                        (Sym::Skull, Sym::Coin) if !used_cell[r][c] => {
                            self.cell_gain[nr][nc] -= 2;
                            gain -= 2;
                        }
                        _ => {}
                    }
                }
            }
        }

        // Apply bag removals cleanly (keep at least 6 symbols so deck never empties)
        for sym in remove_syms {
            if self.bag.len() > 6 {
                if let Some(pos) = self.bag.iter().position(|&x| x == sym) {
                    self.bag.remove(pos);
                }
            }
        }

        gain = gain.max(1);
        self.last_spin_gain = gain;
        self.coins += gain;
        self.total_earned += gain;
        self.best_score = self.best_score.max(self.total_earned);
        self.spins_left = (self.spins_left - 1).max(0);

        if let Some(first) = self.links.first() {
            let extra = if self.links.len() > 1 {
                format!(" (+ ещё {})", self.links.len() - 1)
            } else {
                String::new()
            };
            self.last_synergy_msg = format!(
                "+{} ₽ за спин · Синергия: {}{}",
                fmt_num(gain),
                first.label,
                extra
            );
            sfx.play(SfxKind::Win);
        } else {
            self.last_synergy_msg = format!("+{} ₽ за спин · Без комбо-связей", fmt_num(gain));
            sfx.play(SfxKind::Coin);
        }

        let links_snap: Vec<(usize, usize, Rgb, &'static str)> = self
            .links
            .iter()
            .take(3)
            .map(|l| (l.c1, l.r1, l.col, l.label))
            .collect();
        for (c, r, col, lbl) in links_snap {
            let (hcx, hcy) = self.cell_center_hd(self.w, self.h, c, r);
            self.popups.push((hcx / 2) as f32, (hcy / 2) as f32, lbl, self.theme.bg, col);
            self.particles.burst(&mut self.rng, (hcx / 2) as f32, hcy as f32, 14, 22.0, col, self.theme.gold, 16.0);
        }

        self.phase = Phase::SpinDone;
    }

    fn advance_after_spin(&mut self, sfx: &mut Sfx) {
        if self.spins_left == 0 {
            if self.coins >= self.rent {
                self.coins -= self.rent;
                self.rent_cycle += 1;
                self.rent = ((self.rent as f64) * 1.52).round() as i64 + 30;
                self.spins_left = 5;
                self.popups.push(
                    self.w as f32 * 0.5,
                    5.0,
                    format!("АРЕНДА #{} ОПЛАЧЕНА!", self.rent_cycle - 1),
                    self.theme.bg,
                    self.theme.good,
                );
                self.particles.burst(
                    &mut self.rng,
                    self.w as f32 * 0.5,
                    self.h as f32 * 0.5,
                    36,
                    30.0,
                    self.theme.gold,
                    self.theme.good,
                    18.0,
                );
                sfx.play(SfxKind::Win);
                self.open_draft();
            } else {
                self.phase = Phase::GameOver;
                sfx.play(SfxKind::Crash);
            }
        } else {
            self.open_draft();
            sfx.play(SfxKind::Select);
        }
    }

    fn open_draft(&mut self) {
        let mut pool = Sym::ALL.to_vec();
        self.rng.shuffle(&mut pool);
        self.draft_choices = [pool[0], pool[1], pool[2]];
        self.draft_cursor = 0;
        self.phase = Phase::Draft;
    }

    fn pick_draft(&mut self, idx: usize, sfx: &mut Sfx) {
        if self.phase != Phase::Draft {
            return;
        }
        let chosen = self.draft_choices[idx.min(2)];
        self.bag.push(chosen);
        sfx.play(SfxKind::Confirm);
        self.start_spin(sfx);
    }

    fn bag_count(&self, sym: Sym) -> usize {
        self.bag.iter().filter(|&&s| s == sym).count()
    }
}

impl Game for SymbolicDebtGame {
    fn title(&self) -> &str {
        "Symbolic Debt"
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
        if key == Key::Restart {
            self.reset_run();
            self.start_spin(sfx);
            return;
        }

        match self.phase {
            Phase::Start => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.reset_run();
                    self.start_spin(sfx);
                }
            }
            Phase::Spinning => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.reel_stopped = [true; COLS];
                    self.spin_preview = self.grid;
                    self.evaluate_board(sfx);
                }
            }
            Phase::SpinDone => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.advance_after_spin(sfx);
                }
            }
            Phase::Draft => match key {
                Key::Left => {
                    self.draft_cursor = (self.draft_cursor + 2) % 3;
                    sfx.play(SfxKind::Select);
                }
                Key::Right => {
                    self.draft_cursor = (self.draft_cursor + 1) % 3;
                    sfx.play(SfxKind::Select);
                }
                Key::Digit(d) if (1..=3).contains(&d) => {
                    self.pick_draft((d - 1) as usize, sfx);
                }
                Key::Space | Key::Enter | Key::Up => {
                    self.pick_draft(self.draft_cursor, sfx);
                }
                Key::Down | Key::Alt => {
                    sfx.play(SfxKind::Select);
                    self.start_spin(sfx);
                }
                _ => {}
            },
            Phase::GameOver => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.reset_run();
                    self.start_spin(sfx);
                }
            }
        }
    }

    fn step(&mut self, dt: f32, sfx: &mut Sfx) {
        self.t += dt;
        self.particles.step(dt);
        self.popups.step(dt);

        if self.phase == Phase::Spinning {
            self.spin_t += dt;
            let mut all_done = true;
            for c in 0..COLS {
                let stop_at = 0.14 + (c as f32) * 0.08;
                if !self.reel_stopped[c] {
                    if self.spin_t >= stop_at {
                        self.reel_stopped[c] = true;
                        for r in 0..ROWS {
                            self.spin_preview[r][c] = self.grid[r][c];
                        }
                        sfx.play(SfxKind::Select);
                    } else {
                        all_done = false;
                    }
                }
            }
            if !all_done {
                self.randomize_preview(0);
            } else {
                self.evaluate_board(sfx);
            }
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let th = &self.theme;
        draw_felt_backdrop(canvas, th, FeltStyle::Obsidian);

        let rent_col = if self.coins >= self.rent {
            th.good
        } else if self.spins_left <= 1 {
            th.bad
        } else {
            th.gold
        };
        let stats = [
            ("АРЕНДА", format!("{} / {} ₽", fmt_num(self.coins), fmt_num(self.rent)), rent_col),
            ("СПИНОВ", format!("{}", self.spins_left), if self.spins_left <= 1 { th.warn } else { th.accent2 }),
            ("КОЛОДА", format!("{} шт.", self.bag.len()), th.accent),
            ("ВСЕГО", format!("{} ₽", fmt_num(self.total_earned)), th.gold),
        ];
        draw_top_stats(canvas, th, &format!("◈ SYMBOLIC DEBT · ЦИКЛ #{}", self.rent_cycle), &stats, None);

        let (gx, gy, cell_w, cell_h) = self.grid_geometry(canvas.w, canvas.h);
        let grid_w = cell_w * COLS;
        let grid_h = cell_h * ROWS;

        // --- HD BEVELED RENT PROGRESS BAR + RUSSIAN SYNERGY STRIP ---
        if canvas.h >= 24 {
            let bar_r = 2usize;
            let bar_w = grid_w.min(canvas.w.saturating_sub(14));
            let bar_x = canvas.w.saturating_sub(bar_w) / 2;
            let frac = (self.coins as f32 / self.rent.max(1) as f32).clamp(0.0, 1.0);

            let bhx = (bar_x * 2) as i32;
            let bhy = (bar_r * 2) as i32;
            let bhw = (bar_w * 2) as i32;
            canvas.fill_rect_grad_v_hd(bhx, bhy, bhw, 2, rgb(18, 22, 34), rgb(12, 15, 24));
            canvas.stroke_rect_hd(bhx - 1, bhy - 1, bhw + 2, 4, rgb(64, 72, 96));
            let fill_w = ((bhw as f32) * frac).round() as i32;
            if fill_w > 0 {
                let c_l = if frac >= 1.0 { rgb(66, 198, 128) } else { rgb(72, 156, 232) };
                let c_r = if frac >= 1.0 { rgb(174, 248, 178) } else { rgb(248, 206, 94) };
                canvas.fill_rect_grad_h_hd(bhx, bhy, fill_w, 2, c_l, c_r);
                canvas.radial_glow_hd(bhx + fill_w, bhy + 1, 10, 3, c_r, 0.35);
            }

            let status_r = bar_r + 1;
            if self.phase == Phase::SpinDone && !self.links.is_empty() && canvas.h >= 28 {
                // Distinct crisp Russian synergy combo pills!
                let mut pills: Vec<(&str, Rgb)> = Vec::new();
                for l in &self.links {
                    if pills.len() >= 3 {
                        break;
                    }
                    if !pills.iter().any(|&(lbl, _)| lbl == l.label) {
                        pills.push((l.label, l.col));
                    }
                }
                let gain_tag = format!("ИТОГ: +{} ₽", fmt_num(self.last_spin_gain));
                let mut total_len = gain_tag.chars().count() + 3;
                for &(lbl, _) in &pills {
                    total_len += lbl.chars().count() + 4;
                }
                let mut px = canvas.w.saturating_sub(total_len) / 2;
                let used = canvas.put_pill(px, status_r, &gain_tag, th.bg, th.gold, true);
                px += used + 1;
                for &(lbl, col) in &pills {
                    if px + lbl.chars().count() + 3 < canvas.w {
                        let u = canvas.put_pill(px, status_r, lbl, th.bg, col, true);
                        px += u + 1;
                    }
                }
            } else {
                let bar_txt = if self.phase == Phase::SpinDone && !self.last_synergy_msg.is_empty() {
                    self.last_synergy_msg.clone()
                } else {
                    format!(
                        "Аренда #{}: {} / {} ₽  ·  Спинов до оплаты: {}  ·  {}",
                        self.rent_cycle,
                        fmt_num(self.coins),
                        fmt_num(self.rent),
                        self.spins_left,
                        if self.coins >= self.rent { "ХВАТАЕТ ✓" } else { "КОПИМ..." }
                    )
                };
                canvas.put_text_centered(
                    2,
                    canvas.w.saturating_sub(4),
                    status_r,
                    &bar_txt,
                    if self.coins >= self.rent { th.good } else { th.text },
                    None,
                    true,
                );
            }
        }

        // --- 32-BIT BEVELED LUXURY 5×4 SLOT CABINET ---
        let cab_hx = (gx * 2) as i32 - 4;
        let cab_hy = (gy * 2) as i32 - 2;
        let cab_hw = (grid_w * 2) as i32 + 8;
        let cab_hh = (grid_h * 2) as i32 + 4;
        draw_beveled_box_hd(
            canvas,
            cab_hx,
            cab_hy,
            cab_hw,
            cab_hh,
            rgb(30, 36, 52),
            rgb(14, 18, 28),
            rgb(232, 194, 102),
            rgb(76, 62, 36),
            Some(HD_OUTLINE),
        );
        // Brass corner rivets on slot housing
        if cab_hw >= 80 && cab_hh >= 24 {
            for &(rx, ry) in &[
                (cab_hx + 3, cab_hy + 2),
                (cab_hx + cab_hw - 4, cab_hy + 2),
                (cab_hx + 3, cab_hy + cab_hh - 3),
                (cab_hx + cab_hw - 4, cab_hy + cab_hh - 3),
            ] {
                canvas.fill_sphere_hd(rx, ry, 1.3, rgb(242, 204, 102), rgb(255, 250, 214), rgb(148, 104, 34), None);
            }
        }

        // Metallic vertical dividers between the 5 slot reels
        for c in 1..COLS {
            let rx = ((gx + c * cell_w) * 2) as i32;
            canvas.fill_rect_hd(rx - 1, (gy * 2) as i32, 1, (grid_h * 2) as i32, rgb(12, 15, 24));
            canvas.fill_rect_hd(rx, (gy * 2) as i32, 1, (grid_h * 2) as i32, rgb(74, 82, 106));
        }

        let board = if self.phase == Phase::Spinning {
            &self.spin_preview
        } else {
            &self.grid
        };

        // Pass 1: Beveled reel cells + Phong-lit 32/64-bit HD icons!
        for r in 0..ROWS {
            for c in 0..COLS {
                let cx0 = gx + c * cell_w;
                let cy0 = gy + r * cell_h;
                let hx0 = (cx0 * 2) as i32 + 2;
                let hy0 = (cy0 * 2) as i32 + 1;
                let hw = (cell_w * 2) as i32 - 4;
                let hh = (cell_h * 2) as i32 - 2;

                let spinning_col = self.phase == Phase::Spinning && !self.reel_stopped[c];
                let has_link = self.phase == Phase::SpinDone
                    && self.links.iter().any(|l| (l.c0 == c && l.r0 == r) || (l.c1 == c && l.r1 == r));
                let sym_opt = board[r][c];
                let sym_acc = sym_opt.map(|s| s.accent()).unwrap_or(th.gold);

                let (top_c, bot_c, bev_hi, bev_lo) = if has_link {
                    (
                        lerp_rgb(rgb(36, 42, 60), sym_acc, 0.24),
                        lerp_rgb(rgb(18, 22, 34), sym_acc, 0.12),
                        lerp_rgb(rgb(252, 224, 128), sym_acc, 0.35),
                        scale_rgb(sym_acc, 0.55),
                    )
                } else if (r + c) % 2 == 0 {
                    (rgb(26, 31, 46), rgb(16, 20, 31), rgb(58, 66, 90), rgb(12, 14, 22))
                } else {
                    (rgb(22, 27, 40), rgb(14, 17, 27), rgb(50, 58, 80), rgb(10, 12, 19))
                };

                if hw >= 6 && hh >= 4 {
                    canvas.fill_rect_grad_v_hd(hx0, hy0, hw, hh, top_c, bot_c);
                    canvas.fill_rect_hd(hx0, hy0, hw, 1, bev_hi);
                    canvas.fill_rect_hd(hx0, hy0, 1, hh, bev_hi);
                    canvas.fill_rect_hd(hx0, hy0 + hh - 1, hw, 1, bev_lo);
                    canvas.fill_rect_hd(hx0 + hw - 1, hy0, 1, hh, bev_lo);
                    if has_link {
                        canvas.stroke_rect_hd(hx0 - 1, hy0 - 1, hw + 2, hh + 2, th.gold);
                    }
                }

                // Subtle motion blur lines while column is spinning
                if spinning_col && hw >= 8 && hh >= 6 {
                    let stripe_y = hy0 + ((self.t * 36.0 + c as f32 * 5.0) as i32).rem_euclid(hh.max(1));
                    canvas.fill_rect_alpha_hd(hx0 + 2, stripe_y, hw - 4, 2, rgb(128, 168, 224), 0.22);
                }

                if let Some(sym) = sym_opt {
                    let hcx = hx0 + hw / 2;
                    let icon_area_h = if cell_h >= 5 { (hh - 4).max(6) } else { hh };
                    let icon_cy = hy0 + icon_area_h / 2;
                    let max_ry = ((icon_area_h as f32) * 0.40).min((hw as f32) * 0.21);
                    let r_y = max_ry.clamp(3.0, 9.2);
                    let bob = if has_link {
                        ((self.t * 7.5 + c as f32).sin() * 0.9).round() as i32
                    } else {
                        0
                    };

                    // Ambient volumetric glow behind boosted or rare icons
                    if has_link {
                        let pulse = 0.28 + 0.14 * (self.t * 6.5).sin().abs();
                        canvas.radial_glow_hd(hcx, icon_cy + bob, (r_y * 2.8) as i32, (r_y * 1.5) as i32, sym.accent(), pulse);
                    } else if matches!(sym, Sym::Diamond | Sym::Emerald | Sym::Crown | Sym::Star) {
                        canvas.radial_glow_hd(hcx, icon_cy, (r_y * 2.2) as i32, (r_y * 1.2) as i32, sym.accent(), 0.14);
                    }

                    // Native 32/64-bit HD Phong-shaded icon!
                    draw_hd_icon(canvas, hcx, icon_cy + bob, r_y, sym.icon_key(), self.t);

                    // Top-right combo star indicator on boosted cells
                    if has_link && cell_w >= 14 && cell_h >= 5 {
                        canvas.put_char(cx0 + cell_w - 2, cy0, '★', th.gold, None, true);
                    }

                    // Crisp Russian symbol name + payout on bottom row of cell
                    if cell_h >= 5 {
                        let lbl_r = cy0 + cell_h - 1;
                        let g = self.cell_gain[r][c];
                        let txt = if self.phase == Phase::SpinDone && g != 0 {
                            if g > 0 {
                                format!("{} +{}", sym.name_ru(), g)
                            } else {
                                format!("{} {}", sym.name_ru(), g)
                            }
                        } else {
                            sym.name_ru().to_string()
                        };
                        let col = if self.phase == Phase::SpinDone && g > sym.base_val() {
                            th.gold
                        } else if g < 0 {
                            th.bad
                        } else {
                            sym.accent()
                        };
                        canvas.put_text_centered(
                            cx0 + 1,
                            cell_w.saturating_sub(2),
                            lbl_r,
                            &txt,
                            col,
                            Some(bot_c),
                            has_link || g > sym.base_val(),
                        );
                    }
                }
            }
        }

        // Pass 2: Glowing Anti-Aliased Synergy Beams (`aa_line_hd` + `radial_glow_hd` + energy spark!)
        if self.phase == Phase::SpinDone {
            for (li, link) in self.links.iter().enumerate() {
                let (x0, y0) = self.cell_center_hd(canvas.w, canvas.h, link.c0, link.r0);
                let (x1, y1) = self.cell_center_hd(canvas.w, canvas.h, link.c1, link.r1);
                let (fx0, fy0) = (x0 as f32, y0 as f32);
                let (fx1, fy1) = (x1 as f32, y1 as f32);
                let pulse = 0.65 + 0.35 * (self.t * 6.0 + li as f32).sin();
                let beam_col = lerp_rgb(link.col, rgb(255, 246, 196), pulse * 0.35);

                // Endpoint & midpoint volumetric blooms
                canvas.radial_glow_hd(x0, y0, 12, 6, link.col, 0.32 * pulse);
                canvas.radial_glow_hd(x1, y1, 12, 6, link.col, 0.32 * pulse);
                canvas.radial_glow_hd((x0 + x1) / 2, (y0 + y1) / 2, 10, 5, beam_col, 0.22 * pulse);

                // Multi-layer anti-aliased glowing energy beam
                canvas.aa_line_hd(fx0, fy0 - 1.0, fx1, fy1 - 1.0, link.col, 0.42 * pulse);
                canvas.aa_line_hd(fx0, fy0 + 1.0, fx1, fy1 + 1.0, link.col, 0.42 * pulse);
                canvas.aa_line_hd(fx0, fy0, fx1, fy1, beam_col, 0.92);

                // Animated glowing Phong energy orb traveling along the synergy beam
                let prog = (self.t * 1.45 + li as f32 * 0.27).fract();
                let sx = (fx0 + (fx1 - fx0) * prog).round() as i32;
                let sy = (fy0 + (fy1 - fy0) * prog).round() as i32;
                canvas.radial_glow_hd(sx, sy, 8, 4, rgb(255, 248, 200), 0.45);
                canvas.fill_sphere_hd(sx, sy, 1.5, rgb(255, 250, 214), rgb(255, 255, 255), link.col, None);
            }
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        // --- CLEAN 3-CARD RUSSIAN HD SYMBOL DRAFT MODAL ---
        if self.phase == Phase::Draft {
            let mw = canvas.w.saturating_sub(8).min(144).max(46).min(canvas.w.saturating_sub(2));
            let mh = canvas.h.saturating_sub(10).min(26).max(13).min(canvas.h.saturating_sub(4));
            let mx = canvas.w.saturating_sub(mw) / 2;
            let my = (canvas.h.saturating_sub(mh + 4) / 2).max(3);
            let bg = lerp_rgb(th.bg, th.panel, 0.96);

            canvas.fill_rect_alpha_hd((mx * 2 + 4) as i32, (my * 2 + 3) as i32, (mw * 2) as i32, (mh * 2) as i32, rgb(4, 6, 10), 0.72);
            canvas.draw_panel(
                mx,
                my,
                mw,
                mh,
                bg,
                th.gold,
                Some(("ВЫБЕРИ НОВЫЙ СИМВОЛ В КОЛОДУ (1 ИЗ 3)", th.gold)),
                true,
            );

            let card_gap = 2usize;
            let card_w = (mw.saturating_sub(8 + card_gap * 2)) / 3;
            let card_h = mh.saturating_sub(4);
            let cy0 = my + 2;

            for i in 0..3 {
                let sym = self.draft_choices[i];
                let cx0 = mx + 4 + i * (card_w + card_gap);
                let sel = self.draft_cursor == i;
                let cbg = if sel { lerp_rgb(th.panel, sym.accent(), 0.20) } else { th.bg2 };
                let cbdr = if sel { th.gold } else { th.border };
                if sel {
                    canvas.draw_focus_panel(cx0, cy0, card_w, card_h, cbg, cbdr);
                } else {
                    canvas.draw_panel(cx0, cy0, card_w, card_h, cbg, cbdr, None, false);
                }

                let head = format!("[{}] {}", i + 1, sym.name_ru());
                canvas.put_text_centered(cx0 + 1, card_w - 2, cy0 + 1, &head, if sel { th.gold } else { sym.accent() }, Some(cbg), true);

                // Synergy tag pill right under header
                if card_h >= 12 {
                    let tag = sym.synergy_tag();
                    let tx = cx0 + card_w.saturating_sub(tag.chars().count() + 2) / 2;
                    canvas.put_pill(tx, cy0 + 2, tag, th.bg, sym.accent(), true);
                }

                // Native 32/64-bit HD Phong icon inside beveled gilded preview plaque!
                if card_h >= 9 {
                    let hcx = ((cx0 * 2) + card_w) as i32;
                    let hcy = ((cy0 + card_h / 2) * 2) as i32;
                    let r_y = ((card_h as f32 * 0.45).min(card_w as f32 * 0.24)).clamp(3.5, 8.0);
                    let phw = (r_y * 5.2) as i32;
                    let phh = (r_y * 2.5) as i32;
                    if phw >= 14 && phh >= 8 {
                        draw_beveled_box_hd(
                            canvas,
                            hcx - phw / 2,
                            hcy - phh / 2,
                            phw,
                            phh,
                            lerp_rgb(rgb(24, 28, 42), sym.accent(), 0.14),
                            rgb(14, 17, 26),
                            if sel { th.gold } else { sym.accent() },
                            rgb(32, 36, 52),
                            None,
                        );
                    }
                    canvas.radial_glow_hd(hcx, hcy, (r_y * 2.8) as i32, (r_y * 1.5) as i32, sym.accent(), if sel { 0.34 } else { 0.18 });
                    draw_hd_icon(canvas, hcx, hcy, r_y, sym.icon_key(), self.t);
                }

                let owned = self.bag_count(sym);
                let base_s = if owned > 0 {
                    format!("База: +{} ₽  ·  Есть: {} шт.", sym.base_val(), owned)
                } else {
                    format!("База: +{} ₽  ·  Новый!", sym.base_val())
                };
                let info_r = (cy0 + card_h).saturating_sub(3);
                canvas.put_text_centered(cx0 + 1, card_w - 2, info_r, &base_s, th.good, Some(cbg), true);
                canvas.put_text_centered(cx0 + 1, card_w - 2, info_r + 1, sym.desc_ru(), th.text, Some(cbg), false);
            }
        }

        // --- BOTTOM RUSSIAN ACTION BUTTONS ---
        match self.phase {
            Phase::Spinning => {
                let btns = [ActionBtn::normal("Space", "ОСТАНОВИТЬ СРАЗУ", th.muted)];
                draw_action_buttons(canvas, th, &btns);
            }
            Phase::SpinDone => {
                let lbl = if self.spins_left == 0 {
                    if self.coins >= self.rent {
                        format!("ОПЛАТИТЬ АРЕНДУ ({} ₽) И ДРАФТ", fmt_num(self.rent))
                    } else {
                        "ПОДВЕСТИ ИТОГ АРЕНДЫ".into()
                    }
                } else {
                    "ДОБАВИТЬ СИМВОЛ (1 ИЗ 3)".into()
                };
                let btns = [ActionBtn::primary("Space", &lbl, th.good)];
                draw_action_buttons(canvas, th, &btns);
            }
            Phase::Draft => {
                let btns = [
                    ActionBtn::primary("Space / 1-3", "ВЗЯТЬ СИМВОЛ И КРУТИТЬ", th.good),
                    ActionBtn::normal("←/→", "ВЫБОР КАРТЫ", th.gold),
                    ActionBtn::normal("↓", "ПРОПУСТИТЬ", th.muted),
                ];
                draw_action_buttons(canvas, th, &btns);
            }
            Phase::GameOver => {
                let short = self.rent - self.coins;
                let cause = format!("Не хватило {} ₽ для оплаты аренды #{}", fmt_num(short), self.rent_cycle);
                let score_l = format!(
                    "Заработано всего: {} ₽ · Рекорд: {} ₽",
                    fmt_num(self.total_earned),
                    fmt_num(self.best_score)
                );
                draw_gameover_card(
                    canvas,
                    th,
                    "АРЕНДА ПРОСРОЧЕНА!",
                    &cause,
                    "Совет: строй комбо Ключ+Сундук (+85), Изумруд+Алмаз (+24), Корона и Пчела+Цветок!",
                    &score_l,
                    false,
                    None,
                    self.t,
                );
            }
            Phase::Start => {
                draw_start_card(
                    canvas,
                    th,
                    "SYMBOLIC DEBT",
                    "Крути барабан 5×4, соединяй синергии 13 символов и оплачивай аренду каждые 5 спинов!",
                    &[
                        ("Ключ+Сундук", th.gold, "Открывают клад +85 ₽! Кот+Молоко: +38 ₽"),
                        ("Камни+Корона", rgb(96, 228, 152), "Изумруд+Алмаз (+24 ₽), Корона (+12 ₽ соседям)"),
                        ("Пчела+Цветок", th.good, "Опыляют друг друга каждый спин (+20 ₽) без сгорания!"),
                    ],
                    &[
                        ("Space / Enter", "Крутить барабан / Выбрать символ"),
                        ("← / → / 1-3", "Выбор нового символа на драфте"),
                        ("R", "Начать новый забег"),
                    ],
                    self.t,
                );
            }
        }

        if self.show_help {
            draw_help_card(
                canvas,
                th,
                "ПРАВИЛА: SYMBOLIC DEBT",
                &[
                    "Каждые 5 спинов нужно заплатить растущую Аренду.",
                    "После каждого спина выбирай 1 из 3 новых символов в свою колоду.",
                    "Ключ + Сундук рядом: +85 ₽ · Кот + Молоко рядом: +38 ₽.",
                    "Пчела + Цветок рядом: +20 ₽ каждый спин · Изумруд + Алмаз: +24 ₽.",
                    "Корона даёт +12 ₽ соседним Монетам/Камням/Звёздам; Звезда +8 ₽ по кресту.",
                    "Алмазы усиливают друг друга по всему полю (+6 ₽ за каждый лишний).",
                    "Бомба взрывает Череп (+55 ₽) или добывает +22 ₽ с соседнего Самоцвета!",
                ],
            );
        }
    }

    fn score(&self) -> i64 {
        self.total_earned
    }

    fn best(&self) -> i64 {
        self.best_score
    }

    fn ever_played(&self) -> bool {
        self.ever_played
    }
}

pub fn create_symbolic_debt(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(SymbolicDebtGame::new(w, h))
}
