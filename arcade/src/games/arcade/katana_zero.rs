//! Flagship Game: Katana ZERO — True 3D Isometric Moonlit Ronin Courtyard Action!
//! Features full 8-way (including smooth diagonal!) WASD/Arrow movement, mouse-aimed katana
//! slashes, bullet deflection parries, invulnerable 8-way evade dash, Chronos 0.3× slow-mo
//! with smooth camera zoom, and an edge-to-edge raycasted gothic hall courtyard backdrop.

use crate::audio::{Sfx, SfxKind};
use crate::engine::builders::CardHud;
use crate::engine::canvas::PixelCanvas;
use crate::engine::font::{draw_big, measure_big};
use crate::engine::lighting::{MaterialRamp, PointLight, ShadowCaster, Vec2, Vec3};
use crate::engine::mesh3d::{mesh_drone, mesh_humanoid, mesh_katana_arc, mesh_ronin, mesh_tree};
use crate::engine::particles::ParticlePool3D;
use crate::engine::scene::{
    AsciiScene, Camera3D, HudAlign, HudBox, HudText, WorldBackdrop, WorldCell,
};
use crate::engine::ui::{
    draw_gameover_card, draw_help_card, draw_start_card, draw_top_stats, fmt_num,
};
use crate::engine::{lerp_rgb, rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::arcade::{
    draw_bottom_dock_3d, draw_gameover_overlay_3d, draw_help_overlay_3d, draw_start_overlay_3d,
    emit_glyph_3d, emit_line_3d, emit_ring_3d, hp_hearts, CamZoom, DeathInfo, Phase,
};
use crate::i18n::{tr, Lang};
use crate::input::{HeldKeys, HitAction, HitRegion};
use crate::term::Key;
use std::cell::Cell;

const CAM_YAW: f32 = 0.62;
const CAM_PITCH: f32 = 0.54;
const ARENA_MIN_X: f32 = -6.8;
const ARENA_MAX_X: f32 = 6.8;
const ARENA_MIN_Z: f32 = -2.05;
const ARENA_MAX_Z: f32 = 2.35;
const WALK_SPEED: f32 = 4.65;
const DASH_SPEED: f32 = 12.2;
const SLASH_LUNGE: f32 = 7.2;

#[derive(Clone, Copy, PartialEq, Eq)]
enum EnemyKind {
    Gunner,
    ShieldMech,
    Blader,
}

struct Enemy {
    kind: EnemyKind,
    x: f32,
    z: f32,
    vx: f32,
    vz: f32,
    face_x: f32,
    face_z: f32,
    hp: i32,
    aim_t: f32,
    fire_cd: f32,
    aim_tx: f32,
    aim_tz: f32,
    flash: f32,
    alive: bool,
}

struct Bullet {
    x: f32,
    z: f32,
    vx: f32,
    vz: f32,
    reflected: bool,
    alive: bool,
    ttl: f32,
}

struct ReflectArc {
    x: f32,
    z: f32,
    ttl: f32,
    max_ttl: f32,
}

struct AfterImage {
    x: f32,
    z: f32,
    ttl: f32,
    max_ttl: f32,
}

pub struct KatanaZero {
    w: usize,
    h: usize,
    last_view_w: Cell<f32>,
    last_view_h: Cell<f32>,
    theme: Theme,
    lang: Lang,
    zoom: CamZoom,
    wave_banner_t: f32,
    rng: Rng,
    phase: Phase,
    show_help: bool,

    // 3D Courtyard Ronin state
    rx: f32,
    rz: f32,
    rvx: f32,
    rvz: f32,
    face_x: f32,
    face_z: f32,
    run_phase: f32,
    held: HeldKeys,
    /// Short directional tap impulse timers `[up, down, left, right]` so rapid taps
    /// combine cleanly into diagonals even without hardware key-up events.
    tap_hold: [f32; 4],
    slash_t: f32,
    slash_cd: f32,
    slash_parried: bool,
    dash_t: f32,
    dash_cd: f32,
    ghost_cd: f32,
    hp: i32,
    invuln_t: f32,
    hit_flash: f32,

    // Chronos slow-mo, Style Rank & Waves
    chronos_on: bool,
    chronos_energy: f32,
    style_pts: f32,
    combo: i32,
    combo_t: f32,
    wave: i32,
    wave_kills: i32,
    kills: i32,
    parries: i32,

    // World & FX
    t: f32,
    score: i64,
    best: i64,
    ever_played: bool,
    hitstop: f32,
    shake: f32,
    spawn_cd: f32,
    status_flash: String,
    status_flash_t: f32,
    status_flash_col: Rgb,

    enemies: Vec<Enemy>,
    bullets: Vec<Bullet>,
    reflects: Vec<ReflectArc>,
    ghosts: Vec<AfterImage>,
    particles: ParticlePool3D,
    death: DeathInfo,
}

impl KatanaZero {
    pub fn new(w: usize, h: usize) -> Self {
        let mut g = Self {
            w: w.max(40),
            h: h.max(16),
            last_view_w: Cell::new(1280.0),
            last_view_h: Cell::new(720.0),
            theme: THEMES[0],
            lang: Lang::Ru,
            zoom: CamZoom::new(1.18),
            wave_banner_t: 0.0,
            rng: Rng::from_time(),
            phase: Phase::Start,
            show_help: false,
            rx: -1.4,
            rz: 0.35,
            rvx: 0.0,
            rvz: 0.0,
            face_x: 1.0,
            face_z: 0.0,
            run_phase: 0.0,
            held: HeldKeys::default(),
            tap_hold: [0.0; 4],
            slash_t: 0.0,
            slash_cd: 0.0,
            slash_parried: false,
            dash_t: 0.0,
            dash_cd: 0.0,
            ghost_cd: 0.0,
            hp: 3,
            invuln_t: 0.0,
            hit_flash: 0.0,
            chronos_on: false,
            chronos_energy: 100.0,
            style_pts: 24.0,
            combo: 0,
            combo_t: 0.0,
            wave: 1,
            wave_kills: 0,
            kills: 0,
            parries: 0,
            t: 0.0,
            score: 0,
            best: 0,
            ever_played: false,
            hitstop: 0.0,
            shake: 0.0,
            spawn_cd: 1.35,
            status_flash: String::new(),
            status_flash_t: 0.0,
            status_flash_col: rgb(255, 226, 114),
            enemies: Vec::new(),
            bullets: Vec::new(),
            reflects: Vec::new(),
            ghosts: Vec::new(),
            particles: ParticlePool3D::new(),
            death: DeathInfo::none(),
        };
        g.seed_scene();
        g
    }

    fn build_camera(&self) -> Camera3D {
        let mut cam = Camera3D::isometric();
        cam.yaw = CAM_YAW;
        cam.pitch = CAM_PITCH;
        cam.unit_px = 56.0;
        cam.zoom = self.zoom.cur;
        cam.target_zoom = self.zoom.target;
        cam.target = Vec3::new(
            (self.rx * 0.48).clamp(-3.2, 3.2),
            0.95,
            (self.rz * 0.32 - 0.15).clamp(-1.0, 0.9),
        );
        if self.shake > 0.005 {
            cam.shake = Vec2::new(
                (self.t * 58.0).sin() * self.shake * 7.5,
                (self.t * 47.0).cos() * self.shake * 5.0,
            );
        }
        cam
    }

    /// Maps screen-aligned 8-way input `(mx, my)` into exact horizontal XZ world direction
    /// aligned with the isometric camera so Right moves horizontally right, Up moves up,
    /// and W+D moves cleanly 45° diagonally up-right on screen!
    fn screen_input_to_world_xz(mx: f32, my: f32) -> (f32, f32) {
        let (sy, cy) = CAM_YAW.sin_cos();
        let wx = mx * cy - my * sy;
        let wz = mx * sy + my * cy;
        let len = wx.hypot(wz);
        if len > 1e-4 {
            (wx / len, wz / len)
        } else {
            (0.0, 0.0)
        }
    }

    fn effective_move_vec(&self) -> (f32, f32) {
        let up = self.held.up || self.tap_hold[0] > 0.0;
        let down = self.held.down || self.tap_hold[1] > 0.0;
        let left = self.held.left || self.tap_hold[2] > 0.0;
        let right = self.held.right || self.tap_hold[3] > 0.0;
        let mx = (right as i32 - left as i32) as f32;
        let my = (down as i32 - up as i32) as f32;
        let len = mx.hypot(my);
        if len > 1e-4 {
            (mx / len, my / len)
        } else {
            (0.0, 0.0)
        }
    }

    fn flash_banner(&mut self, msg: impl Into<String>, col: Rgb) {
        self.status_flash = msg.into();
        self.status_flash_t = 1.25;
        self.status_flash_col = col;
    }

    fn seed_scene(&mut self) {
        self.enemies.clear();
        self.bullets.clear();
        self.reflects.clear();
        self.ghosts.clear();
        self.particles.clear();

        self.rx = -1.4;
        self.rz = 0.35;
        self.rvx = 0.0;
        self.rvz = 0.0;
        self.face_x = 1.0;
        self.face_z = 0.0;

        self.enemies.push(Enemy {
            kind: EnemyKind::Gunner,
            x: 3.4,
            z: 0.45,
            vx: 0.0,
            vz: 0.0,
            face_x: -1.0,
            face_z: 0.0,
            hp: 1,
            aim_t: 0.55,
            fire_cd: 1.0,
            aim_tx: self.rx,
            aim_tz: self.rz,
            flash: 0.0,
            alive: true,
        });
        self.enemies.push(Enemy {
            kind: EnemyKind::ShieldMech,
            x: 4.5,
            z: -0.95,
            vx: 0.0,
            vz: 0.0,
            face_x: -1.0,
            face_z: 0.2,
            hp: 2,
            aim_t: 0.0,
            fire_cd: 2.0,
            aim_tx: self.rx,
            aim_tz: self.rz,
            flash: 0.0,
            alive: true,
        });
        self.enemies.push(Enemy {
            kind: EnemyKind::Blader,
            x: 2.2,
            z: 1.45,
            vx: 0.0,
            vz: 0.0,
            face_x: -1.0,
            face_z: -0.2,
            hp: 1,
            aim_t: 0.0,
            fire_cd: 1.65,
            aim_tx: self.rx,
            aim_tz: self.rz,
            flash: 0.0,
            alive: true,
        });
    }

    fn reset_run(&mut self) {
        self.phase = Phase::Playing;
        self.ever_played = true;
        self.show_help = false;
        self.rvx = 0.0;
        self.rvz = 0.0;
        self.run_phase = 0.0;
        self.tap_hold = [0.0; 4];
        self.slash_t = 0.0;
        self.slash_cd = 0.0;
        self.slash_parried = false;
        self.dash_t = 0.0;
        self.dash_cd = 0.0;
        self.ghost_cd = 0.0;
        self.hp = 3;
        self.invuln_t = 0.0;
        self.hit_flash = 0.0;
        self.chronos_on = false;
        self.chronos_energy = 100.0;
        self.style_pts = 20.0;
        self.combo = 0;
        self.combo_t = 0.0;
        self.wave = 1;
        self.wave_kills = 0;
        self.kills = 0;
        self.parries = 0;
        self.score = 0;
        self.hitstop = 0.0;
        self.shake = 0.0;
        self.wave_banner_t = 0.0;
        self.spawn_cd = 1.45;
        self.status_flash.clear();
        self.status_flash_t = 0.0;
        self.death = DeathInfo::none();
        self.seed_scene();
    }

    fn style_rank(&self) -> (&'static str, Rgb, Rgb) {
        if self.style_pts >= 92.0 {
            ("S+", rgb(255, 250, 224), rgb(246, 178, 76))
        } else if self.style_pts >= 74.0 {
            ("S", rgb(252, 224, 114), rgb(236, 148, 66))
        } else if self.style_pts >= 56.0 {
            ("A", rgb(246, 206, 102), rgb(198, 142, 62))
        } else if self.style_pts >= 38.0 {
            ("B", rgb(106, 222, 162), rgb(64, 168, 128))
        } else if self.style_pts >= 20.0 {
            ("C", rgb(106, 218, 246), rgb(66, 148, 198))
        } else {
            ("D", rgb(156, 168, 192), rgb(96, 108, 132))
        }
    }

    fn add_style(&mut self, amount: f32) {
        self.style_pts = (self.style_pts + amount).clamp(0.0, 100.0);
        self.combo += 1;
        self.combo_t = 4.4;
        self.chronos_energy = (self.chronos_energy + 16.0).min(100.0);
    }

    fn register_kill(&mut self, sfx: &mut Sfx) {
        self.kills += 1;
        self.wave_kills += 1;
        let need = 6 + self.wave * 2;
        if self.wave_kills >= need {
            self.wave_kills = 0;
            self.wave += 1;
            self.score += 350;
            self.best = self.best.max(self.score);
            self.hp = (self.hp + 1).min(3);
            self.chronos_energy = 100.0;
            self.wave_banner_t = 2.4;
            sfx.play(SfxKind::Win);
            let nw = self.wave;
            let msg = format!(
                "{} {} · +350 · +1 ♥",
                tr(self.lang, "ВОЛНА ЗАЧИЩЕНА!", "STAGE CLEAR! WAVE"),
                nw
            );
            self.flash_banner(msg, self.theme.gold);
        }
    }

    fn perform_dash(&mut self, sfx: &mut Sfx) {
        if self.dash_cd > 0.0 {
            return;
        }
        let (mx, my) = self.effective_move_vec();
        let (dx, dz) = if mx.hypot(my) > 0.1 {
            Self::screen_input_to_world_xz(mx, my)
        } else {
            (self.face_x, self.face_z)
        };
        let len = dx.hypot(dz).max(1e-4);
        self.face_x = dx / len;
        self.face_z = dz / len;
        self.dash_t = 0.24;
        self.dash_cd = 0.42;
        self.rvx = self.face_x * DASH_SPEED;
        self.rvz = self.face_z * DASH_SPEED;
        self.ghosts.push(AfterImage {
            x: self.rx,
            z: self.rz,
            ttl: 0.26,
            max_ttl: 0.26,
        });
        self.particles.spawn_sparks(
            &mut self.rng,
            Vec3::new(self.rx, 0.85, self.rz),
            12,
            rgb(112, 232, 255),
        );
        sfx.play(SfxKind::Boost);
    }

    fn perform_slash(&mut self, sfx: &mut Sfx) {
        if self.slash_cd > 0.0 {
            return;
        }
        // Orient toward active movement direction if player is pressing a direction!
        let (mx, my) = self.effective_move_vec();
        if mx.hypot(my) > 0.1 {
            let (wx, wz) = Self::screen_input_to_world_xz(mx, my);
            if wx.hypot(wz) > 0.1 {
                self.face_x = wx;
                self.face_z = wz;
            }
        }
        // Gentle auto-assist toward an immediate incoming bullet or adjacent foe when standing still.
        let mut dir_x = self.face_x;
        let mut dir_z = self.face_z;
        if mx.hypot(my) <= 0.1 {
            let mut best_d = 2.6f32;
            for b in &self.bullets {
                if b.alive && !b.reflected {
                    let d = (b.x - self.rx).hypot(b.z - self.rz);
                    if d < best_d {
                        best_d = d;
                        let n = d.max(1e-4);
                        dir_x = (b.x - self.rx) / n;
                        dir_z = (b.z - self.rz) / n;
                    }
                }
            }
        }
        let dlen = dir_x.hypot(dir_z).max(1e-4);
        self.face_x = dir_x / dlen;
        self.face_z = dir_z / dlen;

        self.slash_t = 0.22;
        self.slash_cd = 0.22;
        self.slash_parried = false;
        self.dash_t = 0.0;
        self.rvx = self.face_x * SLASH_LUNGE;
        self.rvz = self.face_z * SLASH_LUNGE;
        self.ghosts.push(AfterImage {
            x: self.rx,
            z: self.rz,
            ttl: 0.24,
            max_ttl: 0.24,
        });
        sfx.play(SfxKind::Slash);

        let arc_cx = self.rx + self.face_x * 1.15;
        let arc_cz = self.rz + self.face_z * 1.15;
        let mut parried_any = false;

        // 1. Deflect incoming bullets within generous parry reach!
        for i in 0..self.bullets.len() {
            if !self.bullets[i].alive || self.bullets[i].reflected {
                continue;
            }
            let bx = self.bullets[i].x;
            let bz = self.bullets[i].z;
            let d_arc = (bx - arc_cx).hypot(bz - arc_cz);
            let d_hero = (bx - self.rx).hypot(bz - self.rz);
            if d_arc < 1.95 || d_hero < 1.55 {
                let spd = self.bullets[i].vx.hypot(self.bullets[i].vz).max(4.5) * 1.65;
                self.bullets[i].reflected = true;
                self.bullets[i].vx = self.face_x * spd;
                self.bullets[i].vz = self.face_z * spd;
                self.bullets[i].ttl = 2.6;
                parried_any = true;
                self.parries += 1;
                self.add_style(22.0);
                let pts = 250 + self.combo as i64 * 25;
                self.score += pts;
                self.best = self.best.max(self.score);
                self.hitstop = 0.06;
                self.shake = 0.72;
                self.reflects.push(ReflectArc {
                    x: bx,
                    z: bz,
                    ttl: 0.30,
                    max_ttl: 0.30,
                });
                self.particles.spawn_sparks(
                    &mut self.rng,
                    Vec3::new(bx, 1.0, bz),
                    20,
                    rgb(255, 232, 118),
                );
            }
        }
        if parried_any {
            self.slash_parried = true;
            sfx.play(SfxKind::Deflect);
            self.flash_banner(
                tr(self.lang, "ОТРАЖЕНИЕ! +250", "DEFLECT! +250"),
                rgb(255, 228, 112),
            );
        }

        // 2. Slice enemies in directional 3D katana arc!
        let mut kill_count = 0usize;
        let mut blocked = false;
        let mut last_lbl: Option<(&str, Rgb)> = None;
        for i in 0..self.enemies.len() {
            if !self.enemies[i].alive {
                continue;
            }
            let ex = self.enemies[i].x;
            let ez = self.enemies[i].z;
            let efx = self.enemies[i].face_x;
            let efz = self.enemies[i].face_z;
            let ekind = self.enemies[i].kind;
            let dx = ex - self.rx;
            let dz = ez - self.rz;
            let dist = dx.hypot(dz);
            let fwd = dx * self.face_x + dz * self.face_z;
            if dist < 2.55 && fwd > -0.45 {
                // Shield Mech blocks frontal hits; flanking or dashing behind breaks it cleanly!
                let hitting_front_shield = ekind == EnemyKind::ShieldMech && {
                    let to_hero_x = -dx / dist.max(1e-4);
                    let to_hero_z = -dz / dist.max(1e-4);
                    (to_hero_x * efx + to_hero_z * efz) > 0.45
                };
                if hitting_front_shield {
                    self.enemies[i].flash = 0.14;
                    self.rvx = -self.face_x * 4.2;
                    self.rvz = -self.face_z * 4.2;
                    blocked = true;
                    sfx.play(SfxKind::Deflect);
                    self.particles.spawn_sparks(
                        &mut self.rng,
                        Vec3::new(ex + efx * 0.5, 1.0, ez + efz * 0.5),
                        14,
                        rgb(108, 234, 255),
                    );
                } else {
                    self.enemies[i].hp -= 1;
                    self.enemies[i].flash = 0.14;
                    if self.enemies[i].hp <= 0 || ekind == EnemyKind::ShieldMech {
                        self.enemies[i].alive = false;
                        kill_count += 1;
                        self.add_style(16.0);
                        let pts = match ekind {
                            EnemyKind::ShieldMech => 220,
                            EnemyKind::Blader => 200,
                            EnemyKind::Gunner => 150,
                        } + self.combo as i64 * 20;
                        self.score += pts;
                        self.best = self.best.max(self.score);
                        self.hitstop = 0.045;
                        self.shake = 0.62;
                        self.particles.spawn_sparks(
                            &mut self.rng,
                            Vec3::new(ex, 1.0, ez),
                            22,
                            rgb(255, 212, 108),
                        );
                        last_lbl = Some(match ekind {
                            EnemyKind::ShieldMech => (
                                tr(self.lang, "ЩИТ ПРОБИТ! +220", "FLANK BREAK! +220"),
                                rgb(108, 234, 255),
                            ),
                            EnemyKind::Blader => (
                                tr(self.lang, "КОНТРУДАР! +200", "COUNTER SLASH! +200"),
                                rgb(255, 224, 114),
                            ),
                            EnemyKind::Gunner => (
                                tr(self.lang, "РАЗРЕЗ! +150", "CLEAN CUT! +150"),
                                rgb(138, 238, 255),
                            ),
                        });
                    }
                }
            }
        }
        for _ in 0..kill_count {
            self.register_kill(sfx);
        }
        if blocked && kill_count == 0 {
            self.flash_banner(
                tr(
                    self.lang,
                    "ЩИТ! Зайди с фланга или рывок [Shift/Enter]",
                    "SHIELDED! Flank or Dash [Shift/Enter]",
                ),
                self.theme.warn,
            );
        } else if let Some((lbl, col)) = last_lbl {
            if !parried_any {
                self.flash_banner(lbl.to_string(), col);
            }
        }
    }

    fn take_damage(&mut self, cause: &str, tip: &str, sfx: &mut Sfx) {
        if self.invuln_t > 0.0 || self.dash_t > 0.0 || self.phase != Phase::Playing {
            return;
        }
        self.hp -= 1;
        self.combo = 0;
        self.style_pts = (self.style_pts - 24.0).max(0.0);
        self.invuln_t = 1.4;
        self.hit_flash = 0.18;
        self.hitstop = 0.06;
        self.shake = 0.95;
        self.particles.spawn_sparks(
            &mut self.rng,
            Vec3::new(self.rx, 1.0, self.rz),
            24,
            rgb(238, 78, 96),
        );
        if self.hp <= 0 {
            self.phase = Phase::GameOver;
            self.chronos_on = false;
            self.best = self.best.max(self.score);
            self.death = DeathInfo {
                cause: cause.to_string(),
                tip: tip.to_string(),
                spot: None,
            };
            sfx.play(SfxKind::Crash);
        } else {
            sfx.play(SfxKind::Hit);
            self.flash_banner(
                tr(self.lang, "-1 ♥ НЕУЯЗВИМОСТЬ", "-1 ♥ INVULNERABLE"),
                self.theme.bad,
            );
        }
    }

    fn spawn_enemy(&mut self) {
        let alive_cnt = self.enemies.iter().filter(|e| e.alive).count();
        if alive_cnt >= 6 {
            return;
        }
        let roll = self.rng.range_usize(0, 100);
        let kind = if roll < 48 {
            EnemyKind::Gunner
        } else if roll < 76 {
            EnemyKind::Blader
        } else {
            EnemyKind::ShieldMech
        };
        let from_right = self.rng.f32() < 0.55;
        let ex = if from_right {
            ARENA_MAX_X - 0.35
        } else {
            ARENA_MIN_X + 0.35
        };
        let ez = self.rng.range_f32(ARENA_MIN_Z + 0.3, ARENA_MAX_Z - 0.3);
        let dx = self.rx - ex;
        let dz = self.rz - ez;
        let len = dx.hypot(dz).max(1e-4);
        self.enemies.push(Enemy {
            kind,
            x: ex,
            z: ez,
            vx: 0.0,
            vz: 0.0,
            face_x: dx / len,
            face_z: dz / len,
            hp: if kind == EnemyKind::ShieldMech { 2 } else { 1 },
            aim_t: 0.0,
            fire_cd: self.rng.range_f32(0.85, 1.50),
            aim_tx: self.rx,
            aim_tz: self.rz,
            flash: 0.0,
            alive: true,
        });
    }
}

impl Game for KatanaZero {
    fn title(&self) -> &str {
        "Katana ZERO"
    }

    fn resize(&mut self, w: usize, h: usize) {
        self.w = w.max(40);
        self.h = h.max(16);
    }

    fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
    }

    fn set_lang(&mut self, lang: Lang) {
        self.lang = lang;
    }

    fn set_held_keys(&mut self, held: HeldKeys) {
        self.held = held;
    }

    fn on_stage_aim(&mut self, nx: f32, ny: f32) {
        if self.phase != Phase::Playing || ny < 0.08 || ny > 0.88 {
            return;
        }
        let cam = self.build_camera();
        let vw = self.last_view_w.get().max(1.0);
        let vh = self.last_view_h.get().max(1.0);
        if let Some(hit) = cam.screen_to_ground(nx * vw, ny * vh, vw, vh, 0.0) {
            let dx = hit.x - self.rx;
            let dz = hit.z - self.rz;
            let len = dx.hypot(dz);
            if len > 0.15 {
                self.face_x = dx / len;
                self.face_z = dz / len;
            }
        }
    }

    fn supports_ascii_3d(&self) -> bool {
        true
    }

    fn on_hit(&mut self, action: HitAction, sfx: &mut Sfx) {
        match action {
            HitAction::Key(k) => self.on_key(k, sfx),
            HitAction::Custom(1) => match self.phase {
                Phase::Start => self.on_key(Key::Space, sfx),
                Phase::GameOver => self.on_key(Key::Restart, sfx),
                Phase::Playing => self.perform_slash(sfx),
            },
            HitAction::Custom(2) => self.on_key(Key::Alt, sfx),
            HitAction::Custom(3) => self.on_key(Key::Dash, sfx),
            HitAction::Custom(5) => self.on_key(Key::Restart, sfx),
            HitAction::Cell(_, _) => self.on_key(Key::Space, sfx),
            _ => {}
        }
    }

    fn on_key(&mut self, key: Key, sfx: &mut Sfx) {
        if self.zoom.handle_key(key) {
            return;
        }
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
                // Smooth 8-way (including diagonal!) directional impulse + opposite-axis cancel
                Key::Up => {
                    self.tap_hold[0] = 0.20;
                    self.tap_hold[1] = 0.0;
                }
                Key::Down => {
                    self.tap_hold[1] = 0.20;
                    self.tap_hold[0] = 0.0;
                }
                Key::Left => {
                    self.tap_hold[2] = 0.20;
                    self.tap_hold[3] = 0.0;
                }
                Key::Right => {
                    self.tap_hold[3] = 0.20;
                    self.tap_hold[2] = 0.0;
                }
                Key::Space | Key::Action => self.perform_slash(sfx),
                Key::Dash | Key::Enter => self.perform_dash(sfx),
                Key::Alt => {
                    if !self.chronos_on && self.chronos_energy >= 12.0 {
                        self.chronos_on = true;
                        sfx.play(SfxKind::Slowmo);
                        self.flash_banner(
                            tr(
                                self.lang,
                                "ЗАМЕДЛЕНИЕ · ОТБИВАЙ ПУЛИ!",
                                "SLOW-MO · DEFLECT BULLETS!",
                            ),
                            rgb(112, 234, 255),
                        );
                    } else if self.chronos_on {
                        self.chronos_on = false;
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
        let dt = dt.clamp(0.0, 0.05);
        self.t += dt;
        let chronos_zoom = if self.phase == Phase::Playing && self.chronos_on {
            1.28
        } else {
            1.0
        };
        self.zoom.step_with_bias(dt, chronos_zoom);
        self.wave_banner_t = (self.wave_banner_t - dt).max(0.0);
        self.status_flash_t = (self.status_flash_t - dt).max(0.0);
        if self.show_help {
            return;
        }
        self.shake = (self.shake - dt * 4.2).max(0.0);

        for th in &mut self.tap_hold {
            *th = (*th - dt).max(0.0);
        }

        if self.phase == Phase::Start {
            // Live animated Ronin patrol showcase behind Start modal
            self.rx = (self.t * 0.48).sin() * 2.1;
            self.rz = 0.45 + (self.t * 0.30).cos() * 0.35;
            self.face_x = if (self.t * 0.48).cos() >= 0.0 { 1.0 } else { -1.0 };
            self.face_z = 0.15;
            self.run_phase += dt * 1.1;
            self.particles.step(dt);
            return;
        }
        if self.phase != Phase::Playing {
            self.particles.step(dt);
            return;
        }
        if self.hitstop > 0.0 {
            self.hitstop -= dt;
            return;
        }

        // Chronos energy & slow-mo time scale
        if self.chronos_on {
            self.chronos_energy -= dt * 26.0;
            if self.chronos_energy <= 0.0 {
                self.chronos_energy = 0.0;
                self.chronos_on = false;
            }
        } else {
            self.chronos_energy = (self.chronos_energy + dt * 19.0).min(100.0);
        }
        let world_dt = if self.chronos_on { dt * 0.30 } else { dt };

        self.particles.step(world_dt.max(dt * 0.55));
        self.invuln_t = (self.invuln_t - dt).max(0.0);
        self.hit_flash = (self.hit_flash - dt).max(0.0);
        self.slash_t = (self.slash_t - dt).max(0.0);
        self.slash_cd = (self.slash_cd - dt).max(0.0);
        self.dash_t = (self.dash_t - dt).max(0.0);
        self.dash_cd = (self.dash_cd - dt).max(0.0);

        // Dash trigger from held Shift key
        if self.held.dash && self.dash_cd <= 0.0 {
            self.perform_dash(sfx);
        }

        // True 8-way (including diagonal!) courtyard locomotion
        let (mx, my) = self.effective_move_vec();
        let moving = mx.hypot(my) > 0.1;
        if self.dash_t <= 0.0 && self.slash_t <= 0.05 {
            if moving {
                let (wx, wz) = Self::screen_input_to_world_xz(mx, my);
                let accel = (dt * 18.0).clamp(0.0, 1.0);
                self.rvx += (wx * WALK_SPEED - self.rvx) * accel;
                self.rvz += (wz * WALK_SPEED - self.rvz) * accel;
                // Smoothly turn Ronin toward 8-way movement direction
                let turn = (dt * 18.0).clamp(0.0, 1.0);
                let nfx = self.face_x + (wx - self.face_x) * turn;
                let nfz = self.face_z + (wz - self.face_z) * turn;
                let fl = nfx.hypot(nfz).max(1e-4);
                self.face_x = nfx / fl;
                self.face_z = nfz / fl;
            } else {
                let drag = (1.0 - dt * 14.0).clamp(0.0, 1.0);
                self.rvx *= drag;
                self.rvz *= drag;
            }
        } else {
            let drag = (1.0 - dt * 4.5).clamp(0.0, 1.0);
            self.rvx *= drag;
            self.rvz *= drag;
        }

        self.rx = (self.rx + self.rvx * dt).clamp(ARENA_MIN_X, ARENA_MAX_X);
        self.rz = (self.rz + self.rvz * dt).clamp(ARENA_MIN_Z, ARENA_MAX_Z);
        let speed = self.rvx.hypot(self.rvz);
        self.run_phase += dt * (0.35 + speed * 0.42);

        // Chronos / Dash / Slash afterimages
        self.ghost_cd -= dt;
        if (self.chronos_on || self.dash_t > 0.0 || self.slash_t > 0.0) && self.ghost_cd <= 0.0 {
            self.ghost_cd = 0.055;
            if self.ghosts.len() < 7 {
                self.ghosts.push(AfterImage {
                    x: self.rx,
                    z: self.rz,
                    ttl: 0.24,
                    max_ttl: 0.24,
                });
            }
        }
        for g in &mut self.ghosts {
            g.ttl -= dt;
        }
        self.ghosts.retain(|g| g.ttl > 0.0);

        for r in &mut self.reflects {
            r.ttl -= dt;
        }
        self.reflects.retain(|r| r.ttl > 0.0);

        if self.combo_t > 0.0 {
            self.combo_t -= dt;
            if self.combo_t <= 0.0 {
                self.combo = 0;
            }
        }
        self.style_pts = (self.style_pts - dt * 2.8).max(0.0);

        // Ambient courtyard embers
        if (self.t * 8.0) as i32 != ((self.t - dt) * 8.0) as i32 {
            self.particles
                .spawn_embers(&mut self.rng, Vec3::new(self.rx, 0.0, self.rz), 5.5, 1);
        }

        // Spawn enemies
        self.spawn_cd -= world_dt;
        if self.spawn_cd <= 0.0 {
            self.spawn_enemy();
            self.spawn_cd = (1.65 - self.kills as f32 * 0.025).clamp(0.80, 1.65);
        }

        // Enemy AI
        let rx = self.rx;
        let rz = self.rz;
        let w_boost = 1.0 + (self.wave - 1) as f32 * 0.08;
        let mut contact_hit: Option<(&str, &str)> = None;
        for e in &mut self.enemies {
            if !e.alive {
                continue;
            }
            e.flash = (e.flash - dt).max(0.0);
            let dx = rx - e.x;
            let dz = rz - e.z;
            let dist = dx.hypot(dz).max(1e-4);
            let dir_x = dx / dist;
            let dir_z = dz / dist;

            match e.kind {
                EnemyKind::Gunner => {
                    e.face_x = dir_x;
                    e.face_z = dir_z;
                    if dist > 4.6 {
                        e.x += dir_x * 1.55 * w_boost * world_dt;
                        e.z += dir_z * 1.25 * w_boost * world_dt;
                    } else if dist < 2.4 {
                        e.x -= dir_x * 1.15 * world_dt;
                        e.z -= dir_z * 0.95 * world_dt;
                    }
                    if e.aim_t > 0.0 {
                        e.aim_t -= world_dt;
                        if e.aim_t <= 0.0 {
                            let adx = e.aim_tx - e.x;
                            let adz = e.aim_tz - e.z;
                            let ad = adx.hypot(adz).max(1e-4);
                            let spd = 6.8 * w_boost.min(1.4);
                            self.bullets.push(Bullet {
                                x: e.x + (adx / ad) * 0.55,
                                z: e.z + (adz / ad) * 0.55,
                                vx: (adx / ad) * spd,
                                vz: (adz / ad) * spd,
                                reflected: false,
                                alive: true,
                                ttl: 3.2,
                            });
                            sfx.play(SfxKind::Laser);
                            e.fire_cd = self.rng.range_f32(1.45, 2.15);
                        }
                    } else {
                        e.fire_cd -= world_dt;
                        if e.fire_cd <= 0.0 {
                            e.aim_t = 0.72;
                            e.aim_tx = rx;
                            e.aim_tz = rz;
                        }
                    }
                }
                EnemyKind::ShieldMech => {
                    // Turns slowly so the player can flank/dash behind its shield!
                    let turn = (world_dt * 1.9).clamp(0.0, 1.0);
                    let nfx = e.face_x + (dir_x - e.face_x) * turn;
                    let nfz = e.face_z + (dir_z - e.face_z) * turn;
                    let nl = nfx.hypot(nfz).max(1e-4);
                    e.face_x = nfx / nl;
                    e.face_z = nfz / nl;
                    e.x += e.face_x * 1.35 * w_boost * world_dt;
                    e.z += e.face_z * 1.15 * w_boost * world_dt;
                    if dist < 0.95 && self.slash_t <= 0.0 {
                        contact_hit = Some((
                            tr(self.lang, "Таран щитовика", "Shield Mech Ram"),
                            tr(
                                self.lang,
                                "Обойди щитовика по диагонали или сделай рывок [Shift/Enter] за спину!",
                                "Circle diagonally around the Shield Mech or Dash [Shift/Enter] behind it!",
                            ),
                        ));
                    }
                }
                EnemyKind::Blader => {
                    if e.aim_t > 0.0 {
                        e.aim_t -= world_dt;
                        if e.aim_t <= 0.0 {
                            let adx = e.aim_tx - e.x;
                            let adz = e.aim_tz - e.z;
                            let ad = adx.hypot(adz).max(1e-4);
                            e.vx = (adx / ad) * 8.4 * w_boost.min(1.4);
                            e.vz = (adz / ad) * 8.4 * w_boost.min(1.4);
                            e.face_x = adx / ad;
                            e.face_z = adz / ad;
                            sfx.play(SfxKind::Slash);
                        }
                    } else {
                        e.x += e.vx * world_dt;
                        e.z += e.vz * world_dt;
                        let drag = (1.0 - world_dt * 2.6).clamp(0.0, 1.0);
                        e.vx *= drag;
                        e.vz *= drag;
                        if e.vx.hypot(e.vz) < 1.6 {
                            e.face_x = dir_x;
                            e.face_z = dir_z;
                            e.x += dir_x * 1.95 * w_boost * world_dt;
                            e.z += dir_z * 1.65 * w_boost * world_dt;
                            e.fire_cd -= world_dt;
                            if e.fire_cd <= 0.0 && dist < 4.5 {
                                e.aim_t = 0.56;
                                e.aim_tx = rx;
                                e.aim_tz = rz;
                                e.fire_cd = 1.80;
                            }
                        }
                    }
                    if dist < 0.85 && self.slash_t <= 0.0 {
                        contact_hit = Some((
                            tr(self.lang, "Рывок ассасина", "Assassin Lunge"),
                            tr(
                                self.lang,
                                "Когда видишь [!] — руби навстречу [Space] или уклонись рывком [Shift/Enter]!",
                                "When you see [!] — counter-slash [Space] or evade Dash [Shift/Enter]!",
                            ),
                        ));
                    }
                }
            }
            e.x = e.x.clamp(ARENA_MIN_X, ARENA_MAX_X);
            e.z = e.z.clamp(ARENA_MIN_Z, ARENA_MAX_Z);
        }
        // Keep enemies cleanly separated so silhouettes never collapse into a single overlapping stack.
        let elen = self.enemies.len();
        for i in 0..elen {
            if !self.enemies[i].alive {
                continue;
            }
            for j in (i + 1)..elen {
                if !self.enemies[j].alive {
                    continue;
                }
                let dx = self.enemies[j].x - self.enemies[i].x;
                let dz = self.enemies[j].z - self.enemies[i].z;
                let d = dx.hypot(dz);
                if d < 1.25 {
                    let (nx, nz) = if d > 1e-3 { (dx / d, dz / d) } else { (1.0, 0.0) };
                    let push = (1.25 - d) * 0.5 * (world_dt * 6.0).min(0.4);
                    self.enemies[i].x = (self.enemies[i].x - nx * push).clamp(ARENA_MIN_X, ARENA_MAX_X);
                    self.enemies[i].z = (self.enemies[i].z - nz * push).clamp(ARENA_MIN_Z, ARENA_MAX_Z);
                    self.enemies[j].x = (self.enemies[j].x + nx * push).clamp(ARENA_MIN_X, ARENA_MAX_X);
                    self.enemies[j].z = (self.enemies[j].z + nz * push).clamp(ARENA_MIN_Z, ARENA_MAX_Z);
                }
            }
        }
        if let Some((cause, tip)) = contact_hit {
            self.take_damage(cause, tip, sfx);
        }

        // Bullets update & hit checks
        let mut bullet_hit = false;
        let mut reflected_kills = 0usize;
        for bi in 0..self.bullets.len() {
            if !self.bullets[bi].alive {
                continue;
            }
            self.bullets[bi].x += self.bullets[bi].vx * world_dt;
            self.bullets[bi].z += self.bullets[bi].vz * world_dt;
            self.bullets[bi].ttl -= world_dt;
            let bx = self.bullets[bi].x;
            let bz = self.bullets[bi].z;
            if self.bullets[bi].ttl <= 0.0
                || bx < ARENA_MIN_X - 2.0
                || bx > ARENA_MAX_X + 2.0
                || bz < ARENA_MIN_Z - 2.0
                || bz > ARENA_MAX_Z + 2.0
            {
                self.bullets[bi].alive = false;
                continue;
            }
            if self.bullets[bi].reflected {
                for ei in 0..self.enemies.len() {
                    if self.enemies[ei].alive && (self.enemies[ei].x - bx).hypot(self.enemies[ei].z - bz) < 0.95 {
                        let ex = self.enemies[ei].x;
                        let ez = self.enemies[ei].z;
                        self.enemies[ei].alive = false;
                        self.bullets[bi].alive = false;
                        reflected_kills += 1;
                        self.add_style(24.0);
                        self.score += 300 + self.combo as i64 * 30;
                        self.best = self.best.max(self.score);
                        self.shake = 0.65;
                        self.particles.spawn_sparks(
                            &mut self.rng,
                            Vec3::new(ex, 1.0, ez),
                            20,
                            rgb(112, 238, 255),
                        );
                        break;
                    }
                }
            } else if (bx - self.rx).hypot(bz - self.rz) < 0.68 {
                self.bullets[bi].alive = false;
                bullet_hit = true;
            }
        }
        for _ in 0..reflected_kills {
            self.register_kill(sfx);
            sfx.play(SfxKind::Win);
            self.flash_banner(
                tr(self.lang, "РИКОШЕТ! +300", "RICOCHET KILL! +300"),
                rgb(112, 238, 255),
            );
        }
        if bullet_hit {
            self.take_damage(
                tr(self.lang, "Попадание пули", "Struck by Bullet"),
                tr(
                    self.lang,
                    "Руби золотую пулю [Space], когда вокруг неё горит голубое кольцо, или замедли [X]!",
                    "Slash golden bullets [Space] inside the cyan parry ring, or toggle Chronos [X]!",
                ),
                sfx,
            );
        }

        self.enemies.retain(|e| e.alive);
        self.bullets.retain(|b| b.alive);
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let th = self.theme;
        canvas.clear(th.bg);
        let (rank_str, rank_col, _) = self.style_rank();
        draw_top_stats(
            canvas,
            &th,
            "KATANA ZERO",
            &[
                ("Очки", fmt_num(self.score), th.gold),
                ("Волна", self.wave.to_string(), th.accent2),
                ("Ранг", rank_str.to_string(), rank_col),
                ("Рекорд", fmt_num(self.best), th.text),
            ],
            Some((self.hp, 3)),
        );
        let title = "KATANA ZERO 3D";
        let tw = measure_big(title, 1);
        draw_big(
            canvas,
            (canvas.pw as i32 - tw) / 2,
            canvas.ph as i32 / 2 - 4,
            title,
            1,
            1,
            th.accent,
            th.accent2,
            true,
        );
        if self.phase == Phase::Start {
            draw_start_card(
                canvas,
                &th,
                "KATANA ZERO",
                "8-way Ronin Courtyard Action",
                &[
                    ("РОНИН", th.accent, "Свободное 8-направленное движение и слэш"),
                    ("CHRONOS", th.accent2, "Замедление ×0.3 и отражение пуль"),
                ],
                &[("WASD", "Бег 8 сторон"), ("Space", "Удар"), ("Shift/Enter", "Рывок"), ("X", "Chronos")],
                self.t,
            );
        } else if self.phase == Phase::GameOver {
            draw_gameover_card(
                canvas,
                &th,
                "BLADE SHATTERED",
                &self.death.cause,
                &self.death.tip,
                &format!("Score: {} · Wave: {} · Parries: {}", fmt_num(self.score), self.wave, self.parries),
                false,
                None,
                self.t,
            );
        }
        if self.show_help {
            draw_help_card(
                canvas,
                &th,
                "KATANA ZERO",
                &[
                    "WASD / Arrows: free 8-way (including diagonal!) courtyard movement.",
                    "Space / Click: directional katana slash & deflect bullets.",
                    "Shift / Enter: invulnerable 8-way evade dash. X: Chronos 0.3x slow-mo.",
                ],
            );
        }
    }

    fn render_scene(&self, scene: &mut AsciiScene) {
        self.last_view_w.set(scene.view_w);
        self.last_view_h.set(scene.view_h);
        let th = self.theme;
        let lang = self.lang;
        let chronos = self.chronos_on && self.phase == Phase::Playing;
        scene.bg = if chronos {
            lerp_rgb(th.bg, rgb(10, 22, 42), 0.55)
        } else {
            rgb(9, 9, 13)
        };

        // 1. Isometric Courtyard Camera tracking the Ronin smoothly
        scene.camera = self.build_camera();

        // 2. Nocturnal Moonlight + Chronos Sapphire Shift
        scene.light_rig.key_dir = Vec3::new(-0.74, 0.56, 0.36).normalize();
        scene.light_rig.key_color = if chronos {
            rgb(154, 218, 255)
        } else {
            rgb(234, 238, 250)
        };
        scene.light_rig.key_intensity = if chronos { 1.04 } else { 0.96 };
        scene.light_rig.ambient_color = if chronos {
            rgb(52, 98, 152)
        } else {
            rgb(88, 96, 130)
        };
        scene.light_rig.ambient_intensity = 0.30;
        scene.light_rig.shadow_tint = if chronos {
            rgb(52, 86, 132)
        } else {
            rgb(134, 72, 74)
        };

        // 3. Glowing Gothic Hall Window Lights + Soft Atmospheric Bloom Pools!
        let bay_w = 3.35f32;
        let win_col = if chronos {
            rgb(138, 224, 255)
        } else {
            rgb(255, 194, 92)
        };
        for bay in -2..=2 {
            let wx = (bay as f32 + 0.5) * bay_w;
            let flick = 0.93 + 0.07 * (self.t * 2.9 + bay as f32 * 1.7).sin();
            let glow_pos = Vec3::new(wx, 1.55, -2.55);
            scene.add_light(PointLight {
                pos: glow_pos,
                color: win_col,
                radius: 5.2,
                intensity: 1.25 * flick,
            });
            scene.emit_world_glow(glow_pos, 2.25, win_col, 0.22 * flick);
        }

        // 4. Cast Floor Shadows (Ronin, flanking trees, and every enemy)
        let ronin_pos = Vec3::new(self.rx, 0.0, self.rz);
        scene.add_shadow(ShadowCaster {
            pos: ronin_pos,
            radius: 0.92,
            height: 2.35,
        });
        scene.add_shadow(ShadowCaster {
            pos: Vec3::new(-5.8, 0.0, -1.55),
            radius: 1.45,
            height: 2.9,
        });
        scene.add_shadow(ShadowCaster {
            pos: Vec3::new(6.1, 0.0, -1.65),
            radius: 1.35,
            height: 2.7,
        });
        for e in self.enemies.iter().filter(|e| e.alive) {
            scene.add_shadow(ShadowCaster {
                pos: Vec3::new(e.x, 0.0, e.z),
                radius: if e.kind == EnemyKind::ShieldMech { 0.85 } else { 0.68 },
                height: 2.0,
            });
        }

        // 5. Dynamic Katana Light + Active Slash / Parry Glow
        let slash_norm = (self.slash_t / 0.22).clamp(0.0, 1.0);
        let blade_col = if self.slash_parried && slash_norm > 0.05 {
            rgb(255, 234, 118)
        } else if chronos {
            rgb(118, 236, 255)
        } else {
            rgb(255, 202, 112)
        };
        let blade_light = ronin_pos.add(Vec3::new(self.face_x * 0.65, 1.1, self.face_z * 0.65));
        scene.add_light(PointLight {
            pos: blade_light,
            color: blade_col,
            radius: if slash_norm > 0.05 { 5.4 } else { 3.8 },
            intensity: if slash_norm > 0.05 { 1.9 } else { 1.0 },
        });
        scene.emit_world_glow(
            blade_light,
            if slash_norm > 0.05 { 1.65 } else { 0.82 },
            blade_col,
            if slash_norm > 0.05 { 0.26 } else { 0.08 },
        );

        // 6. Edge-to-Edge Analytic Raycasted Courtyard + Gothic Hall + Windows + Roof + Iron Fence!
        scene.backdrop = Some(WorldBackdrop::Courtyard {
            z_wall: -3.05,
            z_fence: 2.95,
            wall_h: 3.45,
            floor_col: if chronos { rgb(146, 178, 212) } else { rgb(164, 170, 196) },
            wall_col: if chronos { rgb(104, 134, 172) } else { rgb(126, 134, 168) },
            window_col: win_col,
            fence_col: rgb(134, 142, 204),
            finial_col: th.gold,
            pulse: self.t,
        });

        // 7. Flanking Swaying Turquoise Foliage Trees
        let tree_l = mesh_tree(self.t, rgb(118, 228, 190), rgb(104, 92, 86));
        scene.emit_mesh(&tree_l, Vec3::new(-5.8, 0.0, -1.55), 0.2, 1.14, 0.86, None);
        let tree_r = mesh_tree(self.t + 1.8, rgb(104, 214, 182), rgb(96, 86, 82));
        scene.emit_mesh(&tree_r, Vec3::new(6.1, 0.0, -1.65), -0.4, 1.02, 0.82, None);

        // 8. Playable 3D Ronin + Subtle Stance Ring + Directional Slash Arc + Afterimages!
        let ronin_yaw = (-self.face_z).atan2(self.face_x);

        // Subtle crisp ground stance chevron showing exact Ronin facing direction!
        let tip_p = ronin_pos.add(Vec3::new(self.face_x * 0.88, 0.08, self.face_z * 0.88));
        emit_glyph_3d(scene, tip_p, b'>', blade_col, 0.92, 215, 0.0, 0.0);

        for g in self.ghosts.iter().rev().take(4) {
            let f = (g.ttl / g.max_ttl.max(0.01)).clamp(0.0, 1.0);
            emit_ring_3d(
                scene,
                Vec3::new(g.x, 0.82, g.z),
                0.44,
                0.30,
                8,
                b':',
                rgb(108, 230, 255),
                0.85,
                (f * 185.0) as u8,
            );
        }

        let invuln_flash = self.invuln_t > 0.0 && ((self.t * 16.0) as i32 % 2 == 0);
        let cloak_col = if self.hit_flash > 0.0 {
            rgb(255, 248, 238)
        } else if invuln_flash {
            rgb(112, 224, 255)
        } else if self.dash_t > 0.0 {
            rgb(142, 228, 255)
        } else {
            rgb(232, 236, 248)
        };
        let ronin = mesh_ronin(self.run_phase, slash_norm, cloak_col, blade_col);
        let r_scale = if self.dash_t > 0.0 { 1.08 } else { 1.24 };
        scene.emit_mesh(&ronin, ronin_pos, ronin_yaw, r_scale, 0.74, None);

        if slash_norm > 0.02 {
            let arc_col = if self.slash_parried {
                rgb(255, 228, 112)
            } else {
                rgb(124, 238, 255)
            };
            let arc = mesh_katana_arc(slash_norm, arc_col);
            scene.emit_mesh(&arc, ronin_pos, ronin_yaw, 1.24, 0.84, None);
        }

        for r in &self.reflects {
            let p = 1.0 - (r.ttl / r.max_ttl.max(0.01)).clamp(0.0, 1.0);
            let rp = Vec3::new(r.x, 0.95, r.z);
            emit_ring_3d(
                scene,
                rp,
                0.55 + p * 1.4,
                0.45 + p * 1.15,
                14,
                b'*',
                rgb(255, 228, 114),
                1.0,
                ((1.0 - p) * 245.0) as u8,
            );
            scene.emit_world_glow(rp, 1.6, rgb(255, 226, 110), 0.34 * (1.0 - p));
        }

        // 9. Distinct High-Contrast 3D Enemies + Laser Sightlines + Energy Shields
        for e in self.enemies.iter().filter(|e| e.alive).take(6) {
            let ep = Vec3::new(e.x, 0.0, e.z);
            let eyaw = (-e.face_z).atan2(e.face_x);
            let tint = if e.flash > 0.0 {
                Some(rgb(255, 252, 242))
            } else {
                None
            };
            match e.kind {
                EnemyKind::Gunner => {
                    let m = mesh_humanoid(
                        self.t * 0.7 + e.x * 0.4,
                        rgb(224, 112, 128),
                        rgb(255, 212, 98),
                    );
                    scene.emit_mesh(&m, ep, eyaw, 1.06, 0.78, tint);
                }
                EnemyKind::ShieldMech => {
                    let m = mesh_humanoid(
                        self.t * 0.5 + e.x * 0.3,
                        rgb(238, 146, 86),
                        rgb(255, 224, 118),
                    );
                    scene.emit_mesh(&m, ep, eyaw, 1.22, 0.82, tint);
                    let sh_x = ep.x + e.face_x * 0.68;
                    let sh_z = ep.z + e.face_z * 0.68;
                    for sy in 0..4 {
                        scene.emit_world_cell(WorldCell {
                            pos: Vec3::new(sh_x, 0.28 + sy as f32 * 0.40, sh_z),
                            normal: Vec3::new(e.face_x, 0.0, e.face_z).normalize(),
                            base_color: rgb(104, 236, 255),
                            ramp: MaterialRamp::Emissive,
                            emissive: 0.92,
                            glyph_override: Some(b'|'),
                            scale_mul: 0.96,
                        });
                    }
                    scene.emit_world_glow(Vec3::new(sh_x, 0.9, sh_z), 1.0, rgb(104, 232, 255), 0.24);
                }
                EnemyKind::Blader => {
                    let m = mesh_drone(
                        self.t + e.x * 0.3,
                        rgb(242, 82, 112),
                        rgb(255, 234, 124),
                    );
                    scene.emit_mesh(&m, ep.add(Vec3::new(0.0, 0.95, 0.0)), eyaw, 1.24, 0.84, tint);
                    scene.emit_world_glow(ep.add(Vec3::new(0.0, 0.95, 0.0)), 0.95, rgb(242, 82, 112), 0.22);
                }
            }

            if e.aim_t > 0.0 {
                let target_p = Vec3::new(e.aim_tx, 0.95, e.aim_tz);
                let lcol = if e.aim_t < 0.24 {
                    rgb(255, 244, 152)
                } else {
                    rgb(252, 194, 78)
                };
                emit_line_3d(scene, ep.add(Vec3::new(0.0, 1.1, 0.0)), target_p, 11, b'-', lcol, 0.74, 225);
                emit_glyph_3d(scene, ep.add(Vec3::new(0.0, 2.05, 0.0)), b'!', rgb(255, 232, 108), 1.3, 255, 0.65, 0.26);
            }
        }

        // 10. Glowing Deflectable Bullets + Chronos Trajectories + Parry Ring Indicator
        for (bi, b) in self.bullets.iter().filter(|b| b.alive).enumerate() {
            let bp = Vec3::new(b.x, 0.95, b.z);
            let tail = Vec3::new(b.x - b.vx * 0.08, 0.95, b.z - b.vz * 0.08);
            let col = if b.reflected {
                rgb(108, 238, 255)
            } else {
                rgb(255, 214, 88)
            };
            if bi < 4 {
                scene.add_light(PointLight {
                    pos: bp,
                    color: col,
                    radius: 2.8,
                    intensity: 1.15,
                });
            }
            emit_line_3d(scene, tail, bp, 4, b'=', col, 0.82, 240);
            emit_glyph_3d(scene, bp, b'*', rgb(255, 252, 238), 1.15, 255, 0.9, 0.34);

            if chronos && !b.reflected {
                let pred = Vec3::new(b.x + b.vx * 0.45, 0.95, b.z + b.vz * 0.45);
                emit_line_3d(scene, bp, pred, 9, b'.', rgb(252, 214, 96), 0.72, 190);
            }
            let dist_to_hero = (b.x - self.rx).hypot(b.z - self.rz);
            if !b.reflected && dist_to_hero < 2.65 {
                let pr = 0.56 + 0.14 * (self.t * 18.0).sin();
                emit_ring_3d(scene, bp, pr, pr * 0.78, 10, b'+', rgb(118, 242, 255), 0.85, 245);
            }
        }

        // 11. 3D Sparks & Drifting Embers
        self.particles.render(scene);

        // 12. Playfield Click Target (pushed BEFORE HUD buttons so HUD sits on top!)
        scene.push_hit(HitRegion {
            x: 0.0,
            y: 0.08,
            w: 1.0,
            h: 0.82,
            action: HitAction::Custom(1),
            hover_label: Some(tr(lang, "Удар катаной", "Katana Slash").to_string()),
        });

        // 13. Bilingual Top Bar + Chronos Gauge + Crisp Single-Width Action Dock
        let narrow_tty = scene.tty_grid.is_some_and(|(c, _)| c < 100);
        let (rank_str, r_col, _) = self.style_rank();
        let top_left = if narrow_tty {
            format!("KATANA ZERO {} [{}]", hp_hearts(self.hp, 3), rank_str)
        } else {
            format!("KATANA ZERO  {}  [{}]", hp_hearts(self.hp, 3), rank_str)
        };
        let top_center = if narrow_tty {
            format!(
                "{}:{} · W{} · ×{} · {}%",
                tr(lang, "Счёт", "Pts"),
                fmt_num(self.score),
                self.wave,
                self.combo,
                self.chronos_energy as i32
            )
        } else {
            format!(
                "{}: {}  ·  {}: {}  ·  {}: ×{}  ·  CHRONOS {}%",
                tr(lang, "Очки", "Score"),
                fmt_num(self.score),
                tr(lang, "Волна", "Wave"),
                self.wave,
                tr(lang, "Комбо", "Combo"),
                self.combo,
                self.chronos_energy as i32
            )
        };
        let top_right = if narrow_tty {
            format!(
                "{} {} · {}%",
                tr(lang, "Рек:", "Best:"),
                fmt_num(self.best),
                (self.zoom.cur * 100.0).round() as i32
            )
        } else {
            format!(
                "{} {}  ·  {}%",
                tr(lang, "Рекорд:", "Best:"),
                fmt_num(self.best),
                (self.zoom.cur * 100.0).round() as i32
            )
        };
        CardHud::top_bar(scene, th, top_left, top_center, top_right);

        // Chronos meter + Style Rank framed cleanly inside a compact borderless HUD pill
        // (borderless avoids 2-row TTY side-accent artifacts while staying sleek on GPU).
        scene.hud_box(HudBox {
            x: 0.015,
            y: 0.084,
            w: 0.270,
            h: 0.044,
            bg: rgb(14, 17, 27),
            border: None,
            alpha: 0.88,
            radius: 5.0,
        });
        let cfrac = (self.chronos_energy / 100.0).clamp(0.0, 1.0);
        scene.hud_box(HudBox {
            x: 0.025,
            y: 0.098,
            w: 0.135,
            h: 0.016,
            bg: rgb(24, 30, 46),
            border: None,
            alpha: 0.95,
            radius: 2.0,
        });
        if cfrac > 0.01 {
            scene.hud_box(HudBox {
                x: 0.025,
                y: 0.098,
                w: 0.135 * cfrac,
                h: 0.016,
                bg: if chronos { rgb(146, 240, 255) } else { rgb(86, 194, 238) },
                border: None,
                alpha: 0.95,
                radius: 2.0,
            });
        }
        scene.hud_text(HudText {
            x: 0.172,
            y: 0.106,
            text: if chronos {
                "CHRONOS ×0.3".to_string()
            } else {
                format!("{}: {}", tr(lang, "РАНГ", "RANK"), rank_str)
            },
            color: if chronos { rgb(146, 240, 255) } else { r_col },
            size: 11.5,
            bold: true,
            align: HudAlign::Left,
        });

        // Action Feedback / Stage Clear Toast Banner
        if (self.wave_banner_t > 0.0 || self.status_flash_t > 0.0) && self.phase == Phase::Playing {
            let banner_txt = if self.wave_banner_t > 0.0 {
                format!(
                    "{} {}  ·  +350  ·  +1 ♥",
                    tr(lang, "ВОЛНА ЗАЧИЩЕНА! ЭТАП", "STAGE CLEAR! WAVE"),
                    self.wave
                )
            } else {
                self.status_flash.clone()
            };
            let banner_col = if self.wave_banner_t > 0.0 {
                th.gold
            } else {
                self.status_flash_col
            };
            scene.hud_box(HudBox {
                x: 0.315,
                y: 0.084,
                w: 0.37,
                h: 0.044,
                bg: rgb(16, 20, 32),
                border: Some(banner_col),
                alpha: 0.88,
                radius: 6.0,
            });
            scene.hud_text(HudText {
                x: 0.50,
                y: 0.106,
                text: banner_txt,
                color: banner_col,
                size: 13.0,
                bold: true,
                align: HudAlign::Center,
            });
        }

        // Bottom Dock + Single-Width Safe Clickable Action Buttons (zero emoji border shift!)
        draw_bottom_dock_3d(scene, th);
        let by = 0.917;
        let bh = 0.056;
        scene.hud_button(
            0.025,
            by,
            0.22,
            bh,
            tr(lang, "✦ УДАР [Space]", "✦ SLASH [Space]"),
            HitAction::Custom(1),
            th.accent,
            slash_norm > 0.05,
        );
        scene.hud_button(
            0.255,
            by,
            0.22,
            bh,
            if chronos {
                tr(lang, "◈ ХРОНОС ВКЛ [X]", "◈ CHRONOS ON [X]")
            } else {
                tr(lang, "◈ ХРОНОС [X]", "◈ CHRONOS [X]")
            },
            HitAction::Custom(2),
            rgb(106, 222, 248),
            chronos,
        );
        scene.hud_button(
            0.485,
            by,
            0.23,
            bh,
            if narrow_tty {
                tr(lang, "» РЫВОК [Shift]", "» DASH [Shift]")
            } else {
                tr(lang, "» РЫВОК [Shift/Enter]", "» DASH [Shift/Enter]")
            },
            HitAction::Custom(3),
            th.accent2,
            self.dash_t > 0.0,
        );
        scene.hud_button(
            0.725,
            by,
            0.19,
            bh,
            tr(lang, "↻ ЗАНОВО [R]", "↻ RESTART [R]"),
            HitAction::Custom(5),
            th.muted,
            false,
        );
        scene.hud_button(
            0.925,
            by,
            0.05,
            bh,
            "?",
            HitAction::Key(Key::Help),
            th.accent2,
            self.show_help,
        );

        // 14. Bilingual Start / GameOver / Help Overlays
        if self.phase == Phase::Start {
            let tips = [
                tr(
                    lang,
                    "[WASD / Стрелки] Свободный бег во все 8 сторон (включая диагонали!)",
                    "[WASD / Arrows] Smooth 8-way courtyard movement (including diagonals!)",
                ),
                tr(
                    lang,
                    "[Space / Клик] Удар катаной и отражение пуль  ·  [Shift/Enter] Рывок  ·  [X] Хронос",
                    "[Space / Click] Katana slash & deflect bullets  ·  [Shift/Enter] Dash  ·  [X] Chronos",
                ),
            ];
            draw_start_overlay_3d(
                scene,
                th,
                lang,
                "KATANA ZERO",
                tr(
                    lang,
                    "Ночной дворик Ронина — ходи во все стороны, руби врагов и отражай пули!",
                    "Moonlit Ronin courtyard — roam freely in 8 directions, slash & parry!",
                ),
                &tips,
            );
        } else if self.phase == Phase::GameOver {
            let stats_line = format!(
                "{}: {}  ·  {}: {}  ·  {}: {}  ·  {}: {}",
                tr(lang, "Счёт", "Score"),
                fmt_num(self.score),
                tr(lang, "Волна", "Wave"),
                self.wave,
                tr(lang, "Ранг", "Rank"),
                rank_str,
                tr(lang, "Отражений", "Parries"),
                self.parries
            );
            draw_gameover_overlay_3d(
                scene,
                th,
                lang,
                tr(lang, "КЛИНОК СЛОМАН", "BLADE SHATTERED"),
                &self.death.cause,
                &self.death.tip,
                &stats_line,
            );
        }

        if self.show_help {
            let lines = [
                tr(
                    lang,
                    "• [WASD / Стрелки] — свободное 8-направленное движение по дворику (включая диагонали!).",
                    "• [WASD / Arrows] — free 8-way movement across the courtyard (including diagonals!).",
                ),
                tr(
                    lang,
                    "• [Space / Клик] — удар катаной в сторону движения или курсора. Отбивай пули в голубом кольце!",
                    "• [Space / Click] — katana slash toward movement or cursor. Deflect bullets in the cyan ring!",
                ),
                tr(
                    lang,
                    "• [Shift / Enter] — неуязвимый рывок в любую из 8 сторон (заходи за спину щитовикам!).",
                    "• [Shift / Enter] — invulnerable 8-way dash (slip past bullets and behind Shield Mechs!).",
                ),
                tr(
                    lang,
                    "• [X] — Chronos замедляет время ×0.3 и приближает камеру. [+/- / Колесо] — зум.",
                    "• [X] — Chronos slows time to 0.3× and zooms camera. [+/- / Scroll] — smooth zoom.",
                ),
            ];
            draw_help_overlay_3d(
                scene,
                th,
                lang,
                tr(lang, "ПРАВИЛА · KATANA ZERO", "RULES · KATANA ZERO"),
                &lines,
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

pub fn create_katana_zero(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(KatanaZero::new(w, h))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::HeldKeys;

    #[test]
    fn enter_triggers_legacy_tty_dash_without_regressing_controls() {
        let mut sfx = Sfx::new(false);
        let mut kz = KatanaZero::new(120, 40);

        // Enter on Start enters Playing without firing a premature dash.
        kz.on_key(Key::Enter, &mut sfx);
        assert!(kz.phase == Phase::Playing);
        assert_eq!(kz.dash_t, 0.0);

        // Help overlay consumes Enter without triggering dash.
        kz.on_key(Key::Help, &mut sfx);
        assert!(kz.show_help);
        kz.on_key(Key::Enter, &mut sfx);
        assert!(!kz.show_help);
        assert_eq!(kz.dash_t, 0.0);

        // Diagonal held keys + Enter triggers an 8-way dash cleanly.
        let start_x = kz.rx;
        let start_z = kz.rz;
        kz.set_held_keys(HeldKeys {
            up: true,
            right: true,
            ..Default::default()
        });
        kz.on_key(Key::Enter, &mut sfx);
        assert!(kz.dash_t > 0.2, "Enter should start dash during Playing");
        assert!(kz.dash_cd > 0.3, "Enter dash should apply cooldown");
        for _ in 0..8 {
            kz.step(1.0 / 60.0, &mut sfx);
        }
        assert!(
            (kz.rx - start_x).hypot(kz.rz - start_z) > 0.8,
            "Enter dash should propel Ronin rapidly across courtyard"
        );

        // Cooldown expires, then Shift (Key::Dash), Space (Slash), and Alt (Chronos) still work.
        kz.set_held_keys(HeldKeys::default());
        for _ in 0..30 {
            kz.step(1.0 / 60.0, &mut sfx);
        }
        assert_eq!(kz.dash_cd, 0.0);

        kz.on_key(Key::Dash, &mut sfx);
        assert!(kz.dash_t > 0.2, "Key::Dash (Shift) must still dash");

        kz.on_key(Key::Space, &mut sfx);
        assert!(kz.slash_t > 0.1, "Space must still slash cleanly");
        assert_eq!(kz.dash_t, 0.0, "Slash cancels active dash as designed");

        kz.on_key(Key::Alt, &mut sfx);
        assert!(kz.chronos_on, "Alt (X) must still toggle Chronos");

        // Same-frame reversal (Left -> Right) + Enter dashes strictly in the new Right direction.
        kz.dash_cd = 0.0;
        kz.dash_t = 0.0;
        kz.set_held_keys(HeldKeys { left: true, ..Default::default() });
        kz.on_key(Key::Left, &mut sfx);
        kz.step(1.0 / 60.0, &mut sfx);
        kz.set_held_keys(HeldKeys { right: true, ..Default::default() });
        kz.on_key(Key::Right, &mut sfx);
        kz.on_key(Key::Enter, &mut sfx);
        let (exp_wx, exp_wz) = KatanaZero::screen_input_to_world_xz(1.0, 0.0);
        let face_dot = kz.face_x * exp_wx + kz.face_z * exp_wz;
        let vel_proj = kz.rvx * exp_wx + kz.rvz * exp_wz;
        assert!(
            face_dot > 0.99 && vel_proj > 10.0,
            "Reversed Right + Enter must dash right, got dot={}, vel_proj={}",
            face_dot,
            vel_proj
        );

        // GameOver consumes Enter to restart without firing a premature dash.
        kz.phase = Phase::GameOver;
        kz.dash_t = 0.0;
        kz.dash_cd = 0.0;
        kz.on_key(Key::Enter, &mut sfx);
        assert!(kz.phase == Phase::Playing, "Enter on GameOver must restart run");
        assert_eq!(kz.dash_t, 0.0, "Restart via Enter must not immediately dash");
    }
}
