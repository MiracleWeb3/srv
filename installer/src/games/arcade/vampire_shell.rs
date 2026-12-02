//! Game 5: Vampire Shell — Atmospheric catacombs Horde Survivor roguelike with
//! 4 auto-weapons (Orbiting Blades, Chain Lightning, Frost Ring, Fireballs),
//! manual Shockwave [Space], 3-card Russian Level-Up Draft [1-3], and giant Reaper Boss!

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::sprite::{blit_sprite_centered, PopupManager, OUTLINE_DARK};
use crate::engine::ui::{
    draw_action_buttons, draw_bar_px, draw_gameover_card, draw_help_card, draw_here_marker,
    draw_start_card, draw_top_stats, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::arcade::{draw_ground_shadow, shake_offset, DeathInfo, Phase, Stage, WorldParticles};
use crate::term::Key;

const PAL_VAMP: &[(char, Rgb)] = &[
    ('W', rgb(246, 244, 238)), // ivory mask / skeleton bone
    ('C', rgb(104, 218, 246)), // hunter eyes / ice / blades
    ('G', rgb(246, 204, 96)),  // gold trim / flame core
    ('O', rgb(236, 134, 62)),  // torch / fireball amber
    ('M', rgb(156, 98, 198)),  // royal violet mantle
    ('P', rgb(92, 54, 126)),   // dark cloak shade
    ('R', rgb(232, 82, 102)),  // crimson danger / bat / reaper
    ('D', rgb(34, 30, 46)),    // dark armor / boots
    ('S', rgb(158, 174, 196)), // steel blade / knight plate
    ('E', rgb(104, 216, 152)), // emerald XP gem
];

// Large 11×13 Hunter (~30×35 px on 270×65!)
const HUNTER_F0: &[&str] = &[
    "....MMM....",
    "...MMMMM...",
    "..MMWWWMM..",
    "..MWCWCWM..",
    "...MMWMM...",
    "..PPGGGPP..",
    ".PPMMMMMPP.",
    ".PMMMMMMMP.",
    "..PPMMMPP..",
    "...DD.DD...",
    "..DD...DD..",
    "..GG...GG..",
    "...........",
];

const HUNTER_F1: &[&str] = &[
    "....MMM....",
    "...MMMMM...",
    "..MMWWWMM..",
    "..MWCWCWM..",
    "...MMWMM...",
    "..PPGGGPP..",
    ".PPMMMMMPP.",
    ".PMMMMMMMP.",
    "..PPMMMPP..",
    "....DDD....",
    "...DD.DD...",
    "...GG.GG...",
    "...........",
];

const BAT_F0: &[&str] = &[
    "R........R",
    "RR..MM..RR",
    "RRRMGGMRRR",
    ".RRRRRRRR.",
    "..PP..PP..",
    "..........",
];

const BAT_F1: &[&str] = &[
    "....MM....",
    "...MGGM...",
    ".RRRRRRRR.",
    "RR.PPPP.RR",
    "R........R",
    "..........",
];

const SKELETON_SPR: &[&str] = &[
    "...WWW...",
    "..WWWWW..",
    "..WGWGW..",
    "...WWW...",
    "..W.W.W..",
    ".WWWWWWW.",
    "...WWW...",
    "..W...W..",
    "..W...W..",
    ".WW...WW.",
];

const KNIGHT_SPR: &[&str] = &[
    "....RRR....",
    "...SSSSS...",
    "..SSDRDSS..",
    "..SSGGGSS..",
    ".SDSSSSSDS.",
    "SSSDSSSDSSS",
    "S.SSSSSSS.S",
    "...SD.DS...",
    "..SD...DS..",
    "..SS...SS..",
];

// Huge 20×14 Grim Reaper Boss (~54×38 px on 270×65!)
const REAPER_SPR: &[&str] = &[
    ".......DDDDDD.....SS",
    ".....DDDDDDDDDD..SSW",
    "....DDDWWWWWWDDD.SS.",
    "....DDWRRWWWRWDD.S..",
    "....DDDWWWWWWDDDS...",
    "...DDDDDDDDDDDDSS...",
    "..DDDPPRRRRRPPDS....",
    ".DDDDPPRMMMRPPDS....",
    ".DDD.PPRMMMRPPD.....",
    "..DD..PPRRRPP.D.....",
    ".....DDPPPPPDD......",
    "....DDD..P..DDD.....",
    "...DD....P....DD....",
    "....................",
];

const BLADE_SPR: &[&str] = &[
    "..WW..",
    ".WCCW.",
    "WCCCCW",
    ".WCCW.",
    "..SS..",
];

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
    alive: bool,
}

struct XpGem {
    x: f32,
    y: f32,
    val: i32,
    taken: bool,
}

struct Fireball {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    dmg: i32,
    ttl: f32,
    alive: bool,
}

struct LightningArc {
    pts: Vec<(f32, f32)>,
    ttl: f32,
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
            UpgradeKind::Fireball => (
                "ОГНЕННЫЙ ШАР",
                if cur_lv == 0 {
                    "Взрывные шары по орде"
                } else {
                    "+урон и больше шаров"
                },
                rgb(246, 178, 76),
            ),
            UpgradeKind::Vitality => (
                "СВЕТ ЖИЗНИ",
                "+1 ♥ сердце и волна урона",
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
    rng: Rng,
    phase: Phase,
    show_help: bool,

    // Hunter
    px: f32,
    py: f32,
    vx: f32,
    vy: f32,
    facing: f32,
    hp: i32,
    invuln_t: f32,
    hit_flash: f32,
    shock_cd: f32,

    // Weapons & Draft
    lv_blades: i32,
    lv_lightning: i32,
    lv_frost: i32,
    lv_fireball: i32,
    blade_angle: f32,
    cd_lightning: f32,
    cd_frost: f32,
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
    gems: Vec<XpGem>,
    fireballs: Vec<Fireball>,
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
            rng: Rng::from_time(),
            phase: Phase::Start,
            show_help: false,
            px: world_w * 0.5,
            py: 52.0,
            vx: 0.0,
            vy: 0.0,
            facing: 1.0,
            hp: 3,
            invuln_t: 0.0,
            hit_flash: 0.0,
            shock_cd: 0.0,
            lv_blades: 1,
            lv_lightning: 1,
            lv_frost: 0,
            lv_fireball: 0,
            blade_angle: 0.0,
            cd_lightning: 1.1,
            cd_frost: 2.0,
            cd_fireball: 1.5,
            blade_tick: 0.0,
            level: 1,
            xp: 0,
            xp_need: 6,
            draft_open: false,
            draft_opts: [UpgradeKind::Blades, UpgradeKind::Lightning, UpgradeKind::Frost],
            draft_sel: 0,
            t: 0.0,
            surv_t: 0.0,
            next_reaper_t: 45.0,
            spawn_cd: 0.75,
            kills: 0,
            score: 0,
            best: 0,
            ever_played: false,
            hitstop: 0.0,
            shake: 0.0,
            monsters: Vec::new(),
            gems: Vec::new(),
            fireballs: Vec::new(),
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
        self.gems.clear();
        self.fireballs.clear();
        self.arcs.clear();
        self.rings.clear();
        self.particles.clear();
        self.popups.clear();

        self.px = self.world_w * 0.5;
        self.py = 52.0;

        // Place initial horde ring around edges + a few gems so screen is alive immediately!
        let spots = [
            (self.world_w * 0.14, 24.0, MonsterKind::Bat),
            (self.world_w * 0.86, 26.0, MonsterKind::Bat),
            (self.world_w * 0.16, 78.0, MonsterKind::Skeleton),
            (self.world_w * 0.84, 76.0, MonsterKind::Skeleton),
            (self.world_w * 0.88, 52.0, MonsterKind::Knight),
        ];
        for &(x, y, kind) in &spots {
            self.monsters.push(Self::make_monster(kind, x, y, 1.0));
        }
        for &(gx, gy) in &[
            (self.world_w * 0.34, 42.0),
            (self.world_w * 0.66, 60.0),
            (self.world_w * 0.62, 34.0),
        ] {
            self.gems.push(XpGem {
                x: gx,
                y: gy,
                val: 2,
                taken: false,
            });
        }
    }

    fn make_monster(kind: MonsterKind, x: f32, y: f32, mult: f32) -> Monster {
        let (hp, speed) = match kind {
            MonsterKind::Bat => ((2.0 * mult) as i32, 21.0),
            MonsterKind::Skeleton => ((4.0 * mult) as i32, 14.5),
            MonsterKind::Knight => ((9.0 * mult) as i32, 10.5),
            MonsterKind::Reaper => ((42.0 * mult) as i32, 13.0),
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
            alive: true,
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
        self.shock_cd = 0.0;
        self.lv_blades = 1;
        self.lv_lightning = 1;
        self.lv_frost = 0;
        self.lv_fireball = 0;
        self.blade_angle = 0.0;
        self.cd_lightning = 1.0;
        self.cd_frost = 2.0;
        self.cd_fireball = 1.2;
        self.blade_tick = 0.0;
        self.level = 1;
        self.xp = 0;
        self.xp_need = 6;
        self.draft_open = false;
        self.draft_sel = 0;
        self.surv_t = 0.0;
        self.next_reaper_t = 45.0;
        self.spawn_cd = 0.75;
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
            UpgradeKind::Fireball => self.lv_fireball,
            UpgradeKind::Vitality => 0,
        }
    }

    fn open_draft(&mut self, sfx: &mut Sfx) {
        let mut pool = vec![
            UpgradeKind::Blades,
            UpgradeKind::Lightning,
            UpgradeKind::Frost,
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
        self.shock_cd = 3.8;
        self.shake = 0.7;
        sfx.play(SfxKind::Boost);
        self.rings.push(RingFx {
            x: self.px,
            y: self.py,
            r: 4.0,
            max_r: 36.0,
            col: rgb(246, 204, 96),
            ttl: 0.34,
            max_ttl: 0.34,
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
            if d < 38.0 {
                let nx = if d > 0.1 { dx / d } else { 1.0 };
                let ny = if d > 0.1 { dy / d } else { 0.0 };
                let push = if m.kind == MonsterKind::Reaper { 10.0 } else { 24.0 };
                m.x = (m.x + nx * push).clamp(8.0, self.world_w - 8.0);
                m.y = (m.y + ny * push).clamp(10.0, 92.0);
                m.hp -= 3;
                m.flash = 0.14;
            }
        }
        self.push_popup_world(self.px, self.py - 16.0, "УДАРНАЯ ВОЛНА!", self.theme.bg, self.theme.gold);
    }

    fn blade_positions(&self) -> Vec<(f32, f32)> {
        let count = (1 + self.lv_blades).clamp(2, 6) as usize;
        let rad = 18.0 + (self.lv_blades.min(4) as f32) * 1.4;
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let a = self.blade_angle + (i as f32 / count as f32) * std::f32::consts::TAU;
            out.push((self.px + a.cos() * rad, self.py + a.sin() * rad * 0.85));
        }
        out
    }

    fn spawn_edge_monster(&mut self, kind: MonsterKind) {
        let side = self.rng.range_usize(0, 4);
        let (x, y) = match side {
            0 => (self.rng.range_f32(8.0, self.world_w - 8.0), 6.0),
            1 => (self.rng.range_f32(8.0, self.world_w - 8.0), 94.0),
            2 => (6.0, self.rng.range_f32(10.0, 90.0)),
            _ => (self.world_w - 6.0, self.rng.range_f32(10.0, 90.0)),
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
            56.0,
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
}

impl Game for VampireShell {
    fn title(&self) -> &str {
        "Vampire Shell"
    }

    fn resize(&mut self, w: usize, h: usize) {
        self.w = w.max(40);
        self.h = h.max(16);
        self.world_w = Stage::world_w_for(w, h);
        self.px = self.px.clamp(12.0, self.world_w - 12.0);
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
                    self.vx = (self.vx - 54.0).clamp(-96.0, 96.0);
                    self.facing = -1.0;
                }
                Key::Right => {
                    self.vx = (self.vx + 54.0).clamp(-96.0, 96.0);
                    self.facing = 1.0;
                }
                Key::Up => self.vy = (self.vy - 48.0).clamp(-84.0, 84.0),
                Key::Down => self.vy = (self.vy + 48.0).clamp(-84.0, 84.0),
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
        if self.show_help || self.draft_open {
            return;
        }
        self.particles.step(dt);
        self.popups.step(dt);
        self.shake = (self.shake - dt * 3.8).max(0.0);

        if self.phase == Phase::Start {
            self.blade_angle += dt * 3.2;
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

        // Smooth hunter movement
        self.px = (self.px + self.vx * dt).clamp(10.0, self.world_w - 10.0);
        self.py = (self.py + self.vy * dt).clamp(12.0, 90.0);
        let damp = (1.0 - dt * 5.8).clamp(0.0, 1.0);
        self.vx *= damp;
        self.vy *= damp;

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
        self.blade_angle += dt * (3.3 + self.lv_blades as f32 * 0.45);
        self.blade_tick -= dt;
        if self.blade_tick <= 0.0 {
            self.blade_tick = 0.14;
            let blades = self.blade_positions();
            let bdmg = 1 + self.lv_blades / 2;
            for m in &mut self.monsters {
                if !m.alive {
                    continue;
                }
                let hit_r = if m.kind == MonsterKind::Reaper { 14.0 } else { 9.0 };
                for &(bx, by) in &blades {
                    if (m.x - bx).abs() < hit_r && (m.y - by).abs() < hit_r {
                        m.hp -= bdmg;
                        m.flash = 0.09;
                        self.particles.burst(
                            &mut self.rng,
                            m.x,
                            m.y,
                            5,
                            30.0,
                            rgb(104, 218, 246),
                            rgb(246, 244, 238),
                            0.0,
                        );
                        break;
                    }
                }
            }
        }

        // 2. Chain Lightning auto-weapon
        if self.lv_lightning > 0 {
            self.cd_lightning -= dt;
            if self.cd_lightning <= 0.0 && !self.monsters.is_empty() {
                self.cd_lightning = (1.85 - self.lv_lightning as f32 * 0.16).clamp(0.85, 1.85);
                let chains = (1 + self.lv_lightning).min(6) as usize;
                let ldmg = 2 + self.lv_lightning;
                let mut visited: Vec<usize> = Vec::new();
                let mut pts = vec![(self.px, self.py)];
                let mut cx = self.px;
                let mut cy = self.py;
                for _ in 0..chains {
                    let mut best_i: Option<usize> = None;
                    let mut best_d = 68.0f32;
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
                    self.arcs.push(LightningArc { pts, ttl: 0.22 });
                    sfx.play(SfxKind::Laser);
                }
            }
        }

        // 3. Frost Ring auto-weapon
        if self.lv_frost > 0 {
            self.cd_frost -= dt;
            if self.cd_frost <= 0.0 {
                self.cd_frost = (3.1 - self.lv_frost as f32 * 0.22).clamp(1.6, 3.1);
                let rad = 26.0 + self.lv_frost as f32 * 5.0;
                self.rings.push(RingFx {
                    x: self.px,
                    y: self.py,
                    r: 4.0,
                    max_r: rad,
                    col: rgb(104, 218, 246),
                    ttl: 0.36,
                    max_ttl: 0.36,
                });
                let px = self.px;
                let py = self.py;
                let fdmg = 1 + self.lv_frost;
                for m in &mut self.monsters {
                    if m.alive && (m.x - px).hypot(m.y - py) <= rad {
                        m.slow_t = 2.4;
                        m.hp -= fdmg;
                        m.flash = 0.12;
                    }
                }
            }
        }

        // 4. Fireball auto-weapon
        if self.lv_fireball > 0 {
            self.cd_fireball -= dt;
            if self.cd_fireball <= 0.0 && !self.monsters.is_empty() {
                self.cd_fireball = (1.6 - self.lv_fireball as f32 * 0.14).clamp(0.75, 1.6);
                let shots = (1 + (self.lv_fireball - 1) / 2).min(3);
                let mut nearest = (self.px + 20.0, self.py);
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
                    self.fireballs.push(Fireball {
                        x: self.px,
                        y: self.py,
                        vx: a.cos() * 74.0,
                        vy: a.sin() * 74.0,
                        dmg: 3 + self.lv_fireball,
                        ttl: 2.0,
                        alive: true,
                    });
                }
            }
        }

        // Fireballs step & AoE explode
        for f in &mut self.fireballs {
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
            let mut hit = false;
            for m in &self.monsters {
                if m.alive && (m.x - f.x).hypot(m.y - f.y) < 9.5 {
                    hit = true;
                    break;
                }
            }
            if hit {
                f.alive = false;
                for m in &mut self.monsters {
                    if m.alive && (m.x - f.x).hypot(m.y - f.y) < 18.0 {
                        m.hp -= f.dmg;
                        m.flash = 0.12;
                    }
                }
                self.particles.burst(
                    &mut self.rng,
                    f.x,
                    f.y,
                    14,
                    50.0,
                    rgb(246, 204, 96),
                    rgb(236, 114, 62),
                    0.0,
                );
            }
        }
        self.fireballs.retain(|f| f.alive);

        // Spawn horde & Reaper Boss!
        if self.surv_t >= self.next_reaper_t {
            self.next_reaper_t += 50.0;
            self.spawn_edge_monster(MonsterKind::Reaper);
            self.push_popup_world(
                self.world_w * 0.5,
                22.0,
                "⚠ ЖНЕЦ ПРИШЁЛ В КАТАКОМБЫ!",
                self.theme.bg,
                self.theme.bad,
            );
        }
        self.spawn_cd -= dt;
        if self.spawn_cd <= 0.0 && self.monsters.len() < 26 {
            let roll = self.rng.range_usize(0, 100);
            let kind = if roll < 48 {
                MonsterKind::Bat
            } else if roll < 82 {
                MonsterKind::Skeleton
            } else {
                MonsterKind::Knight
            };
            self.spawn_edge_monster(kind);
            self.spawn_cd = (0.88 - self.surv_t * 0.0045).clamp(0.32, 0.88);
        }

        // Process monster deaths & movement
        let px = self.px;
        let py = self.py;
        let mut contact: Option<(MonsterKind, f32, f32)> = None;
        let mut reaper_slain: Option<(f32, f32)> = None;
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
                    MonsterKind::Skeleton => (70, 2),
                    MonsterKind::Knight => (140, 3),
                    MonsterKind::Reaper => (900, 8),
                };
                self.score += pts;
                self.best = self.best.max(self.score);
                self.gems.push(XpGem {
                    x: m.x,
                    y: m.y,
                    val: gem_v,
                    taken: false,
                });
                self.particles.burst(
                    &mut self.rng,
                    m.x,
                    m.y,
                    if m.kind == MonsterKind::Reaper { 36 } else { 10 },
                    52.0,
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

            let hit_d = if m.kind == MonsterKind::Reaper { 12.0 } else { 8.5 };
            if d < hit_d {
                contact = Some((m.kind, m.x, m.y));
            }
        }
        self.monsters.retain(|m| m.alive);

        if let Some((rx, ry)) = reaper_slain {
            self.hp = (self.hp + 1).min(3);
            sfx.play(SfxKind::Win);
            self.push_popup_world(rx, ry - 10.0, "ЖНЕЦ ПОВЕРЖЕН! +900 · +1 ♥", self.theme.bg, self.theme.gold);
        }

        if let Some((mk, mx, my)) = contact {
            let (cause, tip) = match mk {
                MonsterKind::Reaper => (
                    "Удар косой Жнеца",
                    "Держи дистанцию [WASD], отталкивай его [Space] и качай Молнию/Огненные шары!",
                ),
                MonsterKind::Knight => (
                    "Зажат бронированным рыцарем",
                    "Используй Ударную волну [Space], чтобы отбросить орду вокруг себя!",
                ),
                _ => (
                    "Окружён ордой катакомб",
                    "Двигайся по кругу [WASD], чтобы орбитальные клинки косили врагов, и жми [Space]!",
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
            if d < 28.0 && d > 0.1 {
                g.x += (dx / d) * 86.0 * dt;
                g.y += (dy / d) * 86.0 * dt;
            }
            if d < 8.5 {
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
        let (sx_off, sy_off) = shake_offset(self.shake, self.t, st.scale);

        // 1. Dark noir stone catacombs floor
        canvas.clear_grad_v(rgb(15, 12, 20), rgb(20, 15, 26));
        let tile = (16.0 * st.scale).round().max(10.0) as i32;
        let seam = rgb(26, 21, 34);
        let mut gx = 0;
        while gx < canvas.pw as i32 {
            canvas.fill_rect_px(gx, st.top_px, 1, (st.bot_px - st.top_px).max(1), seam);
            gx += tile;
        }
        let mut gy = st.top_px;
        while gy < st.bot_px {
            canvas.fill_rect_px(0, gy, canvas.pw as i32, 1, seam);
            gy += tile;
        }
        // 4 subtle flickering corner wall braziers
        let flick = (self.t * 9.0).sin() * 0.5 + 0.5;
        let torch_col = lerp_rgb(rgb(198, 108, 46), rgb(246, 198, 86), flick);
        for &(tx, ty) in &[
            (8.0, 12.0),
            (self.world_w - 8.0, 12.0),
            (8.0, 90.0),
            (self.world_w - 8.0, 90.0),
        ] {
            let cx = st.px_x(tx);
            let cy = st.px_y(ty);
            let r = (2.2 * st.scale).clamp(2.0, 5.0) as i32;
            canvas.fill_circle_px(cx, cy, r + 1, rgb(42, 34, 48));
            canvas.fill_circle_px(cx, cy, r, torch_col);
        }

        // 2. XP Bar neatly along top edge
        let xp_w = (canvas.pw as i32 / 3).clamp(26, 96);
        let xp_x = (canvas.pw as i32 - xp_w) / 2;
        draw_bar_px(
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

        // 3. Expanding Frost / Shockwave Rings
        for r in &self.rings {
            let rad = st.len_x(r.r);
            canvas.stroke_circle_px(st.px_x(r.x) + sx_off, st.px_y(r.y) + sy_off, rad, r.col);
        }

        // 4. XP Gems
        for g in &self.gems {
            if g.taken {
                continue;
            }
            let x = st.px_x(g.x) + sx_off;
            let y = st.px_y(g.y) + sy_off;
            let col = if g.val >= 3 {
                rgb(246, 204, 96)
            } else if g.val == 2 {
                rgb(104, 218, 246)
            } else {
                rgb(104, 216, 152)
            };
            let r = (1.7 * st.scale).round().clamp(1.0, 3.0) as i32;
            canvas.fill_circle_px(x, y, r + 1, OUTLINE_DARK);
            canvas.fill_circle_px(x, y, r, col);
        }

        // 5. Horde Monsters & Reaper Boss
        let bat_spr = if ((self.t * 8.0) as usize) % 2 == 0 {
            BAT_F0
        } else {
            BAT_F1
        };
        for m in &self.monsters {
            if !m.alive {
                continue;
            }
            let mx = st.px_x(m.x) + sx_off;
            let my = st.px_y(m.y) + sy_off;
            let (spr, sc) = match m.kind {
                MonsterKind::Bat => (bat_spr, st.scale * 0.88),
                MonsterKind::Skeleton => (SKELETON_SPR, st.scale * 0.96),
                MonsterKind::Knight => (KNIGHT_SPR, st.scale * 1.05),
                MonsterKind::Reaper => (REAPER_SPR, st.scale * 1.08),
            };
            let flash = if m.flash > 0.0 {
                Some(rgb(252, 248, 240))
            } else if m.slow_t > 0.0 {
                Some(rgb(138, 218, 246))
            } else {
                None
            };
            draw_ground_shadow(canvas, mx, my + (5.5 * sc) as i32, (4.5 * sc) as i32);
            blit_sprite_centered(
                canvas,
                spr,
                PAL_VAMP,
                mx,
                my,
                sc,
                sc,
                m.x > self.px,
                Some(OUTLINE_DARK),
                flash,
            );
            if m.kind == MonsterKind::Knight || m.kind == MonsterKind::Reaper {
                let bw = if m.kind == MonsterKind::Reaper {
                    (20.0 * st.scale) as i32
                } else {
                    (10.0 * st.scale) as i32
                };
                draw_bar_px(
                    canvas,
                    mx - bw / 2,
                    my - (8.0 * sc) as i32,
                    bw,
                    2,
                    m.hp as f32 / m.max_hp.max(1) as f32,
                    rgb(232, 82, 102),
                    rgb(246, 204, 96),
                    rgb(26, 22, 34),
                );
            }
        }

        // 6. Chain Lightning jagged arcs & Fireballs
        for a in &self.arcs {
            for pair in a.pts.windows(2) {
                let x0 = st.px_x(pair[0].0) + sx_off;
                let y0 = st.px_y(pair[0].1) + sy_off;
                let x1 = st.px_x(pair[1].0) + sx_off;
                let y1 = st.px_y(pair[1].1) + sy_off;
                let midx = (x0 + x1) / 2 + ((self.t * 90.0).sin() * 4.0) as i32;
                let midy = (y0 + y1) / 2 + ((self.t * 75.0).cos() * 4.0) as i32;
                canvas.thick_line_px(x0, y0, midx, midy, 2, rgb(104, 218, 246));
                canvas.thick_line_px(midx, midy, x1, y1, 2, rgb(104, 218, 246));
                canvas.line_px(x0, y0, midx, midy, rgb(246, 250, 255));
                canvas.line_px(midx, midy, x1, y1, rgb(246, 250, 255));
            }
        }
        for f in &self.fireballs {
            let x = st.px_x(f.x) + sx_off;
            let y = st.px_y(f.y) + sy_off;
            let r = (2.3 * st.scale).round().clamp(2.0, 5.0) as i32;
            canvas.fill_circle_px(x, y, r + 1, OUTLINE_DARK);
            canvas.fill_circle_px(x, y, r, rgb(236, 134, 62));
            canvas.fill_circle_px(x, y, (r - 1).max(1), rgb(254, 232, 146));
        }

        // 7. Orbiting Blades & Hunter Hero
        for (bx, by) in self.blade_positions() {
            blit_sprite_centered(
                canvas,
                BLADE_SPR,
                PAL_VAMP,
                st.px_x(bx) + sx_off,
                st.px_y(by) + sy_off,
                st.scale * 0.9,
                st.scale * 0.9,
                false,
                Some(OUTLINE_DARK),
                None,
            );
        }

        let hx = st.px_x(self.px) + sx_off;
        let hy = st.px_y(self.py) + sy_off;
        draw_ground_shadow(canvas, hx, hy + (6.5 * st.scale) as i32, (6.0 * st.scale) as i32);

        let blink_hide = self.invuln_t > 0.0 && ((self.t * 18.0) as i32 % 2 == 0);
        if !blink_hide {
            let spr = if ((self.t * 7.0) as usize) % 2 == 0 {
                HUNTER_F0
            } else {
                HUNTER_F1
            };
            let flash = if self.hit_flash > 0.0 {
                Some(rgb(252, 248, 240))
            } else {
                None
            };
            blit_sprite_centered(
                canvas,
                spr,
                PAL_VAMP,
                hx,
                hy,
                st.scale * 1.02,
                st.scale * 1.02,
                self.facing < 0.0,
                Some(OUTLINE_DARK),
                flash,
            );
        }

        // 8. Particles & Popups
        self.particles.render(canvas, &st, sx_off, sy_off);
        self.popups.render(canvas);

        // 9. Top Stats & Action Buttons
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

        // 10. Level-Up 3-Card Russian Draft Overlay!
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
                    canvas.put_text_centered(
                        cx + 1,
                        cw - 2,
                        y0 + ch - 2,
                        "▶ [Space / Enter]",
                        th.gold,
                        Some(bg),
                        true,
                    );
                }
            }
        }

        // 11. Start / Game Over / Help Cards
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
                "VAMPIRE SHELL",
                "Уклоняйся от орды катакомб, собирай кристаллы и качай билд!",
                &[
                    ("✦ КЛИНКИ", rgb(104, 218, 246), "Авто-оружие: клинки, молнии, лёд и огонь"),
                    ("◆ КРИСТАЛЛ", rgb(104, 216, 152), "Опыт XP — на новом уровне выбери 1 из 3 карт!"),
                    ("☠ ЖНЕЦ", rgb(232, 82, 102), "Босс появляется на 00:45 — победи и получи +1 ♥!"),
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
                "ПАЛ В КАТАКОМБАХ",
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
                    "• Всё оружие атакует автоматически — твоя главная задача грамотно маневрировать!",
                    "• [Space] выпускает Ударную волну, которая отбрасывает врагов и даёт передышку.",
                    "• Собирай изумрудные и золотые кристаллы XP (они притягиваются магнитом).",
                    "• На каждом уровне выбирай 1 из 3 крупных карточек [1 / 2 / 3]: Клинки, Молния, Лёд, Огонь.",
                    "• Каждые 45 секунд приходит гигантский босс Жнец — за его победу дают +900 и +1 ♥!",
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

pub fn create_vampire_shell(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(VampireShell::new(w, h))
}
