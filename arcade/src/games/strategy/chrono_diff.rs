//! CHRONO-DIFF — Zoomed-out 32/64-bit HD Sci-Fi Lab Time-Loop Stealth Puzzle!
//! Shaded HD architectural walls & floor panels, glowing sub-floor circuit conduits, anti-aliased
//! laser blast doors (`aa_line_hd`), glowing pressure pads, security drones (`draw_hd_drone`) with
//! wall-occluded sweeping vision cones, HD operative & holographic time-loop ghost clones + live Loop Timeline!

use crate::audio::{Sfx, SfxKind};
use crate::engine::builders::{CardHud, World3D};
use crate::engine::canvas::PixelCanvas;
use crate::engine::hd::{draw_hd_drone, HD_OUTLINE};
use crate::engine::lighting::{MaterialRamp, PointLight, ShadowCaster, Vec3};
use crate::engine::mesh3d::{mesh_box, mesh_drone, mesh_humanoid};
use crate::engine::scene::{AsciiScene, Camera3D, HudAlign, HudBox, HudText, WorldCell};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_here_marker, draw_start_card,
    draw_top_stats, draw_turn_banner, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::strategy::{
    draw_hud_bar, draw_modal_card, emit_3d_glyph, emit_3d_line, emit_3d_ring, handle_zoom_key,
    step_zoom, Stage,
};
use crate::i18n::{tr, Lang};
use crate::input::{HitAction, HitRegion};
use crate::term::Key;

const GRID_W: usize = 18;
const GRID_H: usize = 10;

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
        hint: "Встань на синюю плиту [A], нажми [Space] — голограмма-клон удержит лазер открытым!",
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
        hint: "Запиши клона на плите [A], затем проскочи за спиной охранного дрона!",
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
        hint: "Клон 1 держит синюю плиту [A], клон 2 проходит внутрь на янтарную [B]!",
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
        hint: "Используй укрытия и ожидание [E], чтобы обойти оба луча охранных сканеров.",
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
    lang: Lang,
    zoom: f32,
    target_zoom: f32,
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
            lang: Lang::Ru,
            zoom: 1.0,
            target_zoom: 1.0,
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

    /// Zoomed-out multi-room sci-fi floorplan layout in native `2×2` HD space (reserving bottom strip for Loop Timeline!).
    fn grid_layout_hd(stage: &Stage) -> (i32, i32, i32, i32, usize) {
        let timeline_rows = if stage.cell_h >= 18 { 4usize } else { 2usize };
        let avail_h = (stage.hd_h - (timeline_rows as i32 * 2) - 4).max(20);
        let avail_w = (stage.hd_w - 8).max(36);
        // Visually square tiles in HD space have tw_hd = 2 * th_hd!
        let max_th_from_h = (avail_h / GRID_H as i32).clamp(3, 11);
        let max_th_from_w = (avail_w / (GRID_W as i32 * 2)).clamp(3, 11);
        let th = max_th_from_h.min(max_th_from_w);
        let tw = (th * 2).min(avail_w / GRID_W as i32).max(4);
        let tot_w = tw * GRID_W as i32;
        let tot_h = th * GRID_H as i32;
        let gx0 = stage.hd_x0 + (stage.hd_w - tot_w) / 2;
        let gy0 = stage.hd_y0 + ((avail_h - tot_h) / 2).max(1);
        (gx0, gy0, tw, th, timeline_rows)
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
        if forward == 0 && side == 0 {
            return true;
        }
        if side > (forward + 1) / 2 {
            return false;
        }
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
                self.trigger_caught("Оперативник задел активную лазерную решётку!", sfx);
                return;
            }
        }

        self.px = nx;
        self.py = ny;
        self.step_idx = next_step;
        self.recording.push((nx, ny));
        self.update_plates();
        sfx.play(SfxKind::Select);

        if self.cell(self.px, self.py) == Cell::Exit {
            let loop_bonus = (3i64 - self.clones.len() as i64).max(0) * 120;
            let pts = 350 + (self.level_idx as i64) * 120 + loop_bonus;
            self.score += pts;
            self.best = self.best.max(self.score);
            sfx.play(SfxKind::Win);

            let stage = Stage::compute(self.w, self.h);
            let (gx0, gy0, tw, th, _) = Self::grid_layout_hd(&stage);
            let ex = (gx0 + self.px * tw + tw / 2) / 2;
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
        let (gx0, gy0, tw, th, _) = Self::grid_layout_hd(&stage);
        let sx = (gx0 + self.px * tw + tw / 2) / 2;
        let sy = gy0 + self.py * th + th / 2;
        self.particles.burst(&mut self.rng, sx as f32, sy as f32, 16, 28.0, self.th.bad, self.th.warn, 0.0);

        if self.hp <= 0 {
            self.phase = Phase::GameOver;
            self.cause_ru = reason.into();
            self.tip_ru = "Совет: нажимай [E], чтобы переждать ход в укрытии, и [Space] для создания клона!".into();
        } else {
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
            self.status_ru = "Сначала сделай несколько шагов (например, встань на плиту), потом жми [Space]!".into();
            sfx.play(SfxKind::Hit);
            return;
        }
        let palette = [
            rgb(96, 226, 250),  // Translucent Cyan ghost
            rgb(198, 136, 248), // Violet ghost
            rgb(118, 236, 184), // Mint ghost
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
        let (gx0, gy0, tw, th, _) = Self::grid_layout_hd(&stage);
        let sx = (gx0 + self.start_pos.0 * tw + tw / 2) / 2;
        let sy = gy0 + self.start_pos.1 * th + th / 2;
        self.particles.burst(&mut self.rng, sx as f32, sy as f32, 18, 32.0, col, self.th.text, 0.0);
        self.popups.push(sx as f32, (sy / 2).saturating_sub(1) as f32, "КЛОН СОЗДАН!", self.th.bg, col);
        self.status_ru = format!(
            "Откат времени! Голограмма #{} повторяет твой маршрут — иди к лазерному шлюзу!",
            self.clones.len()
        );
    }

    fn reset_loops(&mut self, sfx: &mut Sfx) {
        self.load_level(self.level_idx);
        sfx.play(SfxKind::Select);
        self.status_ru = "Все временные петли сектора сброшены — чистая запись!".into();
    }

    /// 32-bit HD Stealth Operative & Translucent Holographic Time-Loop Ghost Clone renderer!
    fn draw_hd_operative(
        canvas: &mut PixelCanvas,
        hcx: f32,
        hcy: f32,
        tile_h: f32,
        facing_left: bool,
        ghost_col: Option<Rgb>,
        flash: Option<Rgb>,
        t: f32,
    ) {
        let s = (tile_h * 0.88).clamp(4.2, 10.5);
        let sx = s * 2.0;
        let dir = if facing_left { -1.0 } else { 1.0 };
        let feet_y = hcy + s * 0.44;
        let bob = (t * 5.0).sin() * 0.35;

        if let Some(gc) = ghost_col {
            // Glowing translucent holographic ghost aura & shimmer ring!
            let pulse = 0.65 + 0.35 * (t * 7.0).sin();
            canvas.radial_glow_hd(hcx as i32, hcy as i32, (sx * 0.72) as i32, (s * 0.68) as i32, gc, 0.36 * pulse);
            canvas.stroke_ellipse_hd(hcx as i32, feet_y as i32, (sx * 0.38) as i32, (s * 0.14).max(1.0) as i32, gc);
            let coat = [
                (hcx - sx * 0.22, hcy - s * 0.14 + bob),
                (hcx + sx * 0.22, hcy - s * 0.14 + bob),
                (hcx + sx * 0.28, feet_y - 0.5),
                (hcx - sx * 0.28, feet_y - 0.5),
            ];
            canvas.fill_poly_grad_hd(&coat, lerp_rgb(gc, rgb(245, 252, 255), 0.32), scale_rgb(gc, 0.45), None);
            canvas.fill_sphere_hd(hcx as i32, (hcy - s * 0.26 + bob) as i32, (s * 0.22).max(1.6), lerp_rgb(gc, rgb(252, 255, 255), 0.45), rgb(255, 255, 255), gc, None);
            // Hologram scanline accent
            canvas.fill_rect_alpha_hd((hcx - sx * 0.24) as i32, hcy as i32, (sx * 0.48) as i32, 1, rgb(246, 254, 255), 0.55);
            return;
        }

        // Solid 32-bit HD Player Stealth Operative!
        let suit_hi = flash.unwrap_or(rgb(96, 214, 168));
        let suit_lo = flash.unwrap_or(rgb(36, 74, 88));
        let helm_col = flash.unwrap_or(rgb(242, 206, 112));
        let visor = flash.unwrap_or(rgb(138, 244, 255));

        canvas.fill_ellipse_hd(hcx as i32, feet_y as i32, (sx * 0.36) as i32, (s * 0.12).max(1.0) as i32, rgb(8, 10, 16));
        // Articulated stealth legs
        canvas.fill_capsule_hd(hcx - sx * 0.10, hcy + s * 0.14, hcx - sx * 0.12, feet_y - 0.5, (s * 0.08).max(0.8), suit_lo, rgb(18, 24, 34), Some(HD_OUTLINE));
        canvas.fill_capsule_hd(hcx + sx * 0.10, hcy + s * 0.14, hcx + sx * 0.12, feet_y - 0.5, (s * 0.08).max(0.8), suit_lo, rgb(18, 24, 34), Some(HD_OUTLINE));
        // Armored stealth vest
        let torso = [
            (hcx - sx * 0.22, hcy - s * 0.12 + bob),
            (hcx + sx * 0.22, hcy - s * 0.12 + bob),
            (hcx + sx * 0.18, hcy + s * 0.22),
            (hcx - sx * 0.18, hcy + s * 0.22),
        ];
        canvas.fill_poly_grad_hd(&torso, suit_hi, suit_lo, Some(HD_OUTLINE));
        // Golden stealth helmet + glowing tactical visor
        let hy = hcy - s * 0.28 + bob;
        canvas.fill_sphere_hd(hcx as i32, hy as i32, (s * 0.22).max(1.8), helm_col, rgb(255, 252, 224), visor, Some(HD_OUTLINE));
        canvas.fill_rect_hd((hcx + sx * dir * 0.03 - 1.5) as i32, (hy - 0.5) as i32, (sx * 0.16).max(2.0) as i32, 2, visor);
    }

    fn find_cell(&self, target: Cell) -> Option<(i32, i32)> {
        for y in 0..GRID_H as i32 {
            for x in 0..GRID_W as i32 {
                if self.cell(x, y) == target {
                    return Some((x, y));
                }
            }
        }
        None
    }

    fn level_copy(idx: usize, lang: Lang) -> (&'static str, &'static str) {
        match idx {
            0 => (
                tr(lang, "Сектор 01 · Первый откат", "Sector 01 · First Rewind"),
                tr(
                    lang,
                    "Встань на синюю плиту [A], жми [Space] — клон удержит лазер открытым!",
                    "Step on cyan plate [A], press [Space] — ghost echo holds the laser gate!",
                ),
            ),
            1 => (
                tr(lang, "Сектор 02 · Часовой дрон", "Sector 02 · Patrol Drone"),
                tr(
                    lang,
                    "Запиши клона на плите [A], затем проскочи за спиной дрона!",
                    "Record a ghost on plate [A], then slip behind the sentry drone!",
                ),
            ),
            2 => (
                tr(lang, "Сектор 03 · Двойной замок", "Sector 03 · Dual Seal"),
                tr(
                    lang,
                    "Клон 1 держит плиту [A], клон 2 проходит внутрь на золотую [B]!",
                    "Echo 1 holds plate [A], Echo 2 slips inside onto gold plate [B]!",
                ),
            ),
            3 => (
                tr(lang, "Сектор 04 · Перекрёсток сканеров", "Sector 04 · Scanner Cross"),
                tr(
                    lang,
                    "Используй укрытия и ожидание [E], чтобы обойти оба сканера.",
                    "Use cover and Wait [E] to weave past both sweeping drone beams.",
                ),
            ),
            4 => (
                tr(lang, "Сектор 05 · Зеркальный коридор", "Sector 05 · Mirror Wing"),
                tr(
                    lang,
                    "Запиши двух клонов в нижнем крыле — они откроют верхний коридор!",
                    "Record two ghosts in the lower wing to unlock the upper exit lane!",
                ),
            ),
            _ => (
                tr(lang, "Сектор 06 · Ядро Бюро", "Sector 06 · Vault Core"),
                tr(
                    lang,
                    "Финал! Клон 1 — на [A] наверху, клон 2 — на [B] внутри, затем к выходу!",
                    "Finale! Echo 1 on upper [A], Echo 2 on inner [B], then reach Exit!",
                ),
            ),
        }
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

    fn set_lang(&mut self, lang: Lang) {
        self.lang = lang;
    }

    fn supports_ascii_3d(&self) -> bool {
        true
    }

    fn on_hit(&mut self, action: HitAction, sfx: &mut Sfx) {
        match action {
            HitAction::Key(k) => self.on_key(k, sfx),
            HitAction::Cell(tx, ty) => {
                if self.phase == Phase::Start {
                    self.phase = Phase::Playing;
                    self.ever_played = true;
                    sfx.play(SfxKind::Confirm);
                } else if self.phase == Phase::Playing {
                    if tx == self.px && ty == self.py {
                        self.advance_turn(0, 0, sfx);
                    } else {
                        let dx = (tx - self.px).signum();
                        let dy = (ty - self.py).signum();
                        if dx.abs() >= dy.abs() && dx != 0 {
                            self.advance_turn(dx, 0, sfx);
                        } else if dy != 0 {
                            self.advance_turn(0, dy, sfx);
                        }
                    }
                }
            }
            HitAction::Custom(30) => match self.phase {
                Phase::Start => {
                    self.phase = Phase::Playing;
                    self.ever_played = true;
                    sfx.play(SfxKind::Confirm);
                }
                Phase::Playing => {
                    let next = (self.level_idx + 1) % LEVELS.len();
                    self.load_level(next);
                    sfx.play(SfxKind::Confirm);
                }
                Phase::Victory | Phase::GameOver => {
                    self.restart();
                    sfx.play(SfxKind::Confirm);
                }
            },
            HitAction::Custom(_) => {}
        }
    }

    fn on_key(&mut self, key: Key, sfx: &mut Sfx) {
        if handle_zoom_key(&mut self.target_zoom, key) {
            return;
        }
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
                Key::Action => self.advance_turn(0, 0, sfx),
                Key::Space | Key::Enter => self.trigger_rewind_clone(sfx),
                Key::Alt => self.reset_loops(sfx),
                _ => {}
            },
        }
    }

    fn step(&mut self, dt: f32, _sfx: &mut Sfx) {
        self.t += dt;
        step_zoom(&mut self.zoom, self.target_zoom, dt);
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
        let bg_top = lerp_rgb(self.th.bg, rgb(10, 14, 24), 0.78);
        let bg_bot = lerp_rgb(self.th.bg, rgb(14, 18, 32), 0.78);
        canvas.clear_grad_v(bg_top, bg_bot);

        let stage = Stage::compute(canvas.w, canvas.h);
        let (gx0, gy0, tw, th, timeline_rows) = Self::grid_layout_hd(&stage);

        let tot_w = tw * GRID_W as i32;
        let tot_h = th * GRID_H as i32;
        let frame_col = if self.rewind_flash > 0.05 {
            self.th.accent2
        } else if self.caught_flash > 0.05 {
            self.th.bad
        } else {
            rgb(76, 108, 146)
        };
        canvas.stroke_rect_hd(gx0 - 2, gy0 - 2, tot_w + 4, tot_h + 4, frame_col);
        canvas.stroke_rect_hd(gx0 - 1, gy0 - 1, tot_w + 2, tot_h + 2, HD_OUTLINE);

        // Pass 1: Shaded 32-bit HD Architectural Lab Floor Tiles & Walls!
        let floor_a = rgb(22, 28, 42);
        let floor_b = rgb(26, 33, 48);
        let wall_top = rgb(78, 92, 118);
        let wall_mid = rgb(48, 58, 78);
        let wall_bot = rgb(28, 34, 48);

        for y in 0..GRID_H as i32 {
            for x in 0..GRID_W as i32 {
                let sx = gx0 + x * tw;
                let sy = gy0 + y * th;
                let tile = self.cell(x, y);
                let chk = ((x + y) & 1) == 0;
                match tile {
                    Cell::Wall => {
                        canvas.fill_rect_grad_v_hd(sx, sy, tw, th, wall_mid, wall_bot);
                        canvas.fill_rect_hd(sx, sy, tw, 1, wall_top);
                        canvas.fill_rect_hd(sx, sy, 1, th, lerp_rgb(wall_mid, wall_top, 0.45));
                        canvas.fill_rect_hd(sx, sy + th - 1, tw, 1, HD_OUTLINE);
                        // Subtle architectural lab bulkhead LED panel on interior walls
                        if tw >= 10 && th >= 5 && ((x * 5 + y * 3) % 7 == 0) {
                            canvas.fill_rect_hd(sx + 3, sy + th / 2, (tw - 6).max(2), 1, rgb(92, 134, 174));
                        }
                    }
                    _ => {
                        canvas.fill_rect_hd(sx, sy, tw, th, if chk { floor_a } else { floor_b });
                        // Subtle floor tile grout seam
                        canvas.fill_rect_alpha_hd(sx, sy, tw, 1, rgb(48, 62, 86), 0.25);
                        canvas.fill_rect_alpha_hd(sx, sy, 1, th, rgb(48, 62, 86), 0.25);
                        // Cast architectural drop shadow under north walls
                        if y > 0 && self.cell(x, y - 1) == Cell::Wall {
                            canvas.fill_rect_alpha_hd(sx, sy, tw, (th / 3).max(1), rgb(6, 8, 14), 0.48);
                        }
                    }
                }
            }
        }

        // Pass 1b: Subtle glowing sub-floor circuit conduits connecting Plates [A/B] -> Blast Doors [A/B]!
        for id in 0u8..2 {
            if let (Some((px, py)), Some((dx, dy))) = (self.find_cell(Cell::Plate(id)), self.find_cell(Cell::Gate(id))) {
                let p_col = if id == 0 { rgb(92, 214, 246) } else { rgb(246, 188, 78) };
                let on = self.plate_active[id as usize];
                let x0 = (gx0 + px * tw + tw / 2) as f32;
                let y0 = (gy0 + py * th + th / 2) as f32;
                let x1 = (gx0 + dx * tw + tw / 2) as f32;
                let y1 = (gy0 + dy * th + th / 2) as f32;
                let a = if on { 0.55 } else { 0.16 };
                canvas.aa_line_hd(x0, y0, x1, y0, p_col, a);
                canvas.aa_line_hd(x1, y0, x1, y1, p_col, a);
            }
        }

        // Pass 1c: Interactive HD Lab Props (Start Chrono-Pad, Pressure Pads, Laser Blast Doors, Extraction Vault!)
        for y in 0..GRID_H as i32 {
            for x in 0..GRID_W as i32 {
                let sx = gx0 + x * tw;
                let sy = gy0 + y * th;
                let cx = sx + tw / 2;
                let cy = sy + th / 2;
                match self.cell(x, y) {
                    Cell::Start => {
                        canvas.radial_glow_hd(cx, cy, tw / 2, th / 2, rgb(92, 206, 242), 0.24);
                        canvas.stroke_ellipse_hd(cx, cy, (tw * 38 / 100).max(2), (th * 38 / 100).max(1), rgb(104, 212, 246));
                    }
                    Cell::Exit => {
                        let pulse = 0.72 + 0.28 * (self.t * 4.2).sin();
                        canvas.radial_glow_hd(cx, cy, (tw * 65 / 100).max(4), (th * 65 / 100).max(3), self.th.gold, 0.34 * pulse);
                        canvas.fill_ellipse_hd(cx, cy, (tw * 38 / 100).max(2), (th * 38 / 100).max(1), rgb(38, 66, 54));
                        canvas.stroke_ellipse_hd(cx, cy, (tw * 42 / 100).max(2), (th * 42 / 100).max(1), scale_rgb(self.th.gold, pulse));
                        canvas.fill_sphere_hd(cx, cy, (th as f32 * 0.24).max(1.4), self.th.gold, rgb(255, 254, 224), self.th.good, None);
                    }
                    Cell::Plate(id) => {
                        let base_col = if id == 0 { rgb(92, 214, 246) } else { rgb(246, 188, 78) };
                        let on = self.plate_active[id as usize];
                        if on {
                            canvas.radial_glow_hd(cx, cy, (tw * 60 / 100).max(4), (th * 60 / 100).max(3), base_col, 0.42);
                        }
                        let fill = if on { base_col } else { scale_rgb(base_col, 0.36) };
                        canvas.fill_ellipse_hd(cx, cy, (tw * 38 / 100).max(2), (th * 38 / 100).max(1), fill);
                        canvas.stroke_ellipse_hd(cx, cy, (tw * 42 / 100).max(2), (th * 42 / 100).max(1), base_col);
                    }
                    Cell::Gate(id) => {
                        let base_col = if id == 0 { rgb(92, 214, 246) } else { rgb(246, 188, 78) };
                        let open = self.plate_active[id as usize];
                        let horizontal = self.cell(x - 1, y) == Cell::Wall || self.cell(x + 1, y) == Cell::Wall;
                        // Heavy armored emitter pylons on edges of doorway
                        let py_col = rgb(104, 118, 138);
                        if horizontal {
                            canvas.fill_rect_hd(sx, sy + th / 2 - 2, 3, 4, py_col);
                            canvas.fill_rect_hd(sx + tw - 3, sy + th / 2 - 2, 3, 4, py_col);
                        } else {
                            canvas.fill_rect_hd(sx + tw / 2 - 2, sy, 4, 2, py_col);
                            canvas.fill_rect_hd(sx + tw / 2 - 2, sy + th - 2, 4, 2, py_col);
                        }
                        if open {
                            // Green unlocked status diodes on pylons
                            canvas.set_hd(sx + 1, sy + th / 2, self.th.good);
                            canvas.set_hd(sx + tw - 2, sy + th / 2, self.th.good);
                        } else {
                            // 3 parallel shimmering anti-aliased laser beams (`aa_line_hd`)!
                            let core = lerp_rgb(base_col, rgb(252, 254, 255), 0.40 + 0.20 * (self.t * 9.0).sin());
                            canvas.radial_glow_hd(cx, cy, tw / 2, th / 2, base_col, 0.34);
                            if horizontal {
                                for o in [-1.5f32, 0.0, 1.5] {
                                    canvas.aa_line_hd((sx + 2) as f32, cy as f32 + o, (sx + tw - 2) as f32, cy as f32 + o, if o == 0.0 { core } else { base_col }, 0.92);
                                }
                            } else {
                                for o in [-2.0f32, 0.0, 2.0] {
                                    canvas.aa_line_hd(cx as f32 + o, (sy + 1) as f32, cx as f32 + o, (sy + th - 1) as f32, if o == 0.0 { core } else { base_col }, 0.92);
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        // Pass 2: Volumetric Wall-Occluded Security Vision Cones + Sweeping Laser Scanline!
        let cone_col = rgb(232, 82, 96);
        for d in &self.drones {
            let (dx0, dy0, fx, fy) = d.at_step(self.step_idx);
            let r = d.range;
            for ty in (dy0 - r).max(0)..=(dy0 + r).min(GRID_H as i32 - 1) {
                for tx in (dx0 - r).max(0)..=(dx0 + r).min(GRID_W as i32 - 1) {
                    if self.cell(tx, ty) != Cell::Wall && self.is_tile_seen_by_drone(d, tx, ty) {
                        let sx = gx0 + tx * tw;
                        let sy = gy0 + ty * th;
                        let dist = ((tx - dx0).abs() + (ty - dy0).abs()) as f32;
                        let alpha = (0.34 - dist * 0.04).clamp(0.14, 0.34);
                        canvas.fill_rect_alpha_hd(sx, sy, tw, th, cone_col, alpha);
                        canvas.stroke_rect_hd(sx, sy, tw, th, scale_rgb(cone_col, 0.55));
                    }
                }
            }
            // Sweeping anti-aliased optic laser line radiating from drone
            let dc_x = gx0 as f32 + (d.vis_x + 0.5) * tw as f32;
            let dc_y = gy0 as f32 + (d.vis_y + 0.5) * th as f32;
            let sweep = (self.t * 4.5).sin() * 0.38;
            let end_x = dc_x + (fx as f32 * (d.range as f32 * 0.65) - fy as f32 * sweep * 1.4) * tw as f32;
            let end_y = dc_y + (fy as f32 * (d.range as f32 * 0.65) + fx as f32 * sweep * 1.4) * th as f32;
            canvas.aa_line_hd(dc_x, dc_y, end_x, end_y, rgb(252, 134, 142), 0.72);
        }

        // Crisp Plate & Exit labels
        for y in 0..GRID_H as i32 {
            for x in 0..GRID_W as i32 {
                let cx = ((gx0 + x * tw + tw / 2) / 2).max(0) as usize;
                let cr = ((gy0 + y * th + th / 2) / 2).max(0) as usize;
                match self.cell(x, y) {
                    Cell::Plate(0) => canvas.put_char(cx, cr, 'A', rgb(10, 20, 30), None, true),
                    Cell::Plate(1) => canvas.put_char(cx, cr, 'B', rgb(20, 14, 8), None, true),
                    Cell::Exit => canvas.put_char(cx, cr, '◈', self.th.gold, None, true),
                    _ => {}
                }
            }
        }

        // Pass 3: Glowing Translucent Time-Loop Ghost Clones + Anti-Aliased Path Trails!
        for c in &self.clones {
            let mut prev: Option<(f32, f32)> = None;
            for (i, &(rx, ry)) in c.path.iter().enumerate() {
                let bx = gx0 as f32 + (rx as f32 + 0.5) * tw as f32;
                let by = gy0 as f32 + (ry as f32 + 0.5) * th as f32;
                if let Some((lx, ly)) = prev {
                    let alpha = if i <= self.step_idx { 0.65 } else { 0.22 };
                    canvas.aa_line_hd(lx, ly, bx, by, c.color, alpha);
                }
                if i <= self.step_idx {
                    canvas.set_hd(bx as i32, by as i32, c.color);
                }
                prev = Some((bx, by));
            }
            let cx = gx0 as f32 + (c.vis_x + 0.5) * tw as f32;
            let cy = gy0 as f32 + (c.vis_y + 0.5) * th as f32;
            Self::draw_hd_operative(canvas, cx, cy, th as f32, false, Some(c.color), None, self.t);
        }

        // Pass 4: 32-bit HD Security Drones (`draw_hd_drone`)!
        let drone_size = (th as f32 * 0.85).clamp(6.0, 11.0);
        for d in &self.drones {
            let dx = gx0 as f32 + (d.vis_x + 0.5) * tw as f32;
            let dy = gy0 as f32 + (d.vis_y + 0.5) * th as f32;
            draw_hd_drone(canvas, dx, dy, drone_size, self.t, rgb(248, 86, 102), None);
        }

        // Pass 5: 32-bit HD Player Stealth Operative!
        let px_hd = gx0 as f32 + (self.vis_x + 0.5) * tw as f32;
        let py_hd = gy0 as f32 + (self.vis_y + 0.5) * th as f32;
        Self::draw_hd_operative(
            canvas,
            px_hd,
            py_hd,
            th as f32,
            self.facing_left,
            None,
            if self.caught_flash > 0.15 { Some(self.th.bad) } else { None },
            self.t,
        );

        // Pass 6: CRYSTAL-CLEAR LOOP TIMELINE SCRUBBER BAR beneath the lab floorplan!
        let tl_row0 = stage.bot_row.saturating_sub(timeline_rows);
        let tl_x_cell = (gx0 / 2).max(2) as usize;
        let tl_w_cell = ((tot_w / 2).max(24) as usize).min(canvas.w.saturating_sub(tl_x_cell + 2));
        if timeline_rows >= 3 && tl_w_cell >= 28 {
            let tl_bg = lerp_rgb(self.th.bg2, self.th.panel, 0.72);
            canvas.draw_panel(
                tl_x_cell,
                tl_row0,
                tl_w_cell,
                timeline_rows,
                tl_bg,
                self.th.border,
                Some(("ХРОНОЛОГИЯ ПЕТЛИ", self.th.accent2)),
                false,
            );
            let max_ticks = self
                .clones
                .iter()
                .map(|c| c.path.len())
                .max()
                .unwrap_or(1)
                .max(self.step_idx + 1)
                .max(16);
            let track_x_hd = ((tl_x_cell + 14) * 2) as i32;
            let track_w_hd = ((tl_w_cell.saturating_sub(17)) * 2).max(16) as i32;
            let playhead_x = track_x_hd + ((self.step_idx as f32 / max_ticks as f32).clamp(0.0, 1.0) * (track_w_hd - 1) as f32) as i32;

            // Row 1 inside timeline: Current operative recording track
            let r_you = tl_row0 + 1;
            canvas.put_text(tl_x_cell + 2, r_you, &format!("ВЫ ({:>2}т)", self.step_idx), self.th.gold, Some(tl_bg), true);
            let y_you = (r_you * 2) as i32;
            canvas.fill_rect_hd(track_x_hd, y_you, track_w_hd, 2, rgb(18, 24, 36));
            let rec_w = ((self.recording.len().saturating_sub(1) as f32 / max_ticks as f32).clamp(0.0, 1.0) * track_w_hd as f32) as i32;
            if rec_w > 0 {
                canvas.fill_rect_grad_h_hd(track_x_hd, y_you, rec_w, 2, rgb(96, 214, 168), self.th.gold);
            }

            // Row 2 inside timeline: Ghost clones duration tracks + plate-hold highlights!
            let r_cl = tl_row0 + 2;
            if r_cl < tl_row0 + timeline_rows - 1 {
                let cl_lbl = format!("КЛОНЫ ({}/3)", self.clones.len());
                canvas.put_text(tl_x_cell + 2, r_cl, &cl_lbl, rgb(148, 218, 246), Some(tl_bg), false);
                let y_cl = (r_cl * 2) as i32;
                canvas.fill_rect_hd(track_x_hd, y_cl, track_w_hd, 2, rgb(16, 20, 32));
                for (ci, cl) in self.clones.iter().enumerate() {
                    let cw_hd = ((cl.path.len() as f32 / max_ticks as f32).clamp(0.0, 1.0) * track_w_hd as f32) as i32;
                    let sub_y = y_cl + (ci as i32 % 2);
                    canvas.fill_rect_alpha_hd(track_x_hd, sub_y, cw_hd.max(2), 1, cl.color, 0.78);
                    // Bright highlight ticks whenever this clone stands on Plate A or B!
                    for (ti, &(cx_t, cy_t)) in cl.path.iter().enumerate() {
                        if matches!(self.cell(cx_t, cy_t), Cell::Plate(_)) {
                            let tx_hd = track_x_hd + ((ti as f32 / max_ticks as f32) * (track_w_hd - 1) as f32) as i32;
                            canvas.set_hd(tx_hd, sub_y, rgb(252, 244, 168));
                        }
                    }
                }
            }
            // Bright vertical playhead cursor across timeline tracks
            canvas.fill_rect_hd(playhead_x, (r_you * 2) as i32, 2, ((timeline_rows.saturating_sub(2)) * 2).max(2) as i32, rgb(252, 250, 224));
        }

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
                (px_hd as i32 / 2).clamp(4, (canvas.w as i32 - 4).max(4)) as usize,
                ((py_hd as i32 - th).max(6) / 2) as usize,
                "ОПЕРАТИВНИК",
                pulse,
            );
            draw_start_card(
                canvas,
                &self.th,
                "CHRONO-DIFF",
                "Создавай голограммы-клоны из прошлых шагов и взломай 6 секторов!",
                &[
                    ("A/B", rgb(104, 212, 242), "Плиты и кабели открывают лазерные шлюзы того же цвета"),
                    ("◈", self.th.gold, "Золотой терминал — выход из лаборатории"),
                    ("●", self.th.bad, "Конусы сканеров дронов — обходи или жди такт [E]"),
                ],
                &[
                    ("←→↑↓ / WASD", "Сделать шаг (каждый такт пишется в хронологию)"),
                    ("Space / Enter", "Откат времени + Клон повторяет твой маршрут!"),
                    ("E / Z · X", "[E] Ждать 1 такт · [X] Сброс всех петель"),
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
                Some((px_hd as i32 / 2, py_hd as i32)),
                self.t,
            );
        }

        if self.help_open {
            draw_help_card(
                canvas,
                &self.th,
                "ПРАВИЛА: CHRONO-DIFF",
                &[
                    "• Каждый твой шаг записывается в хронологию текущей временной петли.",
                    "• Встань на плиту [A] или [B] и нажми [Space] — время откатится,",
                    "  а голограмма-клон точно повторит твой маршрут и удержит лазер открытым!",
                    "• На шкале внизу видно длительность каждого клона и моменты нажатия плит.",
                    "• Нажми [E], чтобы переждать 1 такт в укрытии, пока дрон отвернётся.",
                    "• Нажми [X], чтобы бесплатно очистить клонов и начать сектор с чистого листа.",
                ],
            );
        }
    }

    fn render_scene(&self, scene: &mut AsciiScene) {
        scene.bg = if self.rewind_flash > 0.05 {
            rgb(10, 22, 34)
        } else if self.caught_flash > 0.05 {
            rgb(26, 10, 16)
        } else {
            rgb(8, 12, 22)
        };

        let mut cam = Camera3D::isometric();
        cam.yaw = 0.48;
        cam.pitch = 0.68;
        cam.unit_px = 38.0;
        cam.zoom = self.zoom;
        cam.target_zoom = self.target_zoom;
        cam.target = Vec3::new(0.0, 0.35, 0.0);
        scene.camera = cam;

        // Crisp sci-fi time-vault lighting
        scene.light_rig.key_dir = Vec3::new(-0.62, 0.72, 0.34).normalize();
        scene.light_rig.key_color = rgb(212, 228, 248);
        scene.light_rig.key_intensity = 0.86;
        scene.light_rig.ambient_color = rgb(54, 68, 98);
        scene.light_rig.ambient_intensity = 0.30;
        scene.light_rig.shadow_tint = rgb(26, 20, 42);

        let step = 0.68f32;
        let to_world = |gx: f32, gy: f32, y: f32| -> Vec3 {
            Vec3::new((gx - 8.5) * step, y, (gy - 4.5) * step)
        };

        // 1. 3D Isometric Time-Vault Floor (`World3D::floor_grid`) + Drone Vision Cone Tints!
        let floor_start = scene.world_cells.len();
        World3D::floor_grid(scene, 9, 5, step, rgb(56, 70, 98), MaterialRamp::Stone);
        for wc in &mut scene.world_cells[floor_start..] {
            let gx = (wc.pos.x / step + 8.5).round() as i32;
            let gy = (wc.pos.z / step + 4.5).round() as i32;
            if gx >= 0 && gy >= 0 && (gx as usize) < GRID_W && (gy as usize) < GRID_H {
                let tile = self.cell(gx, gy);
                if tile == Cell::Wall {
                    wc.base_color = rgb(36, 44, 66);
                } else if self.drones.iter().any(|d| self.is_tile_seen_by_drone(d, gx, gy)) {
                    wc.base_color = rgb(228, 76, 96);
                    wc.emissive = 0.36;
                }
            } else {
                wc.base_color = rgb(26, 34, 52);
                wc.emissive = 0.02;
            }
        }

        // Cast shadows for player, temporal ghost echoes, and security drones
        let p_world = to_world(self.vis_x, self.vis_y, 0.0);
        scene.add_shadow(ShadowCaster {
            pos: p_world,
            radius: 0.56,
            height: 1.65,
        });
        for c in &self.clones {
            let cw = to_world(c.vis_x, c.vis_y, 0.0);
            scene.add_shadow(ShadowCaster {
                pos: cw,
                radius: 0.52,
                height: 1.55,
            });
        }
        for d in &self.drones {
            let dw = to_world(d.vis_x, d.vis_y, 0.0);
            scene.add_shadow(ShadowCaster {
                pos: dw,
                radius: 0.48,
                height: 1.4,
            });
        }

        // 2. 3D Vault Walls, Glowing Switches (`mesh_box`), Laser Gates & Extraction Vault!
        for y in 0..GRID_H as i32 {
            for x in 0..GRID_W as i32 {
                let tile = self.cell(x, y);
                let wp = to_world(x as f32, y as f32, 0.0);
                match tile {
                    Cell::Wall => {
                        let is_border = x == 0 || y == 0 || x == GRID_W as i32 - 1 || y == GRID_H as i32 - 1;
                        let led = !is_border && (x * 5 + y * 3) % 7 == 0;
                        for (ly, wy) in [(0, 0.34f32), (1, 0.78f32)] {
                            scene.emit_world_cell(WorldCell {
                                pos: wp.add(Vec3::new(0.0, wy, 0.0)),
                                normal: Vec3::new(0.0, if ly == 1 { 0.88 } else { 0.45 }, 0.62).normalize(),
                                base_color: if led && ly == 1 {
                                    rgb(104, 178, 232)
                                } else if ly == 1 {
                                    rgb(112, 128, 162)
                                } else {
                                    rgb(72, 84, 114)
                                },
                                ramp: MaterialRamp::Masonry,
                                emissive: if led && ly == 1 { 0.42 } else { 0.08 },
                                glyph_override: None,
                                scale_mul: if ly == 1 { 1.0 } else { 0.94 },
                            });
                        }
                        if is_border && (x == 0 || x == GRID_W as i32 - 1) && (y == 0 || y == GRID_H as i32 - 1) {
                            let pillar = mesh_box(0.56, 1.35, 0.56, 3, rgb(124, 146, 184), MaterialRamp::Metal, 0.24);
                            scene.emit_mesh(&pillar, wp.add(Vec3::new(0.0, 0.72, 0.0)), 0.0, 1.0, 0.78, None);
                        }
                    }
                    Cell::Start => {
                        emit_3d_ring(scene, wp.add(Vec3::new(0.0, 0.08, 0.0)), 0.30, 0.30, 10, b':', rgb(96, 214, 248), 0.75, 200);
                    }
                    Cell::Plate(id) => {
                        let pcol = if id == 0 { rgb(92, 218, 250) } else { rgb(248, 192, 78) };
                        let on = self.plate_active[id as usize];
                        let pad = mesh_box(0.54, 0.16, 0.54, 2, pcol, MaterialRamp::Emissive, if on { 0.92 } else { 0.38 });
                        scene.emit_mesh(&pad, wp.add(Vec3::new(0.0, 0.08, 0.0)), 0.0, 1.0, 0.78, None);
                        scene.add_light(PointLight {
                            pos: wp.add(Vec3::new(0.0, 0.65, 0.0)),
                            color: pcol,
                            radius: if on { 3.6 } else { 2.2 },
                            intensity: if on { 1.45 } else { 0.65 },
                        });
                        scene.emit_world_glow(wp.add(Vec3::new(0.0, 0.25, 0.0)), if on { 1.6 } else { 1.0 }, pcol, if on { 0.34 } else { 0.16 });
                        emit_3d_glyph(scene, wp.add(Vec3::new(0.0, 0.36, 0.0)), if id == 0 { b'A' } else { b'B' }, rgb(252, 252, 244), 1.05, 255, 0.14);
                    }
                    Cell::Gate(id) => {
                        let gcol = if id == 0 { rgb(92, 218, 250) } else { rgb(248, 192, 78) };
                        let open = self.plate_active[id as usize];
                        let horiz = self.cell(x - 1, y) == Cell::Wall || self.cell(x + 1, y) == Cell::Wall;
                        let (pa, pb) = if horiz {
                            (wp.add(Vec3::new(-0.32, 0.45, 0.0)), wp.add(Vec3::new(0.32, 0.45, 0.0)))
                        } else {
                            (wp.add(Vec3::new(0.0, 0.45, -0.32)), wp.add(Vec3::new(0.0, 0.45, 0.32)))
                        };
                        // Gate emitter pylons
                        let pylon = mesh_box(0.18, 0.92, 0.18, 2, rgb(124, 138, 162), MaterialRamp::Metal, 0.14);
                        scene.emit_mesh(&pylon, pa, 0.0, 1.0, 0.72, None);
                        scene.emit_mesh(&pylon, pb, 0.0, 1.0, 0.72, None);
                        if open {
                            emit_3d_glyph(scene, pa.add(Vec3::new(0.0, 0.52, 0.0)), b'*', self.th.good, 0.9, 240, 0.12);
                            emit_3d_glyph(scene, pb.add(Vec3::new(0.0, 0.52, 0.0)), b'*', self.th.good, 0.9, 240, 0.12);
                        } else {
                            scene.add_light(PointLight {
                                pos: wp.add(Vec3::new(0.0, 0.65, 0.0)),
                                color: gcol,
                                radius: 2.8,
                                intensity: 1.25,
                            });
                            scene.emit_world_glow(wp.add(Vec3::new(0.0, 0.55, 0.0)), 1.4, gcol, 0.34);
                            for bh in [0.25f32, 0.55, 0.85] {
                                emit_3d_line(
                                    scene,
                                    Vec3::new(pa.x, bh, pa.z),
                                    Vec3::new(pb.x, bh, pb.z),
                                    5,
                                    b'=',
                                    lerp_rgb(gcol, rgb(252, 254, 255), 0.35 + 0.25 * (self.t * 9.0).sin()),
                                    0.92,
                                    250,
                                );
                            }
                        }
                    }
                    Cell::Exit => {
                        let pulse = 0.78 + 0.22 * (self.t * 4.2).sin();
                        let ex_col = self.th.gold;
                        let ped = mesh_box(0.56, 0.36, 0.56, 2, ex_col, MaterialRamp::Emissive, 0.72 * pulse);
                        scene.emit_mesh(&ped, wp.add(Vec3::new(0.0, 0.20, 0.0)), self.t * 0.8, 1.0, 0.82, None);
                        scene.add_light(PointLight {
                            pos: wp.add(Vec3::new(0.0, 1.0, 0.0)),
                            color: ex_col,
                            radius: 4.2,
                            intensity: 1.65 * pulse,
                        });
                        scene.emit_world_glow(wp.add(Vec3::new(0.0, 0.75, 0.0)), 1.9, ex_col, 0.36 * pulse);
                        emit_3d_ring(scene, wp.add(Vec3::new(0.0, 0.65, 0.0)), 0.44, 0.44, 12, b'*', rgb(255, 248, 206), 0.85, 245);
                    }
                    Cell::Floor => {}
                }
            }
        }

        // Sub-floor glowing circuit conduits connecting Plates [A/B] -> Gates [A/B]
        for id in 0u8..2 {
            if let (Some((px, py)), Some((gx, gy))) = (self.find_cell(Cell::Plate(id)), self.find_cell(Cell::Gate(id))) {
                let pcol = if id == 0 { rgb(92, 218, 250) } else { rgb(248, 192, 78) };
                let on = self.plate_active[id as usize];
                let a = to_world(px as f32, py as f32, 0.06);
                let mid = to_world(gx as f32, py as f32, 0.06);
                let b = to_world(gx as f32, gy as f32, 0.06);
                let al = if on { 220 } else { 95 };
                emit_3d_line(scene, a, mid, 8, b'.', pcol, 0.72, al);
                emit_3d_line(scene, mid, b, 6, b'.', pcol, 0.72, al);
            }
        }

        // 3. Translucent Glowing Cyan/Gold Temporal Ghost Echoes (`mesh_humanoid`) + Path Trails!
        for (ci, c) in self.clones.iter().enumerate() {
            let ghost_col = match ci % 3 {
                0 => rgb(96, 228, 255),  // Cyan temporal echo
                1 => rgb(252, 212, 108), // Gold temporal echo
                _ => rgb(198, 146, 252), // Violet temporal echo
            };
            // Timeline echo path markers
            for (pi, &(rx, ry)) in c.path.iter().enumerate().step_by(2) {
                let alpha = if pi <= self.step_idx { 200 } else { 85 };
                emit_3d_glyph(scene, to_world(rx as f32, ry as f32, 0.14), b':', ghost_col, 0.75, alpha, 0.04);
            }
            let cpos = to_world(c.vis_x, c.vis_y, 0.04 + (self.t * 3.2 + ci as f32).sin() * 0.06);
            scene.add_light(PointLight {
                pos: cpos.add(Vec3::new(0.0, 1.0, 0.0)),
                color: ghost_col,
                radius: 2.8,
                intensity: 0.95,
            });
            scene.emit_world_glow(cpos.add(Vec3::new(0.0, 0.85, 0.0)), 1.4, ghost_col, 0.30);
            let gm = mesh_humanoid(self.t * 0.8 + ci as f32, ghost_col, rgb(246, 254, 255));
            scene.emit_mesh(&gm, cpos, 0.25, 0.76, 0.74, Some(ghost_col));
            emit_3d_ring(scene, to_world(c.vis_x, c.vis_y, 0.06), 0.36, 0.36, 10, b'~', ghost_col, 0.72, 220);
        }

        // 4. 3D Security Drones (`mesh_drone`) + Sweeping Crimson Scanner Beams
        for d in &self.drones {
            let (_, _, fx, fy) = d.at_step(self.step_idx);
            let dpos = to_world(d.vis_x, d.vis_y, 0.92);
            scene.add_light(PointLight {
                pos: dpos,
                color: rgb(252, 82, 98),
                radius: 3.4,
                intensity: 1.35,
            });
            scene.emit_world_glow(dpos, 1.4, rgb(248, 82, 98), 0.30);
            let dm = mesh_drone(self.t, rgb(126, 140, 168), rgb(252, 86, 102));
            let dyaw = (-(fy as f32)).atan2(fx as f32);
            scene.emit_mesh(&dm, dpos, dyaw, 0.92, 0.82, None);
            // Sweeping optic beam
            let sweep = (self.t * 4.5).sin() * 0.45;
            let end = to_world(
                d.vis_x + fx as f32 * (d.range as f32 * 0.65) - fy as f32 * sweep,
                d.vis_y + fy as f32 * (d.range as f32 * 0.65) + fx as f32 * sweep,
                0.28,
            );
            emit_3d_line(scene, dpos, end, 7, b'-', rgb(252, 118, 128), 0.82, 215);
        }

        // 5. Live Player Operative (`mesh_humanoid`)
        let suit_col = if self.caught_flash > 0.15 {
            self.th.bad
        } else {
            rgb(96, 218, 174)
        };
        let player_mesh = mesh_humanoid(self.t * 0.65, suit_col, rgb(248, 214, 112));
        scene.emit_mesh(
            &player_mesh,
            p_world,
            if self.facing_left { 2.85 } else { -0.25 },
            0.84,
            0.80,
            None,
        );
        scene.emit_world_glow(p_world.add(Vec3::new(0.0, 0.95, 0.0)), 1.25, rgb(118, 232, 198), 0.22);

        // Register clickable adjacent floor tiles + player tile (Wait)
        if self.phase == Phase::Playing && !self.help_open {
            for (dx, dy) in [(0i32, 0i32), (-1, 0), (1, 0), (0, -1), (0, 1)] {
                let tx = self.px + dx;
                let ty = self.py + dy;
                if self.cell(tx, ty) != Cell::Wall {
                    let wp = to_world(tx as f32, ty as f32, 0.15);
                    let (sx, sy, _) = scene.camera.project(wp, scene.view_w, scene.view_h);
                    let nx = sx / scene.view_w.max(1.0);
                    let ny = sy / scene.view_h.max(1.0);
                    if (0.04..=0.96).contains(&nx) && (0.14..=0.82).contains(&ny) {
                        scene.push_hit(HitRegion {
                            x: (nx - 0.028).clamp(0.0, 0.94),
                            y: (ny - 0.036).clamp(0.0, 0.92),
                            w: 0.056,
                            h: 0.072,
                            action: HitAction::Cell(tx, ty),
                            hover_label: None,
                        });
                    }
                }
            }
        }

        // 6. Bilingual Loop / Turn / Objective HUD
        let (sec_name, sec_hint) = Self::level_copy(self.level_idx, self.lang);
        let top_center = format!(
            "{} {}/{} · {} {}/3 · {} {} · {}",
            tr(self.lang, "СЕКТОР", "SECTOR"),
            self.level_idx + 1,
            LEVELS.len(),
            tr(self.lang, "КЛОНЫ", "ECHOES"),
            self.clones.len(),
            tr(self.lang, "ТАКТ", "TURN"),
            self.step_idx,
            tr(self.lang, "Цель: Выход ◈", "Goal: Exit ◈")
        );
        let top_right = format!(
            "HP {}/3 · {} {}",
            self.hp,
            tr(self.lang, "СЧЁТ", "SCORE"),
            fmt_num(self.score)
        );
        CardHud::top_bar(scene, self.th, "CHRONO-DIFF", top_center, top_right);

        // Sector objective banner
        scene.hud_box(HudBox {
            x: 0.015,
            y: 0.092,
            w: 0.97,
            h: 0.046,
            bg: self.th.bg2,
            border: Some(if self.caught_flash > 0.05 { self.th.bad } else { self.th.border }),
            alpha: 0.82,
            radius: 5.0,
        });
        scene.hud_text(HudText {
            x: 0.50,
            y: 0.115,
            text: format!("{} — {}", sec_name, sec_hint),
            color: if self.caught_flash > 0.05 { self.th.bad } else { self.th.text },
            size: 12.0,
            bold: false,
            align: HudAlign::Center,
        });

        // Compact Loop Timeline Scrubber bar above bottom buttons
        let max_ticks = self
            .clones
            .iter()
            .map(|c| c.path.len())
            .max()
            .unwrap_or(1)
            .max(self.step_idx + 1)
            .max(16);
        scene.hud_box(HudBox {
            x: 0.018,
            y: 0.848,
            w: 0.964,
            h: 0.054,
            bg: self.th.panel,
            border: Some(self.th.border),
            alpha: 0.86,
            radius: 5.0,
        });
        scene.hud_text(HudText {
            x: 0.030,
            y: 0.875,
            text: format!(
                "{} {:>2}t · {} {}/3",
                tr(self.lang, "ПЕТЛЯ", "LOOP"),
                self.step_idx,
                tr(self.lang, "ЭХО", "ECHO"),
                self.clones.len()
            ),
            color: self.th.gold,
            size: 11.5,
            bold: true,
            align: HudAlign::Left,
        });
        draw_hud_bar(
            scene,
            0.22,
            0.868,
            0.74,
            0.016,
            self.step_idx as f32 / max_ticks as f32,
            rgb(96, 224, 248),
            rgb(16, 22, 34),
        );

        // 7. Bottom Clickable Controls: Move (◀▲▼▶) / Wait / Rewind / Clear / Next-Level + Zoom!
        let by = 0.915;
        let bh = 0.062;
        scene.hud_button(0.018, by, 0.050, bh, "◀", HitAction::Key(Key::Left), self.th.good, false);
        scene.hud_button(0.072, by, 0.050, bh, "▲", HitAction::Key(Key::Up), self.th.good, false);
        scene.hud_button(0.126, by, 0.050, bh, "▼", HitAction::Key(Key::Down), self.th.good, false);
        scene.hud_button(0.180, by, 0.050, bh, "▶", HitAction::Key(Key::Right), self.th.good, false);
        scene.hud_button(
            0.240,
            by,
            0.140,
            bh,
            tr(self.lang, "◎ Ждать [E]", "◎ Wait [E]"),
            HitAction::Key(Key::Action),
            self.th.warn,
            false,
        );
        scene.hud_button(
            0.390,
            by,
            0.185,
            bh,
            tr(self.lang, "↺ Откат+Эхо [Space]", "↺ Rewind [Space]"),
            HitAction::Key(Key::Space),
            rgb(96, 224, 250),
            self.recording.len() > 1,
        );
        scene.hud_button(
            0.585,
            by,
            0.130,
            bh,
            tr(self.lang, "✕ Сброс [X]", "✕ Clear [X]"),
            HitAction::Key(Key::Alt),
            self.th.muted,
            false,
        );
        scene.hud_button(
            0.725,
            by,
            0.160,
            bh,
            tr(self.lang, "⏭ След. сектор", "⏭ Next Level"),
            HitAction::Custom(30),
            self.th.gold,
            false,
        );
        scene.hud_button(0.896, by, 0.042, bh, "-", HitAction::Key(Key::ZoomOut), self.th.muted, false);
        scene.hud_button(0.942, by, 0.042, bh, "+", HitAction::Key(Key::ZoomIn), self.th.muted, false);

        // 8. Modals (Start / Victory / GameOver / Help)
        if self.phase == Phase::Start {
            let lines = vec![
                tr(self.lang, "• WASD / Стрелки / Клик — шаг (пишется в хронологию петли)", "• WASD / Arrows / Click — move (every turn records to timeline)").into(),
                tr(self.lang, "• [Space] Откат времени — создаёт голограмму-эхо прошлых шагов!", "• [Space] Rewind — spawns a glowing temporal ghost replaying your run!").into(),
                tr(self.lang, "• Удерживай плиты [A/B] клонами, обходи дронов [E] и открой выход ◈!", "• Hold switches [A/B] with echoes, dodge drones [E] & reach Exit ◈!").into(),
            ];
            draw_modal_card(
                scene,
                self.th,
                "CHRONO-DIFF",
                tr(self.lang, "3D изометрическая головоломка временных петель", "3D isometric time-loop stealth vault puzzle"),
                &lines,
                rgb(96, 224, 250),
                tr(self.lang, "Войти в сектор [Space]", "Enter Vault [Space]"),
                HitAction::Key(Key::Space),
            );
        } else if self.phase == Phase::Victory || self.phase == Phase::GameOver {
            let won = self.phase == Phase::Victory;
            let subtitle = if self.lang == Lang::Ru {
                self.cause_ru.clone()
            } else if won {
                "All 6 time-vault sectors breached cleanly!".into()
            } else {
                "Timeline integrity shattered by vault security!".into()
            };
            let lines = vec![format!(
                "{}: {}/{} · {}: {} · {}: {}",
                tr(self.lang, "Сектор", "Sector"),
                self.level_idx + 1,
                LEVELS.len(),
                tr(self.lang, "Счёт", "Score"),
                fmt_num(self.score),
                tr(self.lang, "Рекорд", "Best"),
                fmt_num(self.best)
            )];
            draw_modal_card(
                scene,
                self.th,
                if won {
                    tr(self.lang, "ХРАНИЛИЩЕ ВЗЛОМАНО!", "VAULT BREACHED!")
                } else {
                    tr(self.lang, "ПЕТЛЯ РАЗРУШЕНА", "TIMELINE COLLAPSED")
                },
                &subtitle,
                &lines,
                if won { self.th.gold } else { self.th.bad },
                tr(self.lang, "Заново [Space]", "Restart [Space]"),
                HitAction::Key(Key::Space),
            );
        } else if self.help_open {
            let lines = vec![
                tr(self.lang, "• Встань на плиту [A] или [B], жми [Space] — эхо удержит лазерный шлюз.", "• Stand on plate [A] or [B], press [Space] — echo holds the laser gate open.").into(),
                tr(self.lang, "• [E] Ждать такт в укрытии · [X] Очистить всех клонов бесплатно.", "• [E] Wait one turn in cover · [X] Clear all echoes cleanly.").into(),
                tr(self.lang, "• [+/-] Зум камеры · Кликай соседние клетки или кнопки управления.", "• [+/-] Camera zoom · Click adjacent cells or HUD controls directly.").into(),
            ];
            draw_modal_card(
                scene,
                self.th,
                tr(self.lang, "ПРАВИЛА: CHRONO-DIFF", "RULES: CHRONO-DIFF"),
                tr(self.lang, "Кооперация с прошлыми копиями", "Cooperate with past temporal echoes"),
                &lines,
                self.th.accent2,
                tr(self.lang, "Закрыть [Esc]", "Close [Esc]"),
                HitAction::Key(Key::Esc),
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
