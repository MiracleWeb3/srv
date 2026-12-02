//! Game 4: Space Blaster — Classic vertical space shooter with large scaled starfighter,
//! 2 switchable-formation Wingmen (1-3), Nova Beam (Space), Homing Missiles (X),
//! powerups, and huge multi-section destructible Dreadnought Bosses!

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::sprite::{blit_sprite_centered, PopupManager, OUTLINE_DARK};
use crate::engine::ui::{
    draw_action_buttons, draw_bar_px, draw_gameover_card, draw_help_card, draw_here_marker,
    draw_start_card, draw_telegraph, draw_top_stats, fmt_num, ActionBtn,
};
use crate::engine::{rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::arcade::{shake_offset, DeathInfo, Phase, Stage, WorldParticles};
use crate::term::Key;

const PAL_SPACE: &[(char, Rgb)] = &[
    ('W', rgb(244, 248, 252)), // crisp hull white
    ('C', rgb(104, 218, 246)), // arctic cyan canopy & wing trim
    ('B', rgb(54, 108, 164)),  // wing armor steel-blue
    ('G', rgb(248, 208, 96)),  // thruster gold & core
    ('O', rgb(236, 138, 62)),  // afterburner amber
    ('R', rgb(234, 86, 104)),  // enemy coral crimson
    ('D', rgb(42, 48, 66)),    // dark dreadnought plating
    ('S', rgb(104, 118, 142)), // steel ribs
    ('E', rgb(104, 216, 152)), // shield mint
];

// Large 13×12 Starfighter (~35×32 px on 270×65!)
const FIGHTER_SPR: &[&str] = &[
    "......W......",
    ".....WWW.....",
    "....WWCWW....",
    "....WCCCW....",
    "...WWCCCWW...",
    "..BWWWWWWWB..",
    ".BBWWWWWWWBB.",
    "BBBWWWBWWWBBB",
    "BB.WWW.WWW.BB",
    "...BB...BB...",
    "....O...O....",
    "....G...G....",
];

const WINGMAN_SPR: &[&str] = &[
    "...W...",
    "..WCW..",
    ".WCCCW.",
    "BWWWWWB",
    ".BB.BB.",
    "..O.O..",
    ".......",
];

const SCOUT_SPR: &[&str] = &[
    "..RR..RR..",
    ".RRRRRRRR.",
    "RRDGGGGDRR",
    ".RRRRRRRR.",
    "..DRWWWRD.",
    "...DRRRD..",
    "....RRR...",
    ".....R....",
];

const CORVETTE_SPR: &[&str] = &[
    "....SSSSS....",
    "..SSDDDDDSS..",
    ".SRRRRRRRRRS.",
    "SRRGGWWWGGGRS",
    "SRRRRRRRRRRRS",
    ".SSDRRRRRDSS.",
    "..R..RRR..R..",
    "......R......",
];

// Huge 26×12 Multi-Section Dreadnought Boss (~70×32 px on 270×65!)
const DREADNOUGHT_SPR: &[&str] = &[
    "......SSSSSSSSSSSSSS......",
    "....SSDDDDDDDDDDDDDDSS....",
    "..SSDDDRRRRRRRRRRRRDDDDS..",
    ".SDDRRRRRDDDDDDDDRRRRRDDS.",
    "SDDRRGGDRRGGGGGGDRRGGRRDDS",
    "SDDRRGWDRRGWWWWGRDRWGRRDDS",
    "SDDRRGGDRRGGGGGGDRRGGRRDDS",
    ".SSDDDDDRRRRRRRRRRDDDDDSS.",
    "..SS.RR..SSDDDDSS..RR.SS..",
    ".....RR....RRRR....RR.....",
    "............GG............",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Formation {
    Wide,
    Wedge,
    Shield,
}

impl Formation {
    fn label(self) -> &'static str {
        match self {
            Formation::Wide => "ШИРОКИЙ",
            Formation::Wedge => "КЛИН",
            Formation::Shield => "ЩИТ",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EnemyKind {
    Scout,
    Corvette,
}

struct Enemy {
    kind: EnemyKind,
    x: f32,
    y: f32,
    base_x: f32,
    vy: f32,
    phase: f32,
    hp: i32,
    fire_cd: f32,
    telegraph: f32,
    flash: f32,
    alive: bool,
}

struct PShot {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    dmg: i32,
    missile: bool,
    alive: bool,
}

struct EShot {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    alive: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PowerKind {
    Triple,
    Missiles,
    Shield,
}

struct Powerup {
    kind: PowerKind,
    x: f32,
    y: f32,
    alive: bool,
}

struct Dreadnought {
    active: bool,
    x: f32,
    y: f32,
    vx: f32,
    left_hp: i32,
    right_hp: i32,
    core_hp: i32,
    max_total_hp: i32,
    fire_cd: f32,
    telegraph: f32,
    flash_l: f32,
    flash_r: f32,
    flash_c: f32,
}

pub struct SpaceBlaster {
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
    formation: Formation,
    hp: i32,
    shield: bool,
    invuln_t: f32,
    hit_flash: f32,
    triple_t: f32,
    fire_cd: f32,
    nova_charge: f32, // 0..100
    nova_t: f32,      // active beam duration
    missile_cd: f32,

    // Wave & score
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
    eshots: Vec<EShot>,
    powerups: Vec<Powerup>,
    boss: Dreadnought,
    particles: WorldParticles,
    popups: PopupManager,
    death: DeathInfo,
}

impl SpaceBlaster {
    pub fn new(w: usize, h: usize) -> Self {
        let world_w = Stage::world_w_for(w, h);
        let mut g = Self {
            w: w.max(40),
            h: h.max(16),
            world_w,
            theme: THEMES[4],
            rng: Rng::from_time(),
            phase: Phase::Start,
            show_help: false,
            px: world_w * 0.5,
            py: 80.0,
            vx: 0.0,
            vy: 0.0,
            formation: Formation::Wide,
            hp: 3,
            shield: false,
            invuln_t: 0.0,
            hit_flash: 0.0,
            triple_t: 0.0,
            fire_cd: 0.0,
            nova_charge: 40.0,
            nova_t: 0.0,
            missile_cd: 0.0,
            t: 0.0,
            wave: 1,
            wave_kills: 0,
            spawn_cd: 0.8,
            score: 0,
            best: 0,
            ever_played: false,
            hitstop: 0.0,
            shake: 0.0,
            enemies: Vec::new(),
            pshots: Vec::new(),
            eshots: Vec::new(),
            powerups: Vec::new(),
            boss: Dreadnought {
                active: false,
                x: world_w * 0.5,
                y: -20.0,
                vx: 22.0,
                left_hp: 10,
                right_hp: 10,
                core_hp: 16,
                max_total_hp: 36,
                fire_cd: 1.4,
                telegraph: 0.0,
                flash_l: 0.0,
                flash_r: 0.0,
                flash_c: 0.0,
            },
            particles: WorldParticles::new(),
            popups: PopupManager::new(),
            death: DeathInfo::none(),
        };
        g.seed_opening_wave();
        g
    }

    fn seed_opening_wave(&mut self) {
        self.enemies.clear();
        self.pshots.clear();
        self.eshots.clear();
        self.powerups.clear();
        self.particles.clear();
        self.popups.clear();

        let w = self.world_w;
        self.px = w * 0.5;
        self.py = 80.0;
        for i in 0..4 {
            let ex = w * (0.20 + i as f32 * 0.20);
            self.enemies.push(Enemy {
                kind: if i % 2 == 0 {
                    EnemyKind::Scout
                } else {
                    EnemyKind::Corvette
                },
                x: ex,
                y: 16.0 + (i % 2) as f32 * 10.0,
                base_x: ex,
                vy: 10.0,
                phase: i as f32 * 1.4,
                hp: if i % 2 == 0 { 2 } else { 4 },
                fire_cd: 1.4 + i as f32 * 0.35,
                telegraph: 0.0,
                flash: 0.0,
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
        self.formation = Formation::Wide;
        self.hp = 3;
        self.shield = false;
        self.invuln_t = 0.0;
        self.hit_flash = 0.0;
        self.triple_t = 0.0;
        self.fire_cd = 0.0;
        self.nova_charge = 45.0;
        self.nova_t = 0.0;
        self.missile_cd = 0.0;
        self.wave = 1;
        self.wave_kills = 0;
        self.spawn_cd = 0.9;
        self.score = 0;
        self.hitstop = 0.0;
        self.shake = 0.0;
        self.boss.active = false;
        self.death = DeathInfo::none();
        self.seed_opening_wave();
    }

    fn stage_now(&self) -> Stage {
        Stage::from_dims(self.w, self.h, self.world_w)
    }

    fn push_popup_world(&mut self, wx: f32, wy: f32, text: impl Into<String>, fg: Rgb, bg: Rgb) {
        let st = self.stage_now();
        self.popups
            .push(st.cell_x(wx) as f32, st.cell_y(wy) as f32, text, fg, bg);
    }

    fn wingmen_positions(&self) -> [(f32, f32); 2] {
        match self.formation {
            Formation::Wide => [(self.px - 19.0, self.py + 2.0), (self.px + 19.0, self.py + 2.0)],
            Formation::Wedge => [(self.px - 9.0, self.py - 8.0), (self.px + 9.0, self.py - 8.0)],
            Formation::Shield => {
                let a = self.t * 4.5;
                let rx = 14.0;
                let ry = 10.0;
                [
                    (self.px + a.cos() * rx, self.py + a.sin() * ry),
                    (self.px - a.cos() * rx, self.py - a.sin() * ry),
                ]
            }
        }
    }

    fn fire_missiles(&mut self, sfx: &mut Sfx) {
        if self.missile_cd > 0.0 {
            return;
        }
        self.missile_cd = 3.2;
        sfx.play(SfxKind::Boost);
        for &(ox, vx) in &[(-10.0, -34.0), (-4.0, -14.0), (4.0, 14.0), (10.0, 34.0)] {
            self.pshots.push(PShot {
                x: self.px + ox,
                y: self.py - 4.0,
                vx,
                vy: -62.0,
                dmg: 3,
                missile: true,
                alive: true,
            });
        }
        self.push_popup_world(self.px, self.py - 16.0, "РАКЕТНЫЙ ЗАЛП!", self.theme.bg, self.theme.gold);
    }

    fn spawn_boss(&mut self) {
        let scale_hp = 10 + (self.wave - 1) * 4;
        self.boss = Dreadnought {
            active: true,
            x: self.world_w * 0.5,
            y: -14.0,
            vx: 24.0 + self.wave as f32 * 3.0,
            left_hp: scale_hp,
            right_hp: scale_hp,
            core_hp: scale_hp + 6,
            max_total_hp: scale_hp * 3 + 6,
            fire_cd: 1.5,
            telegraph: 0.0,
            flash_l: 0.0,
            flash_r: 0.0,
            flash_c: 0.0,
        };
        self.push_popup_world(
            self.world_w * 0.5,
            24.0,
            format!("⚠ БОСС-ДРЕДНОУТ · ВОЛНА {}!", self.wave),
            self.theme.bg,
            self.theme.warn,
        );
    }

    fn take_damage(&mut self, cause: &str, tip: &str, spot: (f32, f32), sfx: &mut Sfx) {
        if self.invuln_t > 0.0 || self.phase != Phase::Playing {
            return;
        }
        if self.shield {
            self.shield = false;
            self.invuln_t = 1.0;
            self.shake = 0.55;
            sfx.play(SfxKind::Deflect);
            self.particles.burst(
                &mut self.rng,
                self.px,
                self.py,
                20,
                55.0,
                rgb(104, 216, 152),
                rgb(104, 218, 246),
                0.0,
            );
            self.push_popup_world(self.px, self.py - 14.0, "ЩИТ ПОГЛОТИЛ УДАР!", self.theme.bg, self.theme.good);
            return;
        }
        self.hp -= 1;
        self.invuln_t = 1.4;
        self.hit_flash = 0.16;
        self.hitstop = 0.055;
        self.shake = 1.0;
        self.particles.burst(
            &mut self.rng,
            self.px,
            self.py,
            22,
            60.0,
            rgb(234, 86, 104),
            rgb(248, 208, 96),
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

    fn maybe_drop_powerup(&mut self, x: f32, y: f32) {
        if self.rng.f32() < 0.24 {
            let kind = match self.rng.range_usize(0, 3) {
                0 => PowerKind::Triple,
                1 => PowerKind::Missiles,
                _ => PowerKind::Shield,
            };
            self.powerups.push(Powerup {
                kind,
                x,
                y,
                alive: true,
            });
        }
    }
}

impl Game for SpaceBlaster {
    fn title(&self) -> &str {
        "Space Blaster"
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
                Key::Left => self.vx = (self.vx - 52.0).clamp(-105.0, 105.0),
                Key::Right => self.vx = (self.vx + 52.0).clamp(-105.0, 105.0),
                Key::Up => self.vy = (self.vy - 46.0).clamp(-86.0, 86.0),
                Key::Down => self.vy = (self.vy + 46.0).clamp(-86.0, 86.0),
                Key::Space | Key::Action => {
                    if self.nova_charge >= 100.0 && self.nova_t <= 0.0 {
                        self.nova_charge = 0.0;
                        self.nova_t = 1.45;
                        self.shake = 0.9;
                        sfx.play(SfxKind::Boost);
                        self.push_popup_world(
                            self.px,
                            self.py - 18.0,
                            "НОВА-ЛУЧ АКТИВИРОВАН!",
                            self.theme.bg,
                            rgb(104, 218, 246),
                        );
                    } else {
                        // Crisp manual overdrive burst
                        for &ang in &[-18.0f32, 0.0, 18.0] {
                            self.pshots.push(PShot {
                                x: self.px,
                                y: self.py - 8.0,
                                vx: ang,
                                vy: -135.0,
                                dmg: 1,
                                missile: false,
                                alive: true,
                            });
                        }
                        sfx.play(SfxKind::Laser);
                    }
                }
                Key::Alt => self.fire_missiles(sfx),
                Key::Digit(1) => {
                    self.formation = Formation::Wide;
                    sfx.play(SfxKind::Select);
                    self.push_popup_world(self.px, self.py - 14.0, "СТРОЙ: ШИРОКИЙ", self.theme.bg, self.theme.accent2);
                }
                Key::Digit(2) => {
                    self.formation = Formation::Wedge;
                    sfx.play(SfxKind::Select);
                    self.push_popup_world(self.px, self.py - 14.0, "СТРОЙ: КЛИН", self.theme.bg, self.theme.gold);
                }
                Key::Digit(3) => {
                    self.formation = Formation::Shield;
                    sfx.play(SfxKind::Select);
                    self.push_popup_world(self.px, self.py - 14.0, "СТРОЙ: ЩИТ", self.theme.bg, self.theme.good);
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
            for e in &mut self.enemies {
                e.phase += dt * 2.2;
                e.x = e.base_x + e.phase.sin() * 9.0;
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

        // Timers
        self.invuln_t = (self.invuln_t - dt).max(0.0);
        self.hit_flash = (self.hit_flash - dt).max(0.0);
        self.triple_t = (self.triple_t - dt).max(0.0);
        self.missile_cd = (self.missile_cd - dt).max(0.0);
        self.nova_t = (self.nova_t - dt).max(0.0);

        // Smooth velocity damping
        self.px = (self.px + self.vx * dt).clamp(14.0, self.world_w - 14.0);
        self.py = (self.py + self.vy * dt).clamp(36.0, 90.0);
        let damp = (1.0 - dt * 5.8).clamp(0.0, 1.0);
        self.vx *= damp;
        self.vy *= damp;

        let wings = self.wingmen_positions();

        // Auto-cannons (Fighter + 2 Wingmen!)
        self.fire_cd -= dt;
        if self.fire_cd <= 0.0 && self.nova_t <= 0.0 {
            self.fire_cd = 0.19;
            self.pshots.push(PShot {
                x: self.px - 3.5,
                y: self.py - 8.0,
                vx: 0.0,
                vy: -135.0,
                dmg: 1,
                missile: false,
                alive: true,
            });
            self.pshots.push(PShot {
                x: self.px + 3.5,
                y: self.py - 8.0,
                vx: 0.0,
                vy: -135.0,
                dmg: 1,
                missile: false,
                alive: true,
            });
            if self.triple_t > 0.0 {
                self.pshots.push(PShot {
                    x: self.px,
                    y: self.py - 9.0,
                    vx: -24.0,
                    vy: -130.0,
                    dmg: 1,
                    missile: false,
                    alive: true,
                });
                self.pshots.push(PShot {
                    x: self.px,
                    y: self.py - 9.0,
                    vx: 24.0,
                    vy: -130.0,
                    dmg: 1,
                    missile: false,
                    alive: true,
                });
            }
            for &(wx, wy) in &wings {
                self.pshots.push(PShot {
                    x: wx,
                    y: wy - 4.0,
                    vx: 0.0,
                    vy: -128.0,
                    dmg: 1,
                    missile: false,
                    alive: true,
                });
            }
        }

        // Nova Beam continuous erase & damage
        if self.nova_t > 0.0 {
            let beam_half = 11.0;
            for b in &mut self.eshots {
                if b.alive && (b.x - self.px).abs() <= beam_half && b.y < self.py {
                    b.alive = false;
                }
            }
            for i in 0..self.enemies.len() {
                if self.enemies[i].alive
                    && (self.enemies[i].x - self.px).abs() <= beam_half + 7.0
                    && self.enemies[i].y < self.py
                {
                    self.enemies[i].alive = false;
                    let ex = self.enemies[i].x;
                    let ey = self.enemies[i].y;
                    self.score += 120;
                    self.wave_kills += 1;
                    self.best = self.best.max(self.score);
                    self.particles.burst(
                        &mut self.rng,
                        ex,
                        ey,
                        14,
                        55.0,
                        rgb(104, 218, 246),
                        rgb(248, 208, 96),
                        0.0,
                    );
                }
            }
            if self.boss.active && self.boss.y > 4.0 && (self.boss.x - self.px).abs() < 26.0 {
                // Melt boss sections smoothly
                if ((self.t * 20.0) as i32) % 2 == 0 {
                    if self.boss.left_hp > 0 && self.px < self.boss.x - 4.0 {
                        self.boss.left_hp -= 1;
                        self.boss.flash_l = 0.08;
                    } else if self.boss.right_hp > 0 && self.px > self.boss.x + 4.0 {
                        self.boss.right_hp -= 1;
                        self.boss.flash_r = 0.08;
                    } else if self.boss.core_hp > 0 {
                        self.boss.core_hp -= 1;
                        self.boss.flash_c = 0.08;
                    }
                    self.score += 25;
                    self.best = self.best.max(self.score);
                }
            }
        }

        // Spawn regular wave enemies or Boss Dreadnought!
        if !self.boss.active && self.wave_kills >= 9 + self.wave * 3 {
            self.spawn_boss();
        }
        if !self.boss.active {
            self.spawn_cd -= dt;
            if self.spawn_cd <= 0.0 && self.enemies.len() < 8 {
                let kind = if self.rng.f32() < 0.62 {
                    EnemyKind::Scout
                } else {
                    EnemyKind::Corvette
                };
                let ex = self.rng.range_f32(18.0, self.world_w - 18.0);
                self.enemies.push(Enemy {
                    kind,
                    x: ex,
                    y: -8.0,
                    base_x: ex,
                    vy: if kind == EnemyKind::Scout {
                        16.0 + self.wave as f32 * 1.6
                    } else {
                        10.5 + self.wave as f32 * 1.1
                    },
                    phase: self.rng.range_f32(0.0, 6.2),
                    hp: if kind == EnemyKind::Scout {
                        2 + self.wave / 3
                    } else {
                        5 + self.wave / 2
                    },
                    fire_cd: self.rng.range_f32(0.9, 1.8),
                    telegraph: 0.0,
                    flash: 0.0,
                    alive: true,
                });
                self.spawn_cd = (1.15 - self.wave as f32 * 0.07).clamp(0.48, 1.15);
            }
        }

        // Update player shots (including homing missiles!)
        for s in &mut self.pshots {
            if !s.alive {
                continue;
            }
            if s.missile {
                // Seek nearest alive enemy or boss core!
                let mut tgt: Option<(f32, f32)> = None;
                let mut best_d = 9999.0f32;
                for e in &self.enemies {
                    if !e.alive {
                        continue;
                    }
                    let d = (e.x - s.x).hypot(e.y - s.y);
                    if d < best_d {
                        best_d = d;
                        tgt = Some((e.x, e.y));
                    }
                }
                if self.boss.active {
                    let bx = if self.boss.left_hp > 0 {
                        self.boss.x - 16.0
                    } else if self.boss.right_hp > 0 {
                        self.boss.x + 16.0
                    } else {
                        self.boss.x
                    };
                    let d = (bx - s.x).hypot(self.boss.y - s.y);
                    if d < best_d {
                        tgt = Some((bx, self.boss.y));
                    }
                }
                if let Some((tx, ty)) = tgt {
                    let dx = tx - s.x;
                    let dy = ty - s.y;
                    let len = dx.hypot(dy).max(1.0);
                    s.vx += (dx / len * 135.0 - s.vx) * (dt * 6.5).min(1.0);
                    s.vy += (dy / len * 135.0 - s.vy) * (dt * 6.5).min(1.0);
                }
            }
            s.x += s.vx * dt;
            s.y += s.vy * dt;
            if s.y < -12.0 || s.x < -12.0 || s.x > self.world_w + 12.0 {
                s.alive = false;
            }
        }

        // Player shots vs Enemies
        let mut drops: Vec<(f32, f32)> = Vec::new();
        for s in &mut self.pshots {
            if !s.alive {
                continue;
            }
            for e in &mut self.enemies {
                if !e.alive {
                    continue;
                }
                let hit_r = if e.kind == EnemyKind::Corvette {
                    10.0
                } else {
                    8.0
                };
                if (s.x - e.x).abs() < hit_r && (s.y - e.y).abs() < hit_r {
                    s.alive = false;
                    e.hp -= s.dmg;
                    e.flash = 0.08;
                    if e.hp <= 0 {
                        e.alive = false;
                        self.wave_kills += 1;
                        let pts = if e.kind == EnemyKind::Corvette {
                            160
                        } else {
                            90
                        };
                        self.score += pts;
                        self.best = self.best.max(self.score);
                        self.nova_charge = (self.nova_charge + 11.0).min(100.0);
                        drops.push((e.x, e.y));
                        sfx.play(SfxKind::Hit);
                        self.particles.burst(
                            &mut self.rng,
                            e.x,
                            e.y,
                            16,
                            55.0,
                            rgb(248, 208, 96),
                            rgb(234, 86, 104),
                            0.0,
                        );
                    }
                    break;
                }
            }
        }
        for (dx, dy) in drops {
            self.maybe_drop_powerup(dx, dy);
        }

        // Player shots vs Dreadnought Boss sections
        let mut turret_popups: Vec<(f32, f32, &'static str)> = Vec::new();
        if self.boss.active {
            self.boss.flash_l = (self.boss.flash_l - dt).max(0.0);
            self.boss.flash_r = (self.boss.flash_r - dt).max(0.0);
            self.boss.flash_c = (self.boss.flash_c - dt).max(0.0);
            self.boss.y += (20.0 - self.boss.y) * (dt * 2.5).min(1.0);
            self.boss.x += self.boss.vx * dt;
            if self.boss.x < 34.0 {
                self.boss.x = 34.0;
                self.boss.vx = self.boss.vx.abs();
            } else if self.boss.x > self.world_w - 34.0 {
                self.boss.x = self.world_w - 34.0;
                self.boss.vx = -self.boss.vx.abs();
            }

            let bx = self.boss.x;
            let by = self.boss.y;
            for s in &mut self.pshots {
                if !s.alive || (s.y - by).abs() > 14.0 {
                    continue;
                }
                if self.boss.left_hp > 0 && (s.x - (bx - 16.0)).abs() < 9.5 {
                    s.alive = false;
                    self.boss.left_hp -= s.dmg;
                    self.boss.flash_l = 0.08;
                    if self.boss.left_hp <= 0 {
                        self.score += 260;
                        turret_popups.push((bx - 16.0, by + 6.0, "ЛЕВАЯ ТУРЕЛЬ УНИЧТОЖЕНА! +260"));
                        sfx.play(SfxKind::Crash);
                    }
                } else if self.boss.right_hp > 0 && (s.x - (bx + 16.0)).abs() < 9.5 {
                    s.alive = false;
                    self.boss.right_hp -= s.dmg;
                    self.boss.flash_r = 0.08;
                    if self.boss.right_hp <= 0 {
                        self.score += 260;
                        turret_popups.push((bx + 16.0, by + 6.0, "ПРАВАЯ ТУРЕЛЬ УНИЧТОЖЕНА! +260"));
                        sfx.play(SfxKind::Crash);
                    }
                } else if self.boss.core_hp > 0 && (s.x - bx).abs() < 11.0 {
                    s.alive = false;
                    let dmg_eff = if self.boss.left_hp <= 0 && self.boss.right_hp <= 0 {
                        s.dmg * 2
                    } else {
                        s.dmg
                    };
                    self.boss.core_hp -= dmg_eff;
                    self.boss.flash_c = 0.08;
                    self.nova_charge = (self.nova_charge + 2.5).min(100.0);
                }
            }

            // Boss attack cycle
            if self.boss.telegraph > 0.0 {
                self.boss.telegraph -= dt;
                if self.boss.telegraph <= 0.0 {
                    // Fire from active turrets & core
                    if self.boss.left_hp > 0 {
                        for &vx in &[-18.0f32, 0.0, 18.0] {
                            self.eshots.push(EShot {
                                x: bx - 16.0,
                                y: by + 10.0,
                                vx,
                                vy: 56.0,
                                alive: true,
                            });
                        }
                    }
                    if self.boss.right_hp > 0 {
                        for &vx in &[-18.0f32, 0.0, 18.0] {
                            self.eshots.push(EShot {
                                x: bx + 16.0,
                                y: by + 10.0,
                                vx,
                                vy: 56.0,
                                alive: true,
                            });
                        }
                    }
                    // Aimed core volley
                    let dx = self.px - bx;
                    let dy = self.py - (by + 10.0);
                    let len = dx.hypot(dy).max(1.0);
                    self.eshots.push(EShot {
                        x: bx,
                        y: by + 10.0,
                        vx: dx / len * 66.0,
                        vy: dy / len * 66.0,
                        alive: true,
                    });
                    sfx.play(SfxKind::Laser);
                    self.boss.fire_cd = 1.45;
                }
            } else {
                self.boss.fire_cd -= dt;
                if self.boss.fire_cd <= 0.0 {
                    self.boss.telegraph = 0.55;
                }
            }

            if self.boss.core_hp <= 0 {
                self.boss.active = false;
                self.wave += 1;
                self.wave_kills = 0;
                self.score += 800;
                self.best = self.best.max(self.score);
                self.hp = (self.hp + 1).min(3);
                self.nova_charge = 100.0;
                sfx.play(SfxKind::Win);
                self.particles.burst(
                    &mut self.rng,
                    bx,
                    by,
                    48,
                    88.0,
                    rgb(248, 208, 96),
                    rgb(234, 86, 104),
                    0.0,
                );
                let nw = self.wave;
                self.push_popup_world(
                    bx,
                    by + 8.0,
                    format!("ДРЕДНОУТ УНИЧТОЖЕН! ВОЛНА {} · +1 ♥", nw),
                    self.theme.bg,
                    self.theme.gold,
                );
            }
        }
        for (tx, ty, msg) in turret_popups {
            self.particles.burst(
                &mut self.rng,
                tx,
                ty,
                22,
                64.0,
                rgb(248, 208, 96),
                rgb(234, 86, 104),
                0.0,
            );
            self.push_popup_world(tx, ty, msg, self.theme.bg, self.theme.gold);
        }

        // Enemies move & shoot
        let mut hit_ev: Option<(&'static str, &'static str, (f32, f32))> = None;
        let px = self.px;
        let py = self.py;
        for e in &mut self.enemies {
            if !e.alive {
                continue;
            }
            e.flash = (e.flash - dt).max(0.0);
            e.phase += dt * 2.8;
            e.y += e.vy * dt;
            e.x = (e.base_x + e.phase.sin() * if e.kind == EnemyKind::Scout { 14.0 } else { 7.0 })
                .clamp(12.0, self.world_w - 12.0);

            if e.telegraph > 0.0 {
                e.telegraph -= dt;
                if e.telegraph <= 0.0 {
                    if e.kind == EnemyKind::Corvette {
                        for &vx in &[-18.0f32, 0.0, 18.0] {
                            self.eshots.push(EShot {
                                x: e.x,
                                y: e.y + 6.0,
                                vx,
                                vy: 58.0,
                                alive: true,
                            });
                        }
                    } else {
                        let dx = px - e.x;
                        let dy = py - e.y;
                        let len = dx.hypot(dy).max(1.0);
                        self.eshots.push(EShot {
                            x: e.x,
                            y: e.y + 5.0,
                            vx: dx / len * 58.0,
                            vy: dy / len * 58.0,
                            alive: true,
                        });
                    }
                    e.fire_cd = self.rng.range_f32(1.4, 2.2);
                }
            } else {
                e.fire_cd -= dt;
                if e.fire_cd <= 0.0 && e.y > 8.0 && e.y < 68.0 {
                    e.telegraph = 0.48;
                }
            }

            if (e.x - px).abs() < 10.0 && (e.y - py).abs() < 10.0 {
                e.alive = false;
                hit_ev = Some((
                    "Таран вражеского истребителя",
                    "Уходи в стороны [WASD / стрелки] и держи врагов под авто-огнём!",
                    (e.x, e.y),
                ));
            }
            if e.y > 106.0 {
                e.alive = false;
            }
        }

        // Enemy shots vs Shield Wingmen & Player
        for b in &mut self.eshots {
            if !b.alive {
                continue;
            }
            b.x += b.vx * dt;
            b.y += b.vy * dt;
            if b.y > 104.0 || b.y < -8.0 || b.x < -8.0 || b.x > self.world_w + 8.0 {
                b.alive = false;
                continue;
            }
            // Formation::Shield wingmen physically intercept enemy bolts!
            if self.formation == Formation::Shield {
                let mut blocked = false;
                for &(wx, wy) in &wings {
                    if (b.x - wx).abs() < 6.5 && (b.y - wy).abs() < 6.5 {
                        blocked = true;
                        break;
                    }
                }
                if blocked {
                    b.alive = false;
                    self.nova_charge = (self.nova_charge + 4.0).min(100.0);
                    self.particles.burst(
                        &mut self.rng,
                        b.x,
                        b.y,
                        6,
                        28.0,
                        rgb(104, 218, 246),
                        rgb(244, 248, 252),
                        0.0,
                    );
                    continue;
                }
            }
            if (b.x - px).abs() < 7.2 && (b.y - py).abs() < 7.2 {
                b.alive = false;
                hit_ev = Some((
                    "Прямое попадание вражеской плазмой",
                    "Включи строй [3] ЩИТ (дроны перехватывают пули) или сожги залп Нова-лучом [Space]!",
                    (b.x, b.y),
                ));
            }
        }

        // Powerups fall & pickup
        let mut picked: Vec<(PowerKind, f32, f32)> = Vec::new();
        for p in &mut self.powerups {
            if !p.alive {
                continue;
            }
            p.y += 22.0 * dt;
            if p.y > 102.0 {
                p.alive = false;
            } else if (p.x - px).abs() < 11.0 && (p.y - py).abs() < 11.0 {
                p.alive = false;
                picked.push((p.kind, p.x, p.y));
            }
        }
        for (pk, x, y) in picked {
            sfx.play(SfxKind::Coin);
            self.score += 100;
            self.best = self.best.max(self.score);
            match pk {
                PowerKind::Triple => {
                    self.triple_t = 11.0;
                    self.push_popup_world(x, y - 6.0, "ТРИПЛ-ЗАЛП!", self.theme.bg, self.theme.accent2);
                }
                PowerKind::Missiles => {
                    self.missile_cd = 0.0;
                    self.fire_missiles(sfx);
                }
                PowerKind::Shield => {
                    if self.hp < 3 {
                        self.hp += 1;
                        self.push_popup_world(x, y - 6.0, "+1 ♥ РЕМОНТ!", self.theme.bg, self.theme.good);
                    } else {
                        self.shield = true;
                        self.push_popup_world(x, y - 6.0, "ЭНЕРГОЩИТ!", self.theme.bg, self.theme.good);
                    }
                }
            }
        }

        self.enemies.retain(|e| e.alive);
        self.pshots.retain(|s| s.alive);
        self.eshots.retain(|b| b.alive);
        self.powerups.retain(|p| p.alive);

        if let Some((c, tip, spot)) = hit_ev {
            self.take_damage(c, tip, spot, sfx);
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let th = &self.theme;
        let st = Stage::from_canvas(canvas, self.world_w);
        let (sx_off, sy_off) = shake_offset(self.shake, self.t, st.scale);

        // 1. Calm deep-space arctic gradient & 3-layer starfield
        canvas.clear_grad_v(rgb(8, 13, 22), rgb(15, 22, 36));
        for layer in 0..3 {
            let spd = match layer {
                0 => 10.0,
                1 => 22.0,
                _ => 42.0,
            };
            let col = match layer {
                0 => rgb(46, 62, 86),
                1 => rgb(86, 112, 148),
                _ => rgb(164, 198, 228),
            };
            let count = 22;
            for i in 0..count {
                let sx = ((i * 79 + layer * 43) % canvas.pw.max(1)) as i32;
                let span = (st.bot_px - st.top_px).max(1) as usize;
                let sy = st.top_px + (((i * 47 + (self.t * spd) as usize) % span) as i32);
                canvas.set_px(sx, sy, col);
            }
        }

        // 2. Nova Beam vertical mega-laser!
        let hx = st.px_x(self.px) + sx_off;
        let hy = st.px_y(self.py) + sy_off;
        if self.nova_t > 0.0 {
            let bw = (12.0 * st.scale).round().clamp(6.0, 32.0) as i32;
            let core = (bw / 2).max(2);
            canvas.fill_rect_px(hx - bw / 2, st.top_px, bw, (hy - st.top_px).max(1), rgb(72, 186, 232));
            canvas.fill_rect_px(hx - core / 2, st.top_px, core, (hy - st.top_px).max(1), rgb(246, 250, 255));
        }

        // 3. Dreadnought Boss (huge 26×12 scaled multi-section flagship!)
        if self.boss.active {
            let bx = st.px_x(self.boss.x) + sx_off;
            let by = st.px_y(self.boss.y) + sy_off;
            let flash = if self.boss.flash_c > 0.0 || self.boss.flash_l > 0.0 || self.boss.flash_r > 0.0 {
                Some(rgb(252, 248, 240))
            } else {
                None
            };
            blit_sprite_centered(
                canvas,
                DREADNOUGHT_SPR,
                PAL_SPACE,
                bx,
                by,
                st.scale * 1.05,
                st.scale * 1.05,
                false,
                Some(OUTLINE_DARK),
                flash,
            );
            if self.boss.telegraph > 0.0 {
                draw_telegraph(
                    canvas,
                    th,
                    st.cell_x(self.boss.x),
                    st.cell_y(self.boss.y + 11.0),
                    1.0 - self.boss.telegraph / 0.55,
                );
            }
            // Destroyed turret smoke markers
            if self.boss.left_hp <= 0 {
                canvas.fill_circle_px(st.px_x(self.boss.x - 16.0), by, (2.5 * st.scale) as i32, rgb(24, 28, 38));
            }
            if self.boss.right_hp <= 0 {
                canvas.fill_circle_px(st.px_x(self.boss.x + 16.0), by, (2.5 * st.scale) as i32, rgb(24, 28, 38));
            }
            // Boss unified HP bar along top center
            let tot = (self.boss.left_hp.max(0) + self.boss.right_hp.max(0) + self.boss.core_hp.max(0)) as f32;
            let bar_w = (canvas.pw as i32 / 3).clamp(28, 96);
            let bar_x = (canvas.pw as i32 - bar_w) / 2;
            draw_bar_px(
                canvas,
                bar_x,
                st.top_px + 2,
                bar_w,
                3,
                tot / self.boss.max_total_hp.max(1) as f32,
                rgb(234, 86, 104),
                rgb(248, 208, 96),
                rgb(26, 32, 46),
            );
            canvas.put_text_centered(0, canvas.w, ((st.top_px + 6) / 2) as usize, "БОСС · ДРЕДНОУТ", th.warn, None, true);
        }

        // 4. Regular Enemies
        for e in &self.enemies {
            if !e.alive {
                continue;
            }
            let ex = st.px_x(e.x) + sx_off;
            let ey = st.px_y(e.y) + sy_off;
            let spr = match e.kind {
                EnemyKind::Scout => SCOUT_SPR,
                EnemyKind::Corvette => CORVETTE_SPR,
            };
            let flash = if e.flash > 0.0 {
                Some(rgb(252, 248, 240))
            } else {
                None
            };
            blit_sprite_centered(
                canvas,
                spr,
                PAL_SPACE,
                ex,
                ey,
                st.scale * 1.0,
                st.scale * 1.0,
                false,
                Some(OUTLINE_DARK),
                flash,
            );
            if e.telegraph > 0.0 {
                draw_telegraph(
                    canvas,
                    th,
                    st.cell_x(e.x),
                    st.cell_y(e.y).saturating_sub(2),
                    1.0 - e.telegraph / 0.48,
                );
            }
        }

        // 5. Powerups
        for p in &self.powerups {
            if !p.alive {
                continue;
            }
            let px = st.px_x(p.x) + sx_off;
            let py = st.px_y(p.y) + sy_off;
            let (col, tag) = match p.kind {
                PowerKind::Triple => (rgb(104, 218, 246), "Т"),
                PowerKind::Missiles => (rgb(248, 208, 96), "Р"),
                PowerKind::Shield => (rgb(104, 216, 152), "Щ"),
            };
            let r = (3.5 * st.scale).round().clamp(3.0, 8.0) as i32;
            canvas.fill_circle_px(px, py, r + 1, OUTLINE_DARK);
            canvas.fill_circle_px(px, py, r, col);
            canvas.put_text(
                st.cell_x(p.x),
                st.cell_y(p.y),
                tag,
                th.bg,
                Some(col),
                true,
            );
        }

        // 6. Player & Enemy Shots
        for s in &self.pshots {
            if !s.alive {
                continue;
            }
            let x = st.px_x(s.x) + sx_off;
            let y = st.px_y(s.y) + sy_off;
            if s.missile {
                canvas.fill_circle_px(x, y, (1.8 * st.scale).clamp(2.0, 4.0) as i32, rgb(248, 208, 96));
                canvas.set_px(x, y + 2, rgb(236, 138, 62));
            } else {
                let bh = (3.2 * st.scale).round().clamp(2.0, 7.0) as i32;
                canvas.fill_rect_px(x, y - bh / 2, (st.scale * 0.7).clamp(1.0, 2.0) as i32, bh, rgb(124, 232, 252));
            }
        }
        for b in &self.eshots {
            if !b.alive {
                continue;
            }
            let x = st.px_x(b.x) + sx_off;
            let y = st.px_y(b.y) + sy_off;
            let r = (1.9 * st.scale).round().clamp(2.0, 4.0) as i32;
            canvas.fill_circle_px(x, y, r + 1, OUTLINE_DARK);
            canvas.fill_circle_px(x, y, r, rgb(234, 86, 104));
            canvas.set_px(x, y, rgb(252, 240, 224));
        }

        // 7. Wingmen Drones & Large Starfighter Hero
        for &(wx, wy) in &self.wingmen_positions() {
            blit_sprite_centered(
                canvas,
                WINGMAN_SPR,
                PAL_SPACE,
                st.px_x(wx) + sx_off,
                st.px_y(wy) + sy_off,
                st.scale * 0.9,
                st.scale * 0.9,
                false,
                Some(OUTLINE_DARK),
                None,
            );
        }

        let blink_hide = self.invuln_t > 0.0 && ((self.t * 18.0) as i32 % 2 == 0);
        if !blink_hide {
            if self.shield {
                let sr = (8.5 * st.scale).round() as i32;
                canvas.stroke_circle_px(hx, hy, sr, rgb(104, 216, 152));
            }
            let flash = if self.hit_flash > 0.0 {
                Some(rgb(252, 248, 240))
            } else {
                None
            };
            blit_sprite_centered(
                canvas,
                FIGHTER_SPR,
                PAL_SPACE,
                hx,
                hy,
                st.scale * 1.04,
                st.scale * 1.04,
                false,
                Some(OUTLINE_DARK),
                flash,
            );
        }

        // Nova charge gauge neatly under fighter
        let gw = (14.0 * st.scale).round() as i32;
        draw_bar_px(
            canvas,
            hx - gw / 2,
            (hy + (8.0 * st.scale) as i32).min(st.bot_px - 3),
            gw,
            2,
            self.nova_charge / 100.0,
            rgb(72, 178, 232),
            if self.nova_charge >= 100.0 {
                rgb(252, 236, 146)
            } else {
                rgb(124, 232, 252)
            },
            rgb(20, 28, 42),
        );

        // 8. Particles & Popups
        self.particles.render(canvas, &st, sx_off, sy_off);
        self.popups.render(canvas);

        // 9. Top Stats & Context Buttons
        let nova_s = if self.nova_charge >= 100.0 {
            "ГОТОВ [Space]".to_string()
        } else {
            format!("{}%", self.nova_charge as i32)
        };
        let stats = [
            ("ОЧКИ", fmt_num(self.score), th.gold),
            ("ВОЛНА", format!("{}", self.wave), th.accent2),
            ("СТРОЙ", self.formation.label().to_string(), th.good),
            ("НОВА", nova_s, if self.nova_charge >= 100.0 { th.gold } else { th.accent2 }),
        ];
        draw_top_stats(canvas, th, "SPACE BLASTER", &stats, Some((self.hp, 3)));

        let btns = match self.phase {
            Phase::Start => vec![
                ActionBtn::primary("Space", "Взлёт!", th.good),
                ActionBtn::normal("?", "Правила", th.accent2),
            ],
            Phase::Playing => vec![
                ActionBtn::primary(
                    "Space",
                    if self.nova_charge >= 100.0 { "НОВА-ЛУЧ!" } else { "Залп" },
                    if self.nova_charge >= 100.0 { th.gold } else { th.accent },
                ),
                ActionBtn::normal(
                    "X",
                    if self.missile_cd <= 0.05 { "Ракеты" } else { "Зарядка..." },
                    th.warn,
                ),
                ActionBtn::normal("1-3", "Строй дронов", th.good),
                ActionBtn::normal("WASD", "Полёт", th.accent2),
            ],
            Phase::GameOver => vec![
                ActionBtn::primary("Space", "Ещё раз", th.good),
                ActionBtn::normal("Tab", "Другая игра", th.accent2),
            ],
        };
        draw_action_buttons(canvas, th, &btns);

        // 10. Overlays
        if self.phase == Phase::Start {
            let hero_top_row = ((hy - (8.0 * st.scale) as i32).max(6) / 2) as usize;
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
                "SPACE BLASTER",
                "Управляй истребителем и двумя дронами, сжигай волны Нова-лучом!",
                &[
                    ("⚡ НОВА", rgb(104, 218, 246), "Заряжается от фрагов — [Space] на 100% жжёт всё!"),
                    ("✦ КАПСУЛЫ", rgb(248, 208, 96), "Т = Трипл-залп · Р = Ракеты · Щ = Энергощит"),
                    ("◈ ДРЕДНОУТ", rgb(234, 86, 104), "Босс каждой волны: разбей турели, затем ядро!"),
                ],
                &[
                    ("WASD / ←→↑↓", "Полёт и уклонение"),
                    ("Space", "Нова-луч (на 100%) / Форсаж-залп"),
                    ("X / C", "Залп самонаводящихся ракет"),
                    ("1 / 2 / 3", "Строй дронов: Широкий / Клин / Щит"),
                ],
                self.t,
            );
        } else if self.phase == Phase::GameOver {
            let spot_px = self.death.spot.map(|(wx, wy)| (st.px_x(wx), st.px_y(wy)));
            let score_line = format!(
                "Счёт: {}  ·  Волна: {}  ·  Рекорд: {}",
                fmt_num(self.score),
                self.wave,
                fmt_num(self.best)
            );
            draw_gameover_card(
                canvas,
                th,
                "КОРАБЛЬ УНИЧТОЖЕН",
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
                "ПРАВИЛА · SPACE BLASTER",
                &[
                    "• Пушки истребителя и двух ведомых дронов стреляют автоматически.",
                    "• [1] Широкий строй · [2] Клин (фокус по боссу) · [3] Щит (дроны сбивают пули!).",
                    "• [Space] при 100% заряда включает Нова-луч, сжигающий пули и врагов.",
                    "• [X / C] выпускает 4 самонаводящиеся ракеты по ближайшим целям.",
                    "• У босса-Дредноута 3 секции: сломай левую и правую турели для двойного урона по ядру!",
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

pub fn create_space_blaster(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(SpaceBlaster::new(w, h))
}
