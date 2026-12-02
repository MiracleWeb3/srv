//! CHRONO-DIFF — Scaled pixel-art time-loop stealth puzzle lab.
//! Pressure plates, laser gates, patrolling security drones with crisp raycasted filled vision cones,
//! animated operative sprite + glowing cyan/violet ghost clones replaying your exact recorded steps!

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::sprite::{blit_sprite_centered, ParticlePool, PopupManager, OUTLINE_DARK};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_here_marker, draw_start_card,
    draw_top_stats, draw_turn_banner, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::strategy::Stage;
use crate::term::Key;

const GRID_W: usize = 18;
const GRID_H: usize = 10;

const OP_SPRITE: &[&str] = &[
    "..CCCC..",
    ".CWWWWC.",
    "..BBBB..",
    ".BBBBBB.",
    "B.BBBB.B",
    "..B..B..",
    ".DD..DD.",
];

const DRONE_SPRITE: &[&str] = &[
    "..RRRR..",
    ".RGGGGGR",
    "RGWWWWGR",
    ".RGGGGGR",
    "..R..R..",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cell {
    Wall,
    Floor,
    Start,
    Exit,
    Plate(u8),
    Gate(u8),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Start,
    Playing,
    Victory,
    GameOver,
}

#[derive(Clone)]
struct DroneSpec {
    waypoints: &'static [(i32, i32)],
    range: i32,
}

struct LevelSpec {
    name: &'static str,
    hint: &'static str,
    rows: [&'static str; GRID_H],
    drones: &'static [DroneSpec],
}

const LEVELS: &[LevelSpec] = &[
    LevelSpec {
        name: "Сектор 01 · Первый откат",
        hint: "Встань на синюю кнопку [A], нажми [Space] — клон удержит лазер открытым!",
        rows: [
            "##################",
            "#S.....#....#....#",
            "#......#....#..E.#",
            "#..a...#....A....#",
            "#......#....#....#",
            "#...........######",
            "#..####..........#",
            "#..#..#....####..#",
            "#................#",
            "##################",
        ],
        drones: &[],
    },
    LevelSpec {
        name: "Сектор 02 · Часовой дрон",
        hint: "Запиши клона на кнопке [A], затем проскочи за спиной охранного дрона!",
        rows: [
            "##################",
            "#S...............#",
            "#..###.....###...#",
            "#..#.#.....#.#...#",
            "#..#.#..a..#.#...#",
            "#....#.....#.....#",
            "#####.......######",
            "#...........A..E.#",
            "#...........#....#",
            "##################",
        ],
        drones: &[DroneSpec {
            waypoints: &[(2, 7), (10, 7)],
            range: 4,
        }],
    },
    LevelSpec {
        name: "Сектор 03 · Двойной замок",
        hint: "Клон 1 держит синюю кнопку [A], клон 2 проходит внутрь на янтарную [B]!",
        rows: [
            "##################",
            "#S..#.......#....#",
            "#...#...b...#..E.#",
            "#.a.#.......B....#",
            "#...#..###..#....#",
            "#...A.......######",
            "#...#............#",
            "#...#....####....#",
            "#...#............#",
            "##################",
        ],
        drones: &[DroneSpec {
            waypoints: &[(5, 6), (11, 6)],
            range: 3,
        }],
    },
    LevelSpec {
        name: "Сектор 04 · Перекрёсток сканеров",
        hint: "Используй укрытия и ожидание [E], чтобы обойти оба луча сканеров.",
        rows: [
            "##################",
            "#S.......#.......#",
            "#..###...#..###..#",
            "#................#",
            "####...#####...###",
            "#......a.........#",
            "#..###.....#######",
            "#..........#...E.#",
            "#..........A.....#",
            "##################",
        ],
        drones: &[
            DroneSpec {
                waypoints: &[(2, 3), (14, 3)],
                range: 4,
            },
            DroneSpec {
                waypoints: &[(9, 7), (2, 7)],
                range: 4,
            },
        ],
    },
    LevelSpec {
        name: "Сектор 05 · Зеркальный коридор",
        hint: "Запиши двух клонов в нижнем крыле — они откроют верхний коридор к выходу!",
        rows: [
            "##################",
            "#S.....#....#..E.#",
            "#..##..A....B....#",
            "#......#....#....#",
            "####.###....######",
            "#................#",
            "#.a..###....###..#",
            "#....#........#..#",
            "#.........b......#",
            "##################",
        ],
        drones: &[
            DroneSpec {
                waypoints: &[(2, 5), (15, 5)],
                range: 4,
            },
            DroneSpec {
                waypoints: &[(10, 1), (10, 5)],
                range: 3,
            },
        ],
    },
    LevelSpec {
        name: "Сектор 06 · Ядро Бюро",
        hint: "Финал! Клон 1 — на [A] наверху, клон 2 — на [B] внутри, затем к выходу!",
        rows: [
            "##################",
            "#S.....#.........#",
            "#..##..#..##..a..#",
            "#......#.........#",
            "#...####....####.#",
            "#................#",
            "#..###############",
            "#......A..b.#..E.#",
            "#..##..#....B....#",
            "##################",
        ],
        drones: &[
            DroneSpec {
                waypoints: &[(8, 3), (16, 3)],
                range: 3,
            },
            DroneSpec {
                waypoints: &[(14, 5), (2, 5)],
                range: 4,
            },
            DroneSpec {
                waypoints: &[(2, 7), (6, 7)],
                range: 3,
            },
        ],
    },
];

struct DroneState {
    cycle: Vec<(i32, i32, i32, i32)>, // (x, y, dir_x, dir_y)
    range: i32,
    vis_x: f32,
    vis_y: f32,
}

impl DroneState {
    fn from_spec(spec: &DroneSpec) -> Self {
        let mut pts = Vec::new();
        let wps = spec.waypoints;
        if wps.len() >= 2 {
            // Walk forward then back for smooth deterministic ping-pong patrol
            let mut legs = Vec::new();
            for i in 0..wps.len() - 1 {
                legs.push((wps[i], wps[i + 1]));
            }
            for i in (1..wps.len()).rev() {
                legs.push((wps[i], wps[i - 1]));
            }
            for ((x0, y0), (x1, y1)) in legs {
                let dx = (x1 - x0).signum();
                let dy = (y1 - y0).signum();
                let mut cx = x0;
                let mut cy = y0;
                while cx != x1 || cy != y1 {
                    pts.push((cx, cy, dx, dy));
                    cx += dx;
                    cy += dy;
                }
            }
        }
        if pts.is_empty() {
            pts.push((1, 1, 1, 0));
        }
        let (sx, sy, _, _) = pts[0];
        Self {
            cycle: pts,
            range: spec.range,
            vis_x: sx as f32,
            vis_y: sy as f32,
        }
    }

    fn at_step(&self, step: usize) -> (i32, i32, i32, i32) {
        self.cycle[step % self.cycle.len()]
    }
}

struct GhostClone {
    path: Vec<(i32, i32)>,
    color: Rgb,
    vis_x: f32,
    vis_y: f32,
}

impl GhostClone {
    fn pos_at(&self, step: usize) -> (i32, i32) {
        if self.path.is_empty() {
            (1, 1)
        } else {
            self.path[step.min(self.path.len() - 1)]
        }
    }
}

struct ChronoDiffGame {
    w: usize,
    h: usize,
    th: Theme,
    rng: Rng,
    phase: Phase,
    help_open: bool,
    ever_played: bool,
    score: i64,
    best: i64,
    t: f32,

    level_idx: usize,
    grid: Vec<Cell>,
    start_pos: (i32, i32),
    px: i32,
    py: i32,
    vis_x: f32,
    vis_y: f32,
    facing_left: bool,
    hp: i32,

    step_idx: usize,
    recording: Vec<(i32, i32)>,
    clones: Vec<GhostClone>,
    drones: Vec<DroneState>,
    plate_active: [bool; 2],
    rewind_flash: f32,
    caught_flash: f32,

    particles: ParticlePool,
    popups: PopupManager,
    status_ru: String,
    cause_ru: String,
    tip_ru: String,
}

impl ChronoDiffGame {
    fn new(w: usize, h: usize) -> Self {
        let mut g = Self {
            w,
            h,
            th: THEMES[2], // Twilight Slate default
            rng: Rng::from_time(),
            phase: Phase::Start,
            help_open: false,
            ever_played: false,
            score: 0,
            best: 0,
            t: 0.0,
            level_idx: 0,
            grid: vec![Cell::Wall; GRID_W * GRID_H],
            start_pos: (1, 1),
            px: 1,
            py: 1,
            vis_x: 1.0,
            vis_y: 1.0,
            facing_left: false,
            hp: 3,
            step_idx: 0,
            recording: Vec::new(),
            clones: Vec::new(),
            drones: Vec::new(),
            plate_active: [false; 2],
            rewind_flash: 0.0,
            caught_flash: 0.0,
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
            status_ru: String::new(),
            cause_ru: String::new(),
            tip_ru: String::new(),
        };
        g.load_level(0);
        g
    }

    fn cell(&self, x: i32, y: i32) -> Cell {
        if x < 0 || y < 0 || x as usize >= GRID_W || y as usize >= GRID_H {
            Cell::Wall
        } else {
            self.grid[y as usize * GRID_W + x as usize]
        }
    }

    fn restart(&mut self) {
        self.score = 0;
        self.hp = 3;
        self.phase = Phase::Playing;
        self.ever_played = true;
        self.particles.clear();
        self.popups.clear();
        self.load_level(0);
    }

    fn load_level(&mut self, idx: usize) {
        self.level_idx = idx.min(LEVELS.len() - 1);
        let spec = &LEVELS[self.level_idx];
        self.grid.fill(Cell::Wall);
        let mut sp = (1, 1);
        for (y, row) in spec.rows.iter().enumerate() {
            for (x, ch) in row.chars().enumerate().take(GRID_W) {
                let c = match ch {
                    '#' => Cell::Wall,
                    'S' => {
                        sp = (x as i32, y as i32);
                        Cell::Start
                    }
                    'E' => Cell::Exit,
                    'a' => Cell::Plate(0),
                    'A' => Cell::Gate(0),
                    'b' => Cell::Plate(1),
                    'B' => Cell::Gate(1),
                    _ => Cell::Floor,
                };
                self.grid[y * GRID_W + x] = c;
            }
        }
        self.start_pos = sp;
        self.px = sp.0;
        self.py = sp.1;
        self.vis_x = sp.0 as f32;
        self.vis_y = sp.1 as f32;
        self.facing_left = false;
        self.step_idx = 0;
        self.recording = vec![sp];
        self.clones.clear();
        self.drones = spec.drones.iter().map(DroneState::from_spec).collect();
        self.plate_active = [false; 2];
        self.status_ru = spec.hint.into();
    }

    fn grid_layout(stage: &Stage) -> (i32, i32, i32, i32) {
        let tw = ((stage.px_w - 4) / GRID_W as i32).clamp(3, 13);
        let th = ((stage.px_h - 4) / GRID_H as i32).clamp(3, 11);
        // Keep tiles clean and nearly square-ish without distortion
        let tile_w = tw.min(th + 2).max(3);
        let tile_h = th.min(tw).max(3);
        let tot_w = tile_w * GRID_W as i32;
        let tot_h = tile_h * GRID_H as i32;
        let gx0 = stage.px_x0 + (stage.px_w - tot_w) / 2;
        let gy0 = stage.px_y0 + (stage.px_h - tot_h) / 2;
        (gx0, gy0, tile_w, tile_h)
    }

    fn update_plates(&mut self) {
        let mut active = [false; 2];
        if let Cell::Plate(id) = self.cell(self.px, self.py) {
            if (id as usize) < 2 {
                active[id as usize] = true;
            }
        }
        for c in &self.clones {
            let (cx, cy) = c.pos_at(self.step_idx);
            if let Cell::Plate(id) = self.cell(cx, cy) {
                if (id as usize) < 2 {
                    active[id as usize] = true;
                }
            }
        }
        self.plate_active = active;
    }

    fn is_tile_seen_by_drone(&self, d: &DroneState, tx: i32, ty: i32) -> bool {
        let (dx0, dy0, fx, fy) = d.at_step(self.step_idx);
        let rx = tx - dx0;
        let ry = ty - dy0;
        let forward = rx * fx + ry * fy;
        let side = (rx * fy - ry * fx).abs();
        if forward < 0 || forward > d.range {
            return false;
        }
        // Narrow cone expanding smoothly from drone
        if forward == 0 && side == 0 {
            return true;
        }
        if side > (forward + 1) / 2 {
            return false;
        }
        // Raycast grid occlusion against walls
        let steps = rx.abs().max(ry.abs()).max(1);
        for s in 1..=steps {
            let sx = dx0 + (rx * s + steps / 2 * rx.signum()) / steps;
            let sy = dy0 + (ry * s + steps / 2 * ry.signum()) / steps;
            if self.cell(sx, sy) == Cell::Wall {
                return false;
            }
            if sx == tx && sy == ty {
                return true;
            }
        }
        true
    }

    fn advance_turn(&mut self, dx: i32, dy: i32, sfx: &mut Sfx) {
        if dx < 0 {
            self.facing_left = true;
        } else if dx > 0 {
            self.facing_left = false;
        }

        let nx = self.px + dx;
        let ny = self.py + dy;
        let target_cell = self.cell(nx, ny);
        if target_cell == Cell::Wall {
            sfx.play(SfxKind::Hit);
            return;
        }

        // Check gate state at next step (taking clones' next positions into account!)
        let next_step = self.step_idx + 1;
        let mut next_plates = [false; 2];
        if let Cell::Plate(id) = target_cell {
            if (id as usize) < 2 {
                next_plates[id as usize] = true;
            }
        }
        for c in &self.clones {
            let (cx, cy) = c.pos_at(next_step);
            if let Cell::Plate(id) = self.cell(cx, cy) {
                if (id as usize) < 2 {
                    next_plates[id as usize] = true;
                }
            }
        }

        if let Cell::Gate(id) = target_cell {
            if !next_plates[id as usize] {
                self.trigger_caught("Оперативник задел активный лазерный барьер!", sfx);
                return;
            }
        }

        // Commit turn
        self.px = nx;
        self.py = ny;
        self.step_idx = next_step;
        self.recording.push((nx, ny));
        self.update_plates();
        sfx.play(SfxKind::Select);

        // Check if standing on Exit!
        if self.cell(self.px, self.py) == Cell::Exit {
            let loop_bonus = (3i64 - self.clones.len() as i64).max(0) * 120;
            let pts = 350 + (self.level_idx as i64) * 120 + loop_bonus;
            self.score += pts;
            self.best = self.best.max(self.score);
            sfx.play(SfxKind::Win);

            let stage = Stage::compute(self.w, self.h);
            let (gx0, gy0, tw, th) = Self::grid_layout(&stage);
            let ex = gx0 + self.px * tw + tw / 2;
            let ey = gy0 + self.py * th + th / 2;
            self.particles.burst(&mut self.rng, ex as f32, ey as f32, 18, 30.0, self.th.gold, self.th.good, 0.0);

            if self.level_idx + 1 >= LEVELS.len() {
                self.phase = Phase::Victory;
                self.cause_ru = "Все 6 секторов лаборатории взломаны безупречно!".into();
                self.tip_ru = "Нажми [Space], чтобы пройти заново и побить рекорд по минимуму клонов!".into();
            } else {
                let next_i = self.level_idx + 1;
                self.load_level(next_i);
                self.popups.push(
                    ex as f32,
                    (ey / 2).saturating_sub(1) as f32,
                    format!("СЕКТОР ПРОЙДЕН! +{}", pts),
                    self.th.bg,
                    self.th.gold,
                );
            }
            return;
        }

        // Check drone vision cones!
        let caught_by_drone = self.drones.iter().any(|d| self.is_tile_seen_by_drone(d, self.px, self.py));
        if caught_by_drone {
            self.trigger_caught("Охранный дрон засёк тебя в конусе сканера!", sfx);
        }
    }

    fn trigger_caught(&mut self, reason: &str, sfx: &mut Sfx) {
        self.hp -= 1;
        self.caught_flash = 0.4;
        sfx.play(SfxKind::Crash);

        let stage = Stage::compute(self.w, self.h);
        let (gx0, gy0, tw, th) = Self::grid_layout(&stage);
        let sx = gx0 + self.px * tw + tw / 2;
        let sy = gy0 + self.py * th + th / 2;
        self.particles.burst(&mut self.rng, sx as f32, sy as f32, 16, 28.0, self.th.bad, self.th.warn, 0.0);

        if self.hp <= 0 {
            self.phase = Phase::GameOver;
            self.cause_ru = reason.into();
            self.tip_ru = "Совет: нажимай [E], чтобы переждать ход в укрытии, и [Space] для создания клона!".into();
        } else {
            // Emergency chronoloop rewind of current attempt (keeps existing clones!)
            self.px = self.start_pos.0;
            self.py = self.start_pos.1;
            self.step_idx = 0;
            self.recording = vec![self.start_pos];
            self.update_plates();
            self.popups.push(sx as f32, (sy / 2).saturating_sub(1) as f32, "ТРЕВОГА! -1 HP", self.th.bg, self.th.bad);
            self.status_ru = format!("{} Авто-откат петли! Целостность: {}/3", reason, self.hp);
        }
    }

    fn trigger_rewind_clone(&mut self, sfx: &mut Sfx) {
        if self.recording.len() <= 1 {
            self.status_ru = "Сначала сделай несколько шагов (например, встань на кнопку), потом жми [Space]!".into();
            sfx.play(SfxKind::Hit);
            return;
        }
        let palette = [
            rgb(104, 218, 242), // Cyan ghost
            rgb(196, 140, 242), // Violet ghost
            rgb(122, 224, 178), // Mint ghost
        ];
        if self.clones.len() >= 3 {
            self.clones.remove(0);
        }
        let col = palette[self.clones.len() % palette.len()];
        let saved = std::mem::replace(&mut self.recording, vec![self.start_pos]);
        self.clones.push(GhostClone {
            path: saved,
            color: col,
            vis_x: self.start_pos.0 as f32,
            vis_y: self.start_pos.1 as f32,
        });

        self.px = self.start_pos.0;
        self.py = self.start_pos.1;
        self.vis_x = self.start_pos.0 as f32;
        self.vis_y = self.start_pos.1 as f32;
        self.step_idx = 0;
        self.rewind_flash = 0.35;
        for c in &mut self.clones {
            let (cx, cy) = c.pos_at(0);
            c.vis_x = cx as f32;
            c.vis_y = cy as f32;
        }
        for d in &mut self.drones {
            let (dx, dy, _, _) = d.at_step(0);
            d.vis_x = dx as f32;
            d.vis_y = dy as f32;
        }
        self.update_plates();
        sfx.play(SfxKind::Slowmo);

        let stage = Stage::compute(self.w, self.h);
        let (gx0, gy0, tw, th) = Self::grid_layout(&stage);
        let sx = gx0 + self.start_pos.0 * tw + tw / 2;
        let sy = gy0 + self.start_pos.1 * th + th / 2;
        self.particles.burst(&mut self.rng, sx as f32, sy as f32, 18, 32.0, col, self.th.text, 0.0);
        self.popups.push(sx as f32, (sy / 2).saturating_sub(1) as f32, "КЛОН СОЗДАН!", self.th.bg, col);
        self.status_ru = format!(
            "Откат времени! Клон #{} повторяет твой маршрут — иди к лазерной двери!",
            self.clones.len()
        );
    }

    fn reset_loops(&mut self, sfx: &mut Sfx) {
        self.load_level(self.level_idx);
        sfx.play(SfxKind::Select);
        self.status_ru = "Все временные петли сектора сброшены — чистая запись!".into();
    }
}

impl Game for ChronoDiffGame {
    fn title(&self) -> &str {
        "CHRONO-DIFF"
    }

    fn resize(&mut self, w: usize, h: usize) {
        self.w = w;
        self.h = h;
    }

    fn set_theme(&mut self, theme: Theme) {
        self.th = theme;
    }

    fn on_key(&mut self, key: Key, sfx: &mut Sfx) {
        if self.help_open {
            if matches!(key, Key::Help | Key::Space | Key::Enter | Key::Esc) {
                self.help_open = false;
                sfx.play(SfxKind::Select);
            }
            return;
        }
        if key == Key::Help {
            self.help_open = true;
            sfx.play(SfxKind::Select);
            return;
        }
        if key == Key::Restart {
            self.restart();
            sfx.play(SfxKind::Confirm);
            return;
        }

        match self.phase {
            Phase::Start => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.phase = Phase::Playing;
                    self.ever_played = true;
                    sfx.play(SfxKind::Confirm);
                }
            }
            Phase::GameOver | Phase::Victory => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.restart();
                    sfx.play(SfxKind::Confirm);
                }
            }
            Phase::Playing => match key {
                Key::Up => self.advance_turn(0, -1, sfx),
                Key::Down => self.advance_turn(0, 1, sfx),
                Key::Left => self.advance_turn(-1, 0, sfx),
                Key::Right => self.advance_turn(1, 0, sfx),
                Key::Action => self.advance_turn(0, 0, sfx), // Wait 1 tick in place!
                Key::Space | Key::Enter => self.trigger_rewind_clone(sfx),
                Key::Alt => self.reset_loops(sfx),
                _ => {}
            },
        }
    }

    fn step(&mut self, dt: f32, _sfx: &mut Sfx) {
        self.t += dt;
        self.particles.step(dt);
        self.popups.step(dt);
        self.rewind_flash = (self.rewind_flash - dt).max(0.0);
        self.caught_flash = (self.caught_flash - dt).max(0.0);

        let k = (dt * 18.0).min(1.0);
        self.vis_x += (self.px as f32 - self.vis_x) * k;
        self.vis_y += (self.py as f32 - self.vis_y) * k;
        for c in &mut self.clones {
            let (tx, ty) = c.pos_at(self.step_idx);
            c.vis_x += (tx as f32 - c.vis_x) * k;
            c.vis_y += (ty as f32 - c.vis_y) * k;
        }
        for d in &mut self.drones {
            let (tx, ty, _, _) = d.at_step(self.step_idx);
            d.vis_x += (tx as f32 - d.vis_x) * k;
            d.vis_y += (ty as f32 - d.vis_y) * k;
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let bg_top = lerp_rgb(self.th.bg, rgb(12, 16, 26), 0.7);
        let bg_bot = lerp_rgb(self.th.bg, rgb(17, 21, 34), 0.7);
        canvas.clear_grad_v(bg_top, bg_bot);

        let stage = Stage::compute(canvas.w, canvas.h);
        let (gx0, gy0, tw, th) = Self::grid_layout(&stage);

        // Lab outer frame
        let tot_w = tw * GRID_W as i32;
        let tot_h = th * GRID_H as i32;
        let frame_col = if self.rewind_flash > 0.05 {
            self.th.accent2
        } else if self.caught_flash > 0.05 {
            self.th.bad
        } else {
            self.th.border
        };
        canvas.stroke_rect_px(gx0 - 1, gy0 - 1, tot_w + 2, tot_h + 2, frame_col);

        // Pass 1: Render lab tiles
        let floor_a = rgb(24, 30, 44);
        let floor_b = rgb(28, 35, 50);
        let wall_body = rgb(52, 62, 82);
        let wall_hi = rgb(78, 92, 118);
        let wall_sh = rgb(30, 36, 48);

        for y in 0..GRID_H as i32 {
            for x in 0..GRID_W as i32 {
                let sx = gx0 + x * tw;
                let sy = gy0 + y * th;
                let tile = self.cell(x, y);
                let chk = ((x + y) & 1) == 0;
                match tile {
                    Cell::Wall => {
                        canvas.fill_rect_px(sx, sy, tw, th, wall_body);
                        canvas.fill_rect_px(sx, sy, tw, 1, wall_hi);
                        canvas.fill_rect_px(sx, sy + th - 1, tw, 1, wall_sh);
                    }
                    Cell::Floor => {
                        canvas.fill_rect_px(sx, sy, tw, th, if chk { floor_a } else { floor_b });
                    }
                    Cell::Start => {
                        canvas.fill_rect_px(sx, sy, tw, th, rgb(22, 38, 56));
                        canvas.stroke_rect_px(sx + 1, sy + 1, (tw - 2).max(1), (th - 2).max(1), rgb(96, 198, 232));
                    }
                    Cell::Exit => {
                        let pulse = 0.78 + 0.22 * (self.t * 3.8).sin();
                        canvas.fill_rect_px(sx, sy, tw, th, rgb(32, 54, 46));
                        canvas.stroke_rect_px(sx + 1, sy + 1, (tw - 2).max(1), (th - 2).max(1), scale_rgb(self.th.gold, pulse));
                        if tw >= 5 && th >= 4 {
                            canvas.fill_rect_px(sx + tw / 2 - 1, sy + th / 2 - 1, 2, 2, self.th.gold);
                        }
                    }
                    Cell::Plate(id) => {
                        let base_col = if id == 0 { rgb(92, 206, 238) } else { rgb(238, 184, 82) };
                        let on = self.plate_active[id as usize];
                        canvas.fill_rect_px(sx, sy, tw, th, floor_a);
                        let fill = if on { base_col } else { scale_rgb(base_col, 0.42) };
                        canvas.fill_rect_px(sx + 1, sy + 1, (tw - 2).max(1), (th - 2).max(1), fill);
                        canvas.stroke_rect_px(sx + 1, sy + 1, (tw - 2).max(1), (th - 2).max(1), base_col);
                    }
                    Cell::Gate(id) => {
                        let base_col = if id == 0 { rgb(92, 206, 238) } else { rgb(238, 184, 82) };
                        let open = self.plate_active[id as usize];
                        canvas.fill_rect_px(sx, sy, tw, th, floor_a);
                        if open {
                            // Open gate emitter pads on edges only
                            canvas.fill_rect_px(sx, sy, 2, 2, scale_rgb(base_col, 0.55));
                            canvas.fill_rect_px(sx + tw - 2, sy + th - 2, 2, 2, scale_rgb(base_col, 0.55));
                        } else {
                            // Active solid laser beams
                            let beam = lerp_rgb(base_col, rgb(246, 246, 250), 0.25 + 0.15 * (self.t * 6.0).sin());
                            canvas.fill_rect_px(sx + tw / 2 - 1, sy, 2.min(tw), th, beam);
                            canvas.fill_rect_px(sx, sy + th / 2, tw, 1, beam);
                        }
                    }
                }
            }
        }

        // Pass 2: Crisp filled drone vision cones (tile-accurate & wall-occluded!)
        let cone_col = rgb(224, 92, 98);
        for d in &self.drones {
            let (dx0, dy0, _, _) = d.at_step(self.step_idx);
            let r = d.range;
            for ty in (dy0 - r).max(0)..=(dy0 + r).min(GRID_H as i32 - 1) {
                for tx in (dx0 - r).max(0)..=(dx0 + r).min(GRID_W as i32 - 1) {
                    if self.cell(tx, ty) != Cell::Wall && self.is_tile_seen_by_drone(d, tx, ty) {
                        let sx = gx0 + tx * tw;
                        let sy = gy0 + ty * th;
                        for py in sy..(sy + th) {
                            for px in sx..(sx + tw) {
                                canvas.blend_px(px, py, cone_col, 0.28);
                            }
                        }
                        canvas.stroke_rect_px(sx, sy, tw, th, scale_rgb(cone_col, 0.6));
                    }
                }
            }
        }

        // Subtle label letters on plates & exit so they're unmistakable
        for y in 0..GRID_H as i32 {
            for x in 0..GRID_W as i32 {
                let cx = (gx0 + x * tw + tw / 2).max(0) as usize;
                let cr = ((gy0 + y * th + th / 2) / 2).max(0) as usize;
                match self.cell(x, y) {
                    Cell::Plate(0) => canvas.put_char(cx, cr, 'A', rgb(10, 18, 28), None, true),
                    Cell::Plate(1) => canvas.put_char(cx, cr, 'B', rgb(18, 14, 10), None, true),
                    Cell::Exit => canvas.put_char(cx, cr, '◈', self.th.gold, None, true),
                    _ => {}
                }
            }
        }

        let sp_scale_x = (tw as f32 / 8.0).clamp(0.55, 1.5);
        let sp_scale_y = (th as f32 / 7.5).clamp(0.55, 1.45);

        // Pass 3: Render Ghost Clones with glowing trail dots!
        for c in &self.clones {
            // Subtle breadcrumb trail of recorded path
            for (i, &(rx, ry)) in c.path.iter().enumerate() {
                if i <= self.step_idx {
                    let bx = gx0 + rx * tw + tw / 2;
                    let by = gy0 + ry * th + th / 2;
                    canvas.set_px(bx, by, scale_rgb(c.color, 0.65));
                }
            }
            let cx = gx0 + ((c.vis_x + 0.5) * tw as f32).round() as i32;
            let cy = gy0 + ((c.vis_y + 0.5) * th as f32).round() as i32;
            let g_pal: &[(char, Rgb)] = &[
                ('C', c.color),
                ('W', rgb(238, 246, 255)),
                ('B', scale_rgb(c.color, 0.65)),
                ('D', scale_rgb(c.color, 0.42)),
            ];
            blit_sprite_centered(
                canvas,
                OP_SPRITE,
                g_pal,
                cx,
                cy,
                sp_scale_x,
                sp_scale_y,
                false,
                Some(OUTLINE_DARK),
                None,
            );
        }

        // Pass 4: Render Security Drones
        let drone_pal: &[(char, Rgb)] = &[
            ('R', rgb(224, 86, 98)),
            ('G', rgb(92, 104, 124)),
            ('W', rgb(252, 232, 168)),
        ];
        for d in &self.drones {
            let (_, _, fx, _) = d.at_step(self.step_idx);
            let dx = gx0 + ((d.vis_x + 0.5) * tw as f32).round() as i32;
            let dy = gy0 + ((d.vis_y + 0.5) * th as f32).round() as i32;
            blit_sprite_centered(
                canvas,
                DRONE_SPRITE,
                drone_pal,
                dx,
                dy,
                sp_scale_x,
                sp_scale_y,
                fx < 0,
                Some(OUTLINE_DARK),
                None,
            );
        }

        // Pass 5: Render Player Operative Sprite
        let px_s = gx0 + ((self.vis_x + 0.5) * tw as f32).round() as i32;
        let py_s = gy0 + ((self.vis_y + 0.5) * th as f32).round() as i32;
        let op_pal: &[(char, Rgb)] = &[
            ('C', self.th.gold),
            ('W', rgb(246, 248, 252)),
            ('B', rgb(98, 212, 164)),
            ('D', rgb(56, 76, 96)),
        ];
        blit_sprite_centered(
            canvas,
            OP_SPRITE,
            op_pal,
            px_s,
            py_s,
            sp_scale_x,
            sp_scale_y,
            self.facing_left,
            Some(OUTLINE_DARK),
            if self.caught_flash > 0.15 { Some(self.th.bad) } else { None },
        );

        self.particles.render(canvas);
        self.popups.render(canvas);

        // Top stats + live turn banner + bottom action buttons
        let spec = &LEVELS[self.level_idx];
        let stats = [
            ("СЕКТОР", format!("{}/{}", self.level_idx + 1, LEVELS.len()), self.th.accent2),
            ("КЛОНЫ", format!("{}/3", self.clones.len()), rgb(196, 140, 242)),
            ("ТАКТ", format!("{}", self.step_idx), self.th.text),
            ("СЧЁТ", fmt_num(self.score), self.th.gold),
        ];
        draw_top_stats(canvas, &self.th, "CHRONO-DIFF", &stats, Some((self.hp, 3)));
        draw_turn_banner(
            canvas,
            &self.th,
            1,
            &format!("{} — {}", spec.name, self.status_ru),
            if self.caught_flash > 0.05 { self.th.bad } else { self.th.accent },
        );

        let clone_btn = if self.recording.len() > 1 {
            ActionBtn::primary("Space", "Откат + Клон", rgb(118, 214, 242))
        } else {
            ActionBtn::disabled("Space", "Откат + Клон", self.th.muted)
        };
        let btns = [
            ActionBtn::normal("←→↑↓", "Шаг", self.th.good),
            clone_btn,
            ActionBtn::normal("E", "Ждать такт", self.th.warn),
            ActionBtn::normal("X", "Сброс петель", self.th.muted),
        ];
        draw_action_buttons(canvas, &self.th, &btns);

        if self.phase == Phase::Start {
            let pulse = 0.5 + 0.5 * (self.t * 4.0).sin();
            draw_here_marker(
                canvas,
                &self.th,
                px_s.clamp(4, canvas.w as i32 - 4) as usize,
                ((py_s - th).max(6) / 2) as usize,
                "ТЫ ЗДЕСЬ",
                pulse,
            );
            draw_start_card(
                canvas,
                &self.th,
                "CHRONO-DIFF",
                "Создавай временных клонов из прошлых шагов и взломай 6 секторов!",
                &[
                    ("A/B", rgb(104, 212, 242), "Кнопки открывают лазерные двери того же цвета"),
                    ("◈", self.th.gold, "Золотой терминал — выход из сектора"),
                    ("●", self.th.bad, "Конусы сканеров дронов — обходи или жди [E]"),
                ],
                &[
                    ("←→↑↓ / WASD", "Сделать шаг (каждый шаг записывается)"),
                    ("Space / Enter", "Откат времени + Клон повторяет твой маршрут!"),
                    ("E / Z", "Пропустить 1 такт на месте · [X] Сброс петель"),
                ],
                self.t,
            );
        } else if self.phase == Phase::GameOver || self.phase == Phase::Victory {
            let won = self.phase == Phase::Victory;
            draw_gameover_card(
                canvas,
                &self.th,
                if won { "ЛАБОРАТОРИЯ ВЗЛОМАНА!" } else { "ПЕТЛЯ РАЗРУШЕНА" },
                &self.cause_ru,
                &self.tip_ru,
                &format!(
                    "Сектор: {}/{}  ·  Счёт: {}  ·  Рекорд: {}",
                    self.level_idx + 1,
                    LEVELS.len(),
                    fmt_num(self.score),
                    fmt_num(self.best)
                ),
                won,
                Some((px_s, py_s)),
                self.t,
            );
        }

        if self.help_open {
            draw_help_card(
                canvas,
                &self.th,
                "ПРАВИЛА: CHRONO-DIFF",
                &[
                    "• Каждый твой шаг записывается в хронологию текущей петли.",
                    "• Встань на кнопку [A] или [B] и нажми [Space] — время откатится,",
                    "  а призрачный клон точно повторит твой путь и останется стоять на кнопке!",
                    "• Пока клон держит кнопку, соответствующая лазерная дверь открыта.",
                    "• Нажми [E], чтобы переждать 1 такт в укрытии, пока дрон отвернётся.",
                    "• Нажми [X], чтобы бесплатно очистить всех клонов и начать сектор заново.",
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
        self.ever_played
    }
}

pub fn create_chrono_diff(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(ChronoDiffGame::new(w, h))
}
