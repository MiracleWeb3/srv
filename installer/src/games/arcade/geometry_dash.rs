//! Game 3: Geometry Dash — Crisp rhythmic Cube + Anti-Grav Ship platformer with
//! golden jump orbs, mode portals, stepped platforms, sector progress bar 0..100%,
//! attempt counter, and fair 3 HP hearts + 1.4s i-frames!

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::sprite::{blit_sprite_centered, PopupManager, OUTLINE_DARK};
use crate::engine::ui::{
    draw_action_buttons, draw_bar_px, draw_gameover_card, draw_help_card, draw_here_marker,
    draw_start_card, draw_top_stats, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::arcade::{draw_ground_shadow, shake_offset, DeathInfo, Phase, Stage, WorldParticles};
use crate::term::Key;

const GROUND_Y: f32 = 85.0;
const CEIL_Y: f32 = 12.0;
const PLAYER_X: f32 = 38.0;
const CUBE_GRAVITY: f32 = 265.0;
const CUBE_JUMP_VY: f32 = -92.0;
const SHIP_GRAVITY: f32 = 108.0;
const SECTOR_LEN: f32 = 1180.0;

const PAL_GD: &[(char, Rgb)] = &[
    ('G', rgb(246, 204, 96)),  // warm champagne gold cube
    ('Y', rgb(254, 236, 154)), // bright gold highlight
    ('O', rgb(198, 134, 48)),  // deep amber shade
    ('C', rgb(104, 218, 246)), // crisp ice cyan eyes / ship trim
    ('W', rgb(246, 248, 252)), // pure crisp highlight
    ('K', rgb(28, 34, 48)),    // dark cube cavity
    ('R', rgb(232, 84, 102)),  // crimson coral spike
    ('L', rgb(252, 166, 174)), // spike bright edge
    ('D', rgb(142, 36, 52)),   // spike shadow
    ('M', rgb(186, 136, 238)), // portal violet
];

// Large 11×11 crisp Cube (~30×30 px on 270×65!)
const CUBE_F0: &[&str] = &[
    "YYYYYYYYYYG",
    "YGGGGGGGGGO",
    "YGKKKGGKKGO",
    "YGKCKGGCKGO",
    "YGKKKGGKKGO",
    "YGGGGGGGGGO",
    "YGGKKKKKGGO",
    "YGGKCCCKGGO",
    "YGGKKKKKGGO",
    "YOOOOOOOOOO",
    "OOOOOOOOOOO",
];

const CUBE_F1: &[&str] = &[
    "....YYY....",
    "..YYGGGY...",
    ".YGGKKGGO..",
    "YGGKCKGGGO.",
    "YGGKKGGKKGO",
    ".OGGGGGCKGO",
    "..OGKKKGGGO",
    "...OGCCKGO.",
    "....OGKKO..",
    ".....OGO...",
    "......O....",
];

// Large 14×9 crisp Anti-Grav Ship (~38×24 px on 270×65!)
const SHIP_SPR: &[&str] = &[
    ".....YYYY.....",
    "....YGGGGY....",
    "..CCYGKCKYCC..",
    ".CCCGGGGGGWCC.",
    "OCCCCCCCCWWWWW",
    ".CCCGGGGGGWCC.",
    "..CCOOOOOOCC..",
    "....OOOOOO....",
    "..............",
];

const SPIKE_UP: &[&str] = &[
    ".....L.....",
    "....LRL....",
    "....RRR....",
    "...LRRRL...",
    "..LRRRRRL..",
    "..RRDRDRR..",
    ".LRRDRDRRL.",
    ".RRRDRDRRR.",
    "RRRRDRDRRRR",
];

const SPIKE_DOWN: &[&str] = &[
    "RRRRDRDRRRR",
    ".RRRDRDRRR.",
    ".LRRDRDRRL.",
    "..RRDRDRR..",
    "..LRRRRRL..",
    "...LRRRL...",
    "....RRR....",
    "....LRL....",
    ".....L.....",
];

const ORB_SPR: &[&str] = &[
    "..YYYYY..",
    ".YGGGGGY.",
    "YGWWWWWGY",
    "YGWCCCWGY",
    "YGWCCCWGY",
    "YGWCCCWGY",
    "YGWWWWWGY",
    ".YGGGGGY.",
    "..OOOOO..",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Cube,
    Ship,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ItemKind {
    SpikeFloor,
    SpikeCeil,
    Block,
    Orb,
    PortalShip,
    PortalCube,
}

struct LevelItem {
    kind: ItemKind,
    x: f32, // world-distance coordinate along sector
    y: f32, // top Y for Block, base Y for Spike, center Y for Orb/Portal
    w: f32,
    h: f32,
    used: bool,
}

struct TrailDot {
    x: f32,
    y: f32,
    ttl: f32,
    ship: bool,
}

pub struct GeometryDash {
    w: usize,
    h: usize,
    world_w: f32,
    theme: Theme,
    rng: Rng,
    phase: Phase,
    show_help: bool,

    // Player
    mode: Mode,
    py: f32, // center Y (for Cube, bottom is py + 7.5; for Ship, half-h is 6.0)
    vy: f32,
    rot: f32,
    on_ground: bool,
    coyote_t: f32,
    jump_buf_t: f32,
    thrust_t: f32,
    hp: i32,
    invuln_t: f32,
    hit_flash: f32,

    // Progression
    t: f32,
    sector: i32,
    attempt: i32,
    dist: f32,
    speed: f32,
    score: i64,
    best: i64,
    ever_played: bool,
    hitstop: f32,
    shake: f32,

    items: Vec<LevelItem>,
    trail: Vec<TrailDot>,
    particles: WorldParticles,
    popups: PopupManager,
    death: DeathInfo,
}

impl GeometryDash {
    pub fn new(w: usize, h: usize) -> Self {
        let world_w = Stage::world_w_for(w, h);
        let mut g = Self {
            w: w.max(40),
            h: h.max(16),
            world_w,
            theme: THEMES[0],
            rng: Rng::from_time(),
            phase: Phase::Start,
            show_help: false,
            mode: Mode::Cube,
            py: GROUND_Y - 7.5,
            vy: 0.0,
            rot: 0.0,
            on_ground: true,
            coyote_t: 0.0,
            jump_buf_t: 0.0,
            thrust_t: 0.0,
            hp: 3,
            invuln_t: 0.0,
            hit_flash: 0.0,
            t: 0.0,
            sector: 1,
            attempt: 1,
            dist: 0.0,
            speed: 74.0,
            score: 0,
            best: 0,
            ever_played: false,
            hitstop: 0.0,
            shake: 0.0,
            items: Vec::new(),
            trail: Vec::new(),
            particles: WorldParticles::new(),
            popups: PopupManager::new(),
            death: DeathInfo::none(),
        };
        g.build_sector(1);
        g
    }

    fn build_sector(&mut self, sec: i32) {
        self.items.clear();
        self.dist = 0.0;
        self.speed = (74.0 + (sec - 1) as f32 * 8.0).min(110.0);

        // Curated rhythmic phrase sequence from x=115 .. SECTOR_LEN-60
        // Phrase 1: introductory single spike + stepped platform + golden orb!
        self.items.push(LevelItem {
            kind: ItemKind::SpikeFloor,
            x: 118.0,
            y: GROUND_Y,
            w: 11.0,
            h: 11.0,
            used: false,
        });
        self.items.push(LevelItem {
            kind: ItemKind::Block,
            x: 162.0,
            y: GROUND_Y - 16.0,
            w: 36.0,
            h: 16.0,
            used: false,
        });
        self.items.push(LevelItem {
            kind: ItemKind::Block,
            x: 212.0,
            y: GROUND_Y - 28.0,
            w: 36.0,
            h: 28.0,
            used: false,
        });
        self.items.push(LevelItem {
            kind: ItemKind::SpikeFloor,
            x: 266.0,
            y: GROUND_Y,
            w: 11.0,
            h: 11.0,
            used: false,
        });
        self.items.push(LevelItem {
            kind: ItemKind::Orb,
            x: 298.0,
            y: GROUND_Y - 28.0,
            w: 12.0,
            h: 12.0,
            used: false,
        });
        self.items.push(LevelItem {
            kind: ItemKind::SpikeFloor,
            x: 312.0,
            y: GROUND_Y,
            w: 11.0,
            h: 11.0,
            used: false,
        });
        self.items.push(LevelItem {
            kind: ItemKind::Block,
            x: 342.0,
            y: GROUND_Y - 34.0,
            w: 44.0,
            h: 12.0,
            used: false,
        });

        // Phrase 2: Rhythmic double-step & orb bounce before Ship Portal!
        let mut cur = 420.0;
        let ship_start = 520.0;
        while cur < ship_start - 45.0 {
            let p = ((cur as i32 + sec * 17) % 3).abs();
            if p == 0 {
                self.items.push(LevelItem {
                    kind: ItemKind::SpikeFloor,
                    x: cur,
                    y: GROUND_Y,
                    w: 11.0,
                    h: 11.0,
                    used: false,
                });
                cur += 54.0;
            } else if p == 1 {
                self.items.push(LevelItem {
                    kind: ItemKind::Block,
                    x: cur,
                    y: GROUND_Y - 18.0,
                    w: 32.0,
                    h: 18.0,
                    used: false,
                });
                self.items.push(LevelItem {
                    kind: ItemKind::Orb,
                    x: cur + 48.0,
                    y: GROUND_Y - 30.0,
                    w: 12.0,
                    h: 12.0,
                    used: false,
                });
                self.items.push(LevelItem {
                    kind: ItemKind::SpikeFloor,
                    x: cur + 52.0,
                    y: GROUND_Y,
                    w: 11.0,
                    h: 11.0,
                    used: false,
                });
                cur += 92.0;
            } else {
                self.items.push(LevelItem {
                    kind: ItemKind::SpikeFloor,
                    x: cur,
                    y: GROUND_Y,
                    w: 11.0,
                    h: 11.0,
                    used: false,
                });
                self.items.push(LevelItem {
                    kind: ItemKind::SpikeFloor,
                    x: cur + 12.0,
                    y: GROUND_Y,
                    w: 11.0,
                    h: 11.0,
                    used: false,
                });
                cur += 68.0;
            }
        }

        // Ship Portal at x = ship_start!
        self.items.push(LevelItem {
            kind: ItemKind::PortalShip,
            x: ship_start,
            y: 48.0,
            w: 10.0,
            h: 48.0,
            used: false,
        });

        // Phrase 3: Anti-Grav Ship Slalom (ship_start + 55 .. 900)
        let mut sx = ship_start + 62.0;
        let cube_return = 910.0;
        let mut wave_i = 0;
        while sx < cube_return - 50.0 {
            let high_gate = (wave_i + sec) % 2 == 0;
            if high_gate {
                // Obstacle low, pass high
                self.items.push(LevelItem {
                    kind: ItemKind::Block,
                    x: sx,
                    y: GROUND_Y - 26.0,
                    w: 22.0,
                    h: 26.0,
                    used: false,
                });
                self.items.push(LevelItem {
                    kind: ItemKind::SpikeCeil,
                    x: sx + 38.0,
                    y: CEIL_Y,
                    w: 11.0,
                    h: 11.0,
                    used: false,
                });
            } else {
                // Obstacle high, pass low
                self.items.push(LevelItem {
                    kind: ItemKind::Block,
                    x: sx,
                    y: CEIL_Y,
                    w: 22.0,
                    h: 24.0,
                    used: false,
                });
                self.items.push(LevelItem {
                    kind: ItemKind::SpikeFloor,
                    x: sx + 36.0,
                    y: GROUND_Y,
                    w: 11.0,
                    h: 11.0,
                    used: false,
                });
            }
            sx += 78.0;
            wave_i += 1;
        }

        // Return to Cube Portal!
        self.items.push(LevelItem {
            kind: ItemKind::PortalCube,
            x: cube_return,
            y: 52.0,
            w: 10.0,
            h: 48.0,
            used: false,
        });

        // Phrase 4: Finale rhythmic steps & jump orb to 100% gate!
        self.items.push(LevelItem {
            kind: ItemKind::Block,
            x: cube_return + 64.0,
            y: GROUND_Y - 16.0,
            w: 38.0,
            h: 16.0,
            used: false,
        });
        self.items.push(LevelItem {
            kind: ItemKind::Orb,
            x: cube_return + 122.0,
            y: GROUND_Y - 32.0,
            w: 12.0,
            h: 12.0,
            used: false,
        });
        self.items.push(LevelItem {
            kind: ItemKind::SpikeFloor,
            x: cube_return + 126.0,
            y: GROUND_Y,
            w: 11.0,
            h: 11.0,
            used: false,
        });
        self.items.push(LevelItem {
            kind: ItemKind::Block,
            x: cube_return + 158.0,
            y: GROUND_Y - 26.0,
            w: 44.0,
            h: 26.0,
            used: false,
        });
    }

    fn reset_run(&mut self, bump_attempt: bool) {
        self.phase = Phase::Playing;
        self.ever_played = true;
        self.show_help = false;
        if bump_attempt {
            self.attempt += 1;
        }
        self.mode = Mode::Cube;
        self.sector = 1;
        self.py = GROUND_Y - 7.5;
        self.vy = 0.0;
        self.rot = 0.0;
        self.on_ground = true;
        self.coyote_t = 0.0;
        self.jump_buf_t = 0.0;
        self.thrust_t = 0.0;
        self.hp = 3;
        self.invuln_t = 0.0;
        self.hit_flash = 0.0;
        self.score = 0;
        self.hitstop = 0.0;
        self.shake = 0.0;
        self.trail.clear();
        self.particles.clear();
        self.popups.clear();
        self.death = DeathInfo::none();
        self.build_sector(1);
    }

    fn stage_now(&self) -> Stage {
        Stage::from_dims(self.w, self.h, self.world_w)
    }

    fn push_popup_world(&mut self, wx: f32, wy: f32, text: impl Into<String>, fg: Rgb, bg: Rgb) {
        let st = self.stage_now();
        self.popups
            .push(st.cell_x(wx) as f32, st.cell_y(wy) as f32, text, fg, bg);
    }

    fn trigger_action(&mut self, sfx: &mut Sfx) {
        if self.mode == Mode::Ship {
            self.vy = -44.0;
            self.thrust_t = 0.20;
            sfx.play(SfxKind::Jump);
            self.particles.directional(
                &mut self.rng,
                PLAYER_X - 8.0,
                self.py + 1.0,
                6,
                std::f32::consts::PI,
                0.35,
                42.0,
                rgb(246, 204, 96),
                rgb(104, 218, 246),
                10.0,
            );
            return;
        }

        // Check golden jump orb snap first!
        let mut orb_hit: Option<(f32, f32)> = None;
        for it in &mut self.items {
            if it.kind == ItemKind::Orb && !it.used {
                let sx = PLAYER_X + (it.x - self.dist);
                if (sx - PLAYER_X).abs() < 16.0 && (it.y - self.py).abs() < 18.0 {
                    it.used = true;
                    orb_hit = Some((sx, it.y));
                    break;
                }
            }
        }
        if let Some((ox, oy)) = orb_hit {
            self.vy = CUBE_JUMP_VY * 1.06;
            self.on_ground = false;
            self.coyote_t = 0.0;
            self.score += 100;
            self.best = self.best.max(self.score);
            sfx.play(SfxKind::Boost);
            self.particles.burst(
                &mut self.rng,
                ox,
                oy,
                16,
                52.0,
                rgb(254, 236, 154),
                rgb(104, 218, 246),
                20.0,
            );
            self.push_popup_world(ox, oy - 12.0, "ОРБ! +100", self.theme.bg, self.theme.gold);
            return;
        }

        // Standard rhythmic Cube jump (with coyote + buffer)
        if self.on_ground || self.coyote_t > 0.0 {
            self.vy = CUBE_JUMP_VY;
            self.on_ground = false;
            self.coyote_t = 0.0;
            sfx.play(SfxKind::Jump);
            self.particles.burst(
                &mut self.rng,
                PLAYER_X,
                self.py + 7.0,
                8,
                32.0,
                rgb(246, 204, 96),
                rgb(104, 218, 246),
                40.0,
            );
        } else {
            self.jump_buf_t = 0.14;
        }
    }

    fn take_damage(&mut self, cause: &str, tip: &str, spot: (f32, f32), sfx: &mut Sfx) {
        if self.invuln_t > 0.0 || self.phase != Phase::Playing {
            return;
        }
        self.hp -= 1;
        self.invuln_t = 1.4;
        self.hit_flash = 0.16;
        self.hitstop = 0.055;
        self.shake = 1.0;
        self.particles.burst(
            &mut self.rng,
            PLAYER_X,
            self.py,
            24,
            62.0,
            rgb(232, 84, 102),
            rgb(246, 204, 96),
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
                self.py - 18.0,
                "-1 ♥ НЕУЯЗВИМОСТЬ",
                self.theme.bg,
                self.theme.bad,
            );
        }
    }
}

impl Game for GeometryDash {
    fn title(&self) -> &str {
        "Geometry Dash"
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
                    self.reset_run(false);
                    sfx.play(SfxKind::Confirm);
                }
                _ => {}
            },
            Phase::GameOver => match key {
                Key::Space | Key::Enter | Key::Restart => {
                    self.reset_run(true);
                    sfx.play(SfxKind::Confirm);
                }
                _ => {}
            },
            Phase::Playing => match key {
                Key::Space | Key::Up | Key::Action => self.trigger_action(sfx),
                Key::Restart => {
                    self.reset_run(true);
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
        self.shake = (self.shake - dt * 4.0).max(0.0);

        if self.phase == Phase::Start {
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
        self.jump_buf_t = (self.jump_buf_t - dt).max(0.0);
        self.thrust_t = (self.thrust_t - dt).max(0.0);

        let dx = self.speed * dt;
        self.dist += dx;
        self.score += (dx * 0.65) as i64;
        self.best = self.best.max(self.score);

        // Trail update
        for td in &mut self.trail {
            td.x -= dx;
            td.ttl -= dt;
        }
        self.trail.retain(|td| td.ttl > 0.0);
        if ((self.t * 40.0) as i32) % 2 == 0 {
            self.trail.push(TrailDot {
                x: PLAYER_X - 5.0,
                y: self.py,
                ttl: 0.28,
                ship: self.mode == Mode::Ship,
            });
        }

        // Physics by mode
        let half_h = if self.mode == Mode::Cube { 7.5 } else { 5.8 };
        let prev_bot = self.py + half_h;
        match self.mode {
            Mode::Cube => {
                self.vy += CUBE_GRAVITY * dt;
                self.py += self.vy * dt;
            }
            Mode::Ship => {
                if self.thrust_t > 0.0 {
                    self.vy -= 145.0 * dt;
                } else {
                    self.vy += SHIP_GRAVITY * dt;
                }
                self.vy = self.vy.clamp(-52.0, 56.0);
                self.py += self.vy * dt;
                if self.py - half_h < CEIL_Y {
                    self.py = CEIL_Y + half_h;
                    self.vy = self.vy.max(0.0);
                }
            }
        }

        // Floor & Block landing + collisions
        let mut grounded = false;
        let mut hit_info: Option<(&'static str, &'static str, (f32, f32))> = None;
        let mut mode_switch: Option<Mode> = None;

        for i in 0..self.items.len() {
            let kind = self.items[i].kind;
            let sx = PLAYER_X + (self.items[i].x - self.dist);
            if sx < -40.0 || sx > self.world_w + 30.0 {
                continue;
            }
            let iy = self.items[i].y;
            let iw = self.items[i].w;
            let ih = self.items[i].h;

            match kind {
                ItemKind::Block => {
                    let bx0 = sx;
                    let bx1 = sx + iw;
                    let by0 = iy;
                    let by1 = iy + ih;
                    let px0 = PLAYER_X - 6.0;
                    let px1 = PLAYER_X + 6.0;
                    let py0 = self.py - half_h;
                    let py1 = self.py + half_h;
                    if px1 >= bx0 && px0 <= bx1 && py1 >= by0 && py0 <= by1 {
                        if self.vy >= 0.0 && prev_bot <= by0 + 5.5 {
                            self.py = by0 - half_h;
                            self.vy = 0.0;
                            grounded = true;
                        } else if self.mode == Mode::Ship && self.vy < 0.0 && py0 >= by1 - 5.5 {
                            self.py = by1 + half_h;
                            self.vy = 0.0;
                        } else {
                            hit_info = Some((
                                "Удар в торец платформы",
                                "Прыгай чуть раньше [Space], чтобы запрыгнуть на верхнюю грань!",
                                (bx0, self.py),
                            ));
                        }
                    }
                }
                ItemKind::SpikeFloor => {
                    if (sx - PLAYER_X).abs() < 7.2 && self.py + half_h > iy - 9.0 {
                        hit_info = Some((
                            "Налетел на красный шип",
                            "Прыгай по ритму [Space] или лови золотые орбы в воздухе!",
                            (sx, iy - 5.0),
                        ));
                    }
                }
                ItemKind::SpikeCeil => {
                    if (sx - PLAYER_X).abs() < 7.2 && self.py - half_h < iy + 9.0 {
                        hit_info = Some((
                            "Задел потолочный шип в режиме Корабля",
                            "Короткими нажатиями [Space] держи корабль в середине коридора!",
                            (sx, iy + 5.0),
                        ));
                    }
                }
                ItemKind::PortalShip => {
                    if !self.items[i].used && (sx - PLAYER_X).abs() < 8.0 {
                        self.items[i].used = true;
                        mode_switch = Some(Mode::Ship);
                    }
                }
                ItemKind::PortalCube => {
                    if !self.items[i].used && (sx - PLAYER_X).abs() < 8.0 {
                        self.items[i].used = true;
                        mode_switch = Some(Mode::Cube);
                    }
                }
                ItemKind::Orb => {}
            }
        }

        if self.py + half_h >= GROUND_Y {
            self.py = GROUND_Y - half_h;
            self.vy = 0.0;
            grounded = true;
        }
        self.on_ground = grounded;
        if grounded {
            self.coyote_t = 0.09;
            self.rot = 0.0;
            if self.mode == Mode::Cube && self.jump_buf_t > 0.0 {
                self.jump_buf_t = 0.0;
                self.trigger_action(sfx);
            }
        } else {
            self.coyote_t = (self.coyote_t - dt).max(0.0);
            if self.mode == Mode::Cube {
                self.rot += dt * 7.5;
            }
        }

        if let Some(nm) = mode_switch {
            self.mode = nm;
            self.vy = 0.0;
            sfx.play(SfxKind::Confirm);
            let msg = if nm == Mode::Ship {
                "ПОРТАЛ: РЕЖИМ КОРАБЛЯ!"
            } else {
                "ПОРТАЛ: РЕЖИМ КУБА!"
            };
            let col = if nm == Mode::Ship {
                rgb(104, 218, 246)
            } else {
                rgb(246, 204, 96)
            };
            self.particles
                .burst(&mut self.rng, PLAYER_X, self.py, 22, 60.0, col, rgb(246, 248, 252), 0.0);
            self.push_popup_world(PLAYER_X + 12.0, self.py - 16.0, msg, self.theme.bg, col);
        }

        if let Some((c, tip, spot)) = hit_info {
            self.take_damage(c, tip, spot, sfx);
        }

        // Sector complete!
        if self.dist >= SECTOR_LEN {
            self.sector += 1;
            self.mode = Mode::Cube;
            self.score += 800;
            self.best = self.best.max(self.score);
            self.hp = (self.hp + 1).min(3);
            sfx.play(SfxKind::Win);
            self.particles.burst(
                &mut self.rng,
                PLAYER_X + 16.0,
                48.0,
                34,
                76.0,
                rgb(246, 204, 96),
                rgb(104, 218, 246),
                35.0,
            );
            let sec_n = self.sector;
            self.build_sector(sec_n);
            self.push_popup_world(
                self.world_w * 0.5,
                28.0,
                format!("СЕКТОР {} ОТКРЫТ! +800 · +1 ♥", sec_n),
                self.theme.bg,
                self.theme.good,
            );
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let th = &self.theme;
        let st = Stage::from_canvas(canvas, self.world_w);
        let (sx_off, sy_off) = shake_offset(self.shake, self.t, st.scale);

        // 1. Calm 128-BPM obsidian-indigo geometric sky
        let beat = ((self.t * (128.0 / 60.0) * std::f32::consts::PI).sin().abs()).powi(4);
        let sky_top = if self.mode == Mode::Ship {
            rgb(10, 18, 30)
        } else {
            rgb(13, 15, 24)
        };
        let sky_bot = lerp_rgb(rgb(20, 24, 38), rgb(28, 34, 52), beat * 0.4);
        canvas.clear_grad_v(sky_top, sky_bot);

        let ground_px = st.px_y(GROUND_Y) + sy_off;
        let ceil_px = st.px_y(CEIL_Y) + sy_off;

        // Subtle scrolling geometric grid + dark rhythm equalizer bars
        let grid_step = (16.0 * st.scale).round().max(10.0) as i32;
        let g_shift = (self.dist * 0.45 * st.w_px / self.world_w) as i32;
        let grid_col = lerp_rgb(rgb(22, 26, 40), rgb(34, 42, 64), beat * 0.5);
        let mut gx = -(g_shift.rem_euclid(grid_step));
        while gx < canvas.pw as i32 {
            canvas.fill_rect_px(gx, ceil_px, 1, (ground_px - ceil_px).max(1), grid_col);
            gx += grid_step;
        }
        let mut gy = ceil_px;
        while gy < ground_px {
            canvas.fill_rect_px(0, gy, canvas.pw as i32, 1, grid_col);
            gy += grid_step;
        }

        // Subtle dark equalizer bars rising from floor
        let eq_step = (9.0 * st.scale).round().max(6.0) as i32;
        let eq_col = rgb(24, 30, 46);
        let mut ex = 2;
        let mut idx = 0usize;
        while ex < canvas.pw as i32 - 2 {
            let phase = self.t * 4.5 + idx as f32 * 0.7;
            let eh = ((0.35 + 0.65 * phase.sin().abs()) * (14.0 * st.scale) * (0.75 + beat * 0.35)) as i32;
            canvas.fill_rect_px(ex, ground_px - eh, (eq_step - 2).max(2), eh, eq_col);
            ex += eq_step;
            idx += 1;
        }

        // Ceiling rail (prominent in Ship mode)
        canvas.fill_rect_px(0, st.top_px, canvas.pw as i32, (ceil_px - st.top_px).max(1), rgb(18, 22, 34));
        canvas.fill_rect_px(
            0,
            ceil_px,
            canvas.pw as i32,
            1,
            if self.mode == Mode::Ship {
                rgb(104, 218, 246)
            } else {
                rgb(46, 56, 76)
            },
        );

        // Floor deck
        let deck_h = (st.bot_px - ground_px).max(4);
        canvas.fill_rect_grad_v(0, ground_px, canvas.pw as i32, deck_h, rgb(28, 34, 52), rgb(14, 17, 26));
        canvas.fill_rect_px(0, ground_px, canvas.pw as i32, 2, rgb(246, 204, 96));

        // 2. Sector progress gauge centered cleanly along top rail
        let pct = ((self.dist / SECTOR_LEN) * 100.0).clamp(0.0, 100.0);
        let bar_w = (canvas.pw as i32 / 3).clamp(24, 90);
        let bar_x = (canvas.pw as i32 - bar_w) / 2;
        draw_bar_px(
            canvas,
            bar_x,
            st.top_px + 2,
            bar_w,
            2,
            pct / 100.0,
            rgb(104, 218, 246),
            rgb(246, 204, 96),
            rgb(26, 32, 46),
        );
        let prog_lbl = format!(
            "СЕКТОР {} · {}% · ПОПЫТКА #{}",
            self.sector, pct as i32, self.attempt
        );
        canvas.put_text_centered(
            0,
            canvas.w,
            ((st.top_px + 5) / 2) as usize,
            &prog_lbl,
            th.text,
            None,
            true,
        );

        // 3. Level Items: Blocks, Spikes, Orbs, Mode Portals
        for it in &self.items {
            let sx_w = PLAYER_X + (it.x - self.dist);
            if sx_w < -45.0 || sx_w > self.world_w + 25.0 {
                continue;
            }
            let x_px = st.px_x(sx_w) + sx_off;
            match it.kind {
                ItemKind::Block => {
                    let y_px = st.px_y(it.y) + sy_off;
                    let w_px = st.len_x(it.w);
                    let h_px = st.len_y(it.h);
                    canvas.fill_rect_px(x_px, y_px, w_px, h_px, rgb(28, 38, 56));
                    canvas.stroke_rect_px(x_px, y_px, w_px, h_px, rgb(96, 198, 232));
                    canvas.fill_rect_px(x_px + 1, y_px + 1, (w_px - 2).max(1), 1, rgb(236, 244, 252));
                }
                ItemKind::SpikeFloor => {
                    let sh = (9.0 * st.scale * 1.1).round() as i32;
                    let cy = st.px_y(it.y) + sy_off - sh / 2;
                    blit_sprite_centered(
                        canvas,
                        SPIKE_UP,
                        PAL_GD,
                        x_px,
                        cy,
                        st.scale * 1.1,
                        st.scale * 1.1,
                        false,
                        Some(OUTLINE_DARK),
                        None,
                    );
                }
                ItemKind::SpikeCeil => {
                    let sh = (9.0 * st.scale * 1.1).round() as i32;
                    let cy = st.px_y(it.y) + sy_off + sh / 2;
                    blit_sprite_centered(
                        canvas,
                        SPIKE_DOWN,
                        PAL_GD,
                        x_px,
                        cy,
                        st.scale * 1.1,
                        st.scale * 1.1,
                        false,
                        Some(OUTLINE_DARK),
                        None,
                    );
                }
                ItemKind::Orb => {
                    let cy = st.px_y(it.y) + sy_off;
                    let pulse_r = ((6.0 + (self.t * 6.0).sin() * 1.5) * st.scale).round() as i32;
                    let ring_col = if it.used {
                        rgb(84, 96, 118)
                    } else {
                        rgb(246, 204, 96)
                    };
                    canvas.stroke_circle_px(x_px, cy, pulse_r, ring_col);
                    if !it.used {
                        blit_sprite_centered(
                            canvas,
                            ORB_SPR,
                            PAL_GD,
                            x_px,
                            cy,
                            st.scale * 0.9,
                            st.scale * 0.9,
                            false,
                            Some(OUTLINE_DARK),
                            None,
                        );
                    }
                }
                ItemKind::PortalShip | ItemKind::PortalCube => {
                    let cy = st.px_y(it.y) + sy_off;
                    let ph = st.len_y(it.h);
                    let pw = (4.0 * st.scale).round().clamp(3.0, 10.0) as i32;
                    let col = if it.kind == ItemKind::PortalShip {
                        rgb(104, 218, 246)
                    } else {
                        rgb(246, 204, 96)
                    };
                    canvas.fill_rect_px(x_px - pw / 2 - 1, cy - ph / 2, pw + 2, ph, OUTLINE_DARK);
                    canvas.fill_rect_px(x_px - pw / 2, cy - ph / 2 + 1, pw, (ph - 2).max(2), scale_rgb(col, 0.35));
                    canvas.stroke_rect_px(x_px - pw / 2, cy - ph / 2 + 1, pw, (ph - 2).max(2), col);
                    let lbl = if it.kind == ItemKind::PortalShip {
                        "КОРАБЛЬ"
                    } else {
                        "КУБ"
                    };
                    let rr = ((cy - ph / 2 - 3).max(4) / 2) as usize;
                    let cc = (x_px - 4).clamp(1, canvas.w as i32 - 10) as usize;
                    canvas.put_pill(cc, rr, lbl, th.bg, col, true);
                }
            }
        }

        // 4. Geometric breadcrumb trail
        for td in &self.trail {
            let f = (td.ttl / 0.28).clamp(0.0, 1.0);
            let tx = st.px_x(td.x) + sx_off;
            let ty = st.px_y(td.y) + sy_off;
            let sz = ((2.2 * st.scale * f).round().max(1.0)) as i32;
            let col = if td.ship {
                lerp_rgb(rgb(36, 74, 102), rgb(104, 218, 246), f)
            } else {
                lerp_rgb(rgb(78, 62, 32), rgb(246, 204, 96), f)
            };
            canvas.fill_rect_px(tx - sz / 2, ty - sz / 2, sz, sz, col);
        }

        // 5. Large Crisp Cube / Ship Hero Sprite!
        let hx = st.px_x(PLAYER_X) + sx_off;
        let hy = st.px_y(self.py) + sy_off;
        draw_ground_shadow(canvas, hx, ground_px, (6.0 * st.scale) as i32);

        let blink_hide = self.invuln_t > 0.0 && ((self.t * 18.0) as i32 % 2 == 0);
        if !blink_hide {
            let flash = if self.hit_flash > 0.0 {
                Some(rgb(252, 248, 240))
            } else {
                None
            };
            match self.mode {
                Mode::Cube => {
                    let spr = if !self.on_ground && ((self.rot * 2.0) as i32 % 2 == 1) {
                        CUBE_F1
                    } else {
                        CUBE_F0
                    };
                    blit_sprite_centered(
                        canvas,
                        spr,
                        PAL_GD,
                        hx,
                        hy,
                        st.scale * 1.08,
                        st.scale * 1.08,
                        false,
                        Some(OUTLINE_DARK),
                        flash,
                    );
                }
                Mode::Ship => {
                    blit_sprite_centered(
                        canvas,
                        SHIP_SPR,
                        PAL_GD,
                        hx,
                        hy,
                        st.scale * 1.05,
                        st.scale * 1.05,
                        false,
                        Some(OUTLINE_DARK),
                        flash,
                    );
                }
            }
        }

        // 6. Particles & Popups
        self.particles.render(canvas, &st, sx_off, sy_off);
        self.popups.render(canvas);

        // 7. Top Stats & Action Buttons
        let mode_lbl = if self.mode == Mode::Cube {
            "КУБ"
        } else {
            "КОРАБЛЬ"
        };
        let stats = [
            ("ОЧКИ", fmt_num(self.score), th.gold),
            ("СЕКТОР", format!("{} ({}%)", self.sector, pct as i32), th.accent2),
            ("РЕЖИМ", mode_lbl.to_string(), if self.mode == Mode::Ship { rgb(104, 218, 246) } else { th.gold }),
            ("РЕКОРД", fmt_num(self.best), th.text),
        ];
        draw_top_stats(canvas, th, "GEOMETRY DASH", &stats, Some((self.hp, 3)));

        let btns = match self.phase {
            Phase::Start => vec![
                ActionBtn::primary("Space", "Начать ритм", th.good),
                ActionBtn::normal("?", "Правила", th.accent2),
            ],
            Phase::Playing => vec![
                ActionBtn::primary(
                    "Space / ↑",
                    if self.mode == Mode::Ship { "Тяга вверх" } else { "Прыжок / Орб" },
                    th.gold,
                ),
                ActionBtn::normal("R", "Быстрый рестарт", th.accent2),
                ActionBtn::normal("?", "Правила", th.muted),
            ],
            Phase::GameOver => vec![
                ActionBtn::primary("Space", "Ещё раз", th.good),
                ActionBtn::normal("Tab", "Другая игра", th.accent2),
            ],
        };
        draw_action_buttons(canvas, th, &btns);

        // 8. Overlays
        if self.phase == Phase::Start {
            let hero_top_row = ((hy - (8.0 * st.scale) as i32).max(6) / 2) as usize;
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
                "GEOMETRY DASH",
                "Прыгай по ритму, лови орбы и проходи порталы на 100%!",
                &[
                    ("▲ ШИПЫ", rgb(232, 84, 102), "Перепрыгивай вовремя [Space / ↑]"),
                    ("◎ ОРБ", rgb(246, 204, 96), "Жми [Space] рядом с орбом для рывка в воздухе!"),
                    ("║ ПОРТАЛ", rgb(104, 218, 246), "Меняет режим: Куб ⇄ Антиграв-корабль"),
                ],
                &[
                    ("Space / ↑", "Прыжок (Куб) или тяга вверх (Корабль)"),
                    ("R", "Мгновенный рестарт попытки"),
                    ("?", "Открыть правила"),
                ],
                self.t,
            );
        } else if self.phase == Phase::GameOver {
            let spot_px = self.death.spot.map(|(wx, wy)| (st.px_x(wx), st.px_y(wy)));
            let score_line = format!(
                "Сектор {} ({}%)  ·  Счёт: {}  ·  Рекорд: {}",
                self.sector,
                pct as i32,
                fmt_num(self.score),
                fmt_num(self.best)
            );
            draw_gameover_card(
                canvas,
                th,
                "ПОПЫТКА ЗАВЕРШЕНА",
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
                "ПРАВИЛА · GEOMETRY DASH",
                &[
                    "• У тебя 3 сердца (♥ ♥ ♥) и 1.4 сек неуязвимости после ошибки.",
                    "• [Space / ↑] — прыжок в режиме Куба и подъём тяги в режиме Корабля.",
                    "• На золотые блоки можно запрыгивать сверху, но нельзя врезаться в их бок.",
                    "• Золотые орбы в воздухе дают дополнительный отскок при нажатии [Space].",
                    "• Дойди до 100%, чтобы открыть следующий более быстрый сектор и вернуть +1 ♥!",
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

pub fn create_geometry_dash(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(GeometryDash::new(w, h))
}
