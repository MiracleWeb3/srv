//! Game 6: Polarity Kinetic (`create_typerunner`) — Ikaruga-inspired tactical polarity
//! bullet hell with CYAN & CORAL shields: absorb same-color bullets to charge Super Beam,
//! deal 2x damage to opposite-color enemies, build same-color 3-chains, and battle Polarity Core!

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::sprite::{blit_sprite_centered, PopupManager, OUTLINE_DARK};
use crate::engine::ui::{
    draw_action_buttons, draw_bar_px, draw_gameover_card, draw_help_card, draw_here_marker,
    draw_start_card, draw_top_stats, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::arcade::{shake_offset, DeathInfo, Phase, Stage, WorldParticles};
use crate::term::Key;

const CYAN_MAIN: Rgb = rgb(92, 218, 248);
const CYAN_CORE: Rgb = rgb(236, 250, 255);
const CYAN_DARK: Rgb = rgb(44, 114, 158);

const CORAL_MAIN: Rgb = rgb(242, 98, 118);
const CORAL_CORE: Rgb = rgb(255, 238, 242);
const CORAL_DARK: Rgb = rgb(146, 44, 62);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Polarity {
    Cyan,
    Coral,
}

impl Polarity {
    fn flip(self) -> Self {
        match self {
            Polarity::Cyan => Polarity::Coral,
            Polarity::Coral => Polarity::Cyan,
        }
    }
    fn main_rgb(self) -> Rgb {
        match self {
            Polarity::Cyan => CYAN_MAIN,
            Polarity::Coral => CORAL_MAIN,
        }
    }
    fn core_rgb(self) -> Rgb {
        match self {
            Polarity::Cyan => CYAN_CORE,
            Polarity::Coral => CORAL_CORE,
        }
    }
    fn label_ru(self) -> &'static str {
        match self {
            Polarity::Cyan => "ГОЛУБОЙ",
            Polarity::Coral => "КОРАЛЛОВЫЙ",
        }
    }
    fn palette(self) -> &'static [(char, Rgb)] {
        const PAL_CYAN: &[(char, Rgb)] = &[
            ('P', CYAN_MAIN),
            ('W', CYAN_CORE),
            ('D', CYAN_DARK),
            ('K', rgb(30, 38, 54)),
            ('G', rgb(246, 206, 102)),
        ];
        const PAL_CORAL: &[(char, Rgb)] = &[
            ('P', CORAL_MAIN),
            ('W', CORAL_CORE),
            ('D', CORAL_DARK),
            ('K', rgb(38, 28, 36)),
            ('G', rgb(246, 206, 102)),
        ];
        match self {
            Polarity::Cyan => PAL_CYAN,
            Polarity::Coral => PAL_CORAL,
        }
    }
}

// Large 13×11 Dual-Wing Polarity Fighter (~35×30 px on 270×65!)
const SHIP_CLEAN: &[&str] = &[
    "......W......",
    ".....WPW.....",
    "....WPPPW....",
    "...PPWWWPP...",
    "..PPWPPPWPP..",
    ".PPDPWWWPDPP.",
    "PPPP.PPP.PPPP",
    "PPP..PPP..PPP",
    "PP...DDD...PP",
    ".....D.D.....",
    ".....G.G.....",
];

const WEAVER_SPR: &[&str] = &[
    "..PP..PP..",
    ".PPPPPPPP.",
    "PPKWWWWKPP",
    ".PPPPPPPP.",
    "..DDWWDD..",
    "...DDDD...",
    "....PP....",
];

const CRUISER_SPR: &[&str] = &[
    "...PPPPPPP...",
    ".PPDDDDDDDPP.",
    "PPDWWPPPWWDPP",
    "PPPPWPPPWPPPP",
    ".PPDDDDDDDPP.",
    "..PP.PPP.PP..",
    ".....PPP.....",
];

// Huge 22×14 Polarity Core Boss (~60×38 px on 270×65!)
const BOSS_CORE_SPR: &[&str] = &[
    "......PPPPPPPPPP......",
    "....PPDDDDDDDDDDPP....",
    "..PPDDWWWWWWWWWWDDPP..",
    ".PPDWWPPPPPPPPPPWWDPP.",
    "PPDWPPDDWWWWWWDDPPWDPP",
    "PPDWPPDWGGGGGGWDPPWDPP",
    "PPDWPPDWGWWWWGWDPPWDPP",
    "PPDWPPDWGGGGGGWDPPWDPP",
    "PPDWPPDDWWWWWWDDPPWDPP",
    ".PPDWWPPPPPPPPPPWWDPP.",
    "..PPDDWWWWWWWWWWDDPP..",
    "....PPDDDDDDDDDDPP....",
    "......PPPPPPPPPP......",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum EnemyKind {
    Weaver,
    Cruiser,
}

struct Enemy {
    kind: EnemyKind,
    pol: Polarity,
    x: f32,
    y: f32,
    base_x: f32,
    vy: f32,
    phase: f32,
    hp: i32,
    fire_cd: f32,
    flash: f32,
    alive: bool,
}

struct PShot {
    pol: Polarity,
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    dmg: i32,
    alive: bool,
}

struct EBullet {
    pol: Polarity,
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    alive: bool,
}

struct CoreBoss {
    active: bool,
    pol: Polarity,
    x: f32,
    y: f32,
    vx: f32,
    hp: i32,
    max_hp: i32,
    spin: f32,
    fire_cd: f32,
    flip_cd: f32,
    flash: f32,
}

struct FlipRing {
    x: f32,
    y: f32,
    col: Rgb,
    ttl: f32,
    max_ttl: f32,
}

pub struct PolarityKinetic {
    w: usize,
    h: usize,
    world_w: f32,
    theme: Theme,
    rng: Rng,
    phase: Phase,
    show_help: bool,

    // Player
    px: f32,
    py: f32,
    vx: f32,
    vy: f32,
    pol: Polarity,
    hp: i32,
    invuln_t: f32,
    hit_flash: f32,
    fire_cd: f32,
    energy: f32, // 0..100 from absorbed bullets
    beam_t: f32,
    absorbed: i32,

    // Chain multiplier (Ikaruga 3-of-a-kind color chain!)
    last_kill_pol: Option<Polarity>,
    chain_count: i32,
    chain_mult: i32,

    // World
    t: f32,
    wave: i32,
    wave_kills: i32,
    spawn_cd: f32,
    score: i64,
    best: i64,
    ever_played: bool,
    hitstop: f32,
    shake: f32,

    enemies: Vec<Enemy>,
    pshots: Vec<PShot>,
    ebullets: Vec<EBullet>,
    boss: CoreBoss,
    rings: Vec<FlipRing>,
    particles: WorldParticles,
    popups: PopupManager,
    death: DeathInfo,
}

impl PolarityKinetic {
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
            px: world_w * 0.5,
            py: 80.0,
            vx: 0.0,
            vy: 0.0,
            pol: Polarity::Cyan,
            hp: 3,
            invuln_t: 0.0,
            hit_flash: 0.0,
            fire_cd: 0.0,
            energy: 50.0,
            beam_t: 0.0,
            absorbed: 0,
            last_kill_pol: None,
            chain_count: 0,
            chain_mult: 1,
            t: 0.0,
            wave: 1,
            wave_kills: 0,
            spawn_cd: 0.85,
            score: 0,
            best: 0,
            ever_played: false,
            hitstop: 0.0,
            shake: 0.0,
            enemies: Vec::new(),
            pshots: Vec::new(),
            ebullets: Vec::new(),
            boss: CoreBoss {
                active: false,
                pol: Polarity::Coral,
                x: world_w * 0.5,
                y: -16.0,
                vx: 20.0,
                hp: 40,
                max_hp: 40,
                spin: 0.0,
                fire_cd: 0.65,
                flip_cd: 5.5,
                flash: 0.0,
            },
            rings: Vec::new(),
            particles: WorldParticles::new(),
            popups: PopupManager::new(),
            death: DeathInfo::none(),
        };
        g.seed_opening_scene();
        g
    }

    fn seed_opening_scene(&mut self) {
        self.enemies.clear();
        self.pshots.clear();
        self.ebullets.clear();
        self.rings.clear();
        self.particles.clear();
        self.popups.clear();

        let w = self.world_w;
        self.px = w * 0.5;
        self.py = 80.0;
        self.pol = Polarity::Cyan;

        // Visible alternating Cyan & Coral enemies + sample crisp bullets for instant clarity!
        for i in 0..4 {
            let pol = if i % 2 == 0 {
                Polarity::Cyan
            } else {
                Polarity::Coral
            };
            let ex = w * (0.20 + i as f32 * 0.20);
            self.enemies.push(Enemy {
                kind: if i == 1 || i == 2 {
                    EnemyKind::Cruiser
                } else {
                    EnemyKind::Weaver
                },
                pol,
                x: ex,
                y: 18.0 + (i % 2) as f32 * 8.0,
                base_x: ex,
                vy: 8.5,
                phase: i as f32 * 1.2,
                hp: 4,
                fire_cd: 1.0 + i as f32 * 0.28,
                flash: 0.0,
                alive: true,
            });
        }
        // Scenic starter bullets nicely high up (plenty of time to react!)
        for i in 0..6 {
            let pol = if i % 2 == 0 {
                Polarity::Cyan
            } else {
                Polarity::Coral
            };
            self.ebullets.push(EBullet {
                pol,
                x: w * (0.18 + i as f32 * 0.13),
                y: 34.0 + (i % 2) as f32 * 5.0,
                vx: 0.0,
                vy: 28.0,
                alive: true,
            });
        }
    }

    fn reset_run(&mut self) {
        self.phase = Phase::Playing;
        self.ever_played = true;
        self.show_help = false;
        self.vx = 0.0;
        self.vy = 0.0;
        self.hp = 3;
        self.invuln_t = 0.0;
        self.hit_flash = 0.0;
        self.fire_cd = 0.0;
        self.energy = 50.0;
        self.beam_t = 0.0;
        self.absorbed = 0;
        self.last_kill_pol = None;
        self.chain_count = 0;
        self.chain_mult = 1;
        self.wave = 1;
        self.wave_kills = 0;
        self.spawn_cd = 0.9;
        self.score = 0;
        self.hitstop = 0.0;
        self.shake = 0.0;
        self.boss.active = false;
        self.death = DeathInfo::none();
        self.seed_opening_scene();
    }

    fn stage_now(&self) -> Stage {
        Stage::from_dims(self.w, self.h, self.world_w)
    }

    fn push_popup_world(&mut self, wx: f32, wy: f32, text: impl Into<String>, fg: Rgb, bg: Rgb) {
        let st = self.stage_now();
        self.popups
            .push(st.cell_x(wx) as f32, st.cell_y(wy) as f32, text, fg, bg);
    }

    fn flip_polarity(&mut self, sfx: &mut Sfx) {
        self.pol = self.pol.flip();
        sfx.play(SfxKind::Deflect);
        self.rings.push(FlipRing {
            x: self.px,
            y: self.py,
            col: self.pol.main_rgb(),
            ttl: 0.24,
            max_ttl: 0.24,
        });
    }

    fn trigger_super_beam(&mut self, sfx: &mut Sfx) {
        if self.energy < 50.0 || self.beam_t > 0.0 {
            return;
        }
        let dur = 0.9 + (self.energy / 100.0) * 0.75;
        self.energy = 0.0;
        self.beam_t = dur;
        self.shake = 0.85;
        sfx.play(SfxKind::Boost);
        self.push_popup_world(
            self.px,
            self.py - 18.0,
            "ПОЛЯРНЫЙ СУПЕР-ЛУЧ!",
            self.theme.bg,
            self.pol.main_rgb(),
        );
    }

    fn register_enemy_kill(&mut self, pol: Polarity, x: f32, y: f32) {
        self.wave_kills += 1;
        if self.last_kill_pol == Some(pol) {
            self.chain_count += 1;
            if self.chain_count % 3 == 0 {
                self.chain_mult = (self.chain_mult + 1).min(6);
                let bonus = 220 * self.chain_mult as i64;
                self.score += bonus;
                self.push_popup_world(
                    x,
                    y - 8.0,
                    format!("ЦЕПЬ ×{}! +{}", self.chain_mult, bonus),
                    self.theme.bg,
                    self.theme.gold,
                );
            }
        } else {
            self.last_kill_pol = Some(pol);
            self.chain_count = 1;
            self.chain_mult = 1;
        }
        self.score += 100 * self.chain_mult as i64;
        self.best = self.best.max(self.score);
    }

    fn spawn_boss(&mut self) {
        let hp = 40 + (self.wave - 1) * 18;
        self.boss = CoreBoss {
            active: true,
            pol: Polarity::Coral,
            x: self.world_w * 0.5,
            y: -14.0,
            vx: 18.0 + self.wave as f32 * 2.5,
            hp,
            max_hp: hp,
            spin: 0.0,
            fire_cd: 0.75,
            flip_cd: 5.5,
            flash: 0.0,
        };
        self.push_popup_world(
            self.world_w * 0.5,
            24.0,
            format!("⚠ ЯДРО ИКАРУГИ · ВОЛНА {}!", self.wave),
            self.theme.bg,
            self.theme.warn,
        );
    }

    fn take_damage(&mut self, cause: &str, tip: &str, spot: (f32, f32), sfx: &mut Sfx) {
        if self.invuln_t > 0.0 || self.phase != Phase::Playing {
            return;
        }
        self.hp -= 1;
        self.chain_count = 0;
        self.chain_mult = 1;
        self.invuln_t = 1.4;
        self.hit_flash = 0.16;
        self.hitstop = 0.055;
        self.shake = 1.0;
        self.particles.burst(
            &mut self.rng,
            self.px,
            self.py,
            22,
            58.0,
            CORAL_MAIN,
            rgb(246, 206, 102),
            0.0,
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
                self.px,
                self.py - 16.0,
                "-1 ♥ НЕУЯЗВИМОСТЬ",
                self.theme.bg,
                self.theme.bad,
            );
        }
    }
}

impl Game for PolarityKinetic {
    fn title(&self) -> &str {
        "Polarity Kinetic"
    }

    fn resize(&mut self, w: usize, h: usize) {
        self.w = w.max(40);
        self.h = h.max(16);
        self.world_w = Stage::world_w_for(w, h);
        self.px = self.px.clamp(14.0, self.world_w - 14.0);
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
                Key::Left => self.vx = (self.vx - 54.0).clamp(-104.0, 104.0),
                Key::Right => self.vx = (self.vx + 54.0).clamp(-104.0, 104.0),
                Key::Up => self.vy = (self.vy - 48.0).clamp(-86.0, 86.0),
                Key::Down => self.vy = (self.vy + 48.0).clamp(-86.0, 86.0),
                Key::Space | Key::Action => self.flip_polarity(sfx),
                Key::Alt | Key::Enter => self.trigger_super_beam(sfx),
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
            for e in &mut self.enemies {
                e.phase += dt * 2.0;
                e.x = e.base_x + e.phase.sin() * 8.0;
            }
            return;
        }
        if self.phase != Phase::Playing {
            return;
        }
        if self.hitstop > 0.0 {
            self.hitstop -= dt;
            return;
        }

        self.invuln_t = (self.invuln_t - dt).max(0.0);
        self.hit_flash = (self.hit_flash - dt).max(0.0);
        self.beam_t = (self.beam_t - dt).max(0.0);

        for r in &mut self.rings {
            r.ttl -= dt;
        }
        self.rings.retain(|r| r.ttl > 0.0);

        self.px = (self.px + self.vx * dt).clamp(14.0, self.world_w - 14.0);
        self.py = (self.py + self.vy * dt).clamp(32.0, 90.0);
        let damp = (1.0 - dt * 5.8).clamp(0.0, 1.0);
        self.vx *= damp;
        self.vy *= damp;

        // Auto-fire polarity twin cannons
        self.fire_cd -= dt;
        if self.fire_cd <= 0.0 && self.beam_t <= 0.0 {
            self.fire_cd = 0.17;
            self.pshots.push(PShot {
                pol: self.pol,
                x: self.px - 4.0,
                y: self.py - 8.0,
                vx: 0.0,
                vy: -138.0,
                dmg: 1,
                alive: true,
            });
            self.pshots.push(PShot {
                pol: self.pol,
                x: self.px + 4.0,
                y: self.py - 8.0,
                vx: 0.0,
                vy: -138.0,
                dmg: 1,
                alive: true,
            });
        }

        // Super Beam vaporizes bullets & deals heavy beam damage!
        if self.beam_t > 0.0 {
            let bw = 13.0;
            for b in &mut self.ebullets {
                if b.alive && (b.x - self.px).abs() <= bw && b.y < self.py {
                    b.alive = false;
                    self.score += 20;
                }
            }
            let mut beam_kills: Vec<(Polarity, f32, f32)> = Vec::new();
            for e in &mut self.enemies {
                if e.alive && (e.x - self.px).abs() <= bw + 6.0 && e.y < self.py {
                    e.alive = false;
                    beam_kills.push((e.pol, e.x, e.y));
                    self.particles
                        .burst(&mut self.rng, e.x, e.y, 14, 52.0, e.pol.main_rgb(), e.pol.core_rgb(), 0.0);
                }
            }
            for (kp, kx, ky) in beam_kills {
                self.register_enemy_kill(kp, kx, ky);
            }
            if self.boss.active && (self.boss.x - self.px).abs() < 24.0 && ((self.t * 24.0) as i32) % 2 == 0 {
                let d = if self.boss.pol != self.pol { 2 } else { 1 };
                self.boss.hp -= d;
                self.boss.flash = 0.08;
                self.score += 30;
            }
        }

        // Spawn enemies or Polarity Core Boss
        if !self.boss.active && self.wave_kills >= 12 + self.wave * 3 {
            self.spawn_boss();
        }
        if !self.boss.active {
            self.spawn_cd -= dt;
            if self.spawn_cd <= 0.0 && self.enemies.len() < 8 {
                let pol = if self.rng.f32() < 0.5 {
                    Polarity::Cyan
                } else {
                    Polarity::Coral
                };
                let kind = if self.rng.f32() < 0.62 {
                    EnemyKind::Weaver
                } else {
                    EnemyKind::Cruiser
                };
                let ex = self.rng.range_f32(18.0, self.world_w - 18.0);
                self.enemies.push(Enemy {
                    kind,
                    pol,
                    x: ex,
                    y: -8.0,
                    base_x: ex,
                    vy: if kind == EnemyKind::Weaver { 13.0 } else { 8.5 },
                    phase: self.rng.range_f32(0.0, 6.2),
                    hp: if kind == EnemyKind::Weaver {
                        3 + self.wave / 2
                    } else {
                        7 + self.wave
                    },
                    fire_cd: self.rng.range_f32(0.65, 1.3),
                    flash: 0.0,
                    alive: true,
                });
                self.spawn_cd = (1.05 - self.wave as f32 * 0.06).clamp(0.46, 1.05);
            }
        }

        // Player shots step & 2x opposite-color damage!
        let mut shot_kills: Vec<(Polarity, f32, f32)> = Vec::new();
        for s in &mut self.pshots {
            if !s.alive {
                continue;
            }
            s.x += s.vx * dt;
            s.y += s.vy * dt;
            if s.y < -10.0 {
                s.alive = false;
                continue;
            }
            for e in &mut self.enemies {
                if !e.alive {
                    continue;
                }
                if (s.x - e.x).abs() < 9.0 && (s.y - e.y).abs() < 9.0 {
                    s.alive = false;
                    let mult = if s.pol != e.pol { 2 } else { 1 };
                    e.hp -= s.dmg * mult;
                    e.flash = 0.08;
                    if e.hp <= 0 {
                        e.alive = false;
                        shot_kills.push((e.pol, e.x, e.y));
                        sfx.play(SfxKind::Hit);
                        self.particles.burst(
                            &mut self.rng,
                            e.x,
                            e.y,
                            14,
                            52.0,
                            e.pol.main_rgb(),
                            e.pol.core_rgb(),
                            0.0,
                        );
                    }
                    break;
                }
            }
            if s.alive && self.boss.active && (s.x - self.boss.x).abs() < 18.0 && (s.y - self.boss.y).abs() < 14.0 {
                s.alive = false;
                let mult = if s.pol != self.boss.pol { 2 } else { 1 };
                self.boss.hp -= s.dmg * mult;
                self.boss.flash = 0.08;
                self.score += 15 * mult as i64;
                self.best = self.best.max(self.score);
            }
        }
        for (kp, kx, ky) in shot_kills {
            self.register_enemy_kill(kp, kx, ky);
        }

        // Boss AI: spinning alternating cyan+coral rings!
        if self.boss.active {
            self.boss.flash = (self.boss.flash - dt).max(0.0);
            self.boss.y += (22.0 - self.boss.y) * (dt * 2.5).min(1.0);
            self.boss.x += self.boss.vx * dt;
            if self.boss.x < 34.0 {
                self.boss.x = 34.0;
                self.boss.vx = self.boss.vx.abs();
            } else if self.boss.x > self.world_w - 34.0 {
                self.boss.x = self.world_w - 34.0;
                self.boss.vx = -self.boss.vx.abs();
            }
            self.boss.spin += dt * 1.45;
            self.boss.flip_cd -= dt;
            if self.boss.flip_cd <= 0.0 {
                self.boss.pol = self.boss.pol.flip();
                self.boss.flip_cd = 5.2;
                let bp = self.boss.pol;
                let bx = self.boss.x;
                let by = self.boss.y;
                self.push_popup_world(
                    bx,
                    by - 12.0,
                    format!("ЯДРО: {}", bp.label_ru()),
                    self.theme.bg,
                    bp.main_rgb(),
                );
            }
            self.boss.fire_cd -= dt;
            if self.boss.fire_cd <= 0.0 {
                self.boss.fire_cd = 0.72;
                let spokes = 8;
                for k in 0..spokes {
                    let a = self.boss.spin + (k as f32 / spokes as f32) * std::f32::consts::TAU;
                    let bp = if k % 2 == 0 {
                        self.boss.pol
                    } else {
                        self.boss.pol.flip()
                    };
                    self.ebullets.push(EBullet {
                        pol: bp,
                        x: self.boss.x,
                        y: self.boss.y + 4.0,
                        vx: a.cos() * 44.0,
                        vy: (a.sin() * 44.0).max(16.0),
                        alive: true,
                    });
                }
            }

            if self.boss.hp <= 0 {
                let bx = self.boss.x;
                let by = self.boss.y;
                self.boss.active = false;
                self.wave += 1;
                self.wave_kills = 0;
                self.score += 1000;
                self.best = self.best.max(self.score);
                self.hp = (self.hp + 1).min(3);
                self.energy = 100.0;
                sfx.play(SfxKind::Win);
                self.particles
                    .burst(&mut self.rng, bx, by, 44, 86.0, CYAN_MAIN, CORAL_MAIN, 0.0);
                let nw = self.wave;
                self.push_popup_world(
                    bx,
                    by + 8.0,
                    format!("ЯДРО ПОВЕРЖЕНО! ВОЛНА {} · +1 ♥", nw),
                    self.theme.bg,
                    self.theme.gold,
                );
            }
        }

        // Enemies move & emit polarity bullet spreads
        let px = self.px;
        let py = self.py;
        let mut hit_ev: Option<(String, String, (f32, f32))> = None;
        for e in &mut self.enemies {
            if !e.alive {
                continue;
            }
            e.flash = (e.flash - dt).max(0.0);
            e.phase += dt * 2.4;
            e.y += e.vy * dt;
            e.x = (e.base_x + e.phase.sin() * 12.0).clamp(12.0, self.world_w - 12.0);
            e.fire_cd -= dt;
            if e.fire_cd <= 0.0 && e.y > 6.0 && e.y < 66.0 {
                if e.kind == EnemyKind::Cruiser {
                    for &vx in &[-20.0f32, 0.0, 20.0] {
                        self.ebullets.push(EBullet {
                            pol: e.pol,
                            x: e.x,
                            y: e.y + 6.0,
                            vx,
                            vy: 42.0,
                            alive: true,
                        });
                    }
                    e.fire_cd = 1.45;
                } else {
                    let dx = px - e.x;
                    let dy = py - e.y;
                    let len = dx.hypot(dy).max(1.0);
                    self.ebullets.push(EBullet {
                        pol: e.pol,
                        x: e.x,
                        y: e.y + 5.0,
                        vx: dx / len * 44.0,
                        vy: dy / len * 44.0,
                        alive: true,
                    });
                    e.fire_cd = 1.25;
                }
            }
            if (e.x - px).abs() < 9.5 && (e.y - py).abs() < 9.5 {
                e.alive = false;
                hit_ev = Some((
                    "Столкновение с вражеским истребителем".to_string(),
                    "Маневрируй [WASD] и бей противоположным цветом для ×2 урона!".to_string(),
                    (e.x, e.y),
                ));
            }
            if e.y > 106.0 {
                e.alive = false;
            }
        }

        // Enemy bullets: ABSORB same color, DAMAGE opposite color!
        let p_pol = self.pol;
        for b in &mut self.ebullets {
            if !b.alive {
                continue;
            }
            b.x += b.vx * dt;
            b.y += b.vy * dt;
            if b.y > 104.0 || b.y < -8.0 || b.x < -8.0 || b.x > self.world_w + 8.0 {
                b.alive = false;
                continue;
            }
            let d = (b.x - px).hypot(b.y - py);
            if b.pol == p_pol {
                // Generous shield absorption radius!
                if d < 12.5 {
                    b.alive = false;
                    self.absorbed += 1;
                    self.energy = (self.energy + 11.0).min(100.0);
                    self.score += 30;
                    self.best = self.best.max(self.score);
                    sfx.play(SfxKind::Coin);
                    self.particles.burst(
                        &mut self.rng,
                        b.x,
                        b.y,
                        6,
                        28.0,
                        p_pol.main_rgb(),
                        p_pol.core_rgb(),
                        0.0,
                    );
                }
            } else if d < 7.0 {
                b.alive = false;
                let cause = format!(
                    "Попадание {} пулей в {} щит",
                    b.pol.label_ru(),
                    p_pol.label_ru()
                );
                let tip = "Жми [Space], чтобы совпасть цветом с пулями и поглотить их в энергию Супер-луча!"
                    .to_string();
                hit_ev = Some((cause, tip, (b.x, b.y)));
            }
        }

        self.enemies.retain(|e| e.alive);
        self.pshots.retain(|s| s.alive);
        self.ebullets.retain(|b| b.alive);

        if let Some((c, tip, spot)) = hit_ev {
            self.take_damage(&c, &tip, spot, sfx);
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let th = &self.theme;
        let st = Stage::from_canvas(canvas, self.world_w);
        let (sx_off, sy_off) = shake_offset(self.shake, self.t, st.scale);

        // 1. Calm deep midnight-slate carrier trench backdrop (zero visual clutter!)
        canvas.clear_grad_v(rgb(10, 14, 24), rgb(16, 22, 35));
        let lane_step = (24.0 * st.scale).round().max(14.0) as i32;
        let mut lx = lane_step;
        while lx < canvas.pw as i32 {
            canvas.fill_rect_px(lx, st.top_px, 1, (st.bot_px - st.top_px).max(1), rgb(20, 27, 42));
            lx += lane_step;
        }
        // Subtle vertical scrolling carrier cross-ribs
        let rib_step = (18.0 * st.scale).round().max(10.0) as i32;
        let r_shift = (self.t * 28.0) as i32;
        let mut ry = st.top_px + (r_shift.rem_euclid(rib_step));
        while ry < st.bot_px {
            canvas.fill_rect_px(0, ry, canvas.pw as i32, 1, rgb(18, 24, 38));
            ry += rib_step;
        }

        // 2. Super Polarity Beam!
        let hx = st.px_x(self.px) + sx_off;
        let hy = st.px_y(self.py) + sy_off;
        if self.beam_t > 0.0 {
            let bw = (13.0 * st.scale).round().clamp(7.0, 34.0) as i32;
            let cw = (bw / 2).max(2);
            canvas.fill_rect_px(hx - bw / 2, st.top_px, bw, (hy - st.top_px).max(1), self.pol.main_rgb());
            canvas.fill_rect_px(hx - cw / 2, st.top_px, cw, (hy - st.top_px).max(1), self.pol.core_rgb());
        }

        // 3. Polarity Core Boss
        if self.boss.active {
            let bx = st.px_x(self.boss.x) + sx_off;
            let by = st.px_y(self.boss.y) + sy_off;
            let flash = if self.boss.flash > 0.0 {
                Some(rgb(252, 250, 246))
            } else {
                None
            };
            blit_sprite_centered(
                canvas,
                BOSS_CORE_SPR,
                self.boss.pol.palette(),
                bx,
                by,
                st.scale * 1.05,
                st.scale * 1.05,
                false,
                Some(OUTLINE_DARK),
                flash,
            );
            let bar_w = (canvas.pw as i32 / 3).clamp(26, 94);
            let bar_x = (canvas.pw as i32 - bar_w) / 2;
            draw_bar_px(
                canvas,
                bar_x,
                st.top_px + 2,
                bar_w,
                3,
                self.boss.hp as f32 / self.boss.max_hp.max(1) as f32,
                self.boss.pol.main_rgb(),
                self.boss.pol.core_rgb(),
                rgb(24, 30, 44),
            );
            canvas.put_text_centered(
                0,
                canvas.w,
                ((st.top_px + 6) / 2) as usize,
                &format!("ЯДРО ИКАРУГИ · {}", self.boss.pol.label_ru()),
                self.boss.pol.main_rgb(),
                None,
                true,
            );
        }

        // 4. Polarity Enemies
        for e in &self.enemies {
            if !e.alive {
                continue;
            }
            let ex = st.px_x(e.x) + sx_off;
            let ey = st.px_y(e.y) + sy_off;
            let spr = match e.kind {
                EnemyKind::Weaver => WEAVER_SPR,
                EnemyKind::Cruiser => CRUISER_SPR,
            };
            let flash = if e.flash > 0.0 {
                Some(rgb(252, 250, 246))
            } else {
                None
            };
            blit_sprite_centered(
                canvas,
                spr,
                e.pol.palette(),
                ex,
                ey,
                st.scale * 1.02,
                st.scale * 1.02,
                false,
                Some(OUTLINE_DARK),
                flash,
            );
        }

        // 5. Player Polarity Shots
        for s in &self.pshots {
            if !s.alive {
                continue;
            }
            let x = st.px_x(s.x) + sx_off;
            let y = st.px_y(s.y) + sy_off;
            let bh = (3.4 * st.scale).round().clamp(2.0, 7.0) as i32;
            canvas.fill_rect_px(x, y - bh / 2, (st.scale * 0.7).clamp(1.0, 2.0) as i32, bh, s.pol.main_rgb());
        }

        // 6. High-Contrast Enemy Bullets (Cyan vs Coral — crystal clear!)
        for b in &self.ebullets {
            if !b.alive {
                continue;
            }
            let x = st.px_x(b.x) + sx_off;
            let y = st.px_y(b.y) + sy_off;
            let r = (2.1 * st.scale).round().clamp(2.0, 4.0) as i32;
            canvas.fill_circle_px(x, y, r + 1, OUTLINE_DARK);
            canvas.fill_circle_px(x, y, r, b.pol.main_rgb());
            canvas.fill_circle_px(x, y, (r - 1).max(1), b.pol.core_rgb());
        }

        // 7. Polarity Flip Rings & Player Ship with Crisp Polarity Shield Ring!
        for r in &self.rings {
            let p = 1.0 - (r.ttl / r.max_ttl).clamp(0.0, 1.0);
            let rad = ((7.0 + p * 12.0) * st.scale).round() as i32;
            canvas.stroke_circle_px(st.px_x(r.x) + sx_off, st.px_y(r.y) + sy_off, rad, r.col);
        }

        let blink_hide = self.invuln_t > 0.0 && ((self.t * 18.0) as i32 % 2 == 0);
        if !blink_hide {
            let shield_r = (8.8 * st.scale).round() as i32;
            canvas.stroke_circle_px(hx, hy, shield_r, self.pol.main_rgb());
            let flash = if self.hit_flash > 0.0 {
                Some(rgb(252, 250, 246))
            } else {
                None
            };
            blit_sprite_centered(
                canvas,
                SHIP_CLEAN,
                self.pol.palette(),
                hx,
                hy,
                st.scale * 1.04,
                st.scale * 1.04,
                false,
                Some(OUTLINE_DARK),
                flash,
            );
        }

        // Super Energy bar cleanly under player
        let gw = (15.0 * st.scale).round() as i32;
        draw_bar_px(
            canvas,
            hx - gw / 2,
            (hy + (9.5 * st.scale) as i32).min(st.bot_px - 3),
            gw,
            2,
            self.energy / 100.0,
            self.pol.main_rgb(),
            lerp_rgb(self.pol.main_rgb(), rgb(252, 236, 146), if self.energy >= 50.0 { 0.6 } else { 0.0 }),
            rgb(20, 26, 40),
        );

        // 8. Particles & Popups
        self.particles.render(canvas, &st, sx_off, sy_off);
        self.popups.render(canvas);

        // 9. Top Stats & Context Buttons
        let stats = [
            ("ОЧКИ", fmt_num(self.score), th.gold),
            ("ЩИТ", self.pol.label_ru().to_string(), self.pol.main_rgb()),
            ("ЛУЧ", format!("{}%", self.energy as i32), if self.energy >= 50.0 { th.gold } else { th.accent2 }),
            ("ЦЕПЬ", format!("×{}", self.chain_mult), th.good),
        ];
        draw_top_stats(canvas, th, "POLARITY KINETIC", &stats, Some((self.hp, 3)));

        let btns = match self.phase {
            Phase::Start => vec![
                ActionBtn::primary("Space", "Взлёт!", th.good),
                ActionBtn::normal("?", "Правила", th.accent2),
            ],
            Phase::Playing => vec![
                ActionBtn::primary("Space", "Сменить цвет щита", self.pol.main_rgb()),
                ActionBtn::primary(
                    "X / Enter",
                    if self.energy >= 50.0 { "СУПЕР-ЛУЧ!" } else { "Заряди ≥50%" },
                    if self.energy >= 50.0 { th.gold } else { th.muted },
                ),
                ActionBtn::normal("WASD", "Маневры", th.accent2),
                ActionBtn::normal("R", "Заново", th.muted),
            ],
            Phase::GameOver => vec![
                ActionBtn::primary("Space", "Ещё раз", th.good),
                ActionBtn::normal("Tab", "Другая игра", th.accent2),
            ],
        };
        draw_action_buttons(canvas, th, &btns);

        // 10. Overlays
        if self.phase == Phase::Start {
            let hero_top_row = ((hy - (9.0 * st.scale) as i32).max(6) / 2) as usize;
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
                "POLARITY KINETIC",
                "Поглощай пули СВОЕГО цвета и сжигай врагов противоположного!",
                &[
                    ("◉ ГОЛУБОЙ", CYAN_MAIN, "Поглощает голубые пули (+11% Луча), бьёт ×2 по кораллу"),
                    ("◉ КОРАЛЛ", CORAL_MAIN, "Поглощает коралловые пули (+11% Луча), бьёт ×2 по голубым"),
                    ("⚡ СУПЕР-ЛУЧ", rgb(246, 206, 102), "Набери ≥50% энергии и жми [X / Enter]!"),
                ],
                &[
                    ("WASD / ←→↑↓", "Полёт и манёвры между пулями"),
                    ("Space", "Мгновенно сменить полярность (Голубой ⇄ Коралл)"),
                    ("X / Enter", "Запустить Полярный Супер-луч"),
                    ("?", "Открыть подробные правила"),
                ],
                self.t,
            );
        } else if self.phase == Phase::GameOver {
            let spot_px = self.death.spot.map(|(wx, wy)| (st.px_x(wx), st.px_y(wy)));
            let score_line = format!(
                "Счёт: {}  ·  Поглощено пуль: {}  ·  Рекорд: {}",
                fmt_num(self.score),
                self.absorbed,
                fmt_num(self.best)
            );
            draw_gameover_card(
                canvas,
                th,
                "ЩИТ ПРОБИТ",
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
                "ПРАВИЛА · POLARITY KINETIC",
                &[
                    "• У твоего корабля два цвета щита: ГОЛУБОЙ и КОРАЛЛОВЫЙ (переключаются по [Space]).",
                    "• Пули СВОЕГО цвета безопасны — влетай в них, чтобы заряжать Полярный Супер-луч!",
                    "• Пули ЧУЖОГО цвета снимают 1 сердце (♥). У тебя 3 сердца и 1.4 сек неуязвимости.",
                    "• Враги противоположного цвета получают ×2 урона. 3 фрага одного цвета подряд = ЦЕПЬ!",
                    "• Когда заряд Луча ≥50%, жми [X / Enter] — луч испаряет все пули и врагов в колонке!",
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

pub fn create_typerunner(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(PolarityKinetic::new(w, h))
}
