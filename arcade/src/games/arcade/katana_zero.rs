//! Game 2: Katana ZERO — 32/64-Bit HD zoomed-out neo-noir rooftop action with
//! megacity parallax, glowing neon signs, anti-aliased rain & wet specular reflections,
//! articulated HD Cyber-Samurai with Chronos slow-mo afterimage ghosts, smooth crescent
//! `aa_line_hd` slash arcs, Phong parryable bullets with parry ring indicator, balconies & waves!

use crate::audio::{Sfx, SfxKind};
use crate::engine::builders::{CardHud, World3D};
use crate::engine::canvas::PixelCanvas;
use crate::engine::font::{draw_big, measure_big};
use crate::engine::hd::{
    draw_hd_megacity, draw_hd_samurai, draw_hd_soldier, SamuraiPose, HD_OUTLINE,
};
use crate::engine::hd_atlas::{draw_tiled_platform_hd, TileId};
use crate::engine::lighting::{MaterialRamp, PointLight, ShadowCaster, Vec2, Vec3};
use crate::engine::mesh3d::{mesh_drone, mesh_humanoid, mesh_katana_arc, mesh_ronin, mesh_tree};
use crate::engine::scene::{AsciiScene, Camera3D, HudAlign, HudBox, HudText, WorldCell};
use crate::engine::sprite::PopupManager;
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_here_marker, draw_start_card,
    draw_telegraph, draw_top_stats, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::arcade::{
    draw_bar_hd, draw_bottom_dock_3d, draw_dashed_line_hd, draw_gameover_overlay_3d,
    draw_help_overlay_3d, draw_start_overlay_3d, emit_glyph_3d, emit_line_3d, emit_ring_3d,
    emit_world_particles_3d, hp_hearts, shake_offset_hd, CamZoom, DeathInfo, Phase, Stage,
    WorldParticles,
};
use crate::i18n::{tr, Lang};
use crate::input::{HitAction, HitRegion};
use crate::term::Key;

const GROUND_Y: f32 = 85.0;
const BALCONY_Y: f32 = 54.0;
const GRAVITY: f32 = 245.0;
const JUMP_VY: f32 = -88.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum EnemyKind {
    Gunner,
    ShieldMech,
    Blader,
}

struct Enemy {
    kind: EnemyKind,
    x: f32,
    y: f32, // feet Y
    vx: f32,
    hp: i32,
    aim_t: f32,
    fire_cd: f32,
    aim_target_x: f32,
    aim_target_y: f32,
    flash: f32,
    alive: bool,
}

struct Bullet {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    reflected: bool,
    alive: bool,
}

struct Balcony {
    x: f32,
    w: f32,
}

struct SlashArc {
    x: f32,
    y: f32,
    dir: f32, // +1 right, -1 left
    ttl: f32,
    max_ttl: f32,
    parry_flash: bool,
}

struct ReflectArc {
    x: f32,
    y: f32,
    ttl: f32,
    max_ttl: f32,
}

struct AfterImage {
    x: f32,
    y: f32,
    pose: SamuraiPose,
    facing_right: bool,
    ttl: f32,
    max_ttl: f32,
}

pub struct KatanaZero {
    w: usize,
    h: usize,
    world_w: f32,
    theme: Theme,
    lang: Lang,
    zoom: CamZoom,
    wave_banner_t: f32,
    rng: Rng,
    phase: Phase,
    show_help: bool,

    // Samurai state
    px: f32,
    py: f32,
    vx: f32,
    vy: f32,
    run_phase: f32,
    facing: f32,
    jumps_left: u8,
    drop_t: f32,
    slash_t: f32,
    slash_cd: f32,
    roll_t: f32,
    roll_cd: f32,
    ghost_cd: f32,
    hp: i32,
    invuln_t: f32,
    hit_flash: f32,

    // Chronos slow-mo, Style Rank & Waves
    chronos_on: bool,
    chronos_energy: f32, // 0..100
    style_pts: f32,      // 0..100+ -> D, C, B, A, S, S+
    combo: i32,
    combo_t: f32,
    wave: i32,
    wave_kills: i32,
    kills: i32,
    parries: i32,

    // World
    t: f32,
    scroll: f32,
    score: i64,
    best: i64,
    ever_played: bool,
    hitstop: f32,
    shake: f32,
    spawn_cd: f32,

    balconies: Vec<Balcony>,
    enemies: Vec<Enemy>,
    bullets: Vec<Bullet>,
    slashes: Vec<SlashArc>,
    reflects: Vec<ReflectArc>,
    ghosts: Vec<AfterImage>,
    particles: WorldParticles,
    popups: PopupManager,
    death: DeathInfo,
}

impl KatanaZero {
    pub fn new(w: usize, h: usize) -> Self {
        let world_w = Stage::world_w_for(w, h);
        let mut g = Self {
            w: w.max(40),
            h: h.max(16),
            world_w,
            theme: THEMES[2],
            lang: Lang::Ru,
            zoom: CamZoom::new(1.0),
            wave_banner_t: 0.0,
            rng: Rng::from_time(),
            phase: Phase::Start,
            show_help: false,
            px: world_w * 0.22,
            py: GROUND_Y,
            vx: 0.0,
            vy: 0.0,
            run_phase: 0.0,
            facing: 1.0,
            jumps_left: 2,
            drop_t: 0.0,
            slash_t: 0.0,
            slash_cd: 0.0,
            roll_t: 0.0,
            roll_cd: 0.0,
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
            scroll: 0.0,
            score: 0,
            best: 0,
            ever_played: false,
            hitstop: 0.0,
            shake: 0.0,
            spawn_cd: 1.2,
            balconies: Vec::new(),
            enemies: Vec::new(),
            bullets: Vec::new(),
            slashes: Vec::new(),
            reflects: Vec::new(),
            ghosts: Vec::new(),
            particles: WorldParticles::new(),
            popups: PopupManager::new(),
            death: DeathInfo::none(),
        };
        g.seed_scene();
        g
    }

    fn seed_scene(&mut self) {
        self.balconies.clear();
        self.enemies.clear();
        self.bullets.clear();
        self.slashes.clear();
        self.reflects.clear();
        self.ghosts.clear();
        self.particles.clear();
        self.popups.clear();

        let w = self.world_w;
        self.px = w * 0.21;
        self.py = GROUND_Y;
        self.facing = 1.0;

        self.balconies.push(Balcony {
            x: w * 0.36,
            w: 58.0,
        });
        self.balconies.push(Balcony {
            x: w * 0.72,
            w: 56.0,
        });

        self.enemies.push(Enemy {
            kind: EnemyKind::Gunner,
            x: w * 0.62,
            y: GROUND_Y,
            vx: -18.0,
            hp: 1,
            aim_t: 0.48,
            fire_cd: 1.1,
            aim_target_x: self.px,
            aim_target_y: GROUND_Y - 10.0,
            flash: 0.0,
            alive: true,
        });
        self.enemies.push(Enemy {
            kind: EnemyKind::Gunner,
            x: w * 0.48,
            y: BALCONY_Y,
            vx: 0.0,
            hp: 1,
            aim_t: 0.0,
            fire_cd: 1.55,
            aim_target_x: self.px,
            aim_target_y: GROUND_Y - 10.0,
            flash: 0.0,
            alive: true,
        });
        self.enemies.push(Enemy {
            kind: EnemyKind::ShieldMech,
            x: w * 0.80,
            y: GROUND_Y,
            vx: -15.0,
            hp: 2,
            aim_t: 0.0,
            fire_cd: 2.0,
            aim_target_x: self.px,
            aim_target_y: GROUND_Y - 10.0,
            flash: 0.0,
            alive: true,
        });
        self.enemies.push(Enemy {
            kind: EnemyKind::Blader,
            x: w * 0.92,
            y: GROUND_Y,
            vx: -26.0,
            hp: 1,
            aim_t: 0.0,
            fire_cd: 1.8,
            aim_target_x: self.px,
            aim_target_y: GROUND_Y - 10.0,
            flash: 0.0,
            alive: true,
        });
    }

    fn reset_run(&mut self) {
        self.phase = Phase::Playing;
        self.ever_played = true;
        self.show_help = false;
        self.vx = 0.0;
        self.vy = 0.0;
        self.run_phase = 0.0;
        self.jumps_left = 2;
        self.drop_t = 0.0;
        self.slash_t = 0.0;
        self.slash_cd = 0.0;
        self.roll_t = 0.0;
        self.roll_cd = 0.0;
        self.ghost_cd = 0.0;
        self.hp = 3;
        self.invuln_t = 0.0;
        self.hit_flash = 0.0;
        self.chronos_on = false;
        self.chronos_energy = 100.0;
        self.style_pts = 18.0;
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
        self.spawn_cd = 1.35;
        self.death = DeathInfo::none();
        self.seed_scene();
    }

    fn stage_now(&self) -> Stage {
        Stage::from_dims(self.w, self.h, self.world_w)
    }

    fn push_popup_world(&mut self, wx: f32, wy: f32, text: impl Into<String>, fg: Rgb, bg: Rgb) {
        let st = self.stage_now();
        self.popups
            .push(st.cell_x(wx) as f32, st.cell_y(wy) as f32, text, fg, bg);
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
        self.combo_t = 4.2;
        self.chronos_energy = (self.chronos_energy + 16.0).min(100.0);
    }

    fn register_kill(&mut self, sfx: &mut Sfx) {
        self.kills += 1;
        self.wave_kills += 1;
        let need = 7 + self.wave * 2;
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
            self.push_popup_world(
                self.world_w * 0.45,
                22.0,
                format!("ВОЛНА {} ЗАЧИЩЕНА! +350 · +1 ♥", nw),
                self.theme.bg,
                self.theme.gold,
            );
        }
    }

    fn current_pose(&self) -> SamuraiPose {
        if self.slash_t > 0.0 {
            SamuraiPose::Slash
        } else if self.roll_t > 0.0 {
            SamuraiPose::Roll
        } else if self.py < GROUND_Y - 2.0 && self.vy.abs() > 2.0 {
            SamuraiPose::Jump
        } else {
            SamuraiPose::Run
        }
    }

    fn perform_slash(&mut self, sfx: &mut Sfx) {
        if self.slash_cd > 0.0 {
            return;
        }
        let mut dir = self.facing;
        let threat_left = self.enemies.iter().any(|e| e.alive && e.x < self.px && (self.px - e.x) < 34.0)
            || self.bullets.iter().any(|b| b.alive && !b.reflected && b.x < self.px && (self.px - b.x) < 30.0);
        let threat_right = self.enemies.iter().any(|e| e.alive && e.x >= self.px && (e.x - self.px) < 42.0)
            || self.bullets.iter().any(|b| b.alive && !b.reflected && b.x >= self.px && (b.x - self.px) < 36.0);
        if threat_left && !threat_right {
            dir = -1.0;
        } else if threat_right {
            dir = 1.0;
        }
        self.facing = dir;
        self.slash_t = 0.22;
        self.slash_cd = 0.23;
        self.roll_t = 0.0;
        self.vx = dir * 82.0;
        self.ghosts.push(AfterImage {
            x: self.px,
            y: self.py,
            pose: SamuraiPose::Slash,
            facing_right: dir >= 0.0,
            ttl: 0.26,
            max_ttl: 0.26,
        });
        sfx.play(SfxKind::Slash);

        let sx = self.px + dir * 16.0;
        let sy = self.py - 10.0;
        let mut parried_any = false;

        // 1. Parry glowing golden bullets in generous arc!
        for i in 0..self.bullets.len() {
            if !self.bullets[i].alive || self.bullets[i].reflected {
                continue;
            }
            let bx = self.bullets[i].x;
            let by = self.bullets[i].y;
            let d = (bx - sx).hypot(by - sy);
            if d < 26.0 || ((bx - self.px).abs() < 22.0 && (by - sy).abs() < 16.0) {
                self.bullets[i].reflected = true;
                self.bullets[i].vx = -self.bullets[i].vx * 1.50;
                self.bullets[i].vy = -self.bullets[i].vy * 1.35;
                parried_any = true;
                self.parries += 1;
                self.add_style(22.0);
                let pts = 250 + self.combo as i64 * 25;
                self.score += pts;
                self.best = self.best.max(self.score);
                self.hitstop = 0.065;
                self.shake = 0.75;
                self.reflects.push(ReflectArc {
                    x: bx,
                    y: by,
                    ttl: 0.30,
                    max_ttl: 0.30,
                });
                self.particles.burst(
                    &mut self.rng,
                    bx,
                    by,
                    18,
                    72.0,
                    rgb(252, 232, 128),
                    rgb(106, 222, 248),
                    15.0,
                );
            }
        }
        if parried_any {
            sfx.play(SfxKind::Deflect);
            self.push_popup_world(
                sx,
                sy - 12.0,
                "ОТРАЖЕНИЕ! +250",
                self.theme.bg,
                rgb(252, 224, 108),
            );
        }

        // 2. Slice enemies in slash arc!
        let mut kill_events: Vec<(f32, f32, &'static str, Rgb)> = Vec::new();
        let mut blocked_spot: Option<(f32, f32)> = None;
        let mut kill_count = 0usize;
        for i in 0..self.enemies.len() {
            if !self.enemies[i].alive {
                continue;
            }
            let ex = self.enemies[i].x;
            let ey = self.enemies[i].y;
            let ekind = self.enemies[i].kind;
            let dx = ex - self.px;
            let dy = (ey - 10.0) - sy;
            if dx * dir > -10.0 && dx * dir < 36.0 && dy.abs() < 18.0 {
                let from_above = self.py < ey - 6.0;
                let from_behind = dx * dir < -2.0;
                if ekind == EnemyKind::ShieldMech && !from_above && !from_behind {
                    self.enemies[i].flash = 0.14;
                    self.vx = -dir * 48.0;
                    blocked_spot = Some((ex - 7.0, ey - 11.0));
                    sfx.play(SfxKind::Deflect);
                    self.particles.burst(
                        &mut self.rng,
                        ex - 7.0,
                        ey - 11.0,
                        12,
                        50.0,
                        rgb(106, 222, 248),
                        rgb(248, 206, 88),
                        30.0,
                    );
                } else {
                    self.enemies[i].hp -= 1;
                    self.enemies[i].flash = 0.14;
                    if self.enemies[i].hp <= 0 || from_above || from_behind {
                        self.enemies[i].alive = false;
                        kill_count += 1;
                        self.add_style(16.0);
                        let pts = if ekind == EnemyKind::ShieldMech {
                            220
                        } else if ekind == EnemyKind::Blader {
                            200
                        } else {
                            150
                        } + self.combo as i64 * 20;
                        self.score += pts;
                        self.best = self.best.max(self.score);
                        self.hitstop = 0.05;
                        self.shake = 0.65;
                        self.particles.burst(
                            &mut self.rng,
                            ex,
                            ey - 10.0,
                            20,
                            74.0,
                            rgb(246, 248, 252),
                            rgb(248, 206, 88),
                            45.0,
                        );
                        let lbl = if ekind == EnemyKind::ShieldMech {
                            "ЩИТ ПРОБИТ! +220"
                        } else if ekind == EnemyKind::Blader {
                            "КОНТРУДАР! +200"
                        } else {
                            "РАЗРЕЗ! +150"
                        };
                        kill_events.push((ex, ey - 18.0, lbl, rgb(106, 222, 248)));
                    }
                }
            }
        }
        for _ in 0..kill_count {
            self.register_kill(sfx);
        }
        if let Some((bx, by)) = blocked_spot {
            self.push_popup_world(bx, by - 10.0, "ЩИТ! Прыгай [↑]!", self.theme.bg, self.theme.warn);
        }
        for (kx, ky, lbl, col) in kill_events {
            self.push_popup_world(kx, ky, lbl, self.theme.bg, col);
        }

        self.slashes.push(SlashArc {
            x: sx,
            y: sy,
            dir,
            ttl: 0.24,
            max_ttl: 0.24,
            parry_flash: parried_any,
        });
    }

    fn take_damage(&mut self, cause: &str, tip: &str, spot: (f32, f32), sfx: &mut Sfx) {
        if self.invuln_t > 0.0 || self.roll_t > 0.0 || self.phase != Phase::Playing {
            return;
        }
        self.hp -= 1;
        self.combo = 0;
        self.style_pts = (self.style_pts - 24.0).max(0.0);
        self.invuln_t = 1.4;
        self.hit_flash = 0.16;
        self.hitstop = 0.06;
        self.shake = 1.0;
        self.particles.burst(
            &mut self.rng,
            self.px,
            self.py - 10.0,
            22,
            60.0,
            rgb(236, 72, 92),
            rgb(248, 206, 88),
            55.0,
        );
        if self.hp <= 0 {
            self.phase = Phase::GameOver;
            self.chronos_on = false;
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
                self.px,
                self.py - 22.0,
                "-1 ♥ НЕУЯЗВИМОСТЬ",
                self.theme.bg,
                self.theme.bad,
            );
        }
    }

    fn spawn_enemy(&mut self) {
        if self.enemies.len() >= 7 {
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

        let mut ey = GROUND_Y;
        let mut ex = self.world_w + 14.0;
        if kind == EnemyKind::Gunner && self.rng.f32() < 0.38 {
            if let Some(b) = self.balconies.iter().find(|b| b.x > self.world_w * 0.58) {
                ey = BALCONY_Y;
                ex = b.x + b.w * 0.55;
            }
        }
        let hp = if kind == EnemyKind::ShieldMech { 2 } else { 1 };
        let w_boost = 1.0 + (self.wave - 1) as f32 * 0.08;
        let vx = match kind {
            EnemyKind::Gunner => -20.0 * w_boost,
            EnemyKind::ShieldMech => -16.0 * w_boost,
            EnemyKind::Blader => -30.0 * w_boost,
        };
        self.enemies.push(Enemy {
            kind,
            x: ex,
            y: ey,
            vx,
            hp,
            aim_t: 0.0,
            fire_cd: self.rng.range_f32(0.80, 1.45),
            aim_target_x: self.px,
            aim_target_y: self.py - 10.0,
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
        self.world_w = Stage::world_w_for(w, h);
        self.px = self.px.clamp(18.0, self.world_w - 18.0);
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
            HitAction::Custom(1) => match self.phase {
                Phase::Start => self.on_key(Key::Space, sfx),
                Phase::GameOver => self.on_key(Key::Restart, sfx),
                Phase::Playing => self.perform_slash(sfx),
            },
            HitAction::Custom(2) => self.on_key(Key::Alt, sfx),
            HitAction::Custom(3) => self.on_key(Key::Left, sfx),
            HitAction::Custom(4) => self.on_key(Key::Up, sfx),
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
                Key::Space | Key::Right | Key::Action => self.perform_slash(sfx),
                Key::Up => {
                    if self.jumps_left > 0 {
                        self.vy = if self.jumps_left == 2 {
                            JUMP_VY
                        } else {
                            JUMP_VY * 0.92
                        };
                        self.jumps_left -= 1;
                        sfx.play(SfxKind::Jump);
                        self.particles.burst(
                            &mut self.rng,
                            self.px,
                            self.py,
                            8,
                            32.0,
                            rgb(106, 222, 248),
                            rgb(246, 248, 252),
                            40.0,
                        );
                    }
                }
                Key::Down => {
                    if self.py < GROUND_Y - 2.0 {
                        self.drop_t = 0.28;
                        self.vy = self.vy.max(64.0);
                        sfx.play(SfxKind::Select);
                    }
                }
                Key::Left => {
                    if self.roll_cd <= 0.0 {
                        self.roll_t = 0.34;
                        self.roll_cd = 0.46;
                        self.vx = -78.0;
                        self.facing = 1.0;
                        sfx.play(SfxKind::Boost);
                        self.particles.directional(
                            &mut self.rng,
                            self.px,
                            self.py - 6.0,
                            10,
                            0.0,
                            0.4,
                            42.0,
                            rgb(106, 222, 248),
                            rgb(236, 72, 92),
                            20.0,
                        );
                    }
                }
                Key::Alt => {
                    if !self.chronos_on && self.chronos_energy >= 12.0 {
                        self.chronos_on = true;
                        sfx.play(SfxKind::Slowmo);
                        self.push_popup_world(
                            self.px,
                            self.py - 24.0,
                            "CHRONOS ×0.3",
                            self.theme.bg,
                            rgb(106, 222, 248),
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
        self.t += dt;
        let chronos_zoom = if self.phase == Phase::Playing && self.chronos_on {
            1.24
        } else {
            1.0
        };
        self.zoom.step_with_bias(dt, chronos_zoom);
        self.wave_banner_t = (self.wave_banner_t - dt).max(0.0);
        if self.show_help {
            return;
        }
        self.popups.step(dt);
        self.shake = (self.shake - dt * 4.0).max(0.0);

        if self.phase == Phase::Start {
            self.scroll += dt * 26.0;
            self.run_phase += dt * 8.5;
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

        // Chronos time-scale
        if self.chronos_on {
            self.chronos_energy -= dt * 28.0;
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
        self.roll_t = (self.roll_t - dt).max(0.0);
        self.roll_cd = (self.roll_cd - dt).max(0.0);
        self.drop_t = (self.drop_t - dt).max(0.0);
        self.run_phase += dt * if self.chronos_on { 6.5 } else { 10.5 };

        // Record Chronos / Roll afterimage ghosts!
        self.ghost_cd -= dt;
        if (self.chronos_on || self.roll_t > 0.0 || self.slash_t > 0.0) && self.ghost_cd <= 0.0 {
            self.ghost_cd = 0.055;
            if self.ghosts.len() < 8 {
                self.ghosts.push(AfterImage {
                    x: self.px,
                    y: self.py,
                    pose: self.current_pose(),
                    facing_right: self.facing >= 0.0,
                    ttl: 0.24,
                    max_ttl: 0.24,
                });
            }
        }
        for g in &mut self.ghosts {
            g.ttl -= dt;
        }
        self.ghosts.retain(|g| g.ttl > 0.0);

        if self.combo_t > 0.0 {
            self.combo_t -= dt;
            if self.combo_t <= 0.0 {
                self.combo = 0;
            }
        }
        self.style_pts = (self.style_pts - dt * 3.2).max(0.0);

        for s in &mut self.slashes {
            s.ttl -= dt;
        }
        self.slashes.retain(|s| s.ttl > 0.0);
        for r in &mut self.reflects {
            r.ttl -= dt;
        }
        self.reflects.retain(|r| r.ttl > 0.0);

        // Smooth camera rooftop scroll & samurai physics
        let scroll_spd = 34.0 * world_dt;
        self.scroll += scroll_spd;
        self.score += (scroll_spd * 0.42) as i64;
        self.best = self.best.max(self.score);

        let home_x = self.world_w * 0.25;
        if self.slash_t <= 0.0 && self.roll_t <= 0.0 {
            self.vx += (home_x - self.px).clamp(-28.0, 28.0) * dt * 2.2;
        }
        self.vx *= (1.0 - dt * 5.2).clamp(0.0, 1.0);
        self.px = (self.px + self.vx * dt).clamp(18.0, self.world_w * 0.72);

        let prev_y = self.py;
        self.vy += GRAVITY * dt;
        self.py += self.vy * dt;

        // Scroll balconies & landing
        for b in &mut self.balconies {
            b.x -= scroll_spd;
        }
        if self.balconies.iter().all(|b| b.x + b.w < self.world_w - 42.0) {
            self.balconies.push(Balcony {
                x: self.world_w + self.rng.range_f32(14.0, 36.0),
                w: self.rng.range_f32(48.0, 68.0),
            });
        }
        self.balconies.retain(|b| b.x + b.w > -24.0);

        let mut grounded = false;
        if self.vy >= 0.0 && self.drop_t <= 0.0 {
            for b in &self.balconies {
                if self.px + 5.0 >= b.x
                    && self.px - 5.0 <= b.x + b.w
                    && prev_y <= BALCONY_Y + 2.8
                    && self.py >= BALCONY_Y
                {
                    self.py = BALCONY_Y;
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
        }

        // Spawn enemies
        self.spawn_cd -= world_dt;
        if self.spawn_cd <= 0.0 {
            self.spawn_enemy();
            self.spawn_cd = (1.50 - (self.kills as f32 * 0.022)).clamp(0.75, 1.50);
        }

        // Enemy AI
        let mut contact_hit: Option<(&'static str, &'static str, (f32, f32))> = None;
        let px = self.px;
        let py = self.py;
        for e in &mut self.enemies {
            if !e.alive {
                continue;
            }
            e.flash = (e.flash - dt).max(0.0);

            match e.kind {
                EnemyKind::Gunner => {
                    let desired = if e.y < GROUND_Y - 5.0 {
                        e.x - scroll_spd
                    } else {
                        let dist = e.x - px;
                        if dist > 86.0 {
                            e.x + e.vx * world_dt
                        } else if dist < 44.0 {
                            e.x + 18.0 * world_dt
                        } else {
                            e.x - scroll_spd * 0.35
                        }
                    };
                    e.x = desired;
                    if e.aim_t > 0.0 {
                        e.aim_t -= world_dt;
                        if e.aim_t <= 0.0 {
                            let dx = e.aim_target_x - (e.x - 6.0);
                            let dy = e.aim_target_y - (e.y - 10.0);
                            let d = dx.hypot(dy).max(1.0);
                            let spd = 124.0;
                            self.bullets.push(Bullet {
                                x: e.x - 6.0,
                                y: e.y - 10.0,
                                vx: dx / d * spd,
                                vy: dy / d * spd,
                                reflected: false,
                                alive: true,
                            });
                            sfx.play(SfxKind::Laser);
                            e.fire_cd = self.rng.range_f32(1.35, 1.95);
                        }
                    } else {
                        e.fire_cd -= world_dt;
                        if e.fire_cd <= 0.0 && e.x < self.world_w - 8.0 && e.x > 10.0 {
                            e.aim_t = 0.68;
                            e.aim_target_x = px;
                            e.aim_target_y = py - 10.0;
                        }
                    }
                }
                EnemyKind::ShieldMech => {
                    let dir_to_p = if px < e.x { -1.0 } else { 1.0 };
                    e.x += dir_to_p * 20.0 * world_dt;
                    if (e.x - px).abs() < 12.0 && (e.y - py).abs() < 13.0 && self.slash_t <= 0.0 {
                        contact_hit = Some((
                            "Таран бронированного щитовика",
                            "Перепрыгивай щитовика [↑] и бей катаной сверху или сзади!",
                            (e.x, e.y - 10.0),
                        ));
                    }
                }
                EnemyKind::Blader => {
                    if e.aim_t > 0.0 {
                        e.aim_t -= world_dt;
                        if e.aim_t <= 0.0 {
                            let dir_to_p = if px < e.x { -1.0 } else { 1.0 };
                            e.vx = dir_to_p * 116.0;
                            sfx.play(SfxKind::Slash);
                        }
                    } else {
                        e.x += e.vx * world_dt;
                        e.vx *= (1.0 - world_dt * 2.4).clamp(0.0, 1.0);
                        if e.vx.abs() < 24.0 {
                            let dir_to_p = if px < e.x { -1.0 } else { 1.0 };
                            e.x += dir_to_p * 26.0 * world_dt;
                            e.fire_cd -= world_dt;
                            if e.fire_cd <= 0.0 && (e.x - px).abs() < 86.0 {
                                e.aim_t = 0.52;
                                e.aim_target_x = px;
                                e.aim_target_y = py - 10.0;
                                e.fire_cd = 1.60;
                            }
                        }
                    }
                    if (e.x - px).abs() < 10.5 && (e.y - py).abs() < 12.0 && self.slash_t <= 0.0 {
                        contact_hit = Some((
                            "Рывок кибер-ниндзя",
                            "Когда видишь [!] — руби навстречу [Space] или перекатись [←]!",
                            (e.x, e.y - 10.0),
                        ));
                    }
                }
            }
        }

        // Bullets update & reflected kills
        let mut bullet_hit: Option<(f32, f32)> = None;
        let mut reflected_kills: Vec<(f32, f32)> = Vec::new();
        for b in &mut self.bullets {
            if !b.alive {
                continue;
            }
            let bdt = if b.reflected { dt } else { world_dt };
            b.x += b.vx * bdt;
            b.y += b.vy * bdt;
            if b.x < -12.0 || b.x > self.world_w + 18.0 || b.y < -10.0 || b.y > 105.0 {
                b.alive = false;
                continue;
            }
            if !b.reflected {
                if (b.x - px).abs() < 8.0 && b.y >= py - 17.5 && b.y <= py - 1.5 {
                    b.alive = false;
                    bullet_hit = Some((b.x, b.y));
                }
            } else {
                for e in &mut self.enemies {
                    if !e.alive {
                        continue;
                    }
                    if (b.x - e.x).abs() < 11.0 && b.y >= e.y - 19.0 && b.y <= e.y {
                        e.alive = false;
                        b.alive = false;
                        reflected_kills.push((e.x, e.y - 10.0));
                        break;
                    }
                }
            }
        }
        self.bullets.retain(|b| b.alive);
        self.enemies
            .retain(|e| e.alive && e.x > -28.0 && e.x < self.world_w + 65.0);

        for (rx, ry) in reflected_kills {
            self.register_kill(sfx);
            self.add_style(26.0);
            self.score += 320;
            self.best = self.best.max(self.score);
            sfx.play(SfxKind::Hit);
            self.particles.burst(
                &mut self.rng,
                rx,
                ry,
                24,
                82.0,
                rgb(252, 224, 108),
                rgb(106, 222, 248),
                40.0,
            );
            self.push_popup_world(rx, ry - 10.0, "РИКОШЕТ! +320", self.theme.bg, self.theme.gold);
        }

        if let Some(spot) = bullet_hit {
            self.take_damage(
                "Попадание пулей стрелка",
                "Включи замедление Chronos [X] и отбей золотую пулю катаной [Space]!",
                spot,
                sfx,
            );
        } else if let Some((c, tip, spot)) = contact_hit {
            self.take_damage(c, tip, spot, sfx);
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let th = &self.theme;
        let st = Stage::from_canvas(canvas, self.world_w);
        let (sx_hd, sy_hd) = shake_offset_hd(self.shake, self.t, st.scale);
        let ground_y = st.hpx_y(GROUND_Y) + sy_hd;
        let ground_i = ground_y.round() as i32;
        let hdw = canvas.hdw as i32;

        // 1. 32/64-Bit Neo-Noir Megacity Parallax (biome shifts subtly by wave!)
        let biome = ((self.wave - 1) as usize) % 3;
        draw_hd_megacity(canvas, st.top_px, ground_i, self.scroll * 1.15, biome, self.t);
        if self.chronos_on {
            // Calm sapphire Chronos time-dilation tint over skyline
            canvas.fill_rect_alpha_hd(0, st.top_px, hdw, (ground_i - st.top_px).max(1), rgb(24, 72, 128), 0.24);
        }

        // Glowing mid-ground vertical noir neon signs on scrolling towers
        let sign_step = (118.0 * st.scale).round().max(64.0) as i32;
        let sign_shift = (self.scroll * 0.55 * st.hdw / self.world_w) as i32;
        let mut sx_s = -(sign_shift.rem_euclid(sign_step)) + 24;
        let mut s_idx = sign_shift.div_euclid(sign_step);
        while sx_s < hdw - 10 {
            let nc = match s_idx.rem_euclid(3) {
                0 => rgb(104, 224, 250),
                1 => rgb(242, 92, 124),
                _ => rgb(248, 198, 86),
            };
            let sh = (st.h_px * 0.20).clamp(10.0, 24.0) as i32;
            let sy_s = (ground_i - sh - 12).max(st.top_px + 6);
            canvas.radial_glow_hd(sx_s + 4, sy_s + sh / 2, 14, sh / 2 + 4, nc, 0.16);
            canvas.fill_rect_hd(sx_s, sy_s, 8, sh, scale_rgb(nc, 0.22));
            canvas.stroke_rect_hd(sx_s, sy_s, 8, sh, nc);
            // Stylized neon glyph bars inside sign
            for k in 0..3 {
                canvas.fill_rect_hd(sx_s + 2, sy_s + 3 + k * (sh / 4).max(2), 4, 1, nc);
            }
            sx_s += sign_step;
            s_idx += 1;
        }

        // 2. Angled Anti-Aliased Rain Streaks (slowing smoothly during Chronos!)
        let rain_spd = if self.chronos_on { 22.0 } else { 96.0 };
        let rain_col = if self.chronos_on {
            rgb(112, 196, 236)
        } else {
            rgb(76, 108, 142)
        };
        let rain_count = (canvas.hdw / 10).clamp(24, 54);
        let rain_span = (ground_i - st.top_px).max(8) as f32;
        for i in 0..rain_count {
            let rx = (i as f32 * 53.7 - self.t * rain_spd * 0.45).rem_euclid(hdw as f32);
            let ry = st.top_px as f32
                + ((i as f32 * 37.3 + self.t * rain_spd).rem_euclid(rain_span));
            let len = if self.chronos_on { 3.5 } else { 6.0 };
            canvas.aa_line_hd(rx, ry, rx - len * 0.55, (ry + len).min(ground_y - 1.0), rain_col, 0.48);
        }

        // 3. Giant BigFont Style Rank (D..S+) cleanly in upper-right sky!
        let (rank_str, r_top, r_bot) = self.style_rank();
        let rank_sx = if st.scale >= 2.2 { 2 } else { 1 };
        let rank_sy = if st.scale >= 2.2 { 2 } else { 1 };
        let rw = measure_big(rank_str, rank_sx);
        let rx0 = (canvas.pw as i32 - rw - (8.0 * st.scale) as i32).max(4);
        let ry0 = st.top_px + 4;
        draw_big(canvas, rx0, ry0, rank_str, rank_sx, rank_sy, r_top, r_bot, true);
        let bar_y = ry0 + 7 * rank_sy + 2;
        draw_bar_hd(
            canvas,
            (rx0 - 2) * 2,
            bar_y,
            (rw + 4) * 2,
            2,
            (self.style_pts / 100.0).clamp(0.0, 1.0),
            r_bot,
            r_top,
            rgb(24, 30, 44),
        );
        if self.combo >= 2 {
            let lbl = format!("×{} СЕРИЯ", self.combo);
            let cr = ((bar_y + 3) / 2).clamp(2, canvas.h as i32 - 5) as usize;
            let cc = (rx0 - 4).clamp(2, canvas.w as i32 - 12) as usize;
            canvas.put_text(cc, cr, &lbl, r_top, None, true);
        }

        // 4. Wet Textured Cyber-Rooftop Floor Deck & Specular Neon Reflections
        let deck_h = (st.bot_px - ground_i).max(6);
        let shift = (self.scroll * st.hdw / self.world_w) as i32;
        canvas.fill_rect_grad_v_hd(0, ground_i, hdw, deck_h, rgb(28, 36, 52), rgb(12, 16, 26));
        draw_tiled_platform_hd(canvas, 0, ground_i, hdw, deck_h.min(14), TileId::CyberPlatform, shift);
        canvas.fill_rect_hd(0, ground_i, hdw, 2, rgb(92, 134, 174));
        // Mirrored wet rooftop neon puddles!
        let tile_step = (38.0 * st.scale).round().max(22.0) as i32;
        let mut tx = -(shift.rem_euclid(tile_step));
        let mut p_idx = shift.div_euclid(tile_step);
        while tx < hdw {
            let rc = match p_idx.rem_euclid(3) {
                0 => rgb(84, 186, 224),
                1 => rgb(216, 78, 114),
                _ => rgb(228, 178, 78),
            };
            let pw = (tile_step / 2).max(10);
            canvas.fill_rect_alpha_hd(tx, ground_i + 2, pw, 2, rc, 0.24);
            canvas.fill_rect_alpha_hd(tx + 3, ground_i + 5, pw / 2, 1, rc, 0.16);
            tx += tile_step;
            p_idx += 1;
        }

        // 5. Elevated Steel Balconies with Beveled Girders & Handrails
        let bal_y = st.hpx_y(BALCONY_Y) + sy_hd;
        let bal_i = bal_y.round() as i32;
        let rail_h = (st.h_px * 0.055).clamp(4.0, 8.0) as i32;
        for b in &self.balconies {
            let bx0 = (st.hpx_x(b.x) + sx_hd).round() as i32;
            let bw = st.hlen_x(b.w).round() as i32;
            canvas.fill_rect_grad_v_hd(bx0, bal_i, bw, 4, rgb(64, 82, 108), rgb(24, 32, 46));
            canvas.fill_rect_hd(bx0, bal_i, bw, 1, rgb(124, 192, 232));
            canvas.fill_rect_hd(bx0, bal_i - rail_h, bw, 1, rgb(74, 98, 128));
            let post_step = (bw / 5).max(10);
            let mut px_p = bx0;
            while px_p <= bx0 + bw {
                canvas.fill_rect_hd(px_p, bal_i - rail_h, 2, rail_h, rgb(52, 68, 94));
                px_p += post_step;
            }
        }

        // 6. 32-Bit HD Soldiers (Gunner with laser sight, ShieldMech with energy shield, Blader)
        let soldier_s = st.entity_size(0.19);
        for e in &self.enemies {
            if !e.alive {
                continue;
            }
            let ex = st.hpx_x(e.x) + sx_hd;
            let e_feet = st.hpx_y(e.y) + sy_hd;

            if e.aim_t > 0.0 {
                let ax = st.hpx_x(e.aim_target_x) + sx_hd;
                let ay = st.hpx_y(e.aim_target_y) + sy_hd;
                let origin_y = e_feet - soldier_s * 0.56;
                let laser_col = if e.aim_t < 0.22 {
                    rgb(255, 240, 142)
                } else {
                    rgb(246, 198, 72)
                };
                draw_dashed_line_hd(
                    canvas,
                    ex - soldier_s * 0.45,
                    origin_y,
                    ax,
                    ay,
                    7.0,
                    5.0,
                    self.t * 44.0,
                    laser_col,
                    0.85,
                );
                canvas.radial_glow_hd(
                    (ex - soldier_s * 0.55) as i32,
                    origin_y as i32,
                    8,
                    4,
                    laser_col,
                    0.55,
                );
                draw_telegraph(
                    canvas,
                    th,
                    st.cell_x(e.x),
                    ((e_feet - soldier_s * 1.15).max(4.0) as usize) / 2,
                    1.0 - (e.aim_t / 0.68).clamp(0.0, 1.0),
                );
            }

            let kind_id = match e.kind {
                EnemyKind::Gunner => 0,
                EnemyKind::ShieldMech => 1,
                EnemyKind::Blader => 2,
            };
            let esize = if e.kind == EnemyKind::ShieldMech {
                st.entity_size(0.22)
            } else {
                soldier_s
            };
            let flash = if e.flash > 0.0 {
                Some(rgb(252, 248, 240))
            } else {
                None
            };
            draw_hd_soldier(
                canvas,
                ex,
                e_feet,
                esize,
                kind_id,
                self.t * 6.0 + e.x * 0.08,
                e.x >= self.px,
                flash,
            );
        }

        // 7. Crisp Glowing Parryable Bullets + Parry Ring Indicator + Chronos Trajectories!
        let br = (st.h_px * 0.018).clamp(1.4, 2.2);
        for b in &self.bullets {
            if !b.alive {
                continue;
            }
            let bx = st.hpx_x(b.x) + sx_hd;
            let by = st.hpx_y(b.y) + sy_hd;

            if self.chronos_on && !b.reflected {
                let tx = st.hpx_x(b.x + b.vx * 0.45) + sx_hd;
                let ty = st.hpx_y(b.y + b.vy * 0.45) + sy_hd;
                draw_dashed_line_hd(canvas, bx, by, tx, ty, 6.0, 5.0, 0.0, rgb(246, 206, 86), 0.75);
            }

            // Highlight parry ring indicator when bullet enters katana deflection window!
            let dist_to_hero = (b.x - self.px).hypot(b.y - (self.py - 10.0));
            if !b.reflected && dist_to_hero < 38.0 {
                let pr = br * (2.6 + 0.5 * (self.t * 20.0).sin());
                canvas.stroke_ellipse_hd(
                    bx as i32,
                    by as i32,
                    (pr * 2.0) as i32,
                    pr as i32,
                    rgb(112, 236, 255),
                );
            }

            let tail_x = st.hpx_x(b.x - b.vx * 0.055) + sx_hd;
            let tail_y = st.hpx_y(b.y - b.vy * 0.055) + sy_hd;
            let (outer, rim) = if b.reflected {
                (rgb(104, 226, 252), rgb(248, 252, 255))
            } else {
                (rgb(252, 212, 84), rgb(246, 134, 62))
            };
            canvas.aa_line_hd(tail_x, tail_y, bx, by, outer, 0.95);
            canvas.aa_line_hd(tail_x, tail_y + 1.0, bx, by + 1.0, rim, 0.70);
            canvas.radial_glow_hd(bx as i32, by as i32, (br * 3.4) as i32, (br * 2.0) as i32, outer, 0.45);
            canvas.fill_sphere_hd(bx as i32, by as i32, br, outer, rgb(255, 255, 245), rim, Some(HD_OUTLINE));
        }

        // 8. Chronos Slow-Mo Afterimage Ghosts + Sleek 32/64-Bit HD Cyber-Samurai!
        let hero_s = st.entity_size(0.20);
        for g in &self.ghosts {
            let f = (g.ttl / g.max_ttl).clamp(0.0, 1.0);
            let tint = lerp_rgb(rgb(26, 52, 86), rgb(88, 198, 238), f * 0.75);
            draw_hd_samurai(
                canvas,
                st.hpx_x(g.x) + sx_hd,
                st.hpx_y(g.y) + sy_hd,
                hero_s,
                g.pose,
                self.run_phase,
                g.facing_right,
                self.t,
                Some(tint),
            );
        }

        let hx = st.hpx_x(self.px) + sx_hd;
        let h_feet = st.hpx_y(self.py) + sy_hd;
        let blink_hide = self.invuln_t > 0.0 && ((self.t * 18.0) as i32 % 2 == 0);
        if !blink_hide {
            let flash = if self.hit_flash > 0.0 {
                Some(rgb(252, 248, 242))
            } else {
                None
            };
            draw_hd_samurai(
                canvas,
                hx,
                h_feet,
                hero_s,
                self.current_pose(),
                self.run_phase,
                self.facing >= 0.0,
                self.t,
                flash,
            );
        }

        // 9. Smooth Anti-Aliased Crescent Slash Arcs (`aa_line_hd` multi-layered!)
        for s in &self.slashes {
            let frac = (s.ttl / s.max_ttl).clamp(0.0, 1.0);
            let cx = st.hpx_x(s.x) + sx_hd;
            let cy = st.hpx_y(s.y) + sy_hd;
            let rx = hero_s * 1.85;
            let ry = hero_s * 0.92;
            let outer_col = if s.parry_flash {
                rgb(252, 224, 108)
            } else {
                lerp_rgb(rgb(64, 168, 212), rgb(124, 236, 255), frac)
            };
            let core_col = rgb(248, 254, 255);
            canvas.radial_glow_hd(cx as i32, cy as i32, (rx * 0.85) as i32, (ry * 0.85) as i32, outer_col, 0.28 * frac);
            let steps = 20;
            let mut prev_o: Option<(f32, f32)> = None;
            let mut prev_i: Option<(f32, f32)> = None;
            for i in 0..=steps {
                let a = -1.32 + (i as f32 / steps as f32) * 2.64;
                let ox = cx + a.cos() * rx * s.dir;
                let oy = cy + a.sin() * ry;
                let ix = cx + a.cos() * (rx * 0.82) * s.dir;
                let iy = cy + a.sin() * (ry * 0.82);
                if let (Some((lox, loy)), Some((lix, liy))) = (prev_o, prev_i) {
                    canvas.aa_line_hd(lox, loy, ox, oy, outer_col, 0.92 * frac);
                    canvas.aa_line_hd(lox, loy + 1.0, ox, oy + 1.0, core_col, 0.95 * frac);
                    canvas.aa_line_hd(lix, liy, ix, iy, outer_col, 0.65 * frac);
                }
                prev_o = Some((ox, oy));
                prev_i = Some((ix, iy));
            }
        }

        // Reflection shockwave rings on bullet parry!
        for r in &self.reflects {
            let p = 1.0 - (r.ttl / r.max_ttl).clamp(0.0, 1.0);
            let rx = st.hpx_x(r.x) + sx_hd;
            let ry = st.hpx_y(r.y) + sy_hd;
            let rad_y = (hero_s * (0.35 + p * 0.95)) as i32;
            canvas.stroke_ellipse_hd(rx as i32, ry as i32, rad_y * 2, rad_y, rgb(252, 224, 108));
            canvas.stroke_ellipse_hd(rx as i32, ry as i32, (rad_y - 1).max(1) * 2, (rad_y - 1).max(1), rgb(106, 222, 248));
        }

        // Chronos Energy gauge cleanly below rooftop edge
        let chr_w = (hero_s * 3.8).round().clamp(32.0, 110.0) as i32;
        let chr_x = 12i32;
        draw_bar_hd(
            canvas,
            chr_x,
            ground_i + 4,
            chr_w,
            2,
            self.chronos_energy / 100.0,
            rgb(76, 178, 224),
            rgb(164, 242, 255),
            rgb(20, 26, 38),
        );
        let lbl_r = ((ground_i + 6) / 2).min(canvas.h.saturating_sub(5) as i32) as usize;
        if lbl_r < canvas.h.saturating_sub(4) {
            let c_lbl = if self.chronos_on {
                "CHRONOS АКТИВЕН"
            } else {
                "CHRONOS [X]"
            };
            canvas.put_text(
                (chr_x / 2).max(1) as usize,
                lbl_r,
                c_lbl,
                if self.chronos_on {
                    rgb(142, 236, 255)
                } else {
                    scale_rgb(th.muted, 0.9)
                },
                None,
                self.chronos_on,
            );
        }

        // 10. HD Particles & Popups
        self.particles.render(canvas, &st, sx_hd, sy_hd);
        self.popups.render(canvas);

        // 11. Top Stats & Context Russian Buttons
        let stats = [
            ("ОЧКИ", fmt_num(self.score), th.gold),
            ("ВОЛНА", format!("{}", self.wave), th.accent2),
            ("РАНГ", rank_str.to_string(), r_top),
            ("CHRONOS", format!("{}%", self.chronos_energy as i32), rgb(106, 222, 248)),
        ];
        draw_top_stats(canvas, th, "KATANA ZERO", &stats, Some((self.hp, 3)));

        let btns = match self.phase {
            Phase::Start => vec![
                ActionBtn::primary("Space", "В бой!", th.good),
                ActionBtn::normal("?", "Правила", th.accent2),
            ],
            Phase::Playing => vec![
                ActionBtn::primary("Space / →", "Удар / Отбить", th.accent),
                ActionBtn::primary(
                    "X",
                    if self.chronos_on { "Chronos ВКЛ" } else { "Замедлить" },
                    rgb(106, 222, 248),
                ),
                ActionBtn::normal("↑", "Прыжок ×2", th.gold),
                ActionBtn::normal("←", "Перекат", th.accent2),
            ],
            Phase::GameOver => vec![
                ActionBtn::primary("Space", "Ещё раз", th.good),
                ActionBtn::normal("Tab", "Другая игра", th.accent2),
            ],
        };
        draw_action_buttons(canvas, th, &btns);

        // 12. Start / Game Over / Help Cards
        if self.phase == Phase::Start {
            let hero_top_row = ((h_feet - hero_s * 1.15).max(6.0) as usize) / 2;
            let pulse = 0.5 + 0.5 * (self.t * 4.5).sin();
            draw_here_marker(
                canvas,
                th,
                st.cell_x(self.px),
                hero_top_row.saturating_sub(2).max(2),
                "ТЫ ЗДЕСЬ",
                pulse,
            );
            draw_start_card(
                canvas,
                th,
                "KATANA ZERO",
                "Руби волны врагов под неоновым дождём и отражай золотые пули!",
                &[
                    ("⚔ САМУРАЙ", rgb(106, 222, 248), "Взмах [Space / →] рубит врагов и отбивает пули в кольце"),
                    ("◎ СТРЕЛОК", rgb(248, 206, 88), "Жёлтый лазер [!] — замедли Chronos [X] и отрази!"),
                    ("▣ ЩИТОВИК", rgb(232, 158, 72), "Блокирует в лоб — прыгай сверху [↑] и руби!"),
                ],
                &[
                    ("Space / →", "Удар катаной / Отражение пули"),
                    ("X / C", "Замедление Chronos (оставляет призраков!)"),
                    ("↑ / ↓", "Двойной прыжок на балконы / спуск"),
                    ("←", "Перекат с неуязвимостью"),
                ],
                self.t,
            );
        } else if self.phase == Phase::GameOver {
            let spot_px = self.death.spot.map(|(wx, wy)| (st.px_x(wx), st.px_y(wy)));
            let score_line = format!(
                "Счёт: {}  ·  Волна: {}  ·  Ранг: {}  ·  Отражений: {}",
                fmt_num(self.score),
                self.wave,
                rank_str,
                self.parries
            );
            draw_gameover_card(
                canvas,
                th,
                "КЛИНОК СЛОМАН",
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
                "ПРАВИЛА · KATANA ZERO",
                &[
                    "• У самурая 3 жизни (♥ ♥ ♥) и 1.4 сек неуязвимости после попадания.",
                    "• [Space / →] — удар катаной. Когда у пули загорается голубое кольцо — руби и отбей её!",
                    "• [X / C] — Chronos замедляет врагов и пули в 3 раза, показывая траекторию выстрелов.",
                    "• [↑] — двойной прыжок на балконы и за спину щитовикам. [←] — перекат с i-frames.",
                    "• Зачистка каждой волны даёт +350 очков, полный Chronos и +1 ♥!",
                ],
            );
        }
    }

    fn render_scene(&self, scene: &mut AsciiScene) {
        let th = self.theme;
        let lang = self.lang;
        let chronos = self.chronos_on && self.phase == Phase::Playing;
        scene.bg = if chronos {
            lerp_rgb(th.bg, rgb(10, 22, 40), 0.55)
        } else {
            rgb(9, 9, 13)
        };

        // Helper mapping gameplay coords (wx: 0..world_w, wy: 0..100) into 3D Ronin courtyard
        let to_3d = |wx: f32, wy: f32, z: f32| -> Vec3 {
            let x3 = ((wx / self.world_w.max(1.0)) - 0.5) * 14.0;
            let y3 = ((GROUND_Y - wy) / 14.5).max(0.0);
            Vec3::new(x3, y3, z)
        };

        let ronin_z = if self.py <= BALCONY_Y + 2.0 { -0.95 } else { 0.45 };
        let ronin_pos = to_3d(self.px, self.py, ronin_z);

        // 1. Isometric Courtyard Camera with smooth Chronos zoom-in & hit shake
        let mut cam = Camera3D::isometric();
        cam.yaw = 0.62;
        cam.pitch = 0.54;
        cam.unit_px = 46.0;
        cam.zoom = self.zoom.cur;
        cam.target_zoom = self.zoom.target;
        cam.target = Vec3::new(
            (ronin_pos.x * 0.34).clamp(-3.2, 3.2),
            0.92 + ronin_pos.y * 0.22,
            -0.35,
        );
        if self.shake > 0.005 {
            cam.shake = Vec2::new(
                (self.t * 58.0).sin() * self.shake * 8.0,
                (self.t * 47.0).cos() * self.shake * 5.0,
            );
        }
        scene.camera = cam;

        // 2. Moody Nocturnal Courtyard Lighting (shifts cool sapphire during Chronos!)
        scene.light_rig.key_dir = Vec3::new(-0.74, 0.56, 0.36).normalize();
        scene.light_rig.key_color = if chronos {
            rgb(148, 214, 255)
        } else {
            rgb(232, 236, 248)
        };
        scene.light_rig.key_intensity = if chronos { 1.02 } else { 0.94 };
        scene.light_rig.ambient_color = if chronos {
            rgb(44, 88, 142)
        } else {
            rgb(78, 84, 114)
        };
        scene.light_rig.ambient_intensity = 0.26;
        scene.light_rig.shadow_tint = if chronos {
            rgb(52, 82, 128)
        } else {
            rgb(134, 72, 74)
        };

        // 3. Cast Floor Shadows (Ronin, flanking turquoise trees, and every enemy)
        let jump_shrink = (1.0 - ronin_pos.y * 0.14).clamp(0.45, 1.0);
        scene.add_shadow(ShadowCaster {
            pos: Vec3::new(ronin_pos.x, 0.0, ronin_pos.z),
            radius: 0.72 * jump_shrink,
            height: 2.0,
        });
        scene.add_shadow(ShadowCaster {
            pos: Vec3::new(-5.8, 0.0, -1.65),
            radius: 1.4,
            height: 2.8,
        });
        scene.add_shadow(ShadowCaster {
            pos: Vec3::new(6.1, 0.0, -1.65),
            radius: 1.25,
            height: 2.5,
        });
        for e in self.enemies.iter().filter(|e| e.alive) {
            let ez = if e.y <= BALCONY_Y + 2.0 { -0.95 } else { 0.45 };
            let ep = to_3d(e.x, e.y, ez);
            scene.add_shadow(ShadowCaster {
                pos: Vec3::new(ep.x, 0.0, ep.z),
                radius: if e.kind == EnemyKind::ShieldMech { 0.74 } else { 0.56 },
                height: 1.85,
            });
        }

        // 4. Dynamic Katana Light + Active Slash / Parry Glow
        let slash_norm = (self.slash_t / 0.22).clamp(0.0, 1.0);
        let blade_col = if self.slashes.iter().any(|s| s.parry_flash) {
            rgb(255, 232, 116)
        } else if chronos {
            rgb(118, 234, 255)
        } else {
            rgb(255, 194, 102)
        };
        let blade_light = ronin_pos.add(Vec3::new(self.facing * 0.55, 1.0, 0.15));
        scene.add_light(PointLight {
            pos: blade_light,
            color: blade_col,
            radius: if slash_norm > 0.05 { 5.2 } else { 3.6 },
            intensity: if slash_norm > 0.05 { 1.85 } else { 0.92 },
        });
        scene.emit_world_glow(
            blade_light,
            if slash_norm > 0.05 { 2.0 } else { 0.95 },
            blade_col,
            if slash_norm > 0.05 { 0.34 } else { 0.16 },
        );

        // 5. Coarse Slate Courtyard Floor + Gothic Hall Wall + Foreground Wrought-Iron Fence
        World3D::floor_grid(scene, 12, 5, 0.58, rgb(146, 152, 176), MaterialRamp::Stone);
        World3D::gothic_hall_wall(
            scene,
            -3.1,
            -10,
            10,
            0.58,
            rgb(112, 118, 148),
            rgb(252, 184, 86),
            self.t,
        );
        World3D::iron_fence(
            scene,
            2.9,
            -10,
            10,
            0.58,
            rgb(122, 128, 188),
            th.gold,
        );

        // Elevated courtyard balconies matching gameplay balconies
        let bal_y3 = (GROUND_Y - BALCONY_Y) / 14.5;
        for b in &self.balconies {
            let x0 = ((b.x / self.world_w.max(1.0)) - 0.5) * 14.0;
            let x1 = (((b.x + b.w) / self.world_w.max(1.0)) - 0.5) * 14.0;
            let steps = ((x1 - x0) / 0.55).round().clamp(3.0, 9.0) as i32;
            for s in 0..=steps {
                let bx = x0 + (x1 - x0) * (s as f32 / steps as f32);
                scene.emit_world_cell(WorldCell {
                    pos: Vec3::new(bx, bal_y3, -0.95),
                    normal: Vec3::UP,
                    base_color: rgb(116, 148, 186),
                    ramp: MaterialRamp::Metal,
                    emissive: 0.22,
                    glyph_override: Some(b'='),
                    scale_mul: 0.96,
                });
            }
        }

        // 6. Flanking Swaying Turquoise Foliage Trees (1-в-1 reference reel silhouette!)
        let tree_l = mesh_tree(self.t, rgb(118, 224, 188), rgb(96, 86, 82));
        scene.emit_mesh(&tree_l, Vec3::new(-5.8, 0.0, -1.65), 0.2, 1.02, 0.86, None);
        let tree_r = mesh_tree(self.t + 1.8, rgb(104, 212, 178), rgb(92, 82, 78));
        scene.emit_mesh(&tree_r, Vec3::new(6.1, 0.0, -1.65), 1.4, 0.84, 0.82, None);

        // 7. Playable 3D Ronin + Active Katana Slash Arc + Chronos Afterimages!
        let ronin_yaw = if self.facing >= 0.0 { -0.22 } else { 2.92 };
        // Compact Chronos/Dash afterimage aura markers
        for g in self.ghosts.iter().rev().take(3) {
            let f = (g.ttl / g.max_ttl.max(0.01)).clamp(0.0, 1.0);
            let gz = if g.y <= BALCONY_Y + 2.0 { -0.95 } else { 0.45 };
            let gp = to_3d(g.x, g.y, gz);
            emit_ring_3d(
                scene,
                gp.add(Vec3::new(0.0, 0.8, 0.0)),
                0.42,
                0.28,
                8,
                b':',
                rgb(104, 222, 250),
                0.85,
                (f * 175.0) as u8,
            );
        }

        let blink_hide = self.invuln_t > 0.0 && ((self.t * 18.0) as i32 % 2 == 0);
        if !blink_hide {
            let cloak_col = if self.hit_flash > 0.0 {
                rgb(255, 246, 236)
            } else if self.roll_t > 0.0 {
                rgb(138, 218, 248)
            } else {
                rgb(224, 228, 240)
            };
            let ronin = mesh_ronin(self.run_phase * 0.42, slash_norm, cloak_col, blade_col);
            let r_scale = if self.roll_t > 0.0 { 0.82 } else { 0.96 };
            scene.emit_mesh(&ronin, ronin_pos, ronin_yaw, r_scale, 0.62, None);
        }

        if slash_norm > 0.02 {
            let arc_col = if self.slashes.iter().any(|s| s.parry_flash) {
                rgb(255, 224, 108)
            } else {
                rgb(124, 236, 255)
            };
            let arc = mesh_katana_arc(slash_norm, arc_col);
            scene.emit_mesh(&arc, ronin_pos, ronin_yaw, 1.02, 0.76, None);
        }

        for r in &self.reflects {
            let p = 1.0 - (r.ttl / r.max_ttl.max(0.01)).clamp(0.0, 1.0);
            let rp = to_3d(r.x, r.y, 0.45);
            emit_ring_3d(
                scene,
                rp,
                0.55 + p * 1.35,
                0.45 + p * 1.15,
                14,
                b'*',
                rgb(255, 226, 114),
                1.0,
                ((1.0 - p) * 240.0) as u8,
            );
            scene.emit_world_glow(rp, 1.5, rgb(255, 224, 108), 0.34 * (1.0 - p));
        }

        // 8. Courtyard Enemies (`mesh_humanoid` & `mesh_drone`) + Laser Sight Telegraphs
        for e in self.enemies.iter().filter(|e| e.alive).take(6) {
            let ez = if e.y <= BALCONY_Y + 2.0 { -0.95 } else { 0.45 };
            let ep = to_3d(e.x, e.y, ez);
            let eyaw = if self.px < e.x { 2.95 } else { -0.20 };
            let tint = if e.flash > 0.0 {
                Some(rgb(255, 250, 240))
            } else {
                None
            };
            match e.kind {
                EnemyKind::Gunner => {
                    let m = mesh_humanoid(
                        self.t * 0.7 + e.x * 0.05,
                        rgb(168, 174, 204),
                        rgb(248, 204, 88),
                    );
                    scene.emit_mesh(&m, ep, eyaw, 0.92, 0.74, tint);
                }
                EnemyKind::ShieldMech => {
                    let m = mesh_humanoid(
                        self.t * 0.5 + e.x * 0.05,
                        rgb(228, 128, 92),
                        rgb(252, 208, 102),
                    );
                    scene.emit_mesh(&m, ep, eyaw, 1.08, 0.78, tint);
                    // Glowing cyan energy shield barrier in front of ShieldMech
                    let sh_x = ep.x + if self.px < e.x { -0.58 } else { 0.58 };
                    for sy in 0..4 {
                        scene.emit_world_cell(WorldCell {
                            pos: Vec3::new(sh_x, ep.y + 0.25 + sy as f32 * 0.38, ep.z),
                            normal: Vec3::new(-1.0, 0.0, 0.2).normalize(),
                            base_color: rgb(104, 232, 255),
                            ramp: MaterialRamp::Emissive,
                            emissive: 0.85,
                            glyph_override: Some(b'|'),
                            scale_mul: 0.92,
                        });
                    }
                    scene.emit_world_glow(Vec3::new(sh_x, ep.y + 0.85, ep.z), 0.9, rgb(104, 228, 255), 0.22);
                }
                EnemyKind::Blader => {
                    let m = mesh_drone(
                        self.t + e.x * 0.1,
                        rgb(228, 86, 108),
                        rgb(255, 226, 118),
                    );
                    scene.emit_mesh(&m, ep.add(Vec3::new(0.0, 0.92, 0.0)), eyaw, 1.15, 0.82, tint);
                    scene.emit_world_glow(ep.add(Vec3::new(0.0, 0.92, 0.0)), 0.9, rgb(238, 82, 108), 0.20);
                }
            }

            if e.aim_t > 0.0 {
                let target_p = to_3d(e.aim_target_x, e.aim_target_y, ronin_z);
                let lcol = if e.aim_t < 0.22 {
                    rgb(255, 240, 146)
                } else {
                    rgb(246, 198, 76)
                };
                emit_line_3d(scene, ep.add(Vec3::new(0.0, 1.05, 0.0)), target_p, 11, b'-', lcol, 0.72, 220);
                emit_glyph_3d(scene, ep.add(Vec3::new(0.0, 1.95, 0.0)), b'!', rgb(255, 228, 104), 1.25, 255, 0.6, 0.25);
            }
        }

        // 9. Deflectable Glowing Bullets + Chronos Trajectories + Parry Ring Indicator
        for (bi, b) in self.bullets.iter().filter(|b| b.alive).enumerate() {
            let bp = to_3d(b.x, b.y, 0.45);
            let tail = to_3d(b.x - b.vx * 0.055, b.y - b.vy * 0.055, 0.45);
            let col = if b.reflected {
                rgb(108, 234, 255)
            } else {
                rgb(255, 214, 88)
            };
            if bi < 4 {
                scene.add_light(PointLight {
                    pos: bp,
                    color: col,
                    radius: 2.6,
                    intensity: 1.1,
                });
            }
            emit_line_3d(scene, tail, bp, 4, b'=', col, 0.80, 235);
            emit_glyph_3d(scene, bp, b'@', rgb(255, 252, 238), 1.05, 255, 0.85, 0.34);

            if chronos && !b.reflected {
                let pred = to_3d(b.x + b.vx * 0.42, b.y + b.vy * 0.42, 0.45);
                emit_line_3d(scene, bp, pred, 9, b'.', rgb(252, 212, 92), 0.72, 185);
            }
            let dist_to_hero = (b.x - self.px).hypot(b.y - (self.py - 10.0));
            if !b.reflected && dist_to_hero < 38.0 {
                let pr = 0.58 + 0.14 * (self.t * 18.0).sin();
                emit_ring_3d(scene, bp, pr, pr * 0.75, 10, b'+', rgb(118, 240, 255), 0.82, 245);
            }
        }

        // 10. Nocturnal Rain Streaks & 3D Sparks
        let rain_spd = if chronos { 1.4 } else { 5.8 };
        let rain_col = if chronos {
            rgb(118, 206, 246)
        } else {
            rgb(96, 126, 162)
        };
        for i in 0..20 {
            let fi = i as f32;
            let rx = ((fi * 2.71 - self.t * rain_spd * 0.35).rem_euclid(14.0)) - 7.0;
            let ry = 4.6 - ((fi * 1.93 + self.t * rain_spd).rem_euclid(4.5));
            let rz = ((i % 5) as f32 - 2.0) * 1.1;
            emit_glyph_3d(scene, Vec3::new(rx, ry, rz), b'/', rain_col, 0.65, 155, 0.0, 0.0);
        }
        emit_world_particles_3d(&self.particles, scene, |wx, wy| to_3d(wx, wy, 0.55));

        // 11. Playfield Click Target (pushed BEFORE HUD buttons so HUD buttons sit on top!)
        scene.push_hit(HitRegion {
            x: 0.0,
            y: 0.08,
            w: 1.0,
            h: 0.82,
            action: HitAction::Custom(1),
            hover_label: Some(tr(lang, "Удар катаной", "Katana Slash").to_string()),
        });

        // 12. Bilingual Top Bar + Chronos Gauge + Clickable Action Buttons
        let (rank_str, r_col, _) = self.style_rank();
        let top_left = format!("KATANA ZERO  {}  [{}]", hp_hearts(self.hp, 3), rank_str);
        let top_center = format!(
            "{}: {}  ·  {}: {}  ·  {}: ×{}  ·  CHRONOS {}%",
            tr(lang, "Очки", "Score"),
            fmt_num(self.score),
            tr(lang, "Волна", "Wave"),
            self.wave,
            tr(lang, "Комбо", "Combo"),
            self.combo,
            self.chronos_energy as i32
        );
        let top_right = format!(
            "{} {}  ·  {}%",
            tr(lang, "Рекорд:", "Best:"),
            fmt_num(self.best),
            (self.zoom.cur * 100.0).round() as i32
        );
        CardHud::top_bar(scene, th, top_left, top_center, top_right);

        // Chronos sleek meter bar top-left under top bar
        scene.hud_box(HudBox {
            x: 0.02,
            y: 0.090,
            w: 0.19,
            h: 0.018,
            bg: rgb(16, 22, 34),
            border: Some(rgb(56, 86, 122)),
            alpha: 0.85,
            radius: 3.0,
        });
        let cfrac = (self.chronos_energy / 100.0).clamp(0.0, 1.0);
        if cfrac > 0.01 {
            scene.hud_box(HudBox {
                x: 0.022,
                y: 0.092,
                w: 0.186 * cfrac,
                h: 0.014,
                bg: if chronos { rgb(146, 240, 255) } else { rgb(86, 194, 238) },
                border: None,
                alpha: 0.95,
                radius: 2.0,
            });
        }
        scene.hud_text(HudText {
            x: 0.22,
            y: 0.099,
            text: if chronos {
                tr(lang, "CHRONOS ×0.3 АКТИВЕН", "CHRONOS ×0.3 ACTIVE").to_string()
            } else {
                format!("{}: {}", tr(lang, "РАНГ", "RANK"), rank_str)
            },
            color: if chronos { rgb(146, 240, 255) } else { r_col },
            size: 12.0,
            bold: true,
            align: HudAlign::Left,
        });

        // Stage Clear Banner
        if self.wave_banner_t > 0.0 && self.phase == Phase::Playing {
            scene.hud_box(HudBox {
                x: 0.30,
                y: 0.14,
                w: 0.40,
                h: 0.070,
                bg: rgb(18, 22, 34),
                border: Some(th.gold),
                alpha: 0.88,
                radius: 6.0,
            });
            scene.hud_text(HudText {
                x: 0.50,
                y: 0.175,
                text: format!(
                    "{} {}  ·  +350  ·  +1 ♥",
                    tr(lang, "ВОЛНА ЗАЧИЩЕНА! ЭТАП", "STAGE CLEAR! WAVE"),
                    self.wave
                ),
                color: th.gold,
                size: 14.0,
                bold: true,
                align: HudAlign::Center,
            });
        }

        // Bottom Dock + Clickable Action Buttons
        draw_bottom_dock_3d(scene, th);
        let by = 0.917;
        let bh = 0.056;
        scene.hud_button(
            0.025,
            by,
            0.19,
            bh,
            tr(lang, "⚔ УДАР [Space]", "⚔ SLASH [Space]"),
            HitAction::Custom(1),
            th.accent,
            slash_norm > 0.05,
        );
        scene.hud_button(
            0.225,
            by,
            0.20,
            bh,
            if chronos {
                tr(lang, "⏱ ХРОНОС ВКЛ [X]", "⏱ CHRONOS ON [X]")
            } else {
                tr(lang, "⏱ ХРОНОС [X]", "⏱ CHRONOS [X]")
            },
            HitAction::Custom(2),
            rgb(106, 222, 248),
            chronos,
        );
        scene.hud_button(
            0.435,
            by,
            0.16,
            bh,
            tr(lang, "💨 РЫВОК [←]", "💨 DASH [←]"),
            HitAction::Custom(3),
            th.accent2,
            self.roll_t > 0.0,
        );
        scene.hud_button(
            0.605,
            by,
            0.16,
            bh,
            tr(lang, "▲ ПРЫЖОК [↑]", "▲ JUMP [↑]"),
            HitAction::Custom(4),
            th.gold,
            false,
        );
        scene.hud_button(
            0.775,
            by,
            0.14,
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

        // 13. Bilingual Start / GameOver / Help Overlays
        if self.phase == Phase::Start {
            let tips = [
                tr(
                    lang,
                    "[Space / Клик] Удар катаной и отражение пуль  ·  [X] Замедление Chronos",
                    "[Space / Click] Katana slash & deflect bullets  ·  [X] Chronos slow-mo",
                ),
                tr(
                    lang,
                    "[↑] Двойной прыжок на балконы  ·  [←] Перекат  ·  [+/-] Зум камеры",
                    "[↑] Double-jump balconies  ·  [←] Evade dash  ·  [+/-] Camera zoom",
                ),
            ];
            draw_start_overlay_3d(
                scene,
                th,
                lang,
                "KATANA ZERO",
                tr(
                    lang,
                    "Ночной дворик Ронина — руби врагов и отражай золотые пули!",
                    "Moonlit Ronin courtyard — slash foes and deflect golden bullets!",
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
                    "• 3 жизни (♥♥♥) и 1.4 сек неуязвимости после попадания.",
                    "• 3 lives (♥♥♥) with 1.4s invulnerability after taking a hit.",
                ),
                tr(
                    lang,
                    "• [Space / Клик] — удар катаной. Руби пулю в голубом кольце, чтобы отразить её!",
                    "• [Space / Click] — katana slash. Slash bullets inside the cyan ring to deflect!",
                ),
                tr(
                    lang,
                    "• [X / C] — Chronos замедляет время ×0.3 и приближает камеру на траектории пуль.",
                    "• [X / C] — Chronos slows time to 0.3× and zooms camera onto bullet trajectories.",
                ),
                tr(
                    lang,
                    "• [↑] — двойной прыжок на балконы и за спину щитовикам. [←] — перекат-рывок.",
                    "• [↑] — double-jump balconies or over Shield Mechs. [←] — invulnerable roll dash.",
                ),
                tr(
                    lang,
                    "• [+/-] — плавный зум камеры. Зачистка волны даёт +350 очков и +1 ♥!",
                    "• [+/-] — smooth camera zoom. Clearing each wave awards +350 score and +1 ♥!",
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
