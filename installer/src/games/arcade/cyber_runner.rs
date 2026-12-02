//! Game 1: Cyber Runner — 32/64-Bit HD zoomed-out cyberpunk highway runner across
//! 3 shifting megacity biomes (every 500m), wet reflective highway deck, articulated HD runner
//! with 5-segment scarf, Shield & Magnet power-ups, 3D faceted laser spikes, plasma shatter walls,
//! hunter drones, and a multi-turret 32-bit HD Interceptor Boss with weakpoint core!

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::hd::{draw_hd_drone, draw_hd_megacity, draw_hd_runner, RunnerPose, HD_OUTLINE};
use crate::engine::sprite::PopupManager;
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_here_marker, draw_start_card,
    draw_telegraph, draw_top_stats, fmt_num, ActionBtn,
};
use crate::engine::{rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::arcade::{
    draw_bar_hd, draw_dashed_line_hd, shake_offset_hd, DeathInfo, Phase, Stage, WorldParticles,
};
use crate::term::Key;

const GROUND_Y: f32 = 84.0;
const PLAYER_X: f32 = 52.0;
const GRAVITY: f32 = 250.0;
const JUMP_VY: f32 = -88.0;
const DBL_JUMP_VY: f32 = -80.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ObsKind {
    Spike,
    Drone,
    Wall,
}

struct Obstacle {
    kind: ObsKind,
    x: f32,
    y: f32, // center y (Drone) or bottom y (Spike/Wall)
    base_y: f32,
    phase: f32,
    alive: bool,
}

struct Platform {
    x: f32,
    y: f32,
    w: f32,
}

struct Coin {
    x: f32,
    y: f32,
    taken: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PowerKind {
    Shield,
    Magnet,
}

struct PowerUp {
    kind: PowerKind,
    x: f32,
    y: f32,
    taken: bool,
}

struct BossMissile {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    reflected: bool,
}

struct Boss {
    active: bool,
    x: f32,
    y: f32,
    target_y: f32,
    hp: i32,
    max_hp: i32,
    timer: f32,
    telegraph: f32,
    fire_cd: f32,
    aim_y: f32,
    turret_idx: usize,
    flash: f32,
}

pub struct CyberRunner {
    w: usize,
    h: usize,
    world_w: f32,
    theme: Theme,
    rng: Rng,
    phase: Phase,
    show_help: bool,

    // Player physics & buffs
    py: f32, // feet Y
    vy: f32,
    run_phase: f32,
    jumps_left: u8,
    coyote_t: f32,
    jump_buf_t: f32,
    slide_t: f32,
    dash_t: f32,
    dash_cd: f32,
    hp: i32,
    shield: bool,
    magnet_t: f32,
    invuln_t: f32,
    hit_flash: f32,

    // World & progression
    t: f32,
    scroll: f32,
    dist_m: f32,
    last_biome: usize,
    speed: f32,
    score: i64,
    best: i64,
    combo: i32,
    combo_t: f32,
    ever_played: bool,
    hitstop: f32,
    shake: f32,
    spawn_cd: f32,
    power_cd: f32,
    next_boss_m: f32,

    obstacles: Vec<Obstacle>,
    platforms: Vec<Platform>,
    coins: Vec<Coin>,
    powerups: Vec<PowerUp>,
    boss: Boss,
    missiles: Vec<BossMissile>,
    particles: WorldParticles,
    popups: PopupManager,
    death: DeathInfo,
}

impl CyberRunner {
    pub fn new(w: usize, h: usize) -> Self {
        let world_w = Stage::world_w_for(w, h);
        let mut g = Self {
            w: w.max(40),
            h: h.max(16),
            world_w,
            theme: THEMES[2],
            rng: Rng::from_time(),
            phase: Phase::Start,
            show_help: false,
            py: GROUND_Y,
            vy: 0.0,
            run_phase: 0.0,
            jumps_left: 2,
            coyote_t: 0.0,
            jump_buf_t: 0.0,
            slide_t: 0.0,
            dash_t: 0.0,
            dash_cd: 0.0,
            hp: 3,
            shield: false,
            magnet_t: 0.0,
            invuln_t: 0.0,
            hit_flash: 0.0,
            t: 0.0,
            scroll: 0.0,
            dist_m: 0.0,
            last_biome: 0,
            speed: 108.0,
            score: 0,
            best: 0,
            combo: 0,
            combo_t: 0.0,
            ever_played: false,
            hitstop: 0.0,
            shake: 0.0,
            spawn_cd: 0.9,
            power_cd: 6.5,
            next_boss_m: 480.0,
            obstacles: Vec::new(),
            platforms: Vec::new(),
            coins: Vec::new(),
            powerups: Vec::new(),
            boss: Boss {
                active: false,
                x: world_w + 50.0,
                y: 34.0,
                target_y: 34.0,
                hp: 5,
                max_hp: 5,
                timer: 0.0,
                telegraph: 0.0,
                fire_cd: 1.5,
                aim_y: GROUND_Y - 11.0,
                turret_idx: 0,
                flash: 0.0,
            },
            missiles: Vec::new(),
            particles: WorldParticles::new(),
            popups: PopupManager::new(),
            death: DeathInfo::none(),
        };
        g.seed_initial_scene();
        g
    }

    fn biome_idx(&self) -> usize {
        ((self.dist_m / 500.0) as usize) % 3
    }

    fn biome_name(b: usize) -> &'static str {
        match b % 3 {
            1 => "ОРБИТАЛЬНЫЕ СУМЕРКИ",
            2 => "БАГРОВЫЙ ЗАКАТ",
            _ => "НЕОНОВАЯ НОЧЬ",
        }
    }

    fn seed_initial_scene(&mut self) {
        self.obstacles.clear();
        self.platforms.clear();
        self.coins.clear();
        self.powerups.clear();
        self.missiles.clear();
        self.particles.clear();
        self.popups.clear();

        let w = self.world_w;
        // Scenic zoomed-out highway preview with coins, spike, platform, magnet orb, drone & wall!
        for i in 0..5 {
            self.coins.push(Coin {
                x: PLAYER_X + 52.0 + i as f32 * 11.0,
                y: GROUND_Y - 13.0 - (6.5 - (i as f32 - 2.0).abs() * 2.6),
                taken: false,
            });
        }
        self.obstacles.push(Obstacle {
            kind: ObsKind::Spike,
            x: PLAYER_X + 124.0,
            y: GROUND_Y,
            base_y: GROUND_Y,
            phase: 0.0,
            alive: true,
        });
        let px = w * 0.54;
        self.platforms.push(Platform {
            x: px,
            y: 56.0,
            w: 54.0,
        });
        for i in 0..4 {
            self.coins.push(Coin {
                x: px + 8.0 + i as f32 * 11.5,
                y: 47.0,
                taken: false,
            });
        }
        self.powerups.push(PowerUp {
            kind: PowerKind::Shield,
            x: px + 28.0,
            y: 38.0,
            taken: false,
        });
        self.obstacles.push(Obstacle {
            kind: ObsKind::Drone,
            x: w * 0.78,
            y: GROUND_Y - 17.0,
            base_y: GROUND_Y - 17.0,
            phase: 0.5,
            alive: true,
        });
        self.obstacles.push(Obstacle {
            kind: ObsKind::Wall,
            x: w * 0.94,
            y: GROUND_Y,
            base_y: GROUND_Y,
            phase: 0.0,
            alive: true,
        });
    }

    fn reset_run(&mut self) {
        self.phase = Phase::Playing;
        self.ever_played = true;
        self.show_help = false;
        self.py = GROUND_Y;
        self.vy = 0.0;
        self.run_phase = 0.0;
        self.jumps_left = 2;
        self.coyote_t = 0.0;
        self.jump_buf_t = 0.0;
        self.slide_t = 0.0;
        self.dash_t = 0.0;
        self.dash_cd = 0.0;
        self.hp = 3;
        self.shield = false;
        self.magnet_t = 0.0;
        self.invuln_t = 0.0;
        self.hit_flash = 0.0;
        self.dist_m = 0.0;
        self.last_biome = 0;
        self.speed = 112.0;
        self.score = 0;
        self.combo = 0;
        self.combo_t = 0.0;
        self.hitstop = 0.0;
        self.shake = 0.0;
        self.spawn_cd = 1.05;
        self.power_cd = 7.5;
        self.next_boss_m = 450.0;
        self.boss.active = false;
        self.death = DeathInfo::none();
        self.seed_initial_scene();
    }

    fn stage_now(&self) -> Stage {
        Stage::from_dims(self.w, self.h, self.world_w)
    }

    fn push_popup_world(&mut self, wx: f32, wy: f32, text: impl Into<String>, fg: Rgb, bg: Rgb) {
        let st = self.stage_now();
        self.popups
            .push(st.cell_x(wx) as f32, st.cell_y(wy) as f32, text, fg, bg);
    }

    fn try_jump(&mut self, sfx: &mut Sfx) {
        if self.coyote_t > 0.0 || self.jumps_left == 2 {
            self.vy = JUMP_VY;
            self.jumps_left = 1;
            self.coyote_t = 0.0;
            self.slide_t = 0.0;
            sfx.play(SfxKind::Jump);
            self.particles.directional(
                &mut self.rng,
                PLAYER_X,
                self.py,
                10,
                std::f32::consts::FRAC_PI_2,
                0.7,
                32.0,
                rgb(104, 218, 246),
                rgb(246, 204, 96),
                50.0,
            );
        } else if self.jumps_left == 1 {
            self.vy = DBL_JUMP_VY;
            self.jumps_left = 0;
            self.slide_t = 0.0;
            sfx.play(SfxKind::Boost);
            self.particles.burst(
                &mut self.rng,
                PLAYER_X,
                self.py - 2.0,
                14,
                42.0,
                rgb(112, 224, 250),
                rgb(252, 224, 118),
                35.0,
            );
            self.push_popup_world(
                PLAYER_X,
                self.py - 20.0,
                "×2 ПРЫЖОК!",
                self.theme.bg,
                rgb(104, 218, 246),
            );
        } else {
            self.jump_buf_t = 0.14;
        }
    }

    fn try_dash(&mut self, sfx: &mut Sfx) {
        if self.dash_cd > 0.0 || self.dash_t > 0.0 {
            return;
        }
        self.dash_t = 0.30;
        self.dash_cd = 1.00;
        self.slide_t = 0.0;
        self.vy = self.vy.min(0.0) * 0.22;
        sfx.play(SfxKind::Boost);
        self.particles.directional(
            &mut self.rng,
            PLAYER_X - 5.0,
            self.py - 9.0,
            18,
            std::f32::consts::PI,
            0.35,
            78.0,
            rgb(244, 248, 252),
            rgb(96, 218, 246),
            0.0,
        );
    }

    fn take_damage(&mut self, cause: &str, tip: &str, spot: (f32, f32), sfx: &mut Sfx) {
        if self.invuln_t > 0.0 || self.phase != Phase::Playing {
            return;
        }
        if self.shield {
            self.shield = false;
            self.invuln_t = 1.1;
            self.shake = 0.6;
            sfx.play(SfxKind::Deflect);
            self.particles.burst(
                &mut self.rng,
                PLAYER_X,
                self.py - 9.0,
                22,
                64.0,
                rgb(96, 226, 174),
                rgb(104, 224, 252),
                15.0,
            );
            self.push_popup_world(
                PLAYER_X,
                self.py - 22.0,
                "ЩИТ ПОГЛОТИЛ УДАР!",
                self.theme.bg,
                self.theme.good,
            );
            return;
        }
        self.hp -= 1;
        self.combo = 0;
        self.invuln_t = 1.4;
        self.hit_flash = 0.16;
        self.hitstop = 0.055;
        self.shake = 1.0;
        self.particles.burst(
            &mut self.rng,
            PLAYER_X,
            self.py - 9.0,
            22,
            60.0,
            rgb(236, 92, 108),
            rgb(246, 206, 104),
            65.0,
        );
        if self.hp <= 0 {
            self.phase = Phase::GameOver;
            self.best = self.best.max(self.score);
            self.death = DeathInfo {
                cause: cause.to_string(),
                tip: tip.to_string(),
                spot: Some(spot),
            };
            sfx.play(SfxKind::Crash);
        } else {
            sfx.play(SfxKind::Hit);
            self.push_popup_world(
                PLAYER_X,
                self.py - 22.0,
                "-1 ♥ НЕУЯЗВИМОСТЬ",
                self.theme.bg,
                self.theme.bad,
            );
        }
    }

    fn spawn_pattern(&mut self) {
        let sx = self.world_w + 22.0;
        let roll = self.rng.range_usize(0, 100);
        if roll < 26 {
            // Faceted laser spike + coin jump arc
            self.obstacles.push(Obstacle {
                kind: ObsKind::Spike,
                x: sx,
                y: GROUND_Y,
                base_y: GROUND_Y,
                phase: 0.0,
                alive: true,
            });
            for i in 0..5 {
                let t = (i as f32 - 2.0) / 2.0;
                self.coins.push(Coin {
                    x: sx + (i as f32 - 2.0) * 10.5,
                    y: GROUND_Y - 25.0 + t * t * 11.0,
                    taken: false,
                });
            }
            self.spawn_cd = self.rng.range_f32(0.95, 1.32);
        } else if roll < 50 {
            // Hovering Hunter Drone — slide under or dash through!
            self.obstacles.push(Obstacle {
                kind: ObsKind::Drone,
                x: sx,
                y: GROUND_Y - 17.5,
                base_y: GROUND_Y - 17.5,
                phase: self.rng.range_f32(0.0, 6.2),
                alive: true,
            });
            for i in 0..3 {
                self.coins.push(Coin {
                    x: sx + (i as f32 - 1.0) * 10.0,
                    y: GROUND_Y - 6.0,
                    taken: false,
                });
            }
            self.spawn_cd = self.rng.range_f32(0.95, 1.30);
        } else if roll < 73 {
            // Tall Plasma Shatter Wall — smash with Plasma-Dash [→]!
            self.obstacles.push(Obstacle {
                kind: ObsKind::Wall,
                x: sx,
                y: GROUND_Y,
                base_y: GROUND_Y,
                phase: 0.0,
                alive: true,
            });
            for i in 0..3 {
                self.coins.push(Coin {
                    x: sx + 18.0 + i as f32 * 10.0,
                    y: GROUND_Y - 12.0,
                    taken: false,
                });
            }
            self.spawn_cd = self.rng.range_f32(1.10, 1.50);
        } else {
            // Elevated Sky Catwalk + Spike underneath + Coins (and occasional PowerUp!)
            let plat_y = if self.rng.f32() < 0.55 { 55.0 } else { 44.0 };
            let plat_w = self.rng.range_f32(52.0, 74.0);
            self.platforms.push(Platform {
                x: sx,
                y: plat_y,
                w: plat_w,
            });
            for i in 0..4 {
                self.coins.push(Coin {
                    x: sx + 10.0 + i as f32 * 11.5,
                    y: plat_y - 9.0,
                    taken: false,
                });
            }
            self.obstacles.push(Obstacle {
                kind: ObsKind::Spike,
                x: sx + plat_w * 0.5,
                y: GROUND_Y,
                base_y: GROUND_Y,
                phase: 0.0,
                alive: true,
            });
            self.spawn_cd = self.rng.range_f32(1.25, 1.65);
        }
    }

    fn trigger_boss(&mut self) {
        self.boss = Boss {
            active: true,
            x: self.world_w + 48.0,
            y: 30.0,
            target_y: 36.0,
            hp: 5,
            max_hp: 5,
            timer: 16.0,
            telegraph: 0.0,
            fire_cd: 1.35,
            aim_y: GROUND_Y - 12.0,
            turret_idx: 0,
            flash: 0.0,
        };
        self.push_popup_world(
            self.world_w * 0.52,
            24.0,
            "⚠ БОСС-ПЕРЕХВАТЧИК! ОТБИВАЙ РАКЕТЫ [→]!",
            self.theme.bg,
            self.theme.warn,
        );
    }

    fn player_hitbox(&self) -> (f32, f32, f32, f32) {
        let h = if self.slide_t > 0.0 { 9.0 } else { 17.5 };
        let w = if self.dash_t > 0.0 { 16.0 } else { 11.0 };
        (PLAYER_X - w * 0.5, self.py - h, PLAYER_X + w * 0.5, self.py)
    }

    /// Renders a 3D faceted ruby-crimson laser spike pyramid in native HD space.
    fn draw_hd_spike(&self, canvas: &mut PixelCanvas, hcx: f32, feet_y: f32, s: f32) {
        let sx = s * 2.0;
        let pulse = 0.75 + 0.25 * (self.t * 8.0 + hcx * 0.05).sin();
        canvas.radial_glow_hd(
            hcx as i32,
            (feet_y - s * 0.35) as i32,
            (sx * 0.65) as i32,
            (s * 0.55) as i32,
            rgb(236, 74, 96),
            0.22 * pulse,
        );
        // Metallic beveled anchor base
        let base = [
            (hcx - sx * 0.44, feet_y),
            (hcx - sx * 0.36, feet_y - s * 0.16),
            (hcx + sx * 0.36, feet_y - s * 0.16),
            (hcx + sx * 0.44, feet_y),
        ];
        canvas.fill_poly_grad_hd(&base, rgb(118, 132, 156), rgb(44, 52, 68), Some(HD_OUTLINE));
        // Left bright lit crystal facet
        let left_f = [
            (hcx, feet_y - s * 0.96),
            (hcx - sx * 0.34, feet_y - s * 0.14),
            (hcx, feet_y - s * 0.14),
        ];
        canvas.fill_poly_grad_hd(&left_f, rgb(255, 198, 204), rgb(228, 66, 90), Some(HD_OUTLINE));
        // Right deep shadow crystal facet
        let right_f = [
            (hcx, feet_y - s * 0.96),
            (hcx, feet_y - s * 0.14),
            (hcx + sx * 0.34, feet_y - s * 0.14),
        ];
        canvas.fill_poly_grad_hd(&right_f, rgb(218, 62, 84), rgb(116, 26, 44), Some(HD_OUTLINE));
        // Specular razor ridge along center
        canvas.aa_line_hd(hcx, feet_y - s * 0.92, hcx, feet_y - s * 0.20, rgb(255, 240, 242), 0.9);
    }

    /// Renders a tall 3D beveled plasma shatter wall with glowing energy lattice.
    fn draw_hd_wall(&self, canvas: &mut PixelCanvas, hcx: f32, feet_y: f32, wall_h: f32) {
        let half_w = (wall_h * 0.42).clamp(6.0, 16.0);
        let top_y = feet_y - wall_h;
        let pulse = 0.72 + 0.28 * (self.t * 9.0).sin();
        canvas.radial_glow_hd(
            hcx as i32,
            (feet_y - wall_h * 0.5) as i32,
            (half_w * 2.1) as i32,
            (wall_h * 0.60) as i32,
            rgb(248, 196, 78),
            0.24 * pulse,
        );
        // Dark armored steel frame
        let x0 = (hcx - half_w) as i32;
        let y0 = top_y as i32;
        let w = (half_w * 2.0) as i32;
        let h = wall_h as i32;
        canvas.fill_rect_grad_h_hd(x0, y0, w, h, rgb(76, 86, 108), rgb(34, 40, 56));
        canvas.stroke_rect_hd(x0, y0, w, h, HD_OUTLINE);
        // Glowing interior plasma core + energy shatter cracks
        let iw = (w - 4).max(2);
        let ih = (h - 4).max(2);
        canvas.fill_rect_grad_v_hd(
            x0 + 2,
            y0 + 2,
            iw,
            ih,
            rgb(252, 224, 118),
            rgb(228, 128, 52),
        );
        // Diagonal shatter chevron bars
        let bars = 4;
        for i in 0..bars {
            let by = top_y + 3.0 + (i as f32 + 0.5) * ((wall_h - 6.0) / bars as f32);
            canvas.aa_line_hd(hcx - half_w + 2.0, by, hcx + half_w - 2.0, by - 2.0, rgb(255, 250, 224), 0.9);
            canvas.aa_line_hd(hcx - half_w + 2.0, by + 1.5, hcx + half_w - 2.0, by - 0.5, rgb(124, 58, 22), 0.75);
        }
        // Top/bottom armored emitter caps
        canvas.fill_rect_hd(x0 - 1, y0, w + 2, 3, rgb(146, 162, 188));
        canvas.fill_rect_hd(x0 - 1, y0 + h - 3, w + 2, 3, rgb(116, 130, 156));
    }

    /// Renders a menacing multi-turret 32-bit HD Interceptor Boss gunship with glowing weakpoint core!
    fn draw_hd_boss(&self, canvas: &mut PixelCanvas, hcx: f32, hcy: f32, s: f32) {
        let sx = s * 2.0;
        let flash = if self.boss.flash > 0.0 {
            Some(rgb(255, 250, 240))
        } else {
            None
        };
        let hull_hi = flash.unwrap_or(rgb(138, 154, 180));
        let hull_lo = flash.unwrap_or(rgb(42, 50, 68));
        let red_hi = flash.unwrap_or(rgb(232, 76, 96));
        let red_lo = flash.unwrap_or(rgb(122, 30, 46));
        let core_c = flash.unwrap_or(rgb(104, 228, 252));

        // Rear twin afterburner thrusters
        let fl = 0.75 + 0.25 * (self.t * 32.0).sin();
        for side in [-0.26f32, 0.26] {
            let ty = hcy + s * side;
            canvas.radial_glow_hd(
                (hcx + sx * 0.78) as i32,
                ty as i32,
                (sx * 0.38) as i32,
                (s * 0.24) as i32,
                rgb(248, 164, 68),
                0.45,
            );
            let flame = [
                (hcx + sx * 0.62, ty - s * 0.11),
                (hcx + sx * (0.72 + 0.34 * fl), ty),
                (hcx + sx * 0.62, ty + s * 0.11),
            ];
            canvas.fill_poly_grad_hd(&flame, rgb(255, 248, 206), rgb(236, 98, 56), None);
        }

        // Upper & lower swept armored wings
        let upper_wing = [
            (hcx + sx * 0.56, hcy - s * 0.14),
            (hcx + sx * 0.14, hcy - s * 0.74),
            (hcx - sx * 0.28, hcy - s * 0.54),
            (hcx - sx * 0.16, hcy - s * 0.14),
        ];
        let lower_wing = [
            (hcx + sx * 0.56, hcy + s * 0.14),
            (hcx + sx * 0.14, hcy + s * 0.74),
            (hcx - sx * 0.28, hcy + s * 0.54),
            (hcx - sx * 0.16, hcy + s * 0.14),
        ];
        canvas.fill_poly_grad_hd(&upper_wing, red_hi, red_lo, Some(HD_OUTLINE));
        canvas.fill_poly_grad_hd(&lower_wing, red_hi, red_lo, Some(HD_OUTLINE));

        // Twin forward missile turrets (top & bottom pods)
        for &(ty_off, active) in &[(-0.46f32, self.boss.turret_idx == 0), (0.46f32, self.boss.turret_idx == 1)] {
            let py = hcy + s * ty_off;
            canvas.fill_capsule_hd(
                hcx - sx * 0.58,
                py,
                hcx - sx * 0.12,
                py,
                s * 0.11,
                hull_hi,
                hull_lo,
                Some(HD_OUTLINE),
            );
            if active && self.boss.telegraph > 0.0 {
                canvas.radial_glow_hd(
                    (hcx - sx * 0.60) as i32,
                    py as i32,
                    (sx * 0.28) as i32,
                    (s * 0.24) as i32,
                    rgb(252, 212, 86),
                    0.65,
                );
            }
        }

        // Main heavy beveled gunship fuselage
        let hull = [
            (hcx - sx * 0.72, hcy),
            (hcx - sx * 0.28, hcy - s * 0.36),
            (hcx + sx * 0.62, hcy - s * 0.28),
            (hcx + sx * 0.66, hcy + s * 0.28),
            (hcx - sx * 0.28, hcy + s * 0.36),
        ];
        canvas.fill_poly_grad_hd(&hull, hull_hi, hull_lo, Some(HD_OUTLINE));

        // Glowing Phong Weakpoint Reactor Core (center-front!)
        let cx = hcx - sx * 0.16;
        let pulse = 0.75 + 0.25 * (self.t * 10.0).sin();
        canvas.radial_glow_hd(
            cx as i32,
            hcy as i32,
            (sx * 0.44) as i32,
            (s * 0.40) as i32,
            core_c,
            0.48 * pulse,
        );
        canvas.fill_sphere_hd(
            cx as i32,
            hcy as i32,
            (s * 0.24).max(2.5),
            core_c,
            rgb(255, 255, 255),
            rgb(248, 204, 86),
            Some(HD_OUTLINE),
        );
    }
}

impl Game for CyberRunner {
    fn title(&self) -> &str {
        "Cyber Runner"
    }

    fn resize(&mut self, w: usize, h: usize) {
        self.w = w.max(40);
        self.h = h.max(16);
        self.world_w = Stage::world_w_for(w, h);
    }

    fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
    }

    fn on_key(&mut self, key: Key, sfx: &mut Sfx) {
        if key == Key::Help {
            self.show_help = !self.show_help;
            sfx.play(SfxKind::Select);
            return;
        }
        if self.show_help {
            if matches!(key, Key::Space | Key::Enter | Key::Esc) {
                self.show_help = false;
                sfx.play(SfxKind::Select);
            }
            return;
        }

        match self.phase {
            Phase::Start => match key {
                Key::Space | Key::Enter => {
                    self.reset_run();
                    sfx.play(SfxKind::Confirm);
                }
                _ => {}
            },
            Phase::GameOver => match key {
                Key::Space | Key::Enter | Key::Restart => {
                    self.reset_run();
                    sfx.play(SfxKind::Confirm);
                }
                _ => {}
            },
            Phase::Playing => match key {
                Key::Space | Key::Up => self.try_jump(sfx),
                Key::Right | Key::Action => self.try_dash(sfx),
                Key::Down => {
                    if self.py < GROUND_Y - 1.0 && self.vy < 95.0 {
                        self.vy = 122.0; // crisp fast-fall
                        sfx.play(SfxKind::Select);
                    } else {
                        self.slide_t = 0.56;
                        sfx.play(SfxKind::Select);
                    }
                }
                Key::Restart => {
                    self.reset_run();
                    sfx.play(SfxKind::Confirm);
                }
                _ => {}
            },
        }
    }

    fn step(&mut self, dt: f32, sfx: &mut Sfx) {
        self.t += dt;
        if self.show_help {
            return;
        }
        self.particles.step(dt);
        self.popups.step(dt);
        self.shake = (self.shake - dt * 3.8).max(0.0);

        if self.phase == Phase::Start {
            self.scroll += dt * 52.0;
            self.run_phase += dt * 11.0;
            return;
        }
        if self.phase != Phase::Playing {
            return;
        }
        if self.hitstop > 0.0 {
            self.hitstop -= dt;
            return;
        }

        // Timers
        self.invuln_t = (self.invuln_t - dt).max(0.0);
        self.hit_flash = (self.hit_flash - dt).max(0.0);
        self.slide_t = (self.slide_t - dt).max(0.0);
        self.dash_t = (self.dash_t - dt).max(0.0);
        self.dash_cd = (self.dash_cd - dt).max(0.0);
        self.magnet_t = (self.magnet_t - dt).max(0.0);
        self.jump_buf_t = (self.jump_buf_t - dt).max(0.0);
        if self.combo_t > 0.0 {
            self.combo_t -= dt;
            if self.combo_t <= 0.0 {
                self.combo = 0;
            }
        }

        // Speed, distance & 500m biome transitions!
        let base_spd = (112.0 + self.dist_m * 0.036).min(192.0);
        self.speed = if self.dash_t > 0.0 {
            base_spd * 1.46
        } else {
            base_spd
        };
        let dx = self.speed * dt;
        self.scroll += dx;
        self.dist_m += dx * 0.20;
        self.run_phase += dt * (11.5 + (self.speed - 110.0) * 0.05);
        self.score += (dx * 0.50) as i64;
        self.best = self.best.max(self.score);

        let cur_biome = self.biome_idx();
        if cur_biome != self.last_biome {
            self.last_biome = cur_biome;
            self.push_popup_world(
                self.world_w * 0.5,
                22.0,
                format!("СЕКТОР: {}", Self::biome_name(cur_biome)),
                self.theme.bg,
                rgb(104, 224, 252),
            );
        }

        // Player vertical physics + sky platform landing
        let prev_y = self.py;
        if self.dash_t <= 0.0 {
            self.vy += GRAVITY * dt;
        }
        self.py += self.vy * dt;

        let mut grounded = false;
        if self.vy >= 0.0 && self.slide_t <= 0.0 {
            for p in &self.platforms {
                if PLAYER_X + 5.0 >= p.x
                    && PLAYER_X - 5.0 <= p.x + p.w
                    && prev_y <= p.y + 3.0
                    && self.py >= p.y
                {
                    self.py = p.y;
                    self.vy = 0.0;
                    grounded = true;
                    break;
                }
            }
        }
        if self.py >= GROUND_Y {
            self.py = GROUND_Y;
            self.vy = 0.0;
            grounded = true;
        }
        if grounded {
            self.jumps_left = 2;
            self.coyote_t = 0.11;
            if self.jump_buf_t > 0.0 {
                self.jump_buf_t = 0.0;
                self.try_jump(sfx);
            }
        } else {
            self.coyote_t = (self.coyote_t - dt).max(0.0);
        }

        // Slide ground sparks
        if self.slide_t > 0.0 && grounded && self.rng.f32() < 0.5 {
            self.particles.directional(
                &mut self.rng,
                PLAYER_X - 6.0,
                self.py - 1.0,
                1,
                std::f32::consts::PI - 0.35,
                0.25,
                38.0,
                rgb(246, 206, 102),
                rgb(104, 214, 242),
                40.0,
            );
        }

        // Scroll platforms, coins, powerups, obstacles
        for p in &mut self.platforms {
            p.x -= dx;
        }
        self.platforms.retain(|p| p.x + p.w > -24.0);

        for c in &mut self.coins {
            c.x -= dx;
            if self.magnet_t > 0.0 && !c.taken {
                let mdx = PLAYER_X - c.x;
                let mdy = (self.py - 9.0) - c.y;
                let dist = mdx.hypot(mdy);
                if dist < 85.0 && dist > 0.5 {
                    let pull = 220.0 * dt;
                    c.x += (mdx / dist) * pull;
                    c.y += (mdy / dist) * pull;
                }
            }
        }
        for pu in &mut self.powerups {
            pu.x -= dx;
        }
        for o in &mut self.obstacles {
            o.x -= dx * if o.kind == ObsKind::Drone { 1.12 } else { 1.0 };
            if o.kind == ObsKind::Drone {
                o.phase += dt * 4.2;
                o.y = o.base_y + o.phase.sin() * 3.0;
            }
        }

        // Spawning & Boss triggers
        if !self.boss.active && self.dist_m >= self.next_boss_m {
            self.trigger_boss();
        }
        self.spawn_cd -= dt;
        if self.spawn_cd <= 0.0 {
            if self.boss.active {
                self.coins.push(Coin {
                    x: self.world_w + 18.0,
                    y: GROUND_Y - self.rng.range_f32(12.0, 38.0),
                    taken: false,
                });
                self.spawn_cd = 0.85;
            } else {
                self.spawn_pattern();
            }
        }
        self.power_cd -= dt;
        if self.power_cd <= 0.0 {
            self.power_cd = self.rng.range_f32(9.0, 14.0);
            let kind = if !self.shield && self.rng.f32() < 0.52 {
                PowerKind::Shield
            } else {
                PowerKind::Magnet
            };
            self.powerups.push(PowerUp {
                kind,
                x: self.world_w + 20.0,
                y: GROUND_Y - self.rng.range_f32(16.0, 40.0),
                taken: false,
            });
        }

        // Coin & PowerUp pickup
        let (px0, py0, px1, py1) = self.player_hitbox();
        for i in 0..self.coins.len() {
            if self.coins[i].taken {
                continue;
            }
            let cx = self.coins[i].x;
            let cy = self.coins[i].y;
            if cx + 6.5 >= px0 && cx - 6.5 <= px1 && cy + 6.5 >= py0 && cy - 6.5 <= py1 {
                self.coins[i].taken = true;
                self.combo += 1;
                self.combo_t = 3.2;
                let mult = (1 + self.combo / 4).min(5) as i64;
                let pts = 35 * mult;
                self.score += pts;
                self.best = self.best.max(self.score);
                sfx.play(SfxKind::Coin);
                self.particles.burst(
                    &mut self.rng,
                    cx,
                    cy,
                    8,
                    34.0,
                    rgb(252, 224, 118),
                    rgb(244, 246, 250),
                    20.0,
                );
                if self.combo % 5 == 0 {
                    self.push_popup_world(
                        cx,
                        cy - 8.0,
                        format!("КОМБО ×{} (+{})", self.combo, pts),
                        self.theme.bg,
                        self.theme.gold,
                    );
                }
            }
        }
        self.coins.retain(|c| !c.taken && c.x > -20.0);

        let mut picked_pu: Vec<(PowerKind, f32, f32)> = Vec::new();
        for pu in &mut self.powerups {
            if pu.taken {
                continue;
            }
            if pu.x + 8.0 >= px0 && pu.x - 8.0 <= px1 && pu.y + 8.0 >= py0 && pu.y - 8.0 <= py1 {
                pu.taken = true;
                picked_pu.push((pu.kind, pu.x, pu.y));
            }
        }
        for (pk, x, y) in picked_pu {
            sfx.play(SfxKind::Boost);
            self.score += 120;
            self.best = self.best.max(self.score);
            match pk {
                PowerKind::Shield => {
                    self.shield = true;
                    self.particles.burst(
                        &mut self.rng,
                        x,
                        y,
                        16,
                        48.0,
                        rgb(96, 228, 174),
                        rgb(104, 224, 252),
                        0.0,
                    );
                    self.push_popup_world(x, y - 10.0, "ЭНЕРГОЩИТ АКТИВЕН!", self.theme.bg, self.theme.good);
                }
                PowerKind::Magnet => {
                    self.magnet_t = 9.0;
                    self.particles.burst(
                        &mut self.rng,
                        x,
                        y,
                        16,
                        48.0,
                        rgb(252, 212, 86),
                        rgb(196, 134, 246),
                        0.0,
                    );
                    self.push_popup_world(x, y - 10.0, "МАГНИТ МОНЕТ 9с!", self.theme.bg, self.theme.gold);
                }
            }
        }
        self.powerups.retain(|p| !p.taken && p.x > -20.0);

        // Obstacle collision & wall smashing!
        let mut hit_event: Option<(&'static str, &'static str, (f32, f32))> = None;
        for i in 0..self.obstacles.len() {
            if !self.obstacles[i].alive {
                continue;
            }
            let o_kind = self.obstacles[i].kind;
            let ox = self.obstacles[i].x;
            let oy = self.obstacles[i].y;
            let (ox0, oy0, ox1, oy1) = match o_kind {
                ObsKind::Spike => (ox - 6.0, oy - 11.5, ox + 6.0, oy),
                ObsKind::Drone => (ox - 8.5, oy - 6.5, ox + 8.5, oy + 6.5),
                ObsKind::Wall => (ox - 6.5, oy - 28.0, ox + 6.5, oy),
            };
            if px1 >= ox0 && px0 <= ox1 && py1 >= oy0 && py0 <= oy1 {
                if o_kind == ObsKind::Wall && self.dash_t > 0.0 {
                    self.obstacles[i].alive = false;
                    self.score += 180;
                    self.best = self.best.max(self.score);
                    self.hitstop = 0.045;
                    self.shake = 0.7;
                    sfx.play(SfxKind::Slash);
                    self.particles.burst(
                        &mut self.rng,
                        ox,
                        oy - 14.0,
                        24,
                        78.0,
                        rgb(246, 206, 96),
                        rgb(104, 218, 246),
                        75.0,
                    );
                    self.push_popup_world(
                        ox,
                        oy - 26.0,
                        "ПРОБИТИЕ! +180",
                        self.theme.bg,
                        self.theme.gold,
                    );
                } else if self.dash_t > 0.0 && o_kind == ObsKind::Drone {
                    self.obstacles[i].alive = false;
                    self.score += 140;
                    self.best = self.best.max(self.score);
                    sfx.play(SfxKind::Slash);
                    self.particles.burst(
                        &mut self.rng,
                        ox,
                        oy,
                        18,
                        60.0,
                        rgb(236, 98, 114),
                        rgb(246, 206, 102),
                        40.0,
                    );
                    self.push_popup_world(ox, oy - 10.0, "ДРОН СБИТ! +140", self.theme.bg, self.theme.good);
                } else {
                    self.obstacles[i].alive = false;
                    hit_event = Some(match o_kind {
                        ObsKind::Spike => (
                            "Столкновение с лазерными шипами",
                            "Перепрыгивай шипы [Space / ↑] — есть двойной прыжок!",
                            (ox, oy - 6.0),
                        ),
                        ObsKind::Drone => (
                            "Удар от охотничьего дрона",
                            "Проскальзывай под дроном [↓] или сбивай плазма-рывком [→]!",
                            (ox, oy),
                        ),
                        ObsKind::Wall => (
                            "Столкновение с энерго-стеной",
                            "Высокие стены пробиваются плазма-рывком [→]!",
                            (ox, oy - 14.0),
                        ),
                    });
                    break;
                }
            }
        }
        self.obstacles.retain(|o| o.alive && o.x > -28.0);
        if let Some((c, tip, spot)) = hit_event {
            self.take_damage(c, tip, spot, sfx);
        }

        // Boss AI & telegraphed twin-turret missiles
        if self.boss.active {
            let target_x = self.world_w - 48.0;
            self.boss.x += (target_x - self.boss.x) * (dt * 3.0).min(1.0);
            self.boss.flash = (self.boss.flash - dt).max(0.0);
            self.boss.timer -= dt;
            self.boss.y += (self.boss.target_y - self.boss.y) * (dt * 2.8).min(1.0);
            if (self.boss.y - self.boss.target_y).abs() < 2.0 {
                self.boss.target_y = self.rng.range_f32(24.0, 56.0);
            }

            if self.boss.telegraph > 0.0 {
                self.boss.telegraph -= dt;
                if self.boss.telegraph <= 0.0 {
                    let y_off = if self.boss.turret_idx == 0 { -9.0 } else { 9.0 };
                    let my0 = self.boss.y + y_off;
                    let mx0 = self.boss.x - 18.0;
                    let dx_b = PLAYER_X - mx0;
                    let dy_b = self.boss.aim_y - my0;
                    let len = dx_b.hypot(dy_b).max(1.0);
                    let spd = 132.0;
                    self.missiles.push(BossMissile {
                        x: mx0,
                        y: my0,
                        vx: dx_b / len * spd,
                        vy: dy_b / len * spd,
                        reflected: false,
                    });
                    self.boss.turret_idx = 1 - self.boss.turret_idx;
                    sfx.play(SfxKind::Laser);
                    self.boss.fire_cd = 1.45;
                }
            } else {
                self.boss.fire_cd -= dt;
                if self.boss.fire_cd <= 0.0 {
                    self.boss.telegraph = 0.68;
                    self.boss.aim_y = (self.py - 10.0).clamp(24.0, GROUND_Y - 7.0);
                }
            }

            if self.boss.timer <= 0.0 {
                self.boss.active = false;
                self.score += 350;
                self.best = self.best.max(self.score);
                self.next_boss_m = self.dist_m + 560.0;
                sfx.play(SfxKind::Win);
                self.push_popup_world(
                    self.boss.x,
                    self.boss.y - 12.0,
                    "ПЕРЕХВАТЧИК ОТСТУПИЛ! +350",
                    self.theme.bg,
                    self.theme.good,
                );
            }
        }

        // Boss missiles step + dash deflection!
        let mut bolt_hit: Option<(f32, f32)> = None;
        let mut boss_killed = false;
        let bx_boss = self.boss.x;
        let by_boss = self.boss.y;
        let boss_on = self.boss.active;
        for b in &mut self.missiles {
            b.x += b.vx * dt;
            b.y += b.vy * dt;
            if !b.reflected {
                if b.x + 6.5 >= px0 && b.x - 6.5 <= px1 && b.y + 6.0 >= py0 && b.y - 6.0 <= py1 {
                    if self.dash_t > 0.0 {
                        b.reflected = true;
                        let dx_r = bx_boss - b.x;
                        let dy_r = by_boss - b.y;
                        let len = dx_r.hypot(dy_r).max(1.0);
                        b.vx = dx_r / len * 210.0;
                        b.vy = dy_r / len * 210.0;
                        self.score += 140;
                        self.best = self.best.max(self.score);
                        sfx.play(SfxKind::Deflect);
                        self.particles.burst(
                            &mut self.rng,
                            b.x,
                            b.y,
                            14,
                            56.0,
                            rgb(112, 224, 250),
                            rgb(252, 224, 118),
                            0.0,
                        );
                    } else {
                        bolt_hit = Some((b.x, b.y));
                        b.x = -999.0;
                    }
                }
            } else if boss_on && (b.x - bx_boss).abs() < 26.0 && (b.y - by_boss).abs() < 18.0 {
                b.x = 9999.0;
                self.boss.hp -= 1;
                self.boss.flash = 0.16;
                self.shake = 0.7;
                sfx.play(SfxKind::Hit);
                self.particles.burst(
                    &mut self.rng,
                    bx_boss,
                    by_boss,
                    22,
                    66.0,
                    rgb(252, 224, 118),
                    rgb(236, 98, 114),
                    30.0,
                );
                if self.boss.hp <= 0 {
                    boss_killed = true;
                }
            }
        }
        self.missiles
            .retain(|b| b.x > -24.0 && b.x < self.world_w + 48.0 && b.y > -10.0 && b.y < 110.0);

        if let Some(spot) = bolt_hit {
            self.take_damage(
                "Попадание ракетой Босса-Перехватчика",
                "Перепрыгивай ракету или отбивай её обратно в реактор рывком [→]!",
                spot,
                sfx,
            );
        }
        if boss_killed {
            self.boss.active = false;
            self.score += 650;
            self.best = self.best.max(self.score);
            self.hp = (self.hp + 1).min(3);
            self.next_boss_m = self.dist_m + 620.0;
            sfx.play(SfxKind::Win);
            self.particles.burst(
                &mut self.rng,
                bx_boss,
                by_boss,
                42,
                92.0,
                rgb(252, 224, 118),
                rgb(236, 98, 114),
                50.0,
            );
            self.push_popup_world(
                bx_boss - 14.0,
                by_boss,
                "БОСС ПОВЕРЖЕН! +650 · +1 ♥",
                self.theme.bg,
                self.theme.gold,
            );
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let th = &self.theme;
        let st = Stage::from_canvas(canvas, self.world_w);
        let (sx_hd, sy_hd) = shake_offset_hd(self.shake, self.t, st.scale);
        let ground_y = st.hpx_y(GROUND_Y) + sy_hd;
        let ground_i = ground_y.round() as i32;
        let hdw = canvas.hdw as i32;
        let biome = self.biome_idx();

        // 1. 32/64-Bit 4-layer Parallax Megacity (shifts biome every 500m!)
        draw_hd_megacity(canvas, st.top_px, ground_i, self.scroll * 1.4, biome, self.t);

        // 2. Wet Reflective Cyber-Highway Deck & Beveled Bridge Trusses
        let deck_h = (st.bot_px - ground_i).max(6);
        let (curb_col, refl_a, refl_b) = match biome {
            1 => (rgb(112, 224, 250), rgb(96, 204, 246), rgb(174, 128, 238)),
            2 => (rgb(248, 178, 86), rgb(244, 152, 74), rgb(104, 210, 236)),
            _ => (rgb(96, 214, 242), rgb(84, 198, 236), rgb(228, 108, 144)),
        };
        canvas.fill_rect_grad_v_hd(0, ground_i, hdw, deck_h, rgb(28, 35, 52), rgb(12, 16, 26));
        canvas.fill_rect_hd(0, ground_i, hdw, 2, curb_col);
        canvas.fill_rect_alpha_hd(0, ground_i + 2, hdw, 2, curb_col, 0.28);

        // Wet specular skyline reflections & puddle streaks along highway surface
        let road_shift = (self.scroll * st.hdw / self.world_w) as i32;
        let puddle_step = (44.0 * st.scale).round().max(26.0) as i32;
        let mut px_r = -(road_shift.rem_euclid(puddle_step));
        let mut p_idx = road_shift.div_euclid(puddle_step);
        while px_r < hdw {
            let rc = if p_idx & 1 == 0 { refl_a } else { refl_b };
            let pw = (puddle_step / 2).max(10);
            canvas.fill_rect_alpha_hd(px_r, ground_i + 3, pw, 2, rc, 0.22);
            canvas.fill_rect_alpha_hd(px_r + 4, ground_i + 6, (pw * 2) / 3, 1, rc, 0.16);
            px_r += puddle_step;
            p_idx += 1;
        }
        // Crisp glowing lane dashes
        let dash_step = (30.0 * st.scale).round().max(18.0) as i32;
        let dash_w = (dash_step / 2).max(8);
        let dash_y = ground_i + (deck_h / 2).clamp(3, 8);
        let mut rx = -(road_shift.rem_euclid(dash_step));
        while rx < hdw {
            canvas.fill_rect_hd(rx, dash_y, dash_w, 1, curb_col);
            rx += dash_step;
        }
        // Bridge pillars below deck
        let col_step = (72.0 * st.scale).round().max(40.0) as i32;
        let mut bx = -(road_shift.rem_euclid(col_step));
        while bx < hdw {
            canvas.fill_rect_grad_h_hd(bx, ground_i + 4, 6, (deck_h - 4).max(1), rgb(38, 48, 68), rgb(16, 21, 32));
            bx += col_step;
        }

        // 3. Elevated 3D Beveled Sky Platforms
        for p in &self.platforms {
            let x0 = st.hpx_x(p.x) + sx_hd;
            let y0 = st.hpx_y(p.y) + sy_hd;
            let pw = st.hlen_x(p.w);
            let ph = (st.h_px * 0.042).clamp(3.0, 6.0);
            let deck = [
                (x0, y0),
                (x0 + pw, y0),
                (x0 + pw - 4.0, y0 + ph),
                (x0 + 4.0, y0 + ph),
            ];
            canvas.fill_poly_grad_hd(&deck, rgb(52, 74, 106), rgb(22, 30, 46), Some(HD_OUTLINE));
            canvas.fill_rect_hd(x0 as i32, y0 as i32, pw as i32, 1, rgb(118, 232, 255));
            // Hover emitter glow nodes under platform ends
            canvas.radial_glow_hd((x0 + 8.0) as i32, (y0 + ph + 1.0) as i32, 7, 3, rgb(96, 218, 246), 0.35);
            canvas.radial_glow_hd((x0 + pw - 8.0) as i32, (y0 + ph + 1.0) as i32, 7, 3, rgb(96, 218, 246), 0.35);
        }

        // 4. 3D Glowing Phong Coins
        let coin_r = (st.h_px * 0.028).clamp(2.0, 3.8);
        for c in &self.coins {
            if c.taken {
                continue;
            }
            let cx = st.hpx_x(c.x) + sx_hd;
            let cy = st.hpx_y(c.y + (self.t * 5.0 + c.x * 0.15).sin() * 1.3) + sy_hd;
            canvas.radial_glow_hd(cx as i32, cy as i32, (coin_r * 3.4) as i32, (coin_r * 1.9) as i32, rgb(248, 204, 86), 0.25);
            canvas.fill_sphere_hd(
                cx as i32,
                cy as i32,
                coin_r,
                rgb(248, 206, 78),
                rgb(255, 252, 224),
                rgb(198, 126, 38),
                Some(HD_OUTLINE),
            );
        }

        // 5. Collectible Shield & Magnet Power-Ups
        let pu_r = (st.h_px * 0.042).clamp(3.0, 5.2);
        for pu in &self.powerups {
            if pu.taken {
                continue;
            }
            let cx = st.hpx_x(pu.x) + sx_hd;
            let cy = st.hpx_y(pu.y + (self.t * 4.5).sin() * 2.0) + sy_hd;
            let (col, rim, tag) = match pu.kind {
                PowerKind::Shield => (rgb(92, 226, 174), rgb(104, 224, 252), "Щ"),
                PowerKind::Magnet => (rgb(248, 196, 82), rgb(196, 134, 248), "М"),
            };
            let pr = pu_r * (1.5 + 0.25 * (self.t * 7.0).sin());
            canvas.radial_glow_hd(cx as i32, cy as i32, (pr * 2.6) as i32, (pr * 1.4) as i32, col, 0.34);
            canvas.stroke_ellipse_hd(cx as i32, cy as i32, (pr * 2.0) as i32, pr as i32, col);
            canvas.fill_sphere_hd(cx as i32, cy as i32, pu_r, col, rgb(255, 255, 246), rim, Some(HD_OUTLINE));
            canvas.put_text(st.cell_x(pu.x), st.cell_y(pu.y), tag, th.bg, Some(col), true);
        }

        // 6. Obstacles (3D Faceted Laser Spikes, HD Hover Drones, Beveled Plasma Walls)
        let spike_s = st.entity_size(0.115);
        let drone_s = st.entity_size(0.115);
        let wall_h = st.hlen_y(28.0);
        for o in &self.obstacles {
            if !o.alive {
                continue;
            }
            let ox = st.hpx_x(o.x) + sx_hd;
            match o.kind {
                ObsKind::Spike => {
                    self.draw_hd_spike(canvas, ox, st.hpx_y(o.y) + sy_hd, spike_s);
                }
                ObsKind::Drone => {
                    let cy = st.hpx_y(o.y) + sy_hd;
                    draw_dashed_line_hd(
                        canvas,
                        ox,
                        cy + drone_s * 0.45,
                        ox,
                        ground_y - 1.0,
                        3.0,
                        4.0,
                        self.t * 24.0,
                        rgb(236, 82, 102),
                        0.70,
                    );
                    draw_hd_drone(canvas, ox, cy, drone_s, self.t + o.phase, rgb(246, 78, 96), None);
                }
                ObsKind::Wall => {
                    let feet = st.hpx_y(o.y) + sy_hd;
                    self.draw_hd_wall(canvas, ox, feet, wall_h);
                    if o.x > PLAYER_X + 12.0 && o.x < self.world_w - 10.0 {
                        let c_cell = st.cell_x(o.x).saturating_sub(2);
                        let r_cell = (((feet - wall_h - 4.0).max(4.0)) as usize) / 2;
                        canvas.put_pill(c_cell, r_cell, "→", th.bg, rgb(246, 204, 96), true);
                    }
                }
            }
        }

        // 7. Multi-Turret 32-Bit HD Interceptor Boss & Telegraphed Missiles
        if self.boss.active {
            let bx = st.hpx_x(self.boss.x) + sx_hd;
            let by = st.hpx_y(self.boss.y) + sy_hd;
            let boss_s = st.entity_size(0.24);
            if self.boss.telegraph > 0.0 {
                let y_off = if self.boss.turret_idx == 0 { -9.0 } else { 9.0 };
                let mx0 = st.hpx_x(self.boss.x - 18.0) + sx_hd;
                let my0 = st.hpx_y(self.boss.y + y_off) + sy_hd;
                let tx = st.hpx_x(PLAYER_X) + sx_hd;
                let ty = st.hpx_y(self.boss.aim_y) + sy_hd;
                draw_dashed_line_hd(
                    canvas,
                    mx0,
                    my0,
                    tx,
                    ty,
                    8.0,
                    5.0,
                    self.t * 48.0,
                    rgb(252, 214, 92),
                    0.85,
                );
                // Lock-on reticle at aim height
                let rr = (4.5 + (self.boss.telegraph * 8.0)).clamp(3.0, 9.0);
                canvas.stroke_ellipse_hd(tx as i32, ty as i32, (rr * 2.0) as i32, rr as i32, rgb(252, 114, 108));
                draw_telegraph(
                    canvas,
                    th,
                    st.cell_x(self.boss.x - 20.0),
                    st.cell_y(self.boss.y).saturating_sub(2),
                    1.0 - self.boss.telegraph / 0.68,
                );
            }
            self.draw_hd_boss(canvas, bx, by, boss_s);
            // Boss HP bar cleanly above ship
            let bw = (boss_s * 3.0).round() as i32;
            draw_bar_hd(
                canvas,
                bx as i32 - bw / 2,
                (by - boss_s * 0.92).max(st.top_px as f32 + 2.0) as i32,
                bw,
                2,
                self.boss.hp as f32 / self.boss.max_hp.max(1) as f32,
                rgb(236, 92, 108),
                rgb(246, 198, 86),
                rgb(28, 34, 48),
            );
        }

        // Telegraphed / Reflected HD Missiles
        for b in &self.missiles {
            let bx = st.hpx_x(b.x) + sx_hd;
            let by = st.hpx_y(b.y) + sy_hd;
            let tail_x = st.hpx_x(b.x - b.vx * 0.055) + sx_hd;
            let tail_y = st.hpx_y(b.y - b.vy * 0.055) + sy_hd;
            let (outer, rim) = if b.reflected {
                (rgb(96, 226, 252), rgb(246, 252, 255))
            } else {
                (rgb(248, 186, 74), rgb(242, 84, 96))
            };
            canvas.aa_line_hd(tail_x, tail_y, bx, by, outer, 0.95);
            canvas.aa_line_hd(tail_x, tail_y + 1.0, bx, by + 1.0, rim, 0.70);
            let r = (st.h_px * 0.032).clamp(2.2, 4.2);
            canvas.radial_glow_hd(bx as i32, by as i32, (r * 3.5) as i32, (r * 2.0) as i32, outer, 0.42);
            canvas.fill_sphere_hd(bx as i32, by as i32, r, outer, rgb(255, 252, 240), rim, Some(HD_OUTLINE));
        }

        // 8. Sleek Zoomed-Out 32/64-Bit HD Cyber-Parkour Runner (`17.5%` stage height!)
        let hx = st.hpx_x(PLAYER_X) + sx_hd;
        let feet_y = st.hpx_y(self.py) + sy_hd;
        let hero_s = st.entity_size(0.175);
        let pose = if self.dash_t > 0.0 {
            RunnerPose::Dash
        } else if self.slide_t > 0.0 {
            RunnerPose::Slide
        } else if self.py < GROUND_Y - 1.5 && self.vy.abs() > 1.0 {
            RunnerPose::Jump
        } else {
            RunnerPose::Run
        };

        // Magnet field golden pulse rings
        if self.magnet_t > 0.0 {
            let cy = feet_y - hero_s * 0.45;
            let mr = hero_s * (0.85 + 0.35 * ((self.t * 4.0).fract()));
            canvas.stroke_ellipse_hd(hx as i32, cy as i32, (mr * 2.0) as i32, mr as i32, rgb(248, 206, 92));
        }

        let blink_hide = self.invuln_t > 0.0 && ((self.t * 18.0) as i32 % 2 == 0);
        if !blink_hide {
            // Smooth cyan afterimage & speedlines during Plasma Dash
            if self.dash_t > 0.0 {
                draw_hd_runner(
                    canvas,
                    hx - hero_s * 1.15,
                    feet_y,
                    hero_s,
                    RunnerPose::Dash,
                    self.run_phase,
                    self.t,
                    Some(rgb(48, 128, 174)),
                );
                for k in 0..3 {
                    let ly = feet_y - hero_s * (0.25 + k as f32 * 0.28);
                    canvas.aa_line_hd(hx - hero_s * 2.6, ly, hx - hero_s * 0.7, ly, rgb(104, 224, 252), 0.75);
                }
            }
            let flash = if self.hit_flash > 0.0 {
                Some(rgb(252, 246, 238))
            } else {
                None
            };
            draw_hd_runner(canvas, hx, feet_y, hero_s, pose, self.run_phase, self.t, flash);

            // Translucent glowing energy Shield dome
            if self.shield {
                let cy = feet_y - hero_s * 0.46;
                let sr = hero_s * 0.68;
                canvas.radial_glow_hd(hx as i32, cy as i32, (sr * 2.2) as i32, (sr * 1.2) as i32, rgb(92, 226, 174), 0.20);
                canvas.stroke_ellipse_hd(hx as i32, cy as i32, (sr * 2.0) as i32, sr as i32, rgb(104, 236, 188));
            }
        }

        // Dash recharge micro-bar neatly beneath runner on highway
        let dash_ready = 1.0 - (self.dash_cd / 1.0).clamp(0.0, 1.0);
        let bar_w = (hero_s * 2.1).round() as i32;
        draw_bar_hd(
            canvas,
            hx as i32 - bar_w / 2,
            ground_i + 4,
            bar_w,
            2,
            dash_ready,
            if dash_ready >= 0.99 {
                rgb(104, 218, 246)
            } else {
                rgb(72, 102, 134)
            },
            rgb(246, 206, 104),
            rgb(18, 24, 36),
        );

        // 9. HD Particles & collision-free Popups
        self.particles.render(canvas, &st, sx_hd, sy_hd);
        self.popups.render(canvas);

        // 10. Clean Top Stats Bar & Context Buttons
        let dash_lbl = if self.magnet_t > 0.0 {
            format!("МАГНИТ {:.0}с", self.magnet_t)
        } else if self.dash_cd <= 0.01 {
            "ГОТОВ".to_string()
        } else {
            format!("{:.1}с", self.dash_cd)
        };
        let stats = [
            ("ОЧКИ", fmt_num(self.score), th.gold),
            ("ДИСТ.", format!("{}м", self.dist_m as i32), th.accent2),
            ("РЫВОК", dash_lbl, if self.magnet_t > 0.0 { th.gold } else if self.dash_cd <= 0.01 { th.good } else { th.muted }),
            ("РЕКОРД", fmt_num(self.best), th.text),
        ];
        draw_top_stats(canvas, th, "CYBER RUNNER", &stats, Some((self.hp, 3)));

        let btns = match self.phase {
            Phase::Start => vec![
                ActionBtn::primary("Space", "Начать забег", th.good),
                ActionBtn::normal("?", "Правила", th.accent2),
            ],
            Phase::Playing => vec![
                ActionBtn::primary("Space / ↑", "Прыжок ×2", th.accent),
                ActionBtn::primary("→", "Плазма-рывок", th.gold),
                ActionBtn::normal("↓", "Подкат", th.accent2),
                ActionBtn::normal("R", "Заново", th.muted),
            ],
            Phase::GameOver => vec![
                ActionBtn::primary("Space", "Ещё раз", th.good),
                ActionBtn::normal("Tab", "Другая игра", th.accent2),
            ],
        };
        draw_action_buttons(canvas, th, &btns);

        // 11. Overlays: Start / GameOver / Help
        if self.phase == Phase::Start {
            let hero_top_row = ((feet_y - hero_s * 1.15).max(6.0) as usize) / 2;
            let pulse = 0.5 + 0.5 * (self.t * 4.5).sin();
            draw_here_marker(
                canvas,
                th,
                st.cell_x(PLAYER_X),
                hero_top_row.saturating_sub(2).max(2),
                "ТЫ ЗДЕСЬ",
                pulse,
            );
            draw_start_card(
                canvas,
                th,
                "CYBER RUNNER",
                "Несись сквозь 3 биома мегаполиса, хватай Щит/Магнит и бей Босса!",
                &[
                    ("▲ ШИПЫ", rgb(232, 84, 100), "Перепрыгивай двойным прыжком [Space / ↑]"),
                    ("◉ ДРОН", rgb(236, 158, 78), "Подкат [↓] под дроном или рывок [→]"),
                    ("█ СТЕНА", rgb(246, 204, 96), "Пробивай плазма-рывком [→] (+180) · Щ/М = бонусы"),
                ],
                &[
                    ("Space / ↑", "Прыжок и двойной прыжок"),
                    ("→", "Плазма-рывок (ломает стены и отбивает ракеты босса!)"),
                    ("↓", "Подкат под дронами / быстрый спуск"),
                    ("?", "Открыть подробные правила"),
                ],
                self.t,
            );
        } else if self.phase == Phase::GameOver {
            let spot_px = self
                .death
                .spot
                .map(|(wx, wy)| (st.px_x(wx), st.px_y(wy)));
            let score_line = format!(
                "Счёт: {}  ·  Дистанция: {}м  ·  Рекорд: {}",
                fmt_num(self.score),
                self.dist_m as i32,
                fmt_num(self.best)
            );
            draw_gameover_card(
                canvas,
                th,
                "ЗАБЕГ ЗАВЕРШЁН",
                &self.death.cause,
                &self.death.tip,
                &score_line,
                false,
                spot_px,
                self.t,
            );
        }

        if self.show_help {
            draw_help_card(
                canvas,
                th,
                "ПРАВИЛА · CYBER RUNNER",
                &[
                    "• Каждые 500м мегаполис меняет биом (Ночь → Сумерки → Багровый закат).",
                    "• [Space / ↑] — прыжок и двойной прыжок. [↓] — подкат под дроном / быстрый спуск.",
                    "• [→] — Плазма-рывок: крушит энерго-стены (+180), сбивает дронов и отбивает ракеты Босса!",
                    "• Лови орбы бонусов: [Щ] Энергощит поглощает 1 удар, [М] Магнит тянет все монеты 9с.",
                    "• Победи Босса-Перехватчика, отбивая его ракеты обратно в реактор (+650 и +1 ♥)!",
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

pub fn create_cyber_runner(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(CyberRunner::new(w, h))
}
