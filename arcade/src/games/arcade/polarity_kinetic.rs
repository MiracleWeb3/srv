//! Game 6: Polarity Kinetic (`create_typerunner`) — 32/64-Bit HD zoomed-out twin-polarity
//! hyper-rail shooter with Ice-Cyan & Solar-Amber polarity aura domes, matching polarity laser
//! gates, HD Polarity Drones & Cruisers, phase-shift combo bursts, Overdrive Beam, and Polarity Core Boss!

use crate::audio::{Sfx, SfxKind};
use crate::engine::builders::CardHud;
use crate::engine::canvas::PixelCanvas;
use crate::engine::hd::{draw_hd_drone, draw_hd_starfighter, HD_OUTLINE};
use crate::engine::lighting::{MaterialRamp, PointLight, Vec2, Vec3};
use crate::engine::mesh3d::{mesh_drone, mesh_sphere, mesh_starfighter};
use crate::engine::scene::{AsciiScene, Camera3D, HudAlign, HudBox, HudText, WorldCell};
use crate::engine::sprite::PopupManager;
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_here_marker, draw_start_card,
    draw_top_stats, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::arcade::{
    draw_bar_hd, draw_bottom_dock_3d, draw_gameover_overlay_3d, draw_help_overlay_3d,
    draw_start_overlay_3d, emit_glyph_3d, emit_line_3d, emit_ring_3d, emit_world_particles_3d,
    hp_hearts, shake_offset_hd, CamZoom, DeathInfo, Phase, Stage, WorldParticles,
};
use crate::i18n::{tr, Lang};
use crate::input::{HeldKeys, HitAction, HitRegion};
use crate::term::Key;

const CYAN_MAIN: Rgb = rgb(88, 224, 252);
const CYAN_CORE: Rgb = rgb(238, 252, 255);
const CYAN_DARK: Rgb = rgb(38, 108, 158);

const AMBER_MAIN: Rgb = rgb(252, 168, 68);
const AMBER_CORE: Rgb = rgb(255, 248, 218);
const AMBER_DARK: Rgb = rgb(154, 78, 28);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Polarity {
    Cyan,
    Amber,
}

impl Polarity {
    fn flip(self) -> Self {
        match self {
            Polarity::Cyan => Polarity::Amber,
            Polarity::Amber => Polarity::Cyan,
        }
    }
    fn main_rgb(self) -> Rgb {
        match self {
            Polarity::Cyan => CYAN_MAIN,
            Polarity::Amber => AMBER_MAIN,
        }
    }
    fn core_rgb(self) -> Rgb {
        match self {
            Polarity::Cyan => CYAN_CORE,
            Polarity::Amber => AMBER_CORE,
        }
    }
    fn dark_rgb(self) -> Rgb {
        match self {
            Polarity::Cyan => CYAN_DARK,
            Polarity::Amber => AMBER_DARK,
        }
    }
    fn label_ru(self) -> &'static str {
        match self {
            Polarity::Cyan => "ЛЁД-ЦИАН",
            Polarity::Amber => "ЯНТАРЬ",
        }
    }
    fn label_lang(self, lang: Lang) -> &'static str {
        match self {
            Polarity::Cyan => tr(lang, "ЛЁД-ЦИАН", "ICE-CYAN"),
            Polarity::Amber => tr(lang, "ЯНТАРЬ", "SOLAR-AMBER"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EnemyKind {
    Drone,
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

struct PolarityGate {
    pol: Polarity,
    x0: f32,
    x1: f32,
    y: f32,
    vy: f32,
    absorbed: bool,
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
    big: bool,
}

pub struct PolarityKinetic {
    w: usize,
    h: usize,
    world_w: f32,
    theme: Theme,
    lang: Lang,
    zoom: CamZoom,
    rng: Rng,
    phase: Phase,
    show_help: bool,

    // Player
    px: f32,
    py: f32,
    vx: f32,
    vy: f32,
    held: HeldKeys,
    pol: Polarity,
    phase_window_t: f32, // recent polarity flip window for Phase-Shift Combo Burst!
    absorb_pulse: f32,
    hp: i32,
    invuln_t: f32,
    hit_flash: f32,
    fire_cd: f32,
    energy: f32, // 0..100 from absorbed bullets & gates
    beam_t: f32,
    absorbed: i32,

    // Chain multiplier (3-of-a-kind color chain!)
    last_kill_pol: Option<Polarity>,
    chain_count: i32,
    chain_mult: i32,

    // World
    t: f32,
    wave: i32,
    wave_kills: i32,
    spawn_cd: f32,
    gate_cd: f32,
    score: i64,
    best: i64,
    ever_played: bool,
    hitstop: f32,
    shake: f32,

    enemies: Vec<Enemy>,
    gates: Vec<PolarityGate>,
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
            lang: Lang::Ru,
            zoom: CamZoom::new(1.0),
            rng: Rng::from_time(),
            phase: Phase::Start,
            show_help: false,
            px: world_w * 0.5,
            py: 81.0,
            vx: 0.0,
            vy: 0.0,
            held: HeldKeys::default(),
            pol: Polarity::Cyan,
            phase_window_t: 0.0,
            absorb_pulse: 0.0,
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
            gate_cd: 4.5,
            score: 0,
            best: 0,
            ever_played: false,
            hitstop: 0.0,
            shake: 0.0,
            enemies: Vec::new(),
            gates: Vec::new(),
            pshots: Vec::new(),
            ebullets: Vec::new(),
            boss: CoreBoss {
                active: false,
                pol: Polarity::Amber,
                x: world_w * 0.5,
                y: -16.0,
                vx: 26.0,
                hp: 44,
                max_hp: 44,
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
        self.gates.clear();
        self.pshots.clear();
        self.ebullets.clear();
        self.rings.clear();
        self.particles.clear();
        self.popups.clear();

        let w = self.world_w;
        self.px = w * 0.5;
        self.py = 81.0;
        self.pol = Polarity::Cyan;

        // Visible alternating Ice-Cyan & Solar-Amber drones/cruisers + scenic laser gate!
        for i in 0..4 {
            let pol = if i % 2 == 0 {
                Polarity::Cyan
            } else {
                Polarity::Amber
            };
            let ex = w * (0.18 + i as f32 * 0.21);
            self.enemies.push(Enemy {
                kind: if i == 1 || i == 2 {
                    EnemyKind::Cruiser
                } else {
                    EnemyKind::Drone
                },
                pol,
                x: ex,
                y: 17.0 + (i % 2) as f32 * 7.0,
                base_x: ex,
                vy: 8.5,
                phase: i as f32 * 1.2,
                hp: 4,
                fire_cd: 1.0 + i as f32 * 0.28,
                flash: 0.0,
                alive: true,
            });
        }
        // Scenic Polarity Gate across mid-upper rail
        self.gates.push(PolarityGate {
            pol: Polarity::Cyan,
            x0: w * 0.26,
            x1: w * 0.48,
            y: 36.0,
            vy: 15.0,
            absorbed: false,
            alive: true,
        });
        self.gates.push(PolarityGate {
            pol: Polarity::Amber,
            x0: w * 0.54,
            x1: w * 0.76,
            y: 36.0,
            vy: 15.0,
            absorbed: false,
            alive: true,
        });
        for i in 0..6 {
            let pol = if i % 2 == 0 {
                Polarity::Cyan
            } else {
                Polarity::Amber
            };
            self.ebullets.push(EBullet {
                pol,
                x: w * (0.16 + i as f32 * 0.135),
                y: 44.0 + (i % 2) as f32 * 4.0,
                vx: 0.0,
                vy: 26.0,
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
        self.phase_window_t = 0.0;
        self.absorb_pulse = 0.0;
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
        self.gate_cd = 4.2;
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
        self.phase_window_t = 0.28;
        sfx.play(SfxKind::Deflect);
        self.rings.push(FlipRing {
            x: self.px,
            y: self.py,
            col: self.pol.main_rgb(),
            ttl: 0.26,
            max_ttl: 0.26,
            big: false,
        });
    }

    fn trigger_super_beam(&mut self, sfx: &mut Sfx) {
        if self.energy < 50.0 || self.beam_t > 0.0 {
            return;
        }
        let dur = 0.95 + (self.energy / 100.0) * 0.80;
        self.energy = 0.0;
        self.beam_t = dur;
        self.shake = 0.85;
        sfx.play(SfxKind::Boost);
        self.push_popup_world(
            self.px,
            self.py - 18.0,
            "ОВЕРДРАЙВ-ЛУЧ!",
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
                let bonus = 240 * self.chain_mult as i64;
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
        let hp = 44 + (self.wave - 1) * 18;
        self.boss = CoreBoss {
            active: true,
            pol: Polarity::Amber,
            x: self.world_w * 0.5,
            y: -14.0,
            vx: 26.0 + self.wave as f32 * 3.0,
            hp,
            max_hp: hp,
            spin: 0.0,
            fire_cd: 0.72,
            flip_cd: 5.2,
            flash: 0.0,
        };
        self.push_popup_world(
            self.world_w * 0.5,
            24.0,
            format!("⚠ ПОЛЯРНОЕ ЯДРО · ВОЛНА {}!", self.wave),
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
        self.particles.burst(&mut self.rng, self.px, self.py, 22, 64.0, AMBER_MAIN, rgb(246, 206, 102), 0.0);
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

    /// Renders a 32-bit HD beveled Polarity Cruiser in Ice-Cyan or Solar-Amber.
    fn draw_hd_cruiser(&self, canvas: &mut PixelCanvas, e: &Enemy, hcx: f32, hcy: f32, s: f32) {
        let sx = s * 2.0;
        let flash = if e.flash > 0.0 { Some(rgb(255, 250, 240)) } else { None };
        let hi = flash.unwrap_or(e.pol.main_rgb());
        let lo = flash.unwrap_or(e.pol.dark_rgb());
        let core = flash.unwrap_or(e.pol.core_rgb());

        canvas.radial_glow_hd(hcx as i32, hcy as i32, (sx * 0.75) as i32, (s * 0.65) as i32, hi, 0.25);
        let hull = [
            (hcx, hcy + s * 0.56),
            (hcx + sx * 0.64, hcy + s * 0.04),
            (hcx + sx * 0.42, hcy - s * 0.46),
            (hcx - sx * 0.42, hcy - s * 0.46),
            (hcx - sx * 0.64, hcy + s * 0.04),
        ];
        canvas.fill_poly_grad_hd(&hull, hi, lo, Some(HD_OUTLINE));
        canvas.fill_sphere_hd(hcx as i32, hcy as i32, (s * 0.22).max(2.0), core, rgb(255, 255, 255), hi, Some(HD_OUTLINE));
    }

    /// Renders the spinning 64-bit Polarity Core Boss with rotating dual-ring armor petals!
    fn draw_hd_core_boss(&self, canvas: &mut PixelCanvas, hcx: f32, hcy: f32, s: f32) {
        let sx = s * 2.0;
        let flash = if self.boss.flash > 0.0 { Some(rgb(255, 252, 245)) } else { None };
        let hi = flash.unwrap_or(self.boss.pol.main_rgb());
        let lo = flash.unwrap_or(self.boss.pol.dark_rgb());
        let core = flash.unwrap_or(self.boss.pol.core_rgb());

        canvas.radial_glow_hd(hcx as i32, hcy as i32, (sx * 1.15) as i32, (s * 0.95) as i32, hi, 0.36);

        // 6 rotating armored hexagonal petals
        for i in 0..6 {
            let a = self.boss.spin + (i as f32 / 6.0) * std::f32::consts::TAU;
            let a1 = a + 0.42;
            let a2 = a - 0.42;
            let petal = [
                (hcx + a.cos() * sx * 0.88, hcy + a.sin() * s * 0.88),
                (hcx + a1.cos() * sx * 0.48, hcy + a1.sin() * s * 0.48),
                (hcx + a2.cos() * sx * 0.48, hcy + a2.sin() * s * 0.48),
            ];
            let pcol = if i % 2 == 0 { hi } else { scale_rgb(hi, 0.78) };
            canvas.fill_poly_grad_hd(&petal, pcol, lo, Some(HD_OUTLINE));
        }

        // Inner armored octagon & glowing Phong Polarity Reactor Sphere
        canvas.fill_ellipse_hd(hcx as i32, hcy as i32, (sx * 0.48) as i32, (s * 0.48) as i32, rgb(22, 28, 42));
        canvas.stroke_ellipse_hd(hcx as i32, hcy as i32, (sx * 0.50) as i32, (s * 0.50) as i32, hi);
        canvas.fill_sphere_hd(hcx as i32, hcy as i32, (s * 0.34).max(3.0), hi, core, lo, Some(HD_OUTLINE));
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
        self.px = self.px.clamp(16.0, self.world_w - 16.0);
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
            HitAction::Custom(1) => self.on_key(Key::Space, sfx),
            HitAction::Custom(2) => self.on_key(Key::Alt, sfx),
            HitAction::Custom(3) => self.on_key(Key::Restart, sfx),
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
                Key::Left => {
                    self.vx = if self.vx > 0.0 { -116.0 } else { (self.vx - 90.0).clamp(-168.0, 168.0) };
                }
                Key::Right => {
                    self.vx = if self.vx < 0.0 { 116.0 } else { (self.vx + 90.0).clamp(-168.0, 168.0) };
                }
                Key::Up => {
                    self.vy = if self.vy > 0.0 { -76.0 } else { (self.vy - 62.0).clamp(-104.0, 104.0) };
                }
                Key::Down => {
                    self.vy = if self.vy < 0.0 { 76.0 } else { (self.vy + 62.0).clamp(-104.0, 104.0) };
                }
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
        self.zoom.step(dt);
        if self.show_help {
            return;
        }
        self.particles.step(dt);
        self.popups.step(dt);
        self.shake = (self.shake - dt * 3.8).max(0.0);

        if self.phase == Phase::Start {
            for e in &mut self.enemies {
                e.phase += dt * 2.0;
                e.x = e.base_x + e.phase.sin() * 11.0;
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
        self.phase_window_t = (self.phase_window_t - dt).max(0.0);
        self.absorb_pulse = (self.absorb_pulse - dt * 3.0).max(0.0);

        for r in &mut self.rings {
            r.ttl -= dt;
        }
        self.rings.retain(|r| r.ttl > 0.0);

        let (mx, my) = self.held.move_vec();
        if mx.hypot(my) > 0.1 {
            let accel = (dt * 15.0).clamp(0.0, 1.0);
            self.vx += (mx * 150.0 - self.vx) * accel;
            self.vy += (my * 96.0 - self.vy) * accel;
        } else {
            let damp = (1.0 - dt * 5.2).clamp(0.0, 1.0);
            self.vx *= damp;
            self.vy *= damp;
        }
        self.px = (self.px + self.vx * dt).clamp(18.0, self.world_w - 18.0);
        self.py = (self.py + self.vy * dt).clamp(32.0, 90.0);

        // Auto-fire polarity twin cannons
        self.fire_cd -= dt;
        if self.fire_cd <= 0.0 && self.beam_t <= 0.0 {
            self.fire_cd = 0.16;
            for &ox in &[-5.0f32, 5.0] {
                self.pshots.push(PShot {
                    pol: self.pol,
                    x: self.px + ox,
                    y: self.py - 8.0,
                    vx: 0.0,
                    vy: -146.0,
                    dmg: 1,
                    alive: true,
                });
            }
        }

        // Overdrive Beam vaporizes bullets & deals heavy beam damage!
        if self.beam_t > 0.0 {
            let bw = 16.0;
            for b in &mut self.ebullets {
                if b.alive && (b.x - self.px).abs() <= bw && b.y < self.py {
                    b.alive = false;
                    self.score += 25;
                }
            }
            let mut beam_kills: Vec<(Polarity, f32, f32)> = Vec::new();
            for e in &mut self.enemies {
                if e.alive && (e.x - self.px).abs() <= bw + 8.0 && e.y < self.py {
                    e.alive = false;
                    beam_kills.push((e.pol, e.x, e.y));
                    self.particles.burst(&mut self.rng, e.x, e.y, 14, 58.0, e.pol.main_rgb(), e.pol.core_rgb(), 0.0);
                }
            }
            for (kp, kx, ky) in beam_kills {
                self.register_enemy_kill(kp, kx, ky);
            }
            if self.boss.active && (self.boss.x - self.px).abs() < 28.0 && ((self.t * 24.0) as i32) % 2 == 0 {
                let d = if self.boss.pol != self.pol { 2 } else { 1 };
                self.boss.hp -= d;
                self.boss.flash = 0.08;
                self.score += 35;
            }
        }

        // Spawn Polarity Laser Gates periodically across hyper-rail!
        self.gate_cd -= dt;
        if self.gate_cd <= 0.0 && !self.boss.active {
            self.gate_cd = self.rng.range_f32(5.2, 7.6);
            let split = self.world_w * self.rng.range_f32(0.42, 0.58);
            let left_pol = if self.rng.f32() < 0.5 { Polarity::Cyan } else { Polarity::Amber };
            self.gates.push(PolarityGate {
                pol: left_pol,
                x0: 18.0,
                x1: split - 10.0,
                y: -6.0,
                vy: 18.0 + self.wave as f32 * 1.2,
                absorbed: false,
                alive: true,
            });
            self.gates.push(PolarityGate {
                pol: left_pol.flip(),
                x0: split + 10.0,
                x1: self.world_w - 18.0,
                y: -6.0,
                vy: 18.0 + self.wave as f32 * 1.2,
                absorbed: false,
                alive: true,
            });
        }

        // Spawn enemies or Polarity Core Boss
        if !self.boss.active && self.wave_kills >= 12 + self.wave * 3 {
            self.spawn_boss();
        }
        if !self.boss.active {
            self.spawn_cd -= dt;
            if self.spawn_cd <= 0.0 && self.enemies.len() < 9 {
                let pol = if self.rng.f32() < 0.5 { Polarity::Cyan } else { Polarity::Amber };
                let kind = if self.rng.f32() < 0.62 { EnemyKind::Drone } else { EnemyKind::Cruiser };
                let ex = self.rng.range_f32(22.0, self.world_w - 22.0);
                self.enemies.push(Enemy {
                    kind,
                    pol,
                    x: ex,
                    y: -8.0,
                    base_x: ex,
                    vy: if kind == EnemyKind::Drone { 13.5 } else { 9.0 },
                    phase: self.rng.range_f32(0.0, 6.2),
                    hp: if kind == EnemyKind::Drone { 3 + self.wave / 2 } else { 7 + self.wave },
                    fire_cd: self.rng.range_f32(0.65, 1.3),
                    flash: 0.0,
                    alive: true,
                });
                self.spawn_cd = (1.00 - self.wave as f32 * 0.06).clamp(0.42, 1.00);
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
                if (s.x - e.x).abs() < 10.5 && (s.y - e.y).abs() < 9.5 {
                    s.alive = false;
                    let mult = if s.pol != e.pol { 2 } else { 1 };
                    e.hp -= s.dmg * mult;
                    e.flash = 0.08;
                    if e.hp <= 0 {
                        e.alive = false;
                        shot_kills.push((e.pol, e.x, e.y));
                        sfx.play(SfxKind::Hit);
                        self.particles.burst(&mut self.rng, e.x, e.y, 14, 58.0, e.pol.main_rgb(), e.pol.core_rgb(), 0.0);
                    }
                    break;
                }
            }
            if s.alive && self.boss.active && (s.x - self.boss.x).abs() < 22.0 && (s.y - self.boss.y).abs() < 15.0 {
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

        // Boss AI: spinning alternating Ice-Cyan + Solar-Amber rings!
        if self.boss.active {
            self.boss.flash = (self.boss.flash - dt).max(0.0);
            self.boss.y += (22.0 - self.boss.y) * (dt * 2.5).min(1.0);
            self.boss.x += self.boss.vx * dt;
            if self.boss.x < 44.0 {
                self.boss.x = 44.0;
                self.boss.vx = self.boss.vx.abs();
            } else if self.boss.x > self.world_w - 44.0 {
                self.boss.x = self.world_w - 44.0;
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
                self.push_popup_world(bx, by - 12.0, format!("ЯДРО: {}", bp.label_ru()), self.theme.bg, bp.main_rgb());
            }
            self.boss.fire_cd -= dt;
            if self.boss.fire_cd <= 0.0 {
                self.boss.fire_cd = 0.70;
                let spokes = 8;
                for k in 0..spokes {
                    let a = self.boss.spin + (k as f32 / spokes as f32) * std::f32::consts::TAU;
                    let bp = if k % 2 == 0 { self.boss.pol } else { self.boss.pol.flip() };
                    self.ebullets.push(EBullet {
                        pol: bp,
                        x: self.boss.x,
                        y: self.boss.y + 4.0,
                        vx: a.cos() * 48.0,
                        vy: (a.sin() * 48.0).max(16.0),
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
                self.particles.burst(&mut self.rng, bx, by, 44, 90.0, CYAN_MAIN, AMBER_MAIN, 0.0);
                let nw = self.wave;
                self.push_popup_world(bx, by + 8.0, format!("ЯДРО ПОВЕРЖЕНО! ВОЛНА {} · +1 ♥", nw), self.theme.bg, self.theme.gold);
            }
        }

        // Polarity Gates collision: absorb matching laser gate for big surge or take damage!
        let px = self.px;
        let py = self.py;
        let p_pol = self.pol;
        let mut hit_ev: Option<(String, String, (f32, f32))> = None;
        let mut gate_burst: Option<(f32, f32, Polarity)> = None;
        for g in &mut self.gates {
            if !g.alive {
                continue;
            }
            g.y += g.vy * dt;
            if g.y > 106.0 {
                g.alive = false;
                continue;
            }
            if !g.absorbed && px >= g.x0 - 4.0 && px <= g.x1 + 4.0 && (py - g.y).abs() < 6.0 {
                if g.pol == p_pol {
                    g.absorbed = true;
                    gate_burst = Some((px, g.y, g.pol));
                } else {
                    g.absorbed = true;
                    hit_ev = Some((
                        format!("Прорыв {} барьера в {} щите", g.pol.label_ru(), p_pol.label_ru()),
                        "Переключай цвет щита [Space] перед барьером того же цвета, чтобы зарядить Овердрайв!".to_string(),
                        (px, g.y),
                    ));
                }
            }
        }
        if let Some((gx, gy, gp)) = gate_burst {
            self.energy = (self.energy + 24.0).min(100.0);
            self.score += 180;
            self.best = self.best.max(self.score);
            self.absorb_pulse = 1.0;
            sfx.play(SfxKind::Boost);
            self.rings.push(FlipRing { x: gx, y: gy, col: gp.main_rgb(), ttl: 0.34, max_ttl: 0.34, big: true });
            self.particles.burst(&mut self.rng, gx, gy, 18, 62.0, gp.main_rgb(), gp.core_rgb(), 0.0);
            self.push_popup_world(gx, gy - 10.0, "БАРЬЕР ПОГЛОЩЁН! +24%", self.theme.bg, gp.main_rgb());
        }
        self.gates.retain(|g| g.alive);

        // Enemies move & shoot
        for e in &mut self.enemies {
            if !e.alive {
                continue;
            }
            e.flash = (e.flash - dt).max(0.0);
            e.phase += dt * 2.4;
            e.y += e.vy * dt;
            e.x = (e.base_x + e.phase.sin() * 16.0).clamp(18.0, self.world_w - 18.0);
            e.fire_cd -= dt;
            if e.fire_cd <= 0.0 && e.y > 6.0 && e.y < 66.0 {
                if e.kind == EnemyKind::Cruiser {
                    for &vx in &[-24.0f32, 0.0, 24.0] {
                        self.ebullets.push(EBullet { pol: e.pol, x: e.x, y: e.y + 6.0, vx, vy: 42.0, alive: true });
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
                        vx: dx / len * 46.0,
                        vy: dy / len * 46.0,
                        alive: true,
                    });
                    e.fire_cd = 1.25;
                }
            }
            if (e.x - px).abs() < 10.5 && (e.y - py).abs() < 9.5 {
                e.alive = false;
                hit_ev = Some((
                    "Столкновение с вражеским дроном".to_string(),
                    "Маневрируй [WASD] и бей противоположным цветом для ×2 урона!".to_string(),
                    (e.x, e.y),
                ));
            }
            if e.y > 106.0 {
                e.alive = false;
            }
        }

        // Enemy bullets: ABSORB same color (with Phase-Shift Combo Burst!), DAMAGE opposite color!
        let mut phase_burst_triggered = false;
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
                if d < 14.5 {
                    b.alive = false;
                    self.absorbed += 1;
                    self.absorb_pulse = 1.0;
                    self.energy = (self.energy + 12.0).min(100.0);
                    self.score += 35;
                    self.best = self.best.max(self.score);
                    if self.phase_window_t > 0.0 && !phase_burst_triggered {
                        phase_burst_triggered = true;
                        self.phase_window_t = 0.0;
                        self.score += 150;
                        self.energy = (self.energy + 10.0).min(100.0);
                        self.rings.push(FlipRing {
                            x: px,
                            y: py,
                            col: p_pol.core_rgb(),
                            ttl: 0.34,
                            max_ttl: 0.34,
                            big: true,
                        });
                    }
                    sfx.play(SfxKind::Coin);
                    self.particles.burst(&mut self.rng, b.x, b.y, 6, 32.0, p_pol.main_rgb(), p_pol.core_rgb(), 0.0);
                }
            } else if d < 7.2 {
                b.alive = false;
                let cause = format!(
                    "Попадание {} пулей в {} щит",
                    b.pol.label_ru(),
                    p_pol.label_ru()
                );
                let tip = "Жми [Space], чтобы совпасть цветом с пулями и зарядить Овердрайв-луч!".to_string();
                hit_ev = Some((cause, tip, (b.x, b.y)));
            }
        }
        if phase_burst_triggered {
            self.push_popup_world(px, py - 14.0, "ФАЗА-КОМБО! +150", self.theme.bg, p_pol.main_rgb());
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
        let (sx_hd, sy_hd) = shake_offset_hd(self.shake, self.t, st.scale);
        let hdw = canvas.hdw as i32;
        let stage_h = (st.bot_px - st.top_px).max(8);

        // 1. Zoomed-Out Twin-Polarity Hyper-Rail Trench (Ice-Cyan Left Rail vs Solar-Amber Right Rail!)
        canvas.fill_rect_grad_v_hd(0, st.top_px, hdw, stage_h, rgb(8, 12, 22), rgb(15, 20, 34));

        // Left Ice-Cyan & Right Solar-Amber hyper-rails
        let rail_w = (st.hdw * 0.035).clamp(6.0, 16.0) as i32;
        canvas.fill_rect_grad_h_hd(0, st.top_px, rail_w, stage_h, scale_rgb(CYAN_MAIN, 0.35), rgb(10, 15, 26));
        canvas.fill_rect_hd(rail_w, st.top_px, 2, stage_h, CYAN_MAIN);
        canvas.fill_rect_grad_h_hd(hdw - rail_w, st.top_px, rail_w, stage_h, rgb(10, 15, 26), scale_rgb(AMBER_MAIN, 0.35));
        canvas.fill_rect_hd(hdw - rail_w - 2, st.top_px, 2, stage_h, AMBER_MAIN);

        // Scrolling energy chevrons & cross-ribs along hyper-rail
        let rib_step = (18.0 * st.scale).round().max(12.0) as i32;
        let r_shift = (self.t * 48.0) as i32;
        let mut ry = st.top_px + (r_shift.rem_euclid(rib_step));
        while ry < st.bot_px {
            canvas.fill_rect_alpha_hd(rail_w + 2, ry, (hdw - rail_w * 2 - 4).max(1), 1, rgb(32, 42, 64), 0.45);
            // Glowing pulse nodes on twin side rails
            canvas.fill_rect_hd(rail_w - 2, ry, 4, 2, CYAN_CORE);
            canvas.fill_rect_hd(hdw - rail_w - 2, ry, 4, 2, AMBER_CORE);
            ry += rib_step;
        }
        // Subtle vertical guide tracks
        let lane_step = (58.0 * st.scale).round().max(32.0) as i32;
        let mut lx = lane_step;
        while lx < hdw - rail_w {
            canvas.fill_rect_alpha_hd(lx, st.top_px, 1, stage_h, rgb(24, 34, 52), 0.55);
            lx += lane_step;
        }

        // 2. Volumetric Overdrive Beam!
        let hx = st.hpx_x(self.px) + sx_hd;
        let hy = st.hpx_y(self.py) + sy_hd;
        if self.beam_t > 0.0 {
            let bw = (st.hlen_x(30.0)).clamp(14.0, 58.0) as i32;
            let cw = (bw / 2).max(4);
            let bh = (hy as i32 - st.top_px).max(1);
            canvas.fill_rect_alpha_hd(hx as i32 - bw, st.top_px, bw * 2, bh, self.pol.main_rgb(), 0.28);
            canvas.fill_rect_grad_h_hd(hx as i32 - bw / 2, st.top_px, bw, bh, self.pol.dark_rgb(), self.pol.main_rgb());
            canvas.fill_rect_hd(hx as i32 - cw / 2, st.top_px, cw, bh, self.pol.core_rgb());
        }

        // 3. Matching Polarity Laser Gates!
        for g in &self.gates {
            if !g.alive || g.absorbed {
                continue;
            }
            let x0 = st.hpx_x(g.x0) + sx_hd;
            let x1 = st.hpx_x(g.x1) + sx_hd;
            let gy = st.hpx_y(g.y) + sy_hd;
            let gw = (x1 - x0).max(4.0) as i32;
            let col = g.pol.main_rgb();
            let core = g.pol.core_rgb();
            canvas.fill_rect_alpha_hd(x0 as i32, gy as i32 - 2, gw, 5, col, 0.32);
            canvas.fill_rect_hd(x0 as i32, gy as i32 - 1, gw, 3, col);
            canvas.fill_rect_hd(x0 as i32, gy as i32, gw, 1, core);
            // Armored emitter pylons at gate ends
            canvas.fill_sphere_hd(x0 as i32, gy as i32, 3.0, col, core, g.pol.dark_rgb(), Some(HD_OUTLINE));
            canvas.fill_sphere_hd(x1 as i32, gy as i32, 3.0, col, core, g.pol.dark_rgb(), Some(HD_OUTLINE));
        }

        // 4. Polarity Core Boss
        if self.boss.active {
            let bx = st.hpx_x(self.boss.x) + sx_hd;
            let by = st.hpx_y(self.boss.y) + sy_hd;
            self.draw_hd_core_boss(canvas, bx, by, st.entity_size(0.24));
            let bar_w = (hdw / 3).clamp(52, 192);
            let bar_x = (hdw - bar_w) / 2;
            draw_bar_hd(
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
                &format!("ПОЛЯРНОЕ ЯДРО · {}", self.boss.pol.label_ru()),
                self.boss.pol.main_rgb(),
                None,
                true,
            );
        }

        // 5. Polarity Drones & Cruisers
        let drone_s = st.entity_size(0.115);
        let cruiser_s = st.entity_size(0.14);
        for e in &self.enemies {
            if !e.alive {
                continue;
            }
            let ex = st.hpx_x(e.x) + sx_hd;
            let ey = st.hpx_y(e.y) + sy_hd;
            match e.kind {
                EnemyKind::Drone => {
                    let flash = if e.flash > 0.0 { Some(rgb(255, 250, 240)) } else { None };
                    canvas.stroke_ellipse_hd(ex as i32, ey as i32, (drone_s * 1.45) as i32, (drone_s * 0.72) as i32, e.pol.main_rgb());
                    draw_hd_drone(canvas, ex, ey, drone_s, self.t + e.phase, e.pol.main_rgb(), flash);
                }
                EnemyKind::Cruiser => {
                    self.draw_hd_cruiser(canvas, e, ex, ey, cruiser_s);
                }
            }
        }

        // 6. Player Polarity Shots
        for s in &self.pshots {
            if !s.alive {
                continue;
            }
            let x = st.hpx_x(s.x) + sx_hd;
            let y = st.hpx_y(s.y) + sy_hd;
            let bh = (st.h_px * 0.055).clamp(3.0, 7.0) as i32;
            canvas.fill_rect_hd(x as i32 - 1, y as i32 - bh / 2, 3, bh, s.pol.main_rgb());
            canvas.fill_rect_hd(x as i32, y as i32 - bh / 2, 1, bh, s.pol.core_rgb());
        }

        // 7. High-Contrast 3D Phong Enemy Bullets (Ice-Cyan vs Solar-Amber!)
        let br = (st.h_px * 0.028).clamp(2.0, 3.6);
        for b in &self.ebullets {
            if !b.alive {
                continue;
            }
            let x = st.hpx_x(b.x) + sx_hd;
            let y = st.hpx_y(b.y) + sy_hd;
            canvas.radial_glow_hd(x as i32, y as i32, (br * 3.0) as i32, (br * 1.8) as i32, b.pol.main_rgb(), 0.34);
            canvas.fill_sphere_hd(x as i32, y as i32, br, b.pol.main_rgb(), b.pol.core_rgb(), b.pol.dark_rgb(), Some(HD_OUTLINE));
        }

        // 8. Phase-Shift Combo Rings & HD Starfighter with Glowing Ice-Cyan / Solar-Amber Aura Dome!
        for r in &self.rings {
            let p = 1.0 - (r.ttl / r.max_ttl).clamp(0.0, 1.0);
            let mult = if r.big { 1.45 } else { 0.85 };
            let rad_y = (st.h_px * (0.06 + p * 0.16 * mult)) as i32;
            let rx = (st.hpx_x(r.x) + sx_hd) as i32;
            let ry = (st.hpx_y(r.y) + sy_hd) as i32;
            canvas.stroke_ellipse_hd(rx, ry, rad_y * 2, rad_y, r.col);
        }

        let hero_s = st.entity_size(0.145);
        let blink_hide = self.invuln_t > 0.0 && ((self.t * 18.0) as i32 % 2 == 0);
        if !blink_hide {
            let pol_col = self.pol.main_rgb();
            let pol_core = self.pol.core_rgb();
            let dome_r = hero_s * (0.86 + self.absorb_pulse * 0.18);
            // Glowing Ice-Cyan / Solar-Amber Polarity Aura Dome!
            canvas.radial_glow_hd(
                hx as i32,
                hy as i32,
                (dome_r * 2.4) as i32,
                (dome_r * 1.35) as i32,
                pol_col,
                0.32 + self.absorb_pulse * 0.22,
            );
            canvas.stroke_ellipse_hd(hx as i32, hy as i32, (dome_r * 2.0) as i32, dome_r as i32, pol_col);
            canvas.stroke_ellipse_hd(hx as i32, hy as i32, ((dome_r - 1.5).max(2.0) * 2.0) as i32, (dome_r - 1.5).max(2.0) as i32, pol_core);

            let flash = if self.hit_flash > 0.0 {
                Some(rgb(252, 250, 246))
            } else {
                None
            };
            draw_hd_starfighter(
                canvas,
                hx,
                hy,
                hero_s,
                pol_col,
                self.pol.dark_rgb(),
                pol_col,
                1.0,
                self.t,
                false,
                flash,
            );
        }

        // Overdrive Energy bar neatly under ship
        let gw = (hero_s * 2.8).round() as i32;
        draw_bar_hd(
            canvas,
            hx as i32 - gw / 2,
            ((hy + hero_s * 0.95) as i32).min(st.bot_px - 3),
            gw,
            2,
            self.energy / 100.0,
            self.pol.main_rgb(),
            lerp_rgb(self.pol.main_rgb(), rgb(252, 236, 146), if self.energy >= 50.0 { 0.65 } else { 0.0 }),
            rgb(20, 26, 40),
        );

        // 9. HD Particles & Popups
        self.particles.render(canvas, &st, sx_hd, sy_hd);
        self.popups.render(canvas);

        // 10. Top Stats & Context Buttons
        let stats = [
            ("ОЧКИ", fmt_num(self.score), th.gold),
            ("ЩИТ", self.pol.label_ru().to_string(), self.pol.main_rgb()),
            ("ОВЕРДРАЙВ", format!("{}%", self.energy as i32), if self.energy >= 50.0 { th.gold } else { th.accent2 }),
            ("ЦЕПЬ", format!("×{}", self.chain_mult), th.good),
        ];
        draw_top_stats(canvas, th, "POLARITY KINETIC", &stats, Some((self.hp, 3)));

        let btns = match self.phase {
            Phase::Start => vec![
                ActionBtn::primary("Space", "Взлёт!", th.good),
                ActionBtn::normal("?", "Правила", th.accent2),
            ],
            Phase::Playing => vec![
                ActionBtn::primary("Space", "Сменить полярность", self.pol.main_rgb()),
                ActionBtn::primary(
                    "X / Enter",
                    if self.energy >= 50.0 { "ОВЕРДРАЙВ-ЛУЧ!" } else { "Заряди ≥50%" },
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

        // 11. Overlays
        if self.phase == Phase::Start {
            let hero_top_row = ((hy - hero_s * 0.95).max(6.0) as usize) / 2;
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
                "Лети по гиперрельсу, поглощай лучи СВОЕГО цвета и жги Овердрайвом!",
                &[
                    ("◉ ЛЁД-ЦИАН", CYAN_MAIN, "Поглощает голубые пули и барьеры, бьёт ×2 по Янтарю"),
                    ("◉ ЯНТАРЬ", AMBER_MAIN, "Поглощает янтарные пули и барьеры, бьёт ×2 по Циану"),
                    ("✦ ОВЕРДРАЙВ", rgb(246, 206, 102), "Набери ≥50% энергии и жми [X / Enter] — испаряй всё!"),
                ],
                &[
                    ("WASD / ←→↑↓", "Полёт по гиперрельсу"),
                    ("Space", "Сменить ауру (Лёд-Циан ⇄ Янтарь) — тайминг = Фаза-комбо!"),
                    ("X / Enter", "Запустить Овердрайв-луч"),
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
                    "• Два цвета щита: ЛЁД-ЦИАН и ЯНТАРЬ (переключаются мгновенно по [Space]).",
                    "• Влетай в пули и лазерные барьеры СВОЕГО цвета — они заряжают Овердрайв-луч!",
                    "• Переключение [Space] прямо перед пулей запускает ФАЗА-КОМБО (+150 и +10% заряда!).",
                    "• Враги противоположного цвета получают ×2 урона; 3 фрага одного цвета подряд = ЦЕПЬ!",
                    "• При ≥50% энергии жми [X / Enter] — Овердрайв-луч сжигает все пули и врагов в колонке!",
                ],
            );
        }
    }

    fn render_scene(&self, scene: &mut AsciiScene) {
        let th = self.theme;
        let lang = self.lang;
        scene.bg = rgb(8, 11, 20);

        let to_3d = |wx: f32, wy: f32, y: f32| -> Vec3 {
            let x3 = ((wx / self.world_w.max(1.0)) - 0.5) * 14.4;
            let z3 = ((wy / 100.0) - 0.5) * 10.6;
            Vec3::new(x3, y, z3)
        };
        let hero_pos = to_3d(self.px, self.py, 0.48);
        let pol_col = self.pol.main_rgb();
        let pol_core = self.pol.core_rgb();

        // 1. Dual-Polarity 3D Rail Camera (`top_down_3d`)
        let mut cam = Camera3D::top_down_3d();
        cam.yaw = 0.0;
        cam.pitch = 0.96;
        cam.unit_px = 44.0;
        cam.zoom = self.zoom.cur;
        cam.target_zoom = self.zoom.target;
        cam.target = Vec3::new(hero_pos.x * 0.14, 0.0, 0.35);
        if self.shake > 0.005 {
            cam.shake = Vec2::new(
                (self.t * 58.0).sin() * self.shake * 8.0,
                (self.t * 47.0).cos() * self.shake * 5.0,
            );
        }
        scene.camera = cam;

        // 2. Twin-Polarity Lighting: Player Polarity Aura + Left Cyan / Right Amber Rail Lights
        scene.light_rig.key_dir = Vec3::new(-0.32, 0.88, 0.35).normalize();
        scene.light_rig.key_color = rgb(210, 224, 246);
        scene.light_rig.key_intensity = 0.78;
        scene.light_rig.ambient_color = rgb(40, 48, 76);
        scene.light_rig.ambient_intensity = 0.28;
        scene.light_rig.shadow_tint = rgb(20, 24, 38);

        scene.add_light(PointLight {
            pos: hero_pos.add(Vec3::new(0.0, 0.8, 0.0)),
            color: pol_col,
            radius: 5.8 + self.absorb_pulse * 1.4,
            intensity: 1.75 + self.absorb_pulse * 0.65,
        });
        scene.emit_world_glow(
            hero_pos,
            1.75 + self.absorb_pulse * 0.45,
            pol_col,
            0.34 + self.absorb_pulse * 0.22,
        );
        scene.add_light(PointLight {
            pos: Vec3::new(-7.4, 1.2, 0.0),
            color: CYAN_MAIN,
            radius: 7.5,
            intensity: 1.05,
        });
        scene.add_light(PointLight {
            pos: Vec3::new(7.4, 1.2, 0.0),
            color: AMBER_MAIN,
            radius: 7.5,
            intensity: 1.05,
        });

        // 3. Scrolling Dual-Polarity Hyper-Rail Trench Floor & 3-Tier Glowing Side Rails!
        let step_z = 0.78f32;
        let z_off = (self.t * 4.4).rem_euclid(step_z);
        let z_base = (self.t * 4.4).div_euclid(step_z) as i32;
        for iz in -7..=7 {
            let z = iz as f32 * step_z + z_off;
            let idx = iz - z_base;
            let is_rib = idx.rem_euclid(3) == 0;
            // Towering 3-tier Left Ice-Cyan & Right Solar-Amber Rail Walls
            for &(rx, col, core) in &[(-7.5f32, CYAN_MAIN, CYAN_CORE), (7.5f32, AMBER_MAIN, AMBER_CORE)] {
                for tier in 0..3 {
                    let top = tier == 2;
                    scene.emit_world_cell(WorldCell {
                        pos: Vec3::new(rx + rx.signum() * tier as f32 * 0.22, -0.25 + tier as f32 * 0.56, z),
                        normal: Vec3::new(-rx.signum(), 0.35, 0.0).normalize(),
                        base_color: if top && is_rib { core } else { col },
                        ramp: MaterialRamp::Emissive,
                        emissive: if top && is_rib { 0.94 } else if top { 0.58 } else { 0.28 },
                        glyph_override: Some(if top && is_rib { b'*' } else if top { b'=' } else { b'|' }),
                        scale_mul: 1.0,
                    });
                }
            }
            // Trench floor grid cells (vibrantly graded Cyan -> Amber across X)
            for gx in -8..=8 {
                let x = gx as f32 * 0.86;
                let frac_x = (gx as f32 + 8.0) / 16.0;
                let tint = lerp_rgb(CYAN_DARK, AMBER_DARK, frac_x);
                let bright_tint = lerp_rgb(CYAN_MAIN, AMBER_MAIN, frac_x);
                scene.emit_world_cell(WorldCell {
                    pos: Vec3::new(x, -0.55, z),
                    normal: Vec3::UP,
                    base_color: if is_rib { lerp_rgb(tint, bright_tint, 0.42) } else { tint },
                    ramp: MaterialRamp::Stone,
                    emissive: if is_rib { 0.26 } else { 0.12 },
                    glyph_override: if is_rib { Some(b'-') } else { None },
                    scale_mul: 0.94,
                });
            }
        }

        // 4. Overdrive Beam Column
        if self.beam_t > 0.0 {
            let b_bot = hero_pos.add(Vec3::new(0.0, 0.1, -0.5));
            let b_top = Vec3::new(hero_pos.x, 0.58, -6.2);
            scene.add_light(PointLight {
                pos: Vec3::new(hero_pos.x, 1.3, -1.5),
                color: pol_col,
                radius: 8.0,
                intensity: 2.1,
            });
            for dx in [-0.46f32, 0.0, 0.46] {
                emit_line_3d(
                    scene,
                    b_bot.add(Vec3::new(dx, 0.0, 0.0)),
                    b_top.add(Vec3::new(dx, 0.0, 0.0)),
                    18,
                    if dx == 0.0 { b'#' } else { b'|' },
                    if dx == 0.0 { pol_core } else { pol_col },
                    1.18,
                    255,
                );
            }
            scene.emit_world_glow(Vec3::new(hero_pos.x, 0.5, -1.8), 3.0, pol_col, 0.38);
        }

        // 5. Polarity Laser Gates
        for g in self.gates.iter().filter(|g| g.alive && !g.absorbed) {
            let p0 = to_3d(g.x0, g.y, 0.45);
            let p1 = to_3d(g.x1, g.y, 0.45);
            let gc = g.pol.main_rgb();
            let gcore = g.pol.core_rgb();
            emit_line_3d(scene, p0, p1, 10, b'=', gc, 1.0, 245);
            emit_glyph_3d(scene, p0, b'@', gcore, 1.05, 255, 0.85, 0.30);
            emit_glyph_3d(scene, p1, b'@', gcore, 1.05, 255, 0.85, 0.30);
            let mid = Vec3::new((p0.x + p1.x) * 0.5, 0.45, p0.z);
            scene.emit_world_glow(mid, 1.8, gc, 0.26);
        }

        // 6. Polarity Core Boss (`mesh_sphere` + 6 Rotating Armor Petals!)
        if self.boss.active {
            let bp = to_3d(self.boss.x, self.boss.y, 0.58);
            let bc = if self.boss.flash > 0.0 { rgb(255, 252, 244) } else { self.boss.pol.main_rgb() };
            let core = mesh_sphere(0.92, 56, bc, MaterialRamp::Emissive, 0.72);
            scene.emit_mesh(&core, bp, self.boss.spin, 1.0, 0.84, None);
            for k in 0..6 {
                let a = self.boss.spin + (k as f32 / 6.0) * std::f32::consts::TAU;
                let pp = bp.add(Vec3::new(a.cos() * 1.55, 0.08, a.sin() * 1.35));
                emit_glyph_3d(scene, pp, if k % 2 == 0 { b'#' } else { b'X' }, bc, 1.15, 255, 0.75, 0.24);
            }
            scene.add_light(PointLight {
                pos: bp.add(Vec3::new(0.0, 0.9, 0.0)),
                color: bc,
                radius: 6.5,
                intensity: 1.75,
            });
            scene.emit_world_glow(bp, 2.6, bc, 0.36);
        }

        // 7. Color-Coded Polarity Drones & Cruisers
        for e in self.enemies.iter().filter(|e| e.alive).take(10) {
            let ep = to_3d(e.x, e.y, 0.45);
            let ec = e.pol.main_rgb();
            let tint = if e.flash > 0.0 { Some(rgb(255, 252, 244)) } else { None };
            match e.kind {
                EnemyKind::Drone => {
                    let dr = mesh_drone(self.t + e.phase, ec, e.pol.core_rgb());
                    scene.emit_mesh(&dr, ep, 0.0, 0.92, 0.84, tint);
                    emit_ring_3d(scene, ep, 0.65, 0.65, 8, b':', ec, 0.78, 210);
                }
                EnemyKind::Cruiser => {
                    let cr = mesh_starfighter(0.0, ec, e.pol.core_rgb());
                    scene.emit_mesh(&cr, ep, 0.0, 0.72, 0.78, tint);
                }
            }
            scene.emit_world_glow(ep, 1.1, ec, 0.24);
        }

        // 8. Polarity Player Shots & High-Contrast Cyan vs Amber Enemy Bullets
        for s in self.pshots.iter().filter(|s| s.alive).take(44) {
            let sp = to_3d(s.x, s.y, 0.50);
            emit_glyph_3d(scene, sp, b'|', s.pol.main_rgb(), 0.92, 255, 0.45, 0.18);
        }
        for (bi, b) in self.ebullets.iter().filter(|b| b.alive).take(54).enumerate() {
            let bp = to_3d(b.x, b.y, 0.50);
            let bc = b.pol.main_rgb();
            let ch = if b.pol == Polarity::Cyan { b'O' } else { b'@' };
            if bi < 3 {
                scene.add_light(PointLight {
                    pos: bp,
                    color: bc,
                    radius: 2.4,
                    intensity: 0.85,
                });
            }
            emit_glyph_3d(scene, bp, ch, bc, 1.0, 255, 0.68, 0.28);
        }

        // 9. Phase-Shift Combo Rings & Polarity-Aura Player Starfighter
        for r in &self.rings {
            let p = 1.0 - (r.ttl / r.max_ttl.max(0.01)).clamp(0.0, 1.0);
            let rp = to_3d(r.x, r.y, 0.52);
            let mult = if r.big { 1.6 } else { 1.0 };
            emit_ring_3d(
                scene,
                rp,
                (0.75 + p * 1.6) * mult,
                (0.75 + p * 1.4) * mult,
                14,
                b'*',
                r.col,
                0.92,
                ((1.0 - p) * 245.0) as u8,
            );
        }

        let blink_hide = self.invuln_t > 0.0 && ((self.t * 18.0) as i32 % 2 == 0);
        if !blink_hide {
            let bank = (-self.vx / 170.0).clamp(-0.55, 0.55);
            let hull = if self.hit_flash > 0.0 { rgb(255, 252, 245) } else { pol_col };
            let ship = mesh_starfighter(bank, hull, pol_core);
            scene.emit_mesh(&ship, hero_pos, std::f32::consts::PI, 0.98, 0.80, None);
            let aura_r = 1.02 + self.absorb_pulse * 0.28;
            emit_ring_3d(scene, hero_pos, aura_r, aura_r, 14, b'+', pol_col, 0.86, 240);
            emit_ring_3d(scene, hero_pos, aura_r * 0.72, aura_r * 0.72, 10, b'.', pol_core, 0.75, 210);
        }

        emit_world_particles_3d(&self.particles, scene, |wx, wy| to_3d(wx, wy, 0.55));

        // 10. Playfield Click Target (BEFORE HUD buttons!)
        scene.push_hit(HitRegion {
            x: 0.0,
            y: 0.08,
            w: 1.0,
            h: 0.82,
            action: HitAction::Custom(1),
            hover_label: Some(tr(lang, "Сменить полярность", "Flip Polarity").to_string()),
        });

        // 11. Bilingual Top Bar + Overdrive Energy Bar + Boss Bar
        let top_left = format!("POLARITY KINETIC  {}", hp_hearts(self.hp, 3));
        let top_center = format!(
            "{}: {}  ·  {}: {}  ·  OVERDRIVE {}%  ·  {}: ×{}",
            tr(lang, "Очки", "Score"),
            fmt_num(self.score),
            tr(lang, "Щит", "Aura"),
            self.pol.label_lang(lang),
            self.energy as i32,
            tr(lang, "Цепь", "Chain"),
            self.chain_mult
        );
        let top_right = format!(
            "{} {}  ·  {}%",
            tr(lang, "Рекорд:", "Best:"),
            fmt_num(self.best),
            (self.zoom.cur * 100.0).round() as i32
        );
        CardHud::top_bar(scene, th, top_left, top_center, top_right);

        // Overdrive Charge Bar top-left (borderless slim track so 1-row TTY fill stays aligned on the same row)
        scene.hud_box(HudBox {
            x: 0.02,
            y: 0.088,
            w: 0.20,
            h: 0.016,
            bg: rgb(22, 28, 42),
            border: None,
            alpha: 0.90,
            radius: 3.0,
        });
        let efrac = (self.energy / 100.0).clamp(0.0, 1.0);
        if efrac > 0.01 {
            scene.hud_box(HudBox {
                x: 0.02,
                y: 0.088,
                w: 0.20 * efrac,
                h: 0.016,
                bg: if self.energy >= 50.0 { th.gold } else { pol_col },
                border: None,
                alpha: 0.96,
                radius: 3.0,
            });
        }
        scene.hud_text(HudText {
            x: 0.23,
            y: 0.097,
            text: if self.energy >= 50.0 {
                tr(lang, "✦ ОВЕРДРАЙВ ГОТОВ [X]", "✦ OVERDRIVE READY [X]").to_string()
            } else {
                format!("{} {}%", tr(lang, "ЗАРЯД:", "CHARGE:"), self.energy as i32)
            },
            color: if self.energy >= 50.0 { th.gold } else { pol_col },
            size: 12.0,
            bold: true,
            align: HudAlign::Left,
        });

        if self.boss.active {
            let bfrac = (self.boss.hp as f32 / self.boss.max_hp.max(1) as f32).clamp(0.0, 1.0);
            scene.hud_box(HudBox {
                x: 0.54,
                y: 0.088,
                w: 0.34,
                h: 0.016,
                bg: rgb(22, 28, 42),
                border: None,
                alpha: 0.90,
                radius: 3.0,
            });
            if bfrac > 0.01 {
                scene.hud_box(HudBox {
                    x: 0.54,
                    y: 0.088,
                    w: 0.34 * bfrac,
                    h: 0.016,
                    bg: self.boss.pol.main_rgb(),
                    border: None,
                    alpha: 0.96,
                    radius: 3.0,
                });
            }
            scene.hud_text(HudText {
                x: 0.71,
                y: 0.125,
                text: format!(
                    "⚠ {} · {}",
                    tr(lang, "ПОЛЯРНОЕ ЯДРО", "POLARITY CORE"),
                    self.boss.pol.label_lang(lang)
                ),
                color: self.boss.pol.main_rgb(),
                size: 12.0,
                bold: true,
                align: HudAlign::Center,
            });
        }

        // Bottom Dock + Clickable Polarity Flip / Burst / Restart Buttons
        draw_bottom_dock_3d(scene, th);
        let by = 0.917;
        let bh = 0.056;
        scene.hud_button(
            0.025,
            by,
            0.30,
            bh,
            format!(
                "⇄ {} [Space]",
                if self.pol == Polarity::Cyan {
                    tr(lang, "АУРА: ЛЁД-ЦИАН", "AURA: ICE-CYAN")
                } else {
                    tr(lang, "АУРА: ЯНТАРЬ", "AURA: SOLAR-AMBER")
                }
            ),
            HitAction::Custom(1),
            pol_col,
            true,
        );
        scene.hud_button(
            0.340,
            by,
            0.29,
            bh,
            if self.energy >= 50.0 {
                tr(lang, "✦ ОВЕРДРАЙВ-ЛУЧ [X]", "✦ OVERDRIVE BURST [X]")
            } else {
                tr(lang, "✦ ЗАРЯД <50% [X]", "✦ CHARGE <50% [X]")
            },
            HitAction::Custom(2),
            if self.energy >= 50.0 { th.gold } else { th.muted },
            self.energy >= 50.0 || self.beam_t > 0.0,
        );
        scene.hud_button(
            0.650,
            by,
            0.25,
            bh,
            tr(lang, "↻ ЗАНОВО [R]", "↻ RESTART [R]"),
            HitAction::Custom(3),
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

        // 12. Bilingual Start / GameOver / Help Overlays
        if self.phase == Phase::Start {
            let tips = [
                tr(
                    lang,
                    "[Space / Клик] Сменить ауру (Циан ⇄ Янтарь) — поглощай свой цвет, бей ×2 чужой!",
                    "[Space / Click] Flip Aura (Cyan ⇄ Amber) — absorb matching shots, deal 2× opposite!",
                ),
                tr(
                    lang,
                    "[WASD] Полёт по гиперрельсу  ·  [X / Enter] Овердрайв-луч (при ≥50%)",
                    "[WASD] Steer rail  ·  [X / Enter] Overdrive Burst Beam (at ≥50%)",
                ),
            ];
            draw_start_overlay_3d(
                scene,
                th,
                lang,
                "POLARITY KINETIC",
                tr(
                    lang,
                    "Двухполярный 3D рельс-шутер — Циан против Янтаря и Полярное Ядро!",
                    "Dual-polarity 3D rail shooter — Ice-Cyan vs Solar-Amber & Core Boss!",
                ),
                &tips,
            );
        } else if self.phase == Phase::GameOver {
            let stats_line = format!(
                "{}: {}  ·  {}: {}  ·  {}: {}",
                tr(lang, "Счёт", "Score"),
                fmt_num(self.score),
                tr(lang, "Поглощено", "Absorbed"),
                self.absorbed,
                tr(lang, "Рекорд", "Best"),
                fmt_num(self.best)
            );
            draw_gameover_overlay_3d(
                scene,
                th,
                lang,
                tr(lang, "ЩИТ ПРОБИТ", "SHIELD BREACHED"),
                &self.death.cause,
                &self.death.tip,
                &stats_line,
            );
        }

        if self.show_help {
            let lines = [
                tr(
                    lang,
                    "• Два цвета щита: ЛЁД-ЦИАН и ЯНТАРЬ — переключай мгновенно по [Space / Клик].",
                    "• Two shield polarities: ICE-CYAN and SOLAR-AMBER — flip instantly with [Space / Click].",
                ),
                tr(
                    lang,
                    "• Влетай в пули и лазерные барьеры СВОЕГО цвета, чтобы заряжать Овердрайв!",
                    "• Fly into MATCHING bullets and laser gates to absorb energy for Overdrive!",
                ),
                tr(
                    lang,
                    "• Смена цвета прямо перед пулей даёт ФАЗА-КОМБО (+150 очков и +10% заряда!).",
                    "• Flipping right before absorbing triggers a PHASE-COMBO (+150 pts & +10% charge!).",
                ),
                tr(
                    lang,
                    "• Враги противоположного цвета получают ×2 урона; 3 одного цвета = ЦЕПЬ!",
                    "• Opposite-color foes take 2× damage; 3 same-color kills in a row = CHAIN!",
                ),
                tr(
                    lang,
                    "• При ≥50% энергии жми [X / Enter] для Овердрайв-луча! [+/-] — зум камеры.",
                    "• At ≥50% charge press [X / Enter] for Overdrive Beam! [+/-] — camera zoom.",
                ),
            ];
            draw_help_overlay_3d(
                scene,
                th,
                lang,
                tr(lang, "ПРАВИЛА · POLARITY KINETIC", "RULES · POLARITY KINETIC"),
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

pub fn create_typerunner(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(PolarityKinetic::new(w, h))
}
