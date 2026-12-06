//! Game 5: Vampire Shell — 32/64-Bit HD zoomed-out cyber-cathedral Horde Survivor roguelike
//! with stone pillars & flickering torchlight, armored HD Gladiator Hunter, 5 auto-weapons
//! (Orbiting Blades, `aa_line_hd` Chain Lightning, Frost Nova Rings, Shotgun Blasts, Fireballs),
//! manual Shockwave [Space], crisp HD XP gems, 3-card Russian Level-Up Draft [1-3],
//! and a giant Reaper Boss with clear red AoE telegraph circles!

use crate::audio::{Sfx, SfxKind};
use crate::engine::builders::CardHud;
use crate::engine::canvas::PixelCanvas;
use crate::engine::hd::{draw_hd_brazier_fire, draw_hd_icon, draw_hd_vampire_unit, HD_OUTLINE};
use crate::engine::hd_atlas::{fill_tiled_hd, TileId};
use crate::engine::lighting::{MaterialRamp, PointLight, ShadowCaster, Vec2, Vec3};
use crate::engine::mesh3d::{mesh_drone, mesh_humanoid, mesh_ronin};
use crate::engine::scene::{
    AsciiScene, Camera3D, HudAlign, HudBox, HudText, WorldBackdrop, WorldCell,
};
use crate::engine::sprite::PopupManager;
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_here_marker, draw_start_card,
    draw_top_stats, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::arcade::{
    draw_bar_hd, draw_bottom_dock_3d, draw_gameover_overlay_3d, draw_help_overlay_3d,
    draw_start_overlay_3d, emit_glyph_3d, emit_line_3d, emit_ring_3d, emit_world_particles_3d,
    hp_hearts, shake_offset_hd, CamZoom, DeathInfo, Phase, Stage, WorldParticles,
};
use crate::i18n::{tr, Lang};
use crate::input::{HeldKeys, HitAction, HitRegion};
use crate::term::Key;

#[derive(Clone, Copy, PartialEq, Eq)]
enum MonsterKind {
    Bat,
    Skeleton,
    Knight,
    Reaper,
}

struct Monster {
    kind: MonsterKind,
    x: f32,
    y: f32,
    hp: i32,
    max_hp: i32,
    speed: f32,
    slow_t: f32,
    flash: f32,
    slam_cd: f32, // Boss AoE telegraph cooldown
    alive: bool,
}

struct BossTelegraph {
    x: f32,
    y: f32,
    r: f32,
    ttl: f32,
    max_ttl: f32,
}

struct XpGem {
    x: f32,
    y: f32,
    val: i32,
    taken: bool,
}

struct Projectile {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    dmg: i32,
    ttl: f32,
    fireball: bool, // true = AoE fireball, false = high-velocity shotgun pellet
    alive: bool,
}

struct LightningArc {
    pts: Vec<(f32, f32)>,
    ttl: f32,
    max_ttl: f32,
}

struct RingFx {
    x: f32,
    y: f32,
    r: f32,
    max_r: f32,
    col: Rgb,
    ttl: f32,
    max_ttl: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum UpgradeKind {
    Blades,
    Lightning,
    Frost,
    Shotgun,
    Fireball,
    Vitality,
}

impl UpgradeKind {
    fn info(self, cur_lv: i32) -> (&'static str, &'static str, Rgb) {
        match self {
            UpgradeKind::Blades => (
                "ОРБИТ. КЛИНКИ",
                if cur_lv == 0 {
                    "+2 вращающихся клинка"
                } else {
                    "+1 клинок и скорость"
                },
                rgb(104, 218, 246),
            ),
            UpgradeKind::Lightning => (
                "ЦЕПНАЯ МОЛНИЯ",
                if cur_lv == 0 {
                    "Бьёт 2 врагов молнией"
                } else {
                    "+1 цель и быстрее заряд"
                },
                rgb(164, 232, 255),
            ),
            UpgradeKind::Frost => (
                "ЛЕДЯНОЕ КОЛЬЦО",
                if cur_lv == 0 {
                    "Замораживает врагов вокруг"
                } else {
                    "+радиус и урон холода"
                },
                rgb(122, 206, 246),
            ),
            UpgradeKind::Shotgun => (
                "ДРОБОВИК ЗАЛП",
                if cur_lv == 0 {
                    "Веерный залп дроби по орде"
                } else {
                    "+дробины и выше урон"
                },
                rgb(252, 214, 102),
            ),
            UpgradeKind::Fireball => (
                "ОГНЕННЫЙ ШАР",
                if cur_lv == 0 {
                    "Взрывные шары по орде"
                } else {
                    "+урон и больше шаров"
                },
                rgb(246, 152, 72),
            ),
            UpgradeKind::Vitality => (
                "СВЕТ ЖИЗНИ",
                "+1 ♥ сердце и волна урона",
                rgb(104, 216, 152),
            ),
        }
    }

    fn info_lang(self, cur_lv: i32, lang: Lang) -> (&'static str, &'static str, Rgb) {
        if lang == Lang::Ru {
            return self.info(cur_lv);
        }
        match self {
            UpgradeKind::Blades => (
                "ORBITAL BLADES",
                if cur_lv == 0 {
                    "+2 orbiting silver blades"
                } else {
                    "+1 blade & faster orbit"
                },
                rgb(104, 218, 246),
            ),
            UpgradeKind::Lightning => (
                "CHAIN LIGHTNING",
                if cur_lv == 0 {
                    "Arcs across 2 nearby foes"
                } else {
                    "+1 target & faster charge"
                },
                rgb(164, 232, 255),
            ),
            UpgradeKind::Frost => (
                "FROST NOVA",
                if cur_lv == 0 {
                    "Chills & slows surrounding horde"
                } else {
                    "+radius & frost damage"
                },
                rgb(122, 206, 246),
            ),
            UpgradeKind::Shotgun => (
                "BUCKSHOT VOLLEY",
                if cur_lv == 0 {
                    "Cone blast toward nearest foe"
                } else {
                    "+pellets & higher damage"
                },
                rgb(252, 214, 102),
            ),
            UpgradeKind::Fireball => (
                "HELLFIRE ORB",
                if cur_lv == 0 {
                    "Explosive AoE fireballs"
                } else {
                    "+damage & extra fireballs"
                },
                rgb(246, 152, 72),
            ),
            UpgradeKind::Vitality => (
                "VITAL LIGHT",
                "+1 ♥ heart & resets Shockwave",
                rgb(104, 216, 152),
            ),
        }
    }
}

pub struct VampireShell {
    w: usize,
    h: usize,
    world_w: f32,
    theme: Theme,
    lang: Lang,
    zoom: CamZoom,
    rng: Rng,
    phase: Phase,
    show_help: bool,

    // Hunter
    px: f32,
    py: f32,
    vx: f32,
    vy: f32,
    held: HeldKeys,
    walk_phase: f32,
    facing: f32,
    attack_vis_t: f32,
    hp: i32,
    invuln_t: f32,
    hit_flash: f32,
    shock_cd: f32,

    // Weapons & Draft
    lv_blades: i32,
    lv_lightning: i32,
    lv_frost: i32,
    lv_shotgun: i32,
    lv_fireball: i32,
    blade_angle: f32,
    cd_lightning: f32,
    cd_frost: f32,
    cd_shotgun: f32,
    cd_fireball: f32,
    blade_tick: f32,

    level: i32,
    xp: i32,
    xp_need: i32,
    draft_open: bool,
    draft_opts: [UpgradeKind; 3],
    draft_sel: usize,

    // World
    t: f32,
    surv_t: f32,
    next_reaper_t: f32,
    spawn_cd: f32,
    kills: i32,
    score: i64,
    best: i64,
    ever_played: bool,
    hitstop: f32,
    shake: f32,

    monsters: Vec<Monster>,
    telegraphs: Vec<BossTelegraph>,
    gems: Vec<XpGem>,
    projectiles: Vec<Projectile>,
    arcs: Vec<LightningArc>,
    rings: Vec<RingFx>,
    particles: WorldParticles,
    popups: PopupManager,
    death: DeathInfo,
}

impl VampireShell {
    pub fn new(w: usize, h: usize) -> Self {
        let world_w = Stage::world_w_for(w, h);
        let mut g = Self {
            w: w.max(40),
            h: h.max(16),
            world_w,
            theme: THEMES[5],
            lang: Lang::Ru,
            zoom: CamZoom::new(1.0),
            rng: Rng::from_time(),
            phase: Phase::Start,
            show_help: false,
            px: world_w * 0.5,
            py: 52.0,
            vx: 0.0,
            vy: 0.0,
            held: HeldKeys::default(),
            walk_phase: 0.0,
            facing: 1.0,
            attack_vis_t: 0.0,
            hp: 3,
            invuln_t: 0.0,
            hit_flash: 0.0,
            shock_cd: 0.0,
            lv_blades: 1,
            lv_lightning: 1,
            lv_frost: 0,
            lv_shotgun: 1,
            lv_fireball: 0,
            blade_angle: 0.0,
            cd_lightning: 1.1,
            cd_frost: 2.0,
            cd_shotgun: 1.2,
            cd_fireball: 1.5,
            blade_tick: 0.0,
            level: 1,
            xp: 0,
            xp_need: 6,
            draft_open: false,
            draft_opts: [UpgradeKind::Blades, UpgradeKind::Lightning, UpgradeKind::Shotgun],
            draft_sel: 0,
            t: 0.0,
            surv_t: 0.0,
            next_reaper_t: 45.0,
            spawn_cd: 0.72,
            kills: 0,
            score: 0,
            best: 0,
            ever_played: false,
            hitstop: 0.0,
            shake: 0.0,
            monsters: Vec::new(),
            telegraphs: Vec::new(),
            gems: Vec::new(),
            projectiles: Vec::new(),
            arcs: Vec::new(),
            rings: Vec::new(),
            particles: WorldParticles::new(),
            popups: PopupManager::new(),
            death: DeathInfo::none(),
        };
        g.seed_catacombs();
        g
    }

    fn seed_catacombs(&mut self) {
        self.monsters.clear();
        self.telegraphs.clear();
        self.gems.clear();
        self.projectiles.clear();
        self.arcs.clear();
        self.rings.clear();
        self.particles.clear();
        self.popups.clear();

        self.px = self.world_w * 0.5;
        self.py = 52.0;

        let spots = [
            (self.world_w * 0.14, 24.0, MonsterKind::Bat),
            (self.world_w * 0.86, 24.0, MonsterKind::Bat),
            (self.world_w * 0.16, 78.0, MonsterKind::Skeleton),
            (self.world_w * 0.84, 78.0, MonsterKind::Skeleton),
            (self.world_w * 0.88, 50.0, MonsterKind::Knight),
            (self.world_w * 0.12, 52.0, MonsterKind::Knight),
        ];
        for &(x, y, kind) in &spots {
            self.monsters.push(Self::make_monster(kind, x, y, 1.0));
        }
        for &(gx, gy, v) in &[
            (self.world_w * 0.34, 42.0, 2),
            (self.world_w * 0.66, 62.0, 3),
            (self.world_w * 0.62, 34.0, 1),
        ] {
            self.gems.push(XpGem {
                x: gx,
                y: gy,
                val: v,
                taken: false,
            });
        }
    }

    fn make_monster(kind: MonsterKind, x: f32, y: f32, mult: f32) -> Monster {
        let (hp, speed) = match kind {
            MonsterKind::Bat => ((2.0 * mult) as i32, 26.0),
            MonsterKind::Skeleton => ((4.0 * mult) as i32, 18.0),
            MonsterKind::Knight => ((9.0 * mult) as i32, 13.0),
            MonsterKind::Reaper => ((48.0 * mult) as i32, 15.5),
        };
        Monster {
            kind,
            x,
            y,
            hp: hp.max(1),
            max_hp: hp.max(1),
            speed,
            slow_t: 0.0,
            flash: 0.0,
            slam_cd: 3.2,
            alive: true,
        }
    }

    fn reset_run(&mut self) {
        self.phase = Phase::Playing;
        self.ever_played = true;
        self.show_help = false;
        self.vx = 0.0;
        self.vy = 0.0;
        self.walk_phase = 0.0;
        self.attack_vis_t = 0.0;
        self.hp = 3;
        self.invuln_t = 0.0;
        self.hit_flash = 0.0;
        self.shock_cd = 0.0;
        self.lv_blades = 1;
        self.lv_lightning = 1;
        self.lv_frost = 0;
        self.lv_shotgun = 1;
        self.lv_fireball = 0;
        self.blade_angle = 0.0;
        self.cd_lightning = 1.0;
        self.cd_frost = 2.0;
        self.cd_shotgun = 1.0;
        self.cd_fireball = 1.2;
        self.blade_tick = 0.0;
        self.level = 1;
        self.xp = 0;
        self.xp_need = 6;
        self.draft_open = false;
        self.draft_sel = 0;
        self.surv_t = 0.0;
        self.next_reaper_t = 45.0;
        self.spawn_cd = 0.72;
        self.kills = 0;
        self.score = 0;
        self.hitstop = 0.0;
        self.shake = 0.0;
        self.death = DeathInfo::none();
        self.seed_catacombs();
    }

    fn stage_now(&self) -> Stage {
        Stage::from_dims(self.w, self.h, self.world_w)
    }

    fn push_popup_world(&mut self, wx: f32, wy: f32, text: impl Into<String>, fg: Rgb, bg: Rgb) {
        let st = self.stage_now();
        self.popups
            .push(st.cell_x(wx) as f32, st.cell_y(wy) as f32, text, fg, bg);
    }

    fn level_of(&self, u: UpgradeKind) -> i32 {
        match u {
            UpgradeKind::Blades => self.lv_blades,
            UpgradeKind::Lightning => self.lv_lightning,
            UpgradeKind::Frost => self.lv_frost,
            UpgradeKind::Shotgun => self.lv_shotgun,
            UpgradeKind::Fireball => self.lv_fireball,
            UpgradeKind::Vitality => 0,
        }
    }

    fn open_draft(&mut self, sfx: &mut Sfx) {
        let mut pool = vec![
            UpgradeKind::Blades,
            UpgradeKind::Lightning,
            UpgradeKind::Frost,
            UpgradeKind::Shotgun,
            UpgradeKind::Fireball,
            UpgradeKind::Vitality,
        ];
        self.rng.shuffle(&mut pool);
        self.draft_opts = [pool[0], pool[1], pool[2]];
        self.draft_sel = 0;
        self.draft_open = true;
        sfx.play(SfxKind::Win);
    }

    fn apply_draft(&mut self, idx: usize, sfx: &mut Sfx) {
        let pick = self.draft_opts[idx.min(2)];
        match pick {
            UpgradeKind::Blades => self.lv_blades += 1,
            UpgradeKind::Lightning => self.lv_lightning += 1,
            UpgradeKind::Frost => self.lv_frost += 1,
            UpgradeKind::Shotgun => self.lv_shotgun += 1,
            UpgradeKind::Fireball => self.lv_fireball += 1,
            UpgradeKind::Vitality => {
                self.hp = (self.hp + 1).min(3);
                self.shock_cd = 0.0;
            }
        }
        self.draft_open = false;
        self.invuln_t = self.invuln_t.max(0.8);
        sfx.play(SfxKind::Confirm);
        let (name, _, col) = pick.info(0);
        self.push_popup_world(self.px, self.py - 16.0, format!("+ {}", name), self.theme.bg, col);
    }

    fn trigger_shockwave(&mut self, sfx: &mut Sfx) {
        if self.shock_cd > 0.0 {
            return;
        }
        self.shock_cd = 3.6;
        self.shake = 0.7;
        self.attack_vis_t = 0.25;
        sfx.play(SfxKind::Boost);
        self.rings.push(RingFx {
            x: self.px,
            y: self.py,
            r: 5.0,
            max_r: 44.0,
            col: rgb(246, 204, 96),
            ttl: 0.36,
            max_ttl: 0.36,
        });
        let px = self.px;
        let py = self.py;
        for m in &mut self.monsters {
            if !m.alive {
                continue;
            }
            let dx = m.x - px;
            let dy = m.y - py;
            let d = dx.hypot(dy);
            if d < 46.0 {
                let nx = if d > 0.1 { dx / d } else { 1.0 };
                let ny = if d > 0.1 { dy / d } else { 0.0 };
                let push = if m.kind == MonsterKind::Reaper { 12.0 } else { 30.0 };
                m.x = (m.x + nx * push).clamp(10.0, self.world_w - 10.0);
                m.y = (m.y + ny * push).clamp(10.0, 92.0);
                m.hp -= 3;
                m.flash = 0.14;
            }
        }
        self.push_popup_world(self.px, self.py - 16.0, "УДАРНАЯ ВОЛНА!", self.theme.bg, self.theme.gold);
    }

    fn blade_positions(&self) -> Vec<(f32, f32)> {
        let count = (1 + self.lv_blades).clamp(2, 6) as usize;
        let rad = 22.0 + (self.lv_blades.min(4) as f32) * 1.8;
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let a = self.blade_angle + (i as f32 / count as f32) * std::f32::consts::TAU;
            out.push((self.px + a.cos() * rad, self.py + a.sin() * rad * 0.72));
        }
        out
    }

    fn spawn_edge_monster(&mut self, kind: MonsterKind) {
        let side = self.rng.range_usize(0, 4);
        let (x, y) = match side {
            0 => (self.rng.range_f32(10.0, self.world_w - 10.0), 6.0),
            1 => (self.rng.range_f32(10.0, self.world_w - 10.0), 94.0),
            2 => (8.0, self.rng.range_f32(10.0, 90.0)),
            _ => (self.world_w - 8.0, self.rng.range_f32(10.0, 90.0)),
        };
        let mult = 1.0 + self.surv_t / 65.0;
        self.monsters.push(Self::make_monster(kind, x, y, mult));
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
            self.px,
            self.py,
            20,
            62.0,
            rgb(232, 82, 102),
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
            self.push_popup_world(
                self.px,
                self.py - 18.0,
                "-1 ♥ НЕУЯЗВИМОСТЬ",
                self.theme.bg,
                self.theme.bad,
            );
        }
    }

    /// Renders a gothic cyber-cathedral stone pillar with flickering wall brazier torchlight!
    fn draw_pillar_torch(&self, canvas: &mut PixelCanvas, hcx: f32, hcy: f32, scale: f32, phase: f32) {
        let pw = (6.5 * scale).clamp(6.0, 14.0);
        let ph = (7.5 * scale).clamp(6.0, 15.0);
        let flick = 0.72 + 0.28 * (self.t * 10.0 + phase).sin();
        // Warm volumetric torchlight pool on stone floor
        canvas.radial_glow_hd(
            hcx as i32,
            (hcy - ph * 0.25) as i32,
            (pw * 3.8 * flick) as i32,
            (ph * 2.4 * flick) as i32,
            rgb(246, 156, 62),
            0.22 * flick,
        );
        // Stone pedestal shadow & gothic column
        canvas.fill_ellipse_hd(hcx as i32, (hcy + ph * 0.45) as i32, (pw * 0.85) as i32, (ph * 0.24) as i32, rgb(8, 6, 12));
        let col_poly = [
            (hcx - pw * 0.46, hcy - ph * 0.50),
            (hcx + pw * 0.46, hcy - ph * 0.50),
            (hcx + pw * 0.54, hcy + ph * 0.42),
            (hcx - pw * 0.54, hcy + ph * 0.42),
        ];
        canvas.fill_poly_grad_hd(&col_poly, rgb(64, 54, 82), rgb(26, 22, 36), Some(HD_OUTLINE));
        // Animated 4-frame PixelLab Brazier Fire Object State on top of gothic pillar!
        draw_hd_brazier_fire(canvas, hcx, hcy - ph * 0.36, (ph * 0.95).clamp(8.0, 16.0), 0.72, self.t + phase);
    }
}

impl Game for VampireShell {
    fn title(&self) -> &str {
        "Vampire Shell"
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
            HitAction::Custom(10) if self.draft_open && self.phase == Phase::Playing => {
                self.apply_draft(0, sfx);
            }
            HitAction::Custom(11) if self.draft_open && self.phase == Phase::Playing => {
                self.apply_draft(1, sfx);
            }
            HitAction::Custom(12) if self.draft_open && self.phase == Phase::Playing => {
                self.apply_draft(2, sfx);
            }
            HitAction::Custom(1) => match self.phase {
                Phase::Start => self.on_key(Key::Space, sfx),
                Phase::GameOver => self.on_key(Key::Restart, sfx),
                Phase::Playing if !self.draft_open => self.trigger_shockwave(sfx),
                _ => {}
            },
            HitAction::Custom(20) => self.on_key(Key::Left, sfx),
            HitAction::Custom(21) => self.on_key(Key::Up, sfx),
            HitAction::Custom(22) => self.on_key(Key::Down, sfx),
            HitAction::Custom(23) => self.on_key(Key::Right, sfx),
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
        if self.draft_open && self.phase == Phase::Playing {
            match key {
                Key::Digit(1) => self.apply_draft(0, sfx),
                Key::Digit(2) => self.apply_draft(1, sfx),
                Key::Digit(3) => self.apply_draft(2, sfx),
                Key::Left => {
                    self.draft_sel = (self.draft_sel + 2) % 3;
                    sfx.play(SfxKind::Select);
                }
                Key::Right => {
                    self.draft_sel = (self.draft_sel + 1) % 3;
                    sfx.play(SfxKind::Select);
                }
                Key::Space | Key::Enter => self.apply_draft(self.draft_sel, sfx),
                _ => {}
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
                    self.vx = if self.vx > 0.0 {
                        -112.0
                    } else {
                        (self.vx - 88.0).clamp(-160.0, 160.0)
                    };
                    self.facing = -1.0;
                }
                Key::Right => {
                    self.vx = if self.vx < 0.0 {
                        112.0
                    } else {
                        (self.vx + 88.0).clamp(-160.0, 160.0)
                    };
                    self.facing = 1.0;
                }
                Key::Up => {
                    self.vy = if self.vy > 0.0 {
                        -76.0
                    } else {
                        (self.vy - 62.0).clamp(-104.0, 104.0)
                    };
                }
                Key::Down => {
                    self.vy = if self.vy < 0.0 {
                        76.0
                    } else {
                        (self.vy + 62.0).clamp(-104.0, 104.0)
                    };
                }
                Key::Space | Key::Action => self.trigger_shockwave(sfx),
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
        let horde_bias = if self.phase == Phase::Playing {
            1.0 - ((self.monsters.len() as f32 - 8.0).max(0.0) * 0.011).min(0.22)
        } else {
            1.0
        };
        self.zoom.step_with_bias(dt, horde_bias);
        if self.show_help || self.draft_open {
            return;
        }
        self.particles.step(dt);
        self.popups.step(dt);
        self.shake = (self.shake - dt * 3.8).max(0.0);

        if self.phase == Phase::Start {
            self.blade_angle += dt * 3.2;
            self.walk_phase += dt * 5.0;
            return;
        }
        if self.phase != Phase::Playing {
            return;
        }
        if self.hitstop > 0.0 {
            self.hitstop -= dt;
            return;
        }

        self.surv_t += dt;
        self.invuln_t = (self.invuln_t - dt).max(0.0);
        self.hit_flash = (self.hit_flash - dt).max(0.0);
        self.shock_cd = (self.shock_cd - dt).max(0.0);
        self.attack_vis_t = (self.attack_vis_t - dt).max(0.0);

        // Smooth 8-way (including diagonal!) held-key steering + agile velocity damping
        let (mx, my) = self.held.move_vec();
        if mx.hypot(my) > 0.1 {
            let accel = (dt * 15.0).clamp(0.0, 1.0);
            self.vx += (mx * 138.0 - self.vx) * accel;
            self.vy += (my * 96.0 - self.vy) * accel;
            if mx.abs() > 0.1 {
                self.facing = if mx >= 0.0 { 1.0 } else { -1.0 };
            }
        } else {
            let damp = (1.0 - dt * 5.2).clamp(0.0, 1.0);
            self.vx *= damp;
            self.vy *= damp;
        }
        self.px = (self.px + self.vx * dt).clamp(12.0, self.world_w - 12.0);
        self.py = (self.py + self.vy * dt).clamp(12.0, 90.0);
        let spd_mag = self.vx.hypot(self.vy);
        if spd_mag > 4.0 {
            self.walk_phase += dt * 10.0;
        }

        // Effects decay
        for a in &mut self.arcs {
            a.ttl -= dt;
        }
        self.arcs.retain(|a| a.ttl > 0.0);
        for r in &mut self.rings {
            r.ttl -= dt;
            let p = 1.0 - (r.ttl / r.max_ttl).clamp(0.0, 1.0);
            r.r = 4.0 + (r.max_r - 4.0) * p;
        }
        self.rings.retain(|r| r.ttl > 0.0);

        // 1. Orbiting Blades damage tick
        self.blade_angle += dt * (3.4 + self.lv_blades as f32 * 0.45);
        self.blade_tick -= dt;
        if self.blade_tick <= 0.0 {
            self.blade_tick = 0.14;
            let blades = self.blade_positions();
            let bdmg = 1 + self.lv_blades / 2;
            for m in &mut self.monsters {
                if !m.alive {
                    continue;
                }
                let hit_r = if m.kind == MonsterKind::Reaper { 15.0 } else { 10.0 };
                for &(bx, by) in &blades {
                    if (m.x - bx).abs() < hit_r && (m.y - by).abs() < hit_r {
                        m.hp -= bdmg;
                        m.flash = 0.09;
                        self.particles.burst(&mut self.rng, m.x, m.y, 5, 34.0, rgb(104, 218, 246), rgb(246, 244, 238), 0.0);
                        break;
                    }
                }
            }
        }

        // 2. Chain Lightning auto-weapon (`aa_line_hd` arcs!)
        if self.lv_lightning > 0 {
            self.cd_lightning -= dt;
            if self.cd_lightning <= 0.0 && !self.monsters.is_empty() {
                self.cd_lightning = (1.80 - self.lv_lightning as f32 * 0.15).clamp(0.80, 1.80);
                let chains = (1 + self.lv_lightning).min(6) as usize;
                let ldmg = 2 + self.lv_lightning;
                let mut visited: Vec<usize> = Vec::new();
                let mut pts = vec![(self.px, self.py)];
                let mut cx = self.px;
                let mut cy = self.py;
                for _ in 0..chains {
                    let mut best_i: Option<usize> = None;
                    let mut best_d = 96.0f32;
                    for (i, m) in self.monsters.iter().enumerate() {
                        if !m.alive || visited.contains(&i) {
                            continue;
                        }
                        let d = (m.x - cx).hypot(m.y - cy);
                        if d < best_d {
                            best_d = d;
                            best_i = Some(i);
                        }
                    }
                    if let Some(idx) = best_i {
                        visited.push(idx);
                        let mx = self.monsters[idx].x;
                        let my = self.monsters[idx].y;
                        self.monsters[idx].hp -= ldmg;
                        self.monsters[idx].flash = 0.12;
                        pts.push((mx, my));
                        cx = mx;
                        cy = my;
                    } else {
                        break;
                    }
                }
                if pts.len() >= 2 {
                    self.arcs.push(LightningArc { pts, ttl: 0.24, max_ttl: 0.24 });
                    self.attack_vis_t = 0.18;
                    sfx.play(SfxKind::Laser);
                }
            }
        }

        // 3. Frost Nova auto-weapon
        if self.lv_frost > 0 {
            self.cd_frost -= dt;
            if self.cd_frost <= 0.0 {
                self.cd_frost = (3.0 - self.lv_frost as f32 * 0.22).clamp(1.5, 3.0);
                let rad = 32.0 + self.lv_frost as f32 * 6.0;
                self.rings.push(RingFx {
                    x: self.px,
                    y: self.py,
                    r: 4.0,
                    max_r: rad,
                    col: rgb(112, 224, 252),
                    ttl: 0.38,
                    max_ttl: 0.38,
                });
                let px = self.px;
                let py = self.py;
                let fdmg = 1 + self.lv_frost;
                for m in &mut self.monsters {
                    if m.alive && (m.x - px).hypot(m.y - py) <= rad {
                        m.slow_t = 2.6;
                        m.hp -= fdmg;
                        m.flash = 0.12;
                    }
                }
            }
        }

        // 4. Shotgun Blast auto-weapon (punchy cone of pellets toward nearest monster!)
        if self.lv_shotgun > 0 {
            self.cd_shotgun -= dt;
            if self.cd_shotgun <= 0.0 && !self.monsters.is_empty() {
                self.cd_shotgun = (1.45 - self.lv_shotgun as f32 * 0.12).clamp(0.75, 1.45);
                let mut nearest = (self.px + self.facing * 24.0, self.py);
                let mut best_d = 9999.0f32;
                for m in &self.monsters {
                    if !m.alive {
                        continue;
                    }
                    let d = (m.x - self.px).hypot(m.y - self.py);
                    if d < best_d {
                        best_d = d;
                        nearest = (m.x, m.y);
                    }
                }
                let base_ang = (nearest.1 - self.py).atan2(nearest.0 - self.px);
                let pellets = (3 + self.lv_shotgun).min(7);
                for k in 0..pellets {
                    let spread = (k as f32 - (pellets - 1) as f32 * 0.5) * 0.14;
                    let a = base_ang + spread;
                    self.projectiles.push(Projectile {
                        x: self.px,
                        y: self.py,
                        vx: a.cos() * 140.0,
                        vy: a.sin() * 140.0,
                        dmg: 1 + self.lv_shotgun / 2,
                        ttl: 0.55,
                        fireball: false,
                        alive: true,
                    });
                }
                self.attack_vis_t = 0.16;
                sfx.play(SfxKind::Hit);
            }
        }

        // 5. Fireball auto-weapon
        if self.lv_fireball > 0 {
            self.cd_fireball -= dt;
            if self.cd_fireball <= 0.0 && !self.monsters.is_empty() {
                self.cd_fireball = (1.6 - self.lv_fireball as f32 * 0.14).clamp(0.75, 1.6);
                let shots = (1 + (self.lv_fireball - 1) / 2).min(3);
                let mut nearest = (self.px + 25.0, self.py);
                let mut best_d = 9999.0f32;
                for m in &self.monsters {
                    if !m.alive {
                        continue;
                    }
                    let d = (m.x - self.px).hypot(m.y - self.py);
                    if d < best_d {
                        best_d = d;
                        nearest = (m.x, m.y);
                    }
                }
                let base_ang = (nearest.1 - self.py).atan2(nearest.0 - self.px);
                for k in 0..shots {
                    let off = (k as f32 - (shots - 1) as f32 * 0.5) * 0.28;
                    let a = base_ang + off;
                    self.projectiles.push(Projectile {
                        x: self.px,
                        y: self.py,
                        vx: a.cos() * 88.0,
                        vy: a.sin() * 88.0,
                        dmg: 3 + self.lv_fireball,
                        ttl: 2.0,
                        fireball: true,
                        alive: true,
                    });
                }
            }
        }

        // Projectiles (Shotgun pellets + AoE Fireballs) step
        for f in &mut self.projectiles {
            if !f.alive {
                continue;
            }
            f.ttl -= dt;
            f.x += f.vx * dt;
            f.y += f.vy * dt;
            if f.ttl <= 0.0 {
                f.alive = false;
                continue;
            }
            let hit_r = if f.fireball { 10.5 } else { 8.5 };
            let mut hit_idx: Option<usize> = None;
            for (i, m) in self.monsters.iter().enumerate() {
                if m.alive && (m.x - f.x).hypot(m.y - f.y) < hit_r {
                    hit_idx = Some(i);
                    break;
                }
            }
            if let Some(hi) = hit_idx {
                f.alive = false;
                if f.fireball {
                    for m in &mut self.monsters {
                        if m.alive && (m.x - f.x).hypot(m.y - f.y) < 22.0 {
                            m.hp -= f.dmg;
                            m.flash = 0.12;
                        }
                    }
                    self.particles.burst(&mut self.rng, f.x, f.y, 14, 56.0, rgb(246, 204, 96), rgb(236, 114, 62), 0.0);
                } else {
                    self.monsters[hi].hp -= f.dmg;
                    self.monsters[hi].flash = 0.10;
                    self.particles.burst(&mut self.rng, f.x, f.y, 5, 42.0, rgb(252, 224, 118), rgb(246, 172, 74), 0.0);
                }
            }
        }
        self.projectiles.retain(|f| f.alive);

        // Reaper Boss Red Telegraph Circles detonation!
        let mut slam_hit: Option<(f32, f32)> = None;
        let px = self.px;
        let py = self.py;
        for tg in &mut self.telegraphs {
            tg.ttl -= dt;
            if tg.ttl <= 0.0 {
                self.rings.push(RingFx {
                    x: tg.x,
                    y: tg.y,
                    r: 4.0,
                    max_r: tg.r,
                    col: rgb(238, 72, 92),
                    ttl: 0.28,
                    max_ttl: 0.28,
                });
                self.particles.burst(&mut self.rng, tg.x, tg.y, 18, 68.0, rgb(242, 74, 94), rgb(248, 186, 78), 0.0);
                self.shake = self.shake.max(0.55);
                if (px - tg.x).hypot(py - tg.y) <= tg.r {
                    slam_hit = Some((tg.x, tg.y));
                }
            }
        }
        self.telegraphs.retain(|tg| tg.ttl > 0.0);

        // Spawn horde & Reaper Boss!
        if self.surv_t >= self.next_reaper_t {
            self.next_reaper_t += 50.0;
            self.spawn_edge_monster(MonsterKind::Reaper);
            self.push_popup_world(
                self.world_w * 0.5,
                22.0,
                "⚠ ЖНЕЦ ПРИШЁЛ В СОБОР! УХОДИ ИЗ КРАСНЫХ КРУГОВ!",
                self.theme.bg,
                self.theme.bad,
            );
        }
        self.spawn_cd -= dt;
        if self.spawn_cd <= 0.0 && self.monsters.len() < 28 {
            let roll = self.rng.range_usize(0, 100);
            let kind = if roll < 46 {
                MonsterKind::Bat
            } else if roll < 80 {
                MonsterKind::Skeleton
            } else {
                MonsterKind::Knight
            };
            self.spawn_edge_monster(kind);
            self.spawn_cd = (0.85 - self.surv_t * 0.0045).clamp(0.30, 0.85);
        }

        // Monster deaths, movement & Boss red telegraph casting
        let mut contact: Option<(MonsterKind, f32, f32)> = None;
        let mut reaper_slain: Option<(f32, f32)> = None;
        let mut new_telegraphs: Vec<BossTelegraph> = Vec::new();
        for m in &mut self.monsters {
            if !m.alive {
                continue;
            }
            m.flash = (m.flash - dt).max(0.0);
            m.slow_t = (m.slow_t - dt).max(0.0);
            if m.hp <= 0 {
                m.alive = false;
                self.kills += 1;
                let (pts, gem_v) = match m.kind {
                    MonsterKind::Bat => (40, 1),
                    MonsterKind::Skeleton => (75, 2),
                    MonsterKind::Knight => (150, 3),
                    MonsterKind::Reaper => (950, 8),
                };
                self.score += pts;
                self.best = self.best.max(self.score);
                self.gems.push(XpGem { x: m.x, y: m.y, val: gem_v, taken: false });
                self.particles.burst(
                    &mut self.rng,
                    m.x,
                    m.y,
                    if m.kind == MonsterKind::Reaper { 38 } else { 10 },
                    58.0,
                    rgb(232, 82, 102),
                    rgb(156, 98, 198),
                    0.0,
                );
                if m.kind == MonsterKind::Reaper {
                    reaper_slain = Some((m.x, m.y));
                }
                continue;
            }

            let dx = px - m.x;
            let dy = py - m.y;
            let d = dx.hypot(dy).max(0.1);
            let spd = m.speed * if m.slow_t > 0.0 { 0.42 } else { 1.0 };
            m.x += (dx / d) * spd * dt;
            m.y += (dy / d) * spd * dt;

            // Giant Boss casts clear red telegraph AoE slam circles!
            if m.kind == MonsterKind::Reaper {
                m.slam_cd -= dt;
                if m.slam_cd <= 0.0 {
                    m.slam_cd = 3.8;
                    new_telegraphs.push(BossTelegraph {
                        x: px,
                        y: py,
                        r: 22.0,
                        ttl: 1.15,
                        max_ttl: 1.15,
                    });
                }
            }

            let hit_d = if m.kind == MonsterKind::Reaper { 13.0 } else { 9.0 };
            if d < hit_d {
                contact = Some((m.kind, m.x, m.y));
            }
        }
        self.telegraphs.extend(new_telegraphs);
        self.monsters.retain(|m| m.alive);

        if let Some((rx, ry)) = reaper_slain {
            self.hp = (self.hp + 1).min(3);
            sfx.play(SfxKind::Win);
            self.push_popup_world(rx, ry - 10.0, "ЖНЕЦ ПОВЕРЖЕН! +950 · +1 ♥", self.theme.bg, self.theme.gold);
        }

        if let Some(spot) = slam_hit {
            self.take_damage(
                "Попал под кровавый удар Жнеца",
                "Выходи из красных кругов телеграфа [WASD] до того, как кольцо замкнётся!",
                spot,
                sfx,
            );
        } else if let Some((mk, mx, my)) = contact {
            let (cause, tip) = match mk {
                MonsterKind::Reaper => (
                    "Удар косой Жнеца",
                    "Держи дистанцию [WASD], отталкивай его [Space] и качай Молнию/Дробовик!",
                ),
                MonsterKind::Knight => (
                    "Зажат бронированным рыцарем",
                    "Используй Ударную волну [Space], чтобы отбросить орду вокруг себя!",
                ),
                _ => (
                    "Окружён ордой собора",
                    "Кружи [WASD], чтобы клинки и дробовик косили врагов, и жми [Space]!",
                ),
            };
            self.take_damage(cause, tip, (mx, my), sfx);
        }

        // XP Gems magnet & Level-Up!
        let mut leveled = false;
        for g in &mut self.gems {
            if g.taken {
                continue;
            }
            let dx = px - g.x;
            let dy = py - g.y;
            let d = dx.hypot(dy);
            if d < 36.0 && d > 0.1 {
                g.x += (dx / d) * 104.0 * dt;
                g.y += (dy / d) * 104.0 * dt;
            }
            if d < 9.5 {
                g.taken = true;
                self.xp += g.val;
                self.score += g.val as i64 * 15;
                self.best = self.best.max(self.score);
                sfx.play(SfxKind::Coin);
                if self.xp >= self.xp_need {
                    self.xp -= self.xp_need;
                    self.level += 1;
                    self.xp_need = 6 + self.level * 4;
                    leveled = true;
                }
            }
        }
        self.gems.retain(|g| !g.taken);
        if leveled && self.phase == Phase::Playing {
            self.open_draft(sfx);
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let th = &self.theme;
        let st = Stage::from_canvas(canvas, self.world_w);
        let (sx_hd, sy_hd) = shake_offset_hd(self.shake, self.t, st.scale);
        let hdw = canvas.hdw as i32;

        // 1. Seamless PixelLab AAP-64 Gothic Cathedral Stone Tileset Floor!
        canvas.fill_rect_grad_v_hd(0, st.top_px, hdw, (st.bot_px - st.top_px).max(8), rgb(14, 11, 20), rgb(21, 15, 28));
        fill_tiled_hd(
            canvas,
            0,
            st.top_px,
            hdw,
            (st.bot_px - st.top_px).max(8),
            TileId::CathedralStone,
            false,
            0,
            0,
            0.55,
            0.80,
        );
        // Central cyber-cathedral arcane rune circle inlaid into floor
        let ccx = (hdw / 2) as i32;
        let ccy = ((st.top_px + st.bot_px) / 2) as i32;
        let cr = (st.h_px * 0.24) as i32;
        canvas.stroke_ellipse_hd(ccx, ccy, cr * 2, cr, rgb(44, 32, 62));
        canvas.stroke_ellipse_hd(ccx, ccy, (cr * 13) / 10, (cr * 65) / 100, rgb(36, 26, 52));

        // 6 Gothic Cathedral Pillars with flickering warm torchlight pools!
        let pillars = [
            (self.world_w * 0.10, 18.0, 0.0),
            (self.world_w * 0.50, 14.0, 1.3),
            (self.world_w * 0.90, 18.0, 2.6),
            (self.world_w * 0.10, 84.0, 3.8),
            (self.world_w * 0.50, 88.0, 5.0),
            (self.world_w * 0.90, 84.0, 0.9),
        ];
        for &(px_p, py_p, ph) in &pillars {
            self.draw_pillar_torch(canvas, st.hpx_x(px_p), st.hpx_y(py_p), st.scale, ph);
        }

        // 2. XP Bar neatly along top edge
        let xp_w = (hdw / 3).clamp(52, 192);
        let xp_x = (hdw - xp_w) / 2;
        draw_bar_hd(
            canvas,
            xp_x,
            st.top_px + 2,
            xp_w,
            2,
            self.xp as f32 / self.xp_need.max(1) as f32,
            rgb(76, 196, 148),
            rgb(104, 218, 246),
            rgb(26, 22, 36),
        );

        // 3. Boss Red Telegraph AoE Circles (crystal-clear danger zones!)
        for tg in &self.telegraphs {
            let progress = 1.0 - (tg.ttl / tg.max_ttl).clamp(0.0, 1.0);
            let cx = st.hpx_x(tg.x) + sx_hd;
            let cy = st.hpx_y(tg.y) + sy_hd;
            let ry_full = st.hlen_y(tg.r);
            let rx_full = ry_full * 2.0;
            canvas.radial_glow_hd(cx as i32, cy as i32, rx_full as i32, ry_full as i32, rgb(238, 62, 82), 0.22 + progress * 0.26);
            canvas.stroke_ellipse_hd(cx as i32, cy as i32, rx_full as i32, ry_full as i32, rgb(248, 86, 102));
            // Inner expanding fill ring showing exact impact moment!
            let iry = (ry_full * progress).max(2.0);
            canvas.stroke_ellipse_hd(cx as i32, cy as i32, (iry * 2.0) as i32, iry as i32, rgb(255, 212, 118));
        }

        // 4. Expanding Frost Nova & Shockwave Rings
        for r in &self.rings {
            let rx = st.hlen_x(r.r) as i32;
            let ry = st.hlen_y(r.r * 0.85) as i32;
            let cx = (st.hpx_x(r.x) + sx_hd) as i32;
            let cy = (st.hpx_y(r.y) + sy_hd) as i32;
            canvas.stroke_ellipse_hd(cx, cy, rx, ry, r.col);
            canvas.stroke_ellipse_hd(cx, cy, (rx - 2).max(1), (ry - 1).max(1), rgb(240, 250, 255));
        }

        // 5. Crisp Proportional 32-Bit HD XP Gems (`draw_hd_icon`!)
        let gem_r = (st.h_px * 0.022).clamp(2.0, 2.9);
        for g in &self.gems {
            if g.taken {
                continue;
            }
            let gx = (st.hpx_x(g.x) + sx_hd) as i32;
            let gy = (st.hpx_y(g.y + (self.t * 4.5 + g.x * 0.2).sin() * 0.8) + sy_hd) as i32;
            let kind = if g.val >= 3 {
                "coin"
            } else if g.val == 2 {
                "diamond"
            } else {
                "emerald"
            };
            draw_hd_icon(canvas, gx, gy, gem_r, kind, self.t);
        }

        // 6. Theme-Matched Gothic Monster Waves & Towering Grim Reaper Boss (`draw_hd_vampire_unit`!)
        let bat_s = st.entity_size(0.11);
        let skel_s = st.entity_size(0.165);
        let knight_s = st.entity_size(0.205);
        let reaper_s = st.entity_size(0.29);
        for m in &self.monsters {
            if !m.alive {
                continue;
            }
            let mx = st.hpx_x(m.x) + sx_hd;
            let my = st.hpx_y(m.y) + sy_hd;
            let flash = if m.flash > 0.0 {
                Some(rgb(252, 248, 240))
            } else if m.slow_t > 0.0 {
                Some(rgb(138, 224, 252))
            } else {
                None
            };
            let facing_r = self.px >= m.x;
            match m.kind {
                MonsterKind::Bat => {
                    draw_hd_vampire_unit(canvas, mx, my + bat_s * 0.45, bat_s, 1, self.t * 5.0 + m.x * 0.2, facing_r, flash);
                }
                MonsterKind::Skeleton => {
                    draw_hd_vampire_unit(canvas, mx, my + skel_s * 0.48, skel_s, 2, self.t * 6.5 + m.x * 0.1, facing_r, flash);
                }
                MonsterKind::Knight => {
                    canvas.radial_glow_hd(mx as i32, my as i32, (knight_s * 1.45) as i32, (knight_s * 0.72) as i32, rgb(186, 118, 242), 0.24);
                    draw_hd_vampire_unit(canvas, mx, my + knight_s * 0.48, knight_s, 2, self.t * 5.0 + m.x * 0.1, facing_r, flash);
                }
                MonsterKind::Reaper => {
                    canvas.radial_glow_hd(mx as i32, my as i32, (reaper_s * 1.9) as i32, (reaper_s * 0.95) as i32, rgb(176, 72, 232), 0.30);
                    draw_hd_vampire_unit(canvas, mx, my + reaper_s * 0.48, reaper_s, 3, self.t * 3.8, facing_r, flash);
                }
            }

            if m.kind == MonsterKind::Knight || m.kind == MonsterKind::Reaper {
                let bw = if m.kind == MonsterKind::Reaper {
                    (reaper_s * 2.8) as i32
                } else {
                    (knight_s * 1.8) as i32
                };
                let bar_y = (my - if m.kind == MonsterKind::Reaper { reaper_s * 0.65 } else { knight_s * 0.65 }) as i32;
                draw_bar_hd(
                    canvas,
                    mx as i32 - bw / 2,
                    bar_y,
                    bw,
                    2,
                    m.hp as f32 / m.max_hp.max(1) as f32,
                    rgb(232, 82, 102),
                    rgb(246, 204, 96),
                    rgb(26, 22, 34),
                );
            }
        }

        // 7. Smooth Jagged `aa_line_hd` Chain Lightning Arcs + Shotgun Pellets + Fireballs
        for a in &self.arcs {
            let f = (a.ttl / a.max_ttl).clamp(0.0, 1.0);
            for pair in a.pts.windows(2) {
                let x0 = st.hpx_x(pair[0].0) + sx_hd;
                let y0 = st.hpx_y(pair[0].1) + sy_hd;
                let x1 = st.hpx_x(pair[1].0) + sx_hd;
                let y1 = st.hpx_y(pair[1].1) + sy_hd;
                let midx = (x0 + x1) * 0.5 + (self.t * 95.0 + x0).sin() * 6.0;
                let midy = (y0 + y1) * 0.5 + (self.t * 82.0 + y0).cos() * 4.0;
                canvas.aa_line_hd(x0, y0, midx, midy, rgb(104, 226, 255), 0.92 * f);
                canvas.aa_line_hd(midx, midy, x1, y1, rgb(104, 226, 255), 0.92 * f);
                canvas.aa_line_hd(x0, y0 + 1.0, midx, midy + 1.0, rgb(248, 254, 255), 0.95 * f);
                canvas.aa_line_hd(midx, midy + 1.0, x1, y1 + 1.0, rgb(248, 254, 255), 0.95 * f);
                canvas.radial_glow_hd(x1 as i32, y1 as i32, 10, 6, rgb(124, 232, 255), 0.35 * f);
            }
        }
        for f in &self.projectiles {
            let x = st.hpx_x(f.x) + sx_hd;
            let y = st.hpx_y(f.y) + sy_hd;
            if f.fireball {
                let r = (st.h_px * 0.032).clamp(2.2, 4.2);
                canvas.radial_glow_hd(x as i32, y as i32, (r * 3.4) as i32, (r * 2.0) as i32, rgb(248, 152, 64), 0.45);
                canvas.fill_sphere_hd(x as i32, y as i32, r, rgb(248, 156, 62), rgb(255, 250, 208), rgb(212, 62, 48), Some(HD_OUTLINE));
            } else {
                // Crisp high-velocity shotgun tracer pellet
                let tx = st.hpx_x(f.x - f.vx * 0.035) + sx_hd;
                let ty = st.hpx_y(f.y - f.vy * 0.035) + sy_hd;
                canvas.aa_line_hd(tx, ty, x, y, rgb(252, 214, 102), 0.95);
                canvas.fill_rect_hd(x as i32 - 1, y as i32, 2, 2, rgb(255, 252, 232));
            }
        }

        // 8. Shaded Orbiting Silver Blades & Gothic Vampire Hunter Hero (`18.5%` stage height!)
        let hx = st.hpx_x(self.px) + sx_hd;
        let hy = st.hpx_y(self.py) + sy_hd;
        let hero_s = st.entity_size(0.185);
        for (bx, by) in self.blade_positions() {
            let bxh = st.hpx_x(bx) + sx_hd;
            let byh = st.hpx_y(by) + sy_hd;
            let bs = (st.h_px * 0.036).clamp(2.5, 4.4);
            let spin = self.t * 10.0;
            let ca = spin.cos();
            let sa = spin.sin();
            let xf = |u: f32, v: f32| (bxh + (u * ca - v * sa) * 2.0, byh + (u * sa + v * ca));
            let blade = [xf(bs, 0.0), xf(0.0, -bs * 0.42), xf(-bs, 0.0), xf(0.0, bs * 0.42)];
            canvas.radial_glow_hd(bxh as i32, byh as i32, (bs * 2.4) as i32, (bs * 1.3) as i32, rgb(104, 226, 252), 0.28);
            canvas.fill_poly_grad_hd(&blade, rgb(246, 252, 255), rgb(84, 206, 242), Some(HD_OUTLINE));
        }

        let blink_hide = self.invuln_t > 0.0 && ((self.t * 18.0) as i32 % 2 == 0);
        if !blink_hide {
            let flash = if self.hit_flash > 0.0 {
                Some(rgb(252, 248, 240))
            } else {
                None
            };
            draw_hd_vampire_unit(
                canvas,
                hx,
                hy + hero_s * 0.48,
                hero_s,
                0,
                self.walk_phase,
                self.facing >= 0.0,
                flash,
            );
        }

        // 9. HD Particles & Popups
        self.particles.render(canvas, &st, sx_hd, sy_hd);
        self.popups.render(canvas);

        // 10. Top Stats & Action Buttons
        let mins = (self.surv_t as i32) / 60;
        let secs = (self.surv_t as i32) % 60;
        let stats = [
            ("ОЧКИ", fmt_num(self.score), th.gold),
            ("УР.", format!("{} ({}/{})", self.level, self.xp, self.xp_need), th.good),
            ("ВРЕМЯ", format!("{:02}:{:02}", mins, secs), th.accent2),
            ("ФРАГИ", format!("{}", self.kills), th.text),
        ];
        draw_top_stats(canvas, th, "VAMPIRE SHELL", &stats, Some((self.hp, 3)));

        let btns = if self.draft_open {
            vec![
                ActionBtn::primary("1 / 2 / 3", "Выбрать карту", th.gold),
                ActionBtn::normal("← / →", "Листать", th.accent2),
                ActionBtn::primary("Space", "Подтвердить", th.good),
            ]
        } else {
            match self.phase {
                Phase::Start => vec![
                    ActionBtn::primary("Space", "Выжить!", th.good),
                    ActionBtn::normal("?", "Правила", th.accent2),
                ],
                Phase::Playing => vec![
                    ActionBtn::primary("WASD / ←→↑↓", "Движение", th.accent),
                    ActionBtn::primary(
                        "Space",
                        if self.shock_cd <= 0.05 { "Ударная волна" } else { "Зарядка..." },
                        th.gold,
                    ),
                    ActionBtn::normal("R", "Заново", th.muted),
                ],
                Phase::GameOver => vec![
                    ActionBtn::primary("Space", "Ещё раз", th.good),
                    ActionBtn::normal("Tab", "Другая игра", th.accent2),
                ],
            }
        };
        draw_action_buttons(canvas, th, &btns);

        // 11. Level-Up 3-Card Russian Draft Overlay!
        if self.draft_open && self.phase == Phase::Playing {
            let gap = 2usize;
            let cw = ((canvas.w.saturating_sub(12)) / 3).clamp(20, 32);
            let ch = 11usize.min(canvas.h.saturating_sub(9));
            let total_w = cw * 3 + gap * 2;
            let x0 = canvas.w.saturating_sub(total_w) / 2;
            let y0 = (canvas.h.saturating_sub(ch) / 2).max(4);

            canvas.put_pill(
                canvas.w.saturating_sub(36) / 2,
                y0.saturating_sub(2).max(2),
                &format!(" ★ УРОВЕНЬ {} — ВЫБЕРИ УЛУЧШЕНИЕ ★ ", self.level),
                th.bg,
                th.gold,
                true,
            );

            for (i, &opt) in self.draft_opts.iter().enumerate() {
                let cx = x0 + i * (cw + gap);
                let cur_lv = self.level_of(opt);
                let (name, desc, col) = opt.info(cur_lv);
                let selected = i == self.draft_sel;
                let bg = if selected {
                    lerp_rgb(th.panel, col, 0.16)
                } else {
                    lerp_rgb(th.bg, th.panel, 0.92)
                };
                if selected {
                    canvas.draw_focus_panel(cx, y0, cw, ch, bg, col);
                } else {
                    canvas.draw_panel(cx, y0, cw, ch, bg, th.border, None, false);
                }
                let badge = format!(" [{}] ", i + 1);
                canvas.put_pill(cx + 2, y0 + 1, &badge, th.bg, col, true);
                let lv_txt = if opt == UpgradeKind::Vitality {
                    "ЛЕЧЕНИЕ".to_string()
                } else {
                    format!("Ур. {}→{}", cur_lv, cur_lv + 1)
                };
                canvas.put_text_clipped(
                    cx + 2 + badge.chars().count() + 3,
                    y0 + 1,
                    cw.saturating_sub(12),
                    &lv_txt,
                    th.muted,
                    Some(bg),
                    false,
                );
                canvas.put_text_centered(cx + 1, cw - 2, y0 + 4, name, col, Some(bg), true);
                canvas.put_text_centered(cx + 1, cw - 2, y0 + 6, desc, th.text, Some(bg), false);
                if selected && ch >= 10 {
                    canvas.put_text_centered(cx + 1, cw - 2, y0 + ch - 2, "▶ [Space / Enter]", th.gold, Some(bg), true);
                }
            }
        }

        // 12. Start / Game Over / Help Cards
        if self.phase == Phase::Start {
            let hero_top_row = ((hy - hero_s * 0.7).max(6.0) as usize) / 2;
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
                "VAMPIRE SHELL",
                "Выживай в кибер-соборе, собирай кристаллы XP и качай 5 авто-пушек!",
                &[
                    ("✦ АРСЕНАЛ", rgb(104, 218, 246), "Клинки, Цепная молния, Ледяное кольцо, Дробовик, Огонь"),
                    ("◆ КРИСТАЛЛ", rgb(104, 216, 152), "Изумруды и алмазы XP — на уровне выбери карту [1/2/3]!"),
                    ("☠ ЖНЕЦ", rgb(232, 82, 102), "Босс в 00:45: уходи из красных кругов удара!"),
                ],
                &[
                    ("WASD / ←→↑↓", "Движение и уклонение от орд"),
                    ("Space", "Ударная волна (отталкивает врагов вокруг)"),
                    ("1 / 2 / 3", "Выбор карточки улучшения при уровне"),
                    ("?", "Открыть правила"),
                ],
                self.t,
            );
        } else if self.phase == Phase::GameOver {
            let spot_px = self.death.spot.map(|(wx, wy)| (st.px_x(wx), st.px_y(wy)));
            let score_line = format!(
                "Счёт: {}  ·  Уровень: {}  ·  Фраги: {}  ·  Рекорд: {}",
                fmt_num(self.score),
                self.level,
                self.kills,
                fmt_num(self.best)
            );
            draw_gameover_card(
                canvas,
                th,
                "ПАЛ В СОБОРЕ",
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
                "ПРАВИЛА · VAMPIRE SHELL",
                &[
                    "• Всё оружие бьёт автоматически: Орбитальные клинки, Молния, Дробовик, Лёд и Огонь.",
                    "• [Space] выпускает Ударную волну, которая отбрасывает врагов и даёт передышку.",
                    "• Собирай кристаллы XP (магнитятся к герою) и выбирай карты усиления [1 / 2 / 3].",
                    "• На 00:45 появляется гигантский Босс-Жнец — выходи из красных кругов до его удара!",
                    "• Победа над Жнецом даёт +950 очков, горсть XP и +1 ♥ сердце!",
                ],
            );
        }
    }

    fn render_scene(&self, scene: &mut AsciiScene) {
        let th = self.theme;
        let lang = self.lang;
        scene.bg = rgb(11, 9, 17);

        let to_3d = |wx: f32, wy: f32, y: f32| -> Vec3 {
            let x3 = ((wx / self.world_w.max(1.0)) - 0.5) * 14.0;
            let z3 = ((wy / 100.0) - 0.5) * 10.0;
            Vec3::new(x3, y, z3)
        };
        let hero_pos = to_3d(self.px, self.py, 0.0);

        // 1. Isometric Cathedral Arena Camera (dynamically widens as horde grows!)
        let mut cam = Camera3D::isometric();
        cam.yaw = 0.58;
        cam.pitch = 0.60;
        cam.unit_px = 44.0;
        cam.zoom = self.zoom.cur;
        cam.target_zoom = self.zoom.target;
        cam.target = Vec3::new(hero_pos.x * 0.42, 0.45, hero_pos.z * 0.42);
        if self.shake > 0.005 {
            cam.shake = Vec2::new(
                (self.t * 58.0).sin() * self.shake * 7.5,
                (self.t * 47.0).cos() * self.shake * 5.0,
            );
        }
        scene.camera = cam;

        // 2. Gothic Cathedral Lighting + Survivor Radial Aura PointLight
        scene.light_rig.key_dir = Vec3::new(-0.62, 0.68, 0.38).normalize();
        scene.light_rig.key_color = rgb(186, 178, 224);
        scene.light_rig.key_intensity = 0.62;
        scene.light_rig.ambient_color = rgb(48, 40, 74);
        scene.light_rig.ambient_intensity = 0.24;
        scene.light_rig.shadow_tint = rgb(84, 42, 66);

        let aura_pos = hero_pos.add(Vec3::new(0.0, 1.3, 0.0));
        scene.add_light(PointLight {
            pos: aura_pos,
            color: rgb(124, 218, 248),
            radius: 7.4,
            intensity: 1.75,
        });
        scene.emit_world_glow(aura_pos, 2.3, rgb(104, 212, 246), 0.22);

        // 3. Cast Floor Shadows (Hero, 4 Corner Pillars, up to 16 Monsters)
        scene.add_shadow(ShadowCaster {
            pos: hero_pos,
            radius: 0.68,
            height: 1.75,
        });
        let pillars = [
            (-5.8f32, -3.6f32, 0.0f32),
            (5.8, -3.6, 1.7),
            (-5.8, 3.6, 3.1),
            (5.8, 3.6, 4.9),
        ];
        for &(px, pz, _) in &pillars {
            scene.add_shadow(ShadowCaster {
                pos: Vec3::new(px, 0.0, pz),
                radius: 0.72,
                height: 2.4,
            });
        }

        // Sort/prioritize closest monsters + Reaper bosses for full meshes & shadows
        let mut mon_order: Vec<(usize, f32)> = self
            .monsters
            .iter()
            .enumerate()
            .filter(|(_, m)| m.alive)
            .map(|(i, m)| {
                let d = (m.x - self.px).hypot(m.y - self.py);
                let prio = if m.kind == MonsterKind::Reaper { -100.0 } else { d };
                (i, prio)
            })
            .collect();
        mon_order.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));

        for &(idx, _) in mon_order.iter().take(16) {
            let m = &self.monsters[idx];
            let mp = to_3d(m.x, m.y, 0.0);
            scene.add_shadow(ShadowCaster {
                pos: mp,
                radius: if m.kind == MonsterKind::Reaper { 1.0 } else { 0.48 },
                height: if m.kind == MonsterKind::Reaper { 2.4 } else { 1.45 },
            });
        }

        // 4. Edge-to-Edge Stone Cathedral Floor + Arcane Rune Circle + 4 Flickering Brazier Pillars
        scene.backdrop = Some(WorldBackdrop::FloorPlane {
            y: 0.0,
            base_col: rgb(118, 112, 148),
            accent_col: rgb(146, 134, 186),
            ramp: MaterialRamp::Stone,
            tile_size: 1.25,
        });
        emit_ring_3d(scene, Vec3::new(0.0, 0.06, 0.0), 2.8, 2.8, 20, b'.', rgb(124, 96, 168), 0.75, 175);

        for &(px, pz, ph) in &pillars {
            let flick = 0.85 + 0.15 * (self.t * 9.0 + ph).sin();
            for gy in 0..4 {
                scene.emit_world_cell(WorldCell {
                    pos: Vec3::new(px, 0.25 + gy as f32 * 0.55, pz),
                    normal: Vec3::new(-px.signum() * 0.4, 0.3, -pz.signum() * 0.4).normalize(),
                    base_color: rgb(92, 82, 118),
                    ramp: MaterialRamp::Masonry,
                    emissive: 0.08,
                    glyph_override: Some(b'#'),
                    scale_mul: 1.05,
                });
            }
            let flame_p = Vec3::new(px, 2.25, pz);
            scene.add_light(PointLight {
                pos: flame_p,
                color: rgb(252, 168, 72),
                radius: 5.2,
                intensity: 1.35 * flick,
            });
            scene.emit_world_glow(flame_p, 1.8 * flick, rgb(252, 164, 68), 0.28 * flick);
            emit_glyph_3d(scene, flame_p, b'*', rgb(255, 226, 124), 1.15, 255, 0.0, 0.0);
        }

        // 5. Boss Red Telegraph AoE Circles + Frost Nova / Shockwave Rings
        for tg in &self.telegraphs {
            let progress = 1.0 - (tg.ttl / tg.max_ttl.max(0.01)).clamp(0.0, 1.0);
            let tp = to_3d(tg.x, tg.y, 0.08);
            let rx = (tg.r / self.world_w.max(1.0)) * 14.0;
            let rz = (tg.r / 100.0) * 10.0;
            emit_ring_3d(scene, tp, rx, rz, 16, b'x', rgb(248, 82, 102), 0.85, 235);
            emit_ring_3d(scene, tp, rx * progress, rz * progress, 12, b'+', rgb(255, 212, 118), 0.85, 225);
            scene.add_light(PointLight {
                pos: tp.add(Vec3::new(0.0, 0.6, 0.0)),
                color: rgb(246, 68, 88),
                radius: 3.8,
                intensity: 1.4,
            });
            scene.emit_world_glow(tp, rx.max(1.2), rgb(242, 68, 88), 0.26 + progress * 0.20);
        }
        for r in &self.rings {
            let frac = (r.ttl / r.max_ttl.max(0.01)).clamp(0.0, 1.0);
            let rp = to_3d(r.x, r.y, 0.14);
            let rx = (r.r / self.world_w.max(1.0)) * 14.0;
            let rz = (r.r / 100.0) * 10.0;
            emit_ring_3d(scene, rp, rx, rz, 16, b'*', r.col, 0.90, (frac * 240.0) as u8);
        }

        // 6. Glowing XP Gems
        for g in self.gems.iter().filter(|g| !g.taken).take(32) {
            let bob = 0.28 + (self.t * 4.5 + g.x * 0.2).sin() * 0.08;
            let gp = to_3d(g.x, g.y, bob);
            let (col, ch) = if g.val >= 3 {
                (rgb(252, 214, 96), b'$')
            } else if g.val == 2 {
                (rgb(112, 226, 255), b'+')
            } else {
                (rgb(96, 226, 162), b'*')
            };
            emit_glyph_3d(scene, gp, ch, col, 0.92, 255, 0.62, 0.24);
        }

        // 7. Swarming Cathedral Horde (`mesh_drone` / `mesh_humanoid` / towering `mesh_ronin` Reaper!)
        for (rank, &(idx, _)) in mon_order.iter().enumerate() {
            let m = &self.monsters[idx];
            let mp = to_3d(m.x, m.y, 0.0);
            let myaw = (self.px - m.x).atan2(self.py - m.y);
            let tint = if m.flash > 0.0 {
                Some(rgb(255, 248, 240))
            } else if m.slow_t > 0.0 {
                Some(rgb(124, 226, 255))
            } else {
                None
            };
            if rank < 10 || m.kind == MonsterKind::Reaper {
                match m.kind {
                    MonsterKind::Bat => {
                        let dr = mesh_drone(self.t * 1.4 + m.x * 0.1, rgb(146, 76, 152), rgb(248, 86, 108));
                        scene.emit_mesh(&dr, mp.add(Vec3::new(0.0, 0.85, 0.0)), myaw, 0.72, 0.82, tint);
                    }
                    MonsterKind::Skeleton => {
                        let sk = mesh_humanoid(self.t * 0.9 + m.x * 0.06, rgb(212, 214, 226), rgb(246, 198, 96));
                        scene.emit_mesh(&sk, mp, myaw, 0.72, 0.78, tint);
                    }
                    MonsterKind::Knight => {
                        let kn = mesh_humanoid(self.t * 0.7 + m.x * 0.06, rgb(138, 108, 186), rgb(242, 92, 114));
                        scene.emit_mesh(&kn, mp, myaw, 0.88, 0.82, tint);
                        scene.emit_world_glow(mp.add(Vec3::new(0.0, 0.9, 0.0)), 0.9, rgb(186, 118, 242), 0.18);
                    }
                    MonsterKind::Reaper => {
                        let rp = mesh_ronin(self.t * 0.8, 0.4, rgb(124, 52, 146), rgb(246, 68, 96));
                        scene.emit_mesh(&rp, mp, myaw, 1.15, 0.68, tint);
                        scene.add_light(PointLight {
                            pos: mp.add(Vec3::new(0.0, 1.4, 0.0)),
                            color: rgb(224, 72, 146),
                            radius: 5.5,
                            intensity: 1.5,
                        });
                        scene.emit_world_glow(mp.add(Vec3::new(0.0, 1.2, 0.0)), 2.0, rgb(212, 68, 142), 0.30);
                    }
                }
            } else {
                // Lightweight volumetric ASCII silhouette for distant horde members beyond top 10
                let (ch_h, ch_b, col) = match m.kind {
                    MonsterKind::Bat => (b'v', b'^', rgb(186, 92, 188)),
                    MonsterKind::Skeleton => (b'o', b'H', rgb(206, 210, 224)),
                    MonsterKind::Knight => (b'@', b'#', rgb(168, 118, 232)),
                    MonsterKind::Reaper => (b'@', b'W', rgb(236, 72, 112)),
                };
                let c_use = tint.unwrap_or(col);
                emit_glyph_3d(scene, mp.add(Vec3::new(0.0, 0.95, 0.0)), ch_h, c_use, 0.95, 255, 0.0, 0.0);
                emit_glyph_3d(scene, mp.add(Vec3::new(0.0, 0.45, 0.0)), ch_b, c_use, 1.0, 255, 0.0, 0.0);
            }
        }

        // 8. Chain Lightning Arcs + Fireballs / Shotgun Pellets + Orbiting Silver Blades
        for a in &self.arcs {
            let f = (a.ttl / a.max_ttl.max(0.01)).clamp(0.0, 1.0);
            for pair in a.pts.windows(2) {
                let p0 = to_3d(pair[0].0, pair[0].1, 0.95);
                let p1 = to_3d(pair[1].0, pair[1].1, 0.95);
                let mid = Vec3::new(
                    (p0.x + p1.x) * 0.5 + (self.t * 80.0 + p0.x).sin() * 0.32,
                    1.15,
                    (p0.z + p1.z) * 0.5 + (self.t * 72.0 + p0.z).cos() * 0.25,
                );
                emit_line_3d(scene, p0, mid, 5, b'/', rgb(138, 238, 255), 0.90, (f * 255.0) as u8);
                emit_line_3d(scene, mid, p1, 5, b'\\', rgb(238, 252, 255), 0.90, (f * 255.0) as u8);
                scene.emit_world_glow(p1, 0.95, rgb(124, 232, 255), 0.30 * f);
            }
        }
        for f in &self.projectiles {
            let fp = to_3d(f.x, f.y, 0.78);
            if f.fireball {
                emit_glyph_3d(scene, fp, b'@', rgb(252, 164, 68), 1.12, 255, 1.0, 0.34);
            } else {
                emit_glyph_3d(scene, fp, b'*', rgb(252, 222, 114), 0.84, 255, 0.45, 0.18);
            }
        }
        for (bi, (bx, by)) in self.blade_positions().into_iter().enumerate() {
            let bp = to_3d(bx, by, 0.90);
            if bi < 2 {
                scene.add_light(PointLight {
                    pos: bp,
                    color: rgb(118, 232, 255),
                    radius: 2.6,
                    intensity: 0.95,
                });
            }
            let bch = if ((self.t * 14.0) as usize + bi) % 2 == 0 { b'/' } else { b'\\' };
            emit_glyph_3d(scene, bp, bch, rgb(228, 250, 255), 1.10, 255, 0.75, 0.28);
            emit_glyph_3d(scene, bp.add(Vec3::new(0.14, 0.06, 0.0)), b'*', rgb(104, 224, 252), 0.90, 235, 0.0, 0.0);
        }

        // 9. Playable Cathedral Hunter (`mesh_ronin` scaled 0.74!)
        let blink_hide = self.invuln_t > 0.0 && ((self.t * 18.0) as i32 % 2 == 0);
        if !blink_hide {
            let cloak = if self.hit_flash > 0.0 {
                rgb(255, 248, 240)
            } else {
                rgb(218, 212, 236)
            };
            let slash_f = (self.attack_vis_t / 0.25).clamp(0.0, 1.0);
            let hyaw = if self.facing >= 0.0 { -0.3 } else { 2.85 };
            let hunter = mesh_ronin(self.walk_phase * 0.4, slash_f, cloak, rgb(118, 234, 255));
            scene.emit_mesh(&hunter, hero_pos, hyaw, 0.74, 0.66, None);
        }

        emit_world_particles_3d(&self.particles, scene, |wx, wy| to_3d(wx, wy, 0.75));

        // 10. Playfield Click Target (BEFORE HUD buttons & draft cards!)
        scene.push_hit(HitRegion {
            x: 0.0,
            y: 0.08,
            w: 1.0,
            h: 0.82,
            action: HitAction::Custom(1),
            hover_label: Some(tr(lang, "Ударная волна", "Shockwave").to_string()),
        });

        // 11. Bilingual Top Bar + XP Gauge
        let mins = (self.surv_t as i32) / 60;
        let secs = (self.surv_t as i32) % 60;
        let top_left = format!("VAMPIRE SHELL  {}", hp_hearts(self.hp, 3));
        let top_center = format!(
            "{}: {}  ·  {} {} ({}/{})  ·  {:02}:{:02}  ·  {}: {}",
            tr(lang, "Очки", "Score"),
            fmt_num(self.score),
            tr(lang, "Ур.", "Lv."),
            self.level,
            self.xp,
            self.xp_need,
            mins,
            secs,
            tr(lang, "Фраги", "Kills"),
            self.kills
        );
        let top_right = format!(
            "{} {}  ·  {}%",
            tr(lang, "Рекорд:", "Best:"),
            fmt_num(self.best),
            (self.zoom.cur * 100.0).round() as i32
        );
        CardHud::top_bar(scene, th, top_left, top_center, top_right);

        // XP Progress Bar (borderless slim track so 1-row TTY never renders stray vertical pipe edges)
        scene.hud_box(HudBox {
            x: 0.28,
            y: 0.088,
            w: 0.44,
            h: 0.014,
            bg: rgb(26, 22, 42),
            border: None,
            alpha: 0.90,
            radius: 3.0,
        });
        let xp_frac = (self.xp as f32 / self.xp_need.max(1) as f32).clamp(0.0, 1.0);
        if xp_frac > 0.01 {
            scene.hud_box(HudBox {
                x: 0.28,
                y: 0.088,
                w: 0.44 * xp_frac,
                h: 0.014,
                bg: rgb(104, 224, 184),
                border: None,
                alpha: 0.96,
                radius: 3.0,
            });
        }

        // 12. Clickable Level-Up Upgrade Draft Cards (Bilingual RU + EN!)
        if self.draft_open && self.phase == Phase::Playing {
            scene.hud_box(HudBox {
                x: 0.12,
                y: 0.20,
                w: 0.76,
                h: 0.56,
                bg: rgb(14, 12, 24),
                border: Some(th.gold),
                alpha: 0.92,
                radius: 8.0,
            });
            scene.hud_text(HudText {
                x: 0.50,
                y: 0.25,
                text: format!(
                    "★ {} {} — {} ★",
                    tr(lang, "УРОВЕНЬ", "LEVEL"),
                    self.level,
                    tr(lang, "ВЫБЕРИ УЛУЧШЕНИЕ", "PICK AN UPGRADE")
                ),
                color: th.gold,
                size: 17.0,
                bold: true,
                align: HudAlign::Center,
            });
            for (i, &opt) in self.draft_opts.iter().enumerate() {
                let cx = 0.145 + i as f32 * 0.242;
                let cw = 0.226;
                let cy = 0.30;
                let ch = 0.42;
                let cur_lv = self.level_of(opt);
                let (name, desc, col) = opt.info_lang(cur_lv, lang);
                let selected = i == self.draft_sel;
                scene.hud_box(HudBox {
                    x: cx,
                    y: cy,
                    w: cw,
                    h: ch,
                    bg: if selected { lerp_rgb(th.panel, col, 0.20) } else { th.panel },
                    border: Some(if selected { col } else { th.border }),
                    alpha: 0.95,
                    radius: 6.0,
                });
                let lv_txt = if opt == UpgradeKind::Vitality {
                    tr(lang, "ЛЕЧЕНИЕ", "HEAL").to_string()
                } else {
                    format!("{} {}→{}", tr(lang, "Ур.", "Lv."), cur_lv, cur_lv + 1)
                };
                scene.hud_text(HudText {
                    x: cx + cw * 0.5,
                    y: cy + 0.055,
                    text: format!("[{}]  {}", i + 1, lv_txt),
                    color: th.muted,
                    size: 12.0,
                    bold: true,
                    align: HudAlign::Center,
                });
                scene.hud_text(HudText {
                    x: cx + cw * 0.5,
                    y: cy + 0.145,
                    text: name.to_string(),
                    color: col,
                    size: 14.0,
                    bold: true,
                    align: HudAlign::Center,
                });
                scene.hud_text(HudText {
                    x: cx + cw * 0.5,
                    y: cy + 0.235,
                    text: desc.to_string(),
                    color: th.text,
                    size: 12.0,
                    bold: false,
                    align: HudAlign::Center,
                });
                scene.hud_button(
                    cx + 0.02,
                    cy + ch - 0.085,
                    cw - 0.04,
                    0.062,
                    tr(lang, "ВЫБРАТЬ", "SELECT"),
                    HitAction::Custom(10 + i as u32),
                    col,
                    selected,
                );
            }
        }

        // Bottom Dock + Clickable Action Buttons
        draw_bottom_dock_3d(scene, th);
        let by = 0.917;
        let bh = 0.056;
        scene.hud_button(
            0.025,
            by,
            0.25,
            bh,
            if self.shock_cd <= 0.05 {
                tr(lang, "✦ УДАРНАЯ ВОЛНА [Space]", "✦ SHOCKWAVE [Space]")
            } else {
                tr(lang, "✦ ЗАРЯДКА...", "✦ CHARGING...")
            },
            HitAction::Custom(1),
            th.gold,
            self.shock_cd <= 0.05,
        );
        scene.hud_button(0.295, by, 0.065, bh, "◀", HitAction::Custom(20), th.accent2, false);
        scene.hud_button(0.365, by, 0.065, bh, "▲", HitAction::Custom(21), th.accent2, false);
        scene.hud_button(0.435, by, 0.065, bh, "▼", HitAction::Custom(22), th.accent2, false);
        scene.hud_button(0.505, by, 0.065, bh, "▶", HitAction::Custom(23), th.accent2, false);
        scene.hud_button(
            0.735,
            by,
            0.17,
            bh,
            tr(lang, "↻ ЗАНОВО [R]", "↻ RESTART [R]"),
            HitAction::Key(Key::Restart),
            th.muted,
            false,
        );
        scene.hud_button(
            0.915,
            by,
            0.06,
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
                    "[WASD / Стрелки] Кружи по собору  ·  [Space] Ударная волна",
                    "[WASD / Arrows] Kite the cathedral horde  ·  [Space] Shockwave",
                ),
                tr(
                    lang,
                    "Собирай кристаллы XP и кликай карточки усилений [1-3]! Босс Жнец на 00:45.",
                    "Collect XP gems & click upgrade cards [1-3]! Grim Reaper arrives at 00:45.",
                ),
            ];
            draw_start_overlay_3d(
                scene,
                th,
                lang,
                "VAMPIRE SHELL",
                tr(
                    lang,
                    "Изометрический собор — орды теней, орбитальные клинки и молнии!",
                    "Isometric cathedral — encroaching swarms, orbital blades & chain lightning!",
                ),
                &tips,
            );
        } else if self.phase == Phase::GameOver {
            let stats_line = format!(
                "{}: {}  ·  {}: {}  ·  {}: {}  ·  {}: {}",
                tr(lang, "Счёт", "Score"),
                fmt_num(self.score),
                tr(lang, "Уровень", "Level"),
                self.level,
                tr(lang, "Фраги", "Kills"),
                self.kills,
                tr(lang, "Рекорд", "Best"),
                fmt_num(self.best)
            );
            draw_gameover_overlay_3d(
                scene,
                th,
                lang,
                tr(lang, "ПАЛ В СОБОРЕ", "FALLEN IN THE CATHEDRAL"),
                &self.death.cause,
                &self.death.tip,
                &stats_line,
            );
        }

        if self.show_help {
            let lines = [
                tr(
                    lang,
                    "• Оружие бьёт автоматически: Клинки, Молния, Дробовик, Лёд и Огненные шары.",
                    "• Weapons auto-fire: Orbital Blades, Chain Lightning, Buckshot, Frost & Hellfire.",
                ),
                tr(
                    lang,
                    "• [Space / Клик] выпускает Ударную волну, отбрасывая окружившую орду.",
                    "• [Space / Click] triggers a Shockwave knocking back nearby monsters.",
                ),
                tr(
                    lang,
                    "• Собирай кристаллы XP и выбирай усиления кликом или клавишами [1 / 2 / 3].",
                    "• Gather XP gems and pick upgrades by clicking cards or pressing [1 / 2 / 3].",
                ),
                tr(
                    lang,
                    "• На 00:45 приходит Жнец — выходи из красных кругов телеграфа до удара!",
                    "• At 00:45 the Grim Reaper spawns — step out of crimson telegraph circles!",
                ),
                tr(
                    lang,
                    "• Камера плавно отдаляется по мере роста орды; [+/-] регулирует зум.",
                    "• Camera zooms out smoothly as swarms grow; use [+/-] to tune zoom.",
                ),
            ];
            draw_help_overlay_3d(
                scene,
                th,
                lang,
                tr(lang, "ПРАВИЛА · VAMPIRE SHELL", "RULES · VAMPIRE SHELL"),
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

pub fn create_vampire_shell(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(VampireShell::new(w, h))
}
