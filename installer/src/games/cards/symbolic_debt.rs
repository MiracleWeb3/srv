//! Symbolic Debt — 5×4 Roguelike Slot-Deckbuilder (Luck Be a Landlord style):
//! Hand-crafted scaled pixel-art symbol sprites with dark outlines, reel spin animation,
//! glowing synergy lines + popups (Кот+Молоко, Ключ+Сундук, Пчела+Цветок, Бомба+Череп),
//! rent countdown, and clean 3-card Russian symbol draft screen.

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::sprite::{blit_sprite_centered, ParticlePool, PopupManager, OUTLINE_DARK};
use crate::engine::ui::{
    draw_action_buttons, draw_bar_px, draw_gameover_card, draw_help_card, draw_start_card,
    draw_top_stats, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
use crate::games::cards::{draw_felt_backdrop, play_bottom_row, FeltStyle};
use crate::term::Key;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sym {
    Coin,
    Key,
    Chest,
    Cat,
    Milk,
    Diamond,
    Bee,
    Flower,
    Skull,
    Bomb,
}

impl Sym {
    const ALL: [Sym; 10] = [
        Sym::Coin,
        Sym::Key,
        Sym::Chest,
        Sym::Cat,
        Sym::Milk,
        Sym::Diamond,
        Sym::Bee,
        Sym::Flower,
        Sym::Skull,
        Sym::Bomb,
    ];

    fn name_ru(self) -> &'static str {
        match self {
            Sym::Coin => "Монета",
            Sym::Key => "Ключ",
            Sym::Chest => "Сундук",
            Sym::Cat => "Кот",
            Sym::Milk => "Молоко",
            Sym::Diamond => "Алмаз",
            Sym::Bee => "Пчела",
            Sym::Flower => "Цветок",
            Sym::Skull => "Череп",
            Sym::Bomb => "Бомба",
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
            Sym::Bee => 3,
            Sym::Flower => 2,
            Sym::Skull => 12,
            Sym::Bomb => 5,
        }
    }

    fn desc_ru(self) -> &'static str {
        match self {
            Sym::Coin => "Стабильный доход +3 ₽ каждый спин",
            Sym::Key => "Открывает соседний Сундук: +80 ₽!",
            Sym::Chest => "Ждёт соседний Ключ ради клада +80 ₽",
            Sym::Cat => "Пьёт соседнее Молоко: бонус +35 ₽!",
            Sym::Milk => "Кормит соседнего Кота (+35 ₽)",
            Sym::Diamond => "+5 ₽ за каждый другой Алмаз на поле!",
            Sym::Bee => "Опыляет соседний Цветок: +18 ₽ всегда",
            Sym::Flower => "Даёт +18 ₽ рядом с Пчелой каждый спин",
            Sym::Skull => "+12 ₽ сам, но тянет -2 ₽ с соседних Монет",
            Sym::Bomb => "Взрывает соседний Череп: +45 ₽!",
        }
    }

    fn accent(self) -> Rgb {
        match self {
            Sym::Coin => rgb(246, 208, 96),
            Sym::Key => rgb(242, 194, 88),
            Sym::Chest => rgb(214, 146, 72),
            Sym::Cat => rgb(242, 162, 86),
            Sym::Milk => rgb(228, 240, 250),
            Sym::Diamond => rgb(104, 224, 248),
            Sym::Bee => rgb(248, 212, 74),
            Sym::Flower => rgb(238, 114, 144),
            Sym::Skull => rgb(218, 212, 224),
            Sym::Bomb => rgb(238, 112, 88),
        }
    }

    fn sprite(self) -> &'static [&'static str] {
        match self {
            Sym::Coin => &[
                "...GGGG...",
                "..GYYYYG..",
                ".GYGWWGYG.",
                ".GYGGGGYG.",
                ".GYGWWGYG.",
                ".GYGGGGYG.",
                "..GYYYYG..",
                "...GGGG...",
            ],
            Sym::Key => &[
                "..GGGG....",
                ".GYYYYG...",
                ".GY..YGGGG",
                ".GYYYYG.YG",
                "..GGGG..YG",
                "........G.",
                "..........",
                "..........",
            ],
            Sym::Chest => &[
                "..BBBBBB..",
                ".BGGGGGGb.",
                "BBBBWWBBBB",
                "BGGYYYYGGB",
                "BGGGGGGGGB",
                "BGGYYYYGGB",
                "BBBBBBBBBB",
                "..........",
            ],
            Sym::Cat => &[
                ".OO....OO.",
                ".OOO..OOO.",
                ".OOOOOOOO.",
                ".OEOOOEOO.",
                ".OOOPOOOO.",
                "..OOOOOO..",
                "..OO..OO..",
                "..........",
            ],
            Sym::Milk => &[
                "...CCCC...",
                "...WWWW...",
                "..WWWWWW..",
                "..WWCCWW..",
                "..WWCCWW..",
                "..WWWWWW..",
                "..WWWWWW..",
                "...WWWW...",
            ],
            Sym::Diamond => &[
                "...CCCC...",
                "..CCWWCC..",
                ".CCWWWWCC.",
                "CCCWWWWCCC",
                ".CCCCCCCC.",
                "..CCCCCC..",
                "...CCCC...",
                "....CC....",
            ],
            Sym::Bee => &[
                "..WW..WW..",
                ".WWW..WWW.",
                "..YYYYYY..",
                ".YKKYYKKY.",
                ".YKKYYKKY.",
                "..YYYYYY..",
                "...Y..Y...",
                "..........",
            ],
            Sym::Flower => &[
                "...RRRR...",
                ".RRYYYYRR.",
                ".RRYWWYRR.",
                ".RRYYYYRR.",
                "...RRRR...",
                "....EE....",
                "...EEEE...",
                "....EE....",
            ],
            Sym::Skull => &[
                "..WWWWWW..",
                ".WWWWWWWW.",
                ".WWKKWWKK.",
                ".WWKKWWKK.",
                ".WWWWWWWW.",
                "..WWKWWK..",
                "..WWWWWW..",
                "..........",
            ],
            Sym::Bomb => &[
                "......OO..",
                ".....Y..O.",
                "...DDDD...",
                "..DDWWDD..",
                ".DDWDDDDD.",
                ".DDDDDDDD.",
                "..DDDDDD..",
                "...DDDD...",
            ],
        }
    }
}

const SYM_PALETTE: &[(char, Rgb)] = &[
    ('G', rgb(232, 184, 68)),
    ('Y', rgb(250, 224, 118)),
    ('W', rgb(246, 246, 248)),
    ('B', rgb(138, 86, 44)),
    ('b', rgb(110, 68, 34)),
    ('O', rgb(238, 152, 72)),
    ('E', rgb(98, 214, 144)),
    ('P', rgb(234, 138, 156)),
    ('C', rgb(104, 214, 244)),
    ('K', rgb(26, 30, 42)),
    ('R', rgb(234, 92, 126)),
    ('D', rgb(54, 60, 76)),
];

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
            total_earned: 0,
            best_score: 0,
            rent: 60,
            rent_cycle: 1,
            spins_left: 5,
            last_synergy_msg: String::new(),
            draft_choices: [Sym::Cat, Sym::Key, Sym::Bee],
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
        ];
        self.coins = 0;
        self.total_earned = 0;
        self.rent = 60;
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
            (0, 1, Sym::Coin),
            (2, 1, Sym::Cat),
            (3, 1, Sym::Milk),
            (4, 1, Sym::Coin),
            (1, 2, Sym::Bee),
            (2, 2, Sym::Flower),
            (4, 2, Sym::Bomb),
            (3, 3, Sym::Skull),
            (0, 3, Sym::Diamond),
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
        self.last_synergy_msg.clear();

        // Place up to 20 symbols from bag randomly onto the 5×4 board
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
                    if self.rng.f32() < 0.72 {
                        let pick = Sym::ALL[self.rng.range_usize(0, Sym::ALL.len())];
                        self.spin_preview[r][c] = Some(pick);
                    } else {
                        self.spin_preview[r][c] = None;
                    }
                }
            }
        }
    }

    fn cell_center_px(&self, c: usize, r: usize) -> (i32, i32) {
        let (gx, gy, cw, ch) = self.grid_geometry(self.w, self.h);
        let cx = (gx + c * cw + cw / 2) as i32;
        let cy = ((gy + r * ch) * 2 + ch) as i32;
        (cx, cy)
    }

    fn grid_geometry(&self, w: usize, h: usize) -> (usize, usize, usize, usize) {
        let top_y = if h >= 24 { 4 } else { 3 };
        let bot_y = play_bottom_row(h);
        let avail_h = bot_y.saturating_sub(top_y + 1).max(ROWS * 3);
        let avail_w = (w * 84 / 100).max(COLS * 10).min(w.saturating_sub(4));
        let cell_w = (avail_w / COLS).clamp(10, 42);
        let cell_h = (avail_h / ROWS).clamp(3, 13);
        let total_w = cell_w * COLS;
        let total_h = cell_h * ROWS;
        let gx = w.saturating_sub(total_w) / 2;
        let gy = top_y + avail_h.saturating_sub(total_h) / 2;
        (gx, gy, cell_w, cell_h)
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

        // 2. Diamond resonance (every Diamond gains +5 per extra Diamond)
        if diamond_coords.len() > 1 {
            let extra = (diamond_coords.len() as i64 - 1) * 5;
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
                    label: "АЛМАЗЫ!",
                });
            }
        }

        // 3. Adjacent (8-neighbor) synergies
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

                    match (s, other) {
                        (Sym::Key, Sym::Chest) if !used_cell[r][c] && !used_cell[nr][nc] => {
                            used_cell[r][c] = true;
                            used_cell[nr][nc] = true;
                            let b = 80;
                            self.cell_gain[nr][nc] += b;
                            gain += b;
                            remove_syms.push(Sym::Key);
                            remove_syms.push(Sym::Chest);
                            self.links.push(SynergyLink {
                                c0: c, r0: r, c1: nc, r1: nr,
                                col: self.theme.gold, label: "+80 КЛЮЧ+СУНДУК!",
                            });
                        }
                        (Sym::Cat, Sym::Milk) if !used_cell[nr][nc] => {
                            used_cell[nr][nc] = true;
                            let b = 35;
                            self.cell_gain[r][c] += b;
                            gain += b;
                            remove_syms.push(Sym::Milk);
                            self.links.push(SynergyLink {
                                c0: c, r0: r, c1: nc, r1: nr,
                                col: self.theme.accent2, label: "+35 КОТ+МОЛОКО!",
                            });
                        }
                        (Sym::Bee, Sym::Flower) => {
                            let b = 18;
                            self.cell_gain[r][c] += b / 2;
                            self.cell_gain[nr][nc] += b / 2;
                            gain += b;
                            self.links.push(SynergyLink {
                                c0: c, r0: r, c1: nc, r1: nr,
                                col: self.theme.good, label: "+18 ПЧЕЛА+ЦВЕТОК!",
                            });
                        }
                        (Sym::Bomb, Sym::Skull) if !used_cell[r][c] && !used_cell[nr][nc] => {
                            used_cell[r][c] = true;
                            used_cell[nr][nc] = true;
                            let b = 45;
                            self.cell_gain[r][c] += b;
                            gain += b;
                            remove_syms.push(Sym::Skull);
                            self.links.push(SynergyLink {
                                c0: c, r0: r, c1: nc, r1: nr,
                                col: self.theme.warn, label: "+45 БОМБА+ЧЕРЕП!",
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

        // Apply bag removals cleanly (keep at least 5 symbols so deck never empties)
        for sym in remove_syms {
            if self.bag.len() > 5 {
                if let Some(pos) = self.bag.iter().position(|&x| x == sym) {
                    self.bag.remove(pos);
                }
            }
        }

        gain = gain.max(1);
        self.coins += gain;
        self.total_earned += gain;
        self.best_score = self.best_score.max(self.total_earned);
        self.spins_left = (self.spins_left - 1).max(0);

        // Emit popups & sparkles for top synergies
        if let Some(first) = self.links.first() {
            self.last_synergy_msg = format!(
                "Спином заработано +{} ₽ · Синергия: {}",
                fmt_num(gain),
                first.label
            );
            sfx.play(SfxKind::Win);
        } else {
            self.last_synergy_msg = format!("Спином заработано +{} ₽", fmt_num(gain));
            sfx.play(SfxKind::Coin);
        }

        let links_snap: Vec<(usize, usize, Rgb, &'static str)> = self
            .links
            .iter()
            .take(3)
            .map(|l| (l.c1, l.r1, l.col, l.label))
            .collect();
        for (c, r, col, lbl) in links_snap {
            let (px, py) = self.cell_center_px(c, r);
            self.popups.push(px as f32, (py / 2) as f32, lbl, self.theme.bg, col);
            self.particles.burst(&mut self.rng, px as f32, py as f32, 14, 22.0, col, self.theme.gold, 16.0);
        }

        self.phase = Phase::SpinDone;
    }

    fn advance_after_spin(&mut self, sfx: &mut Sfx) {
        if self.spins_left == 0 {
            if self.coins >= self.rent {
                self.coins -= self.rent;
                self.rent_cycle += 1;
                self.rent = ((self.rent as f64) * 1.55).round() as i64 + 25;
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
                    34,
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
        // Roll 3 distinct interesting symbols for clean 3-card Russian draft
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
                let stop_at = 0.14 + (c as f32) * 0.075;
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

        let rent_col = if self.coins >= self.rent { th.good } else if self.spins_left <= 1 { th.bad } else { th.gold };
        let stats = [
            ("АРЕНДА", format!("{} / {} ₽", fmt_num(self.coins), fmt_num(self.rent)), rent_col),
            ("СПИНОВ", format!("{}", self.spins_left), if self.spins_left <= 1 { th.warn } else { th.accent2 }),
            ("КОЛОДА", format!("{} шт.", self.bag.len()), th.accent),
            ("ВСЕГО", format!("{} ₽", fmt_num(self.total_earned)), th.gold),
        ];
        draw_top_stats(canvas, th, &format!("◈ SYMBOLIC DEBT · ЦИКЛ #{}", self.rent_cycle), &stats, None);

        // Rent progress bar right below top bar
        let (gx, gy, cell_w, cell_h) = self.grid_geometry(canvas.w, canvas.h);
        let grid_w = cell_w * COLS;
        let grid_h = cell_h * ROWS;

        if canvas.h >= 24 {
            let bar_r = 2usize;
            let bar_w = grid_w.min(canvas.w.saturating_sub(12));
            let bar_x = canvas.w.saturating_sub(bar_w) / 2;
            let frac = (self.coins as f32 / self.rent.max(1) as f32).clamp(0.0, 1.0);
            draw_bar_px(
                canvas,
                bar_x as i32,
                (bar_r * 2) as i32,
                bar_w as i32,
                2,
                frac,
                if frac >= 1.0 { th.good } else { th.accent },
                th.gold,
                th.panel,
            );
            let bar_txt = if self.phase == Phase::SpinDone && !self.last_synergy_msg.is_empty() {
                self.last_synergy_msg.clone()
            } else {
                format!(
                    "Цель аренды #{}: {} / {} ₽  (осталось спинов: {})",
                    self.rent_cycle,
                    fmt_num(self.coins),
                    fmt_num(self.rent),
                    self.spins_left
                )
            };
            canvas.put_text_centered(2, canvas.w.saturating_sub(4), bar_r + 1, &bar_txt, th.text, None, true);
        }

        // --- HUGE 5×4 PIXEL-ART SLOT GRID ---
        let frame_bg = lerp_rgb(th.bg, th.panel, 0.55);
        canvas.fill_rect_px(
            gx as i32 - 1,
            (gy * 2) as i32 - 1,
            grid_w as i32 + 2,
            (grid_h * 2) as i32 + 2,
            th.border,
        );
        canvas.fill_rect_px(gx as i32, (gy * 2) as i32, grid_w as i32, (grid_h * 2) as i32, frame_bg);

        let board = if self.phase == Phase::Spinning {
            &self.spin_preview
        } else {
            &self.grid
        };

        for r in 0..ROWS {
            for c in 0..COLS {
                let cx0 = gx + c * cell_w;
                let cy0 = gy + r * cell_h;
                let px0 = cx0 as i32;
                let py0 = (cy0 * 2) as i32;
                let pw = cell_w as i32;
                let ph = (cell_h * 2) as i32;

                let has_link = self.phase == Phase::SpinDone
                    && self.links.iter().any(|l| (l.c0 == c && l.r0 == r) || (l.c1 == c && l.r1 == r));
                let cell_bg = if has_link {
                    lerp_rgb(th.panel, th.gold, 0.16)
                } else if (r + c) % 2 == 0 {
                    lerp_rgb(th.bg2, th.panel, 0.72)
                } else {
                    lerp_rgb(th.bg2, th.panel, 0.50)
                };
                let cell_bdr = if has_link { th.gold } else { lerp_rgb(th.bg2, th.border, 0.65) };

                canvas.fill_rect_px(px0 + 1, py0 + 1, pw - 2, ph - 2, cell_bg);
                canvas.stroke_rect_px(px0 + 1, py0 + 1, pw - 2, ph - 2, cell_bdr);

                if let Some(sym) = board[r][c] {
                    // Scale pixel-art sprite dynamically to fill the cell cleanly!
                    let avail_sprite_h = if cell_h >= 6 { ph - 6 } else { ph - 2 };
                    let avail_sprite_w = pw - 4;
                    let sx = (avail_sprite_w as f32 / 11.0).clamp(0.7, 2.8);
                    let sy = (avail_sprite_h as f32 / 9.0).clamp(0.55, 2.2);
                    let sc = sx.min(sy * 1.15);
                    let sprite_cy = if cell_h >= 6 {
                        py0 + (ph - 4) / 2
                    } else {
                        py0 + ph / 2
                    };
                    let bob = if has_link { ((self.t * 8.0).sin() * 1.0).round() as i32 } else { 0 };

                    blit_sprite_centered(
                        canvas,
                        sym.sprite(),
                        SYM_PALETTE,
                        px0 + pw / 2,
                        sprite_cy + bob,
                        sc,
                        sc.min(sy),
                        false,
                        Some(OUTLINE_DARK),
                        None,
                    );

                    // Crisp symbol name + coin gain on bottom row of cell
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
                        canvas.put_text_centered(cx0 + 1, cell_w.saturating_sub(2), lbl_r, &txt, col, Some(cell_bg), has_link);
                    }
                }
            }
        }

        // Glowing Synergy Connection Lines across the 5×4 grid!
        if self.phase == Phase::SpinDone {
            for link in &self.links {
                let (x0, y0) = self.cell_center_px(link.c0, link.r0);
                let (x1, y1) = self.cell_center_px(link.c1, link.r1);
                let pulse = 0.65 + 0.35 * (self.t * 7.0).sin();
                let line_col = lerp_rgb(link.col, th.gold, pulse * 0.45);
                canvas.thick_line_px(x0, y0, x1, y1, 2, line_col);
                canvas.fill_circle_px(x0, y0, 2, th.gold);
                canvas.fill_circle_px(x1, y1, 2, th.gold);
            }
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        // --- CLEAN 3-CARD RUSSIAN SYMBOL DRAFT MODAL ---
        if self.phase == Phase::Draft {
            let mw = canvas.w.saturating_sub(8).min(138).max(46).min(canvas.w.saturating_sub(2));
            let mh = canvas.h.saturating_sub(10).min(24).max(12).min(canvas.h.saturating_sub(4));
            let mx = canvas.w.saturating_sub(mw) / 2;
            let my = (canvas.h.saturating_sub(mh + 4) / 2).max(3);
            let bg = lerp_rgb(th.bg, th.panel, 0.96);
            canvas.draw_panel(mx, my, mw, mh, bg, th.gold, Some(("ДОБАВЬ НОВЫЙ СИМВОЛ В КОЛОДУ", th.gold)), true);

            let card_gap = 2usize;
            let card_w = (mw.saturating_sub(8 + card_gap * 2)) / 3;
            let card_h = mh.saturating_sub(5);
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

                // Scaled pixel-art icon in center of draft card
                if card_h >= 9 {
                    let sp_y = ((cy0 + card_h / 2) * 2) as i32 - 2;
                    let sc = if card_w >= 28 && card_h >= 14 { 1.6 } else { 1.0 };
                    blit_sprite_centered(
                        canvas,
                        sym.sprite(),
                        SYM_PALETTE,
                        (cx0 + card_w / 2) as i32,
                        sp_y,
                        sc,
                        sc * 0.85,
                        false,
                        Some(OUTLINE_DARK),
                        None,
                    );
                }

                let base_s = format!("База: +{} ₽", sym.base_val());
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
                let score_l = format!("Заработано всего: {} ₽ · Рекорд: {} ₽", fmt_num(self.total_earned), fmt_num(self.best_score));
                draw_gameover_card(
                    canvas,
                    th,
                    "АРЕНДА ПРОСРОЧЕНА!",
                    &cause,
                    "Совет: собирай пары Ключ+Сундук (+80), Кот+Молоко (+35) и Пчела+Цветок!",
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
                    "Крути барабан 5×4, строй синергии символов и оплачивай аренду каждые 5 спинов!",
                    &[
                        ("Ключ+Сундук", th.gold, "Рядом на поле открывают клад +80 ₽!"),
                        ("Кот+Молоко", th.accent2, "Кот выпивает соседнее Молоко (+35 ₽)!"),
                        ("Пчела+Цветок", th.good, "Опыляют друг друга каждый спин (+18 ₽)!"),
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
                    "Ключ + Сундук рядом: +80 ₽ · Кот + Молоко рядом: +35 ₽.",
                    "Пчела + Цветок рядом: +18 ₽ каждый спин (не сгорают!).",
                    "Алмазы усиливают друг друга по всему полю (+5 ₽ за каждый лишний).",
                    "Бомба взрывает соседний проклятый Череп за +45 ₽!",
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
