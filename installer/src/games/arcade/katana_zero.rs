//! Game 2: Katana ZERO — Neo-noir cyber-samurai rooftop action with Chronos slow-mo,
//! crisp katana crescent smear, golden parryable bullets with dashed yellow laser aims,
//! balconies, shield mechs, and giant BigFont Style Rank (D..S+)!

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::font::{draw_big, measure_big};
use crate::engine::sprite::{blit_sprite_centered, PopupManager, OUTLINE_DARK};
use crate::engine::ui::{
    draw_action_buttons, draw_bar_px, draw_gameover_card, draw_help_card, draw_here_marker,
    draw_start_card, draw_telegraph, draw_top_stats, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::arcade::{
    draw_calm_skyline, draw_dashed_line_px, draw_ground_shadow, shake_offset, DeathInfo, Phase,
    Stage, WorldParticles,
};
use crate::term::Key;

const GROUND_Y: f32 = 85.0;
const BALCONY_Y: f32 = 54.0;
const GRAVITY: f32 = 240.0;
const JUMP_VY: f32 = -88.0;

// BRIGHT crisp white+cyan samurai with flowing crimson scarf!
const PAL_SAMURAI: &[(char, Rgb)] = &[
    ('W', rgb(246, 248, 252)), // crisp white haori & katana core
    ('C', rgb(104, 222, 248)), // bright ice-cyan trim & visor glow
    ('R', rgb(236, 72, 92)),   // vivid flowing crimson scarf
    ('M', rgb(176, 44, 64)),   // scarf fold shadow
    ('D', rgb(30, 36, 52)),    // midnight charcoal hakama
    ('S', rgb(188, 212, 230)), // steel katana edge
];

const SAMURAI_RUN0: &[&str] = &[
    ".....WWWW...",
    "....WWCCWW..",
    ".RMR.WWWW...",
    "RR..WWCCWW..",
    "...WWWWWW.SS",
    "...WWCCWSS..",
    "....DDDD....",
    "...DD..DD...",
    "..DD....DD..",
    "..WW....DD..",
    ".........WW.",
    "............",
];

const SAMURAI_RUN1: &[&str] = &[
    ".....WWWW...",
    "....WWCCWW..",
    "RMR..WWWW...",
    ".RR.WWCCWW..",
    "...WWWWWWSS.",
    "...WWCCWSS..",
    "....DDDD....",
    "....DDDD....",
    "...DD..DD...",
    "...WW..WW...",
    "............",
    "............",
];

const SAMURAI_SLASH: &[&str] = &[
    "......WWWW....",
    ".....WWCCWW...",
    ".RRMR.WWWW..CC",
    "RR...WWCCWWCCW",
    "....WWWWWWWWW.",
    "....WWCCWW....",
    "....DDDDDD....",
    "...DD....DD...",
    "..WW......WW..",
    "..............",
];

const SAMURAI_ROLL: &[&str] = &[
    "....WWWW....",
    "..RRWWCCWW..",
    ".RRWWDDDDWW.",
    "..WWDDDDCC..",
    "....WWWW....",
];

const SAMURAI_JUMP: &[&str] = &[
    ".....WWWW...",
    "....WWCCWW..",
    ".RMR.WWWW...",
    "RR..WWCCWWSS",
    "...WWWWWWSS.",
    "...DDDDDD...",
    "..DD....DD..",
    "..WW....WW..",
    "............",
];

// DISTINCT AMBER-GOLD enemy palette — zero red-on-red mud against midnight slate!
const PAL_ENEMY: &[(char, Rgb)] = &[
    ('G', rgb(248, 206, 88)),  // bright amber-gold armor & visor
    ('O', rgb(198, 130, 48)),  // rich bronze coat
    ('Y', rgb(252, 236, 152)), // bright gold highlight
    ('D', rgb(36, 42, 58)),    // gunmetal dark body
    ('S', rgb(118, 134, 156)), // weapon barrel steel
    ('C', rgb(104, 214, 242)), // shield emitter core
];

const GUNNER_SPR: &[&str] = &[
    "...GGGG....",
    "..GGYYGG...",
    "...OOOO....",
    ".SSOOOOOO..",
    "SSSOOGGOO..",
    "...OOOOOO..",
    "....DDDD...",
    "...DD..DD..",
    "..DD....DD.",
    "..GG....GG.",
];

const SHIELD_MECH_SPR: &[&str] = &[
    "....GGGGGG...",
    "...GGYYYYGG..",
    ".CC.OOOOOO...",
    "CGG.OOGGOOO..",
    "CGG.OOOOOOO..",
    "CGG.OOGGOOO..",
    "CGG..DDDDD...",
    "CGG..DD.DD...",
    ".CC.DD...DD..",
    "....GG...GG..",
];

const BLADER_SPR: &[&str] = &[
    "....GGGG...",
    "...GGYYGG..",
    "..Y.OOOO...",
    ".YYOOOOOO..",
    "YY.OOGGOO..",
    "....DDDD...",
    "...DD..DD..",
    "..GG....GG.",
];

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

pub struct KatanaZero {
    w: usize,
    h: usize,
    world_w: f32,
    theme: Theme,
    rng: Rng,
    phase: Phase,
    show_help: bool,

    // Samurai state
    px: f32,
    py: f32,
    vx: f32,
    vy: f32,
    facing: f32,
    jumps_left: u8,
    drop_t: f32,
    slash_t: f32,
    slash_cd: f32,
    roll_t: f32,
    roll_cd: f32,
    hp: i32,
    invuln_t: f32,
    hit_flash: f32,

    // Chronos slow-mo & Style Rank
    chronos_on: bool,
    chronos_energy: f32, // 0..100
    style_pts: f32,      // 0..100+ maps to D, C, B, A, S, S+
    combo: i32,
    combo_t: f32,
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
            rng: Rng::from_time(),
            phase: Phase::Start,
            show_help: false,
            px: world_w * 0.24,
            py: GROUND_Y,
            vx: 0.0,
            vy: 0.0,
            facing: 1.0,
            jumps_left: 2,
            drop_t: 0.0,
            slash_t: 0.0,
            slash_cd: 0.0,
            roll_t: 0.0,
            roll_cd: 0.0,
            hp: 3,
            invuln_t: 0.0,
            hit_flash: 0.0,
            chronos_on: false,
            chronos_energy: 100.0,
            style_pts: 22.0,
            combo: 0,
            combo_t: 0.0,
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
        self.particles.clear();
        self.popups.clear();

        let w = self.world_w;
        self.px = w * 0.23;
        self.py = GROUND_Y;
        self.facing = 1.0;

        self.balconies.push(Balcony {
            x: w * 0.42,
            w: 44.0,
        });
        self.balconies.push(Balcony {
            x: w * 0.78,
            w: 42.0,
        });

        // Place an amber-gold gunner already aiming from balcony + one on rooftop for instant visual clarity!
        self.enemies.push(Enemy {
            kind: EnemyKind::Gunner,
            x: w * 0.72,
            y: GROUND_Y,
            vx: -14.0,
            hp: 1,
            aim_t: 0.48,
            fire_cd: 1.1,
            aim_target_x: self.px,
            aim_target_y: GROUND_Y - 11.0,
            flash: 0.0,
            alive: true,
        });
        self.enemies.push(Enemy {
            kind: EnemyKind::Gunner,
            x: w * 0.56,
            y: BALCONY_Y,
            vx: 0.0,
            hp: 1,
            aim_t: 0.0,
            fire_cd: 1.55,
            aim_target_x: self.px,
            aim_target_y: GROUND_Y - 11.0,
            flash: 0.0,
            alive: true,
        });
        self.enemies.push(Enemy {
            kind: EnemyKind::ShieldMech,
            x: w * 0.90,
            y: GROUND_Y,
            vx: -12.0,
            hp: 2,
            aim_t: 0.0,
            fire_cd: 2.0,
            aim_target_x: self.px,
            aim_target_y: GROUND_Y - 11.0,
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
        self.jumps_left = 2;
        self.drop_t = 0.0;
        self.slash_t = 0.0;
        self.slash_cd = 0.0;
        self.roll_t = 0.0;
        self.roll_cd = 0.0;
        self.hp = 3;
        self.invuln_t = 0.0;
        self.hit_flash = 0.0;
        self.chronos_on = false;
        self.chronos_energy = 100.0;
        self.style_pts = 15.0;
        self.combo = 0;
        self.combo_t = 0.0;
        self.kills = 0;
        self.parries = 0;
        self.score = 0;
        self.hitstop = 0.0;
        self.shake = 0.0;
        self.spawn_cd = 1.45;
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

    fn perform_slash(&mut self, sfx: &mut Sfx) {
        if self.slash_cd > 0.0 {
            return;
        }
        // Auto-orient toward nearest threat within close range if none in front
        let mut dir = self.facing;
        let threat_left = self.enemies.iter().any(|e| e.alive && e.x < self.px && (self.px - e.x) < 28.0)
            || self.bullets.iter().any(|b| b.alive && !b.reflected && b.x < self.px && (self.px - b.x) < 24.0);
        let threat_right = self.enemies.iter().any(|e| e.alive && e.x >= self.px && (e.x - self.px) < 36.0)
            || self.bullets.iter().any(|b| b.alive && !b.reflected && b.x >= self.px && (b.x - self.px) < 30.0);
        if threat_left && !threat_right {
            dir = -1.0;
        } else if threat_right {
            dir = 1.0;
        }
        self.facing = dir;
        self.slash_t = 0.22;
        self.slash_cd = 0.24;
        self.roll_t = 0.0;
        self.vx = dir * 68.0;
        sfx.play(SfxKind::Slash);

        let sx = self.px + dir * 13.0;
        let sy = self.py - 11.0;
        let mut parried_any = false;

        // 1. Parry golden bullets in generous arc!
        for i in 0..self.bullets.len() {
            if !self.bullets[i].alive || self.bullets[i].reflected {
                continue;
            }
            let bx = self.bullets[i].x;
            let by = self.bullets[i].y;
            let d = ((bx - sx).powi(2) + (by - sy).powi(2)).sqrt();
            if d < 22.0 || ((bx - self.px).abs() < 18.0 && (by - sy).abs() < 15.0) {
                self.bullets[i].reflected = true;
                self.bullets[i].vx = -self.bullets[i].vx * 1.45;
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
                    ttl: 0.28,
                    max_ttl: 0.28,
                });
                self.particles.burst(
                    &mut self.rng,
                    bx,
                    by,
                    18,
                    64.0,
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
        for i in 0..self.enemies.len() {
            if !self.enemies[i].alive {
                continue;
            }
            let ex = self.enemies[i].x;
            let ey = self.enemies[i].y;
            let ekind = self.enemies[i].kind;
            let dx = ex - self.px;
            let dy = (ey - 11.0) - sy;
            if dx * dir > -8.0 && dx * dir < 30.0 && dy.abs() < 18.0 {
                // Shield mech blocks frontal ground slashes unless struck from above or behind!
                let from_above = self.py < ey - 6.0;
                let from_behind = dx < -2.0;
                if ekind == EnemyKind::ShieldMech && !from_above && !from_behind {
                    self.enemies[i].flash = 0.14;
                    self.vx = -dir * 42.0;
                    blocked_spot = Some((ex - 6.0, ey - 12.0));
                    sfx.play(SfxKind::Deflect);
                    self.particles.burst(
                        &mut self.rng,
                        ex - 6.0,
                        ey - 12.0,
                        12,
                        46.0,
                        rgb(106, 222, 248),
                        rgb(248, 206, 88),
                        30.0,
                    );
                } else {
                    self.enemies[i].hp -= 1;
                    self.enemies[i].flash = 0.14;
                    if self.enemies[i].hp <= 0 || from_above || from_behind {
                        self.enemies[i].alive = false;
                        self.kills += 1;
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
                            ey - 11.0,
                            20,
                            68.0,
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
                        kill_events.push((ex, ey - 20.0, lbl, rgb(106, 222, 248)));
                    }
                }
            }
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
            ttl: 0.22,
            max_ttl: 0.22,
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
            self.py - 12.0,
            22,
            56.0,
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
                self.py - 26.0,
                "-1 ♥ НЕУЯЗВИМОСТЬ",
                self.theme.bg,
                self.theme.bad,
            );
        }
    }

    fn spawn_enemy(&mut self) {
        if self.enemies.len() >= 6 {
            return;
        }
        let roll = self.rng.range_usize(0, 100);
        let kind = if roll < 50 {
            EnemyKind::Gunner
        } else if roll < 76 {
            EnemyKind::Blader
        } else {
            EnemyKind::ShieldMech
        };

        // Choose rooftop or an active balcony
        let mut ey = GROUND_Y;
        let mut ex = self.world_w + 10.0;
        if kind == EnemyKind::Gunner && self.rng.f32() < 0.35 {
            if let Some(b) = self.balconies.iter().find(|b| b.x > self.world_w * 0.62) {
                ey = BALCONY_Y;
                ex = b.x + b.w * 0.55;
            }
        }
        let hp = if kind == EnemyKind::ShieldMech { 2 } else { 1 };
        let vx = match kind {
            EnemyKind::Gunner => -16.0,
            EnemyKind::ShieldMech => -13.0,
            EnemyKind::Blader => -24.0,
        };
        self.enemies.push(Enemy {
            kind,
            x: ex,
            y: ey,
            vx,
            hp,
            aim_t: 0.0,
            fire_cd: self.rng.range_f32(0.85, 1.5),
            aim_target_x: self.px,
            aim_target_y: self.py - 11.0,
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
        self.px = self.px.clamp(16.0, self.world_w - 16.0);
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
                            28.0,
                            rgb(106, 222, 248),
                            rgb(246, 248, 252),
                            40.0,
                        );
                    }
                }
                Key::Down => {
                    if self.py < GROUND_Y - 2.0 {
                        self.drop_t = 0.28;
                        self.vy = self.vy.max(60.0);
                        sfx.play(SfxKind::Select);
                    }
                }
                Key::Left => {
                    if self.roll_cd <= 0.0 {
                        self.roll_t = 0.34;
                        self.roll_cd = 0.46;
                        self.vx = -62.0;
                        self.facing = 1.0;
                        sfx.play(SfxKind::Boost);
                        self.particles.directional(
                            &mut self.rng,
                            self.px,
                            self.py - 6.0,
                            10,
                            0.0,
                            0.4,
                            36.0,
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
                            self.py - 28.0,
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
        if self.show_help {
            return;
        }
        self.popups.step(dt);
        self.shake = (self.shake - dt * 4.0).max(0.0);

        if self.phase == Phase::Start {
            self.scroll += dt * 18.0;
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

        if self.combo_t > 0.0 {
            self.combo_t -= dt;
            if self.combo_t <= 0.0 {
                self.combo = 0;
            }
        }
        self.style_pts = (self.style_pts - dt * 3.4).max(0.0);

        for s in &mut self.slashes {
            s.ttl -= dt;
        }
        self.slashes.retain(|s| s.ttl > 0.0);
        for r in &mut self.reflects {
            r.ttl -= dt;
        }
        self.reflects.retain(|r| r.ttl > 0.0);

        // Smooth camera rooftop scroll & samurai physics
        let scroll_spd = 26.0 * world_dt;
        self.scroll += scroll_spd;
        self.score += (scroll_spd * 0.45) as i64;
        self.best = self.best.max(self.score);

        // Gently guide samurai back toward sweet-spot left-center if idle
        let home_x = self.world_w * 0.28;
        if self.slash_t <= 0.0 && self.roll_t <= 0.0 {
            self.vx += (home_x - self.px).clamp(-22.0, 22.0) * dt * 2.2;
        }
        self.vx *= (1.0 - dt * 5.2).clamp(0.0, 1.0);
        self.px = (self.px + self.vx * dt).clamp(16.0, self.world_w * 0.68);

        let prev_y = self.py;
        self.vy += GRAVITY * dt;
        self.py += self.vy * dt;

        // Scroll balconies & check balcony landing
        for b in &mut self.balconies {
            b.x -= scroll_spd;
        }
        if self.balconies.iter().all(|b| b.x + b.w < self.world_w - 30.0) {
            self.balconies.push(Balcony {
                x: self.world_w + self.rng.range_f32(10.0, 28.0),
                w: self.rng.range_f32(36.0, 52.0),
            });
        }
        self.balconies.retain(|b| b.x + b.w > -20.0);

        let mut grounded = false;
        if self.vy >= 0.0 && self.drop_t <= 0.0 {
            for b in &self.balconies {
                if self.px + 4.0 >= b.x
                    && self.px - 4.0 <= b.x + b.w
                    && prev_y <= BALCONY_Y + 2.5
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
            self.spawn_cd = (1.65 - (self.kills as f32 * 0.025)).clamp(0.82, 1.65);
        }

        // Enemy AI (telegraph + aim laser + shoot / rush)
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
                    // Keep comfortable shooting distance
                    let desired = if e.y < GROUND_Y - 5.0 {
                        // Ride balcony smoothly
                        e.x - scroll_spd
                    } else {
                        let dist = e.x - px;
                        if dist > 62.0 {
                            e.x + e.vx * world_dt
                        } else if dist < 34.0 {
                            e.x + 14.0 * world_dt
                        } else {
                            e.x - scroll_spd * 0.35
                        }
                    };
                    e.x = desired;
                    if e.aim_t > 0.0 {
                        e.aim_t -= world_dt;
                        if e.aim_t <= 0.0 {
                            let dx = e.aim_target_x - (e.x - 5.0);
                            let dy = e.aim_target_y - (e.y - 12.0);
                            let d = (dx * dx + dy * dy).sqrt().max(1.0);
                            let spd = 96.0;
                            self.bullets.push(Bullet {
                                x: e.x - 5.0,
                                y: e.y - 12.0,
                                vx: dx / d * spd,
                                vy: dy / d * spd,
                                reflected: false,
                                alive: true,
                            });
                            sfx.play(SfxKind::Laser);
                            e.fire_cd = self.rng.range_f32(1.4, 2.0);
                        }
                    } else {
                        e.fire_cd -= world_dt;
                        if e.fire_cd <= 0.0 && e.x < self.world_w - 6.0 && e.x > 8.0 {
                            e.aim_t = 0.68;
                            e.aim_target_x = px;
                            e.aim_target_y = py - 11.0;
                        }
                    }
                }
                EnemyKind::ShieldMech => {
                    let dir_to_p = if px < e.x { -1.0 } else { 1.0 };
                    e.x += dir_to_p * 16.0 * world_dt;
                    if (e.x - px).abs() < 11.0 && (e.y - py).abs() < 14.0 && self.slash_t <= 0.0 {
                        contact_hit = Some((
                            "Таран бронированного щитовика",
                            "Перепрыгивай щитовика [↑] и бей катаной сверху или сзади!",
                            (e.x, e.y - 12.0),
                        ));
                    }
                }
                EnemyKind::Blader => {
                    if e.aim_t > 0.0 {
                        e.aim_t -= world_dt;
                        if e.aim_t <= 0.0 {
                            let dir_to_p = if px < e.x { -1.0 } else { 1.0 };
                            e.vx = dir_to_p * 95.0;
                            sfx.play(SfxKind::Slash);
                        }
                    } else {
                        e.x += e.vx * world_dt;
                        e.vx *= (1.0 - world_dt * 2.4).clamp(0.0, 1.0);
                        if e.vx.abs() < 20.0 {
                            let dir_to_p = if px < e.x { -1.0 } else { 1.0 };
                            e.x += dir_to_p * 20.0 * world_dt;
                            e.fire_cd -= world_dt;
                            if e.fire_cd <= 0.0 && (e.x - px).abs() < 68.0 {
                                e.aim_t = 0.52;
                                e.aim_target_x = px;
                                e.aim_target_y = py - 11.0;
                                e.fire_cd = 1.65;
                            }
                        }
                    }
                    if (e.x - px).abs() < 10.0 && (e.y - py).abs() < 13.0 && self.slash_t <= 0.0 {
                        contact_hit = Some((
                            "Рывок кибер-ниндзя",
                            "Когда видишь [!] — руби навстречу [Space] или перекатись [←]!",
                            (e.x, e.y - 11.0),
                        ));
                    }
                }
            }
        }

        // Bullets update & enemy/player hits
        let mut bullet_hit: Option<(f32, f32)> = None;
        let mut reflected_kills: Vec<(f32, f32)> = Vec::new();
        for b in &mut self.bullets {
            if !b.alive {
                continue;
            }
            let bdt = if b.reflected { dt } else { world_dt };
            b.x += b.vx * bdt;
            b.y += b.vy * bdt;
            if b.x < -10.0 || b.x > self.world_w + 15.0 || b.y < -10.0 || b.y > 105.0 {
                b.alive = false;
                continue;
            }
            if !b.reflected {
                if (b.x - px).abs() < 7.5 && b.y >= py - 21.0 && b.y <= py - 2.0 {
                    b.alive = false;
                    bullet_hit = Some((b.x, b.y));
                }
            } else {
                for e in &mut self.enemies {
                    if !e.alive {
                        continue;
                    }
                    if (b.x - e.x).abs() < 10.0 && b.y >= e.y - 22.0 && b.y <= e.y {
                        e.alive = false;
                        b.alive = false;
                        reflected_kills.push((e.x, e.y - 12.0));
                        break;
                    }
                }
            }
        }
        self.bullets.retain(|b| b.alive);
        self.enemies.retain(|e| e.alive && e.x > -24.0 && e.x < self.world_w + 55.0);

        for (rx, ry) in reflected_kills {
            self.kills += 1;
            self.add_style(26.0);
            self.score += 320;
            self.best = self.best.max(self.score);
            sfx.play(SfxKind::Hit);
            self.particles.burst(
                &mut self.rng,
                rx,
                ry,
                24,
                74.0,
                rgb(252, 224, 108),
                rgb(106, 222, 248),
                40.0,
            );
            self.push_popup_world(rx, ry - 12.0, "РИКОШЕТ! +320", self.theme.bg, self.theme.gold);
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
        let (sx_off, sy_off) = shake_offset(self.shake, self.t, st.scale);

        // 1. Deep midnight slate sky (calm sapphire shift when Chronos active — ZERO red mud!)
        let (sky_top, sky_bot) = if self.chronos_on {
            (rgb(8, 16, 30), rgb(16, 30, 50))
        } else {
            (rgb(10, 14, 24), rgb(19, 25, 39))
        };
        canvas.clear_grad_v(sky_top, sky_bot);

        let ground_px = st.px_y(GROUND_Y) + sy_off;

        // 2. Dark low-contrast distant rooftop silhouettes
        draw_calm_skyline(
            canvas,
            &st,
            self.scroll * 0.18,
            ground_px,
            rgb(14, 19, 31),
            rgb(44, 62, 86),
            73,
            (st.h_px * 0.55) as i32,
        );
        draw_calm_skyline(
            canvas,
            &st,
            self.scroll * 0.36,
            ground_px,
            rgb(20, 26, 40),
            rgb(62, 78, 98),
            97,
            (st.h_px * 0.34) as i32,
        );

        // 3. Subtle dark cool-slate rain streaks
        let rain_speed = if self.chronos_on { 16.0 } else { 58.0 };
        let rain_col = if self.chronos_on {
            rgb(56, 86, 118)
        } else {
            rgb(38, 52, 74)
        };
        let rain_count = (canvas.pw / 6).clamp(14, 48);
        for i in 0..rain_count {
            let rx = ((i * 37 + (self.t * rain_speed * 0.35) as usize) % canvas.pw.max(1)) as i32;
            let ry = st.top_px
                + ((i * 29 + (self.t * rain_speed) as usize) % (ground_px - st.top_px).max(1) as usize)
                    as i32;
            canvas.line_px(rx, ry, rx - 1, (ry + 3).min(ground_px - 1), rain_col);
        }

        // 4. Giant BigFont Style Rank (D..S+) cleanly in upper-right sky!
        let (rank_str, r_top, r_bot) = self.style_rank();
        let rank_sx = if st.scale >= 2.2 { 2 } else { 1 };
        let rank_sy = if st.scale >= 2.2 { 2 } else { 1 };
        let rw = measure_big(rank_str, rank_sx);
        let rx0 = (canvas.pw as i32 - rw - (8.0 * st.scale) as i32).max(4);
        let ry0 = st.top_px + 4;
        draw_big(canvas, rx0, ry0, rank_str, rank_sx, rank_sy, r_top, r_bot, true);
        let bar_y = ry0 + 7 * rank_sy + 2;
        draw_bar_px(
            canvas,
            rx0 - 2,
            bar_y,
            rw + 4,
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

        // 5. Rooftop Floor Deck & Elevated Steel Balconies
        let deck_h = (st.bot_px - ground_px).max(4);
        canvas.fill_rect_grad_v(
            0,
            ground_px,
            canvas.pw as i32,
            deck_h,
            rgb(30, 38, 54),
            rgb(16, 21, 31),
        );
        canvas.fill_rect_px(0, ground_px, canvas.pw as i32, 2, rgb(76, 98, 128));
        // Wet rooftop specular reflections
        let tile_step = (16.0 * st.scale).round().max(10.0) as i32;
        let shift = (self.scroll * st.w_px / self.world_w) as i32;
        let mut tx = -(shift.rem_euclid(tile_step));
        while tx < canvas.pw as i32 {
            canvas.fill_rect_px(tx, ground_px + 3, tile_step / 3, 1, rgb(48, 64, 88));
            tx += tile_step;
        }

        // Elevated balconies with crisp steel railing posts
        let bal_y = st.px_y(BALCONY_Y) + sy_off;
        let rail_h = (4.0 * st.scale).round().clamp(3.0, 8.0) as i32;
        for b in &self.balconies {
            let bx0 = st.px_x(b.x) + sx_off;
            let bw = st.len_x(b.w);
            canvas.fill_rect_px(bx0, bal_y, bw, 3, rgb(44, 56, 76));
            canvas.fill_rect_px(bx0, bal_y, bw, 1, rgb(104, 146, 182));
            // Top handrail
            canvas.fill_rect_px(bx0, bal_y - rail_h, bw, 1, rgb(56, 74, 100));
            let post_step = (bw / 5).max(5);
            let mut px_p = bx0;
            while px_p <= bx0 + bw {
                canvas.fill_rect_px(px_p, bal_y - rail_h, 1, rail_h, rgb(46, 60, 84));
                px_p += post_step;
            }
        }

        // 6. Distinct AMBER-GOLD Enemies + Pulsing [!] + Crisp Dashed Yellow Laser Aim!
        for e in &self.enemies {
            if !e.alive {
                continue;
            }
            let ex = st.px_x(e.x) + sx_off;
            let e_feet = st.px_y(e.y) + sy_off;
            draw_ground_shadow(canvas, ex, e_feet, (6.0 * st.scale) as i32);

            if e.aim_t > 0.0 {
                let ax = st.px_x(e.aim_target_x) + sx_off;
                let ay = st.px_y(e.aim_target_y) + sy_off;
                let origin_y = e_feet - (6.0 * st.scale) as i32;
                let laser_col = if e.aim_t < 0.22 {
                    rgb(255, 240, 142)
                } else {
                    rgb(246, 198, 72)
                };
                draw_dashed_line_px(
                    canvas,
                    ex - (4.0 * st.scale) as i32,
                    origin_y,
                    ax,
                    ay,
                    4,
                    3,
                    (self.t * 28.0) as i32,
                    laser_col,
                );
                draw_telegraph(
                    canvas,
                    th,
                    st.cell_x(e.x),
                    ((e_feet - (13.0 * st.scale) as i32).max(4) / 2) as usize,
                    1.0 - (e.aim_t / 0.68).clamp(0.0, 1.0),
                );
            }

            let (spr, sh) = match e.kind {
                EnemyKind::Gunner => (GUNNER_SPR, 10.0),
                EnemyKind::ShieldMech => (SHIELD_MECH_SPR, 10.0),
                EnemyKind::Blader => (BLADER_SPR, 8.0),
            };
            let sc = if e.kind == EnemyKind::ShieldMech {
                st.scale * 1.18
            } else {
                st.scale * 1.08
            };
            let dh = (sh * sc).round() as i32;
            let flash = if e.flash > 0.0 {
                Some(rgb(252, 248, 240))
            } else {
                None
            };
            blit_sprite_centered(
                canvas,
                spr,
                PAL_ENEMY,
                ex,
                e_feet - dh / 2,
                sc,
                sc,
                false,
                Some(OUTLINE_DARK),
                flash,
            );
        }

        // 7. Bright Golden Parryable Bullets + Chronos Predicted Paths!
        for b in &self.bullets {
            if !b.alive {
                continue;
            }
            let bx = st.px_x(b.x) + sx_off;
            let by = st.px_y(b.y) + sy_off;
            if self.chronos_on && !b.reflected {
                let tx = st.px_x(b.x + b.vx * 0.45) + sx_off;
                let ty = st.px_y(b.y + b.vy * 0.45) + sy_off;
                draw_dashed_line_px(canvas, bx, by, tx, ty, 3, 3, 0, rgb(246, 206, 86));
            }
            // Motion tail
            let tail_x = st.px_x(b.x - b.vx * 0.05) + sx_off;
            let tail_y = st.px_y(b.y - b.vy * 0.05) + sy_off;
            let (outer, core) = if b.reflected {
                (rgb(104, 222, 248), rgb(248, 252, 255))
            } else {
                (rgb(252, 212, 84), rgb(255, 252, 236))
            };
            canvas.thick_line_px(tail_x, tail_y, bx, by, 2, outer);
            let r = (2.0 * st.scale).round().clamp(2.0, 4.0) as i32;
            canvas.fill_circle_px(bx, by, r + 1, OUTLINE_DARK);
            canvas.fill_circle_px(bx, by, r, outer);
            canvas.fill_circle_px(bx, by, (r - 1).max(1), core);
        }

        // 8. Bright White+Cyan Samurai with Flowing Crimson Scarf!
        let hx = st.px_x(self.px) + sx_off;
        let h_feet = st.px_y(self.py) + sy_off;
        draw_ground_shadow(canvas, hx, h_feet, (6.5 * st.scale) as i32);

        let blink_hide = self.invuln_t > 0.0 && ((self.t * 18.0) as i32 % 2 == 0);
        if !blink_hide {
            let flip = self.facing < 0.0;
            let (spr, sh) = if self.slash_t > 0.0 {
                (SAMURAI_SLASH, 10.0)
            } else if self.roll_t > 0.0 {
                (SAMURAI_ROLL, 5.0)
            } else if self.py < GROUND_Y - 2.0 && self.vy.abs() > 2.0 {
                (SAMURAI_JUMP, 9.0)
            } else if ((self.t * 9.0) as usize) % 2 == 0 {
                (SAMURAI_RUN0, 12.0)
            } else {
                (SAMURAI_RUN1, 12.0)
            };
            let sc = st.scale * 1.05;
            let dh = (sh * sc).round() as i32;
            let flash = if self.hit_flash > 0.0 {
                Some(rgb(252, 248, 242))
            } else {
                None
            };
            // Roll cool cyan afterimage
            if self.roll_t > 0.0 {
                blit_sprite_centered(
                    canvas,
                    spr,
                    PAL_SAMURAI,
                    hx + (8.0 * st.scale) as i32,
                    h_feet - dh / 2,
                    sc,
                    sc,
                    flip,
                    None,
                    Some(rgb(48, 96, 132)),
                );
            }
            blit_sprite_centered(
                canvas,
                spr,
                PAL_SAMURAI,
                hx,
                h_feet - dh / 2,
                sc,
                sc,
                flip,
                Some(OUTLINE_DARK),
                flash,
            );
        }

        // 9. Glowing Crisp White-Cyan Katana Crescent Slash Smear Arc!
        for s in &self.slashes {
            let frac = (s.ttl / s.max_ttl).clamp(0.0, 1.0);
            let cx = st.px_x(s.x) + sx_off;
            let cy = st.px_y(s.y) + sy_off;
            let rx = (11.5 * st.scale).round() as f32;
            let ry = (9.5 * st.scale).round() as f32;
            let steps = 18;
            let outer_col = if s.parry_flash {
                rgb(252, 224, 108)
            } else {
                lerp_rgb(rgb(64, 168, 212), rgb(118, 232, 255), frac)
            };
            let core_col = rgb(248, 252, 255);
            let mut prev: Option<(i32, i32)> = None;
            for i in 0..=steps {
                let a = -1.25 + (i as f32 / steps as f32) * 2.50;
                let px = cx + (a.cos() * rx * s.dir).round() as i32;
                let py = cy + (a.sin() * ry).round() as i32;
                if let Some((lx, ly)) = prev {
                    canvas.thick_line_px(lx, ly, px, py, (2.0 * st.scale).clamp(2.0, 4.0) as i32, outer_col);
                    canvas.line_px(lx, ly, px, py, core_col);
                }
                prev = Some((px, py));
            }
        }

        // Clear reflection shockwave arc on bullet parry!
        for r in &self.reflects {
            let p = 1.0 - (r.ttl / r.max_ttl).clamp(0.0, 1.0);
            let rx = st.px_x(r.x) + sx_off;
            let ry = st.px_y(r.y) + sy_off;
            let rad = ((4.0 + p * 12.0) * st.scale).round() as i32;
            canvas.stroke_circle_px(rx, ry, rad, rgb(252, 224, 108));
            canvas.stroke_circle_px(rx, ry, (rad - 1).max(1), rgb(106, 222, 248));
        }

        // Chronos Energy gauge cleanly below rooftop edge
        let chr_w = (22.0 * st.scale).round().clamp(16.0, 56.0) as i32;
        let chr_x = (4.0 * st.scale).round() as i32;
        draw_bar_px(
            canvas,
            chr_x,
            ground_px + 3,
            chr_w,
            2,
            self.chronos_energy / 100.0,
            rgb(76, 178, 224),
            rgb(164, 242, 255),
            rgb(20, 26, 38),
        );
        let lbl_r = ((ground_px + 5) / 2).min(canvas.h.saturating_sub(5) as i32) as usize;
        if lbl_r < canvas.h.saturating_sub(4) {
            let c_lbl = if self.chronos_on {
                "CHRONOS АКТИВЕН"
            } else {
                "CHRONOS [X]"
            };
            canvas.put_text(
                chr_x.max(1) as usize,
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

        // 10. Particles & Popups
        self.particles.render(canvas, &st, sx_off, sy_off);
        self.popups.render(canvas);

        // 11. Top Stats & Context Russian Buttons
        let stats = [
            ("ОЧКИ", fmt_num(self.score), th.gold),
            ("РАНГ", rank_str.to_string(), r_top),
            ("ОТРАЖ.", format!("{}", self.parries), rgb(106, 222, 248)),
            ("CHRONOS", format!("{}%", self.chronos_energy as i32), th.accent2),
        ];
        draw_top_stats(canvas, th, "KATANA ZERO", &stats, Some((self.hp, 3)));

        let btns = match self.phase {
            Phase::Start => vec![
                ActionBtn::primary("Space", "В бой!", th.good),
                ActionBtn::normal("?", "Правила", th.accent2),
            ],
            Phase::Playing => vec![
                ActionBtn::primary("Space / →", "Удар / Отбить", th.accent),
                ActionBtn::primary("X", if self.chronos_on { "Chronos ВКЛ" } else { "Замедлить" }, rgb(106, 222, 248)),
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
            let hero_top_row = ((h_feet - (14.0 * st.scale) as i32).max(6) / 2) as usize;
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
                "Руби врагов катаной, замедляй время и отражай золотые пули!",
                &[
                    ("⚔ САМУРАЙ", rgb(106, 222, 248), "Взмах [Space / →] рубит врагов и отражает пули"),
                    ("◎ СТРЕЛОК", rgb(248, 206, 88), "Жёлтый лазер [!] предупреждает о выстреле"),
                    ("▣ ЩИТОВИК", rgb(232, 158, 72), "Блокирует в лоб — прыгай сверху [↑] и руби!"),
                ],
                &[
                    ("Space / →", "Удар катаной / Отражение пули"),
                    ("X / C", "Замедление Chronos (удобно ловить пули!)"),
                    ("↑ / ↓", "Двойной прыжок на балконы / спуск"),
                    ("←", "Перекат с неуязвимостью"),
                ],
                self.t,
            );
        } else if self.phase == Phase::GameOver {
            let spot_px = self.death.spot.map(|(wx, wy)| (st.px_x(wx), st.px_y(wy)));
            let score_line = format!(
                "Счёт: {}  ·  Ранг: {}  ·  Отражений: {}  ·  Рекорд: {}",
                fmt_num(self.score),
                rank_str,
                self.parries,
                fmt_num(self.best)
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
                    "• [Space / →] — удар катаной. Если ударить по золотой пуле — она полетит обратно во врага!",
                    "• [X / C] — Chronos замедляет врагов и пули в 3 раза, подсвечивая их траекторию.",
                    "• [↑] — двойной прыжок (запрыгивай на балконы и перепрыгивай щитовиков).",
                    "• [←] — перекат: даёт краткую неуязвимость против пуль и атак.",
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

pub fn create_katana_zero(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(KatanaZero::new(w, h))
}
