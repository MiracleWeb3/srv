//! Game 7: SIGKILL // Rootkit (`create_sigkill`) — Tactical arcade cyber-infiltration
//! across a full-viewport glowing server network: jump between connected nodes,
//! hack targets & ROOT core with Exploit Pulse [Space], evade sweeping WATCHDOG laser
//! and ICE Hunter Daemons, and vanish with Stealth Cloak [X]!

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::sprite::{blit_sprite_centered, PopupManager, OUTLINE_DARK};
use crate::engine::ui::{
    draw_action_buttons, draw_bar_px, draw_gameover_card, draw_help_card, draw_here_marker,
    draw_start_card, draw_telegraph, draw_top_stats, fmt_num, ActionBtn,
};
use crate::engine::{rgb, scale_rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::arcade::{
    draw_dashed_line_px, shake_offset, DeathInfo, Phase, Stage, WorldParticles,
};
use crate::term::Key;

const PAL_CYBER: &[(char, Rgb)] = &[
    ('C', rgb(104, 222, 248)), // bright rootkit cyan
    ('W', rgb(244, 248, 252)), // crisp core white
    ('E', rgb(98, 214, 152)),  // hacked node mint emerald
    ('G', rgb(246, 204, 96)),  // target node gold
    ('O', rgb(232, 138, 62)),  // firewall amber
    ('R', rgb(234, 82, 102)),  // ICE / WATCHDOG crimson coral
    ('M', rgb(186, 136, 238)), // ROOT royal violet
    ('D', rgb(30, 38, 52)),    // dark server chassis
    ('S', rgb(72, 90, 114)),   // neutral node steel
];

// Crisp 11×11 Server Node templates (scaled dynamically to ~28×28 px on 270×65!)
const NODE_TARGET_SPR: &[&str] = &[
    "..GGGGGGG..",
    ".GDDDDDDDG.",
    "GDGGGGGGGDG",
    "GDGDDDDDGDG",
    "GDGDWWWDGDG",
    "GDGDWGWDGDG",
    "GDGDWWWDGDG",
    "GDGDDDDDGDG",
    "GDGGGGGGGDG",
    ".GDDDDDDDG.",
    "..GGGGGGG..",
];

const NODE_HACKED_SPR: &[&str] = &[
    "..EEEEEEE..",
    ".EDDDDDDDE.",
    "EDEEEEEEEDE",
    "EDEDDDDDEDE",
    "EDEDWWWDECE",
    "EDEDWEWDECE",
    "EDEDWWWDECE",
    "EDEDDDDDEDE",
    "EDEEEEEEEDE",
    ".EDDDDDDDE.",
    "..EEEEEEE..",
];

const NODE_NEUTRAL_SPR: &[&str] = &[
    "..SSSSSSS..",
    ".SDDDDDDDS.",
    "SDSSSSSSSDS",
    "SDSDDDDDSDS",
    "SDSDSSSCSDS",
    "SDSDSDSCSDS",
    "SDSDSSSCSDS",
    "SDSDDDDDSDS",
    "SDSSSSSSSDS",
    ".SDDDDDDDS.",
    "..SSSSSSS..",
];

const NODE_FIREWALL_SPR: &[&str] = &[
    "..OOOOOOO..",
    ".ODDDDDDDO.",
    "ODORRRRRODO",
    "ODORGGGORDO",
    "ODORGWGORDO",
    "ODORGGGORDO",
    "ODORRRRRODO",
    "ODODDDDDODO",
    "ODORRRRRODO",
    ".ODDDDDDDO.",
    "..OOOOOOO..",
];

const NODE_ROOT_SPR: &[&str] = &[
    "...MMMMM...",
    ".MMGGGGGGM.",
    "MGDDDDDDDGM",
    "MGDMMMMMDGM",
    "MGDMWWWMDGM",
    "MGDMWRWMDGM",
    "MGDMWWWMDGM",
    "MGDMMMMMDGM",
    "MGDDDDDDDGM",
    ".MMGGGGGGM.",
    "...MMMMM...",
];

// Rootkit cyber-spider/cursor avatar (11×11 -> ~30×30 px on 270×65!)
const ROOTKIT_SPR: &[&str] = &[
    "C....W....C",
    ".C..WWW..C.",
    "..CCWWWCC..",
    ".CCWCCCWCC.",
    "CCCWCWCWCCC",
    ".CCWCCCWCC.",
    "..CCWWWCC..",
    ".C..CCC..C.",
    "C...C.C...C",
];

// ICE Hunter Security Daemon (10×10 -> ~27×27 px on 270×65!)
const ICE_SPR: &[&str] = &[
    "R...RR...R",
    ".R.RRRR.R.",
    "..RRDDRR..",
    ".RRDGGDRR.",
    "RRDGWWGDRR",
    "RRDGWWGDRR",
    ".RRDGGDRR.",
    "..RRDDRR..",
    ".R.RRRR.R.",
    "R...RR...R",
];

const WATCHDOG_TOWER: &[&str] = &[
    "....RRRR....",
    "..RRDDDDDR..",
    ".RDDGGGGDDR.",
    "RDDGWWWWGDDR",
    ".RDDGGGGDDR.",
    "..SSDDDDSS..",
    "....SSSS....",
];

const NODE_NAMES: &[&str] = &[
    "ENTRY", "AUTH", "DNS-1", "API", "DB-0", "SSH", "LOG", "FW-1", "PROXY", "VPN", "KRN", "ROOT",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum NodeKind {
    Entry,
    Neutral,
    Target,
    Firewall,
    Root,
}

struct NetNode {
    x: f32,
    y: f32,
    kind: NodeKind,
    label: &'static str,
    hp: i32,
    hacked: bool,
    neighbors: Vec<usize>,
}

struct IceHunter {
    from: usize,
    to: usize,
    prog: f32,
    speed: f32,
    stun_t: f32,
}

struct PulseRing {
    x: f32,
    y: f32,
    col: Rgb,
    ttl: f32,
    max_ttl: f32,
}

pub struct SigkillRootkit {
    w: usize,
    h: usize,
    world_w: f32,
    theme: Theme,
    rng: Rng,
    phase: Phase,
    show_help: bool,

    // Graph topology
    sector: i32,
    nodes: Vec<NetNode>,
    edges: Vec<(usize, usize)>,
    hunters: Vec<IceHunter>,

    // Player rootkit state
    cur_node: usize,
    prev_node: usize,
    move_t: f32, // 0..1 smooth glide along cable
    hp: i32,
    invuln_t: f32,
    hit_flash: f32,
    cloak_t: f32,
    cloak_cd: f32,
    pulse_cd: f32,

    // Sweeping WATCHDOG scanner beam
    wd_angle: f32, // sweeps back & forth across bottom hemisphere (0.35..PI-0.35)
    wd_dir: f32,
    wd_speed: f32,

    // Progression
    t: f32,
    hacked_total: i32,
    score: i64,
    best: i64,
    ever_played: bool,
    hitstop: f32,
    shake: f32,

    pulses: Vec<PulseRing>,
    particles: WorldParticles,
    popups: PopupManager,
    death: DeathInfo,
}

impl SigkillRootkit {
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
            sector: 1,
            nodes: Vec::new(),
            edges: Vec::new(),
            hunters: Vec::new(),
            cur_node: 0,
            prev_node: 0,
            move_t: 1.0,
            hp: 3,
            invuln_t: 0.0,
            hit_flash: 0.0,
            cloak_t: 0.0,
            cloak_cd: 0.0,
            pulse_cd: 0.0,
            wd_angle: 0.95,
            wd_dir: 1.0,
            wd_speed: 0.52,
            t: 0.0,
            hacked_total: 0,
            score: 0,
            best: 0,
            ever_played: false,
            hitstop: 0.0,
            shake: 0.0,
            pulses: Vec::new(),
            particles: WorldParticles::new(),
            popups: PopupManager::new(),
            death: DeathInfo::none(),
        };
        g.build_sector(1);
        g
    }

    fn build_sector(&mut self, sec: i32) {
        self.nodes.clear();
        self.edges.clear();
        self.hunters.clear();
        self.pulses.clear();

        // 4 columns × 3 rows = 12 spacious scaled server nodes spanning 78% of viewport!
        let cols = 4usize;
        let rows = 3usize;
        let x_left = self.world_w * 0.14;
        let x_right = self.world_w * 0.86;
        let y_top = 27.0;
        let y_bot = 83.0;

        for r in 0..rows {
            for c in 0..cols {
                let idx = r * cols + c;
                let fx = c as f32 / (cols - 1) as f32;
                let fy = r as f32 / (rows - 1) as f32;
                let jx = if c == 0 || c == cols - 1 {
                    0.0
                } else {
                    ((idx as f32 * 1.9 + sec as f32).sin()) * 4.5
                };
                let jy = ((idx as f32 * 2.3 + sec as f32).cos()) * 3.8;
                let x = x_left + fx * (x_right - x_left) + jx;
                let y = y_top + fy * (y_bot - y_top) + jy;

                let (kind, hp, hacked) = if idx == 4 {
                    // Left-middle ENTRY node (safe player spawn!)
                    (NodeKind::Entry, 0, true)
                } else if idx == 7 {
                    // Right-middle ROOT core node!
                    (NodeKind::Root, 2, false)
                } else if idx == 1 || idx == 5 || idx == 9 || idx == 2 || idx == 10 {
                    (NodeKind::Target, 1, false)
                } else if (idx == 6 || (sec >= 2 && idx == 3)) && idx != 4 {
                    (NodeKind::Firewall, 2, false)
                } else {
                    (NodeKind::Neutral, 0, false)
                };

                self.nodes.push(NetNode {
                    x,
                    y,
                    kind,
                    label: NODE_NAMES[idx % NODE_NAMES.len()],
                    hp,
                    hacked,
                    neighbors: Vec::new(),
                });
            }
        }

        // Connect horizontal, vertical, and select cross links
        let mut add_edge = |a: usize, b: usize| {
            if a < self.nodes.len() && b < self.nodes.len() && !self.nodes[a].neighbors.contains(&b) {
                self.nodes[a].neighbors.push(b);
                self.nodes[b].neighbors.push(a);
                self.edges.push((a, b));
            }
        };
        for r in 0..rows {
            for c in 0..cols {
                let i = r * cols + c;
                if c + 1 < cols {
                    add_edge(i, i + 1);
                }
                if r + 1 < rows {
                    add_edge(i, i + cols);
                }
                if c + 1 < cols && r + 1 < rows && (r + c + sec as usize) % 2 == 0 {
                    add_edge(i, i + cols + 1);
                }
            }
        }

        self.cur_node = 4;
        self.prev_node = 4;
        self.move_t = 1.0;
        self.wd_angle = 0.85;
        self.wd_dir = 1.0;
        self.wd_speed = (0.48 + (sec - 1) as f32 * 0.10).min(0.95);

        // Spawn patrolling ICE Hunter Daemons far from ENTRY (node 4)
        let n_hunters = (1 + (sec - 1).min(2)) as usize;
        let spawns = [7usize, 3, 11];
        for k in 0..n_hunters {
            let start = spawns[k % spawns.len()];
            let next = self.nodes[start]
                .neighbors
                .first()
                .copied()
                .unwrap_or(start);
            self.hunters.push(IceHunter {
                from: start,
                to: next,
                prog: 0.25 * k as f32,
                speed: 0.56 + (sec - 1) as f32 * 0.08,
                stun_t: 0.0,
            });
        }
    }

    fn reset_run(&mut self) {
        self.phase = Phase::Playing;
        self.ever_played = true;
        self.show_help = false;
        self.sector = 1;
        self.hp = 3;
        self.invuln_t = 0.0;
        self.hit_flash = 0.0;
        self.cloak_t = 0.0;
        self.cloak_cd = 0.0;
        self.pulse_cd = 0.0;
        self.hacked_total = 0;
        self.score = 0;
        self.hitstop = 0.0;
        self.shake = 0.0;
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

    fn player_pos(&self) -> (f32, f32) {
        let a = &self.nodes[self.prev_node];
        let b = &self.nodes[self.cur_node];
        let t = self.move_t.clamp(0.0, 1.0);
        // Smoothstep glide
        let s = t * t * (3.0 - 2.0 * t);
        (a.x + (b.x - a.x) * s, a.y + (b.y - a.y) * s)
    }

    fn targets_remaining(&self) -> usize {
        self.nodes
            .iter()
            .filter(|n| matches!(n.kind, NodeKind::Target | NodeKind::Firewall) && !n.hacked)
            .count()
    }

    fn root_unlocked(&self) -> bool {
        self.targets_remaining() == 0
    }

    fn move_in_dir(&mut self, dx: f32, dy: f32, sfx: &mut Sfx) {
        let cur = &self.nodes[self.cur_node];
        let mut best: Option<(usize, f32)> = None;
        for &nb in &cur.neighbors {
            let n = &self.nodes[nb];
            let vx = n.x - cur.x;
            let vy = n.y - cur.y;
            let len = vx.hypot(vy).max(0.1);
            let dot = (vx / len) * dx + (vy / len) * dy;
            if dot > 0.35 {
                let score = dot - len * 0.002;
                if best.map(|(_, bs)| score > bs).unwrap_or(true) {
                    best = Some((nb, score));
                }
            }
        }
        if let Some((nb, _)) = best {
            self.prev_node = self.cur_node;
            self.cur_node = nb;
            self.move_t = 0.0;
            sfx.play(SfxKind::Select);
        }
    }

    fn exploit_pulse(&mut self, sfx: &mut Sfx) {
        if self.pulse_cd > 0.0 {
            return;
        }
        self.pulse_cd = 0.28;
        let (px, py) = self.player_pos();
        self.pulses.push(PulseRing {
            x: px,
            y: py,
            col: rgb(104, 222, 248),
            ttl: 0.34,
            max_ttl: 0.34,
        });
        sfx.play(SfxKind::Laser);

        // 1. Stun any nearby ICE Hunters!
        let mut stunned = 0;
        for h in &mut self.hunters {
            let a = &self.nodes[h.from];
            let b = &self.nodes[h.to];
            let hx = a.x + (b.x - a.x) * h.prog;
            let hy = a.y + (b.y - a.y) * h.prog;
            if (hx - px).hypot(hy - py) < 28.0 && h.stun_t <= 0.0 {
                h.stun_t = 2.6;
                stunned += 1;
            }
        }
        if stunned > 0 {
            self.score += 120 * stunned as i64;
            self.best = self.best.max(self.score);
            sfx.play(SfxKind::Deflect);
            self.push_popup_world(px, py - 12.0, "ICE ОГЛУШЁН! +120", self.theme.bg, rgb(104, 222, 248));
        }

        // 2. Hack current node!
        let unlocked = self.root_unlocked();
        let idx = self.cur_node;
        let kind = self.nodes[idx].kind;
        let already = self.nodes[idx].hacked;
        let nx = self.nodes[idx].x;
        let ny = self.nodes[idx].y;

        if already {
            return;
        }

        match kind {
            NodeKind::Target | NodeKind::Firewall => {
                self.nodes[idx].hp -= 1;
                if self.nodes[idx].hp <= 0 {
                    self.nodes[idx].hacked = true;
                    self.hacked_total += 1;
                    let pts = if kind == NodeKind::Firewall { 240 } else { 160 };
                    self.score += pts;
                    self.best = self.best.max(self.score);
                    sfx.play(SfxKind::Coin);
                    self.particles.burst(
                        &mut self.rng,
                        nx,
                        ny,
                        18,
                        56.0,
                        rgb(98, 214, 152),
                        rgb(246, 204, 96),
                        0.0,
                    );
                    if self.root_unlocked() {
                        self.push_popup_world(
                            nx,
                            ny - 12.0,
                            "ВСЕ УЗЛЫ ВЗЛОМАНЫ — ИДИ К ROOT!",
                            self.theme.bg,
                            rgb(186, 136, 238),
                        );
                    } else {
                        self.push_popup_world(
                            nx,
                            ny - 12.0,
                            format!("УЗЕЛ ВЗЛОМАН! +{}", pts),
                            self.theme.bg,
                            self.theme.good,
                        );
                    }
                } else {
                    self.particles.burst(
                        &mut self.rng,
                        nx,
                        ny,
                        10,
                        42.0,
                        rgb(232, 138, 62),
                        rgb(246, 204, 96),
                        0.0,
                    );
                    self.push_popup_world(nx, ny - 12.0, "ФАЙРВОЛ 50% — ЕЩЁ [Space]!", self.theme.bg, self.theme.warn);
                }
            }
            NodeKind::Root => {
                if !unlocked {
                    let rem = self.targets_remaining();
                    self.push_popup_world(
                        nx,
                        ny - 12.0,
                        format!("ROOT ЗАКРЫТ! ОСТАЛОСЬ ЦЕЛЕЙ: {}", rem),
                        self.theme.bg,
                        self.theme.warn,
                    );
                } else {
                    self.nodes[idx].hp -= 1;
                    if self.nodes[idx].hp <= 0 {
                        // Sector cleared!
                        self.sector += 1;
                        self.hacked_total += 1;
                        self.score += 600;
                        self.best = self.best.max(self.score);
                        self.hp = (self.hp + 1).min(3);
                        sfx.play(SfxKind::Win);
                        self.particles.burst(
                            &mut self.rng,
                            nx,
                            ny,
                            38,
                            82.0,
                            rgb(186, 136, 238),
                            rgb(246, 204, 96),
                            0.0,
                        );
                        let ns = self.sector;
                        self.build_sector(ns);
                        self.push_popup_world(
                            self.world_w * 0.5,
                            24.0,
                            format!("ROOT ЗАХВАЧЕН! СЕКТОР {} · +600 · +1 ♥", ns),
                            self.theme.bg,
                            self.theme.gold,
                        );
                    } else {
                        self.push_popup_world(nx, ny - 12.0, "ROOT 50% — ДОБЕЙ [Space]!", self.theme.bg, rgb(186, 136, 238));
                    }
                }
            }
            NodeKind::Neutral => {
                self.nodes[idx].hacked = true;
                self.score += 40;
                self.best = self.best.max(self.score);
                self.push_popup_world(nx, ny - 10.0, "ПРОКСИ +40", self.theme.bg, self.theme.accent2);
            }
            NodeKind::Entry => {}
        }
    }

    fn take_damage(&mut self, cause: &str, tip: &str, spot: (f32, f32), sfx: &mut Sfx) {
        if self.invuln_t > 0.0 || self.cloak_t > 0.0 || self.phase != Phase::Playing {
            return;
        }
        let (px, py) = self.player_pos();
        self.hp -= 1;
        self.invuln_t = 1.4;
        self.hit_flash = 0.16;
        self.hitstop = 0.055;
        self.shake = 1.0;
        self.particles.burst(
            &mut self.rng,
            px,
            py,
            22,
            58.0,
            rgb(234, 82, 102),
            rgb(246, 204, 96),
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
            self.push_popup_world(px, py - 14.0, "-1 ♥ ТРЕВОГА!", self.theme.bg, self.theme.bad);
        }
    }
}

impl Game for SigkillRootkit {
    fn title(&self) -> &str {
        "SIGKILL // Rootkit"
    }

    fn resize(&mut self, w: usize, h: usize) {
        let old_w = self.world_w.max(1.0);
        self.w = w.max(40);
        self.h = h.max(16);
        self.world_w = Stage::world_w_for(w, h);
        let ratio = self.world_w / old_w;
        for n in &mut self.nodes {
            n.x *= ratio;
        }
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
                Key::Left => self.move_in_dir(-1.0, 0.0, sfx),
                Key::Right => self.move_in_dir(1.0, 0.0, sfx),
                Key::Up => self.move_in_dir(0.0, -1.0, sfx),
                Key::Down => self.move_in_dir(0.0, 1.0, sfx),
                Key::Space | Key::Enter | Key::Action => self.exploit_pulse(sfx),
                Key::Alt => {
                    if self.cloak_cd <= 0.0 && self.cloak_t <= 0.0 {
                        self.cloak_t = 2.8;
                        self.cloak_cd = 5.4;
                        sfx.play(SfxKind::Slowmo);
                        let (px, py) = self.player_pos();
                        self.push_popup_world(px, py - 14.0, "МАСКИРОВКА 2.8с!", self.theme.bg, rgb(104, 222, 248));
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

        // Animate Watchdog sweep gently even on Start preview!
        self.wd_angle += self.wd_dir * self.wd_speed * dt * if self.phase == Phase::Start { 0.55 } else { 1.0 };
        if self.wd_angle > std::f32::consts::PI - 0.34 {
            self.wd_angle = std::f32::consts::PI - 0.34;
            self.wd_dir = -1.0;
        } else if self.wd_angle < 0.34 {
            self.wd_angle = 0.34;
            self.wd_dir = 1.0;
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
        self.cloak_t = (self.cloak_t - dt).max(0.0);
        self.cloak_cd = (self.cloak_cd - dt).max(0.0);
        self.pulse_cd = (self.pulse_cd - dt).max(0.0);
        self.move_t = (self.move_t + dt * 6.5).min(1.0);

        for p in &mut self.pulses {
            p.ttl -= dt;
        }
        self.pulses.retain(|p| p.ttl > 0.0);

        let (px, py) = self.player_pos();

        // 1. Update patrolling ICE Hunters along cables
        let mut hit_ev: Option<(&'static str, &'static str, (f32, f32))> = None;
        for h in &mut self.hunters {
            if h.stun_t > 0.0 {
                h.stun_t -= dt;
                continue;
            }
            h.prog += h.speed * dt;
            if h.prog >= 1.0 {
                h.prog = 0.0;
                h.from = h.to;
                let nbs = &self.nodes[h.from].neighbors;
                if !nbs.is_empty() {
                    // Pick neighbor tending loosely toward player (or random for fair evasion)
                    if self.rng.f32() < 0.55 {
                        let mut best_nb = nbs[0];
                        let mut best_d = 9999.0f32;
                        for &cand in nbs {
                            let d = (self.nodes[cand].x - px).hypot(self.nodes[cand].y - py);
                            if d < best_d {
                                best_d = d;
                                best_nb = cand;
                            }
                        }
                        h.to = best_nb;
                    } else {
                        h.to = nbs[self.rng.range_usize(0, nbs.len())];
                    }
                }
            }
            let a = &self.nodes[h.from];
            let b = &self.nodes[h.to];
            let hx = a.x + (b.x - a.x) * h.prog;
            let hy = a.y + (b.y - a.y) * h.prog;
            if (hx - px).hypot(hy - py) < 8.5 {
                hit_ev = Some((
                    "Перехват защитным демоном ICE",
                    "Оглушай ICE импульсом [Space] или включи Маскировку [X]!",
                    (hx, hy),
                ));
            }
        }

        // 2. Sweeping WATCHDOG beam detection (from top-center tower `(world_w * 0.5, 9.0)`)
        if hit_ev.is_none() && self.cur_node != 4 {
            let wx = self.world_w * 0.5;
            let wy = 9.0;
            let ang_to_p = (py - wy).atan2(px - wx);
            let diff = (ang_to_p - self.wd_angle).abs();
            if diff < 0.075 {
                hit_ev = Some((
                    "Засвечен красным лучом WATCHDOG",
                    "Уходи на соседний узел [WASD] или включи Маскировку [X], чтобы стать невидимым для луча!",
                    (px, py),
                ));
            }
        }

        if let Some((c, tip, spot)) = hit_ev {
            self.take_damage(c, tip, spot, sfx);
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let th = &self.theme;
        let st = Stage::from_canvas(canvas, self.world_w);
        let (sx_off, sy_off) = shake_offset(self.shake, self.t, st.scale);

        // 1. Calm deep obsidian-emerald server matrix backdrop
        canvas.clear_grad_v(rgb(11, 14, 19), rgb(15, 21, 25));
        let gstep = (20.0 * st.scale).round().max(12.0) as i32;
        let gcol = rgb(19, 26, 32);
        let mut gx = 0;
        while gx < canvas.pw as i32 {
            canvas.fill_rect_px(gx, st.top_px, 1, (st.bot_px - st.top_px).max(1), gcol);
            gx += gstep;
        }
        let mut gy = st.top_px;
        while gy < st.bot_px {
            canvas.fill_rect_px(0, gy, canvas.pw as i32, 1, gcol);
            gy += gstep;
        }

        // 2. Sweeping WATCHDOG Scanner Cone (dashed amber warning lead + sharp coral core ray!)
        let tower_wx = self.world_w * 0.5;
        let tower_wy = 9.5;
        let tx = st.px_x(tower_wx) + sx_off;
        let ty = st.px_y(tower_wy) + sy_off;
        let ray_len = 135.0;
        // Lead telegraph amber dashed warning ray ahead of sweep direction
        let lead_ang = self.wd_angle + self.wd_dir * 0.14;
        draw_dashed_line_px(
            canvas,
            tx,
            ty,
            st.px_x(tower_wx + lead_ang.cos() * ray_len) + sx_off,
            st.px_y(tower_wy + lead_ang.sin() * ray_len) + sy_off,
            3,
            4,
            (self.t * 20.0) as i32,
            rgb(236, 178, 72),
        );
        // Active WATCHDOG crimson scanner rays
        for &off in &[-0.045f32, 0.0, 0.045] {
            let a = self.wd_angle + off;
            let ex = st.px_x(tower_wx + a.cos() * ray_len) + sx_off;
            let ey = st.px_y(tower_wy + a.sin() * ray_len) + sy_off;
            let col = if off == 0.0 {
                rgb(238, 78, 98)
            } else {
                rgb(124, 38, 52)
            };
            canvas.thick_line_px(tx, ty, ex, ey, if off == 0.0 { 2 } else { 1 }, col);
        }
        // Watchdog tower sprite
        blit_sprite_centered(
            canvas,
            WATCHDOG_TOWER,
            PAL_CYBER,
            tx,
            ty,
            st.scale * 0.95,
            st.scale * 0.95,
            false,
            Some(OUTLINE_DARK),
            None,
        );

        // 3. Fiber Cable Links between Network Nodes + animated data packets
        for &(a, b) in &self.edges {
            let na = &self.nodes[a];
            let nb = &self.nodes[b];
            let x0 = st.px_x(na.x) + sx_off;
            let y0 = st.px_y(na.y) + sy_off;
            let x1 = st.px_x(nb.x) + sx_off;
            let y1 = st.px_y(nb.y) + sy_off;
            let active_link = na.hacked && nb.hacked;
            let col = if active_link {
                rgb(54, 124, 92)
            } else {
                rgb(36, 48, 64)
            };
            canvas.thick_line_px(x0, y0, x1, y1, if st.scale >= 2.0 { 2 } else { 1 }, col);

            // Calm animated packet dot cruising along cable
            let pf = (self.t * 0.45 + (a * 7 + b * 3) as f32 * 0.17).fract();
            let px = (x0 as f32 + (x1 - x0) as f32 * pf).round() as i32;
            let py = (y0 as f32 + (y1 - y0) as f32 * pf).round() as i32;
            canvas.set_px(px, py, if active_link { rgb(98, 214, 152) } else { rgb(82, 118, 146) });
        }

        // 4. Exploit Pulse Shockwave Rings
        for p in &self.pulses {
            let frac = 1.0 - (p.ttl / p.max_ttl).clamp(0.0, 1.0);
            let rad = ((6.0 + frac * 22.0) * st.scale).round() as i32;
            canvas.stroke_circle_px(st.px_x(p.x) + sx_off, st.px_y(p.y) + sy_off, rad, p.col);
        }

        // 5. Large Scaled Server Nodes with clear state badges & labels!
        let root_open = self.root_unlocked();
        for (idx, n) in self.nodes.iter().enumerate() {
            let nx = st.px_x(n.x) + sx_off;
            let ny = st.px_y(n.y) + sy_off;
            let spr = if n.hacked {
                NODE_HACKED_SPR
            } else {
                match n.kind {
                    NodeKind::Entry => NODE_HACKED_SPR,
                    NodeKind::Target => NODE_TARGET_SPR,
                    NodeKind::Firewall => NODE_FIREWALL_SPR,
                    NodeKind::Root => NODE_ROOT_SPR,
                    NodeKind::Neutral => NODE_NEUTRAL_SPR,
                }
            };
            let sc = if n.kind == NodeKind::Root {
                st.scale * 1.15
            } else {
                st.scale * 0.96
            };
            if n.kind == NodeKind::Root && root_open {
                let hr = ((8.5 + (self.t * 5.0).sin() * 1.4) * st.scale).round() as i32;
                canvas.stroke_circle_px(nx, ny, hr, rgb(246, 204, 96));
            }
            blit_sprite_centered(
                canvas,
                spr,
                PAL_CYBER,
                nx,
                ny,
                sc,
                sc,
                false,
                Some(OUTLINE_DARK),
                None,
            );
            // Node crisp code label right beneath node
            let lbl_r = ((ny + (6.5 * sc) as i32) / 2).clamp(2, canvas.h.saturating_sub(5) as i32) as usize;
            let lbl = if n.hacked && idx != 4 { "OK" } else { n.label };
            let lbl_c = st.cell_x(n.x).saturating_sub(lbl.chars().count() / 2);
            let lbl_col = if n.hacked {
                rgb(98, 214, 152)
            } else if n.kind == NodeKind::Root {
                if root_open { rgb(246, 204, 96) } else { rgb(186, 136, 238) }
            } else if n.kind == NodeKind::Target {
                rgb(246, 204, 96)
            } else if n.kind == NodeKind::Firewall {
                rgb(232, 138, 62)
            } else {
                th.muted
            };
            canvas.put_text(lbl_c, lbl_r, lbl, lbl_col, None, !n.hacked);
        }

        // 6. Patrolling ICE Hunter Daemons
        for h in &self.hunters {
            let a = &self.nodes[h.from];
            let b = &self.nodes[h.to];
            let hx = a.x + (b.x - a.x) * h.prog;
            let hy = a.y + (b.y - a.y) * h.prog;
            let x_px = st.px_x(hx) + sx_off;
            let y_px = st.px_y(hy) + sy_off;
            let flash = if h.stun_t > 0.0 {
                Some(rgb(104, 218, 246))
            } else {
                None
            };
            blit_sprite_centered(
                canvas,
                ICE_SPR,
                PAL_CYBER,
                x_px,
                y_px,
                st.scale * 0.96,
                st.scale * 0.96,
                false,
                Some(OUTLINE_DARK),
                flash,
            );
            if h.stun_t <= 0.0 {
                draw_telegraph(
                    canvas,
                    th,
                    st.cell_x(hx),
                    st.cell_y(hy).saturating_sub(2),
                    0.8,
                );
            }
        }

        // 7. Rootkit Player Avatar
        let (pwx, pwy) = self.player_pos();
        let px_i = st.px_x(pwx) + sx_off;
        let py_i = st.px_y(pwy) + sy_off;
        let blink_hide = self.invuln_t > 0.0 && ((self.t * 18.0) as i32 % 2 == 0);
        if !blink_hide {
            let cloak_tint = if self.cloak_t > 0.0 {
                let cr = (8.0 * st.scale).round() as i32;
                canvas.stroke_circle_px(px_i, py_i, cr, rgb(104, 222, 248));
                Some(scale_rgb(rgb(104, 222, 248), 0.72))
            } else if self.hit_flash > 0.0 {
                Some(rgb(252, 248, 240))
            } else {
                None
            };
            blit_sprite_centered(
                canvas,
                ROOTKIT_SPR,
                PAL_CYBER,
                px_i,
                py_i,
                st.scale * 1.05,
                st.scale * 1.05,
                false,
                Some(OUTLINE_DARK),
                cloak_tint,
            );
        }

        // Cloak bar cleanly in top-left corner of stage
        let cw = (20.0 * st.scale).round().clamp(14.0, 52.0) as i32;
        let cloak_frac = if self.cloak_t > 0.0 {
            self.cloak_t / 2.8
        } else {
            1.0 - (self.cloak_cd / 5.4).clamp(0.0, 1.0)
        };
        draw_bar_px(
            canvas,
            4,
            st.top_px + 2,
            cw,
            2,
            cloak_frac,
            rgb(76, 178, 224),
            if self.cloak_t > 0.0 {
                rgb(246, 204, 96)
            } else {
                rgb(104, 222, 248)
            },
            rgb(20, 26, 36),
        );
        let c_lbl = if self.cloak_t > 0.0 {
            format!("МАСКИРОВКА {:.1}с", self.cloak_t)
        } else if self.cloak_cd <= 0.05 {
            "МАСКИРОВКА [X] ГОТОВА".to_string()
        } else {
            format!("ПЕРЕЗАРЯДКА {:.1}с", self.cloak_cd)
        };
        canvas.put_text(
            4,
            ((st.top_px + 5) / 2) as usize,
            &c_lbl,
            if self.cloak_t > 0.0 { th.gold } else { th.accent2 },
            None,
            self.cloak_t > 0.0,
        );

        // 8. Particles & Popups
        self.particles.render(canvas, &st, sx_off, sy_off);
        self.popups.render(canvas);

        // 9. Top Stats & Context Buttons
        let rem = self.targets_remaining();
        let goal_s = if rem == 0 {
            "ВЗЛОМАЙ ROOT!".to_string()
        } else {
            format!("ЦЕЛЕЙ: {}", rem)
        };
        let stats = [
            ("ОЧКИ", fmt_num(self.score), th.gold),
            ("СЕКТОР", format!("{}", self.sector), th.accent2),
            ("ЗАДАЧА", goal_s, if rem == 0 { rgb(186, 136, 238) } else { th.gold }),
            ("РЕКОРД", fmt_num(self.best), th.text),
        ];
        draw_top_stats(canvas, th, "SIGKILL // ROOTKIT", &stats, Some((self.hp, 3)));

        let btns = match self.phase {
            Phase::Start => vec![
                ActionBtn::primary("Space", "Взлом сети", th.good),
                ActionBtn::normal("?", "Правила", th.accent2),
            ],
            Phase::Playing => vec![
                ActionBtn::primary("WASD / ←→↑↓", "Узел сети", th.accent2),
                ActionBtn::primary("Space / Enter", "Взлом / Импульс", th.gold),
                ActionBtn::normal(
                    "X",
                    if self.cloak_t > 0.0 {
                        "НЕВИДИМ!"
                    } else if self.cloak_cd <= 0.05 {
                        "Маскировка"
                    } else {
                        "Зарядка..."
                    },
                    rgb(104, 222, 248),
                ),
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
            let hero_top_row = ((py_i - (8.0 * st.scale) as i32).max(6) / 2) as usize;
            let pulse = 0.5 + 0.5 * (self.t * 4.5).sin();
            draw_here_marker(
                canvas,
                th,
                st.cell_x(pwx),
                hero_top_row.saturating_sub(2).max(2),
                "ТЫ ЗДЕСЬ",
                pulse,
            );
            draw_start_card(
                canvas,
                th,
                "SIGKILL // ROOTKIT",
                "Взломай все золотые узлы, открой ROOT и избегай сканера WATCHDOG!",
                &[
                    ("▣ ЦЕЛИ", rgb(246, 204, 96), "Золотые узлы и Файрволы — взламывай по [Space]"),
                    ("◈ ROOT", rgb(186, 136, 238), "Открывается после взлома целей — даёт +600 и +1 ♥!"),
                    ("◉ WATCHDOG", rgb(234, 82, 102), "Красный луч и ICE-дроны — прячься под [X] или уходи!"),
                ],
                &[
                    ("WASD / ←→↑↓", "Перейти на соседний узел по кабелю"),
                    ("Space / Enter", "Импульс взлома (ломает узлы и оглушает ICE!)"),
                    ("X / C", "Маскировка на 2.8с (невидимость от луча и ICE)"),
                    ("?", "Открыть правила"),
                ],
                self.t,
            );
        } else if self.phase == Phase::GameOver {
            let spot_px = self.death.spot.map(|(wx, wy)| (st.px_x(wx), st.px_y(wy)));
            let score_line = format!(
                "Счёт: {}  ·  Сектор: {}  ·  Взломано узлов: {}  ·  Рекорд: {}",
                fmt_num(self.score),
                self.sector,
                self.hacked_total,
                fmt_num(self.best)
            );
            draw_gameover_card(
                canvas,
                th,
                "СОЕДИНЕНИЕ РАЗОРВАНО",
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
                "ПРАВИЛА · SIGKILL // ROOTKIT",
                &[
                    "• Перемещайся по кабелям между узлами сети с помощью [WASD / стрелок].",
                    "• Нажми [Space / Enter] на золотом узле для взлома (оранжевый Файрвол требует 2 удара).",
                    "• Когда все целевые узлы взломаны, открывается фиолетовый ROOT справа — захвати его!",
                    "• [Space] также оглушает ближайших красных ICE-дронов на 2.6 сек (+120 очков).",
                    "• Если к тебе приближается луч WATCHDOG — перепрыгни на другой узел или жми [X] Маскировка!",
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

pub fn create_sigkill(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(SigkillRootkit::new(w, h))
}
