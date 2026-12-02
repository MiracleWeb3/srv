//! DEPTH://000 — Zoomed-out 32/64-bit HD Abyssal Ocean Bathysphere Roguelike!
//! Full abyssal ocean cross-section (Sunlit -> Twilight -> Midnight -> Hydrothermal Vents),
//! titanium/brass HD Submarine (`draw_hd_submarine` + volumetric headlight cone & spinning propeller),
//! expanding HD sonar ping rings, bioluminescent jellyfish, deep-sea leviathans, sunken treasure wrecks,
//! faceted emerald veins, pressure/oxygen/hull HD gauges, and 3-card Salvage Upgrades between depths!

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::hd::{draw_hd_icon, draw_hd_submarine, HD_OUTLINE};
use crate::engine::hd_atlas::{fill_tiled_hd, TileId};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_here_marker, draw_start_card,
    draw_telegraph, draw_top_stats, draw_turn_banner, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Game, Rgb, Theme, THEMES};
use crate::games::strategy::{draw_bar_hd, wrap_text, Stage};
use crate::term::Key;

const MAP_W: usize = 30;
const MAP_H: usize = 20;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tile {
    Water,
    Rock,
    Bedrock,
    Crystal,
    Wreck,
    Methane,
    O2Vent,
    Hatch,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Start,
    Playing,
    Upgrade,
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
    phase: f32,
}

struct Jellyfish {
    gx: f32,
    gy: f32,
    phase: f32,
    col: Rgb,
}

struct Flare {
    gx: f32,
    gy: f32,
    ttl: f32,
}

#[derive(Clone, Copy)]
struct SalvageUpgrade {
    id: u8,
    title: &'static str,
    desc: &'static str,
    accent: Rgb,
}

const SALVAGE_UPGRADES: &[SalvageUpgrade] = &[
    SalvageUpgrade {
        id: 0,
        title: "Титановый корпус",
        desc: "+1 макс. брони и полный ремонт батискафа",
        accent: rgb(118, 214, 246),
    },
    SalvageUpgrade {
        id: 1,
        title: "Прожектор-ксенон",
        desc: "+40% дальность прожектора и радиус видимости",
        accent: rgb(252, 224, 118),
    },
    SalvageUpgrade {
        id: 2,
        title: "Крио-баллоны O2",
        desc: "-28% расход кислорода на глубине и полный запас O2",
        accent: rgb(104, 228, 182),
    },
    SalvageUpgrade {
        id: 3,
        title: "Плазменный бур",
        desc: "Бурение скал без траты O2 и +40% к цене кристаллов",
        accent: rgb(246, 178, 86),
    },
    SalvageUpgrade {
        id: 4,
        title: "Сонар Mk.II + Факелы",
        desc: "Перезарядка сонара вдвое быстрее и +2 сигнальных факела",
        accent: rgb(198, 146, 246),
    },
];

// Thin alias so we don't collide with anything
struct RngProxy(crate::engine::Rng);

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
    max_hp: i32,
    o2: f32,
    flares_left: i32,
    crystals_got: i32,
    crystals_total: i32,
    wrecks_got: i32,

    // Permanent salvage upgrades
    beam_mult: f32,
    o2_drain_mult: f32,
    sonar_cd_base: f32,
    plasma_drill: bool,
    crystal_mult: f32,
    upgrade_choices: [SalvageUpgrade; 3],
    upgrade_sel: usize,

    invuln_t: f32,
    drill_flash: f32,
    sonar_active: bool,
    sonar_r: f32,
    sonar_cd: f32,
    sonar_origin: (f32, f32),
    horror_tick: f32,

    horrors: Vec<Horror>,
    jellies: Vec<Jellyfish>,
    flares: Vec<Flare>,
    particles: ParticlePool,
    popups: PopupManager,

    status_ru: String,
    cause_ru: String,
    tip_ru: String,
}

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
            max_hp: 3,
            o2: 100.0,
            flares_left: 3,
            crystals_got: 0,
            crystals_total: 6,
            wrecks_got: 0,
            beam_mult: 1.0,
            o2_drain_mult: 1.0,
            sonar_cd_base: 4.2,
            plasma_drill: false,
            crystal_mult: 1.0,
            upgrade_choices: [SALVAGE_UPGRADES[0], SALVAGE_UPGRADES[1], SALVAGE_UPGRADES[2]],
            upgrade_sel: 0,
            invuln_t: 0.0,
            drill_flash: 0.0,
            sonar_active: false,
            sonar_r: 0.0,
            sonar_cd: 0.0,
            sonar_origin: (3.0, 3.0),
            horror_tick: 0.0,
            horrors: Vec::new(),
            jellies: Vec::new(),
            flares: Vec::new(),
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
            status_ru: "Бури риф, собирай кристаллы и обломки кораблей, ищи шлюз! [X] — сонар".into(),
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
        self.max_hp = 3;
        self.hp = 3;
        self.o2 = 100.0;
        self.flares_left = 3;
        self.wrecks_got = 0;
        self.beam_mult = 1.0;
        self.o2_drain_mult = 1.0;
        self.sonar_cd_base = 4.2;
        self.plasma_drill = false;
        self.crystal_mult = 1.0;
        self.invuln_t = 0.0;
        self.sonar_cd = 0.0;
        self.sonar_active = false;
        self.particles.clear();
        self.popups.clear();
        self.phase = Phase::Playing;
        self.ever_played = true;
        self.generate_level(1);
    }

    fn zone_name(&self) -> &'static str {
        match self.depth {
            1 => "СОЛНЕЧНЫЙ РИФ",
            2 => "СУМЕРЕЧНАЯ ЗОНА",
            3 => "ПОЛНОЧНАЯ БЕЗДНА",
            _ => "ТЕРМАЛЬНЫЙ ЖЁЛОБ",
        }
    }

    fn pressure_atm(&self) -> i32 {
        1 + self.depth * 14
    }

    fn generate_level(&mut self, depth: i32) {
        self.depth = depth;
        self.map.fill(Tile::Rock);
        self.explored.fill(false);
        self.sonar_ping.fill(0.0);
        self.flares.clear();
        self.horrors.clear();
        self.jellies.clear();

        for x in 0..MAP_W {
            self.map[x] = Tile::Bedrock;
            self.map[(MAP_H - 1) * MAP_W + x] = Tile::Bedrock;
        }
        for y in 0..MAP_H {
            self.map[y * MAP_W] = Tile::Bedrock;
            self.map[y * MAP_W + MAP_W - 1] = Tile::Bedrock;
        }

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

        for dy in -1..=1 {
            for dx in -1..=2 {
                let nx = start_x + dx;
                let ny = start_y + dy;
                if nx > 0 && ny > 0 && (nx as usize) < MAP_W - 1 && (ny as usize) < MAP_H - 1 {
                    self.map[Self::idx(nx, ny)] = Tile::Water;
                }
            }
        }

        for _ in 0..6 {
            let mut wx = start_x + 1;
            let mut wy = start_y;
            for _ in 0..70 {
                let d = self.rng.0.range_usize(0, 4);
                let (dx, dy) = match d {
                    0 => (1, 0),
                    1 => (-1, 0),
                    2 => (0, 1),
                    _ => (0, -1),
                };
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

        // Indestructible basalt pillars
        for _ in 0..10 {
            let rx = self.rng.0.range_i32(5, MAP_W as i32 - 5);
            let ry = self.rng.0.range_i32(2, MAP_H as i32 - 3);
            if self.map[Self::idx(rx, ry)] == Tile::Rock {
                self.map[Self::idx(rx, ry)] = Tile::Bedrock;
            }
        }

        // Glowing Emerald Crystal veins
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
        if self.map[Self::idx(start_x + 3, start_y)] != Tile::Hatch {
            self.map[Self::idx(start_x + 3, start_y)] = Tile::Crystal;
        }

        // Sunken Treasure Wrecks (2-3 per depth!)
        let mut placed_w = 0;
        for _ in 0..140 {
            if placed_w >= 3 {
                break;
            }
            let wx = self.rng.0.range_i32(6, MAP_W as i32 - 3);
            let wy = self.rng.0.range_i32(2, MAP_H as i32 - 3);
            if self.map[Self::idx(wx, wy)] == Tile::Water && ((wx - start_x).abs() + (wy - start_y).abs() >= 4) {
                self.map[Self::idx(wx, wy)] = Tile::Wreck;
                placed_w += 1;
            }
        }

        // Hydrothermal O2 Vents (3 per floor)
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

        // Methane gas pockets
        let methane_cnt = 5 + depth.min(6);
        let mut placed_m = 0;
        for _ in 0..160 {
            if placed_m >= methane_cnt {
                break;
            }
            let mx = self.rng.0.range_i32(6, MAP_W as i32 - 3);
            let my = self.rng.0.range_i32(2, MAP_H as i32 - 3);
            if self.map[Self::idx(mx, my)] == Tile::Water && ((mx - start_x).abs() + (my - start_y).abs() > 4) {
                self.map[Self::idx(mx, my)] = Tile::Methane;
                placed_m += 1;
            }
        }

        // Bioluminescent Jellyfish drifting in open water caverns!
        let jelly_cols = [rgb(104, 224, 252), rgb(196, 128, 248), rgb(118, 242, 198)];
        for _ in 0..100 {
            if self.jellies.len() >= 9 {
                break;
            }
            let jx = self.rng.0.range_i32(3, MAP_W as i32 - 3);
            let jy = self.rng.0.range_i32(2, MAP_H as i32 - 3);
            if self.map[Self::idx(jx, jy)] == Tile::Water {
                let col = jelly_cols[self.jellies.len() % jelly_cols.len()];
                self.jellies.push(Jellyfish {
                    gx: jx as f32 + 0.5,
                    gy: jy as f32 + 0.5,
                    phase: self.rng.0.range_f32(0.0, 6.28),
                    col,
                });
            }
        }

        // Deep-sea Leviathans (Horrors)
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
                    phase: self.rng.0.range_f32(0.0, 6.28),
                });
            }
        }

        self.reveal_around_player();
        self.status_ru = format!(
            "{} ({}м · {} АТМ): ищи кристаллы, затонувшие обломки и шлюз спуска! [X] — сонар",
            self.zone_name(),
            depth * 150,
            self.pressure_atm()
        );
    }

    fn reveal_around_player(&mut self) {
        let px = self.px;
        let py = self.py;
        let max_r = (7.5 * self.beam_mult).ceil() as i32;
        let max_d2 = (44.0 * self.beam_mult * self.beam_mult).min(110.0);
        for y in (py - max_r).max(0)..=(py + max_r).min(MAP_H as i32 - 1) {
            for x in (px - max_r).max(0)..=(px + max_r).min(MAP_W as i32 - 1) {
                let dx = (x - px) as f32;
                let dy = (y - py) as f32;
                let d2 = dx * dx + dy * dy;
                if d2 <= 6.5 * self.beam_mult {
                    self.explored[Self::idx(x, y)] = true;
                } else if d2 <= max_d2 {
                    let len = d2.sqrt().max(0.001);
                    let dot = (dx / len) * self.dir_x + (dy / len) * self.dir_y;
                    if dot > 0.48 {
                        self.explored[Self::idx(x, y)] = true;
                    }
                }
            }
        }
    }

    fn open_salvage_upgrade(&mut self, sfx: &mut Sfx) {
        let bonus = 350 + self.depth * 140;
        self.score += bonus as i64;
        self.best = self.best.max(self.score);
        self.o2 = 100.0;
        self.hp = (self.hp + 1).min(self.max_hp);
        self.flares_left = (self.flares_left + 1).min(6);

        let mut pool: Vec<SalvageUpgrade> = SALVAGE_UPGRADES.to_vec();
        self.rng.0.shuffle(&mut pool);
        self.upgrade_choices = [pool[0], pool[1], pool[2]];
        self.upgrade_sel = 0;
        self.phase = Phase::Upgrade;
        sfx.play(SfxKind::Win);
        self.status_ru = format!(
            "ШЛЮЗ ДОСТИГНУТ (+{} очк)! Выбери апгрейд батискафа [1-3 / ←→] + [Space] перед спуском!",
            bonus
        );
    }

    fn apply_salvage_upgrade(&mut self, idx: usize, sfx: &mut Sfx) {
        let up = self.upgrade_choices[idx.min(2)];
        match up.id {
            0 => {
                self.max_hp = (self.max_hp + 1).min(6);
                self.hp = self.max_hp;
            }
            1 => {
                self.beam_mult += 0.38;
            }
            2 => {
                self.o2_drain_mult *= 0.72;
                self.o2 = 100.0;
            }
            3 => {
                self.plasma_drill = true;
                self.crystal_mult += 0.40;
            }
            _ => {
                self.sonar_cd_base = (self.sonar_cd_base * 0.55).max(1.4);
                self.flares_left = (self.flares_left + 2).min(7);
            }
        }
        let next_d = self.depth + 1;
        self.phase = Phase::Playing;
        self.generate_level(next_d);
        sfx.play(SfxKind::Confirm);
        self.push_tile_popup(
            self.px,
            self.py,
            format!("ГЛУБИНА {}м!", next_d * 150),
            self.th.bg,
            self.th.gold,
        );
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

        if let Some(hi) = self.horrors.iter().position(|h| h.gx == nx && h.gy == ny) {
            if self.horrors[hi].stun_t > 0.0 {
                self.horrors.remove(hi);
                self.score += 200;
                self.best = self.best.max(self.score);
                sfx.play(SfxKind::Slash);
                self.status_ru = "Оглушённый левиафан разбит тараном! +200 очков".into();
                self.push_tile_popup(nx, ny, "+200 ТАРАН!", self.th.gold, self.th.panel);
            } else {
                self.damage_player("Столкновение с глубинным левиафаном!", sfx);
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
                if !self.plasma_drill {
                    self.o2 = (self.o2 - 1.3 * self.o2_drain_mult).max(0.0);
                }
                self.drill_flash = 0.18;
                self.score += 12;
                self.best = self.best.max(self.score);
                sfx.play(SfxKind::Chip);
                self.burst_tile(nx, ny, 8, rgb(128, 152, 168), rgb(52, 70, 88));
            }
            Tile::Crystal => {
                self.map[Self::idx(nx, ny)] = Tile::Water;
                self.px = nx;
                self.py = ny;
                self.crystals_got += 1;
                let pts = ((150 + (self.depth - 1) * 45) as f32 * self.crystal_mult) as i64;
                self.score += pts;
                self.best = self.best.max(self.score);
                self.o2 = (self.o2 + 9.0).min(100.0);
                sfx.play(SfxKind::Coin);
                self.burst_tile(nx, ny, 14, rgb(120, 238, 178), rgb(44, 154, 108));
                self.push_tile_popup(nx, ny, format!("+{} ИЗУМРУД", pts), self.th.bg, self.th.good);
                self.status_ru = format!(
                    "Изумрудная жила добыта! +{} очков, +9% O2 ({}/{})",
                    pts, self.crystals_got, self.crystals_total
                );
            }
            Tile::Wreck => {
                self.map[Self::idx(nx, ny)] = Tile::Water;
                self.px = nx;
                self.py = ny;
                self.wrecks_got += 1;
                let pts = 240 + self.depth as i64 * 60;
                self.score += pts;
                self.best = self.best.max(self.score);
                self.flares_left = (self.flares_left + 1).min(7);
                self.o2 = (self.o2 + 16.0).min(100.0);
                sfx.play(SfxKind::Win);
                self.burst_tile(nx, ny, 16, rgb(252, 214, 102), rgb(186, 128, 42));
                self.push_tile_popup(nx, ny, format!("КЛАД! +{} · +1 ФАКЕЛ", pts), self.th.bg, self.th.gold);
                self.status_ru = format!("Затонувшие обломки обысканы: +{} очк, +1 факел и +16% O2!", pts);
            }
            Tile::O2Vent => {
                self.map[Self::idx(nx, ny)] = Tile::Water;
                self.px = nx;
                self.py = ny;
                self.o2 = (self.o2 + 38.0).min(100.0);
                self.score += 65;
                self.best = self.best.max(self.score);
                sfx.play(SfxKind::Boost);
                self.burst_tile(nx, ny, 12, rgb(132, 224, 248), rgb(48, 134, 178));
                self.push_tile_popup(nx, ny, "+38% O2 ГЕЙЗЕР!", self.th.bg, self.th.accent2);
                self.status_ru = "Гидротермальный гейзер пополнил баллоны (+38% O2)!".into();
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
                self.open_salvage_upgrade(sfx);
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
            self.status_ru = "Факелы закончились! Обыщи затонувшие обломки или найди шлюз.".into();
            return;
        }
        self.flares_left -= 1;
        self.flares.push(Flare {
            gx: self.px as f32,
            gy: self.py as f32,
            ttl: 9.5,
        });
        sfx.play(SfxKind::Boost);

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
            self.push_tile_popup(self.px, self.py, "ЛЕВИАФАН ОГЛУШЁН!", self.th.bg, self.th.gold);
            self.status_ru = format!("Вспышка ослепила левиафанов ({})! Можно проплыть или протаранить.", stunned);
        } else if cleared_gas > 0 {
            self.push_tile_popup(self.px, self.py, "МЕТАН РАССЕЯН!", self.th.bg, self.th.good);
            self.status_ru = "Факел осветил пещеру и выжег облака метана!".into();
        } else {
            self.push_tile_popup(self.px, self.py, "ФАКЕЛ!", self.th.bg, self.th.warn);
            self.status_ru = format!("Факел осветил бездну! Осталось факелов: {}", self.flares_left);
        }
    }

    fn trigger_sonar(&mut self, sfx: &mut Sfx) {
        if self.sonar_cd > 0.0 {
            return;
        }
        self.sonar_active = true;
        self.sonar_r = 0.2;
        self.sonar_cd = self.sonar_cd_base;
        self.sonar_origin = (self.px as f32, self.py as f32);
        sfx.play(SfxKind::Laser);
        self.status_ru = "Акустический импульс! Подсвечены кристаллы, клады, левиафаны и шлюз.".into();
    }

    fn damage_player(&mut self, reason: &str, sfx: &mut Sfx) {
        if self.invuln_t > 0.0 {
            return;
        }
        self.hp -= 1;
        self.invuln_t = 1.3;
        sfx.play(SfxKind::Crash);
        self.burst_tile(self.px, self.py, 16, self.th.bad, self.th.warn);
        self.push_tile_popup(self.px, self.py, "-1 БРОНЯ!", self.th.bg, self.th.bad);
        if self.hp <= 0 {
            self.phase = Phase::GameOver;
            self.cause_ru = reason.into();
            self.tip_ru = "Совет: факел [Space] оглушает левиафанов на 4.5с, а сонар [X] видит их за стеной!".into();
        } else {
            self.status_ru = format!("{} Осталось брони: {}/{}", reason, self.hp, self.max_hp);
        }
    }

    /// Viewport & right-hand Ocean Depth Cross-Section geometry in HD coords!
    fn viewport_hd(&self, stage: &Stage) -> (i32, i32, i32, i32, Option<(i32, i32, i32, i32)>) {
        if self.w >= 96 {
            let panel_w = ((stage.hd_w * 16) / 100).clamp(36, 80);
            let vw = (stage.hd_w - panel_w - 2).max(60);
            (
                stage.hd_x0,
                stage.hd_y0,
                vw,
                stage.hd_h,
                Some((stage.hd_x0 + vw + 2, stage.hd_y0, panel_w - 2, stage.hd_h)),
            )
        } else {
            (stage.hd_x0, stage.hd_y0, stage.hd_w, stage.hd_h, None)
        }
    }

    /// Zoomed-out square visual tile size in HD coords (`tw_hd = 2 * th_hd`).
    fn tile_hd_size(&self, vw: i32, vh: i32) -> (i32, i32) {
        let th = ((vh / 12).min(vw / 38)).clamp(5, 11);
        (th * 2, th)
    }

    fn tile_to_hd(&self, stage: &Stage, gx: f32, gy: f32) -> (f32, f32) {
        let (vx0, vy0, vw, vh, _) = self.viewport_hd(stage);
        let (tw, th) = self.tile_hd_size(vw, vh);
        let scx = vx0 as f32 + vw as f32 * 0.5;
        let scy = vy0 as f32 + vh as f32 * 0.5;
        (scx + (gx - self.cam_x) * tw as f32, scy + (gy - self.cam_y) * th as f32)
    }

    fn burst_tile(&mut self, gx: i32, gy: i32, count: usize, c0: Rgb, c1: Rgb) {
        let stage = Stage::compute(self.w, self.h);
        let (hx, hy) = self.tile_to_hd(&stage, gx as f32 + 0.5, gy as f32 + 0.5);
        self.particles.burst(&mut self.rng.0, hx * 0.5, hy, count, 28.0, c0, c1, 6.0);
    }

    fn push_tile_popup(&mut self, gx: i32, gy: i32, text: impl Into<String>, fg: Rgb, bg: Rgb) {
        let stage = Stage::compute(self.w, self.h);
        let (hx, hy) = self.tile_to_hd(&stage, gx as f32 + 0.5, gy as f32);
        self.popups.push(hx * 0.5, (hy * 0.5 - 1.0).max(2.0), text, fg, bg);
    }

    /// Draws a 32-bit HD Deep-Sea Leviathan Predator (jaws, glowing angler lure, tail fins)!
    fn draw_hd_leviathan(
        canvas: &mut PixelCanvas,
        hcx: f32,
        hcy: f32,
        size: f32,
        facing_left: bool,
        stunned: bool,
        t: f32,
        phase: f32,
    ) {
        let s = size.clamp(5.0, 12.0);
        let sx = s * 2.0;
        let dir = if facing_left { -1.0 } else { 1.0 };
        let wag = (t * 7.0 + phase).sin() * s * 0.25;

        let (body_hi, body_lo, lure_col) = if stunned {
            (rgb(138, 212, 246), rgb(46, 92, 138), rgb(252, 232, 132))
        } else {
            (rgb(224, 76, 98), rgb(88, 24, 42), rgb(252, 206, 86))
        };

        // Undulating muscular tail capsule + tail fin
        canvas.fill_capsule_hd(hcx - sx * dir * 0.22, hcy, hcx - sx * dir * 0.74, hcy + wag, s * 0.16, body_hi, body_lo, Some(HD_OUTLINE));
        // Armored predator torso & jaw silhouette
        let body = [
            (hcx + sx * dir * 0.58, hcy - s * 0.06),
            (hcx + sx * dir * 0.14, hcy - s * 0.42),
            (hcx - sx * dir * 0.42, hcy - s * 0.26),
            (hcx - sx * dir * 0.42, hcy + s * 0.26),
            (hcx + sx * dir * 0.14, hcy + s * 0.42),
            (hcx + sx * dir * 0.52, hcy + s * 0.16),
        ];
        canvas.fill_poly_grad_hd(&body, body_hi, body_lo, Some(HD_OUTLINE));
        // Glowing predatory eye
        canvas.fill_rect_hd((hcx + sx * dir * 0.22 - 1.0) as i32, (hcy - s * 0.12) as i32, 3, 2, rgb(255, 246, 178));
        // Bioluminescent angler lure hanging ahead of jaws!
        let lx = hcx + sx * dir * 0.70;
        let ly = hcy - s * 0.28 + (t * 5.0 + phase).sin() * 1.2;
        canvas.aa_line_hd(hcx + sx * dir * 0.22, hcy - s * 0.34, lx, ly, rgb(186, 198, 218), 0.85);
        canvas.radial_glow_hd(lx as i32, ly as i32, (sx * 0.36) as i32, (s * 0.36) as i32, lure_col, 0.48);
        canvas.fill_circle_hd(lx as i32, ly as i32, 1, rgb(255, 254, 232));
    }

    /// Draws a glowing Bioluminescent Deep-Sea Jellyfish!
    fn draw_hd_jellyfish(canvas: &mut PixelCanvas, hcx: f32, hcy: f32, size: f32, col: Rgb, t: f32, phase: f32) {
        let s = size.clamp(3.0, 7.5);
        let pulse = 1.0 + 0.14 * (t * 3.4 + phase).sin();
        let rx = (s * 1.35 * pulse) as i32;
        let ry = (s * 0.72 / pulse) as i32;
        canvas.radial_glow_hd(hcx as i32, hcy as i32, rx * 2, ry * 2 + 2, col, 0.26);
        canvas.fill_sphere_hd(hcx as i32, hcy as i32, (ry as f32).max(1.5), col, rgb(252, 255, 255), scale_rgb(col, 0.5), None);
        // Trailing translucent glowing tentacles
        for k in -1..=1 {
            let tx = hcx + k as f32 * (s * 0.7);
            let sway = (t * 4.5 + phase + k as f32).sin() * 2.2;
            canvas.aa_line_hd(tx, hcy + ry as f32 * 0.6, tx + sway, hcy + s * 1.6, col, 0.62);
        }
    }

    /// Renders the right-hand Full Abyssal Ocean Cross-Section (Sunlit -> Twilight -> Midnight -> Hydrothermal Vents) + Telemetry!
    fn render_ocean_cross_section(&self, canvas: &mut PixelCanvas, x0: i32, y0: i32, w: i32, h: i32) {
        if w < 24 || h < 20 {
            return;
        }
        let gauge_h = 18.min(h / 3);
        let sec_h = (h - gauge_h - 2).max(12);
        let z1 = y0 + sec_h * 22 / 100; // Sunlit surface -> Twilight
        let z2 = y0 + sec_h * 50 / 100; // Twilight -> Midnight
        let z3 = y0 + sec_h * 78 / 100; // Midnight -> Hydrothermal Trench
        let sec_bot = y0 + sec_h;

        // 4 continuous ocean strata gradients!
        canvas.fill_rect_grad_v_hd(x0, y0, w, (z1 - y0).max(1), rgb(26, 128, 168), rgb(18, 72, 118));
        canvas.fill_rect_grad_v_hd(x0, z1, w, (z2 - z1).max(1), rgb(18, 72, 118), rgb(12, 34, 68));
        canvas.fill_rect_grad_v_hd(x0, z2, w, (z3 - z2).max(1), rgb(12, 34, 68), rgb(6, 14, 30));
        canvas.fill_rect_grad_v_hd(x0, z3, w, (sec_bot - z3).max(1), rgb(6, 14, 30), rgb(14, 10, 18));

        // Shimmering sunlit wave crest & slanting sunbeams in top zone!
        for wx in (x0 + 2)..(x0 + w - 2) {
            let wy = y0 + 2 + ((wx as f32 * 0.25 + self.t * 3.0).sin() * 1.0) as i32;
            canvas.set_hd(wx, wy, rgb(174, 242, 255));
        }
        for k in 0..3 {
            let rx = (x0 + 8 + k * (w / 3)) as f32;
            canvas.aa_line_hd(rx, (y0 + 2) as f32, rx + 7.0, (z1 + 3) as f32, rgb(146, 234, 248), 0.28);
        }

        // Glowing miniature hydrothermal vents on the abyssal seafloor!
        let v1 = x0 + w / 3;
        let v2 = x0 + (w * 2) / 3;
        for vx in [v1, v2] {
            let chimney = [
                ((vx - 4) as f32, sec_bot as f32),
                ((vx - 2) as f32, (sec_bot - 6) as f32),
                ((vx + 2) as f32, (sec_bot - 6) as f32),
                ((vx + 4) as f32, sec_bot as f32),
            ];
            canvas.fill_poly_grad_hd(&chimney, rgb(86, 62, 54), rgb(34, 24, 26), None);
            canvas.radial_glow_hd(vx, sec_bot - 7, 10, 6, rgb(246, 128, 56), 0.45);
            canvas.radial_glow_hd(vx, sec_bot - 10, 8, 5, rgb(88, 224, 246), 0.25);
        }

        // Subtle zone boundary lines + Russian depth zone labels
        for &(zy, lbl, col) in &[
            (y0 + 3, "0м СОЛНЦЕ", rgb(214, 248, 255)),
            (z1, "200м СУМЕРКИ", rgb(138, 198, 242)),
            (z2, "450м БЕЗДНА", rgb(118, 148, 206)),
            (z3, "600м ВЕНТЫ", rgb(246, 168, 92)),
        ] {
            canvas.fill_rect_alpha_hd(x0 + 2, zy, w - 4, 1, col, 0.24);
            canvas.put_text_clipped((x0 / 2 + 1) as usize, (zy / 2).max(2) as usize, (w / 2 - 2).max(6) as usize, lbl, col, None, false);
        }

        // Live glowing Submarine Depth Indicator Arrow on cross-section!
        let depth_frac = ((self.depth as f32 - 0.5) / 4.5).clamp(0.08, 0.92);
        let sub_y = y0 + (depth_frac * sec_h as f32) as i32;
        canvas.radial_glow_hd(x0 + w / 2, sub_y, 14, 5, self.th.gold, 0.40);
        canvas.fill_rect_hd(x0 + 2, sub_y, w - 4, 1, self.th.gold);
        canvas.fill_sphere_hd(x0 + w - 8, sub_y, 2.0, self.th.gold, rgb(255, 254, 232), self.th.accent2, Some(HD_OUTLINE));

        canvas.stroke_rect_hd(x0, y0, w, sec_h, rgb(64, 104, 134));

        // Bottom Telemetry Box: Pressure (ATM), O2, and Hull HD Gauges!
        let gy0 = sec_bot + 2;
        canvas.fill_rect_grad_v_hd(x0, gy0, w, gauge_h, rgb(14, 22, 34), rgb(9, 14, 24));
        canvas.stroke_rect_hd(x0, gy0, w, gauge_h, rgb(56, 86, 114));

        let bw = (w - 8).max(12);
        let bx = x0 + 4;
        // O2 bar
        let o2_col = if self.o2 < 25.0 { self.th.bad } else if self.o2 < 50.0 { self.th.warn } else { self.th.accent2 };
        draw_bar_hd(canvas, bx, gy0 + 4, bw, 2, self.o2 / 100.0, o2_col, self.th.good, rgb(18, 28, 40), None);
        // Hull bar
        let hp_frac = self.hp as f32 / self.max_hp.max(1) as f32;
        draw_bar_hd(canvas, bx, gy0 + 9, bw, 2, hp_frac, self.th.bad, self.th.good, rgb(24, 18, 22), None);
        // Pressure bar
        let pres_frac = (self.pressure_atm() as f32 / 80.0).clamp(0.1, 1.0);
        draw_bar_hd(canvas, bx, gy0 + 14, bw, 2, pres_frac, self.th.accent2, self.th.warn, rgb(20, 22, 34), None);

        let col_x = (x0 / 2 + 1) as usize;
        let cw = (w / 2 - 2).max(8) as usize;
        let r0 = (gy0 / 2) as usize;
        canvas.put_text_clipped(col_x, r0 + 1, cw, &format!("O2 {:>3.0}%", self.o2), o2_col, None, true);
        if r0 + 3 < canvas.h {
            canvas.put_text_clipped(col_x, r0 + 3, cw, &format!("БРОНЯ {}/{}", self.hp, self.max_hp), self.th.good, None, false);
        }
        if r0 + 6 < canvas.h {
            canvas.put_text_clipped(col_x, r0 + 6, cw, &format!("ДАВЛ {} АТМ", self.pressure_atm()), self.th.warn, None, false);
        }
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
            Phase::Upgrade => match key {
                Key::Left | Key::Up => {
                    self.upgrade_sel = (self.upgrade_sel + 2) % 3;
                    sfx.play(SfxKind::Select);
                }
                Key::Right | Key::Down => {
                    self.upgrade_sel = (self.upgrade_sel + 1) % 3;
                    sfx.play(SfxKind::Select);
                }
                Key::Digit(d) if (1..=3).contains(&d) => {
                    self.upgrade_sel = (d - 1) as usize;
                    sfx.play(SfxKind::Select);
                }
                Key::Space | Key::Enter => {
                    self.apply_salvage_upgrade(self.upgrade_sel, sfx);
                }
                _ => {}
            },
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
            self.vis_x += (self.px as f32 - self.vis_x) * (dt * 12.0).min(1.0);
            self.vis_y += (self.py as f32 - self.vis_y) * (dt * 12.0).min(1.0);
            self.cam_x += (self.vis_x - self.cam_x) * (dt * 7.0).min(1.0);
            self.cam_y += (self.vis_y - self.cam_y) * (dt * 7.0).min(1.0);
            return;
        }

        self.invuln_t = (self.invuln_t - dt).max(0.0);
        self.drill_flash = (self.drill_flash - dt).max(0.0);
        self.sonar_cd = (self.sonar_cd - dt).max(0.0);

        let lerp_v = (dt * 16.0).min(1.0);
        self.vis_x += (self.px as f32 - self.vis_x) * lerp_v;
        self.vis_y += (self.py as f32 - self.vis_y) * lerp_v;
        let lerp_c = (dt * 8.0).min(1.0);
        self.cam_x += (self.vis_x - self.cam_x) * lerp_c;
        self.cam_y += (self.vis_y - self.cam_y) * lerp_c;

        // O2 steady drain scaled by depth & upgrade
        let drain = (1.9 + (self.depth - 1) as f32 * 0.22) * self.o2_drain_mult;
        self.o2 = (self.o2 - drain * dt).max(0.0);
        if self.o2 <= 0.0 {
            self.phase = Phase::GameOver;
            self.cause_ru = format!("Закончился кислород на глубине {}м!", self.depth * 150);
            self.tip_ru = "Совет: собирай кристаллы (+9% O2), клады (+16% O2) и гейзеры (+38% O2)!".into();
            sfx.play(SfxKind::Crash);
            return;
        }

        self.flares.retain_mut(|f| {
            f.ttl -= dt;
            f.ttl > 0.0
        });

        // Expanding sonar sweep ring
        if self.sonar_active {
            let prev_r = self.sonar_r;
            self.sonar_r += dt * 11.5;
            let (ox, oy) = self.sonar_origin;
            for y in 0..MAP_H as i32 {
                for x in 0..MAP_W as i32 {
                    let d = (x as f32 - ox).hypot(y as f32 - oy);
                    if d >= prev_r - 0.5 && d <= self.sonar_r + 0.5 {
                        let i = Self::idx(x, y);
                        self.explored[i] = true;
                        if matches!(self.map[i], Tile::Crystal | Tile::Wreck | Tile::Hatch | Tile::O2Vent) {
                            self.sonar_ping[i] = 4.5;
                        }
                    }
                }
            }
            if self.sonar_r > 16.0 {
                self.sonar_active = false;
            }
        }
        for p in &mut self.sonar_ping {
            if *p > 0.0 {
                *p = (*p - dt).max(0.0);
            }
        }

        // Update deep-sea leviathans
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
                self.damage_player("Глубинный левиафан пробил обшивку батискафа!", sfx);
            }
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let stage = Stage::compute(canvas.w, canvas.h);
        let (vx0, vy0, vw, vh, side_opt) = self.viewport_hd(&stage);

        // Ocean zone atmospheric gradient across viewport!
        let (zone_top, zone_bot) = match self.depth {
            1 => (rgb(12, 46, 72), rgb(6, 20, 38)),
            2 => (rgb(10, 26, 52), rgb(5, 12, 26)),
            3 => (rgb(6, 12, 28), rgb(4, 7, 16)),
            _ => (rgb(6, 10, 22), rgb(16, 10, 16)),
        };
        canvas.clear_grad_v(zone_top, zone_bot);

        // On Depth 1 (Sunlit Reef), paint slanting volumetric turquoise god-rays from surface!
        if self.depth == 1 {
            for k in 0..5 {
                let bx = vx0 as f32 + (k as f32 + 0.4) * (vw as f32 / 5.0) + (self.t * 0.6 + k as f32).sin() * 10.0;
                canvas.aa_line_hd(bx, vy0 as f32, bx + 26.0, (vy0 + vh / 2) as f32, rgb(124, 224, 242), 0.18);
                canvas.aa_line_hd(bx + 3.0, vy0 as f32, bx + 32.0, (vy0 + vh / 2) as f32, rgb(124, 224, 242), 0.12);
            }
        }

        let (tw, th) = self.tile_hd_size(vw, vh);
        let scx = vx0 as f32 + vw as f32 * 0.5;
        let scy = vy0 as f32 + vh as f32 * 0.5;

        let half_x = (vw / (tw.max(1) * 2)) + 2;
        let half_y = (vh / (th.max(1) * 2)) + 2;
        let gx0 = (self.cam_x.floor() as i32 - half_x).max(0);
        let gx1 = (self.cam_x.ceil() as i32 + half_x).min(MAP_W as i32 - 1);
        let gy0 = (self.cam_y.floor() as i32 - half_y).max(0);
        let gy1 = (self.cam_y.ceil() as i32 + half_y).min(MAP_H as i32 - 1);

        let y_min = vy0;
        let y_max = vy0 + vh;
        let x_max = vx0 + vw;

        let light_reach = 7.4 * self.beam_mult;

        // 1. Zoomed-out 32-bit HD Cavern & Abyssal Trench Tiles!
        for gy in gy0..=gy1 {
            for gx in gx0..=gx1 {
                let sx = (scx + (gx as f32 - self.cam_x) * tw as f32).round() as i32;
                let sy = (scy + (gy as f32 - self.cam_y) * th as f32).round() as i32;
                if sy + th <= y_min || sy >= y_max || sx + tw <= vx0 || sx >= x_max {
                    continue;
                }

                let idx = Self::idx(gx, gy);
                let tile = self.map[idx];

                let dx = gx as f32 - self.vis_x;
                let dy = gy as f32 - self.vis_y;
                let dist = dx.hypot(dy);
                let mut light = if dist < 2.8 * self.beam_mult {
                    (1.0 - dist / (3.2 * self.beam_mult)).clamp(0.30, 0.96)
                } else {
                    0.0
                };
                if dist > 0.05 && dist < light_reach {
                    let dot = (dx / dist) * self.dir_x + (dy / dist) * self.dir_y;
                    if dot > 0.42 {
                        let cone = ((dot - 0.42) / 0.58).clamp(0.0, 1.0);
                        let falloff = (1.0 - dist / (light_reach + 0.2)).clamp(0.0, 1.0);
                        light = light.max(cone * falloff * 1.18);
                    }
                }
                for f in &self.flares {
                    let fd = (gx as f32 - f.gx).hypot(gy as f32 - f.gy);
                    if fd < 6.0 {
                        let fl = (1.0 - fd / 6.0) * (f.ttl.min(1.5) / 1.5);
                        light = light.max(fl * 1.08);
                    }
                }

                let ping = self.sonar_ping[idx];
                let seen = self.explored[idx];

                if !seen && light < 0.06 && ping <= 0.01 {
                    if ((gx * 7 + gy * 13) & 15) == 0 && sx + tw / 2 < x_max {
                        canvas.set_hd(sx + tw / 2, (sy + th / 2).clamp(y_min, (y_max - 1).max(y_min)), rgb(12, 24, 38));
                    }
                    continue;
                }

                let vis_k = if light > 0.05 {
                    (0.28 + light * 0.80).clamp(0.26, 1.12)
                } else {
                    0.26
                };

                let cx0 = sx.max(vx0);
                let cx1 = (sx + tw).min(x_max);
                let cy0 = sy.max(y_min);
                let cy1 = (sy + th).min(y_max);
                let draw_w = (cx1 - cx0).max(0);
                let draw_h = (cy1 - cy0).max(0);
                if draw_w == 0 || draw_h == 0 {
                    continue;
                }
                let tcx = sx + tw / 2;
                let tcy = sy + th / 2;

                match tile {
                    Tile::Water => {
                        let dark_w = match self.depth {
                            1 => rgb(14, 46, 72),
                            2 => rgb(10, 28, 52),
                            _ => rgb(7, 18, 34),
                        };
                        let lit_w = match self.depth {
                            1 => rgb(30, 96, 128),
                            2 => rgb(22, 66, 98),
                            _ => rgb(18, 54, 78),
                        };
                        let base = lerp_rgb(dark_w, lit_w, (light * 0.85).clamp(0.0, 1.0));
                        canvas.fill_rect_hd(cx0, cy0, draw_w, draw_h, base);
                        if light > 0.25 {
                            fill_tiled_hd(canvas, cx0, cy0, draw_w, draw_h, TileId::AbyssalCave, false, gx * 8, gy * 8, vis_k * 0.72, 0.24);
                        }
                        // Gentle floating bioluminescent plankton
                        if ((gx * 11 + gy * 17) % 6 == 0) && tcx < x_max {
                            let by = sy + ((self.t * 3.0 + gx as f32) as i32).rem_euclid(th.max(1));
                            if by >= y_min && by < y_max {
                                canvas.set_hd(tcx, by, scale_rgb(rgb(104, 212, 236), vis_k * 0.8));
                            }
                        }
                    }
                    Tile::Rock => {
                        let top_c = scale_rgb(rgb(72, 92, 112), vis_k);
                        let bot_c = scale_rgb(rgb(36, 48, 62), vis_k);
                        canvas.fill_rect_grad_v_hd(cx0, cy0, draw_w, draw_h, top_c, bot_c);
                        fill_tiled_hd(canvas, cx0, cy0, draw_w, draw_h, TileId::AbyssalCave, true, gx * 6, gy * 6, vis_k, 0.72);
                        if sy >= y_min && sy < y_max {
                            canvas.fill_rect_hd(cx0, sy, draw_w, 1, scale_rgb(rgb(104, 126, 146), vis_k));
                        }
                        if sy + th - 1 >= y_min && sy + th - 1 < y_max {
                            canvas.fill_rect_hd(cx0, sy + th - 1, draw_w, 1, HD_OUTLINE);
                        }
                    }
                    Tile::Bedrock => {
                        let base = scale_rgb(rgb(24, 30, 44), vis_k);
                        let edge = scale_rgb(rgb(52, 66, 88), vis_k);
                        canvas.fill_rect_hd(cx0, cy0, draw_w, draw_h, base);
                        if sx >= vx0 && sx + tw <= x_max && sy >= y_min && sy + th <= y_max {
                            canvas.stroke_rect_hd(sx, sy, tw, th, edge);
                        }
                    }
                    Tile::Crystal => {
                        canvas.fill_rect_hd(cx0, cy0, draw_w, draw_h, scale_rgb(rgb(32, 50, 58), vis_k));
                        if tcx >= vx0 + 3 && tcx < x_max - 3 && tcy >= y_min + 2 && tcy < y_max - 2 {
                            draw_hd_icon(canvas, tcx, tcy, (th as f32 * 0.44).clamp(3.0, 5.5), "emerald", self.t);
                        }
                    }
                    Tile::Wreck => {
                        // Sunken Treasure Wreck with timber hull ribs + gleaming HD gold chest!
                        canvas.fill_rect_hd(cx0, cy0, draw_w, draw_h, scale_rgb(rgb(16, 36, 54), vis_k.max(0.45)));
                        if tcx >= vx0 + 4 && tcx < x_max - 4 && tcy >= y_min + 2 && tcy < y_max - 2 {
                            let plank = [
                                ((tcx - tw / 2 + 2) as f32, (tcy + th / 3) as f32),
                                ((tcx - tw / 4) as f32, (tcy - th / 4) as f32),
                                ((tcx + tw / 2 - 2) as f32, (tcy + th / 4) as f32),
                            ];
                            canvas.fill_poly_grad_hd(&plank, scale_rgb(rgb(118, 82, 52), vis_k.max(0.5)), rgb(48, 32, 24), Some(HD_OUTLINE));
                            canvas.radial_glow_hd(tcx, tcy, tw / 2 + 2, th / 2 + 1, rgb(246, 206, 92), 0.34);
                            draw_hd_icon(canvas, tcx, tcy, (th as f32 * 0.42).clamp(3.0, 5.0), "chest", self.t);
                        }
                    }
                    Tile::Methane => {
                        let base = lerp_rgb(rgb(18, 34, 36), rgb(82, 102, 46), (0.35 + light * 0.55).clamp(0.0, 0.9));
                        canvas.fill_rect_hd(cx0, cy0, draw_w, draw_h, base);
                        let sw = ((self.t * 4.0 + (gx + gy) as f32).sin() * (tw as f32 * 0.16)) as i32;
                        let r = (th / 3).max(2);
                        if tcx + sw >= vx0 + r * 2 && tcx + sw < x_max - r * 2 && tcy >= y_min + r && tcy < y_max - r {
                            canvas.fill_circle_hd(tcx + sw, tcy, r, scale_rgb(rgb(188, 178, 72), vis_k.max(0.45)));
                        }
                    }
                    Tile::O2Vent => {
                        // Glowing Hydrothermal Chimney Vent!
                        canvas.fill_rect_hd(cx0, cy0, draw_w, draw_h, scale_rgb(rgb(14, 38, 60), vis_k.max(0.5)));
                        if tcx >= vx0 + 4 && tcx < x_max - 4 && tcy >= y_min + 2 && tcy < y_max - 2 {
                            let chim = [
                                ((tcx - tw / 3) as f32, (sy + th - 1).min(y_max - 1) as f32),
                                ((tcx - tw / 6) as f32, tcy as f32),
                                ((tcx + tw / 6) as f32, tcy as f32),
                                ((tcx + tw / 3) as f32, (sy + th - 1).min(y_max - 1) as f32),
                            ];
                            canvas.fill_poly_grad_hd(&chim, rgb(104, 82, 70), rgb(44, 34, 34), Some(HD_OUTLINE));
                            canvas.radial_glow_hd(tcx, tcy - 1, tw / 2 + 2, th / 2 + 1, rgb(104, 224, 250), 0.38);
                            let bub_y = (tcy - ((self.t * 6.0) as i32 % (th / 2).max(2))).max(y_min);
                            canvas.fill_circle_hd(tcx, bub_y, 1, rgb(224, 250, 255));
                        }
                    }
                    Tile::Hatch => {
                        let rim = scale_rgb(rgb(212, 172, 78), vis_k.max(0.7));
                        canvas.fill_rect_hd(cx0, cy0, draw_w, draw_h, rim);
                        if tcx >= vx0 + 4 && tcx < x_max - 4 && tcy >= y_min + 2 && tcy < y_max - 2 {
                            canvas.radial_glow_hd(tcx, tcy, tw * 6 / 10, th * 6 / 10, self.th.gold, 0.36);
                            canvas.fill_ellipse_hd(tcx, tcy, (tw * 38 / 100).max(2), (th * 38 / 100).max(2), rgb(28, 86, 118));
                            canvas.stroke_ellipse_hd(tcx, tcy, (tw * 42 / 100).max(2), (th * 42 / 100).max(2), rgb(252, 226, 128));
                        }
                    }
                }

                // Glowing Sonar Echo Blip Ring (reveals treasures/crystals/vents/hatch even in pitch dark!)
                if ping > 0.05 && tcx >= vx0 + 4 && tcx < x_max - 4 && tcy >= y_min + 2 && tcy < y_max - 2 {
                    let pcol = match tile {
                        Tile::Hatch | Tile::Wreck => rgb(252, 218, 108),
                        Tile::Crystal => rgb(98, 242, 172),
                        _ => rgb(110, 218, 248),
                    };
                    canvas.radial_glow_hd(tcx, tcy, tw / 2 + 2, th / 2 + 1, pcol, 0.30);
                    canvas.stroke_ellipse_hd(tcx, tcy, tw / 2, th / 2, pcol);
                }
            }
        }

        // 2. Ambient Bioluminescent Jellyfish drifting in explored/lit caverns!
        for jf in &self.jellies {
            let jx_g = jf.gx + (self.t * 0.5 + jf.phase).sin() * 0.45;
            let jy_g = jf.gy + (self.t * 0.7 + jf.phase).cos() * 0.35;
            let dist = (jx_g - self.vis_x).hypot(jy_g - self.vis_y);
            if dist > 10.5 {
                continue;
            }
            let (hx, hy) = self.tile_to_hd(&stage, jx_g, jy_g);
            if hx >= (vx0 + 6) as f32 && hx < (x_max - 6) as f32 && hy >= (y_min + 4) as f32 && hy < (y_max - 4) as f32 {
                Self::draw_hd_jellyfish(canvas, hx, hy, (th as f32 * 0.52).clamp(3.2, 5.5), jf.col, self.t, jf.phase);
            }
        }

        // 3. Expanding Double-Ring HD Sonar Ping Sweep!
        if self.sonar_active {
            let (ox, oy) = self.tile_to_hd(&stage, self.sonar_origin.0 + 0.5, self.sonar_origin.1 + 0.5);
            let rx = (self.sonar_r * tw as f32).round() as i32;
            let ry = (self.sonar_r * th as f32).round() as i32;
            let steps = ((rx + ry) * 3).clamp(48, 360);
            for i in 0..steps {
                let a = (i as f32 / steps as f32) * std::f32::consts::TAU;
                let px = ox as i32 + (a.cos() * rx as f32).round() as i32;
                let py = oy as i32 + (a.sin() * ry as f32).round() as i32;
                if px >= vx0 && px < x_max && py >= y_min && py < y_max {
                    canvas.set_hd(px, py, rgb(146, 242, 255));
                    canvas.blend_hd(px, py + 1, rgb(76, 186, 224), 0.5);
                }
            }
        }

        // 4. Active Glowing Underwater Flares
        for f in &self.flares {
            let (fx, fy) = self.tile_to_hd(&stage, f.gx + 0.5, f.gy + 0.5);
            if fx >= (vx0 + 4) as f32 && fx < (x_max - 4) as f32 && fy >= (y_min + 2) as f32 && fy < (y_max - 2) as f32 {
                canvas.radial_glow_hd(fx as i32, fy as i32, tw + 6, th + 3, rgb(252, 186, 86), 0.44);
                canvas.fill_sphere_hd(fx as i32, fy as i32, 2.0, rgb(255, 244, 188), rgb(255, 255, 255), rgb(238, 128, 62), None);
            }
        }

        // 5. 32-bit HD Deep-Sea Leviathans (`Horror`)!
        let lev_size = (th as f32 * 0.92).clamp(5.5, 10.5);
        for h in &self.horrors {
            let dist = (h.vis_x - self.vis_x).hypot(h.vis_y - self.vis_y);
            let near_flare = self.flares.iter().any(|f| (h.vis_x - f.gx).hypot(h.vis_y - f.gy) < 6.0);
            let sonar_hit = self.sonar_active
                && ((h.vis_x - self.sonar_origin.0).hypot(h.vis_y - self.sonar_origin.1) - self.sonar_r).abs() < 2.6;
            if dist > light_reach && !near_flare && !sonar_hit {
                continue;
            }
            let (hx, hy) = self.tile_to_hd(&stage, h.vis_x + 0.5, h.vis_y + 0.5);
            if hx < (vx0 + 6) as f32 || hx >= (x_max - 6) as f32 || hy < (y_min + 3) as f32 || hy >= (y_max - 3) as f32 {
                continue;
            }
            Self::draw_hd_leviathan(canvas, hx, hy, lev_size, h.facing_left, h.stun_t > 0.0, self.t, h.phase);
            if h.telegraph > 0.25 && h.stun_t <= 0.0 {
                draw_telegraph(canvas, &self.th, (hx as i32 / 2).max(1) as usize, ((hy as i32 - th / 2 - 2).max(y_min) / 2) as usize, h.telegraph);
            }
        }

        // 6. 32-BIT HD TITANIUM/BRASS SUBMARINE (`draw_hd_submarine` + volumetric headlight cone + spinning propeller)!
        let (sub_hx, sub_hy) = self.tile_to_hd(&stage, self.vis_x + 0.5, self.vis_y + 0.5);
        let sub_size = (th as f32 * 1.15).clamp(7.5, 13.0);
        let beam_len = (tw as f32 * 3.8 * self.beam_mult).clamp(24.0, 96.0);
        draw_hd_submarine(canvas, sub_hx, sub_hy, sub_size, !self.facing_left, self.t, beam_len);
        if self.invuln_t > 0.0 && ((self.t * 14.0) as i32 % 2 == 0) {
            canvas.radial_glow_hd(sub_hx as i32, sub_hy as i32, (sub_size * 2.2) as i32, (sub_size * 1.2) as i32, self.th.bad, 0.45);
        } else if self.drill_flash > 0.0 {
            let dir = if self.facing_left { -1.0 } else { 1.0 };
            canvas.radial_glow_hd((sub_hx + dir * sub_size * 1.4) as i32, sub_hy as i32, 10, 6, self.th.gold, 0.55);
        }

        // 7. RIGHT-HAND FULL ABYSSAL OCEAN CROSS-SECTION & GAUGES PANEL!
        if let Some((sx0, sy0, sw, sh)) = side_opt {
            self.render_ocean_cross_section(canvas, sx0, sy0, sw, sh);
        } else {
            // Compact top-left O2 bar on narrow 80-col terminals
            let bar_w = (vw / 4).clamp(24, 60);
            let o2_col = if self.o2 < 25.0 { self.th.bad } else if self.o2 < 50.0 { self.th.warn } else { self.th.accent2 };
            draw_bar_hd(canvas, 4, stage.hd_y0 + 1, bar_w, 3, self.o2 / 100.0, o2_col, self.th.good, rgb(16, 26, 38), None);
            canvas.put_text((bar_w / 2 + 4) as usize, stage.top_row, &format!("O2 {:>3.0}% · {} АТМ", self.o2, self.pressure_atm()), o2_col, None, true);
        }

        // Subtle zone badge top-left of ocean viewport
        canvas.put_pill(
            2,
            stage.top_row,
            &format!(" {} · {}м · {} АТМ ", self.zone_name(), self.depth * 150, self.pressure_atm()),
            self.th.bg,
            self.th.accent2,
            true,
        );

        self.particles.render(canvas);
        self.popups.render(canvas);

        // Top stats + live banner
        let stats = [
            ("ГЛУБИНА", format!("{}м", self.depth * 150), self.th.accent2),
            ("КРИСТ.", format!("{}/{}", self.crystals_got, self.crystals_total), self.th.good),
            ("ФАКЕЛЫ", format!("{}", self.flares_left), self.th.warn),
            ("СЧЁТ", fmt_num(self.score), self.th.gold),
        ];
        draw_top_stats(canvas, &self.th, "DEPTH://000", &stats, Some((self.hp, self.max_hp)));
        draw_turn_banner(
            canvas,
            &self.th,
            1,
            &self.status_ru,
            if self.o2 < 25.0 { self.th.bad } else { self.th.accent },
        );

        if self.phase == Phase::Upgrade {
            // 3-card Salvage Upgrade Dock Modal!
            let mw = canvas.w.saturating_sub(8).clamp(54, 108);
            let mh = 13usize.min(canvas.h.saturating_sub(6));
            let x0 = (canvas.w.saturating_sub(mw)) / 2;
            let y0 = ((canvas.h.saturating_sub(mh)) / 2).max(2);
            let bg = lerp_rgb(self.th.bg, self.th.panel, 0.95);
            canvas.draw_panel(x0, y0, mw, mh, bg, self.th.accent2, Some(("ДОК СПАСАТЕЛЯ · АПГРЕЙД БАТИСКАФА", self.th.gold)), true);

            let gap = 2usize;
            let inner = mw.saturating_sub(6);
            let cw = ((inner.saturating_sub(gap * 2)) / 3).max(14);
            let ch = mh.saturating_sub(5).max(5);
            for (i, up) in self.upgrade_choices.iter().enumerate() {
                let cx = x0 + 3 + i * (cw + gap);
                let cy = y0 + 2;
                let active = i == self.upgrade_sel;
                let cbg = if active { lerp_rgb(self.th.panel, up.accent, 0.18) } else { self.th.bg2 };
                if active {
                    canvas.draw_focus_panel(cx, cy, cw, ch, cbg, up.accent);
                } else {
                    canvas.draw_panel(cx, cy, cw, ch, cbg, self.th.border, None, false);
                }
                canvas.put_pill(cx + 2, cy + 1, &format!("{}", i + 1), self.th.bg, up.accent, true);
                canvas.put_text_clipped(cx + 6, cy + 1, cw.saturating_sub(8), up.title, self.th.text, Some(cbg), true);
                let lines = wrap_text(up.desc, cw.saturating_sub(4));
                for (li, line) in lines.iter().take(ch.saturating_sub(3)).enumerate() {
                    canvas.put_text_clipped(cx + 2, cy + 3 + li, cw.saturating_sub(4), line, self.th.muted, Some(cbg), false);
                }
            }
            canvas.put_text_centered(
                x0 + 2,
                mw - 4,
                y0 + mh - 2,
                "Выбери улучшение [1-3 / ←→] и нажми [Space / Enter] для погружения!",
                self.th.gold,
                Some(bg),
                true,
            );
            let btns = [
                ActionBtn::normal("←→ / 1-3", "Выбрать модуль", self.th.accent2),
                ActionBtn::primary("Space", "Установить и нырнуть!", self.th.good),
            ];
            draw_action_buttons(canvas, &self.th, &btns);
        } else {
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
        }

        if self.phase == Phase::Start {
            let pulse = 0.5 + 0.5 * (self.t * 4.0).sin();
            draw_here_marker(
                canvas,
                &self.th,
                (sub_hx as i32 / 2).clamp(4, (canvas.w as i32 - 4).max(4)) as usize,
                ((sub_hy as i32 - th - 2).max(6) / 2) as usize,
                "БАТИСКАФ",
                pulse,
            );
            draw_start_card(
                canvas,
                &self.th,
                "DEPTH://000",
                "Погружайся в бездну от солнечных рифов до термальных вентов, добывай клады и кристаллы!",
                &[
                    ("◆", rgb(98, 232, 168), "Изумруды (+O2) и Затонувшие обломки (+клад и +факел)"),
                    ("◎", rgb(246, 214, 112), "Шлюз спуска: апгрейд батискафа и новая глубина!"),
                    ("●", rgb(216, 82, 98), "Левиафаны и метан: оглушай факелом [Space], сканируй [X]"),
                ],
                &[
                    ("←→↑↓ / WASD", "Плыть и бурить скальную породу"),
                    ("Space", "Бросить факел (свет, жжёт метан, оглушает левиафанов)"),
                    ("X / C", "Сонар — подсвечивает кристаллы, клады и шлюз за стеной"),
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
                    "Глубина: {}м  ·  Кладов: {}  ·  Счёт: {}  ·  Рекорд: {}",
                    self.depth * 150,
                    self.wrecks_got,
                    fmt_num(self.score),
                    fmt_num(self.best)
                ),
                false,
                Some((sub_hx as i32 / 2, sub_hy as i32)),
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
                    "• Справа показан разрез океана от солнечной зоны до термальных источников + датчики.",
                    "• [X] Сонар запускает акустическую волну и подсвечивает кристаллы, клады и шлюз.",
                    "• [Space] Факел освещает пещеру, сжигает метан и оглушает левиафанов!",
                    "• Оглушённого левиафана можно протаранить за +200 очков.",
                    "• Доплыви до золотого шлюза, чтобы выбрать апгрейд и нырнуть ещё глубже!",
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
