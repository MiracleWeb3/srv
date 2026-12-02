//! DEPTH://000 — Deep-sea bathysphere roguelike with zoomed pixel tile camera (up to 12x12px),
//! directional headlamp cone, drillable rock, emerald crystal veins, swirling methane pockets,
//! underwater horrors, expanding pixel sonar sweep ring [X], flares [Space], O2 & 3 HP.

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::sprite::{blit_sprite_centered, ParticlePool, PopupManager, OUTLINE_DARK};
use crate::engine::ui::{
    draw_action_buttons, draw_bar_px, draw_gameover_card, draw_help_card, draw_here_marker,
    draw_start_card, draw_telegraph, draw_top_stats, draw_turn_banner, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Game, Rgb, Theme, THEMES};
use crate::games::strategy::Stage;
use crate::term::Key;

const MAP_W: usize = 30;
const MAP_H: usize = 20;

const SUB_SPRITE: &[&str] = &[
    "..YYYY..",
    ".YBBBBY.",
    "YYBCCBYY",
    "YBBWWBBY",
    "YYBBBBYY",
    ".YYYYYY.",
    "..G..G..",
];

const HORROR_SPRITE_A: &[&str] = &[
    "..RRRR..",
    ".RRRRRR.",
    "RRWRRWRR",
    "RRRRRRRR",
    ".R.RR.R.",
    "R..RR..R",
];

const HORROR_SPRITE_B: &[&str] = &[
    "..RRRR..",
    ".RRRRRR.",
    "RRWRRWRR",
    "RRRRRRRR",
    ".RR..RR.",
    "..R..R..",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tile {
    Water,
    Rock,
    Bedrock,
    Crystal,
    Methane,
    O2Vent,
    Hatch,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Start,
    Playing,
    GameOver,
}

struct Horror {
    gx: i32,
    gy: i32,
    vis_x: f32,
    vis_y: f32,
    facing_left: bool,
    stun_t: f32,
    telegraph: f32,
}

struct Flare {
    gx: f32,
    gy: f32,
    ttl: f32,
}

struct DepthGame {
    w: usize,
    h: usize,
    th: Theme,
    rng: RngProxy,
    phase: Phase,
    help_open: bool,
    ever_played: bool,
    score: i64,
    best: i64,
    t: f32,

    depth: i32,
    map: Vec<Tile>,
    explored: Vec<bool>,
    sonar_ping: Vec<f32>,

    px: i32,
    py: i32,
    vis_x: f32,
    vis_y: f32,
    cam_x: f32,
    cam_y: f32,
    dir_x: f32,
    dir_y: f32,
    facing_left: bool,

    hp: i32,
    o2: f32,
    flares_left: i32,
    crystals_got: i32,
    crystals_total: i32,

    invuln_t: f32,
    drill_flash: f32,
    sonar_active: bool,
    sonar_r: f32,
    sonar_cd: f32,
    sonar_origin: (f32, f32),
    horror_tick: f32,

    horrors: Vec<Horror>,
    flares: Vec<Flare>,
    particles: ParticlePool,
    popups: PopupManager,

    status_ru: String,
    cause_ru: String,
    tip_ru: String,
}

// Thin alias so we don't collide with anything
struct RngProxy(crate::engine::Rng);

impl DepthGame {
    fn new(w: usize, h: usize) -> Self {
        let mut g = Self {
            w,
            h,
            th: THEMES[4], // Arctic Mist default
            rng: RngProxy(crate::engine::Rng::from_time()),
            phase: Phase::Start,
            help_open: false,
            ever_played: false,
            score: 0,
            best: 0,
            t: 0.0,
            depth: 1,
            map: vec![Tile::Water; MAP_W * MAP_H],
            explored: vec![false; MAP_W * MAP_H],
            sonar_ping: vec![0.0; MAP_W * MAP_H],
            px: 3,
            py: 3,
            vis_x: 3.0,
            vis_y: 3.0,
            cam_x: 3.0,
            cam_y: 3.0,
            dir_x: 1.0,
            dir_y: 0.0,
            facing_left: false,
            hp: 3,
            o2: 100.0,
            flares_left: 3,
            crystals_got: 0,
            crystals_total: 6,
            invuln_t: 0.0,
            drill_flash: 0.0,
            sonar_active: false,
            sonar_r: 0.0,
            sonar_cd: 0.0,
            sonar_origin: (3.0, 3.0),
            horror_tick: 0.0,
            horrors: Vec::new(),
            flares: Vec::new(),
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
            status_ru: "Бури породу, собирай кристаллы и найди шлюз спуска! [X] — сонар".into(),
            cause_ru: String::new(),
            tip_ru: String::new(),
        };
        g.generate_level(1);
        g
    }

    fn idx(x: i32, y: i32) -> usize {
        (y as usize) * MAP_W + (x as usize)
    }

    fn in_bounds(x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && (x as usize) < MAP_W && (y as usize) < MAP_H
    }

    fn restart(&mut self) {
        self.score = 0;
        self.hp = 3;
        self.o2 = 100.0;
        self.flares_left = 3;
        self.invuln_t = 0.0;
        self.sonar_cd = 0.0;
        self.sonar_active = false;
        self.particles.clear();
        self.popups.clear();
        self.phase = Phase::Playing;
        self.ever_played = true;
        self.generate_level(1);
    }

    fn generate_level(&mut self, depth: i32) {
        self.depth = depth;
        self.map.fill(Tile::Rock);
        self.explored.fill(false);
        self.sonar_ping.fill(0.0);
        self.flares.clear();
        self.horrors.clear();

        // Outer indestructible basalt perimeter
        for x in 0..MAP_W {
            self.map[x] = Tile::Bedrock;
            self.map[(MAP_H - 1) * MAP_W + x] = Tile::Bedrock;
        }
        for y in 0..MAP_H {
            self.map[y * MAP_W] = Tile::Bedrock;
            self.map[y * MAP_W + MAP_W - 1] = Tile::Bedrock;
        }

        // Carve natural underwater cavern tunnels using drunken walkers
        let start_x = 3i32;
        let start_y = (MAP_H / 2) as i32;
        self.px = start_x;
        self.py = start_y;
        self.vis_x = start_x as f32;
        self.vis_y = start_y as f32;
        self.cam_x = start_x as f32;
        self.cam_y = start_y as f32;
        self.dir_x = 1.0;
        self.dir_y = 0.0;
        self.facing_left = false;

        // Open starting bay
        for dy in -1..=1 {
            for dx in -1..=2 {
                let nx = start_x + dx;
                let ny = start_y + dy;
                if nx > 0 && ny > 0 && (nx as usize) < MAP_W - 1 && (ny as usize) < MAP_H - 1 {
                    self.map[Self::idx(nx, ny)] = Tile::Water;
                }
            }
        }

        // 5 branching cave walkers
        for _ in 0..5 {
            let mut wx = start_x + 1;
            let mut wy = start_y;
            for _ in 0..65 {
                let d = self.rng.0.range_usize(0, 4);
                let (dx, dy) = match d {
                    0 => (1, 0),
                    1 => (-1, 0),
                    2 => (0, 1),
                    _ => (0, -1),
                };
                // Slight bias toward east to span full cave
                let bx = if self.rng.0.f32() < 0.25 { 1 } else { dx };
                wx = (wx + bx).clamp(2, MAP_W as i32 - 3);
                wy = (wy + dy).clamp(2, MAP_H as i32 - 3);
                self.map[Self::idx(wx, wy)] = Tile::Water;
                if self.rng.0.f32() < 0.35 && wx + 1 < MAP_W as i32 - 1 {
                    self.map[Self::idx(wx + 1, wy)] = Tile::Water;
                }
            }
        }

        // Place Hatch in far right third
        let hatch_x = self.rng.0.range_i32((MAP_W as i32) - 7, (MAP_W as i32) - 3);
        let hatch_y = self.rng.0.range_i32(3, (MAP_H as i32) - 4);
        for dy in -1..=1 {
            for dx in -1..=1 {
                let nx = (hatch_x + dx).clamp(1, MAP_W as i32 - 2);
                let ny = (hatch_y + dy).clamp(1, MAP_H as i32 - 2);
                self.map[Self::idx(nx, ny)] = Tile::Water;
            }
        }
        self.map[Self::idx(hatch_x, hatch_y)] = Tile::Hatch;

        // Place indestructible basalt pillars inside rock clusters
        for _ in 0..10 {
            let rx = self.rng.0.range_i32(5, MAP_W as i32 - 5);
            let ry = self.rng.0.range_i32(2, MAP_H as i32 - 3);
            if self.map[Self::idx(rx, ry)] == Tile::Rock {
                self.map[Self::idx(rx, ry)] = Tile::Bedrock;
            }
        }

        // Place glowing Emerald Crystal veins (some embedded in rock edges, some in water)
        self.crystals_got = 0;
        self.crystals_total = 6 + (depth - 1).min(4);
        let mut placed_c = 0;
        for _ in 0..200 {
            if placed_c >= self.crystals_total {
                break;
            }
            let cx = self.rng.0.range_i32(4, MAP_W as i32 - 2);
            let cy = self.rng.0.range_i32(2, MAP_H as i32 - 2);
            let dist = (cx - start_x).abs() + (cy - start_y).abs();
            if dist >= 3 && matches!(self.map[Self::idx(cx, cy)], Tile::Rock | Tile::Water) {
                self.map[Self::idx(cx, cy)] = Tile::Crystal;
                placed_c += 1;
            }
        }
        // Guarantee at least one visible crystal near start for immediate visual reward!
        if self.map[Self::idx(start_x + 3, start_y)] != Tile::Hatch {
            self.map[Self::idx(start_x + 3, start_y)] = Tile::Crystal;
        }

        // Place O2 hydrothermal vents (3 per floor)
        let mut placed_o2 = 0;
        for _ in 0..120 {
            if placed_o2 >= 3 {
                break;
            }
            let ox = self.rng.0.range_i32(7, MAP_W as i32 - 4);
            let oy = self.rng.0.range_i32(2, MAP_H as i32 - 3);
            if self.map[Self::idx(ox, oy)] == Tile::Water {
                self.map[Self::idx(ox, oy)] = Tile::O2Vent;
                placed_o2 += 1;
            }
        }

        // Place swirling Methane pockets
        let methane_cnt = 5 + depth.min(6);
        let mut placed_m = 0;
        for _ in 0..160 {
            if placed_m >= methane_cnt {
                break;
            }
            let mx = self.rng.0.range_i32(6, MAP_W as i32 - 3);
            let my = self.rng.0.range_i32(2, MAP_H as i32 - 3);
            if self.map[Self::idx(mx, my)] == Tile::Water
                && ((mx - start_x).abs() + (my - start_y).abs() > 4)
            {
                self.map[Self::idx(mx, my)] = Tile::Methane;
                placed_m += 1;
            }
        }

        // Spawn underwater horrors
        let horror_cnt = (2 + depth).min(7) as usize;
        for _ in 0..180 {
            if self.horrors.len() >= horror_cnt {
                break;
            }
            let hx = self.rng.0.range_i32(8, MAP_W as i32 - 3);
            let hy = self.rng.0.range_i32(2, MAP_H as i32 - 3);
            if self.map[Self::idx(hx, hy)] == Tile::Water
                && ((hx - start_x).abs() + (hy - start_y).abs() >= 6)
                && !self.horrors.iter().any(|h| h.gx == hx && h.gy == hy)
            {
                self.horrors.push(Horror {
                    gx: hx,
                    gy: hy,
                    vis_x: hx as f32,
                    vis_y: hy as f32,
                    facing_left: true,
                    stun_t: 0.0,
                    telegraph: 0.0,
                });
            }
        }

        self.reveal_around_player();
        self.status_ru = format!(
            "Глубина {}м: бури породу, собирай кристаллы и ищи шлюз спуска! [X] — сонар",
            depth * 100
        );
    }

    fn reveal_around_player(&mut self) {
        let px = self.px;
        let py = self.py;
        for y in (py - 6).max(0)..=(py + 6).min(MAP_H as i32 - 1) {
            for x in (px - 7).max(0)..=(px + 7).min(MAP_W as i32 - 1) {
                let dx = (x - px) as f32;
                let dy = (y - py) as f32;
                let d2 = dx * dx + dy * dy;
                if d2 <= 5.5 {
                    self.explored[Self::idx(x, y)] = true;
                } else if d2 <= 44.0 {
                    let len = d2.sqrt().max(0.001);
                    let dot = (dx / len) * self.dir_x + (dy / len) * self.dir_y;
                    if dot > 0.52 {
                        self.explored[Self::idx(x, y)] = true;
                    }
                }
            }
        }
    }

    fn try_move(&mut self, dx: i32, dy: i32, sfx: &mut Sfx) {
        self.dir_x = dx as f32;
        self.dir_y = dy as f32;
        if dx < 0 {
            self.facing_left = true;
        } else if dx > 0 {
            self.facing_left = false;
        }

        let nx = self.px + dx;
        let ny = self.py + dy;
        if !Self::in_bounds(nx, ny) {
            return;
        }

        // Check horror collision on target tile
        if let Some(hi) = self.horrors.iter().position(|h| h.gx == nx && h.gy == ny) {
            if self.horrors[hi].stun_t > 0.0 {
                // Ram stunned horror to destroy it!
                self.horrors.remove(hi);
                self.score += 180;
                self.best = self.best.max(self.score);
                sfx.play(SfxKind::Slash);
                self.status_ru = "Оглушённый хищник разбит тараном! +180 очков".into();
                self.push_tile_popup(nx, ny, "+180 ТАРАН!", self.th.gold, self.th.panel);
            } else {
                self.damage_player("Столкновение с глубинным хищником!", sfx);
            }
            return;
        }

        let tile = self.map[Self::idx(nx, ny)];
        match tile {
            Tile::Bedrock => {
                sfx.play(SfxKind::Hit);
                self.status_ru = "Сверхпрочный базальт — бур не берёт, ищи обход!".into();
            }
            Tile::Rock => {
                self.map[Self::idx(nx, ny)] = Tile::Water;
                self.px = nx;
                self.py = ny;
                self.o2 = (self.o2 - 1.4).max(0.0);
                self.drill_flash = 0.18;
                self.score += 10;
                self.best = self.best.max(self.score);
                sfx.play(SfxKind::Chip);
                self.burst_tile(nx, ny, 8, rgb(128, 152, 168), rgb(52, 70, 88));
            }
            Tile::Crystal => {
                self.map[Self::idx(nx, ny)] = Tile::Water;
                self.px = nx;
                self.py = ny;
                self.crystals_got += 1;
                let pts = 150 + (self.depth - 1) * 40;
                self.score += pts as i64;
                self.best = self.best.max(self.score);
                self.o2 = (self.o2 + 9.0).min(100.0);
                sfx.play(SfxKind::Coin);
                self.burst_tile(nx, ny, 14, rgb(120, 238, 178), rgb(44, 154, 108));
                self.push_tile_popup(nx, ny, format!("+{} КРИСТАЛЛ", pts), self.th.bg, self.th.good);
                self.status_ru = format!(
                    "Изумрудная жила добыта! +{} очков, +9% O2 ({}/{})",
                    pts, self.crystals_got, self.crystals_total
                );
            }
            Tile::O2Vent => {
                self.map[Self::idx(nx, ny)] = Tile::Water;
                self.px = nx;
                self.py = ny;
                self.o2 = (self.o2 + 38.0).min(100.0);
                self.score += 60;
                self.best = self.best.max(self.score);
                sfx.play(SfxKind::Boost);
                self.burst_tile(nx, ny, 12, rgb(132, 224, 248), rgb(48, 134, 178));
                self.push_tile_popup(nx, ny, "+38% O2!", self.th.bg, self.th.accent2);
                self.status_ru = "Кислородный гейзер пополнил баллоны (+38% O2)!".into();
            }
            Tile::Methane => {
                self.px = nx;
                self.py = ny;
                self.o2 = (self.o2 - 11.0).max(0.0);
                sfx.play(SfxKind::Hit);
                self.burst_tile(nx, ny, 10, rgb(212, 186, 84), rgb(92, 106, 48));
                self.push_tile_popup(nx, ny, "-11% O2 МЕТАН!", self.th.bg, self.th.warn);
                self.status_ru = "Облако метана разъедает фильтры! Факел [Space] рассеивает газ.".into();
            }
            Tile::Hatch => {
                let bonus = 350 + self.depth * 120;
                self.score += bonus as i64;
                self.best = self.best.max(self.score);
                self.o2 = 100.0;
                self.hp = (self.hp + 1).min(3);
                self.flares_left = (self.flares_left + 1).min(5);
                sfx.play(SfxKind::Win);
                let next_d = self.depth + 1;
                self.generate_level(next_d);
                self.push_tile_popup(
                    self.px,
                    self.py,
                    format!("ГЛУБИНА {}м! +{}", next_d * 100, bonus),
                    self.th.bg,
                    self.th.gold,
                );
                return;
            }
            Tile::Water => {
                self.px = nx;
                self.py = ny;
            }
        }
        self.reveal_around_player();
    }

    fn deploy_flare(&mut self, sfx: &mut Sfx) {
        if self.flares_left <= 0 {
            sfx.play(SfxKind::Hit);
            self.status_ru = "Факелы закончились! Спустись в шлюз за пополнением.".into();
            return;
        }
        self.flares_left -= 1;
        self.flares.push(Flare {
            gx: self.px as f32,
            gy: self.py as f32,
            ttl: 9.5,
        });
        sfx.play(SfxKind::Boost);

        // Reveal area, disperse methane pockets, stun nearby horrors!
        let mut cleared_gas = 0;
        let mut stunned = 0;
        for dy in -4..=4 {
            for dx in -4..=4 {
                if dx * dx + dy * dy <= 18 {
                    let nx = self.px + dx;
                    let ny = self.py + dy;
                    if Self::in_bounds(nx, ny) {
                        self.explored[Self::idx(nx, ny)] = true;
                        if self.map[Self::idx(nx, ny)] == Tile::Methane {
                            self.map[Self::idx(nx, ny)] = Tile::Water;
                            cleared_gas += 1;
                        }
                    }
                }
            }
        }
        for h in &mut self.horrors {
            let d2 = (h.gx - self.px).pow(2) + (h.gy - self.py).pow(2);
            if d2 <= 20 {
                h.stun_t = 4.5;
                stunned += 1;
            }
        }
        self.burst_tile(self.px, self.py, 16, rgb(252, 208, 108), rgb(228, 118, 72));
        if stunned > 0 {
            self.push_tile_popup(self.px, self.py, "ХИЩНИК ОГЛУШЁН!", self.th.bg, self.th.gold);
            self.status_ru = format!(
                "Вспышка ослепила хищников ({})! Можно безопасно проплыть или протаранить.",
                stunned
            );
        } else if cleared_gas > 0 {
            self.push_tile_popup(self.px, self.py, "МЕТАН РАССЕЯН!", self.th.bg, self.th.good);
            self.status_ru = "Факел осветил пещеру и выжег облака метана!".into();
        } else {
            self.push_tile_popup(self.px, self.py, "ФАКЕЛ!", self.th.bg, self.th.warn);
            self.status_ru = format!("Факел осветил пещеру! Осталось факелов: {}", self.flares_left);
        }
    }

    fn trigger_sonar(&mut self, sfx: &mut Sfx) {
        if self.sonar_cd > 0.0 {
            return;
        }
        self.sonar_active = true;
        self.sonar_r = 0.2;
        self.sonar_cd = 4.2;
        self.sonar_origin = (self.px as f32, self.py as f32);
        sfx.play(SfxKind::Laser);
        self.status_ru = "Акустический импульс! Подсвечены кристаллы, хищники и шлюз спуска.".into();
    }

    fn damage_player(&mut self, reason: &str, sfx: &mut Sfx) {
        if self.invuln_t > 0.0 {
            return;
        }
        self.hp -= 1;
        self.invuln_t = 1.3;
        sfx.play(SfxKind::Crash);
        self.burst_tile(self.px, self.py, 16, self.th.bad, self.th.warn);
        self.push_tile_popup(self.px, self.py, "-1 HP!", self.th.bg, self.th.bad);
        if self.hp <= 0 {
            self.phase = Phase::GameOver;
            self.cause_ru = reason.into();
            self.tip_ru = "Совет: факел [Space] оглушает хищников на 4 сек, а сонар [X] видит их за стеной!".into();
        } else {
            self.status_ru = format!("{} Осталось брони: {}/3", reason, self.hp);
        }
    }

    fn tile_px_size(stage: &Stage) -> i32 {
        let tx = (stage.px_w / 21).clamp(4, 12);
        let ty = (stage.px_h / 10).clamp(4, 12);
        tx.min(ty).clamp(4, 12)
    }

    fn tile_to_screen(&self, stage: &Stage, gx: f32, gy: f32) -> (i32, i32) {
        let tp = Self::tile_px_size(stage) as f32;
        let scx = stage.px_x0 as f32 + stage.px_w as f32 * 0.5;
        let scy = stage.px_y0 as f32 + stage.px_h as f32 * 0.5;
        let sx = (scx + (gx - self.cam_x) * tp).round() as i32;
        let sy = (scy + (gy - self.cam_y) * tp).round() as i32;
        (sx, sy)
    }

    fn burst_tile(&mut self, gx: i32, gy: i32, count: usize, c0: Rgb, c1: Rgb) {
        let stage = Stage::compute(self.w, self.h);
        let (sx, sy) = self.tile_to_screen(&stage, gx as f32 + 0.5, gy as f32 + 0.5);
        self.particles.burst(&mut self.rng.0, sx as f32, sy as f32, count, 28.0, c0, c1, 6.0);
    }

    fn push_tile_popup(&mut self, gx: i32, gy: i32, text: impl Into<String>, fg: Rgb, bg: Rgb) {
        let stage = Stage::compute(self.w, self.h);
        let (sx, sy) = self.tile_to_screen(&stage, gx as f32 + 0.5, gy as f32);
        self.popups.push(sx as f32, (sy as f32) * 0.5 - 1.0, text, fg, bg);
    }
}

impl Game for DepthGame {
    fn title(&self) -> &str {
        "DEPTH://000"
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
            Phase::GameOver => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.restart();
                    sfx.play(SfxKind::Confirm);
                }
            }
            Phase::Playing => match key {
                Key::Up => self.try_move(0, -1, sfx),
                Key::Down => self.try_move(0, 1, sfx),
                Key::Left => self.try_move(-1, 0, sfx),
                Key::Right => self.try_move(1, 0, sfx),
                Key::Space | Key::Enter => self.deploy_flare(sfx),
                Key::Alt | Key::Action => self.trigger_sonar(sfx),
                _ => {}
            },
        }
    }

    fn step(&mut self, dt: f32, sfx: &mut Sfx) {
        self.t += dt;
        self.particles.step(dt);
        self.popups.step(dt);

        if self.phase != Phase::Playing || self.help_open {
            // Gentle idle bob on start screen
            self.vis_x += (self.px as f32 - self.vis_x) * (dt * 12.0).min(1.0);
            self.vis_y += (self.py as f32 - self.vis_y) * (dt * 12.0).min(1.0);
            self.cam_x += (self.vis_x - self.cam_x) * (dt * 7.0).min(1.0);
            self.cam_y += (self.vis_y - self.cam_y) * (dt * 7.0).min(1.0);
            return;
        }

        self.invuln_t = (self.invuln_t - dt).max(0.0);
        self.drill_flash = (self.drill_flash - dt).max(0.0);
        self.sonar_cd = (self.sonar_cd - dt).max(0.0);

        // Smooth visual tracking
        let lerp_v = (dt * 16.0).min(1.0);
        self.vis_x += (self.px as f32 - self.vis_x) * lerp_v;
        self.vis_y += (self.py as f32 - self.vis_y) * lerp_v;
        let lerp_c = (dt * 8.0).min(1.0);
        self.cam_x += (self.vis_x - self.cam_x) * lerp_c;
        self.cam_y += (self.vis_y - self.cam_y) * lerp_c;

        // O2 steady drain (calm, fair pace)
        let drain = 1.9 + (self.depth - 1) as f32 * 0.22;
        self.o2 = (self.o2 - drain * dt).max(0.0);
        if self.o2 <= 0.0 {
            self.phase = Phase::GameOver;
            self.cause_ru = format!("Закончился кислород на глубине {}м!", self.depth * 100);
            self.tip_ru = "Совет: собирай кристаллы (+9% O2), голубые гейзеры (+38% O2) и ищи шлюз!".into();
            sfx.play(SfxKind::Crash);
            return;
        }

        // Update flares
        self.flares.retain_mut(|f| {
            f.ttl -= dt;
            f.ttl > 0.0
        });

        // Update expanding sonar ring
        if self.sonar_active {
            let prev_r = self.sonar_r;
            self.sonar_r += dt * 11.0;
            let (ox, oy) = self.sonar_origin;
            for y in 0..MAP_H as i32 {
                for x in 0..MAP_W as i32 {
                    let d = (x as f32 - ox).hypot(y as f32 - oy);
                    if d >= prev_r - 0.5 && d <= self.sonar_r + 0.5 {
                        let i = Self::idx(x, y);
                        self.explored[i] = true;
                        if matches!(self.map[i], Tile::Crystal | Tile::Hatch | Tile::O2Vent) {
                            self.sonar_ping[i] = 4.2;
                        }
                    }
                }
            }
            if self.sonar_r > 15.0 {
                self.sonar_active = false;
            }
        }
        for p in &mut self.sonar_ping {
            if *p > 0.0 {
                *p = (*p - dt).max(0.0);
            }
        }

        // Update horrors
        for h in &mut self.horrors {
            h.stun_t = (h.stun_t - dt).max(0.0);
            h.vis_x += (h.gx as f32 - h.vis_x) * (dt * 10.0).min(1.0);
            h.vis_y += (h.gy as f32 - h.vis_y) * (dt * 10.0).min(1.0);
            let dist = (h.gx - self.px).abs() + (h.gy - self.py).abs();
            if h.stun_t <= 0.0 && dist <= 4 {
                h.telegraph = (h.telegraph + dt * 1.4).min(1.0);
            } else {
                h.telegraph = (h.telegraph - dt * 2.0).max(0.0);
            }
        }

        let step_period = (0.78 - (self.depth as f32 - 1.0) * 0.04).max(0.42);
        self.horror_tick += dt;
        if self.horror_tick >= step_period {
            self.horror_tick = 0.0;
            let px = self.px;
            let py = self.py;
            let mut hit_player = false;
            for i in 0..self.horrors.len() {
                if self.horrors[i].stun_t > 0.0 {
                    continue;
                }
                let hx = self.horrors[i].gx;
                let hy = self.horrors[i].gy;
                let dist = (hx - px).abs() + (hy - py).abs();
                let mut candidates = Vec::with_capacity(4);
                if dist <= 6 {
                    // Chase player smoothly
                    if px < hx { candidates.push((-1, 0)); }
                    if px > hx { candidates.push((1, 0)); }
                    if py < hy { candidates.push((0, -1)); }
                    if py > hy { candidates.push((0, 1)); }
                } else {
                    let dirs = [(1, 0), (-1, 0), (0, 1), (0, -1)];
                    let pick = self.rng.0.range_usize(0, 4);
                    candidates.push(dirs[pick]);
                }
                for (dx, dy) in candidates {
                    let nx = hx + dx;
                    let ny = hy + dy;
                    if nx == px && ny == py {
                        hit_player = true;
                        break;
                    }
                    if Self::in_bounds(nx, ny)
                        && matches!(self.map[Self::idx(nx, ny)], Tile::Water | Tile::Methane)
                        && !self.horrors.iter().any(|o| o.gx == nx && o.gy == ny)
                    {
                        self.horrors[i].gx = nx;
                        self.horrors[i].gy = ny;
                        if dx != 0 {
                            self.horrors[i].facing_left = dx < 0;
                        }
                        break;
                    }
                }
            }
            if hit_player {
                self.damage_player("Глубинный хищник пробил обшивку батискафа!", sfx);
            }
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let deep_top = lerp_rgb(self.th.bg, rgb(7, 17, 28), 0.72);
        let deep_bot = lerp_rgb(self.th.bg, rgb(4, 9, 17), 0.85);
        canvas.clear_grad_v(deep_top, deep_bot);

        let stage = Stage::compute(canvas.w, canvas.h);
        let tp = Self::tile_px_size(&stage);
        let scx = stage.px_x0 as f32 + stage.px_w as f32 * 0.5;
        let scy = stage.px_y0 as f32 + stage.px_h as f32 * 0.5;

        // Visible tile bounds
        let half_x = (stage.px_w / (tp.max(1) * 2)) + 2;
        let half_y = (stage.px_h / (tp.max(1) * 2)) + 2;
        let gx0 = (self.cam_x.floor() as i32 - half_x).max(0);
        let gx1 = (self.cam_x.ceil() as i32 + half_x).min(MAP_W as i32 - 1);
        let gy0 = (self.cam_y.floor() as i32 - half_y).max(0);
        let gy1 = (self.cam_y.ceil() as i32 + half_y).min(MAP_H as i32 - 1);

        let y_min_px = stage.px_y0;
        let y_max_px = stage.px_y0 + stage.px_h;

        // Render zoomed tiles with directional headlamp cone + flare lighting
        for gy in gy0..=gy1 {
            for gx in gx0..=gx1 {
                let sx = (scx + (gx as f32 - self.cam_x) * tp as f32).round() as i32;
                let sy = (scy + (gy as f32 - self.cam_y) * tp as f32).round() as i32;
                if sy + tp <= y_min_px || sy >= y_max_px || sx + tp <= 0 || sx >= canvas.pw as i32 {
                    continue;
                }

                let idx = Self::idx(gx, gy);
                let tile = self.map[idx];

                // Compute smooth illumination from headlamp cone + ambient halo + flares
                let dx = gx as f32 - self.vis_x;
                let dy = gy as f32 - self.vis_y;
                let dist = dx.hypot(dy);
                let mut light = if dist < 2.6 {
                    (1.0 - dist / 3.0).clamp(0.28, 0.95)
                } else {
                    0.0
                };
                if dist > 0.05 && dist < 7.2 {
                    let dot = (dx / dist) * self.dir_x + (dy / dist) * self.dir_y;
                    if dot > 0.45 {
                        let cone = ((dot - 0.45) / 0.55).clamp(0.0, 1.0);
                        let falloff = (1.0 - dist / 7.4).clamp(0.0, 1.0);
                        light = light.max(cone * falloff * 1.15);
                    }
                }
                for f in &self.flares {
                    let fd = (gx as f32 - f.gx).hypot(gy as f32 - f.gy);
                    if fd < 5.8 {
                        let fl = (1.0 - fd / 5.8) * (f.ttl.min(1.5) / 1.5);
                        light = light.max(fl * 1.05);
                    }
                }

                let ping = self.sonar_ping[idx];
                let seen = self.explored[idx];

                if !seen && light < 0.06 && ping <= 0.01 {
                    // Unexplored abyss with subtle contour speck
                    if ((gx * 7 + gy * 13) & 15) == 0 {
                        canvas.set_px(sx + tp / 2, sy + tp / 2, rgb(12, 22, 34));
                    }
                    continue;
                }

                let vis_k = if light > 0.05 {
                    (0.26 + light * 0.80).clamp(0.24, 1.12)
                } else {
                    0.24
                };

                let cy0 = sy.max(y_min_px);
                let cy1 = (sy + tp).min(y_max_px);
                let draw_h = (cy1 - cy0).max(0);
                if draw_h == 0 {
                    continue;
                }

                match tile {
                    Tile::Water => {
                        let base = lerp_rgb(rgb(10, 26, 42), rgb(24, 62, 86), (light * 0.85).clamp(0.0, 1.0));
                        canvas.fill_rect_px(sx, cy0, tp, draw_h, base);
                        // Gentle floating plankton dot
                        if tp >= 6 && ((gx * 11 + gy * 17) % 7 == 0) {
                            let by = sy + ((self.t * 3.0 + gx as f32) as i32).rem_euclid(tp.max(1));
                            if by >= y_min_px && by < y_max_px {
                                canvas.set_px(sx + tp / 2, by, scale_rgb(rgb(88, 166, 198), vis_k * 0.7));
                            }
                        }
                    }
                    Tile::Rock => {
                        let body = scale_rgb(rgb(54, 68, 84), vis_k);
                        let top_hl = scale_rgb(rgb(82, 100, 118), vis_k);
                        let dark = scale_rgb(rgb(28, 38, 50), vis_k);
                        canvas.fill_rect_px(sx, cy0, tp, draw_h, body);
                        if sy >= y_min_px {
                            canvas.fill_rect_px(sx, sy, tp, 1, top_hl);
                        }
                        if sy + tp - 1 < y_max_px && sy + tp - 1 >= y_min_px {
                            canvas.fill_rect_px(sx, sy + tp - 1, tp, 1, dark);
                        }
                        if tp >= 6 {
                            let cx = sx + (gx * 3 + gy) % (tp - 2).max(1) + 1;
                            let cy = sy + (gy * 5 + gx) % (tp - 2).max(1) + 1;
                            if cy >= y_min_px && cy < y_max_px {
                                canvas.set_px(cx, cy, dark);
                            }
                        }
                    }
                    Tile::Bedrock => {
                        let base = scale_rgb(rgb(24, 30, 42), vis_k);
                        let edge = scale_rgb(rgb(46, 56, 74), vis_k);
                        canvas.fill_rect_px(sx, cy0, tp, draw_h, base);
                        if tp >= 5 && sy >= y_min_px && sy + tp <= y_max_px {
                            canvas.stroke_rect_px(sx, sy, tp, tp, edge);
                        }
                    }
                    Tile::Crystal => {
                        let rock = scale_rgb(rgb(42, 58, 66), vis_k);
                        canvas.fill_rect_px(sx, cy0, tp, draw_h, rock);
                        let pulse = 0.78 + 0.22 * (self.t * 3.2 + gx as f32).sin();
                        let em = scale_rgb(rgb(86, 224, 162), pulse * vis_k.max(0.55));
                        let hi = scale_rgb(rgb(186, 250, 218), pulse);
                        let cx = sx + tp / 2;
                        let cy = sy + tp / 2;
                        let r = (tp / 3).max(1);
                        for dy in -r..=r {
                            let py = cy + dy;
                            if py < y_min_px || py >= y_max_px {
                                continue;
                            }
                            let span = (r - dy.abs()).max(0);
                            canvas.fill_rect_px(cx - span, py, span * 2 + 1, 1, em);
                        }
                        if cy - 1 >= y_min_px && cy - 1 < y_max_px {
                            canvas.set_px(cx, cy - 1, hi);
                        }
                    }
                    Tile::Methane => {
                        let base = lerp_rgb(rgb(18, 34, 36), rgb(78, 96, 46), (0.35 + light * 0.55).clamp(0.0, 0.9));
                        canvas.fill_rect_px(sx, cy0, tp, draw_h, base);
                        let sw = ((self.t * 4.0 + (gx + gy) as f32).sin() * (tp as f32 * 0.22)) as i32;
                        let cx = sx + tp / 2 + sw;
                        let cy = sy + tp / 2;
                        let r = (tp / 3).max(1);
                        if cy - r >= y_min_px && cy + r < y_max_px {
                            canvas.fill_circle_px(cx, cy, r, scale_rgb(rgb(184, 174, 68), vis_k.max(0.45)));
                        }
                    }
                    Tile::O2Vent => {
                        let base = scale_rgb(rgb(16, 42, 64), vis_k.max(0.5));
                        canvas.fill_rect_px(sx, cy0, tp, draw_h, base);
                        let cx = sx + tp / 2;
                        let cy = sy + tp / 2;
                        let r = (tp / 3).max(1);
                        if cy - r >= y_min_px && cy + r < y_max_px {
                            canvas.stroke_circle_px(cx, cy, r, rgb(118, 224, 246));
                            let bub_y = cy - ((self.t * 5.0) as i32 % (r + 2));
                            if bub_y >= y_min_px && bub_y < y_max_px {
                                canvas.set_px(cx, bub_y, rgb(214, 246, 255));
                            }
                        }
                    }
                    Tile::Hatch => {
                        let rim = scale_rgb(rgb(198, 162, 74), vis_k.max(0.65));
                        let core = rgb(36, 98, 128);
                        canvas.fill_rect_px(sx, cy0, tp, draw_h, rim);
                        let pad = (tp / 5).max(1);
                        if tp >= 5 {
                            let iy0 = (sy + pad).max(y_min_px);
                            let iy1 = (sy + tp - pad).min(y_max_px);
                            if iy1 > iy0 {
                                canvas.fill_rect_px(sx + pad, iy0, tp - pad * 2, iy1 - iy0, core);
                            }
                            let pulse_r = (tp / 3).max(1);
                            let cx = sx + tp / 2;
                            let cy = sy + tp / 2;
                            if cy - pulse_r >= y_min_px && cy + pulse_r < y_max_px {
                                canvas.stroke_circle_px(cx, cy, pulse_r, rgb(246, 218, 118));
                            }
                        }
                    }
                }

                // Sonar echo ping overlay (reveals crystals, vents, hatch even in dark!)
                if ping > 0.05 {
                    let cx = sx + tp / 2;
                    let cy = sy + tp / 2;
                    if cy >= y_min_px + 1 && cy < y_max_px - 1 {
                        let pcol = match tile {
                            Tile::Hatch => rgb(248, 216, 108),
                            Tile::Crystal => rgb(98, 236, 164),
                            _ => rgb(110, 212, 242),
                        };
                        canvas.stroke_circle_px(cx, cy, (tp / 2).max(2), pcol);
                    }
                }
            }
        }

        // Expanding pixel sonar sweep ring!
        if self.sonar_active {
            let (ox, oy) = self.tile_to_screen(&stage, self.sonar_origin.0 + 0.5, self.sonar_origin.1 + 0.5);
            let rad_px = (self.sonar_r * tp as f32).round() as i32;
            let steps = (rad_px * 6).clamp(32, 300);
            for i in 0..steps {
                let a = (i as f32 / steps as f32) * std::f32::consts::TAU;
                let rx = ox + (a.cos() * rad_px as f32).round() as i32;
                let ry = oy + (a.sin() * rad_px as f32).round() as i32;
                if ry >= y_min_px && ry < y_max_px {
                    canvas.set_px(rx, ry, rgb(118, 228, 246));
                }
            }
        }

        // Draw active flares
        for f in &self.flares {
            let (fx, fy) = self.tile_to_screen(&stage, f.gx + 0.5, f.gy + 0.5);
            if fy >= y_min_px + 2 && fy < y_max_px - 2 {
                canvas.fill_circle_px(fx, fy, (tp / 4).max(1), rgb(252, 204, 104));
                canvas.stroke_circle_px(fx, fy, (tp / 2).max(2), rgb(232, 134, 72));
            }
        }

        // Draw underwater horrors (visible in light or sonar ping)
        let sprite_scale = (tp as f32 / 7.0).clamp(0.75, 1.85);
        for h in &self.horrors {
            let dist = (h.vis_x - self.vis_x).hypot(h.vis_y - self.vis_y);
            let near_flare = self.flares.iter().any(|f| (h.vis_x - f.gx).hypot(h.vis_y - f.gy) < 5.6);
            let sonar_hit = self.sonar_active
                && ((h.vis_x - self.sonar_origin.0).hypot(h.vis_y - self.sonar_origin.1) - self.sonar_r).abs() < 2.4;
            if dist > 6.8 && !near_flare && !sonar_hit {
                continue;
            }
            let (hx, hy) = self.tile_to_screen(&stage, h.vis_x + 0.5, h.vis_y + 0.5);
            if hy < y_min_px + 2 || hy >= y_max_px - 2 {
                continue;
            }
            let h_pal: &[(char, Rgb)] = if h.stun_t > 0.0 {
                &[('R', rgb(118, 178, 214)), ('W', rgb(246, 224, 128))]
            } else {
                &[('R', rgb(216, 78, 96)), ('W', rgb(250, 236, 176))]
            };
            let frame = if ((self.t * 4.5) as i32) % 2 == 0 {
                HORROR_SPRITE_A
            } else {
                HORROR_SPRITE_B
            };
            blit_sprite_centered(
                canvas,
                frame,
                h_pal,
                hx,
                hy,
                sprite_scale,
                sprite_scale,
                h.facing_left,
                Some(OUTLINE_DARK),
                None,
            );
            if h.telegraph > 0.25 && h.stun_t <= 0.0 {
                draw_telegraph(canvas, &self.th, hx.max(1) as usize, ((hy - tp / 2 - 2).max(y_min_px) / 2) as usize, h.telegraph);
            }
        }

        // Draw player Bathysphere with dark outline
        let (sub_x, sub_y) = self.tile_to_screen(&stage, self.vis_x + 0.5, self.vis_y + 0.5);
        let sub_pal: &[(char, Rgb)] = &[
            ('Y', rgb(232, 186, 78)),
            ('B', rgb(56, 94, 128)),
            ('C', rgb(132, 226, 246)),
            ('W', rgb(244, 248, 252)),
            ('G', rgb(138, 156, 172)),
        ];
        let flash = if self.invuln_t > 0.0 && ((self.t * 14.0) as i32 % 2 == 0) {
            Some(self.th.bad)
        } else if self.drill_flash > 0.0 {
            Some(self.th.gold)
        } else {
            None
        };
        blit_sprite_centered(
            canvas,
            SUB_SPRITE,
            sub_pal,
            sub_x,
            sub_y,
            sprite_scale,
            sprite_scale,
            self.facing_left,
            Some(OUTLINE_DARK),
            flash,
        );

        // Clean compact O2 gauge bar tucked cleanly at top-left of stage
        let bar_w = (canvas.w as i32 / 5).clamp(16, 36);
        let o2_col = if self.o2 < 25.0 {
            self.th.bad
        } else if self.o2 < 50.0 {
            self.th.warn
        } else {
            self.th.accent2
        };
        draw_bar_px(
            canvas,
            2,
            stage.px_y0 + 1,
            bar_w,
            2,
            self.o2 / 100.0,
            o2_col,
            lerp_rgb(o2_col, self.th.good, 0.3),
            rgb(18, 28, 40),
        );
        canvas.put_text(
            (bar_w + 4) as usize,
            stage.top_row,
            &format!("O2 {:>3.0}%", self.o2),
            o2_col,
            None,
            true,
        );

        self.particles.render(canvas);
        self.popups.render(canvas);

        // Top stats + live turn banner + bottom action buttons
        let stats = [
            ("ГЛУБИНА", format!("{}м", self.depth * 100), self.th.accent2),
            ("КРИСТАЛЛЫ", format!("{}/{}", self.crystals_got, self.crystals_total), self.th.good),
            ("ФАКЕЛЫ", format!("{}", self.flares_left), self.th.warn),
            ("СЧЁТ", fmt_num(self.score), self.th.gold),
        ];
        draw_top_stats(canvas, &self.th, "DEPTH://000", &stats, Some((self.hp, 3)));
        draw_turn_banner(
            canvas,
            &self.th,
            1,
            &self.status_ru,
            if self.o2 < 25.0 { self.th.bad } else { self.th.accent },
        );

        let sonar_lbl = if self.sonar_cd > 0.05 {
            format!("Сонар ({:.0}с)", self.sonar_cd.ceil())
        } else {
            "Сонар".to_string()
        };
        let flare_lbl = format!("Факел ({})", self.flares_left);
        let btns = [
            ActionBtn::primary("←→↑↓", "Плыть / Бурить", self.th.accent2),
            if self.flares_left > 0 {
                ActionBtn::normal("Space", &flare_lbl, self.th.warn)
            } else {
                ActionBtn::disabled("Space", "Нет факелов", self.th.muted)
            },
            if self.sonar_cd <= 0.05 {
                ActionBtn::primary("X", &sonar_lbl, self.th.good)
            } else {
                ActionBtn::disabled("X", &sonar_lbl, self.th.muted)
            },
            ActionBtn::normal("R", "Заново", self.th.muted),
        ];
        draw_action_buttons(canvas, &self.th, &btns);

        if self.phase == Phase::Start {
            let pulse = 0.5 + 0.5 * (self.t * 4.0).sin();
            draw_here_marker(
                canvas,
                &self.th,
                sub_x.clamp(4, canvas.w as i32 - 4) as usize,
                ((sub_y - tp).max(6) / 2) as usize,
                "БАТИСКАФ",
                pulse,
            );
            draw_start_card(
                canvas,
                &self.th,
                "DEPTH://000",
                "Бури подводные пещеры, добывай кристаллы и найди шлюз спуска!",
                &[
                    ("◆", rgb(98, 232, 168), "Изумрудные кристаллы: очки и +9% O2"),
                    ("◎", rgb(246, 214, 112), "Шлюз спуска: следующая глубина + ремонт"),
                    ("●", rgb(216, 82, 98), "Хищники и метан: оглушай факелом [Space]"),
                ],
                &[
                    ("←→↑↓ / WASD", "Плыть и бурить скальную породу"),
                    ("Space", "Бросить факел (свет, жжёт метан, оглушает)"),
                    ("X / C", "Сонар — подсвечивает кристаллы и шлюз за стеной"),
                ],
                self.t,
            );
        } else if self.phase == Phase::GameOver {
            draw_gameover_card(
                canvas,
                &self.th,
                "ПОГРУЖЕНИЕ ПРЕРВАНО",
                &self.cause_ru,
                &self.tip_ru,
                &format!(
                    "Глубина: {}м  ·  Счёт: {}  ·  Рекорд: {}",
                    self.depth * 100,
                    fmt_num(self.score),
                    fmt_num(self.best)
                ),
                false,
                Some((sub_x, sub_y)),
                self.t,
            );
        }

        if self.help_open {
            draw_help_card(
                canvas,
                &self.th,
                "ПРАВИЛА: DEPTH://000",
                &[
                    "• Управляй глубоководным батискафом: [←→↑↓ / WASD] — плыть и бурить породу.",
                    "• Направленный прожектор светит вперёд по курсу движения.",
                    "• [X] Сонар запускает акустическую волну и подсвечивает кристаллы и шлюз.",
                    "• [Space] Факел освещает пещеру, сжигает метан и оглушает хищников!",
                    "• Оглушённого хищника можно протаранить за +180 очков.",
                    "• Голубые гейзеры восполняют +38% кислорода. Шлюз ведёт глубже и лечит +1 HP.",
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

pub fn create_depth(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(DepthGame::new(w, h))
}
