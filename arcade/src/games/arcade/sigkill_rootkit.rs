//! Game 7: SIGKILL // Rootkit (`create_sigkill`) — 32/64-Bit HD zoomed-out top-down
//! cyber-sector infiltration across lit server racks and glowing PCB circuit traces:
//! glide an articulated HD Hacker Avatar along fiber links, hack terminals & Exploit Modules,
//! stun patrolling HD Tracer Drones (with visible translucent vision cones!), evade the sweeping
//! WATCHDOG volumetric scanner cone, and capture the ROOT mainframe!

use crate::audio::{Sfx, SfxKind};
use crate::engine::builders::CardHud;
use crate::engine::canvas::PixelCanvas;
use crate::engine::hd::{draw_hd_drone, HD_OUTLINE};
use crate::engine::lighting::{MaterialRamp, PointLight, ShadowCaster, Vec2, Vec3};
use crate::engine::mesh3d::{mesh_box, mesh_drone, mesh_humanoid};
use crate::engine::scene::{
    AsciiScene, Camera3D, HudAlign, HudBox, HudText, WorldBackdrop, WorldCell,
};
use crate::engine::sprite::PopupManager;
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_here_marker, draw_start_card,
    draw_telegraph, draw_top_stats, fmt_num, ActionBtn,
};
use crate::engine::{rgb, scale_rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::arcade::{
    draw_bar_hd, draw_bottom_dock_3d, draw_dashed_line_hd, draw_gameover_overlay_3d,
    draw_help_overlay_3d, draw_start_overlay_3d, emit_glyph_3d, emit_line_3d, emit_ring_3d,
    emit_world_particles_3d, hp_hearts, shake_offset_hd, CamZoom, DeathInfo, Phase, Stage,
    WorldParticles,
};
use crate::i18n::{tr, Lang};
use crate::input::{HeldKeys, HitAction, HitRegion};
use crate::term::Key;

const NODE_NAMES: &[&str] = &[
    "GATE", "AUTH", "DNS-1", "API-2", "DB-0", "ENTRY", "SSH", "FW-1", "MOD", "ROOT", "LOG", "PRX",
    "VPN", "FW-2", "KRN",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum NodeKind {
    Entry,
    Neutral,
    Target,
    Firewall,
    Upgrade,
    Root,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExploitMod {
    Overclock, // faster glide & wider EMP stun
    BreachV2,  // 1-shot Firewalls & +50% hack points
    GhostNet,  // longer cloak & faster recharge
}

impl ExploitMod {
    fn label(self) -> &'static str {
        match self {
            ExploitMod::Overclock => "РАЗГОН-EMP",
            ExploitMod::BreachV2 => "ВЗЛОМ v2",
            ExploitMod::GhostNet => "ПРИЗРАК+",
        }
    }

    fn label_lang(self, lang: Lang) -> &'static str {
        match self {
            ExploitMod::Overclock => tr(lang, "РАЗГОН-EMP", "OVERCLOCK-EMP"),
            ExploitMod::BreachV2 => tr(lang, "ВЗЛОМ v2", "BREACH v2"),
            ExploitMod::GhostNet => tr(lang, "ПРИЗРАК+", "GHOSTNET+"),
        }
    }
}

struct NetNode {
    x: f32,
    y: f32,
    kind: NodeKind,
    label: &'static str,
    hp: i32,
    max_hp: i32,
    hacked: bool,
    neighbors: Vec<usize>,
}

struct TracerDrone {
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
    max_rad: f32,
}

pub struct SigkillRootkit {
    w: usize,
    h: usize,
    world_w: f32,
    theme: Theme,
    lang: Lang,
    zoom: CamZoom,
    rng: Rng,
    phase: Phase,
    show_help: bool,

    // Graph topology
    sector: i32,
    nodes: Vec<NetNode>,
    edges: Vec<(usize, usize)>,
    drones: Vec<TracerDrone>,

    // Player hacker avatar & exploit upgrades
    cur_node: usize,
    prev_node: usize,
    move_t: f32,
    held: HeldKeys,
    hp: i32,
    invuln_t: f32,
    hit_flash: f32,
    cloak_t: f32,
    cloak_cd: f32,
    pulse_cd: f32,
    exploit_mod: Option<ExploitMod>,
    exploit_lvl: i32,

    // Sweeping WATCHDOG volumetric scanner cone
    wd_angle: f32,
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
            lang: Lang::Ru,
            zoom: CamZoom::new(1.0),
            rng: Rng::from_time(),
            phase: Phase::Start,
            show_help: false,
            sector: 1,
            nodes: Vec::new(),
            edges: Vec::new(),
            drones: Vec::new(),
            cur_node: 5,
            prev_node: 5,
            move_t: 1.0,
            held: HeldKeys::default(),
            hp: 3,
            invuln_t: 0.0,
            hit_flash: 0.0,
            cloak_t: 0.0,
            cloak_cd: 0.0,
            pulse_cd: 0.0,
            exploit_mod: None,
            exploit_lvl: 1,
            wd_angle: 0.95,
            wd_dir: 1.0,
            wd_speed: 0.50,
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
        self.drones.clear();
        self.pulses.clear();

        // 5 columns × 3 rows = 15 zoomed-out cyber-sector server terminals!
        let cols = 5usize;
        let rows = 3usize;
        let x_left = self.world_w * 0.13;
        let x_right = self.world_w * 0.87;
        let y_top = 26.0;
        let y_bot = 83.0;

        for r in 0..rows {
            for c in 0..cols {
                let idx = r * cols + c;
                let fx = c as f32 / (cols - 1) as f32;
                let fy = r as f32 / (rows - 1) as f32;
                let jx = if c == 0 || c == cols - 1 {
                    0.0
                } else {
                    ((idx as f32 * 1.9 + sec as f32).sin()) * 5.5
                };
                let jy = ((idx as f32 * 2.3 + sec as f32).cos()) * 3.6;
                let x = x_left + fx * (x_right - x_left) + jx;
                let y = y_top + fy * (y_bot - y_top) + jy;

                let (kind, hp, hacked) = if idx == 5 {
                    (NodeKind::Entry, 0, true) // Left-middle safe spawn
                } else if idx == 9 {
                    (NodeKind::Root, 2, false) // Right-middle ROOT mainframe
                } else if idx == 8 {
                    (NodeKind::Upgrade, 1, false) // Hackable Exploit Module!
                } else if idx == 1 || idx == 3 || idx == 6 || idx == 11 || idx == 12 {
                    (NodeKind::Target, 1, false)
                } else if idx == 7 || (sec >= 2 && idx == 13) {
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
                    max_hp: hp,
                    hacked,
                    neighbors: Vec::new(),
                });
            }
        }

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

        self.cur_node = 5;
        self.prev_node = 5;
        self.move_t = 1.0;
        self.wd_angle = 0.85;
        self.wd_dir = 1.0;
        self.wd_speed = (0.46 + (sec - 1) as f32 * 0.09).min(0.92);

        // Spawn patrolling Tracer Drones far from ENTRY (node 5)
        let n_drones = (2 + (sec - 1).min(2)) as usize;
        let spawns = [9usize, 4, 14, 3];
        for k in 0..n_drones {
            let start = spawns[k % spawns.len()];
            let next = self.nodes[start].neighbors.first().copied().unwrap_or(start);
            self.drones.push(TracerDrone {
                from: start,
                to: next,
                prog: 0.20 * k as f32,
                speed: 0.52 + (sec - 1) as f32 * 0.08,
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
        self.exploit_mod = None;
        self.exploit_lvl = 1;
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
                let score = dot - len * 0.0015;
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
        let emp_rad = if self.exploit_mod == Some(ExploitMod::Overclock) {
            46.0
        } else {
            34.0
        };
        self.pulses.push(PulseRing {
            x: px,
            y: py,
            col: rgb(104, 224, 252),
            ttl: 0.36,
            max_ttl: 0.36,
            max_rad: emp_rad,
        });
        sfx.play(SfxKind::Laser);

        // 1. EMP-stun nearby Tracer Drones!
        let mut stunned = 0;
        let stun_dur = if self.exploit_mod == Some(ExploitMod::Overclock) { 3.6 } else { 2.7 };
        for h in &mut self.drones {
            let a = &self.nodes[h.from];
            let b = &self.nodes[h.to];
            let hx = a.x + (b.x - a.x) * h.prog;
            let hy = a.y + (b.y - a.y) * h.prog;
            if (hx - px).hypot(hy - py) < emp_rad && h.stun_t <= 0.0 {
                h.stun_t = stun_dur;
                stunned += 1;
            }
        }
        if stunned > 0 {
            self.score += 130 * stunned as i64;
            self.best = self.best.max(self.score);
            sfx.play(SfxKind::Deflect);
            self.push_popup_world(px, py - 12.0, "ДРОН ОГЛУШЁН! +130", self.theme.bg, rgb(104, 222, 248));
        }

        // 2. Hack current terminal node!
        let unlocked = self.root_unlocked();
        let idx = self.cur_node;
        let kind = self.nodes[idx].kind;
        let already = self.nodes[idx].hacked;
        let nx = self.nodes[idx].x;
        let ny = self.nodes[idx].y;
        if already {
            return;
        }
        let breach_dmg = if self.exploit_mod == Some(ExploitMod::BreachV2) { 2 } else { 1 };
        let pts_mult = if self.exploit_mod == Some(ExploitMod::BreachV2) { 3 } else { 2 };

        match kind {
            NodeKind::Target | NodeKind::Firewall => {
                self.nodes[idx].hp -= breach_dmg;
                if self.nodes[idx].hp <= 0 {
                    self.nodes[idx].hacked = true;
                    self.hacked_total += 1;
                    let base = if kind == NodeKind::Firewall { 240 } else { 160 };
                    let pts = (base * pts_mult) / 2;
                    self.score += pts;
                    self.best = self.best.max(self.score);
                    sfx.play(SfxKind::Coin);
                    self.particles.burst(&mut self.rng, nx, ny, 18, 60.0, rgb(98, 214, 152), rgb(246, 204, 96), 0.0);
                    if self.root_unlocked() {
                        self.push_popup_world(nx, ny - 12.0, "ВСЕ ЦЕЛИ ВЗЛОМАНЫ — ИДИ К ROOT!", self.theme.bg, rgb(186, 136, 238));
                    } else {
                        self.push_popup_world(nx, ny - 12.0, format!("ТЕРМИНАЛ ВЗЛОМАН! +{}", pts), self.theme.bg, self.theme.good);
                    }
                } else {
                    self.particles.burst(&mut self.rng, nx, ny, 10, 44.0, rgb(232, 138, 62), rgb(246, 204, 96), 0.0);
                    self.push_popup_world(nx, ny - 12.0, "ФАЙРВОЛ 50% — ЕЩЁ [Space]!", self.theme.bg, self.theme.warn);
                }
            }
            NodeKind::Upgrade => {
                self.nodes[idx].hacked = true;
                self.exploit_lvl += 1;
                let next_mod = match self.rng.range_usize(0, 3) {
                    0 => ExploitMod::Overclock,
                    1 => ExploitMod::BreachV2,
                    _ => ExploitMod::GhostNet,
                };
                self.exploit_mod = Some(next_mod);
                self.score += 220;
                self.best = self.best.max(self.score);
                sfx.play(SfxKind::Boost);
                self.particles.burst(&mut self.rng, nx, ny, 22, 66.0, rgb(104, 224, 252), rgb(212, 134, 252), 0.0);
                self.push_popup_world(
                    nx,
                    ny - 12.0,
                    format!("МОДУЛЬ: {}! +220", next_mod.label()),
                    self.theme.bg,
                    rgb(212, 134, 252),
                );
            }
            NodeKind::Root => {
                if !unlocked {
                    let rem = self.targets_remaining();
                    self.push_popup_world(nx, ny - 12.0, format!("ROOT ЗАКРЫТ! ЦЕЛЕЙ: {}", rem), self.theme.bg, self.theme.warn);
                } else {
                    self.nodes[idx].hp -= breach_dmg;
                    if self.nodes[idx].hp <= 0 {
                        self.sector += 1;
                        self.hacked_total += 1;
                        self.score += 650;
                        self.best = self.best.max(self.score);
                        self.hp = (self.hp + 1).min(3);
                        sfx.play(SfxKind::Win);
                        self.particles.burst(&mut self.rng, nx, ny, 38, 86.0, rgb(186, 136, 238), rgb(246, 204, 96), 0.0);
                        let ns = self.sector;
                        self.build_sector(ns);
                        self.push_popup_world(
                            self.world_w * 0.5,
                            24.0,
                            format!("ROOT ЗАХВАЧЕН! СЕКТОР {} · +650 · +1 ♥", ns),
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
                self.score += 50;
                self.best = self.best.max(self.score);
                self.push_popup_world(nx, ny - 10.0, "ПРОКСИ +50", self.theme.bg, self.theme.accent2);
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
        self.particles.burst(&mut self.rng, px, py, 22, 64.0, rgb(234, 82, 102), rgb(246, 204, 96), 0.0);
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

    /// Draws a translucent volumetric vision/scanner cone (`origin` + `angle` + `half_spread` + `len_y`) in HD space.
    fn draw_vision_cone_hd(
        &self,
        canvas: &mut PixelCanvas,
        ox: f32,
        oy: f32,
        ang: f32,
        half_spread: f32,
        len_hd_y: f32,
        col: Rgb,
        alpha: f32,
    ) {
        let rays = 9;
        for i in 0..rays {
            let f = (i as f32 / (rays - 1) as f32) * 2.0 - 1.0;
            let a = ang + f * half_spread;
            let ex = ox + a.cos() * len_hd_y * 2.0;
            let ey = oy + a.sin() * len_hd_y;
            let fall = alpha * (1.0 - f.abs() * 0.45);
            canvas.aa_line_hd(ox, oy, ex, ey, col, fall);
        }
        // Crisp cone rim edges
        let a_l = ang - half_spread;
        let a_r = ang + half_spread;
        let lx = ox + a_l.cos() * len_hd_y * 2.0;
        let ly = oy + a_l.sin() * len_hd_y;
        let rx = ox + a_r.cos() * len_hd_y * 2.0;
        let ry = oy + a_r.sin() * len_hd_y;
        canvas.aa_line_hd(ox, oy, lx, ly, col, (alpha * 1.4).min(0.85));
        canvas.aa_line_hd(ox, oy, rx, ry, col, (alpha * 1.4).min(0.85));
        canvas.aa_line_hd(lx, ly, rx, ry, col, (alpha * 0.9).min(0.55));
    }

    /// Renders a 32-bit HD top-down server terminal pad with status core & firewall arcs.
    fn draw_hd_terminal(&self, canvas: &mut PixelCanvas, n: &NetNode, hcx: f32, hcy: f32, s: f32, root_open: bool) {
        let sx = s * 2.0;
        let (hi, lo, core) = if n.hacked {
            (rgb(84, 214, 154), rgb(26, 78, 56), rgb(164, 250, 206))
        } else {
            match n.kind {
                NodeKind::Entry => (rgb(84, 214, 154), rgb(26, 78, 56), rgb(164, 250, 206)),
                NodeKind::Target => (rgb(248, 204, 86), rgb(134, 88, 26), rgb(255, 246, 186)),
                NodeKind::Firewall => (rgb(242, 134, 62), rgb(124, 48, 22), rgb(252, 92, 92)),
                NodeKind::Upgrade => (rgb(212, 134, 252), rgb(92, 42, 136), rgb(124, 236, 255)),
                NodeKind::Root => {
                    if root_open {
                        (rgb(252, 212, 92), rgb(124, 68, 178), rgb(255, 250, 224))
                    } else {
                        (rgb(176, 124, 236), rgb(64, 38, 102), rgb(224, 184, 255))
                    }
                }
                NodeKind::Neutral => (rgb(88, 108, 136), rgb(32, 40, 56), rgb(124, 156, 186)),
            }
        };

        canvas.radial_glow_hd(hcx as i32, hcy as i32, (sx * 0.85) as i32, (s * 0.85) as i32, hi, if n.kind == NodeKind::Root { 0.34 } else { 0.22 });

        // Octagonal beveled server chassis
        let oct = [
            (hcx - sx * 0.34, hcy - s * 0.56),
            (hcx + sx * 0.34, hcy - s * 0.56),
            (hcx + sx * 0.58, hcy - s * 0.28),
            (hcx + sx * 0.58, hcy + s * 0.28),
            (hcx + sx * 0.34, hcy + s * 0.56),
            (hcx - sx * 0.34, hcy + s * 0.56),
            (hcx - sx * 0.58, hcy + s * 0.28),
            (hcx - sx * 0.58, hcy - s * 0.28),
        ];
        canvas.fill_poly_grad_hd(&oct, rgb(42, 52, 70), rgb(18, 24, 36), Some(hi));

        // Inner Phong glowing terminal core
        canvas.fill_sphere_hd(hcx as i32, hcy as i32, (s * 0.30).max(2.0), hi, core, lo, Some(HD_OUTLINE));

        // Rotating firewall sentinel ring or unlocked ROOT halo + crisp HP pips
        if !n.hacked && n.kind == NodeKind::Firewall {
            let r = s * 0.72;
            canvas.stroke_ellipse_hd(hcx as i32, hcy as i32, (r * 2.0) as i32, r as i32, rgb(246, 128, 62));
        } else if n.kind == NodeKind::Root && root_open {
            let r = s * (0.78 + 0.14 * (self.t * 6.0).sin());
            canvas.stroke_ellipse_hd(hcx as i32, hcy as i32, (r * 2.0) as i32, r as i32, rgb(252, 214, 92));
        }
        if !n.hacked && n.max_hp > 1 {
            for p in 0..n.max_hp {
                let px = (hcx + (p as f32 - (n.max_hp - 1) as f32 * 0.5) * 6.0) as i32;
                let py = (hcy - s * 0.76) as i32;
                let col = if p < n.hp { hi } else { rgb(36, 44, 58) };
                canvas.fill_rect_hd(px - 2, py, 4, 2, col);
            }
        }
    }

    /// Renders the articulated 32-bit HD Hacker Rootkit Avatar (diamond cyber-spider + glowing core!).
    fn draw_hd_hacker(&self, canvas: &mut PixelCanvas, hcx: f32, hcy: f32, s: f32, flash: Option<Rgb>) {
        let sx = s * 2.0;
        let cloaked = self.cloak_t > 0.0;
        let hi = flash.unwrap_or(if cloaked { rgb(84, 178, 224) } else { rgb(118, 236, 255) });
        let lo = flash.unwrap_or(rgb(36, 98, 152));

        if cloaked {
            let cr = s * 0.85;
            canvas.radial_glow_hd(hcx as i32, hcy as i32, (cr * 2.2) as i32, (cr * 1.2) as i32, rgb(92, 214, 248), 0.26);
            canvas.stroke_ellipse_hd(hcx as i32, hcy as i32, (cr * 2.0) as i32, cr as i32, rgb(124, 232, 255));
        } else {
            canvas.radial_glow_hd(hcx as i32, hcy as i32, (sx * 0.72) as i32, (s * 0.65) as i32, hi, 0.34);
        }

        // 6 animated articulated cyber-legs
        for i in 0..3 {
            let a = (i as f32 - 1.0) * 0.62;
            let wig = (self.t * 11.0 + i as f32 * 2.0).sin() * 0.12;
            let ly = hcy + (a + wig) * s * 0.72;
            canvas.aa_line_hd(hcx - sx * 0.22, hcy, hcx - sx * 0.68, ly, hi, if cloaked { 0.55 } else { 0.95 });
            canvas.aa_line_hd(hcx + sx * 0.22, hcy, hcx + sx * 0.68, ly, hi, if cloaked { 0.55 } else { 0.95 });
        }

        // Faceted diamond hacker chassis + Phong optic core
        let body = [
            (hcx, hcy - s * 0.58),
            (hcx + sx * 0.42, hcy),
            (hcx, hcy + s * 0.58),
            (hcx - sx * 0.42, hcy),
        ];
        canvas.fill_poly_grad_hd(&body, hi, lo, Some(HD_OUTLINE));
        canvas.fill_sphere_hd(hcx as i32, hcy as i32, (s * 0.24).max(2.0), rgb(244, 252, 255), rgb(255, 255, 255), hi, Some(HD_OUTLINE));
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

    fn set_lang(&mut self, lang: Lang) {
        self.lang = lang;
    }

    fn set_held_keys(&mut self, held: HeldKeys) {
        self.held = held;
    }

    fn supports_ascii_3d(&self) -> bool {
        true
    }

    fn on_hit(&mut self, action: HitAction, sfx: &mut Sfx) {
        match action {
            HitAction::Key(k) => self.on_key(k, sfx),
            HitAction::Cell(idx, _) if self.phase == Phase::Playing => {
                let target = idx as usize;
                if target == self.cur_node {
                    self.exploit_pulse(sfx);
                } else if target < self.nodes.len()
                    && self.nodes[self.cur_node].neighbors.contains(&target)
                {
                    self.prev_node = self.cur_node;
                    self.cur_node = target;
                    self.move_t = 0.0;
                    sfx.play(SfxKind::Select);
                }
            }
            HitAction::Custom(1) => self.on_key(Key::Space, sfx),
            HitAction::Custom(2) => self.on_key(Key::Alt, sfx),
            HitAction::Custom(3) => match self.phase {
                Phase::Start => self.on_key(Key::Space, sfx),
                Phase::Playing => {
                    // Tactical hold / wait pulse: brief stealth breath
                    sfx.play(SfxKind::Select);
                }
                Phase::GameOver => self.on_key(Key::Restart, sfx),
            },
            HitAction::Custom(4) => self.on_key(Key::Restart, sfx),
            HitAction::Custom(20) => self.on_key(Key::Left, sfx),
            HitAction::Custom(21) => self.on_key(Key::Up, sfx),
            HitAction::Custom(22) => self.on_key(Key::Down, sfx),
            HitAction::Custom(23) => self.on_key(Key::Right, sfx),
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
                Key::Left => self.move_in_dir(-1.0, 0.0, sfx),
                Key::Right => self.move_in_dir(1.0, 0.0, sfx),
                Key::Up => self.move_in_dir(0.0, -1.0, sfx),
                Key::Down => self.move_in_dir(0.0, 1.0, sfx),
                Key::Space | Key::Enter | Key::Action => self.exploit_pulse(sfx),
                Key::Alt => {
                    if self.cloak_cd <= 0.0 && self.cloak_t <= 0.0 {
                        let ghost = self.exploit_mod == Some(ExploitMod::GhostNet);
                        self.cloak_t = if ghost { 3.8 } else { 2.8 };
                        self.cloak_cd = if ghost { 4.2 } else { 5.4 };
                        sfx.play(SfxKind::Slowmo);
                        let (px, py) = self.player_pos();
                        self.push_popup_world(px, py - 14.0, format!("МАСКИРОВКА {:.1}с!", self.cloak_t), self.theme.bg, rgb(104, 222, 248));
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
        self.zoom.step(dt);
        if self.show_help {
            return;
        }
        self.particles.step(dt);
        self.popups.step(dt);
        self.shake = (self.shake - dt * 3.8).max(0.0);

        // Animate WATCHDOG scanner cone even on Start preview!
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
        let glide_spd = if self.exploit_mod == Some(ExploitMod::Overclock) { 9.5 } else { 7.0 };
        self.move_t = (self.move_t + dt * glide_spd).min(1.0);
        // Continuous 8-way (including diagonal!) held-key chaining across fiber links
        if self.move_t >= 0.96 {
            let (mx, my) = self.held.move_vec();
            if mx.hypot(my) > 0.1 {
                self.move_in_dir(mx, my, sfx);
            }
        }

        for p in &mut self.pulses {
            p.ttl -= dt;
        }
        self.pulses.retain(|p| p.ttl > 0.0);

        let (px, py) = self.player_pos();

        // 1. Patrolling Tracer Drones along fiber links (with forward vision cone detection!)
        let mut hit_ev: Option<(&'static str, &'static str, (f32, f32))> = None;
        for h in &mut self.drones {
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
            let dx = px - hx;
            let dy = py - hy;
            let d = dx.hypot(dy);
            let dir_ang = (b.y - a.y).atan2(b.x - a.x);
            let p_ang = dy.atan2(dx);
            let mut adiff = (p_ang - dir_ang).rem_euclid(std::f32::consts::TAU);
            if adiff > std::f32::consts::PI {
                adiff = std::f32::consts::TAU - adiff;
            }
            let in_cone = self.cur_node != 5 && d < 24.0 && adiff < 0.34;
            if d < 9.5 || in_cone {
                hit_ev = Some((
                    "Замечен патрульным ICE-дроном",
                    "Оглушай дрона EMP-импульсом [Space] или обходи его конус под Маскировкой [X]!",
                    (hx, hy),
                ));
            }
        }

        // 2. Sweeping WATCHDOG volumetric scanner cone detection (node 5 ENTRY is safe!)
        if hit_ev.is_none() && self.cur_node != 5 {
            let wx = self.world_w * 0.5;
            let wy = 9.0;
            let ang_to_p = (py - wy).atan2(px - wx);
            let diff = (ang_to_p - self.wd_angle).abs();
            if diff < 0.08 {
                hit_ev = Some((
                    "Засвечен конусом сканера WATCHDOG",
                    "Уходи на соседний узел [WASD] или включи Маскировку [X], чтобы стать невидимым!",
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
        let (sx_hd, sy_hd) = shake_offset_hd(self.shake, self.t, st.scale);
        let hdw = canvas.hdw as i32;
        let stage_h = (st.bot_px - st.top_px).max(8);

        // 1. Zoomed-Out Top-Down Cyber-Sector Floor with Glowing PCB Circuit Traces & Lit Server Racks!
        canvas.fill_rect_grad_v_hd(0, st.top_px, hdw, stage_h, rgb(9, 13, 19), rgb(14, 21, 27));

        // Subtle glowing emerald/cyan PCB circuit traces across floor
        let gstep_x = (42.0 * st.scale).round().max(26.0) as i32;
        let gstep_y = (18.0 * st.scale).round().max(12.0) as i32;
        let trace_c = rgb(19, 32, 38);
        let mut gx = gstep_x;
        while gx < hdw - 14 {
            canvas.fill_rect_hd(gx, st.top_px, 1, stage_h, trace_c);
            gx += gstep_x;
        }
        let mut gy = st.top_px + gstep_y;
        while gy < st.bot_px {
            canvas.fill_rect_hd(14, gy, (hdw - 28).max(1), 1, trace_c);
            gy += gstep_y;
        }

        // Lit Server Racks lined neatly along left & right walls of the cyber-sector!
        let rack_w = (hdw as f32 * 0.042).clamp(10.0, 22.0) as i32;
        let rack_h = (st.h_px * 0.14).clamp(7.0, 16.0) as i32;
        let mut ry = st.top_px + 8;
        let mut r_idx = 0usize;
        while ry + rack_h < st.bot_px - 4 {
            for &rx in &[4i32, hdw - rack_w - 4] {
                canvas.fill_rect_grad_h_hd(rx, ry, rack_w, rack_h, rgb(32, 40, 54), rgb(16, 20, 28));
                canvas.stroke_rect_hd(rx, ry, rack_w, rack_h, rgb(48, 62, 82));
                // Blinking server rack status LEDs!
                for row in 0usize..3 {
                    let ly = ry + 2 + row as i32 * ((rack_h - 4) / 3).max(2);
                    let blink = (self.t * 3.5 + (r_idx * 7 + row * 5) as f32).sin() > -0.2;
                    let led_c = match (r_idx + row) % 3 {
                        0 => rgb(88, 224, 156),
                        1 => rgb(96, 214, 248),
                        _ => rgb(248, 198, 78),
                    };
                    if blink {
                        canvas.fill_rect_hd(rx + 2, ly, 2, 1, led_c);
                        canvas.fill_rect_hd(rx + rack_w - 5, ly, 2, 1, scale_rgb(led_c, 0.7));
                    }
                }
            }
            ry += rack_h + 4;
            r_idx += 1;
        }

        // 2. Sweeping WATCHDOG Tower & Volumetric Translucent Scanner Cone!
        let tower_wx = self.world_w * 0.5;
        let tower_wy = 9.0;
        let tx = st.hpx_x(tower_wx) + sx_hd;
        let ty = st.hpx_y(tower_wy) + sy_hd;
        let cone_len_y = st.h_px * 0.92;
        // Translucent red volumetric scanner cone!
        self.draw_vision_cone_hd(canvas, tx, ty, self.wd_angle, 0.085, cone_len_y, rgb(238, 72, 92), 0.34);
        // Dashed amber lead warning ray ahead of sweep direction
        let lead_ang = self.wd_angle + self.wd_dir * 0.14;
        draw_dashed_line_hd(
            canvas,
            tx,
            ty,
            tx + lead_ang.cos() * cone_len_y * 2.0,
            ty + lead_ang.sin() * cone_len_y,
            6.0,
            6.0,
            self.t * 36.0,
            rgb(248, 188, 72),
            0.78,
        );
        // Sharp crimson core laser ray
        canvas.aa_line_hd(
            tx,
            ty,
            tx + self.wd_angle.cos() * cone_len_y * 2.0,
            ty + self.wd_angle.sin() * cone_len_y,
            rgb(255, 118, 132),
            0.95,
        );
        // Watchdog armored sentry tower
        let ws = st.entity_size(0.11);
        let sentry = [
            (tx - ws * 1.4, ty - ws * 0.35),
            (tx + ws * 1.4, ty - ws * 0.35),
            (tx + ws * 1.0, ty + ws * 0.45),
            (tx - ws * 1.0, ty + ws * 0.45),
        ];
        canvas.fill_poly_grad_hd(&sentry, rgb(124, 138, 164), rgb(38, 46, 62), Some(HD_OUTLINE));
        canvas.fill_sphere_hd(tx as i32, ty as i32, (ws * 0.32).max(2.2), rgb(242, 72, 92), rgb(255, 232, 232), rgb(138, 28, 42), Some(HD_OUTLINE));

        // 3. Glowing Fiber Links between Network Nodes + Animated Data Packets
        for &(a, b) in &self.edges {
            let na = &self.nodes[a];
            let nb = &self.nodes[b];
            let x0 = st.hpx_x(na.x) + sx_hd;
            let y0 = st.hpx_y(na.y) + sy_hd;
            let x1 = st.hpx_x(nb.x) + sx_hd;
            let y1 = st.hpx_y(nb.y) + sy_hd;
            let active_link = na.hacked && nb.hacked;
            let col = if active_link { rgb(72, 198, 138) } else { rgb(44, 62, 86) };
            canvas.aa_line_hd(x0, y0, x1, y1, col, if active_link { 0.85 } else { 0.65 });
            if active_link {
                canvas.aa_line_hd(x0, y0 + 1.0, x1, y1 + 1.0, rgb(146, 246, 198), 0.38);
            }
            // Animated data packet cruising along fiber
            let pf = (self.t * 0.48 + (a * 7 + b * 3) as f32 * 0.17).fract();
            let px_d = (x0 + (x1 - x0) * pf) as i32;
            let py_d = (y0 + (y1 - y0) * pf) as i32;
            let pcol = if active_link { rgb(142, 250, 196) } else { rgb(104, 178, 224) };
            canvas.fill_rect_hd(px_d - 1, py_d, 3, 2, pcol);
        }

        // 4. EMP Exploit Pulse Shockwave Rings
        for p in &self.pulses {
            let frac = 1.0 - (p.ttl / p.max_ttl).clamp(0.0, 1.0);
            let rx = st.hlen_x(4.0 + frac * p.max_rad) as i32;
            let ry = st.hlen_y(4.0 + frac * p.max_rad * 0.75) as i32;
            canvas.stroke_ellipse_hd((st.hpx_x(p.x) + sx_hd) as i32, (st.hpx_y(p.y) + sy_hd) as i32, rx, ry, p.col);
        }

        // 5. 32-Bit HD Server Terminals & Labels
        let root_open = self.root_unlocked();
        let node_s = st.entity_size(0.115);
        for (idx, n) in self.nodes.iter().enumerate() {
            let nx = st.hpx_x(n.x) + sx_hd;
            let ny = st.hpx_y(n.y) + sy_hd;
            let s = if n.kind == NodeKind::Root { node_s * 1.25 } else { node_s };
            self.draw_hd_terminal(canvas, n, nx, ny, s, root_open);

            let lbl_r = (((ny + s * 0.72) as i32) / 2).clamp(2, canvas.h.saturating_sub(5) as i32) as usize;
            let lbl = if n.hacked && idx != 5 { "OK" } else { n.label };
            let lbl_c = st.cell_x(n.x).saturating_sub(lbl.chars().count() / 2);
            let lbl_col = if n.hacked {
                rgb(98, 214, 152)
            } else if n.kind == NodeKind::Root {
                if root_open { rgb(246, 204, 96) } else { rgb(186, 136, 238) }
            } else if n.kind == NodeKind::Upgrade {
                rgb(212, 134, 252)
            } else if n.kind == NodeKind::Target {
                rgb(246, 204, 96)
            } else if n.kind == NodeKind::Firewall {
                rgb(232, 138, 62)
            } else {
                th.muted
            };
            canvas.put_text(lbl_c, lbl_r, lbl, lbl_col, None, !n.hacked);
        }

        // 6. Patrolling HD Tracer Drones with Visible Translucent Directional Vision Cones!
        let drone_s = st.entity_size(0.115);
        for h in &self.drones {
            let a = &self.nodes[h.from];
            let b = &self.nodes[h.to];
            let hx = a.x + (b.x - a.x) * h.prog;
            let hy = a.y + (b.y - a.y) * h.prog;
            let x_hd = st.hpx_x(hx) + sx_hd;
            let y_hd = st.hpx_y(hy) + sy_hd;
            let dir_ang = (b.y - a.y).atan2(b.x - a.x);

            if h.stun_t <= 0.0 {
                // Visible translucent crimson scanner vision cone ahead of drone!
                self.draw_vision_cone_hd(canvas, x_hd, y_hd, dir_ang, 0.34, st.hlen_y(20.0), rgb(242, 86, 102), 0.30);
                draw_hd_drone(canvas, x_hd, y_hd, drone_s, self.t, rgb(246, 78, 96), None);
                draw_telegraph(canvas, th, st.cell_x(hx), st.cell_y(hy).saturating_sub(2), 0.8);
            } else {
                // EMP-stunned icy cyan drone + electric stun ring
                canvas.stroke_ellipse_hd(x_hd as i32, y_hd as i32, (drone_s * 1.6) as i32, (drone_s * 0.8) as i32, rgb(104, 226, 252));
                draw_hd_drone(canvas, x_hd, y_hd, drone_s, self.t, rgb(104, 224, 252), Some(rgb(104, 214, 246)));
            }
        }

        // 7. Articulated 32-Bit HD Hacker Avatar
        let (pwx, pwy) = self.player_pos();
        let px_hd = st.hpx_x(pwx) + sx_hd;
        let py_hd = st.hpx_y(pwy) + sy_hd;
        let hero_s = st.entity_size(0.125);
        let blink_hide = self.invuln_t > 0.0 && ((self.t * 18.0) as i32 % 2 == 0);
        if !blink_hide {
            let flash = if self.hit_flash > 0.0 { Some(rgb(252, 248, 240)) } else { None };
            self.draw_hd_hacker(canvas, px_hd, py_hd, hero_s, flash);
        }

        // Cloak bar cleanly in top-left corner of stage
        let cw = (hdw / 6).clamp(32, 104);
        let cloak_max = if self.exploit_mod == Some(ExploitMod::GhostNet) { 3.8 } else { 2.8 };
        let cd_max = if self.exploit_mod == Some(ExploitMod::GhostNet) { 4.2 } else { 5.4 };
        let cloak_frac = if self.cloak_t > 0.0 {
            self.cloak_t / cloak_max
        } else {
            1.0 - (self.cloak_cd / cd_max).clamp(0.0, 1.0)
        };
        draw_bar_hd(
            canvas,
            10,
            st.top_px + 2,
            cw,
            2,
            cloak_frac,
            rgb(76, 178, 224),
            if self.cloak_t > 0.0 { rgb(246, 204, 96) } else { rgb(104, 222, 248) },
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
            5,
            ((st.top_px + 5) / 2) as usize,
            &c_lbl,
            if self.cloak_t > 0.0 { th.gold } else { th.accent2 },
            None,
            self.cloak_t > 0.0,
        );

        // 8. HD Particles & Popups
        self.particles.render(canvas, &st, sx_hd, sy_hd);
        self.popups.render(canvas);

        // 9. Top Stats & Context Buttons
        let rem = self.targets_remaining();
        let goal_s = if rem == 0 {
            "ВЗЛОМАЙ ROOT!".to_string()
        } else {
            format!("ЦЕЛЕЙ: {}", rem)
        };
        let mod_s = self.exploit_mod.map(|m| m.label().to_string()).unwrap_or_else(|| format!("v{}", self.exploit_lvl));
        let stats = [
            ("ОЧКИ", fmt_num(self.score), th.gold),
            ("СЕКТОР", format!("{}", self.sector), th.accent2),
            ("ЭКСПЛОЙТ", mod_s, rgb(212, 134, 252)),
            ("ЗАДАЧА", goal_s, if rem == 0 { rgb(186, 136, 238) } else { th.gold }),
        ];
        draw_top_stats(canvas, th, "SIGKILL // ROOTKIT", &stats, Some((self.hp, 3)));

        let btns = match self.phase {
            Phase::Start => vec![
                ActionBtn::primary("Space", "Взлом сети", th.good),
                ActionBtn::normal("?", "Правила", th.accent2),
            ],
            Phase::Playing => vec![
                ActionBtn::primary("WASD / ←→↑↓", "Узел сети", th.accent2),
                ActionBtn::primary("Space / Enter", "Взлом / EMP", th.gold),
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
            let hero_top_row = ((py_hd - hero_s * 0.9).max(6.0) as usize) / 2;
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
                "Взломай терминалы, забери Модуль Эксплойта и захвати ROOT!",
                &[
                    ("▣ ЦЕЛИ / MOD", rgb(246, 204, 96), "Золотые узлы, Файрволы и фиолетовый MOD-апгрейд [Space]"),
                    ("◈ ROOT", rgb(186, 136, 238), "Открывается после целей — даёт +650 и +1 ♥!"),
                    ("◉ КОНУСЫ ICE", rgb(234, 82, 102), "Избегай конусов обзора дронов и луча WATCHDOG ([X] Невидимость)"),
                ],
                &[
                    ("WASD / ←→↑↓", "Перейти по кабелю на соседний терминал"),
                    ("Space / Enter", "Взломать узел + EMP-оглушение ближайших дронов"),
                    ("X / C", "Маскировка (невидимость для конусов и WATCHDOG)"),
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
                    "• Перемещайся по оптоволокну между 15 терминалами сектора с помощью [WASD / стрелок].",
                    "• [Space / Enter] взламывает узел и бьёт EMP-волной, оглушая патрульных ICE-дронов!",
                    "• Взломай фиолетовый узел MOD для апгрейда: Разгон-EMP, Взлом v2 (ваншот Файрволов) или Призрак+.",
                    "• Следи за красными конусами обзора дронов и сканером WATCHDOG — прячься под [X]!",
                    "• Когда все цели взломаны, захватывай ROOT справа (+650 очков и +1 ♥)!",
                ],
            );
        }
    }

    fn render_scene(&self, scene: &mut AsciiScene) {
        let th = self.theme;
        let lang = self.lang;
        scene.bg = rgb(8, 12, 18);

        let to_3d = |wx: f32, wy: f32, y: f32| -> Vec3 {
            let x3 = ((wx / self.world_w.max(1.0)) - 0.5) * 13.6;
            let z3 = ((wy - 54.0) / 80.0) * 9.2;
            Vec3::new(x3, y, z3)
        };
        let (pwx, pwy) = self.player_pos();
        let hero_pos = to_3d(pwx, pwy, 0.0);

        // 1. Isometric Stealth Server Courtyard Camera
        let mut cam = Camera3D::isometric();
        cam.yaw = 0.54;
        cam.pitch = 0.62;
        cam.unit_px = 42.0;
        cam.zoom = self.zoom.cur;
        cam.target_zoom = self.zoom.target;
        cam.target = Vec3::new(hero_pos.x * 0.22, 0.45, hero_pos.z * 0.20);
        if self.shake > 0.005 {
            cam.shake = Vec2::new(
                (self.t * 58.0).sin() * self.shake * 7.5,
                (self.t * 47.0).cos() * self.shake * 5.0,
            );
        }
        scene.camera = cam;

        // 2. Cyber-Security Nocturnal Lighting
        scene.light_rig.key_dir = Vec3::new(-0.62, 0.68, 0.40).normalize();
        scene.light_rig.key_color = rgb(168, 206, 224);
        scene.light_rig.key_intensity = 0.72;
        scene.light_rig.ambient_color = rgb(36, 54, 68);
        scene.light_rig.ambient_intensity = 0.26;
        scene.light_rig.shadow_tint = rgb(24, 34, 48);

        // Intruder subtle personal cyber-glow
        let h_light = if self.cloak_t > 0.0 { rgb(98, 226, 255) } else { rgb(92, 222, 178) };
        scene.add_light(PointLight {
            pos: hero_pos.add(Vec3::new(0.0, 1.1, 0.0)),
            color: h_light,
            radius: 4.5,
            intensity: 1.15,
        });
        scene.emit_world_glow(hero_pos.add(Vec3::new(0.0, 0.85, 0.0)), 1.35, h_light, 0.24);

        // 3. Cast Floor Shadows (Intruder & Patrolling Sentries)
        scene.add_shadow(ShadowCaster {
            pos: hero_pos,
            radius: 0.60,
            height: 1.65,
        });
        for h in &self.drones {
            let a = &self.nodes[h.from];
            let b = &self.nodes[h.to];
            let dp = to_3d(a.x + (b.x - a.x) * h.prog, a.y + (b.y - a.y) * h.prog, 0.0);
            scene.add_shadow(ShadowCaster {
                pos: dp,
                radius: 0.56,
                height: 1.5,
            });
        }

        // 4. Edge-to-Edge Isometric Cyber-Slate Floor & 3D Server Rack Perimeter Walls (`mesh_box`)
        scene.backdrop = Some(WorldBackdrop::FloorPlane {
            y: 0.0,
            base_col: rgb(62, 84, 102),
            accent_col: rgb(92, 134, 162),
            ramp: MaterialRamp::Stone,
            tile_size: 1.25,
        });

        let rack_positions = [
            (-5.8f32, -4.7f32),
            (-2.6, -4.7),
            (2.6, -4.7),
            (5.8, -4.7),
            (-7.3, -1.6),
            (-7.3, 1.8),
            (7.3, -1.6),
            (7.3, 1.8),
        ];
        for (ri, &(rx, rz)) in rack_positions.iter().enumerate() {
            let rack = mesh_box(1.1, 1.85, 0.85, 2, rgb(58, 72, 96), MaterialRamp::Metal, 0.10);
            scene.emit_mesh(&rack, Vec3::new(rx, 0.92, rz), 0.0, 1.0, 0.92, None);
            let blink = (self.t * 3.5 + ri as f32 * 1.9).sin() > -0.1;
            let led_c = match ri % 3 {
                0 => rgb(88, 224, 156),
                1 => rgb(96, 214, 248),
                _ => rgb(248, 198, 78),
            };
            if blink {
                emit_glyph_3d(scene, Vec3::new(rx, 1.45, rz + 0.45), b'*', led_c, 0.85, 255, 0.55, 0.18);
            }
        }

        // 5. WATCHDOG Armored Turret + Volumetric Red/Amber Vision Cone (`WorldCell`s + `PointLight`!)
        let wd_pos = to_3d(self.world_w * 0.5, 9.0, 0.0);
        let wd_box = mesh_box(1.15, 1.35, 0.95, 2, rgb(124, 138, 166), MaterialRamp::Metal, 0.14);
        scene.emit_mesh(&wd_box, wd_pos.add(Vec3::new(0.0, 0.68, 0.0)), 0.0, 1.0, 0.88, None);
        emit_glyph_3d(scene, wd_pos.add(Vec3::new(0.0, 1.45, 0.2)), b'@', rgb(248, 72, 94), 1.15, 255, 1.2, 0.36);

        // Volumetric sweeping WATCHDOG cone across floor
        let cone_mid = Vec3::new(
            wd_pos.x + self.wd_angle.cos() * 4.2,
            0.35,
            wd_pos.z + self.wd_angle.sin() * 4.2,
        );
        scene.add_light(PointLight {
            pos: cone_mid,
            color: rgb(246, 74, 94),
            radius: 5.2,
            intensity: 1.55,
        });
        scene.emit_world_glow(cone_mid, 2.2, rgb(242, 72, 92), 0.28);
        for step_r in 1..=9 {
            let dist = step_r as f32 * 0.92;
            for ray in -1..=1 {
                let a = self.wd_angle + ray as f32 * 0.075;
                let cx = wd_pos.x + a.cos() * dist;
                let cz = wd_pos.z + a.sin() * dist;
                let is_core = ray == 0;
                scene.emit_world_cell(WorldCell {
                    pos: Vec3::new(cx, 0.10, cz),
                    normal: Vec3::UP,
                    base_color: if is_core { rgb(252, 92, 112) } else { rgb(246, 172, 72) },
                    ramp: MaterialRamp::Emissive,
                    emissive: if is_core { 0.86 } else { 0.56 },
                    glyph_override: Some(if is_core { b'+' } else { b':' }),
                    scale_mul: 0.92,
                });
            }
        }

        // 6. Glowing Fiber Links + Cruising Data Packets
        for &(a, b) in &self.edges {
            let na = &self.nodes[a];
            let nb = &self.nodes[b];
            let p0 = to_3d(na.x, na.y, 0.08);
            let p1 = to_3d(nb.x, nb.y, 0.08);
            let active = na.hacked && nb.hacked;
            let col = if active { rgb(84, 218, 156) } else { rgb(58, 86, 118) };
            emit_line_3d(scene, p0, p1, 5, b'.', col, 0.70, if active { 220 } else { 155 });
            let pf = (self.t * 0.48 + (a * 7 + b * 3) as f32 * 0.17).fract();
            let dp = Vec3::new(p0.x + (p1.x - p0.x) * pf, 0.14, p0.z + (p1.z - p0.z) * pf);
            emit_glyph_3d(scene, dp, b'*', if active { rgb(146, 250, 198) } else { rgb(104, 186, 232) }, 0.72, 225, 0.0, 0.0);
        }

        // 7. 15 Glowing 3D Server Terminals + Clickable Neighbor HitRegions!
        let root_open = self.root_unlocked();
        for (idx, n) in self.nodes.iter().enumerate() {
            let np = to_3d(n.x, n.y, 0.0);
            let (col, ch) = if n.hacked {
                (rgb(88, 224, 162), b'+')
            } else {
                match n.kind {
                    NodeKind::Entry => (rgb(88, 224, 162), b'E'),
                    NodeKind::Target => (rgb(252, 208, 88), b'#'),
                    NodeKind::Firewall => (rgb(246, 134, 62), b'X'),
                    NodeKind::Upgrade => (rgb(212, 134, 252), b'*'),
                    NodeKind::Root => (if root_open { rgb(255, 222, 102) } else { rgb(186, 136, 238) }, b'@'),
                    NodeKind::Neutral => (rgb(96, 122, 152), b'o'),
                }
            };
            // Pedestal + glowing terminal beacon
            scene.emit_world_cell(WorldCell {
                pos: np.add(Vec3::new(0.0, 0.20, 0.0)),
                normal: Vec3::UP,
                base_color: col,
                ramp: MaterialRamp::Metal,
                emissive: 0.35,
                glyph_override: Some(b'='),
                scale_mul: 1.0,
            });
            emit_glyph_3d(
                scene,
                np.add(Vec3::new(0.0, 0.56, 0.0)),
                ch,
                col,
                if n.kind == NodeKind::Root { 1.32 } else { 1.05 },
                255,
                if n.kind == NodeKind::Root || (!n.hacked && n.kind == NodeKind::Target) { 1.0 } else { 0.55 },
                if n.kind == NodeKind::Root { 0.34 } else { 0.20 },
            );
            if n.kind == NodeKind::Root || (!n.hacked && n.kind == NodeKind::Upgrade) {
                scene.add_light(PointLight {
                    pos: np.add(Vec3::new(0.0, 0.85, 0.0)),
                    color: col,
                    radius: 3.6,
                    intensity: 1.25,
                });
            }
            if n.kind == NodeKind::Root && root_open {
                let rr = 0.72 + 0.14 * (self.t * 6.0).sin();
                emit_ring_3d(scene, np.add(Vec3::new(0.0, 0.18, 0.0)), rr, rr, 10, b'*', rgb(255, 226, 108), 0.85, 240);
            }
            // Register clickable hit region on current node & reachable neighbors!
            let clickable = idx == self.cur_node
                || (self.cur_node < self.nodes.len() && self.nodes[self.cur_node].neighbors.contains(&idx));
            if clickable && self.phase == Phase::Playing {
                let (sx, sy, _) = scene.camera.project(np.add(Vec3::new(0.0, 0.4, 0.0)), scene.view_w, scene.view_h);
                let nx = (sx / scene.view_w.max(1.0)).clamp(0.04, 0.96);
                let ny = (sy / scene.view_h.max(1.0)).clamp(0.10, 0.86);
                scene.push_hit(HitRegion {
                    x: (nx - 0.036).max(0.0),
                    y: (ny - 0.042).max(0.08),
                    w: 0.072,
                    h: 0.084,
                    action: HitAction::Cell(idx as i32, 0),
                    hover_label: Some(n.label.to_string()),
                });
            }
        }

        // 8. Patrolling Tracer Drones + Volumetric Red/Amber Vision Cones
        for (di, h) in self.drones.iter().enumerate() {
            let a = &self.nodes[h.from];
            let b = &self.nodes[h.to];
            let hx = a.x + (b.x - a.x) * h.prog;
            let hy = a.y + (b.y - a.y) * h.prog;
            let dp = to_3d(hx, hy, 0.0);
            let dir_ang = (b.y - a.y).atan2(b.x - a.x);
            if h.stun_t <= 0.0 {
                // Volumetric forward guard vision cone (`WorldCell`s + `PointLight`)
                let cone_c = Vec3::new(dp.x + dir_ang.cos() * 1.4, 0.3, dp.z + dir_ang.sin() * 1.4);
                if di < 3 {
                    scene.add_light(PointLight {
                        pos: cone_c,
                        color: rgb(246, 92, 82),
                        radius: 3.4,
                        intensity: 1.2,
                    });
                }
                scene.emit_world_glow(cone_c, 1.3, rgb(246, 86, 98), 0.24);
                for sr in 1..=4 {
                    let dist = sr as f32 * 0.56;
                    for spread in [-0.26f32, 0.0, 0.26] {
                        let a_ray = dir_ang + spread;
                        scene.emit_world_cell(WorldCell {
                            pos: Vec3::new(dp.x + a_ray.cos() * dist, 0.12, dp.z + a_ray.sin() * dist),
                            normal: Vec3::UP,
                            base_color: if spread == 0.0 { rgb(248, 86, 102) } else { rgb(246, 174, 72) },
                            ramp: MaterialRamp::Emissive,
                            emissive: 0.78,
                            glyph_override: Some(if spread == 0.0 { b'+' } else { b':' }),
                            scale_mul: 0.88,
                        });
                    }
                }
                let dm = mesh_drone(self.t + di as f32, rgb(146, 72, 92), rgb(252, 86, 102));
                scene.emit_mesh(&dm, dp.add(Vec3::new(0.0, 0.92, 0.0)), -dir_ang, 0.92, 0.84, None);
            } else {
                let dm = mesh_drone(self.t + di as f32, rgb(76, 148, 186), rgb(118, 238, 255));
                scene.emit_mesh(&dm, dp.add(Vec3::new(0.0, 0.85, 0.0)), self.t * 4.0, 0.88, 0.84, None);
                emit_ring_3d(scene, dp.add(Vec3::new(0.0, 0.85, 0.0)), 0.72, 0.72, 10, b'*', rgb(118, 238, 255), 0.84, 240);
            }
        }

        // 9. EMP Pulse Rings & Stealth `mesh_humanoid` Intruder
        for p in &self.pulses {
            let frac = 1.0 - (p.ttl / p.max_ttl.max(0.01)).clamp(0.0, 1.0);
            let pp = to_3d(p.x, p.y, 0.22);
            let r = 0.5 + frac * (p.max_rad / 16.0);
            emit_ring_3d(scene, pp, r, r * 0.85, 16, b'*', p.col, 0.90, ((1.0 - frac) * 240.0) as u8);
        }

        let blink_hide = self.invuln_t > 0.0 && ((self.t * 18.0) as i32 % 2 == 0);
        if !blink_hide {
            let cloaked = self.cloak_t > 0.0;
            let body_c = if self.hit_flash > 0.0 {
                rgb(255, 250, 240)
            } else if cloaked {
                rgb(86, 188, 232)
            } else {
                rgb(124, 236, 255)
            };
            let intr = mesh_humanoid(self.t * 1.1, body_c, rgb(244, 252, 255));
            scene.emit_mesh(&intr, hero_pos, 0.25, 0.84, 0.78, None);
            if cloaked {
                emit_ring_3d(scene, hero_pos.add(Vec3::new(0.0, 0.78, 0.0)), 0.78, 0.78, 12, b':', rgb(118, 236, 255), 0.82, 220);
            }
        }

        emit_world_particles_3d(&self.particles, scene, |wx, wy| to_3d(wx, wy, 0.45));

        // 10. Bilingual Top Bar + Cloak Gauge
        let rem = self.targets_remaining();
        let goal_s = if rem == 0 {
            tr(lang, "ВЗЛОМАЙ ROOT!", "HACK ROOT!").to_string()
        } else {
            format!("{}: {}", tr(lang, "Целей", "Targets"), rem)
        };
        let mod_s = self
            .exploit_mod
            .map(|m| m.label_lang(lang).to_string())
            .unwrap_or_else(|| format!("v{}", self.exploit_lvl));
        let top_left = format!("SIGKILL // ROOTKIT  {}", hp_hearts(self.hp, 3));
        let top_center = format!(
            "{}: {}  ·  {} {}  ·  {}  ·  {}",
            tr(lang, "Очки", "Score"),
            fmt_num(self.score),
            tr(lang, "Сектор", "Sector"),
            self.sector,
            mod_s,
            goal_s
        );
        let top_right = format!(
            "{} {}  ·  {}%",
            tr(lang, "Рекорд:", "Best:"),
            fmt_num(self.best),
            (self.zoom.cur * 100.0).round() as i32
        );
        CardHud::top_bar(scene, th, top_left, top_center, top_right);

        // Cloak recharge bar top-left
        let cloak_max = if self.exploit_mod == Some(ExploitMod::GhostNet) { 3.8 } else { 2.8 };
        let cd_max = if self.exploit_mod == Some(ExploitMod::GhostNet) { 4.2 } else { 5.4 };
        let cloak_frac = if self.cloak_t > 0.0 {
            (self.cloak_t / cloak_max).clamp(0.0, 1.0)
        } else {
            (1.0 - self.cloak_cd / cd_max).clamp(0.0, 1.0)
        };
        scene.hud_box(HudBox {
            x: 0.02,
            y: 0.088,
            w: 0.18,
            h: 0.016,
            bg: rgb(22, 28, 42),
            border: None,
            alpha: 0.90,
            radius: 3.0,
        });
        if cloak_frac > 0.01 {
            scene.hud_box(HudBox {
                x: 0.02,
                y: 0.088,
                w: 0.18 * cloak_frac,
                h: 0.016,
                bg: if self.cloak_t > 0.0 { th.gold } else { rgb(104, 222, 248) },
                border: None,
                alpha: 0.96,
                radius: 3.0,
            });
        }
        scene.hud_text(HudText {
            x: 0.21,
            y: 0.097,
            text: if self.cloak_t > 0.0 {
                format!("{} {:.1}s", tr(lang, "НЕВИДИМ", "CLOAKED"), self.cloak_t)
            } else if self.cloak_cd <= 0.05 {
                tr(lang, "МАСКИРОВКА [X] ГОТОВА", "CLOAK [X] READY").to_string()
            } else {
                format!("{} {:.1}s", tr(lang, "ЗАРЯДКА", "RECHARGE"), self.cloak_cd)
            },
            color: if self.cloak_t > 0.0 { th.gold } else { th.accent2 },
            size: 12.0,
            bold: true,
            align: HudAlign::Left,
        });

        // Bottom Dock + Clickable Hack/EMP, Cloak, Wait, D-Pad & Restart Buttons
        draw_bottom_dock_3d(scene, th);
        let by = 0.917;
        let bh = 0.056;
        scene.hud_button(
            0.022,
            by,
            0.20,
            bh,
            tr(lang, "✦ ВЗЛОМ / EMP [Space]", "✦ HACK / EMP [Space]"),
            HitAction::Custom(1),
            th.gold,
            true,
        );
        scene.hud_button(
            0.230,
            by,
            0.17,
            bh,
            if self.cloak_t > 0.0 {
                tr(lang, "◈ НЕВИДИМ!", "◈ CLOAKED!")
            } else {
                tr(lang, "◈ МАСКИР. [X]", "◈ CLOAK [X]")
            },
            HitAction::Custom(2),
            rgb(104, 222, 248),
            self.cloak_t > 0.0,
        );
        scene.hud_button(
            0.408,
            by,
            0.11,
            bh,
            tr(lang, "‖ ЖДАТЬ", "‖ WAIT"),
            HitAction::Custom(3),
            th.accent2,
            false,
        );
        scene.hud_button(0.528, by, 0.055, bh, "◀", HitAction::Custom(20), th.accent2, false);
        scene.hud_button(0.587, by, 0.055, bh, "▲", HitAction::Custom(21), th.accent2, false);
        scene.hud_button(0.646, by, 0.055, bh, "▼", HitAction::Custom(22), th.accent2, false);
        scene.hud_button(0.705, by, 0.055, bh, "▶", HitAction::Custom(23), th.accent2, false);
        scene.hud_button(
            0.770,
            by,
            0.135,
            bh,
            tr(lang, "↻ ЗАНОВО [R]", "↻ RESTART [R]"),
            HitAction::Custom(4),
            th.muted,
            false,
        );
        scene.hud_button(
            0.915,
            by,
            0.060,
            bh,
            "?",
            HitAction::Key(Key::Help),
            th.accent2,
            self.show_help,
        );

        // 11. Bilingual Start / GameOver / Help Overlays
        if self.phase == Phase::Start {
            let tips = [
                tr(
                    lang,
                    "[WASD / Клик по узлу] Скользи по сети  ·  [Space] Взлом и EMP-оглушение",
                    "[WASD / Click node] Glide network links  ·  [Space] Hack & EMP stun",
                ),
                tr(
                    lang,
                    "Избегай красных конусов дронов и WATCHDOG под Маскировкой [X] — захвати ROOT!",
                    "Dodge crimson drone cones & WATCHDOG with Cloak [X] — seize ROOT!",
                ),
            ];
            draw_start_overlay_3d(
                scene,
                th,
                lang,
                "SIGKILL // ROOTKIT",
                tr(
                    lang,
                    "Изометрический стелс-сервер — взломай цели, обходи сканеры и возьми ROOT!",
                    "Isometric stealth server hall — hack terminals, evade cones & breach ROOT!",
                ),
                &tips,
            );
        } else if self.phase == Phase::GameOver {
            let stats_line = format!(
                "{}: {}  ·  {}: {}  ·  {}: {}  ·  {}: {}",
                tr(lang, "Счёт", "Score"),
                fmt_num(self.score),
                tr(lang, "Сектор", "Sector"),
                self.sector,
                tr(lang, "Взломано", "Hacked"),
                self.hacked_total,
                tr(lang, "Рекорд", "Best"),
                fmt_num(self.best)
            );
            draw_gameover_overlay_3d(
                scene,
                th,
                lang,
                tr(lang, "СОЕДИНЕНИЕ РАЗОРВАНО", "CONNECTION SEVERED"),
                &self.death.cause,
                &self.death.tip,
                &stats_line,
            );
        }

        if self.show_help {
            let lines = [
                tr(
                    lang,
                    "• Перемещайся по оптоволокну между 15 терминалами [WASD / стрелки / клик по соседнему узлу].",
                    "• Glide along fiber links across 15 terminals [WASD / Arrows / click neighbor node].",
                ),
                tr(
                    lang,
                    "• [Space / Enter] взламывает текущий узел и бьёт EMP-импульсом по ближайшим дронам!",
                    "• [Space / Enter] hacks the current terminal and EMP-stuns nearby sentry drones!",
                ),
                tr(
                    lang,
                    "• Взломай фиолетовый MOD для апгрейда (Разгон-EMP / Взлом v2 / Призрак+).",
                    "• Hack the violet MOD node for an exploit upgrade (Overclock / Breach v2 / GhostNet+).",
                ),
                tr(
                    lang,
                    "• Избегай объёмных красных конусов дронов и WATCHDOG — жми [X] для Маскировки!",
                    "• Evade volumetric red drone cones & WATCHDOG — press [X] for stealth Cloak!",
                ),
                tr(
                    lang,
                    "• После взлома всех целей захвати ROOT справа (+650 и +1 ♥). [+/-] — зум камеры.",
                    "• Once all targets fall, capture ROOT on the right (+650 & +1 ♥). [+/-] — zoom.",
                ),
            ];
            draw_help_overlay_3d(
                scene,
                th,
                lang,
                tr(lang, "ПРАВИЛА · SIGKILL // ROOTKIT", "RULES · SIGKILL // ROOTKIT"),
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

pub fn create_sigkill(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(SigkillRootkit::new(w, h))
}
