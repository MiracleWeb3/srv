//! Game 4: Space Blaster — 32/64-Bit HD zoomed-out deep space shooter with
//! volumetric nebula & Phong ringed planet backdrop, HD Starfighter + 2 mini wingmen drones,
//! 3 distinct HD enemy classes (Dart Interceptor, Twin-Hull Bomber, Shielded Cruiser),
//! selectable & droppable weapons (Spread / Plasma Laser / Homing), Nova Beam,
//! and a massive multi-turret HD Dreadnought Boss with destructible armor plates!

use crate::audio::{Sfx, SfxKind};
use crate::engine::builders::CardHud;
use crate::engine::canvas::PixelCanvas;
use crate::engine::hd::{
    draw_hd_dreadnought, draw_hd_space_backdrop, draw_hd_space_enemy, draw_hd_starfighter,
    HD_OUTLINE,
};
use crate::engine::lighting::{MaterialRamp, PointLight, Vec2, Vec3};
use crate::engine::mesh3d::{mesh_box, mesh_drone, mesh_sphere, mesh_starfighter};
use crate::engine::scene::{AsciiScene, Camera3D, HudAlign, HudBox, HudText, WorldCell};
use crate::engine::sprite::PopupManager;
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_here_marker, draw_start_card,
    draw_telegraph, draw_top_stats, fmt_num, ActionBtn,
};
use crate::engine::{rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::arcade::{
    draw_bar_hd, draw_bottom_dock_3d, draw_gameover_overlay_3d, draw_help_overlay_3d,
    draw_start_overlay_3d, emit_glyph_3d, emit_line_3d, emit_ring_3d, emit_world_particles_3d,
    hp_hearts, shake_offset_hd, CamZoom, DeathInfo, Phase, Stage, WorldParticles,
};
use crate::i18n::{tr, Lang};
use crate::input::{HeldKeys, HitAction, HitRegion};
use crate::term::Key;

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

    fn label_lang(self, lang: Lang) -> &'static str {
        match self {
            Formation::Wide => tr(lang, "ШИРОКИЙ", "WIDE"),
            Formation::Wedge => tr(lang, "КЛИН", "WEDGE"),
            Formation::Shield => tr(lang, "ЩИТ", "SHIELD"),
        }
    }

    fn next(self) -> Self {
        match self {
            Formation::Wide => Formation::Wedge,
            Formation::Wedge => Formation::Shield,
            Formation::Shield => Formation::Wide,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WeaponKind {
    Spread,
    PlasmaLaser,
    Homing,
}

impl WeaponKind {
    fn next(self) -> Self {
        match self {
            WeaponKind::Spread => WeaponKind::PlasmaLaser,
            WeaponKind::PlasmaLaser => WeaponKind::Homing,
            WeaponKind::Homing => WeaponKind::Spread,
        }
    }
    fn label(self) -> &'static str {
        match self {
            WeaponKind::Spread => "ВЕЕР",
            WeaponKind::PlasmaLaser => "ПЛАЗМА",
            WeaponKind::Homing => "РАКЕТЫ",
        }
    }
    fn label_lang(self, lang: Lang) -> &'static str {
        match self {
            WeaponKind::Spread => tr(lang, "ВЕЕР", "SPREAD"),
            WeaponKind::PlasmaLaser => tr(lang, "ПЛАЗМА", "LASER"),
            WeaponKind::Homing => tr(lang, "РАКЕТЫ", "HOMING"),
        }
    }
    fn color(self) -> Rgb {
        match self {
            WeaponKind::Spread => rgb(104, 224, 252),
            WeaponKind::PlasmaLaser => rgb(104, 232, 168),
            WeaponKind::Homing => rgb(248, 204, 86),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EnemyKind {
    DartInterceptor,
    TwinBomber,
    ShieldedCruiser,
}

struct Enemy {
    kind: EnemyKind,
    x: f32,
    y: f32,
    base_x: f32,
    vy: f32,
    phase: f32,
    hp: i32,
    shield_hp: i32,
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
    kind: WeaponKind,
    pierce: bool,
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
    Spread,
    Laser,
    Homing,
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
    formation: Formation,
    weapon: WeaponKind,
    weapon_lvl: i32,
    hp: i32,
    shield: bool,
    invuln_t: f32,
    hit_flash: f32,
    fire_cd: f32,
    nova_charge: f32, // 0..100
    nova_t: f32,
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
            formation: Formation::Wide,
            weapon: WeaponKind::Spread,
            weapon_lvl: 1,
            hp: 3,
            shield: false,
            invuln_t: 0.0,
            hit_flash: 0.0,
            fire_cd: 0.0,
            nova_charge: 45.0,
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
                vx: 28.0,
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
        self.py = 81.0;
        let fleet = [
            (0.16, 16.0, EnemyKind::DartInterceptor),
            (0.36, 22.0, EnemyKind::TwinBomber),
            (0.56, 15.0, EnemyKind::ShieldedCruiser),
            (0.76, 22.0, EnemyKind::TwinBomber),
            (0.88, 16.0, EnemyKind::DartInterceptor),
        ];
        for (i, &(fx, ey, kind)) in fleet.iter().enumerate() {
            let ex = w * fx;
            let (hp, sh, vy) = match kind {
                EnemyKind::DartInterceptor => (2, 0, 13.0),
                EnemyKind::TwinBomber => (4, 0, 9.5),
                EnemyKind::ShieldedCruiser => (5, 3, 7.5),
            };
            self.enemies.push(Enemy {
                kind,
                x: ex,
                y: ey,
                base_x: ex,
                vy,
                phase: i as f32 * 1.3,
                hp,
                shield_hp: sh,
                fire_cd: 1.3 + i as f32 * 0.3,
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
        self.weapon = WeaponKind::Spread;
        self.weapon_lvl = 1;
        self.hp = 3;
        self.shield = false;
        self.invuln_t = 0.0;
        self.hit_flash = 0.0;
        self.fire_cd = 0.0;
        self.nova_charge = 45.0;
        self.nova_t = 0.0;
        self.missile_cd = 0.0;
        self.wave = 1;
        self.wave_kills = 0;
        self.spawn_cd = 0.85;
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
            Formation::Wide => [(self.px - 24.0, self.py + 2.0), (self.px + 24.0, self.py + 2.0)],
            Formation::Wedge => [(self.px - 11.0, self.py - 8.0), (self.px + 11.0, self.py - 8.0)],
            Formation::Shield => {
                let a = self.t * 4.5;
                let rx = 18.0;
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
        self.missile_cd = 3.0;
        sfx.play(SfxKind::Boost);
        for &(ox, vx) in &[(-14.0, -42.0), (-5.0, -16.0), (5.0, 16.0), (14.0, 42.0)] {
            self.pshots.push(PShot {
                x: self.px + ox,
                y: self.py - 4.0,
                vx,
                vy: -68.0,
                dmg: 3,
                kind: WeaponKind::Homing,
                pierce: false,
                alive: true,
            });
        }
        self.push_popup_world(self.px, self.py - 16.0, "РАКЕТНЫЙ ЗАЛП!", self.theme.bg, self.theme.gold);
    }

    fn spawn_boss(&mut self) {
        let scale_hp = 12 + (self.wave - 1) * 5;
        self.boss = Dreadnought {
            active: true,
            x: self.world_w * 0.5,
            y: -14.0,
            vx: 30.0 + self.wave as f32 * 4.0,
            left_hp: scale_hp,
            right_hp: scale_hp,
            core_hp: scale_hp + 8,
            max_total_hp: scale_hp * 3 + 8,
            fire_cd: 1.45,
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
                60.0,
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
            66.0,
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
        if self.rng.f32() < 0.28 {
            let kind = match self.rng.range_usize(0, 4) {
                0 => PowerKind::Spread,
                1 => PowerKind::Laser,
                2 => PowerKind::Homing,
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

    /// Renders distinct 32-bit AI Pixel-Art Alien Enemy ships: Dart Interceptor, Twin-Hull Bomber, Shielded Cruiser!
    fn draw_hd_enemy(&self, canvas: &mut PixelCanvas, e: &Enemy, hcx: f32, hcy: f32, s: f32) {
        let sx = s * 2.0;
        let flash = if e.flash > 0.0 {
            Some(rgb(255, 250, 240))
        } else {
            None
        };
        let kind_idx = match e.kind {
            EnemyKind::DartInterceptor => 0,
            EnemyKind::TwinBomber => 1,
            EnemyKind::ShieldedCruiser => 2,
        };
        draw_hd_space_enemy(canvas, hcx, hcy, s, kind_idx, self.t, flash);
        if e.kind == EnemyKind::ShieldedCruiser && e.shield_hp > 0 {
            canvas.radial_glow_hd(hcx as i32, (hcy + s * 0.44) as i32, (sx * 0.65) as i32, (s * 0.25) as i32, rgb(104, 224, 252), 0.28);
            let steps = 12;
            let mut prev: Option<(f32, f32)> = None;
            for i in 0..=steps {
                let a = 0.22 + (i as f32 / steps as f32) * (std::f32::consts::PI - 0.44);
                let px = hcx + a.cos() * sx * 0.66;
                let py = hcy + a.sin() * s * 0.60;
                if let Some((lx, ly)) = prev {
                    canvas.aa_line_hd(lx, ly, px, py, rgb(124, 238, 255), 0.90);
                }
                prev = Some((px, py));
            }
        }
    }

    /// Renders the massive 64-bit AI Pixel-Art Dreadnought Boss with live destructible wing plates & core!
    fn draw_boss_flagship(&self, canvas: &mut PixelCanvas, hcx: f32, hcy: f32, s: f32) {
        let sx = s * 2.0;
        let flash = if self.boss.flash_c > 0.0 || self.boss.flash_l > 0.0 || self.boss.flash_r > 0.0 {
            Some(rgb(255, 250, 240))
        } else {
            None
        };
        draw_hd_dreadnought(canvas, hcx, hcy, s * 1.18, self.t, flash);

        // Live left & right destructible armor plate overlays (or smoking blast craters once broken!)
        let lx = hcx - sx * 0.62;
        let rx = hcx + sx * 0.62;
        if self.boss.left_hp > 0 {
            let col = if self.boss.flash_l > 0.0 { rgb(255, 250, 240) } else { rgb(248, 178, 82) };
            canvas.stroke_ellipse_hd(lx as i32, (hcy + s * 0.14) as i32, (sx * 0.22) as i32, (s * 0.24) as i32, col);
        } else {
            canvas.fill_ellipse_hd(lx as i32, (hcy + s * 0.14) as i32, (sx * 0.22) as i32, (s * 0.22) as i32, rgb(14, 16, 24));
            if ((self.t * 10.0) as i32) % 2 == 0 {
                canvas.radial_glow_hd(lx as i32, (hcy + s * 0.12) as i32, (sx * 0.24) as i32, (s * 0.22) as i32, rgb(246, 146, 62), 0.38);
            }
        }
        if self.boss.right_hp > 0 {
            let col = if self.boss.flash_r > 0.0 { rgb(255, 250, 240) } else { rgb(248, 178, 82) };
            canvas.stroke_ellipse_hd(rx as i32, (hcy + s * 0.14) as i32, (sx * 0.22) as i32, (s * 0.24) as i32, col);
        } else {
            canvas.fill_ellipse_hd(rx as i32, (hcy + s * 0.14) as i32, (sx * 0.22) as i32, (s * 0.22) as i32, rgb(14, 16, 24));
            if ((self.t * 10.0) as i32) % 2 == 1 {
                canvas.radial_glow_hd(rx as i32, (hcy + s * 0.12) as i32, (sx * 0.24) as i32, (s * 0.22) as i32, rgb(246, 146, 62), 0.38);
            }
        }

        // Exposed Pulsing Reactor Core highlight (flares ice-cyan for ×2 damage once both wing plates fall!)
        if self.boss.left_hp <= 0 && self.boss.right_hp <= 0 {
            let pulse = 0.72 + 0.28 * (self.t * 11.0).sin();
            canvas.radial_glow_hd(hcx as i32, (hcy + s * 0.12) as i32, (sx * 0.48) as i32, (s * 0.42) as i32, rgb(104, 232, 255), 0.50 * pulse);
            canvas.stroke_ellipse_hd(hcx as i32, (hcy + s * 0.12) as i32, (sx * 0.32) as i32, (s * 0.28) as i32, rgb(134, 242, 255));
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
            HitAction::Custom(2) => self.on_key(Key::Action, sfx),
            HitAction::Custom(3) => self.on_key(Key::Alt, sfx),
            HitAction::Custom(4) => {
                if self.phase == Phase::Playing {
                    self.formation = self.formation.next();
                    sfx.play(SfxKind::Select);
                }
            }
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
                Key::Left => {
                    self.vx = if self.vx > 0.0 { -116.0 } else { (self.vx - 90.0).clamp(-168.0, 168.0) };
                }
                Key::Right => {
                    self.vx = if self.vx < 0.0 { 116.0 } else { (self.vx + 90.0).clamp(-168.0, 168.0) };
                }
                Key::Up => {
                    self.vy = if self.vy > 0.0 { -76.0 } else { (self.vy - 62.0).clamp(-106.0, 106.0) };
                }
                Key::Down => {
                    self.vy = if self.vy < 0.0 { 76.0 } else { (self.vy + 62.0).clamp(-106.0, 106.0) };
                }
                Key::Space => {
                    if self.nova_charge >= 100.0 && self.nova_t <= 0.0 {
                        self.nova_charge = 0.0;
                        self.nova_t = 1.50;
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
                        for &ang in &[-24.0f32, 0.0, 24.0] {
                            self.pshots.push(PShot {
                                x: self.px,
                                y: self.py - 8.0,
                                vx: ang,
                                vy: -145.0,
                                dmg: 1,
                                kind: self.weapon,
                                pierce: self.weapon == WeaponKind::PlasmaLaser,
                                alive: true,
                            });
                        }
                        sfx.play(SfxKind::Laser);
                    }
                }
                Key::Action => {
                    self.weapon = self.weapon.next();
                    sfx.play(SfxKind::Select);
                    self.push_popup_world(
                        self.px,
                        self.py - 14.0,
                        format!("ОРУЖИЕ: {}", self.weapon.label()),
                        self.theme.bg,
                        self.weapon.color(),
                    );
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
        self.zoom.step(dt);
        if self.show_help {
            return;
        }
        self.particles.step(dt);
        self.popups.step(dt);
        self.shake = (self.shake - dt * 3.8).max(0.0);

        if self.phase == Phase::Start {
            for e in &mut self.enemies {
                e.phase += dt * 2.2;
                e.x = e.base_x + e.phase.sin() * 12.0;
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
        self.missile_cd = (self.missile_cd - dt).max(0.0);
        self.nova_t = (self.nova_t - dt).max(0.0);

        // Smooth 8-way (including diagonal!) held-key steering + agile damping
        let (mx, my) = self.held.move_vec();
        if mx.hypot(my) > 0.1 {
            let accel = (dt * 15.0).clamp(0.0, 1.0);
            self.vx += (mx * 152.0 - self.vx) * accel;
            self.vy += (my * 98.0 - self.vy) * accel;
        } else {
            let damp = (1.0 - dt * 5.2).clamp(0.0, 1.0);
            self.vx *= damp;
            self.vy *= damp;
        }
        self.px = (self.px + self.vx * dt).clamp(16.0, self.world_w - 16.0);
        self.py = (self.py + self.vy * dt).clamp(36.0, 90.0);

        let wings = self.wingmen_positions();

        // Auto-cannons according to active WeaponKind (Spread / PlasmaLaser / Homing!)
        self.fire_cd -= dt;
        if self.fire_cd <= 0.0 && self.nova_t <= 0.0 {
            let lvl = self.weapon_lvl.clamp(1, 3);
            match self.weapon {
                WeaponKind::Spread => {
                    self.fire_cd = 0.18;
                    let fans: &[f32] = match lvl {
                        1 => &[-14.0, 0.0, 14.0],
                        2 => &[-26.0, -9.0, 9.0, 26.0],
                        _ => &[-34.0, -17.0, 0.0, 17.0, 34.0],
                    };
                    for &vx in fans {
                        self.pshots.push(PShot {
                            x: self.px + vx * 0.15,
                            y: self.py - 8.0,
                            vx,
                            vy: -140.0,
                            dmg: 1,
                            kind: WeaponKind::Spread,
                            pierce: false,
                            alive: true,
                        });
                    }
                }
                WeaponKind::PlasmaLaser => {
                    self.fire_cd = 0.22;
                    let dmg = 1 + lvl;
                    for &ox in &[-5.0f32, 5.0] {
                        self.pshots.push(PShot {
                            x: self.px + ox,
                            y: self.py - 9.0,
                            vx: 0.0,
                            vy: -175.0,
                            dmg,
                            kind: WeaponKind::PlasmaLaser,
                            pierce: true,
                            alive: true,
                        });
                    }
                }
                WeaponKind::Homing => {
                    self.fire_cd = 0.28;
                    let count = 1 + lvl;
                    for k in 0..count {
                        let off = (k as f32 - (count - 1) as f32 * 0.5) * 16.0;
                        self.pshots.push(PShot {
                            x: self.px + off * 0.4,
                            y: self.py - 7.0,
                            vx: off * 2.2,
                            vy: -88.0,
                            dmg: 2,
                            kind: WeaponKind::Homing,
                            pierce: false,
                            alive: true,
                        });
                    }
                }
            }
            for &(wx, wy) in &wings {
                self.pshots.push(PShot {
                    x: wx,
                    y: wy - 4.0,
                    vx: 0.0,
                    vy: -134.0,
                    dmg: 1,
                    kind: WeaponKind::Spread,
                    pierce: false,
                    alive: true,
                });
            }
        }

        // Nova Beam continuous erase & damage
        if self.nova_t > 0.0 {
            let beam_half = 14.0;
            for b in &mut self.eshots {
                if b.alive && (b.x - self.px).abs() <= beam_half && b.y < self.py {
                    b.alive = false;
                }
            }
            for i in 0..self.enemies.len() {
                if self.enemies[i].alive
                    && (self.enemies[i].x - self.px).abs() <= beam_half + 8.0
                    && self.enemies[i].y < self.py
                {
                    self.enemies[i].alive = false;
                    let ex = self.enemies[i].x;
                    let ey = self.enemies[i].y;
                    self.score += 130;
                    self.wave_kills += 1;
                    self.best = self.best.max(self.score);
                    self.particles.burst(
                        &mut self.rng,
                        ex,
                        ey,
                        14,
                        60.0,
                        rgb(104, 218, 246),
                        rgb(248, 208, 96),
                        0.0,
                    );
                }
            }
            if self.boss.active && self.boss.y > 4.0 && (self.boss.x - self.px).abs() < 34.0 {
                if ((self.t * 20.0) as i32) % 2 == 0 {
                    if self.boss.left_hp > 0 && self.px < self.boss.x - 6.0 {
                        self.boss.left_hp -= 1;
                        self.boss.flash_l = 0.08;
                    } else if self.boss.right_hp > 0 && self.px > self.boss.x + 6.0 {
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

        // Spawn wave enemies or Boss Dreadnought!
        if !self.boss.active && self.wave_kills >= 10 + self.wave * 3 {
            self.spawn_boss();
        }
        if !self.boss.active {
            self.spawn_cd -= dt;
            if self.spawn_cd <= 0.0 && self.enemies.len() < 10 {
                let roll = self.rng.range_usize(0, 100);
                let kind = if roll < 48 {
                    EnemyKind::DartInterceptor
                } else if roll < 78 {
                    EnemyKind::TwinBomber
                } else {
                    EnemyKind::ShieldedCruiser
                };
                let ex = self.rng.range_f32(22.0, self.world_w - 22.0);
                let (hp, sh, vy) = match kind {
                    EnemyKind::DartInterceptor => (2 + self.wave / 3, 0, 16.5 + self.wave as f32 * 1.4),
                    EnemyKind::TwinBomber => (5 + self.wave / 2, 0, 11.0 + self.wave as f32 * 1.0),
                    EnemyKind::ShieldedCruiser => (5 + self.wave / 2, 3 + self.wave / 2, 8.5 + self.wave as f32 * 0.8),
                };
                self.enemies.push(Enemy {
                    kind,
                    x: ex,
                    y: -8.0,
                    base_x: ex,
                    vy,
                    phase: self.rng.range_f32(0.0, 6.2),
                    hp,
                    shield_hp: sh,
                    fire_cd: self.rng.range_f32(0.9, 1.8),
                    telegraph: 0.0,
                    flash: 0.0,
                    alive: true,
                });
                self.spawn_cd = (1.05 - self.wave as f32 * 0.06).clamp(0.42, 1.05);
            }
        }

        // Update player shots (including Homing missiles!)
        for s in &mut self.pshots {
            if !s.alive {
                continue;
            }
            if s.kind == WeaponKind::Homing {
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
                        self.boss.x - 22.0
                    } else if self.boss.right_hp > 0 {
                        self.boss.x + 22.0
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
                    s.vx += (dx / len * 165.0 - s.vx) * (dt * 7.0).min(1.0);
                    s.vy += (dy / len * 165.0 - s.vy) * (dt * 7.0).min(1.0);
                }
            }
            s.x += s.vx * dt;
            s.y += s.vy * dt;
            if s.y < -12.0 || s.x < -14.0 || s.x > self.world_w + 14.0 {
                s.alive = false;
            }
        }

        // Player shots vs Enemies (respecting ShieldedCruiser energy shields!)
        let mut drops: Vec<(f32, f32)> = Vec::new();
        for s in &mut self.pshots {
            if !s.alive {
                continue;
            }
            for e in &mut self.enemies {
                if !e.alive {
                    continue;
                }
                let hit_r = match e.kind {
                    EnemyKind::DartInterceptor => 9.0,
                    EnemyKind::TwinBomber => 11.5,
                    EnemyKind::ShieldedCruiser => 12.0,
                };
                if (s.x - e.x).abs() < hit_r && (s.y - e.y).abs() < hit_r {
                    if !s.pierce {
                        s.alive = false;
                    }
                    if e.shield_hp > 0 {
                        e.shield_hp -= s.dmg;
                        e.flash = 0.08;
                        self.particles.burst(
                            &mut self.rng,
                            s.x,
                            s.y,
                            5,
                            36.0,
                            rgb(104, 224, 252),
                            rgb(244, 250, 255),
                            0.0,
                        );
                    } else {
                        e.hp -= s.dmg;
                        e.flash = 0.08;
                        if e.hp <= 0 {
                            e.alive = false;
                            self.wave_kills += 1;
                            let pts = match e.kind {
                                EnemyKind::DartInterceptor => 100,
                                EnemyKind::TwinBomber => 160,
                                EnemyKind::ShieldedCruiser => 220,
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
                                62.0,
                                rgb(248, 208, 96),
                                rgb(234, 86, 104),
                                0.0,
                            );
                        }
                    }
                    if !s.pierce {
                        break;
                    }
                }
            }
        }
        for (dx, dy) in drops {
            self.maybe_drop_powerup(dx, dy);
        }

        // Player shots vs Dreadnought Boss destructible plates & reactor core
        let mut turret_popups: Vec<(f32, f32, &'static str)> = Vec::new();
        if self.boss.active {
            self.boss.flash_l = (self.boss.flash_l - dt).max(0.0);
            self.boss.flash_r = (self.boss.flash_r - dt).max(0.0);
            self.boss.flash_c = (self.boss.flash_c - dt).max(0.0);
            self.boss.y += (21.0 - self.boss.y) * (dt * 2.5).min(1.0);
            self.boss.x += self.boss.vx * dt;
            if self.boss.x < 44.0 {
                self.boss.x = 44.0;
                self.boss.vx = self.boss.vx.abs();
            } else if self.boss.x > self.world_w - 44.0 {
                self.boss.x = self.world_w - 44.0;
                self.boss.vx = -self.boss.vx.abs();
            }

            let bx = self.boss.x;
            let by = self.boss.y;
            for s in &mut self.pshots {
                if !s.alive || (s.y - by).abs() > 14.0 {
                    continue;
                }
                if self.boss.left_hp > 0 && (s.x - (bx - 22.0)).abs() < 12.0 {
                    s.alive = false;
                    self.boss.left_hp -= s.dmg;
                    self.boss.flash_l = 0.08;
                    if self.boss.left_hp <= 0 {
                        self.score += 280;
                        turret_popups.push((bx - 22.0, by + 6.0, "ЛЕВАЯ ПЛИТА СНЕСЕНА! +280"));
                        sfx.play(SfxKind::Crash);
                    }
                } else if self.boss.right_hp > 0 && (s.x - (bx + 22.0)).abs() < 12.0 {
                    s.alive = false;
                    self.boss.right_hp -= s.dmg;
                    self.boss.flash_r = 0.08;
                    if self.boss.right_hp <= 0 {
                        self.score += 280;
                        turret_popups.push((bx + 22.0, by + 6.0, "ПРАВАЯ ПЛИТА СНЕСЕНА! +280"));
                        sfx.play(SfxKind::Crash);
                    }
                } else if self.boss.core_hp > 0 && (s.x - bx).abs() < 13.0 {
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

            if self.boss.telegraph > 0.0 {
                self.boss.telegraph -= dt;
                if self.boss.telegraph <= 0.0 {
                    if self.boss.left_hp > 0 {
                        for &vx in &[-24.0f32, 0.0, 24.0] {
                            self.eshots.push(EShot { x: bx - 22.0, y: by + 10.0, vx, vy: 58.0, alive: true });
                        }
                    }
                    if self.boss.right_hp > 0 {
                        for &vx in &[-24.0f32, 0.0, 24.0] {
                            self.eshots.push(EShot { x: bx + 22.0, y: by + 10.0, vx, vy: 58.0, alive: true });
                        }
                    }
                    let dx = self.px - bx;
                    let dy = self.py - (by + 10.0);
                    let len = dx.hypot(dy).max(1.0);
                    self.eshots.push(EShot {
                        x: bx,
                        y: by + 10.0,
                        vx: dx / len * 68.0,
                        vy: dy / len * 68.0,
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
                self.score += 850;
                self.best = self.best.max(self.score);
                self.hp = (self.hp + 1).min(3);
                self.nova_charge = 100.0;
                sfx.play(SfxKind::Win);
                self.particles.burst(&mut self.rng, bx, by, 48, 92.0, rgb(248, 208, 96), rgb(234, 86, 104), 0.0);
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
            self.particles.burst(&mut self.rng, tx, ty, 22, 68.0, rgb(248, 208, 96), rgb(234, 86, 104), 0.0);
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
            let amp = match e.kind {
                EnemyKind::DartInterceptor => 20.0,
                EnemyKind::TwinBomber => 10.0,
                EnemyKind::ShieldedCruiser => 7.0,
            };
            e.x = (e.base_x + e.phase.sin() * amp).clamp(16.0, self.world_w - 16.0);

            if e.telegraph > 0.0 {
                e.telegraph -= dt;
                if e.telegraph <= 0.0 {
                    match e.kind {
                        EnemyKind::TwinBomber => {
                            for &vx in &[-22.0f32, 0.0, 22.0] {
                                self.eshots.push(EShot { x: e.x, y: e.y + 6.0, vx, vy: 58.0, alive: true });
                            }
                        }
                        EnemyKind::ShieldedCruiser => {
                            for &vx in &[-14.0f32, 14.0] {
                                self.eshots.push(EShot { x: e.x + vx * 0.3, y: e.y + 6.0, vx, vy: 64.0, alive: true });
                            }
                        }
                        EnemyKind::DartInterceptor => {
                            let dx = px - e.x;
                            let dy = py - e.y;
                            let len = dx.hypot(dy).max(1.0);
                            self.eshots.push(EShot {
                                x: e.x,
                                y: e.y + 5.0,
                                vx: dx / len * 62.0,
                                vy: dy / len * 62.0,
                                alive: true,
                            });
                        }
                    }
                    e.fire_cd = self.rng.range_f32(1.4, 2.2);
                }
            } else {
                e.fire_cd -= dt;
                if e.fire_cd <= 0.0 && e.y > 8.0 && e.y < 68.0 {
                    e.telegraph = 0.48;
                }
            }

            if (e.x - px).abs() < 11.0 && (e.y - py).abs() < 10.0 {
                e.alive = false;
                hit_ev = Some((
                    "Таран вражеского корабля",
                    "Уходи в стороны [WASD / стрелки] и меняй оружие [E] под волну!",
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
            if self.formation == Formation::Shield {
                let mut blocked = false;
                for &(wx, wy) in &wings {
                    if (b.x - wx).abs() < 8.0 && (b.y - wy).abs() < 7.0 {
                        blocked = true;
                        break;
                    }
                }
                if blocked {
                    b.alive = false;
                    self.nova_charge = (self.nova_charge + 4.0).min(100.0);
                    self.particles.burst(&mut self.rng, b.x, b.y, 6, 32.0, rgb(104, 218, 246), rgb(244, 248, 252), 0.0);
                    continue;
                }
            }
            if (b.x - px).abs() < 8.0 && (b.y - py).abs() < 7.2 {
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
            } else if (p.x - px).abs() < 12.0 && (p.y - py).abs() < 11.0 {
                p.alive = false;
                picked.push((p.kind, p.x, p.y));
            }
        }
        for (pk, x, y) in picked {
            sfx.play(SfxKind::Coin);
            self.score += 120;
            self.best = self.best.max(self.score);
            match pk {
                PowerKind::Spread => {
                    self.weapon = WeaponKind::Spread;
                    self.weapon_lvl = (self.weapon_lvl + 1).min(3);
                    self.push_popup_world(x, y - 6.0, format!("ВЕЕР УР.{}!", self.weapon_lvl), self.theme.bg, WeaponKind::Spread.color());
                }
                PowerKind::Laser => {
                    self.weapon = WeaponKind::PlasmaLaser;
                    self.weapon_lvl = (self.weapon_lvl + 1).min(3);
                    self.push_popup_world(x, y - 6.0, format!("ПЛАЗМА-ЛАЗЕР УР.{}!", self.weapon_lvl), self.theme.bg, WeaponKind::PlasmaLaser.color());
                }
                PowerKind::Homing => {
                    self.weapon = WeaponKind::Homing;
                    self.weapon_lvl = (self.weapon_lvl + 1).min(3);
                    self.push_popup_world(x, y - 6.0, format!("САМОНАВЕДЕНИЕ УР.{}!", self.weapon_lvl), self.theme.bg, WeaponKind::Homing.color());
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
        let (sx_hd, sy_hd) = shake_offset_hd(self.shake, self.t, st.scale);

        // 1. 64-Bit Deep Space Backdrop (Volumetric Nebula + Phong Ringed Planet + 3-Depth Stars!)
        draw_hd_space_backdrop(canvas, st.top_px, st.bot_px, self.t * 36.0, self.t);

        // 2. Volumetric Nova Beam Mega-Laser!
        let hx = st.hpx_x(self.px) + sx_hd;
        let hy = st.hpx_y(self.py) + sy_hd;
        if self.nova_t > 0.0 {
            let bw = (st.hlen_x(26.0)).clamp(12.0, 52.0) as i32;
            let core = (bw / 2).max(4);
            let h_beam = (hy as i32 - st.top_px).max(1);
            canvas.fill_rect_alpha_hd(hx as i32 - bw, st.top_px, bw * 2, h_beam, rgb(64, 186, 246), 0.25);
            canvas.fill_rect_grad_h_hd(hx as i32 - bw / 2, st.top_px, bw, h_beam, rgb(76, 206, 250), rgb(134, 236, 255));
            canvas.fill_rect_hd(hx as i32 - core / 2, st.top_px, core, h_beam, rgb(248, 254, 255));
        }

        // 3. Multi-Turret HD Dreadnought Boss
        if self.boss.active {
            let bx = st.hpx_x(self.boss.x) + sx_hd;
            let by = st.hpx_y(self.boss.y) + sy_hd;
            let bs = st.entity_size(0.24);
            self.draw_boss_flagship(canvas, bx, by, bs);
            if self.boss.telegraph > 0.0 {
                draw_telegraph(
                    canvas,
                    th,
                    st.cell_x(self.boss.x),
                    st.cell_y(self.boss.y + 12.0),
                    1.0 - self.boss.telegraph / 0.55,
                );
            }
            let tot = (self.boss.left_hp.max(0) + self.boss.right_hp.max(0) + self.boss.core_hp.max(0)) as f32;
            let bar_w = (canvas.hdw as i32 / 3).clamp(56, 196);
            let bar_x = (canvas.hdw as i32 - bar_w) / 2;
            draw_bar_hd(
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

        // 4. Distinct 32-Bit HD Enemy Ships
        let e_base_s = st.entity_size(0.145);
        for e in &self.enemies {
            if !e.alive {
                continue;
            }
            let ex = st.hpx_x(e.x) + sx_hd;
            let ey = st.hpx_y(e.y) + sy_hd;
            let es = match e.kind {
                EnemyKind::DartInterceptor => e_base_s * 0.90,
                EnemyKind::TwinBomber => e_base_s * 1.10,
                EnemyKind::ShieldedCruiser => e_base_s * 1.20,
            };
            self.draw_hd_enemy(canvas, e, ex, ey, es);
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

        // 5. 32-Bit AI Glowing Power-Up Core Capsules (`SpacePowerCore`)
        let pu_s = (st.h_px * 0.085).clamp(6.5, 10.0);
        for p in &self.powerups {
            if !p.alive {
                continue;
            }
            let px = st.hpx_x(p.x) + sx_hd;
            let py = st.hpx_y(p.y) + sy_hd;
            let (col, tag) = match p.kind {
                PowerKind::Spread => (WeaponKind::Spread.color(), "В"),
                PowerKind::Laser => (WeaponKind::PlasmaLaser.color(), "Л"),
                PowerKind::Homing => (WeaponKind::Homing.color(), "Р"),
                PowerKind::Shield => (rgb(104, 216, 152), "Щ"),
            };
            draw_hd_space_enemy(canvas, px, py, pu_s, 3, self.t, None);
            canvas.put_text((st.cell_x(p.x) + 2).min(canvas.w.saturating_sub(2)), st.cell_y(p.y), tag, th.bg, Some(col), true);
        }

        // 6. Crisp HD Player & Enemy Shots
        for s in &self.pshots {
            if !s.alive {
                continue;
            }
            let x = st.hpx_x(s.x) + sx_hd;
            let y = st.hpx_y(s.y) + sy_hd;
            match s.kind {
                WeaponKind::Homing => {
                    let tx = st.hpx_x(s.x - s.vx * 0.04) + sx_hd;
                    let ty = st.hpx_y(s.y - s.vy * 0.04) + sy_hd;
                    canvas.aa_line_hd(tx, ty, x, y, rgb(248, 178, 68), 0.95);
                    canvas.fill_sphere_hd(x as i32, y as i32, 2.0, rgb(252, 218, 96), rgb(255, 255, 240), rgb(236, 118, 56), Some(HD_OUTLINE));
                }
                WeaponKind::PlasmaLaser => {
                    let bh = (st.h_px * 0.085).clamp(4.0, 10.0) as i32;
                    canvas.radial_glow_hd(x as i32, y as i32, 5, bh / 2 + 2, rgb(104, 236, 174), 0.32);
                    canvas.fill_rect_hd(x as i32 - 1, y as i32 - bh / 2, 3, bh, rgb(104, 236, 174));
                    canvas.fill_rect_hd(x as i32, y as i32 - bh / 2, 1, bh, rgb(248, 255, 250));
                }
                WeaponKind::Spread => {
                    let bh = (st.h_px * 0.05).clamp(3.0, 6.0) as i32;
                    canvas.fill_rect_hd(x as i32 - 1, y as i32 - bh / 2, 2, bh, rgb(124, 232, 252));
                    canvas.set_hd(x as i32, y as i32 - bh / 2, rgb(248, 254, 255));
                }
            }
        }
        let er = (st.h_px * 0.025).clamp(1.8, 3.2);
        for b in &self.eshots {
            if !b.alive {
                continue;
            }
            let x = st.hpx_x(b.x) + sx_hd;
            let y = st.hpx_y(b.y) + sy_hd;
            canvas.radial_glow_hd(x as i32, y as i32, (er * 3.0) as i32, (er * 1.8) as i32, rgb(238, 86, 104), 0.32);
            canvas.fill_sphere_hd(x as i32, y as i32, er, rgb(238, 86, 104), rgb(255, 242, 232), rgb(146, 34, 52), Some(HD_OUTLINE));
        }

        // 7. Mini HD Wingman Drones & Sleek 64-Bit HD Starfighter Hero (`14.5%` stage height!)
        let wing_s = st.entity_size(0.085);
        let hero_s = st.entity_size(0.145);
        for &(wx, wy) in &self.wingmen_positions() {
            let wxh = st.hpx_x(wx) + sx_hd;
            let wyh = st.hpx_y(wy) + sy_hd;
            if self.formation == Formation::Shield {
                canvas.aa_line_hd(hx, hy, wxh, wyh, rgb(104, 224, 252), 0.35);
            }
            draw_hd_starfighter(
                canvas,
                wxh,
                wyh,
                wing_s,
                rgb(218, 238, 252),
                rgb(64, 118, 174),
                rgb(104, 232, 252),
                0.75,
                self.t,
                false,
                None,
            );
        }

        let blink_hide = self.invuln_t > 0.0 && ((self.t * 18.0) as i32 % 2 == 0);
        if !blink_hide {
            if self.shield {
                let sr = hero_s * 0.85;
                canvas.radial_glow_hd(hx as i32, hy as i32, (sr * 2.2) as i32, (sr * 1.2) as i32, rgb(104, 224, 168), 0.22);
                canvas.stroke_ellipse_hd(hx as i32, hy as i32, (sr * 2.0) as i32, sr as i32, rgb(104, 232, 174));
            }
            let flash = if self.hit_flash > 0.0 {
                Some(rgb(252, 248, 240))
            } else {
                None
            };
            let thrust = if self.vy < -10.0 { 1.35 } else { 0.85 };
            draw_hd_starfighter(
                canvas,
                hx,
                hy,
                hero_s,
                rgb(242, 248, 255),
                rgb(68, 122, 184),
                self.weapon.color(),
                thrust,
                self.t,
                false,
                flash,
            );
        }

        // Nova charge gauge neatly under starfighter
        let gw = (hero_s * 2.6).round() as i32;
        draw_bar_hd(
            canvas,
            hx as i32 - gw / 2,
            ((hy + hero_s * 0.85) as i32).min(st.bot_px - 3),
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

        // 8. HD Particles & Popups
        self.particles.render(canvas, &st, sx_hd, sy_hd);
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
            ("ПУШКА", format!("{} Ур.{}", self.weapon.label(), self.weapon_lvl), self.weapon.color()),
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
                ActionBtn::normal("E", self.weapon.label(), self.weapon.color()),
                ActionBtn::normal("X", if self.missile_cd <= 0.05 { "Ракеты" } else { "Зарядка..." }, th.warn),
                ActionBtn::normal("1-3", self.formation.label(), th.good),
            ],
            Phase::GameOver => vec![
                ActionBtn::primary("Space", "Ещё раз", th.good),
                ActionBtn::normal("Tab", "Другая игра", th.accent2),
            ],
        };
        draw_action_buttons(canvas, th, &btns);

        // 10. Overlays
        if self.phase == Phase::Start {
            let hero_top_row = ((hy - hero_s * 0.9).max(6.0) as usize) / 2;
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
                "Управляй звёздным истребителем, меняй оружие [E] и круши Дредноутов!",
                &[
                    ("✦ ПУШКИ [E]", rgb(104, 224, 252), "Веер (В) · Пробивной Лазер (Л) · Самонаведение (Р)"),
                    ("★ НОВА-ЛУЧ", rgb(248, 208, 96), "Заряжается от фрагов — [Space] на 100% жжёт всё!"),
                    ("◈ ДРЕДНОУТ", rgb(234, 86, 104), "Снеси левую и правую бронеплиты, затем бей ядро!"),
                ],
                &[
                    ("WASD / ←→↑↓", "Полёт и уклонение"),
                    ("E / F", "Переключить оружие (Веер / Плазма / Ракеты)"),
                    ("Space / X", "Нова-луч (на 100%) / Залп ракет [X]"),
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
                    "• [E / F] переключает оружие: Веер, Пробивной Плазма-лазер, Самонаводящиеся ракеты.",
                    "• Капсулы [В / Л / Р] прокачивают оружие до 3 уровня, [Щ] даёт энергощит или ремонт +1 ♥.",
                    "• [1] Широкий строй · [2] Клин (фокус) · [3] Щит (ведомые дроны сбивают вражеские пули!).",
                    "• [Space] на 100% активирует Нова-луч; [X / C] запускает 4 самонаводящиеся ракеты.",
                    "• Крейсеры носят лобовой энергощит; у Босса-Дредноута ломай боковые плиты для ×2 урона по ядру!",
                ],
            );
        }
    }

    fn render_scene(&self, scene: &mut AsciiScene) {
        let th = self.theme;
        let lang = self.lang;
        scene.bg = rgb(7, 9, 18);

        let to_3d = |wx: f32, wy: f32, y: f32| -> Vec3 {
            let x3 = ((wx / self.world_w.max(1.0)) - 0.5) * 14.4;
            let z3 = ((wy / 100.0) - 0.5) * 10.6;
            Vec3::new(x3, y, z3)
        };
        let hero_pos = to_3d(self.px, self.py, 0.45);

        // 1. 3D Angled Starfield Canyon Camera
        let mut cam = Camera3D::top_down_3d();
        cam.yaw = 0.06;
        cam.pitch = 0.94;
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

        // 2. Deep-Space Rim Lighting + Thruster PointLight
        scene.light_rig.key_dir = Vec3::new(-0.40, 0.84, 0.36).normalize();
        scene.light_rig.key_color = rgb(216, 232, 255);
        scene.light_rig.key_intensity = 0.90;
        scene.light_rig.ambient_color = rgb(44, 58, 96);
        scene.light_rig.ambient_intensity = 0.28;
        scene.light_rig.shadow_tint = rgb(20, 24, 42);

        let thrust_pos = hero_pos.add(Vec3::new(0.0, -0.05, 0.95));
        let w_col = self.weapon.color();
        scene.add_light(PointLight {
            pos: thrust_pos,
            color: w_col,
            radius: 4.8,
            intensity: 1.45,
        });
        scene.emit_world_glow(thrust_pos, 1.35, rgb(252, 186, 84), 0.30);

        // 3. 3D Scrolling Starfield, Distant Ringed Planet & Flanking Space Canyon Ridges!
        const STAR_GLYPHS: &[u8] = b".+*";
        for i in 0..76 {
            let fi = i as f32;
            let sx = ((fi * 3.73).sin()) * 9.0;
            let speed = 2.4 + (i % 3) as f32 * 1.6;
            let sz = ((fi * 1.91 + self.t * speed).rem_euclid(13.5)) - 7.0;
            let sy = -1.9 + (i % 3) as f32 * 0.45;
            let col = match i % 4 {
                0 => rgb(156, 206, 248),
                1 => rgb(246, 212, 138),
                2 => rgb(186, 152, 238),
                _ => rgb(120, 142, 178),
            };
            emit_glyph_3d(scene, Vec3::new(sx, sy, sz), STAR_GLYPHS[i % 3], col, 0.72, 195, 0.0, 0.0);
        }

        // Distant glowing ringed gas giant planet in upper-left nebula
        let planet_pos = Vec3::new(-4.8, -1.4, -5.2);
        let planet = mesh_sphere(1.25, 64, rgb(128, 108, 196), MaterialRamp::Stone, 0.24);
        scene.emit_mesh(&planet, planet_pos, self.t * 0.15, 1.0, 0.80, None);
        emit_ring_3d(scene, planet_pos, 2.2, 1.05, 22, b'~', rgb(238, 186, 118), 0.78, 195);
        scene.emit_world_glow(planet_pos, 2.6, rgb(146, 116, 216), 0.18);

        // Canyon side cliffs & illuminated warp-lane grid scrolling past
        let cliff_step = 0.88f32;
        let c_off = (self.t * 3.8).rem_euclid(cliff_step);
        let c_base = (self.t * 3.8).div_euclid(cliff_step) as i32;
        for iz in -7..=7 {
            let z = iz as f32 * cliff_step + c_off;
            let idx = iz - c_base;
            let is_rib = idx.rem_euclid(3) == 0;
            for side in [-1.0f32, 1.0] {
                let ridge_h = 2 + ((idx.wrapping_mul(17) + if side > 0.0 { 3 } else { 0 }).abs() % 3);
                let is_beacon = idx.rem_euclid(4) == 0;
                for hy in 0..ridge_h {
                    let top = hy == ridge_h - 1;
                    scene.emit_world_cell(WorldCell {
                        pos: Vec3::new(side * (7.2 + hy as f32 * 0.34), -0.7 + hy as f32 * 0.56, z),
                        normal: Vec3::new(-side * 0.85, 0.52, 0.0).normalize(),
                        base_color: if top && is_beacon {
                            rgb(104, 218, 252)
                        } else {
                            rgb(68, 82, 122)
                        },
                        ramp: if top && is_beacon { MaterialRamp::Emissive } else { MaterialRamp::Masonry },
                        emissive: if top && is_beacon { 0.88 } else { 0.14 },
                        glyph_override: if top && is_beacon { Some(b'*') } else { None },
                        scale_mul: 1.0,
                    });
                }
            }
            // Illuminated warp lane floor grid
            for gx in -5..=5 {
                let x = gx as f32 * 1.24;
                scene.emit_world_cell(WorldCell {
                    pos: Vec3::new(x, -1.05, z),
                    normal: Vec3::UP,
                    base_color: if is_rib { rgb(68, 92, 138) } else { rgb(46, 62, 96) },
                    ramp: MaterialRamp::Stone,
                    emissive: if is_rib { 0.20 } else { 0.10 },
                    glyph_override: if is_rib { Some(b'-') } else { Some(b'.') },
                    scale_mul: 0.88,
                });
            }
        }

        // 4. Nova Mega-Beam Energy Column
        if self.nova_t > 0.0 {
            let beam_top = Vec3::new(hero_pos.x, 0.55, -6.2);
            let beam_bot = hero_pos.add(Vec3::new(0.0, 0.1, -0.6));
            scene.add_light(PointLight {
                pos: Vec3::new(hero_pos.x, 1.2, (beam_top.z + beam_bot.z) * 0.5),
                color: rgb(118, 236, 255),
                radius: 7.5,
                intensity: 2.0,
            });
            for dx in [-0.42f32, 0.0, 0.42] {
                let col = if dx == 0.0 { rgb(248, 254, 255) } else { rgb(98, 224, 255) };
                emit_line_3d(
                    scene,
                    beam_bot.add(Vec3::new(dx, 0.0, 0.0)),
                    beam_top.add(Vec3::new(dx, 0.0, 0.0)),
                    18,
                    if dx == 0.0 { b'#' } else { b'|' },
                    col,
                    1.15,
                    255,
                );
            }
            scene.emit_world_glow(Vec3::new(hero_pos.x, 0.5, -1.8), 2.8, rgb(104, 228, 255), 0.36);
        }

        // 5. Dreadnought Boss (`mesh_box` destructible wings + `mesh_sphere` reactor core!)
        if self.boss.active {
            let bp = to_3d(self.boss.x, self.boss.y, 0.55);
            let exposed = self.boss.left_hp <= 0 && self.boss.right_hp <= 0;
            let core_col = if self.boss.flash_c > 0.0 {
                rgb(255, 252, 242)
            } else if exposed {
                rgb(112, 238, 255)
            } else {
                rgb(242, 92, 108)
            };
            let core = mesh_sphere(0.82, 56, core_col, MaterialRamp::Emissive, 0.72);
            scene.emit_mesh(&core, bp, self.t * 1.4, 1.0, 0.85, None);
            scene.add_light(PointLight {
                pos: bp.add(Vec3::new(0.0, 0.8, 0.2)),
                color: core_col,
                radius: 6.2,
                intensity: 1.65,
            });
            scene.emit_world_glow(bp, 2.2, core_col, 0.32);

            if self.boss.left_hp > 0 {
                let lc = if self.boss.flash_l > 0.0 { rgb(255, 250, 240) } else { rgb(232, 146, 74) };
                let wing = mesh_box(1.5, 0.65, 1.25, 3, lc, MaterialRamp::Metal, 0.24);
                scene.emit_mesh(&wing, bp.add(Vec3::new(-1.85, 0.0, 0.15)), 0.0, 1.0, 0.84, None);
            }
            if self.boss.right_hp > 0 {
                let rc = if self.boss.flash_r > 0.0 { rgb(255, 250, 240) } else { rgb(232, 146, 74) };
                let wing = mesh_box(1.5, 0.65, 1.25, 3, rc, MaterialRamp::Metal, 0.24);
                scene.emit_mesh(&wing, bp.add(Vec3::new(1.85, 0.0, 0.15)), 0.0, 1.0, 0.84, None);
            }
        }

        // 6. Enemy Fleet Waves (`mesh_drone` / `mesh_starfighter` / `mesh_box` cruisers)
        for e in self.enemies.iter().filter(|e| e.alive).take(10) {
            let ep = to_3d(e.x, e.y, 0.45);
            let tint = if e.flash > 0.0 { Some(rgb(255, 250, 240)) } else { None };
            match e.kind {
                EnemyKind::DartInterceptor => {
                    let m = mesh_drone(self.t + e.phase, rgb(236, 98, 114), rgb(255, 224, 114));
                    scene.emit_mesh(&m, ep, 0.0, 0.92, 0.84, tint);
                }
                EnemyKind::TwinBomber => {
                    let m = mesh_starfighter(0.0, rgb(238, 138, 78), rgb(255, 226, 118));
                    scene.emit_mesh(&m, ep, 0.0, 0.68, 0.78, tint);
                }
                EnemyKind::ShieldedCruiser => {
                    let m = mesh_box(1.15, 0.55, 0.95, 3, rgb(164, 118, 228), MaterialRamp::Metal, 0.22);
                    scene.emit_mesh(&m, ep, 0.0, 1.0, 0.82, tint);
                    if e.shield_hp > 0 {
                        emit_ring_3d(scene, ep.add(Vec3::new(0.0, 0.1, 0.25)), 0.95, 0.65, 10, b'=', rgb(112, 236, 255), 0.85, 235);
                        scene.emit_world_glow(ep, 1.2, rgb(104, 228, 255), 0.22);
                    }
                }
            }
            if e.telegraph > 0.0 {
                emit_glyph_3d(scene, ep.add(Vec3::new(0.0, 0.65, 0.0)), b'!', rgb(255, 226, 102), 1.15, 255, 0.55, 0.24);
            }
        }

        // 7. Powerups + Player Plasma Bolts + Enemy Orbs
        for p in self.powerups.iter().filter(|p| p.alive) {
            let pp = to_3d(p.x, p.y, 0.50);
            let (col, ch) = match p.kind {
                PowerKind::Spread => (WeaponKind::Spread.color(), b'S'),
                PowerKind::Laser => (WeaponKind::PlasmaLaser.color(), b'L'),
                PowerKind::Homing => (WeaponKind::Homing.color(), b'H'),
                PowerKind::Shield => (rgb(104, 224, 168), b'+'),
            };
            let orb = mesh_sphere(0.30, 16, col, MaterialRamp::Emissive, 0.78);
            scene.emit_mesh(&orb, pp, self.t * 3.0, 1.0, 0.78, None);
            emit_glyph_3d(scene, pp.add(Vec3::new(0.0, 0.45, 0.0)), ch, rgb(255, 252, 240), 1.05, 255, 0.85, 0.28);
        }
        for s in self.pshots.iter().filter(|s| s.alive).take(48) {
            let sp = to_3d(s.x, s.y, 0.50);
            let (ch, col) = match s.kind {
                WeaponKind::Spread => (b'|', rgb(124, 232, 252)),
                WeaponKind::PlasmaLaser => (b'#', rgb(104, 238, 174)),
                WeaponKind::Homing => (b'*', rgb(252, 214, 96)),
            };
            emit_glyph_3d(scene, sp, ch, col, 0.92, 255, 0.48, 0.20);
        }
        for b in self.eshots.iter().filter(|b| b.alive).take(48) {
            let bp = to_3d(b.x, b.y, 0.50);
            emit_glyph_3d(scene, bp, b'@', rgb(246, 92, 112), 0.95, 255, 0.62, 0.26);
        }

        // 8. Wingmen Drones & Banking 3D Player Starfighter
        for &(wx, wy) in &self.wingmen_positions() {
            let wp = to_3d(wx, wy, 0.42);
            if self.formation == Formation::Shield {
                emit_line_3d(scene, hero_pos, wp, 4, b':', rgb(104, 224, 252), 0.65, 160);
            }
            let wmesh = mesh_drone(self.t * 1.2, rgb(188, 228, 252), rgb(104, 236, 255));
            scene.emit_mesh(&wmesh, wp, std::f32::consts::PI, 0.62, 0.78, None);
        }

        let blink_hide = self.invuln_t > 0.0 && ((self.t * 18.0) as i32 % 2 == 0);
        if !blink_hide {
            let bank = (-self.vx / 170.0).clamp(-0.55, 0.55);
            let hull = if self.hit_flash > 0.0 { rgb(255, 250, 240) } else { rgb(228, 240, 255) };
            let ship = mesh_starfighter(bank, hull, w_col);
            scene.emit_mesh(&ship, hero_pos, std::f32::consts::PI, 0.98, 0.80, None);
            if self.shield {
                emit_ring_3d(scene, hero_pos, 1.05, 1.05, 14, b'+', rgb(104, 232, 174), 0.84, 230);
            }
        }

        emit_world_particles_3d(&self.particles, scene, |wx, wy| to_3d(wx, wy, 0.55));

        // 9. Playfield Click Target (BEFORE HUD buttons!)
        scene.push_hit(HitRegion {
            x: 0.0,
            y: 0.08,
            w: 1.0,
            h: 0.82,
            action: HitAction::Custom(1),
            hover_label: Some(tr(lang, "Огонь / Нова", "Fire / Nova").to_string()),
        });

        // 10. Bilingual Top Bar & Boss HP Bar
        let top_left = format!("SPACE BLASTER  {}", hp_hearts(self.hp, 3));
        let top_center = format!(
            "{}: {}  ·  {}: {}  ·  {} Lv.{}  ·  NOVA {}%",
            tr(lang, "Очки", "Score"),
            fmt_num(self.score),
            tr(lang, "Волна", "Wave"),
            self.wave,
            self.weapon.label_lang(lang),
            self.weapon_lvl,
            self.nova_charge as i32
        );
        let top_right = format!(
            "{} {}  ·  {}%",
            tr(lang, "Рекорд:", "Best:"),
            fmt_num(self.best),
            (self.zoom.cur * 100.0).round() as i32
        );
        CardHud::top_bar(scene, th, top_left, top_center, top_right);

        if self.boss.active {
            let tot = (self.boss.left_hp.max(0) + self.boss.right_hp.max(0) + self.boss.core_hp.max(0)) as f32;
            let frac = (tot / self.boss.max_total_hp.max(1) as f32).clamp(0.0, 1.0);
            scene.hud_box(HudBox {
                x: 0.30,
                y: 0.088,
                w: 0.40,
                h: 0.016,
                bg: rgb(22, 28, 42),
                border: None,
                alpha: 0.90,
                radius: 3.0,
            });
            if frac > 0.01 {
                scene.hud_box(HudBox {
                    x: 0.30,
                    y: 0.088,
                    w: 0.40 * frac,
                    h: 0.016,
                    bg: rgb(242, 92, 108),
                    border: None,
                    alpha: 0.96,
                    radius: 3.0,
                });
            }
            scene.hud_text(HudText {
                x: 0.50,
                y: 0.125,
                text: tr(lang, "⚠ БОСС · ДРЕДНОУТ", "⚠ BOSS · DREADNOUGHT").to_string(),
                color: th.warn,
                size: 12.5,
                bold: true,
                align: HudAlign::Center,
            });
        }

        // Bottom Dock + Clickable Fire / Bomb / Weapon / Formation / Restart Buttons
        draw_bottom_dock_3d(scene, th);
        let by = 0.917;
        let bh = 0.056;
        scene.hud_button(
            0.025,
            by,
            0.22,
            bh,
            if self.nova_charge >= 100.0 {
                tr(lang, "★ НОВА-ЛУЧ [Space]", "★ NOVA BEAM [Space]")
            } else {
                tr(lang, "✦ ЗАЛП [Space]", "✦ FIRE [Space]")
            },
            HitAction::Custom(1),
            if self.nova_charge >= 100.0 { th.gold } else { th.accent },
            self.nova_charge >= 100.0 || self.nova_t > 0.0,
        );
        scene.hud_button(
            0.255,
            by,
            0.19,
            bh,
            if self.missile_cd <= 0.05 {
                tr(lang, "✦ БОМБА/РАКЕТЫ [X]", "✦ BOMB/MISSILES [X]")
            } else {
                tr(lang, "✦ ЗАРЯДКА...", "✦ RELOADING...")
            },
            HitAction::Custom(3),
            th.warn,
            self.missile_cd <= 0.05,
        );
        scene.hud_button(
            0.455,
            by,
            0.16,
            bh,
            format!("▸ {} [E]", self.weapon.label_lang(lang)),
            HitAction::Custom(2),
            w_col,
            false,
        );
        scene.hud_button(
            0.625,
            by,
            0.14,
            bh,
            format!("◈ {} [1-3]", self.formation.label_lang(lang)),
            HitAction::Custom(4),
            th.good,
            false,
        );
        scene.hud_button(
            0.775,
            by,
            0.135,
            bh,
            tr(lang, "↻ ЗАНОВО [R]", "↻ RESTART [R]"),
            HitAction::Custom(5),
            th.muted,
            false,
        );
        scene.hud_button(
            0.920,
            by,
            0.055,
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
                    "[WASD / Стрелки] Полёт  ·  [Space] Залп / Нова-луч  ·  [X] Ракеты",
                    "[WASD / Arrows] Pilot  ·  [Space] Fire / Nova Beam  ·  [X] Homing Bomb",
                ),
                tr(
                    lang,
                    "[E] Сменить оружие (Веер / Плазма / Ракеты)  ·  [1-3] Строй дронов",
                    "[E] Switch weapon (Spread / Laser / Homing)  ·  [1-3] Wingman formation",
                ),
            ];
            draw_start_overlay_3d(
                scene,
                th,
                lang,
                "SPACE BLASTER",
                tr(
                    lang,
                    "3D звёздный каньон — истребитель, 2 ведомых дрона и Босс-Дредноут!",
                    "3D starfield canyon — starfighter, 2 wingmen & Dreadnought Boss!",
                ),
                &tips,
            );
        } else if self.phase == Phase::GameOver {
            let stats_line = format!(
                "{}: {}  ·  {}: {}  ·  {}: {}",
                tr(lang, "Счёт", "Score"),
                fmt_num(self.score),
                tr(lang, "Волна", "Wave"),
                self.wave,
                tr(lang, "Рекорд", "Best"),
                fmt_num(self.best)
            );
            draw_gameover_overlay_3d(
                scene,
                th,
                lang,
                tr(lang, "КОРАБЛЬ УНИЧТОЖЕН", "STARFIGHTER DESTROYED"),
                &self.death.cause,
                &self.death.tip,
                &stats_line,
            );
        }

        if self.show_help {
            let lines = [
                tr(
                    lang,
                    "• [E] переключает оружие: Веер, Пробивной Плазма-лазер, Самонаведение.",
                    "• [E] cycles weapons: Spread, Piercing Plasma Laser, and Homing Missiles.",
                ),
                tr(
                    lang,
                    "• [Space / Клик] — ручной залп или Нова-луч на 100%; [X] — залп ракет.",
                    "• [Space / Click] — manual volley or Nova Beam at 100%; [X] — missile bomb.",
                ),
                tr(
                    lang,
                    "• [1] Широкий · [2] Клин · [3] Щит (ведомые дроны перехватывают пули!).",
                    "• [1] Wide · [2] Wedge · [3] Shield (wingmen intercept incoming plasma!).",
                ),
                tr(
                    lang,
                    "• У Босса-Дредноута ломай боковые бронеплиты для ×2 урона по ядру!",
                    "• Destroy Dreadnought side armor plates to expose its 2× reactor core!",
                ),
                tr(
                    lang,
                    "• [+/-] — плавный зум камеры (65%..180%).",
                    "• [+/-] — smooth camera zoom (65%..180%).",
                ),
            ];
            draw_help_overlay_3d(
                scene,
                th,
                lang,
                tr(lang, "ПРАВИЛА · SPACE BLASTER", "RULES · SPACE BLASTER"),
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

pub fn create_space_blaster(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(SpaceBlaster::new(w, h))
}
