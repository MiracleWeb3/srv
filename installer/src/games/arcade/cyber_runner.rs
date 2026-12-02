//! Game 1: Cyber Runner — High-speed cyberpunk highway runner with double-jump,
//! slide, wall-smashing plasma dash, sky platforms, combo crystals, and Interceptor Boss!

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::sprite::{blit_sprite_centered, PopupManager, OUTLINE_DARK};
use crate::engine::ui::{
    draw_action_buttons, draw_bar_px, draw_gameover_card, draw_help_card, draw_here_marker,
    draw_start_card, draw_telegraph, draw_top_stats, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::arcade::{
    draw_calm_skyline, draw_dashed_line_px, draw_ground_shadow, shake_offset, DeathInfo, Phase,
    Stage, WorldParticles,
};
use crate::term::Key;

const GROUND_Y: f32 = 84.0;
const PLAYER_X: f32 = 36.0;
const GRAVITY: f32 = 245.0;
const JUMP_VY: f32 = -88.0;
const DBL_JUMP_VY: f32 = -80.0;

// --- Hand-crafted high-contrast pixel-art sprites (12×12 hero -> ~32px on 270×65!) ---

const PAL_HERO: &[(char, Rgb)] = &[
    ('W', rgb(244, 248, 252)), // crisp armor white
    ('C', rgb(96, 218, 246)),  // calm ice cyan visor & trim
    ('B', rgb(48, 92, 144)),   // slate tactical suit
    ('D', rgb(28, 36, 52)),    // dark boots / joints
    ('G', rgb(246, 198, 86)),  // warm gold flowing scarf
    ('O', rgb(232, 138, 62)),  // scarf shadow
];

const RUNNER_F0: &[&str] = &[
    ".....WWWW...",
    "....WWCCWW..",
    "....WWCCWW..",
    ".GGO.WWWW...",
    "GG..BBBBWW..",
    "...BBBBBB...",
    "...BBBB.CC..",
    "....BBBB....",
    "...DD..DD...",
    "..DD....DD..",
    ".CC......DD.",
    "..........CC",
];

const RUNNER_F1: &[&str] = &[
    ".....WWWW...",
    "....WWCCWW..",
    "....WWCCWW..",
    "GGO..WWWW...",
    ".GG.BBBBWW..",
    "...BBBBBB...",
    "...BBBBCC...",
    "....BBBB....",
    "....DDDD....",
    "...DD..DD...",
    "...CC..CC...",
    "............",
];

const RUNNER_F2: &[&str] = &[
    ".....WWWW...",
    "....WWCCWW..",
    "....WWCCWW..",
    "..GGOWWWW...",
    ".GG.BBBBWW..",
    "...BBBBBB...",
    "..CCBBBB....",
    "....BBBB....",
    "...DD..DD...",
    "..DD....DD..",
    ".DD......CC.",
    "CC..........",
];

const RUNNER_JUMP: &[&str] = &[
    ".....WWWW...",
    "....WWCCWW..",
    "....WWCCWW..",
    ".GGO.WWWW...",
    "GG..BBBBWW..",
    "...BBBBBBCC.",
    "....BBBB....",
    "...DD..DD...",
    "..CC....CC..",
    "..G......G..",
    "............",
    "............",
];

const RUNNER_SLIDE: &[&str] = &[
    "..............",
    "..GGO.WWWW....",
    ".GG..WWCCWW...",
    "....BBBBBBWW..",
    "..DDBBBBBBBCC.",
    ".CC..DDDD..CC.",
    "..............",
];

const RUNNER_DASH: &[&str] = &[
    "........WWWW..",
    ".......WWCCWW.",
    ".CCC..WWCCCCW.",
    "CCCCGGBBBBBBWW",
    "..CCCBBBBBBCCC",
    "....DDBBBB..CC",
    "..CC..DDDD....",
    "..............",
];

const PAL_HAZARD: &[(char, Rgb)] = &[
    ('R', rgb(232, 84, 100)),
    ('L', rgb(252, 168, 174)),
    ('D', rgb(132, 34, 48)),
    ('S', rgb(76, 86, 108)),
    ('W', rgb(246, 244, 238)),
    ('G', rgb(246, 204, 96)),
    ('O', rgb(228, 138, 60)),
    ('C', rgb(104, 214, 242)),
    ('K', rgb(34, 40, 56)),
];

const SPIKE_SPR: &[&str] = &[
    ".....L.....",
    "....LRL....",
    "....RRR....",
    "...LRRRL...",
    "..LRRRRRL..",
    "..RRDRDRR..",
    ".LRRDRDRRL.",
    ".RRRDRDRRR.",
    "SSSSSSSSSSS",
];

const DRONE_F0: &[&str] = &[
    "....SSSS....",
    "..SSKKKKSS..",
    ".SKKRRRRKKS.",
    "SSKRWWWRKKSS",
    "SSKKRRRRKKSS",
    ".SSKKKKKKSS.",
    "..O......O..",
    "..G......G..",
];

const DRONE_F1: &[&str] = &[
    "....SSSS....",
    "..SSKKKKSS..",
    ".SKKRRRRKKS.",
    "SSKRGWGWKKSS",
    "SSKKRRRRKKSS",
    ".SSKKKKKKSS.",
    "..G......G..",
    "............",
];

const WALL_SPR: &[&str] = &[
    "SSSSSSSSSS",
    "SOOGGGGOOS",
    "SOKKWWKKOS",
    "SOKGWWGKOS",
    "SOKGGGGKOS",
    "SOKKGGKKOS",
    "SOKGWWGKOS",
    "SOKKWWKKOS",
    "SOKGGGGKOS",
    "SOKKGGKKOS",
    "SOKGWWGKOS",
    "SOKKWWKKOS",
    "SOOGGGGOOS",
    "SSSSSSSSSS",
];

const COIN_F0: &[&str] = &[
    "...W...",
    "..WGW..",
    ".WGGGW.",
    "WGGOGGW",
    ".WGGGW.",
    "..WGW..",
    "...G...",
];

const COIN_F1: &[&str] = &[
    "...W...",
    "..WGW..",
    "..GGW..",
    "..GOG..",
    "..GGW..",
    "..WGW..",
    "...G...",
];

// Huge 24×14 Interceptor Boss (~65×38 px on 270×65!)
const BOSS_SPR: &[&str] = &[
    "..........SSSSSS........",
    ".......SSSKKKKKKSSS.....",
    ".....SSKKKRRRRRRKKKSS...",
    "...SSKKRRRRWWWWWRRRRKK..",
    "..SKKRRWWGGGGGGGGWWRRKS.",
    ".SKKRRWGGCCCCCCCCGGWRRKS",
    "SSKKRRRRWGGGGGGGGWRRRRKK",
    "SSKKKKKKKRRRRRRRRKKKKKKK",
    ".SSKKSSSSKKKKKKKKSSSSKKS",
    "..SSKRRRRSSSSSSSSRRRRKS.",
    "....SROO..........OORS..",
    ".....SGG..........GGS...",
    "........................",
    "........................",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum ObsKind {
    Spike,
    Drone,
    Wall,
}

struct Obstacle {
    kind: ObsKind,
    x: f32,
    y: f32, // center y (for Drone) or bottom y (for Spike/Wall)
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

struct BossBolt {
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

    // Player physics
    py: f32, // feet Y
    vy: f32,
    jumps_left: u8,
    coyote_t: f32,
    jump_buf_t: f32,
    slide_t: f32,
    dash_t: f32,
    dash_cd: f32,
    hp: i32,
    invuln_t: f32,
    hit_flash: f32,

    // World & progression
    t: f32,
    scroll: f32,
    dist_m: f32,
    speed: f32,
    score: i64,
    best: i64,
    combo: i32,
    combo_t: f32,
    ever_played: bool,
    hitstop: f32,
    shake: f32,
    spawn_cd: f32,
    next_boss_m: f32,

    obstacles: Vec<Obstacle>,
    platforms: Vec<Platform>,
    coins: Vec<Coin>,
    boss: Boss,
    bolts: Vec<BossBolt>,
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
            jumps_left: 2,
            coyote_t: 0.0,
            jump_buf_t: 0.0,
            slide_t: 0.0,
            dash_t: 0.0,
            dash_cd: 0.0,
            hp: 3,
            invuln_t: 0.0,
            hit_flash: 0.0,
            t: 0.0,
            scroll: 0.0,
            dist_m: 0.0,
            speed: 78.0,
            score: 0,
            best: 0,
            combo: 0,
            combo_t: 0.0,
            ever_played: false,
            hitstop: 0.0,
            shake: 0.0,
            spawn_cd: 0.9,
            next_boss_m: 500.0,
            obstacles: Vec::new(),
            platforms: Vec::new(),
            coins: Vec::new(),
            boss: Boss {
                active: false,
                x: world_w + 40.0,
                y: 34.0,
                target_y: 34.0,
                hp: 5,
                max_hp: 5,
                timer: 0.0,
                telegraph: 0.0,
                fire_cd: 1.5,
                aim_y: GROUND_Y - 12.0,
                flash: 0.0,
            },
            bolts: Vec::new(),
            particles: WorldParticles::new(),
            popups: PopupManager::new(),
            death: DeathInfo::none(),
        };
        g.seed_initial_scene();
        g
    }

    fn seed_initial_scene(&mut self) {
        self.obstacles.clear();
        self.platforms.clear();
        self.coins.clear();
        self.bolts.clear();
        self.particles.clear();
        self.popups.clear();

        // Populate immediate scenic highway with coins, a platform, spike, and drone ahead
        let w = self.world_w;
        for i in 0..5 {
            self.coins.push(Coin {
                x: PLAYER_X + 44.0 + i as f32 * 9.0,
                y: GROUND_Y - 16.0 - ((i as f32 - 2.0).abs() * -3.5 + 7.0),
                taken: false,
            });
        }
        self.obstacles.push(Obstacle {
            kind: ObsKind::Spike,
            x: PLAYER_X + 102.0,
            y: GROUND_Y,
            base_y: GROUND_Y,
            phase: 0.0,
            alive: true,
        });
        self.platforms.push(Platform {
            x: w * 0.62,
            y: 55.0,
            w: 44.0,
        });
        for i in 0..4 {
            self.coins.push(Coin {
                x: w * 0.62 + 6.0 + i as f32 * 9.0,
                y: 45.0,
                taken: false,
            });
        }
        self.obstacles.push(Obstacle {
            kind: ObsKind::Drone,
            x: w * 0.88,
            y: GROUND_Y - 18.0,
            base_y: GROUND_Y - 18.0,
            phase: 0.4,
            alive: true,
        });
    }

    fn reset_run(&mut self) {
        self.phase = Phase::Playing;
        self.ever_played = true;
        self.show_help = false;
        self.py = GROUND_Y;
        self.vy = 0.0;
        self.jumps_left = 2;
        self.coyote_t = 0.0;
        self.jump_buf_t = 0.0;
        self.slide_t = 0.0;
        self.dash_t = 0.0;
        self.dash_cd = 0.0;
        self.hp = 3;
        self.invuln_t = 0.0;
        self.hit_flash = 0.0;
        self.dist_m = 0.0;
        self.speed = 82.0;
        self.score = 0;
        self.combo = 0;
        self.combo_t = 0.0;
        self.hitstop = 0.0;
        self.shake = 0.0;
        self.spawn_cd = 1.05;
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
                28.0,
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
                38.0,
                rgb(112, 224, 250),
                rgb(252, 224, 118),
                35.0,
            );
            self.push_popup_world(
                PLAYER_X,
                self.py - 24.0,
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
        self.dash_t = 0.28;
        self.dash_cd = 1.05;
        self.slide_t = 0.0;
        self.vy = self.vy.min(0.0) * 0.25;
        sfx.play(SfxKind::Boost);
        self.particles.directional(
            &mut self.rng,
            PLAYER_X - 4.0,
            self.py - 11.0,
            16,
            std::f32::consts::PI,
            0.35,
            65.0,
            rgb(244, 248, 252),
            rgb(96, 218, 246),
            0.0,
        );
    }

    fn take_damage(&mut self, cause: &str, tip: &str, spot: (f32, f32), sfx: &mut Sfx) {
        if self.invuln_t > 0.0 || self.phase != Phase::Playing {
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
            self.py - 12.0,
            22,
            56.0,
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
                self.py - 26.0,
                "-1 ♥ НЕУЯЗВИМОСТЬ",
                self.theme.bg,
                self.theme.bad,
            );
        }
    }

    fn spawn_pattern(&mut self) {
        let sx = self.world_w + 16.0;
        let roll = self.rng.range_usize(0, 100);
        if roll < 26 {
            // Spike with inviting jump coin arc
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
                    x: sx + (i as f32 - 2.0) * 8.0,
                    y: GROUND_Y - 26.0 + t * t * 11.0,
                    taken: false,
                });
            }
            self.spawn_cd = self.rng.range_f32(1.05, 1.45);
        } else if roll < 50 {
            // Hovering Hunter Drone — slide under or jump over!
            self.obstacles.push(Obstacle {
                kind: ObsKind::Drone,
                x: sx,
                y: GROUND_Y - 19.0,
                base_y: GROUND_Y - 19.0,
                phase: self.rng.range_f32(0.0, 6.2),
                alive: true,
            });
            for i in 0..3 {
                self.coins.push(Coin {
                    x: sx + (i as f32 - 1.0) * 8.0,
                    y: GROUND_Y - 7.0,
                    taken: false,
                });
            }
            self.spawn_cd = self.rng.range_f32(1.05, 1.4);
        } else if roll < 74 {
            // Tall Plasma Wall — smash with Plasma-Dash [→]!
            self.obstacles.push(Obstacle {
                kind: ObsKind::Wall,
                x: sx,
                y: GROUND_Y,
                base_y: GROUND_Y,
                phase: 0.0,
                alive: true,
            });
            self.coins.push(Coin {
                x: sx + 16.0,
                y: GROUND_Y - 14.0,
                taken: false,
            });
            self.coins.push(Coin {
                x: sx + 25.0,
                y: GROUND_Y - 14.0,
                taken: false,
            });
            self.spawn_cd = self.rng.range_f32(1.25, 1.65);
        } else {
            // Elevated Sky Platform + Spike underneath + High Reward Coins!
            let plat_y = if self.rng.f32() < 0.55 { 54.0 } else { 42.0 };
            let plat_w = self.rng.range_f32(42.0, 58.0);
            self.platforms.push(Platform {
                x: sx,
                y: plat_y,
                w: plat_w,
            });
            for i in 0..4 {
                self.coins.push(Coin {
                    x: sx + 8.0 + i as f32 * 9.5,
                    y: plat_y - 10.0,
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
            self.spawn_cd = self.rng.range_f32(1.35, 1.75);
        }
    }

    fn trigger_boss(&mut self) {
        self.boss = Boss {
            active: true,
            x: self.world_w + 35.0,
            y: 30.0,
            target_y: 34.0,
            hp: 4,
            max_hp: 4,
            timer: 14.0,
            telegraph: 0.0,
            fire_cd: 1.4,
            aim_y: GROUND_Y - 14.0,
            flash: 0.0,
        };
        self.push_popup_world(
            self.world_w * 0.52,
            24.0,
            "⚠ БОСС-ПЕРЕХВАТЧИК! ОТБИВАЙ [→]!",
            self.theme.bg,
            self.theme.warn,
        );
    }

    fn player_hitbox(&self) -> (f32, f32, f32, f32) {
        let h = if self.slide_t > 0.0 { 11.5 } else { 22.0 };
        let w = if self.dash_t > 0.0 { 15.0 } else { 11.0 };
        (PLAYER_X - w * 0.5, self.py - h, PLAYER_X + w * 0.5, self.py)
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
                    if self.py < GROUND_Y - 1.0 && self.vy < 90.0 {
                        self.vy = 115.0; // crisp fast-fall
                        sfx.play(SfxKind::Select);
                    } else {
                        self.slide_t = 0.55;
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
            self.scroll += dt * 36.0;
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
        self.jump_buf_t = (self.jump_buf_t - dt).max(0.0);
        if self.combo_t > 0.0 {
            self.combo_t -= dt;
            if self.combo_t <= 0.0 {
                self.combo = 0;
            }
        }

        // Speed & distance
        let base_spd = (82.0 + self.dist_m * 0.032).min(148.0);
        self.speed = if self.dash_t > 0.0 {
            base_spd * 1.48
        } else {
            base_spd
        };
        let dx = self.speed * dt;
        self.scroll += dx;
        self.dist_m += dx * 0.22;
        self.score += (dx * 0.55) as i64;
        self.best = self.best.max(self.score);

        // Player vertical physics + sky platform landing
        let prev_y = self.py;
        if self.dash_t <= 0.0 {
            self.vy += GRAVITY * dt;
        }
        self.py += self.vy * dt;

        let mut grounded = false;
        if self.vy >= 0.0 && self.slide_t <= 0.0 {
            for p in &self.platforms {
                if PLAYER_X + 4.5 >= p.x
                    && PLAYER_X - 4.5 <= p.x + p.w
                    && prev_y <= p.y + 2.5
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
        if self.slide_t > 0.0 && grounded && self.rng.f32() < 0.45 {
            self.particles.directional(
                &mut self.rng,
                PLAYER_X - 5.0,
                self.py - 1.0,
                1,
                std::f32::consts::PI - 0.35,
                0.25,
                32.0,
                rgb(246, 206, 102),
                rgb(104, 214, 242),
                40.0,
            );
        }

        // Scroll platforms, coins, obstacles
        for p in &mut self.platforms {
            p.x -= dx;
        }
        self.platforms.retain(|p| p.x + p.w > -20.0);

        for c in &mut self.coins {
            c.x -= dx;
        }
        for o in &mut self.obstacles {
            o.x -= dx * if o.kind == ObsKind::Drone { 1.12 } else { 1.0 };
            if o.kind == ObsKind::Drone {
                o.phase += dt * 4.2;
                o.y = o.base_y + o.phase.sin() * 3.2;
            }
        }

        // Spawning & Boss triggers
        if !self.boss.active && self.dist_m >= self.next_boss_m {
            self.trigger_boss();
        }
        self.spawn_cd -= dt;
        if self.spawn_cd <= 0.0 {
            if self.boss.active {
                // During boss, spawn occasional coins & low spikes only
                self.coins.push(Coin {
                    x: self.world_w + 12.0,
                    y: GROUND_Y - self.rng.range_f32(14.0, 38.0),
                    taken: false,
                });
                self.spawn_cd = 0.9;
            } else {
                self.spawn_pattern();
            }
        }

        // Coin pickup
        let (px0, py0, px1, py1) = self.player_hitbox();
        for i in 0..self.coins.len() {
            if self.coins[i].taken {
                continue;
            }
            let cx = self.coins[i].x;
            let cy = self.coins[i].y;
            if cx + 6.0 >= px0 && cx - 6.0 <= px1 && cy + 6.0 >= py0 && cy - 6.0 <= py1 {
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
                    30.0,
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
        self.coins.retain(|c| !c.taken && c.x > -15.0);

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
                ObsKind::Spike => (ox - 6.0, oy - 13.0, ox + 6.0, oy),
                ObsKind::Drone => (ox - 8.0, oy - 7.0, ox + 8.0, oy + 7.0),
                ObsKind::Wall => (ox - 6.5, oy - 31.0, ox + 6.5, oy),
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
                        oy - 15.0,
                        24,
                        72.0,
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
                        55.0,
                        rgb(236, 98, 114),
                        rgb(246, 206, 102),
                        40.0,
                    );
                    self.push_popup_world(ox, oy - 10.0, "ДРОН СБИТ! +140", self.theme.bg, self.theme.good);
                } else {
                    self.obstacles[i].alive = false;
                    hit_event = Some(match o_kind {
                        ObsKind::Spike => (
                            "Столкновение с красными шипами",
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
                            (ox, oy - 16.0),
                        ),
                    });
                    break;
                }
            }
        }
        self.obstacles.retain(|o| o.alive && o.x > -24.0);
        if let Some((c, tip, spot)) = hit_event {
            self.take_damage(c, tip, spot, sfx);
        }

        // Boss AI & bolts
        if self.boss.active {
            let target_x = self.world_w - 34.0;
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
                    // Fire aimed golden-coral plasma orb (reflectable by Dash [→]!)
                    let dx_b = PLAYER_X - (self.boss.x - 16.0);
                    let dy_b = self.boss.aim_y - self.boss.y;
                    let len = (dx_b * dx_b + dy_b * dy_b).sqrt().max(1.0);
                    let spd = 92.0;
                    self.bolts.push(BossBolt {
                        x: self.boss.x - 16.0,
                        y: self.boss.y,
                        vx: dx_b / len * spd,
                        vy: dy_b / len * spd,
                        reflected: false,
                    });
                    sfx.play(SfxKind::Laser);
                    self.boss.fire_cd = 1.65;
                }
            } else {
                self.boss.fire_cd -= dt;
                if self.boss.fire_cd <= 0.0 {
                    self.boss.telegraph = 0.65;
                    self.boss.aim_y = (self.py - 12.0).clamp(24.0, GROUND_Y - 8.0);
                }
            }

            if self.boss.timer <= 0.0 {
                self.boss.active = false;
                self.score += 350;
                self.best = self.best.max(self.score);
                self.next_boss_m = self.dist_m + 600.0;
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

        // Boss bolts step + dash deflection!
        let mut bolt_hit: Option<(f32, f32)> = None;
        let mut boss_killed = false;
        let bx_boss = self.boss.x;
        let by_boss = self.boss.y;
        let boss_on = self.boss.active;
        for b in &mut self.bolts {
            b.x += b.vx * dt;
            b.y += b.vy * dt;
            if !b.reflected {
                if b.x + 5.0 >= px0 && b.x - 5.0 <= px1 && b.y + 5.0 >= py0 && b.y - 5.0 <= py1 {
                    if self.dash_t > 0.0 {
                        b.reflected = true;
                        b.vx = 145.0;
                        b.vy = (by_boss - b.y) * 1.4;
                        self.score += 120;
                        self.best = self.best.max(self.score);
                        sfx.play(SfxKind::Deflect);
                        self.particles.burst(
                            &mut self.rng,
                            b.x,
                            b.y,
                            14,
                            48.0,
                            rgb(112, 224, 250),
                            rgb(252, 224, 118),
                            0.0,
                        );
                    } else {
                        bolt_hit = Some((b.x, b.y));
                        b.x = -999.0;
                    }
                }
            } else if boss_on && (b.x - bx_boss).abs() < 22.0 && (b.y - by_boss).abs() < 18.0 {
                b.x = 9999.0;
                self.boss.hp -= 1;
                self.boss.flash = 0.16;
                self.shake = 0.7;
                sfx.play(SfxKind::Hit);
                self.particles.burst(
                    &mut self.rng,
                    bx_boss,
                    by_boss,
                    20,
                    60.0,
                    rgb(252, 224, 118),
                    rgb(236, 98, 114),
                    30.0,
                );
                if self.boss.hp <= 0 {
                    boss_killed = true;
                }
            }
        }
        self.bolts
            .retain(|b| b.x > -20.0 && b.x < self.world_w + 40.0 && b.y > -10.0 && b.y < 110.0);

        if let Some(spot) = bolt_hit {
            self.take_damage(
                "Попадание зарядом Босса-Перехватчика",
                "Перепрыгивай заряд или отбивай его обратно плазма-рывком [→]!",
                spot,
                sfx,
            );
        }
        if boss_killed {
            self.boss.active = false;
            self.score += 600;
            self.best = self.best.max(self.score);
            self.hp = (self.hp + 1).min(3);
            self.next_boss_m = self.dist_m + 650.0;
            sfx.play(SfxKind::Win);
            self.particles.burst(
                &mut self.rng,
                bx_boss,
                by_boss,
                40,
                85.0,
                rgb(252, 224, 118),
                rgb(236, 98, 114),
                50.0,
            );
            self.push_popup_world(
                bx_boss - 10.0,
                by_boss,
                "БОСС ПОВЕРЖЕН! +600 · +1 ♥",
                self.theme.bg,
                self.theme.gold,
            );
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let th = &self.theme;
        let st = Stage::from_canvas(canvas, self.world_w);
        let (sx_off, sy_off) = shake_offset(self.shake, self.t, st.scale);

        // 1. Calm deep midnight sky gradient (zero retina-burning neon!)
        let sky_top = lerp_rgb(rgb(10, 14, 24), th.bg, 0.35);
        let sky_bot = lerp_rgb(rgb(20, 27, 42), th.bg2, 0.35);
        canvas.clear_grad_v(sky_top, sky_bot);

        // Subtle crescent moon & calm stars
        let moon_x = st.px_x(self.world_w * 0.80);
        let moon_y = st.px_y(18.0);
        let moon_r = (4.5 * st.scale).round().clamp(3.0, 11.0) as i32;
        canvas.fill_circle_px(moon_x, moon_y, moon_r, rgb(214, 224, 236));
        canvas.fill_circle_px(moon_x - moon_r / 2, moon_y - 1, moon_r, sky_top);
        for i in 0..24 {
            let sx = ((i * 97 + 19) % canvas.pw.max(1)) as i32;
            let sy = st.top_px + ((i * 53 + 7) % (st.h_px as usize / 2).max(1)) as i32;
            let col = if ((self.t * 2.0) as usize + i) % 5 == 0 {
                rgb(138, 162, 196)
            } else {
                rgb(64, 78, 102)
            };
            canvas.set_px(sx, sy, col);
        }

        let ground_px = st.px_y(GROUND_Y) + sy_off;

        // 2. Two calm low-contrast parallax skyline layers (NO bright outlines!)
        draw_calm_skyline(
            canvas,
            &st,
            self.scroll * 0.14,
            ground_px,
            rgb(15, 20, 33),
            rgb(52, 68, 92),
            11,
            (st.h_px * 0.52) as i32,
        );
        draw_calm_skyline(
            canvas,
            &st,
            self.scroll * 0.32,
            ground_px,
            rgb(21, 28, 44),
            rgb(76, 86, 104),
            29,
            (st.h_px * 0.34) as i32,
        );

        // 3. Elevated cyber highway deck & architectural bridge pillars
        let deck_h = (st.bot_px - ground_px).max(4);
        canvas.fill_rect_grad_v(
            0,
            ground_px,
            canvas.pw as i32,
            deck_h,
            rgb(34, 42, 60),
            rgb(18, 23, 34),
        );
        canvas.fill_rect_px(0, ground_px, canvas.pw as i32, 2, rgb(86, 118, 152));
        // Scrolling road lane dashes
        let dash_step = (14.0 * st.scale).round().max(8.0) as i32;
        let dash_w = (dash_step / 2).max(3);
        let road_shift = (self.scroll * st.w_px / self.world_w) as i32;
        let dash_y = ground_px + (deck_h / 3).max(2);
        let mut rx = -(road_shift.rem_euclid(dash_step));
        while rx < canvas.pw as i32 {
            canvas.fill_rect_px(rx, dash_y, dash_w, 1, rgb(74, 148, 178));
            rx += dash_step;
        }
        // Subtle bridge support columns under highway
        let col_step = (34.0 * st.scale).round().max(20.0) as i32;
        let mut bx = -(road_shift.rem_euclid(col_step));
        while bx < canvas.pw as i32 {
            canvas.fill_rect_px(bx, ground_px + 3, 3, (deck_h - 3).max(1), rgb(24, 30, 44));
            bx += col_step;
        }

        // 4. Overhead Sky Platforms
        for p in &self.platforms {
            let x0 = st.px_x(p.x) + sx_off;
            let y0 = st.px_y(p.y) + sy_off;
            let pw = st.len_x(p.w);
            let ph = (3.0 * st.scale).round().clamp(2.0, 6.0) as i32;
            canvas.fill_rect_px(x0, y0, pw, ph, rgb(32, 46, 68));
            canvas.fill_rect_px(x0, y0, pw, 1, rgb(104, 214, 242));
            canvas.fill_rect_px(x0, y0 + ph - 1, pw, 1, rgb(18, 24, 36));
        }

        // 5. Golden Crystals
        let coin_spr = if ((self.t * 6.0) as usize) % 2 == 0 {
            COIN_F0
        } else {
            COIN_F1
        };
        for c in &self.coins {
            if c.taken {
                continue;
            }
            let cx = st.px_x(c.x) + sx_off;
            let cy = st.px_y(c.y + (self.t * 4.5 + c.x * 0.2).sin() * 1.4) + sy_off;
            blit_sprite_centered(
                canvas,
                coin_spr,
                PAL_HAZARD,
                cx,
                cy,
                st.scale * 0.85,
                st.scale * 0.85,
                false,
                Some(OUTLINE_DARK),
                None,
            );
        }

        // 6. Obstacles (all crisp scaled sprites with 1px dark outline!)
        let drone_spr = if ((self.t * 8.0) as usize) % 2 == 0 {
            DRONE_F0
        } else {
            DRONE_F1
        };
        for o in &self.obstacles {
            if !o.alive {
                continue;
            }
            let ox = st.px_x(o.x) + sx_off;
            match o.kind {
                ObsKind::Spike => {
                    let sh = (9.0 * st.scale).round() as i32;
                    let cy = st.px_y(o.y) + sy_off - sh / 2;
                    blit_sprite_centered(
                        canvas,
                        SPIKE_SPR,
                        PAL_HAZARD,
                        ox,
                        cy,
                        st.scale * 1.1,
                        st.scale * 1.05,
                        false,
                        Some(OUTLINE_DARK),
                        None,
                    );
                }
                ObsKind::Drone => {
                    let cy = st.px_y(o.y) + sy_off;
                    // Subtle scan line underneath drone so player reads "slide under!" instantly
                    draw_dashed_line_px(
                        canvas,
                        ox,
                        cy + (5.0 * st.scale) as i32,
                        ox,
                        ground_px - 1,
                        2,
                        3,
                        (self.t * 18.0) as i32,
                        rgb(164, 62, 74),
                    );
                    blit_sprite_centered(
                        canvas,
                        drone_spr,
                        PAL_HAZARD,
                        ox,
                        cy,
                        st.scale * 1.05,
                        st.scale * 1.05,
                        false,
                        Some(OUTLINE_DARK),
                        None,
                    );
                }
                ObsKind::Wall => {
                    let wh = (14.0 * st.scale * 1.55).round() as i32;
                    let cy = st.px_y(o.y) + sy_off - wh / 2;
                    blit_sprite_centered(
                        canvas,
                        WALL_SPR,
                        PAL_HAZARD,
                        ox,
                        cy,
                        st.scale * 1.15,
                        st.scale * 1.55,
                        false,
                        Some(OUTLINE_DARK),
                        None,
                    );
                    // Crisp [→] smash cue when wall approaches
                    if o.x > PLAYER_X + 10.0 && o.x < self.world_w - 8.0 {
                        let c_cell = st.cell_x(o.x).saturating_sub(2);
                        let r_cell = ((cy - wh / 2 - 4).max(4) / 2) as usize;
                        canvas.put_pill(c_cell, r_cell, "→", th.bg, rgb(246, 204, 96), true);
                    }
                }
            }
        }

        // 7. Interceptor Boss & Telegraphed Plasma Bolts
        if self.boss.active {
            let bx = st.px_x(self.boss.x) + sx_off;
            let by = st.px_y(self.boss.y) + sy_off;
            if self.boss.telegraph > 0.0 {
                let tx = st.px_x(PLAYER_X) + sx_off;
                let ty = st.px_y(self.boss.aim_y) + sy_off;
                draw_dashed_line_px(
                    canvas,
                    bx - (12.0 * st.scale) as i32,
                    by,
                    tx,
                    ty,
                    4,
                    3,
                    (self.t * 24.0) as i32,
                    rgb(246, 204, 96),
                );
                draw_telegraph(
                    canvas,
                    th,
                    st.cell_x(self.boss.x - 16.0),
                    st.cell_y(self.boss.y).saturating_sub(2),
                    1.0 - self.boss.telegraph / 0.65,
                );
            }
            let b_flash = if self.boss.flash > 0.0 {
                Some(rgb(250, 248, 240))
            } else {
                None
            };
            blit_sprite_centered(
                canvas,
                BOSS_SPR,
                PAL_HAZARD,
                bx,
                by,
                st.scale * 1.08,
                st.scale * 1.08,
                false,
                Some(OUTLINE_DARK),
                b_flash,
            );
            // Boss HP bar cleanly above ship
            let bw = (22.0 * st.scale).round() as i32;
            draw_bar_px(
                canvas,
                bx - bw / 2,
                by - (10.0 * st.scale) as i32,
                bw,
                2,
                self.boss.hp as f32 / self.boss.max_hp.max(1) as f32,
                rgb(236, 92, 108),
                rgb(246, 198, 86),
                rgb(28, 34, 48),
            );
        }

        for b in &self.bolts {
            let bx = st.px_x(b.x) + sx_off;
            let by = st.px_y(b.y) + sy_off;
            let r = (2.2 * st.scale).round().clamp(2.0, 5.0) as i32;
            let outer = if b.reflected {
                rgb(96, 218, 246)
            } else {
                rgb(246, 198, 86)
            };
            canvas.fill_circle_px(bx, by, r + 1, OUTLINE_DARK);
            canvas.fill_circle_px(bx, by, r, outer);
            canvas.fill_circle_px(bx, by, (r - 1).max(1), rgb(252, 250, 244));
        }

        // 8. Hero Sprite (ZERO blurry glow boxes — crisp animated sprite + 1px dark outline!)
        let blink_hide = self.invuln_t > 0.0 && ((self.t * 18.0) as i32 % 2 == 0);
        let hx = st.px_x(PLAYER_X) + sx_off;
        let feet_y = st.px_y(self.py) + sy_off;
        draw_ground_shadow(
            canvas,
            hx,
            ground_px,
            ((7.0 - ((GROUND_Y - self.py) * 0.06)).clamp(2.5, 7.0) * st.scale) as i32,
        );

        if !blink_hide {
            let (spr, src_h) = if self.dash_t > 0.0 {
                // Crisp razor speed lines behind dashing hero
                for k in 0..3 {
                    let ly = feet_y - (4 + k * 4) * st.scale.round() as i32 / 2;
                    canvas.fill_rect_px(
                        hx - (18.0 * st.scale) as i32,
                        ly,
                        (10.0 * st.scale) as i32,
                        1,
                        rgb(104, 218, 246),
                    );
                }
                (RUNNER_DASH, 8.0)
            } else if self.slide_t > 0.0 {
                (RUNNER_SLIDE, 7.0)
            } else if self.py < GROUND_Y - 1.5 && self.vy.abs() > 1.0 {
                (RUNNER_JUMP, 11.0)
            } else {
                let frame = ((self.t * 12.0) as usize) % 4;
                let s = match frame {
                    0 => RUNNER_F0,
                    1 | 3 => RUNNER_F1,
                    _ => RUNNER_F2,
                };
                (s, 12.0)
            };
            let dh = (src_h * st.scale).round() as i32;
            let flash = if self.hit_flash > 0.0 {
                Some(rgb(252, 246, 238))
            } else {
                None
            };
            blit_sprite_centered(
                canvas,
                spr,
                PAL_HERO,
                hx,
                feet_y - dh / 2,
                st.scale,
                st.scale,
                false,
                Some(OUTLINE_DARK),
                flash,
            );
        }

        // Dash charge micro-bar under road when recharging
        let dash_ready = 1.0 - (self.dash_cd / 1.05).clamp(0.0, 1.0);
        let bar_w = (12.0 * st.scale).round() as i32;
        draw_bar_px(
            canvas,
            hx - bar_w / 2,
            ground_px + 3,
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

        // 9. Particles & collision-free popups
        self.particles.render(canvas, &st, sx_off, sy_off);
        self.popups.render(canvas);

        // 10. Clean Top Stats Bar & Bottom Context Buttons
        let dash_lbl = if self.dash_cd <= 0.01 {
            "ГОТОВ".to_string()
        } else {
            format!("{:.1}с", self.dash_cd)
        };
        let stats = [
            ("ОЧКИ", fmt_num(self.score), th.gold),
            ("ДИСТ.", format!("{}м", self.dist_m as i32), th.accent2),
            ("РЫВОК", dash_lbl, if self.dash_cd <= 0.01 { th.good } else { th.muted }),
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
            let hero_top_row = ((feet_y - (13.0 * st.scale) as i32).max(6) / 2) as usize;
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
                "Несись по эстакаде, собирай кристаллы и пробивай стены!",
                &[
                    ("▲ ШИПЫ", rgb(232, 84, 100), "Перепрыгивай двойным прыжком [Space / ↑]"),
                    ("◉ ДРОН", rgb(236, 158, 78), "Проскальзывай под ним [↓] или сбей рывком [→]"),
                    ("█ СТЕНА", rgb(246, 204, 96), "Пробивается только плазма-рывком [→] (+180)"),
                ],
                &[
                    ("Space / ↑", "Прыжок и двойной прыжок"),
                    ("→", "Плазма-рывок (ломает стены и отбивает заряды)"),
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
                    "• У тебя 3 сердца (♥ ♥ ♥). После удара даётся 1.4 сек неуязвимости.",
                    "• [Space / ↑] — прыжок и двойной прыжок (запрыгивай на верхние платформы!).",
                    "• [→] — Плазма-рывок: разбивает высокие золотые стены и сбивает дронов.",
                    "• [↓] — Подкат под охотничьими дронами или быстрый спуск в воздухе.",
                    "• Каждые ~500м появляется Босс-Перехватчик: отбивай его заряды рывком [→]!",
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
