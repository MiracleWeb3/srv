//! Cargo & Rust — 64-bit HD Star-Sector Logistics Map + Cutaway Freighter Survival Simulator!
//! Zoomed-out star sector (`draw_hd_space_backdrop`), 5 Phong-lit 3D planets/stations with orbital rings,
//! glowing `aa_line_hd` trade lanes, supply/demand multipliers, animated shaded freighters with thruster
//! plumes, Pirate Encounter Defense turret [E], 4 HD cutaway compartments, EVA engineer & station upgrades!

use crate::audio::{Sfx, SfxKind};
use crate::engine::builders::CardHud;
use crate::engine::canvas::PixelCanvas;
use crate::engine::hd::{
    draw_hd_astronaut, draw_hd_brazier_fire, draw_hd_freighter, draw_hd_space_backdrop,
    draw_hd_space_enemy, HD_OUTLINE,
};
use crate::engine::hd_atlas::{fill_tiled_hd, TileId};
use crate::engine::lighting::{MaterialRamp, PointLight, ShadowCaster, Vec3};
use crate::engine::mesh3d::{mesh_box, mesh_humanoid, mesh_sphere, mesh_starfighter};
use crate::engine::scene::{AsciiScene, Camera3D, HudAlign, HudBox, HudText, WorldCell};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_here_marker, draw_start_card,
    draw_top_stats, draw_turn_banner, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::strategy::{
    draw_bar_hd, draw_hud_bar, draw_modal_card, emit_3d_glyph, emit_3d_line, emit_3d_ring,
    handle_zoom_key, step_zoom, wrap_text, Stage,
};
use crate::i18n::{tr, Lang};
use crate::input::{HitAction, HitRegion};
use crate::term::Key;

const ROOM_NAMES: [&str; 4] = ["Двигатель", "Реактор", "О2-Отсек", "Трюм"];

#[derive(Clone, Copy)]
struct StationSpec {
    name: &'static str,
    supply: &'static str,
    demand: &'static str,
    nx: f32, // 0.08..0.92 across star map width
    ny: f32, // 0.22..0.78 across star map height
    radius: f32,
    base_col: Rgb,
    rim_col: Rgb,
    has_ring: bool,
    demand_mult: f32,
}

const STATIONS: [StationSpec; 5] = [
    StationSpec {
        name: "Титан-IV",
        supply: "+РУДА",
        demand: "-О2",
        nx: 0.12,
        ny: 0.54,
        radius: 5.5,
        base_col: rgb(198, 134, 78),
        rim_col: rgb(246, 198, 128),
        has_ring: false,
        demand_mult: 1.15,
    },
    StationSpec {
        name: "Аврора",
        supply: "+О2",
        demand: "-СПЛАВ",
        nx: 0.31,
        ny: 0.30,
        radius: 5.8,
        base_col: rgb(78, 168, 218),
        rim_col: rgb(174, 242, 255),
        has_ring: true,
        demand_mult: 1.25,
    },
    StationSpec {
        name: "Кузня-9",
        supply: "+СПЛАВ",
        demand: "-ЧИПЫ",
        nx: 0.52,
        ny: 0.66,
        radius: 6.2,
        base_col: rgb(196, 86, 76),
        rim_col: rgb(252, 174, 96),
        has_ring: false,
        demand_mult: 1.35,
    },
    StationSpec {
        name: "Неон-Хаб",
        supply: "+ЧИПЫ",
        demand: "-ТОПЛ.",
        nx: 0.72,
        ny: 0.34,
        radius: 5.6,
        base_col: rgb(124, 188, 152),
        rim_col: rgb(186, 146, 246),
        has_ring: true,
        demand_mult: 1.40,
    },
    StationSpec {
        name: "Цитадель",
        supply: "+ТОПЛ.",
        demand: "-РУДА",
        nx: 0.89,
        ny: 0.56,
        radius: 6.5,
        base_col: rgb(212, 178, 92),
        rim_col: rgb(255, 244, 188),
        has_ring: true,
        demand_mult: 1.50,
    },
];

const TRADE_LANES: &[(usize, usize)] = &[(0, 1), (0, 2), (1, 2), (1, 3), (2, 3), (2, 4), (3, 4)];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Start,
    Playing,
    Upgrade,
    GameOver,
}

#[derive(Clone, Copy)]
struct Room {
    hp: f32,     // 0..100
    o2: f32,     // 0..100
    fire: f32,   // 0..100
    breach: f32, // 0..100
    venting: bool,
}

impl Room {
    fn healthy() -> Self {
        Self {
            hp: 100.0,
            o2: 100.0,
            fire: 0.0,
            breach: 0.0,
            venting: false,
        }
    }
}

#[derive(Clone, Copy)]
struct PirateRaider {
    active: bool,
    hp: i32,
    max_hp: i32,
    nx: f32,
    ny: f32,
    eta: f32, // seconds until pirate strikes hull
    hit_flash: f32,
}

#[derive(Clone, Copy)]
struct UpgradeChoice {
    id: u8,
    title: &'static str,
    desc: &'static str,
    accent: Rgb,
}

const UPGRADE_POOL: &[UpgradeChoice] = &[
    UpgradeChoice {
        id: 0,
        title: "Титановая обшивка",
        desc: "+30 макс. корпуса и полный ремонт пробоин",
        accent: rgb(118, 206, 236),
    },
    UpgradeChoice {
        id: 1,
        title: "Турбо-двигатель",
        desc: "+35% скорость полёта по маршрутам и +30% ремонт",
        accent: rgb(236, 184, 86),
    },
    UpgradeChoice {
        id: 2,
        title: "Пенные спринклеры",
        desc: "Пожары разгораются на 40% медленнее и гаснут быстрее",
        accent: rgb(104, 214, 152),
    },
    UpgradeChoice {
        id: 3,
        title: "Крио-турбина O2",
        desc: "+45% генерация кислорода и защита от удушья",
        accent: rgb(126, 224, 198),
    },
    UpgradeChoice {
        id: 4,
        title: "Увеличенный трюм",
        desc: "+280 кредитов сразу и +35% к наценке спроса",
        accent: rgb(246, 212, 116),
    },
    UpgradeChoice {
        id: 5,
        title: "Лазерная турель ПВО",
        desc: "+1 урон ПВО по пиратам и +50% награда за сбитие",
        accent: rgb(242, 108, 122),
    },
];

struct CargoRustGame {
    w: usize,
    h: usize,
    th: Theme,
    lang: Lang,
    zoom: f32,
    target_zoom: f32,
    rng: Rng,
    phase: Phase,
    help_open: bool,
    ever_played: bool,
    score: i64,
    best: i64,
    t: f32,

    sector: i32,
    from_st: usize,
    to_st: usize,
    progress: f32, // 0..1
    hull: f32,
    max_hull: f32,
    credits: i64,
    pirates_downed: i32,

    // Permanent upgrade multipliers
    speed_mult: f32,
    repair_mult: f32,
    fire_resist: f32,
    o2_mult: f32,
    credit_mult: f32,
    turret_dmg: i32,

    rooms: [Room; 4],
    selected: usize,
    crew_pos: f32, // 0.0..3.0 room coordinate
    crew_work_anim: f32,

    pirate: PirateRaider,
    laser_flash: f32,
    laser_target: (f32, f32),
    hazard_cd: f32,
    pirate_cd: f32,
    upgrades: [UpgradeChoice; 3],
    upgrade_sel: usize,

    particles: ParticlePool,
    popups: PopupManager,
    status_ru: String,
    cause_ru: String,
    tip_ru: String,
}

impl CargoRustGame {
    fn new(w: usize, h: usize) -> Self {
        let mut g = Self {
            w,
            h,
            th: THEMES[3], // Warm Sandstone default
            lang: Lang::Ru,
            zoom: 1.0,
            target_zoom: 1.0,
            rng: Rng::from_time(),
            phase: Phase::Start,
            help_open: false,
            ever_played: false,
            score: 0,
            best: 0,
            t: 0.0,
            sector: 1,
            from_st: 0,
            to_st: 1,
            progress: 0.22,
            hull: 100.0,
            max_hull: 100.0,
            credits: 0,
            pirates_downed: 0,
            speed_mult: 1.0,
            repair_mult: 1.0,
            fire_resist: 1.0,
            o2_mult: 1.0,
            credit_mult: 1.0,
            turret_dmg: 1,
            rooms: [Room::healthy(); 4],
            selected: 1,
            crew_pos: 1.0,
            crew_work_anim: 0.0,
            pirate: PirateRaider {
                active: false,
                hp: 2,
                max_hp: 2,
                nx: 0.5,
                ny: 0.25,
                eta: 0.0,
                hit_flash: 0.0,
            },
            laser_flash: 0.0,
            laser_target: (0.5, 0.3),
            hazard_cd: 4.5,
            pirate_cd: 6.5,
            upgrades: [UPGRADE_POOL[0], UPGRADE_POOL[1], UPGRADE_POOL[4]],
            upgrade_sel: 0,
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
            status_ru: "Веди грузовик по звёздным трассам! Ремонт [Space], ПВО [E], Шлюз O2 [X]!".into(),
            cause_ru: String::new(),
            tip_ru: String::new(),
        };
        g.rooms[1].fire = 18.0; // Live preview spark on Start screen
        g
    }

    fn restart(&mut self) {
        self.phase = Phase::Playing;
        self.ever_played = true;
        self.score = 0;
        self.sector = 1;
        self.from_st = 0;
        self.to_st = 1;
        self.progress = 0.0;
        self.max_hull = 100.0;
        self.hull = 100.0;
        self.credits = 0;
        self.pirates_downed = 0;
        self.speed_mult = 1.0;
        self.repair_mult = 1.0;
        self.fire_resist = 1.0;
        self.o2_mult = 1.0;
        self.credit_mult = 1.0;
        self.turret_dmg = 1;
        self.rooms = [Room::healthy(); 4];
        self.selected = 1;
        self.crew_pos = 1.0;
        self.pirate.active = false;
        self.laser_flash = 0.0;
        self.hazard_cd = 4.2;
        self.pirate_cd = 7.0;
        self.particles.clear();
        self.popups.clear();
        self.status_ru = format!(
            "Рейс 1: {} → {} ({} ×{:.2}). Чини отсеки [1-4]+[Space] и сбивай пиратов [E]!",
            STATIONS[self.from_st].name,
            STATIONS[self.to_st].name,
            STATIONS[self.to_st].demand,
            STATIONS[self.to_st].demand_mult
        );
    }

    fn crew_room_idx(&self) -> usize {
        self.crew_pos.round().clamp(0.0, 3.0) as usize
    }

    fn room_name_lang(idx: usize, lang: Lang) -> &'static str {
        match idx {
            0 => tr(lang, "Двигатель", "Engine"),
            1 => tr(lang, "Реактор", "Reactor"),
            2 => tr(lang, "O2-Отсек", "O2 Bay"),
            _ => tr(lang, "Трюм", "Cargo"),
        }
    }

    fn station_name_lang(idx: usize, lang: Lang) -> &'static str {
        match idx % STATIONS.len() {
            0 => tr(lang, "Титан-IV", "Titan-IV"),
            1 => tr(lang, "Аврора", "Aurora"),
            2 => tr(lang, "Кузня-9", "Forge-9"),
            3 => tr(lang, "Неон-Хаб", "Neon-Hub"),
            _ => tr(lang, "Цитадель", "Citadel"),
        }
    }

    fn station_demand_lang(idx: usize, lang: Lang) -> &'static str {
        match idx % STATIONS.len() {
            0 => tr(lang, "O2", "CRYO-O2"),
            1 => tr(lang, "СПЛАВ", "ALLOY"),
            2 => tr(lang, "ЧИПЫ", "CHIPS"),
            3 => tr(lang, "ТОПЛ.", "FUEL"),
            _ => tr(lang, "РУДА", "ORE"),
        }
    }

    fn upgrade_copy(id: u8, lang: Lang) -> (&'static str, &'static str) {
        match id {
            0 => (
                tr(lang, "Титановая обшивка", "Titanium Plating"),
                tr(lang, "+30 макс. корпуса и полный ремонт", "+30 max hull & full breach seal"),
            ),
            1 => (
                tr(lang, "Турбо-двигатель", "Turbo Thrusters"),
                tr(lang, "+35% скорость полёта и +30% ремонт", "+35% cruise speed & +30% repair"),
            ),
            2 => (
                tr(lang, "Пенные спринклеры", "Foam Sprinklers"),
                tr(lang, "Пожары -40% скорости и быстрее гаснут", "Fires spread 40% slower"),
            ),
            3 => (
                tr(lang, "Крио-турбина O2", "Cryo O2 Turbine"),
                tr(lang, "+45% генерация O2 в отсеках", "+45% oxygen regeneration"),
            ),
            4 => (
                tr(lang, "Увеличенный трюм", "Expanded Hold"),
                tr(lang, "+280 кр сразу и +35% к контрактам", "+280 cr now & +35% contract pay"),
            ),
            _ => (
                tr(lang, "Лазерная турель ПВО", "Point-Defense Laser"),
                tr(lang, "+1 урон ПВО и +50% награда за пиратов", "+1 PD damage & +50% pirate bounty"),
            ),
        }
    }

    fn jump_action(&mut self, sfx: &mut Sfx) {
        match self.phase {
            Phase::Start | Phase::GameOver => {
                self.restart();
                sfx.play(SfxKind::Confirm);
            }
            Phase::Upgrade => {
                self.apply_upgrade(self.upgrade_sel, sfx);
            }
            Phase::Playing => {
                if self.progress >= 0.85 {
                    self.enter_upgrade_shop(sfx);
                } else if self.rooms[0].hp > 20.0 && self.rooms[1].hp > 20.0 {
                    self.progress = (self.progress + 0.08).min(0.99);
                    self.rooms[0].o2 = (self.rooms[0].o2 - 6.0).max(12.0);
                    self.score += 25;
                    self.best = self.best.max(self.score);
                    sfx.play(SfxKind::Boost);
                    self.status_ru = format!(
                        "Импульс маршевых дюз! Прогресс рейса: {:.0}% → {}",
                        self.progress * 100.0,
                        STATIONS[self.to_st].name
                    );
                } else {
                    sfx.play(SfxKind::Hit);
                    self.status_ru = "Почини Двигатель [1] и Реактор [2] перед импульсным прыжком!".into();
                }
            }
        }
    }

    fn avg_o2(&self) -> f32 {
        self.rooms.iter().map(|r| r.o2).sum::<f32>() * 0.25
    }

    fn ship_speed_factor(&self) -> f32 {
        let eng = (self.rooms[0].hp / 100.0).clamp(0.0, 1.0);
        let rea = (self.rooms[1].hp / 100.0).clamp(0.0, 1.0);
        let base = if eng < 0.12 || rea < 0.12 {
            0.06
        } else {
            0.28 + 0.48 * eng + 0.24 * rea
        };
        base * self.speed_mult
    }

    /// Layout split in HD coords: top 42% Star-Sector Logistics Map, bottom 58% Cutaway Freighter Hull!
    fn split_layout_hd(stage: &Stage) -> ((i32, i32, i32, i32), (i32, i32, i32, i32)) {
        let map_h = ((stage.hd_h as f32) * 0.42).round().clamp(18.0, 48.0) as i32;
        let map_rect = (stage.hd_x0, stage.hd_y0, stage.hd_w, map_h);

        let hull_area_y = stage.hd_y0 + map_h + 2;
        let hull_area_h = (stage.hd_h - map_h - 4).max(16);
        let hw = ((stage.hd_w as f32) * 0.78).round().clamp(112.0, 420.0) as i32;
        let hh = ((hull_area_h as f32) * 0.84).round().clamp(16.0, 56.0) as i32;
        let hx0 = stage.hd_x0 + (stage.hd_w - hw) / 2;
        let hy0 = hull_area_y + (hull_area_h - hh) / 2;
        (map_rect, (hx0, hy0, hw, hh))
    }

    fn ship_map_norm(&self) -> (f32, f32) {
        let a = STATIONS[self.from_st];
        let b = STATIONS[self.to_st];
        let p = self.progress.clamp(0.0, 1.0);
        (a.nx + (b.nx - a.nx) * p, a.ny + (b.ny - a.ny) * p)
    }

    fn room_center_px(stage: &Stage, room_idx: usize) -> (i32, i32) {
        let (_, (hx0, hy0, hw, hh)) = Self::split_layout_hd(stage);
        let pad_x = (hw / 16).clamp(6, 20);
        let inner_x0 = hx0 + pad_x;
        let inner_w = (hw - pad_x * 2).max(32);
        let rw = inner_w / 4;
        let cx_hd = inner_x0 + (room_idx as i32) * rw + rw / 2;
        let cy_hd = hy0 + hh / 2;
        (cx_hd / 2, cy_hd)
    }

    fn spawn_pirate(&mut self, sfx: &mut Sfx) {
        let (sx, sy) = self.ship_map_norm();
        let px = (sx + self.rng.range_f32(-0.18, 0.20)).clamp(0.10, 0.90);
        let py = if sy > 0.5 { 0.16 } else { 0.82 };
        let hp = (2 + (self.sector - 1) / 2).min(5);
        let eta = (9.5 - (self.sector as f32 - 1.0) * 0.45).max(5.5);
        self.pirate = PirateRaider {
            active: true,
            hp,
            max_hp: hp,
            nx: px,
            ny: py,
            eta,
            hit_flash: 0.0,
        };
        sfx.play(SfxKind::Laser);
        self.popups.push(
            (self.w as f32) * 0.50,
            4.0,
            "⚠ ПИРАТСКИЙ ПЕРЕХВАТ! ЖМИ [E]!",
            self.th.bg,
            self.th.bad,
        );
        self.status_ru = format!(
            "⚠ ПИРАТ НА КУРСЕ ({} HP, {:.0}с до залпа)! Жми [E / F] — огонь турелью ПВО!",
            hp, eta
        );
    }

    fn fire_defense_turret(&mut self, sfx: &mut Sfx) {
        if !self.pirate.active {
            // Fall back smoothly to repair if no pirate is present
            self.do_repair_action(sfx);
            return;
        }
        self.pirate.hp -= self.turret_dmg;
        self.pirate.hit_flash = 0.22;
        self.laser_flash = 0.26;
        self.laser_target = (self.pirate.nx, self.pirate.ny);
        sfx.play(SfxKind::Laser);

        let stage = Stage::compute(self.w, self.h);
        let ((mx0, my0, mw, mh), _) = Self::split_layout_hd(&stage);
        let tx_px = (mx0 as f32 + self.pirate.nx * mw as f32) * 0.5;
        let ty_px = my0 as f32 + self.pirate.ny * mh as f32;
        self.particles.burst(&mut self.rng, tx_px, ty_px, 14, 26.0, rgb(252, 198, 96), rgb(242, 86, 98), 0.0);

        if self.pirate.hp <= 0 {
            self.pirate.active = false;
            self.pirates_downed += 1;
            let bounty = ((130 + self.sector * 35) as f32 * (1.0 + (self.turret_dmg - 1) as f32 * 0.5)) as i64;
            self.credits += bounty;
            self.score += bounty + 100;
            self.best = self.best.max(self.score);
            sfx.play(SfxKind::Win);
            self.popups.push(
                tx_px,
                (ty_px * 0.5).max(3.0),
                format!("ПИРАТ СБИТ! +{} КР", bounty),
                self.th.bg,
                self.th.gold,
            );
            self.status_ru = format!("Пиратский рейдер уничтожен турелью ПВО! Награда: +{} кредитов!", bounty);
        } else {
            self.status_ru = format!(
                "Попадание ПВО! У пирата осталось {}/{} HP — добей клавишей [E]!",
                self.pirate.hp, self.pirate.max_hp
            );
        }
    }

    fn spawn_hazard(&mut self, sfx: &mut Sfx, forced_from_pirate: bool) {
        let r_idx = self.rng.range_usize(0, 4);
        let is_fire = !forced_from_pirate && self.rng.f32() < 0.54;
        let stage = Stage::compute(self.w, self.h);
        let (cx, cy) = Self::room_center_px(&stage, r_idx);
        let sev = (36.0 + self.sector as f32 * 5.0).min(65.0);

        if is_fire {
            if !self.rooms[r_idx].venting && self.rooms[r_idx].o2 > 15.0 {
                self.rooms[r_idx].fire = (self.rooms[r_idx].fire + sev).min(100.0);
                self.rooms[r_idx].hp = (self.rooms[r_idx].hp - 8.0).max(5.0);
                sfx.play(SfxKind::Hit);
                self.particles.burst(&mut self.rng, cx as f32, cy as f32, 14, 24.0, rgb(252, 206, 98), rgb(228, 86, 62), -14.0);
                self.popups.push(cx as f32, (cy / 2).saturating_sub(2) as f32, "ПОЖАР!", self.th.bg, self.th.bad);
                self.status_ru = format!(
                    "⚠ ПОЖАР: {} [{}]! Туши [{}] + [Space] или сбрось O2 [X]!",
                    ROOM_NAMES[r_idx],
                    r_idx + 1,
                    r_idx + 1
                );
            } else {
                self.rooms[r_idx].breach = (self.rooms[r_idx].breach + sev).min(100.0);
                self.rooms[r_idx].hp = (self.rooms[r_idx].hp - 12.0).max(5.0);
                sfx.play(SfxKind::Crash);
                self.status_ru = format!("⚠ ПРОБОИНА: {} [{}]! Завари обшивку [Space]!", ROOM_NAMES[r_idx], r_idx + 1);
            }
        } else {
            self.rooms[r_idx].breach = (self.rooms[r_idx].breach + sev).min(100.0);
            self.rooms[r_idx].hp = (self.rooms[r_idx].hp - 12.0).max(5.0);
            let cargo_shield = if self.rooms[3].hp > 50.0 { 0.72 } else { 1.0 };
            let hull_hit = if forced_from_pirate { 11.0 } else { 5.0 };
            self.hull = (self.hull - hull_hit * cargo_shield).max(0.0);
            sfx.play(SfxKind::Crash);
            self.particles.burst(&mut self.rng, cx as f32, cy as f32, 16, 30.0, rgb(148, 224, 250), rgb(64, 118, 178), 0.0);
            self.popups.push(
                cx as f32,
                (cy / 2).saturating_sub(2) as f32,
                if forced_from_pirate { "ЗАЛП ПИРАТА!" } else { "ПРОБОИНА!" },
                self.th.bg,
                self.th.bad,
            );
            self.status_ru = if forced_from_pirate {
                format!("⚠ ПИРАТ ПРОБИЛ {} [{}]! Чини [Space] — в следующий раз сбивай [E]!", ROOM_NAMES[r_idx], r_idx + 1)
            } else {
                format!("⚠ МИКРОМЕТЕОРИТ пробил {} [{}]! Отправь техника [{}] и жми [Space]!", ROOM_NAMES[r_idx], r_idx + 1, r_idx + 1)
            };
        }
    }

    fn do_repair_action(&mut self, sfx: &mut Sfx) {
        let idx = self.selected;
        if (self.crew_pos - idx as f32).abs() > 0.45 {
            self.crew_pos += (idx as f32 - self.crew_pos).signum() * 0.42;
            self.crew_work_anim = 0.25;
            sfx.play(SfxKind::Select);
            self.status_ru = format!("Инженер бежит в отсек «{}»...", ROOM_NAMES[idx]);
            return;
        }
        let stage = Stage::compute(self.w, self.h);
        let (cx, cy) = Self::room_center_px(&stage, idx);
        let power = 34.0 * self.repair_mult * if self.rooms[1].hp > 40.0 { 1.15 } else { 0.85 };
        self.crew_work_anim = 0.35;

        let rm = &mut self.rooms[idx];
        if rm.fire > 0.5 {
            rm.fire = (rm.fire - power * 1.15).max(0.0);
            sfx.play(SfxKind::Deflect);
            self.particles.burst(&mut self.rng, cx as f32, cy as f32, 10, 22.0, rgb(186, 236, 250), rgb(104, 176, 212), -6.0);
            if rm.fire <= 0.1 {
                self.score += 65;
                self.best = self.best.max(self.score);
                self.popups.push(cx as f32, (cy / 2).saturating_sub(1) as f32, "ОГОНЬ ПОТУШЕН! +65", self.th.bg, self.th.good);
                self.status_ru = format!("Пожар в отсеке «{}» полностью потушен!", ROOM_NAMES[idx]);
            } else {
                self.popups.push(cx as f32, (cy / 2).saturating_sub(1) as f32, "-ОГОНЬ", self.th.bg, self.th.accent2);
            }
        } else if rm.breach > 0.5 {
            rm.breach = (rm.breach - power * 1.1).max(0.0);
            sfx.play(SfxKind::Chip);
            self.particles.burst(&mut self.rng, cx as f32, cy as f32, 10, 26.0, rgb(248, 218, 118), rgb(228, 150, 72), 12.0);
            if rm.breach <= 0.1 {
                self.score += 75;
                self.best = self.best.max(self.score);
                self.popups.push(cx as f32, (cy / 2).saturating_sub(1) as f32, "ЗАЛАТАНО! +75", self.th.bg, self.th.good);
                self.status_ru = format!("Пробоина в отсеке «{}» герметично заварена!", ROOM_NAMES[idx]);
            } else {
                self.popups.push(cx as f32, (cy / 2).saturating_sub(1) as f32, "СВАРКА...", self.th.bg, self.th.warn);
            }
        } else if rm.hp < 99.5 {
            rm.hp = (rm.hp + power * 0.85).min(100.0);
            self.hull = (self.hull + 3.0).min(self.max_hull);
            sfx.play(SfxKind::Chip);
            self.particles.burst(&mut self.rng, cx as f32, cy as f32, 8, 20.0, rgb(120, 232, 168), rgb(244, 216, 116), 8.0);
            self.popups.push(cx as f32, (cy / 2).saturating_sub(1) as f32, "+РЕМОНТ", self.th.bg, self.th.good);
            self.status_ru = format!("Отсек «{}» отремонтирован ({:.0}%)!", ROOM_NAMES[idx], rm.hp);
        } else {
            self.status_ru = format!("Отсек «{}» полностью исправен! Проверь другие отсеки [1-4].", ROOM_NAMES[idx]);
            sfx.play(SfxKind::Select);
        }
    }

    fn toggle_vent(&mut self, sfx: &mut Sfx) {
        let idx = self.selected;
        self.rooms[idx].venting = !self.rooms[idx].venting;
        let venting = self.rooms[idx].venting;
        sfx.play(SfxKind::Slowmo);
        let stage = Stage::compute(self.w, self.h);
        let (cx, cy) = Self::room_center_px(&stage, idx);
        if venting {
            self.popups.push(cx as f32, (cy / 2).saturating_sub(1) as f32, "ШЛЮЗ ОТКРЫТ!", self.th.bg, self.th.accent2);
            self.status_ru = format!("Шлюз отсека «{}» открыт: вакуум быстро погасит пожар! Закрой [X].", ROOM_NAMES[idx]);
        } else {
            self.popups.push(cx as f32, (cy / 2).saturating_sub(1) as f32, "ШЛЮЗ ЗАКРЫТ", self.th.bg, self.th.good);
            self.status_ru = format!("Шлюз отсека «{}» закрыт — давление O2 восстанавливается.", ROOM_NAMES[idx]);
        }
    }

    fn enter_upgrade_shop(&mut self, sfx: &mut Sfx) {
        let cargo_bonus = (self.rooms[3].hp / 100.0).clamp(0.4, 1.0);
        let st = STATIONS[self.to_st];
        let reward = ((320 + self.sector * 110) as f32 * cargo_bonus * st.demand_mult * self.credit_mult) as i64;
        self.credits += reward;
        self.score += reward + 250;
        self.best = self.best.max(self.score);
        self.hull = (self.hull + 24.0).min(self.max_hull);
        self.pirate.active = false;
        for r in &mut self.rooms {
            r.fire = 0.0;
            r.breach = 0.0;
            r.venting = false;
            r.hp = (r.hp + 30.0).min(100.0);
            r.o2 = 100.0;
        }

        let mut pool: Vec<UpgradeChoice> = UPGRADE_POOL.to_vec();
        self.rng.shuffle(&mut pool);
        self.upgrades = [pool[0], pool[1], pool[2]];
        self.upgrade_sel = 0;
        self.phase = Phase::Upgrade;
        sfx.play(SfxKind::Win);
        self.status_ru = format!(
            "ДОСТАВКА НА «{}» ({} ×{:.2})! +{} кр — выбери апгрейд [1-3] + [Space]",
            st.name, st.demand, st.demand_mult, reward
        );
    }

    fn apply_upgrade(&mut self, choice_idx: usize, sfx: &mut Sfx) {
        let up = self.upgrades[choice_idx.min(2)];
        match up.id {
            0 => {
                self.max_hull += 30.0;
                self.hull = self.max_hull;
            }
            1 => {
                self.speed_mult += 0.35;
                self.repair_mult += 0.30;
            }
            2 => {
                self.fire_resist *= 0.62;
            }
            3 => {
                self.o2_mult += 0.45;
            }
            4 => {
                self.credits += 280;
                self.score += 280;
                self.best = self.best.max(self.score);
                self.credit_mult += 0.35;
            }
            _ => {
                self.turret_dmg += 1;
            }
        }
        self.sector += 1;
        self.from_st = self.to_st;
        self.to_st = (self.to_st + 1 + self.rng.range_usize(0, 2)) % STATIONS.len();
        if self.to_st == self.from_st {
            self.to_st = (self.from_st + 1) % STATIONS.len();
        }
        self.progress = 0.0;
        self.hazard_cd = 3.5;
        self.pirate_cd = 6.2;
        self.phase = Phase::Playing;
        sfx.play(SfxKind::Confirm);
        self.status_ru = format!(
            "Установлено: {}! Новый рейс: {} → {} ({} ×{:.2})!",
            up.title,
            STATIONS[self.from_st].name,
            STATIONS[self.to_st].name,
            STATIONS[self.to_st].demand,
            STATIONS[self.to_st].demand_mult
        );
    }

    /// Draws an animated 32-bit AI Cargo Freighter on the Star-Sector Map with volumetric thruster plume!
    fn draw_map_freighter(
        canvas: &mut PixelCanvas,
        hx: f32,
        hy: f32,
        dir_x: f32,
        plume_col: Rgb,
        scale: f32,
        t: f32,
    ) {
        let s = (scale * 1.9).clamp(7.0, 14.0);
        let d = if dir_x >= 0.0 { 1.0 } else { -1.0 };
        let fl = 0.75 + 0.25 * (t * 28.0).sin();

        // Volumetric thruster plume behind stern
        canvas.radial_glow_hd(
            (hx - s * d * 1.15) as i32,
            hy as i32,
            (s * 0.95 * fl) as i32,
            (s * 0.42) as i32,
            plume_col,
            0.46,
        );
        draw_hd_freighter(canvas, hx, hy, s, dir_x < 0.0);
    }

    /// Renders the zoomed-out 64-bit Star-Sector Logistics Map (top 42% of viewport)!
    fn render_star_sector_map(&self, canvas: &mut PixelCanvas, mx0: i32, my0: i32, mw: i32, mh: i32) {
        let st_pos = |idx: usize| -> (f32, f32) {
            let st = STATIONS[idx];
            (mx0 as f32 + st.nx * mw as f32, my0 as f32 + st.ny * mh as f32)
        };

        // 1. Glowing Trade Lanes network (`aa_line_hd`)
        for &(a, b) in TRADE_LANES {
            let (ax, ay) = st_pos(a);
            let (bx, by) = st_pos(b);
            let is_active = (a == self.from_st && b == self.to_st) || (b == self.from_st && a == self.to_st);
            if is_active {
                canvas.aa_line_hd(ax, ay - 0.7, bx, by - 0.7, self.th.gold, 0.38);
                canvas.aa_line_hd(ax, ay + 0.7, bx, by + 0.7, self.th.gold, 0.38);
                canvas.aa_line_hd(ax, ay, bx, by, rgb(252, 224, 118), 0.92);
            } else {
                canvas.aa_line_hd(ax, ay, bx, by, rgb(64, 108, 138), 0.45);
            }
        }
        // Always draw active route even if jump skips non-adjacent station
        let (ax, ay) = st_pos(self.from_st);
        let (bx, by) = st_pos(self.to_st);
        canvas.aa_line_hd(ax, ay, bx, by, rgb(252, 222, 116), 0.92);

        // 2. Ambient NPC Cargo Convoys cruising trade lanes!
        for k in 0..2 {
            let (la, lb) = TRADE_LANES[(k * 3 + 1) % TRADE_LANES.len()];
            let (p0x, p0y) = st_pos(la);
            let (p1x, p1y) = st_pos(lb);
            let frac = (self.t * (0.07 + k as f32 * 0.03) + k as f32 * 0.45) % 1.0;
            let cx = p0x + (p1x - p0x) * frac;
            let cy = p0y + (p1y - p0y) * frac;
            Self::draw_map_freighter(
                canvas,
                cx,
                cy,
                p1x - p0x,
                rgb(92, 198, 242),
                3.6,
                self.t + k as f32 * 2.0,
            );
        }

        // 3. 3D Phong-Lit Planets & Orbital Stations (`fill_sphere_hd` + orbital rings + supply/demand tags!)
        let rad_scale = (mh as f32 / 36.0).clamp(0.65, 1.25);
        for (i, st) in STATIONS.iter().enumerate() {
            let (px, py) = st_pos(i);
            let r = (st.radius * rad_scale).clamp(3.2, 7.5);
            let is_dest = i == self.to_st;

            // Atmospheric halo / destination target beacon
            canvas.radial_glow_hd(
                px as i32,
                py as i32,
                (r * 3.8) as i32,
                (r * 2.0) as i32,
                if is_dest { self.th.gold } else { st.rim_col },
                if is_dest { 0.34 } else { 0.18 },
            );

            // Back half of orbital ring
            if st.has_ring {
                canvas.stroke_ellipse_hd(px as i32, py as i32, (r * 3.2) as i32, (r * 0.55).max(1.5) as i32, scale_rgb(st.rim_col, 0.72));
            }
            // 3D Phong-lit planet sphere!
            canvas.fill_sphere_hd(
                px as i32,
                py as i32,
                r,
                st.base_col,
                rgb(255, 252, 236),
                st.rim_col,
                Some(HD_OUTLINE),
            );
            // Front orbital ring arc
            if st.has_ring {
                for step_i in 0..24 {
                    let ang = (step_i as f32 / 23.0) * std::f32::consts::PI;
                    let rx = px + ang.cos() * r * 3.2;
                    let ry = py + ang.sin() * (r * 0.55).max(1.5);
                    canvas.set_hd(rx as i32, ry as i32, st.rim_col);
                }
            }
            if is_dest {
                let pr = r * (1.55 + 0.25 * (self.t * 4.5).sin());
                canvas.stroke_ellipse_hd(px as i32, py as i32, (pr * 2.0) as i32, pr as i32, self.th.gold);
            }

            // Crisp Station Name + Supply / Demand Commodity Tag!
            let cell_x = (px as i32 / 2).saturating_sub(6);
            let lbl_row = (((py + r + 2.0) as i32) / 2).clamp(2, (canvas.h as i32 - 5).max(2)) as usize;
            let tag = if is_dest {
                format!("★{} ({} ×{:.1})", st.name, st.demand, st.demand_mult)
            } else {
                format!("{} {}", st.name, st.supply)
            };
            canvas.put_text_clipped(
                cell_x.max(1) as usize,
                lbl_row,
                22,
                &tag,
                if is_dest { self.th.gold } else { self.th.text },
                None,
                is_dest,
            );
        }

        // 4. Player Freighter moving smoothly along the active trade lane!
        let (sx, sy) = self.ship_map_norm();
        let ship_hx = mx0 as f32 + sx * mw as f32;
        let ship_hy = my0 as f32 + sy * mh as f32;
        Self::draw_map_freighter(
            canvas,
            ship_hx,
            ship_hy,
            bx - ax,
            rgb(104, 218, 252),
            5.6 * rad_scale,
            self.t,
        );

        // 5. Active Pirate Raider Interceptor + Point-Defense Laser Beam!
        if self.pirate.active {
            let phx = mx0 as f32 + self.pirate.nx * mw as f32;
            let phy = my0 as f32 + self.pirate.ny * mh as f32;
            let flash = if self.pirate.hit_flash > 0.0 {
                Some(rgb(255, 252, 236))
            } else {
                None
            };
            draw_hd_space_enemy(
                canvas,
                phx,
                phy,
                (5.2 * rad_scale * 1.9).clamp(7.5, 13.0),
                0,
                self.t,
                flash,
            );
            // Pulsing red pirate lock-on ring + countdown
            let lock_r = (5.0 + 1.5 * (self.t * 9.0).sin()) as i32;
            canvas.stroke_ellipse_hd(phx as i32, phy as i32, lock_r * 2, lock_r, self.th.bad);
            canvas.aa_line_hd(phx, phy, ship_hx, ship_hy, rgb(238, 86, 98), 0.35);
            let pcol = ((phx as i32 / 2).saturating_sub(6)).clamp(2, (canvas.w as i32 - 18).max(2)) as usize;
            let prow = ((phy as i32 / 2).saturating_sub(2)).max(2) as usize;
            canvas.put_pill(
                pcol,
                prow,
                &format!("ПИРАТ {}HP · {:.0}с [E]", self.pirate.hp, self.pirate.eta.ceil()),
                self.th.bg,
                self.th.bad,
                true,
            );
        }

        // Blazing Point-Defense Laser Beam flash!
        if self.laser_flash > 0.01 {
            let ltx = mx0 as f32 + self.laser_target.0 * mw as f32;
            let lty = my0 as f32 + self.laser_target.1 * mh as f32;
            let a = (self.laser_flash / 0.26).clamp(0.0, 1.0);
            canvas.aa_line_hd(ship_hx, ship_hy - 1.0, ltx, lty - 1.0, rgb(252, 168, 72), a * 0.55);
            canvas.aa_line_hd(ship_hx, ship_hy, ltx, lty, rgb(255, 248, 212), a);
            canvas.radial_glow_hd(ltx as i32, lty as i32, 16, 8, rgb(252, 152, 68), a * 0.65);
        }

        // Subtle divider below star-sector map
        canvas.fill_rect_alpha_hd(mx0 + 6, my0 + mh, mw - 12, 1, rgb(86, 124, 152), 0.45);
    }
}

impl Game for CargoRustGame {
    fn title(&self) -> &str {
        "Cargo & Rust"
    }

    fn resize(&mut self, w: usize, h: usize) {
        self.w = w;
        self.h = h;
    }

    fn set_theme(&mut self, theme: Theme) {
        self.th = theme;
    }

    fn set_lang(&mut self, lang: Lang) {
        self.lang = lang;
    }

    fn supports_ascii_3d(&self) -> bool {
        true
    }

    fn on_hit(&mut self, action: HitAction, sfx: &mut Sfx) {
        match action {
            HitAction::Key(k) => self.on_key(k, sfx),
            HitAction::Custom(c) => match c {
                1..=4 => {
                    if self.phase == Phase::Playing {
                        let idx = (c - 1) as usize;
                        if self.selected == idx {
                            self.do_repair_action(sfx);
                        } else {
                            self.selected = idx;
                            sfx.play(SfxKind::Select);
                        }
                    }
                }
                10..=12 => {
                    if self.phase == Phase::Upgrade {
                        self.upgrade_sel = (c - 10) as usize;
                        self.apply_upgrade(self.upgrade_sel, sfx);
                    }
                }
                20 => self.jump_action(sfx),
                21 => match self.phase {
                    Phase::Start | Phase::GameOver => {
                        self.restart();
                        sfx.play(SfxKind::Confirm);
                    }
                    Phase::Upgrade => self.apply_upgrade(self.upgrade_sel, sfx),
                    Phase::Playing => {
                        self.selected = 3;
                        self.do_repair_action(sfx);
                    }
                },
                _ => {}
            },
            HitAction::Cell(_, _) => {}
        }
    }

    fn on_key(&mut self, key: Key, sfx: &mut Sfx) {
        if handle_zoom_key(&mut self.target_zoom, key) {
            return;
        }
        if self.help_open {
            if matches!(key, Key::Help | Key::Space | Key::Enter | Key::Esc) {
                self.help_open = false;
                sfx.play(SfxKind::Select);
            }
            return;
        }
        if key == Key::Help {
            self.help_open = true;
            sfx.play(SfxKind::Select);
            return;
        }
        if key == Key::Restart {
            self.restart();
            sfx.play(SfxKind::Confirm);
            return;
        }

        match self.phase {
            Phase::Start => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.restart();
                    sfx.play(SfxKind::Confirm);
                }
            }
            Phase::GameOver => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.restart();
                    sfx.play(SfxKind::Confirm);
                }
            }
            Phase::Upgrade => match key {
                Key::Left | Key::Up => {
                    self.upgrade_sel = (self.upgrade_sel + 2) % 3;
                    sfx.play(SfxKind::Select);
                }
                Key::Right | Key::Down => {
                    self.upgrade_sel = (self.upgrade_sel + 1) % 3;
                    sfx.play(SfxKind::Select);
                }
                Key::Digit(d) if (1..=3).contains(&d) => {
                    self.upgrade_sel = (d - 1) as usize;
                    sfx.play(SfxKind::Select);
                }
                Key::Space | Key::Enter => {
                    self.apply_upgrade(self.upgrade_sel, sfx);
                }
                _ => {}
            },
            Phase::Playing => match key {
                Key::Left => {
                    self.selected = self.selected.saturating_sub(1);
                    sfx.play(SfxKind::Select);
                }
                Key::Right => {
                    self.selected = (self.selected + 1).min(3);
                    sfx.play(SfxKind::Select);
                }
                Key::Digit(d) if (1..=4).contains(&d) => {
                    self.selected = (d - 1) as usize;
                    sfx.play(SfxKind::Select);
                }
                Key::Space | Key::Enter => {
                    self.do_repair_action(sfx);
                }
                Key::Action => {
                    self.fire_defense_turret(sfx);
                }
                Key::Alt => {
                    self.toggle_vent(sfx);
                }
                _ => {}
            },
        }
    }

    fn step(&mut self, dt: f32, sfx: &mut Sfx) {
        self.t += dt;
        step_zoom(&mut self.zoom, self.target_zoom, dt);
        self.particles.step(dt);
        self.popups.step(dt);
        self.laser_flash = (self.laser_flash - dt).max(0.0);

        if self.phase != Phase::Playing || self.help_open {
            return;
        }

        self.crew_work_anim = (self.crew_work_anim - dt).max(0.0);

        // Walk EVA engineer smoothly along interior catwalk toward selected compartment
        let target = self.selected as f32;
        let diff = target - self.crew_pos;
        if diff.abs() > 0.02 {
            let walk_spd = 2.5 * self.repair_mult.sqrt();
            let step_d = diff.signum() * (walk_spd * dt).min(diff.abs());
            self.crew_pos += step_d;
        }

        // Passive auto-repair by engineer standing inside room
        let cr = self.crew_room_idx();
        let at_selected = (self.crew_pos - self.selected as f32).abs() < 0.22;
        if at_selected {
            let passive = 9.5 * self.repair_mult * dt;
            let rm = &mut self.rooms[cr];
            if rm.fire > 0.0 {
                rm.fire = (rm.fire - passive * 1.1).max(0.0);
                self.crew_work_anim = self.crew_work_anim.max(0.1);
            } else if rm.breach > 0.0 {
                rm.breach = (rm.breach - passive).max(0.0);
                self.crew_work_anim = self.crew_work_anim.max(0.1);
            } else if rm.hp < 100.0 {
                rm.hp = (rm.hp + passive * 0.65).min(100.0);
            }
        }

        // Update all 4 rooms: O2, fire, breach, hull drain
        let o2_sys = (self.rooms[2].hp / 100.0).clamp(0.0, 1.0);
        let rea_sys = (self.rooms[1].hp / 100.0).clamp(0.0, 1.0);
        let o2_gen = (5.5 + 8.5 * o2_sys) * (0.4 + 0.6 * rea_sys) * self.o2_mult;

        for i in 0..4 {
            let rm = &mut self.rooms[i];
            if rm.venting {
                rm.o2 = (rm.o2 - 36.0 * dt).max(0.0);
            } else {
                let breach_drain = (rm.breach / 100.0) * 18.0;
                let fire_drain = (rm.fire / 100.0) * 9.0;
                rm.o2 = (rm.o2 + (o2_gen - breach_drain - fire_drain) * dt).clamp(0.0, 100.0);
            }

            if rm.fire > 0.0 {
                if rm.o2 < 10.0 {
                    rm.fire = (rm.fire - 38.0 * dt).max(0.0);
                } else {
                    rm.fire = (rm.fire + 3.2 * self.fire_resist * dt).min(100.0);
                    let dmg = (1.6 + rm.fire * 0.032) * self.fire_resist * dt;
                    rm.hp = (rm.hp - dmg).max(0.0);
                    self.hull = (self.hull - dmg * 0.36).max(0.0);
                }
            }

            if rm.breach > 0.0 {
                let dmg = (1.1 + rm.breach * 0.024) * dt;
                rm.hp = (rm.hp - dmg).max(0.0);
                self.hull = (self.hull - dmg * 0.32).max(0.0);
            }
        }

        // Update Pirate Raider intercepting on star-sector map!
        if self.pirate.active {
            self.pirate.hit_flash = (self.pirate.hit_flash - dt).max(0.0);
            self.pirate.eta -= dt;
            let (sx, sy) = self.ship_map_norm();
            let k = (dt * 0.45).min(0.15);
            self.pirate.nx += (sx - self.pirate.nx) * k;
            self.pirate.ny += (sy - self.pirate.ny) * k;
            if self.pirate.eta <= 0.0 {
                self.pirate.active = false;
                self.spawn_hazard(sfx, true);
            }
        } else {
            self.pirate_cd -= dt;
            if self.pirate_cd <= 0.0 && self.progress > 0.12 && self.progress < 0.85 {
                self.spawn_pirate(sfx);
                let next_p = (11.5 - (self.sector as f32 - 1.0) * 0.7).max(6.2);
                self.pirate_cd = self.rng.range_f32(next_p * 0.85, next_p * 1.25);
            }
        }

        // Advance star-lane flight progress
        let spd = self.ship_speed_factor();
        let sector_dur = 26.0 + (self.sector - 1) as f32 * 4.0;
        self.progress += (spd / sector_dur) * dt;
        self.score += (spd * 12.0 * dt) as i64;
        self.best = self.best.max(self.score);

        // Environmental hazards
        self.hazard_cd -= dt;
        if self.hazard_cd <= 0.0 {
            self.spawn_hazard(sfx, false);
            let base_cd = (7.4 - (self.sector as f32 - 1.0) * 0.45).max(4.0);
            self.hazard_cd = self.rng.range_f32(base_cd * 0.85, base_cd * 1.25);
        }

        if self.progress >= 1.0 {
            self.enter_upgrade_shop(sfx);
            return;
        }

        if self.hull <= 0.0 {
            self.phase = Phase::GameOver;
            self.cause_ru = format!("Корпус грузовика развалился на рейсе {}!", self.sector);
            self.tip_ru = "Совет: сбивай пиратов турелью [E] до их залпа и чини пробоины [Space]!".into();
            sfx.play(SfxKind::Crash);
        } else if self.avg_o2() <= 3.0 {
            self.phase = Phase::GameOver;
            self.cause_ru = "Кислород иссяк во всех отсеках корабля!".into();
            self.tip_ru = "Совет: закрывай шлюз [X] сразу после тушения огня и береги О2-Отсек [3]!".into();
            sfx.play(SfxKind::Crash);
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        canvas.clear(rgb(7, 9, 18));
        let stage = Stage::compute(canvas.w, canvas.h);

        // 1. 64-BIT FULL DEEP-SPACE BACKDROP (`draw_hd_space_backdrop`)!
        draw_hd_space_backdrop(
            canvas,
            stage.hd_y0,
            stage.hd_y0 + stage.hd_h,
            self.t * (14.0 + self.ship_speed_factor() * 24.0),
            self.t,
        );

        let ((mx0, my0, mw, mh), (hx0, hy0, hw, hh)) = Self::split_layout_hd(&stage);

        // 2. TOP 42%: ZOOMED-OUT STAR-SECTOR LOGISTICS MAP (Phong planets, glowing trade lanes, freighters & pirates!)
        self.render_star_sector_map(canvas, mx0, my0, mw, mh);

        // 3. BOTTOM 56%: 32-BIT HD CUTAWAY FREIGHTER SPACESHIP & 4 ILLUSTRATED DECKS!
        let hull_hi = rgb(146, 132, 118);
        let hull_mid = rgb(84, 76, 70);
        let hull_lo = rgb(44, 40, 44);

        // Twin Volumetric Plasma Thruster Plumes on Stern (left)
        let thrust_len = ((hw as f32 * 0.14) * (0.40 + self.ship_speed_factor())).round().clamp(10.0, 56.0);
        let flick = (self.t * 26.0).sin() * 4.0;
        for &ty_frac in &[0.30f32, 0.70f32] {
            let ty = hy0 as f32 + hh as f32 * ty_frac;
            let noz_h = (hh / 5).clamp(4, 11);
            // Shaded engine bell nozzle
            canvas.fill_rect_grad_v_hd(hx0 - 8, ty as i32 - noz_h / 2, 9, noz_h, hull_hi, hull_lo);
            canvas.stroke_rect_hd(hx0 - 8, ty as i32 - noz_h / 2, 9, noz_h, HD_OUTLINE);
            // Multi-layer glowing plasma cone
            let fl = (thrust_len + flick).max(8.0);
            canvas.radial_glow_hd(hx0 - 10 - (fl * 0.4) as i32, ty as i32, (fl * 0.75) as i32, noz_h + 2, rgb(86, 186, 248), 0.36);
            let outer = [
                ((hx0 - 8) as f32, ty - noz_h as f32 * 0.44),
                ((hx0 - 8) as f32 - fl, ty),
                ((hx0 - 8) as f32, ty + noz_h as f32 * 0.44),
            ];
            let inner = [
                ((hx0 - 8) as f32, ty - noz_h as f32 * 0.22),
                ((hx0 - 8) as f32 - fl * 0.62, ty),
                ((hx0 - 8) as f32, ty + noz_h as f32 * 0.22),
            ];
            canvas.fill_poly_grad_hd(&outer, rgb(92, 188, 250), rgb(44, 108, 198), None);
            canvas.fill_poly_grad_hd(&inner, rgb(248, 252, 255), rgb(164, 232, 255), None);
        }

        // Sloped Armored Prow on Bow (right)
        let prow_w = (hw / 9).clamp(14, 46);
        let prow = [
            ((hx0 + hw) as f32, hy0 as f32),
            ((hx0 + hw + prow_w) as f32, (hy0 + hh * 35 / 100) as f32),
            ((hx0 + hw + prow_w) as f32, (hy0 + hh * 65 / 100) as f32),
            ((hx0 + hw) as f32, (hy0 + hh) as f32),
        ];
        canvas.fill_poly_grad_hd(&prow, hull_hi, hull_lo, Some(HD_OUTLINE));
        // Glossy bridge cockpit window
        let gw = (prow_w * 5 / 10).max(5);
        let gh = (hh / 5).clamp(3, 10);
        canvas.fill_rect_grad_h_hd(hx0 + hw + 4, hy0 + hh / 2 - gh / 2, gw, gh, rgb(186, 242, 255), rgb(72, 152, 196));
        canvas.stroke_rect_hd(hx0 + hw + 4, hy0 + hh / 2 - gh / 2, gw, gh, HD_OUTLINE);

        // Dorsal Point-Defense Laser Turret mounted on roof of ship!
        let tur_x = hx0 + hw * 3 / 4;
        canvas.fill_rect_grad_h_hd(tur_x - 6, hy0 - 3, 12, 3, hull_hi, hull_lo);
        canvas.fill_capsule_hd(
            tur_x as f32,
            (hy0 - 2) as f32,
            (tur_x + if self.pirate.active { 8 } else { 5 }) as f32,
            (hy0 - 6) as f32,
            1.2,
            if self.pirate.active { self.th.bad } else { rgb(172, 192, 212) },
            rgb(64, 72, 86),
            Some(HD_OUTLINE),
        );
        if self.laser_flash > 0.05 {
            canvas.radial_glow_hd(tur_x + 6, hy0 - 6, 12, 6, rgb(252, 186, 86), 0.55);
        }

        // Main Beveled Armored Freighter Hull
        canvas.fill_rect_grad_v_hd(hx0, hy0, hw, hh, hull_mid, hull_lo);
        canvas.stroke_rect_hd(hx0, hy0, hw, hh, hull_hi);
        canvas.stroke_rect_hd(hx0 + 1, hy0 + 1, hw - 2, hh - 2, HD_OUTLINE);

        // Dorsal Hull Integrity HD Bar
        draw_bar_hd(
            canvas,
            hx0 + 8,
            hy0 + 2,
            hw - 16,
            2,
            self.hull / self.max_hull.max(1.0),
            self.th.bad,
            self.th.good,
            rgb(22, 18, 22),
            None,
        );

        // 4 Richly Illustrated HD Compartments!
        let pad_x = (hw / 18).clamp(6, 18);
        let pad_top = (hh / 7).clamp(5, 8);
        let pad_bot = (hh / 9).clamp(3, 6);
        let inner_x0 = hx0 + pad_x;
        let inner_y0 = hy0 + pad_top;
        let inner_w = (hw - pad_x * 2).max(40);
        let inner_h = (hh - pad_top - pad_bot).max(12);
        let rw = inner_w / 4;

        for i in 0..4 {
            let rx = inner_x0 + (i as i32) * rw + 2;
            let rwidth = (rw - 4).max(10);
            let rm = self.rooms[i];
            let sel = i == self.selected;

            let o2_tint = lerp_rgb(rgb(18, 22, 36), rgb(30, 40, 52), rm.o2 / 100.0);
            let room_top = if rm.fire > 5.0 {
                lerp_rgb(o2_tint, rgb(104, 48, 24), (rm.fire / 120.0).clamp(0.0, 0.72))
            } else {
                o2_tint
            };
            let room_bot = scale_rgb(room_top, 0.72);
            canvas.fill_rect_grad_v_hd(rx, inner_y0, rwidth, inner_h, room_top, room_bot);

            // Unique 32-bit HD machinery in every compartment!
            let mx = rx + rwidth / 2;
            let my = inner_y0 + inner_h / 2;
            let mw = (rwidth * 42 / 100).clamp(8, 34);
            let mh_m = (inner_h * 40 / 100).clamp(4, 14);
            match i {
                0 => {
                    // ДВИГАТЕЛЬ: shaded turbine + moving brass pistons
                    canvas.fill_rect_grad_h_hd(mx - mw / 2, my - mh_m / 2, mw, mh_m, rgb(104, 118, 138), rgb(44, 52, 66));
                    canvas.stroke_rect_hd(mx - mw / 2, my - mh_m / 2, mw, mh_m, HD_OUTLINE);
                    let pist = (self.t * 9.0).sin() * 2.5;
                    canvas.fill_capsule_hd((mx - mw / 2 + 2) as f32, my as f32 + pist * 0.5, (mx + mw / 2 - 2) as f32, my as f32 + pist * 0.5, 1.3, rgb(246, 186, 86), rgb(146, 88, 36), Some(HD_OUTLINE));
                }
                1 => {
                    // РЕАКТОР: Phong-lit pulsing fusion sphere + magnetic rings!
                    let rad = (mh_m as f32 * 0.48).clamp(2.2, 5.5);
                    canvas.radial_glow_hd(mx, my, (rad * 4.0) as i32, (rad * 2.2) as i32, rgb(246, 186, 76), 0.34);
                    canvas.stroke_ellipse_hd(mx, my, (rad * 2.8) as i32, (rad * 1.35) as i32, rgb(118, 218, 246));
                    canvas.fill_sphere_hd(mx, my, rad, rgb(246, 198, 88), rgb(255, 254, 224), rgb(114, 214, 246), Some(HD_OUTLINE));
                }
                2 => {
                    // О2-ОТСЕК: twin 3D shaded cryo-oxygen glass cylinders + rising bubbles
                    let tw = (mw / 3).max(4);
                    canvas.fill_rect_grad_h_hd(mx - tw - 2, my - mh_m / 2, tw, mh_m, rgb(134, 228, 250), rgb(46, 118, 158));
                    canvas.stroke_rect_hd(mx - tw - 2, my - mh_m / 2, tw, mh_m, HD_OUTLINE);
                    canvas.fill_rect_grad_h_hd(mx + 2, my - mh_m / 2, tw, mh_m, rgb(134, 228, 250), rgb(46, 118, 158));
                    canvas.stroke_rect_hd(mx + 2, my - mh_m / 2, tw, mh_m, HD_OUTLINE);
                    canvas.fill_rect_hd(mx - tw - 2, my - 1, tw * 2 + 4, 2, rgb(198, 218, 232));
                }
                _ => {
                    // ТРЮМ: stacked 3D industrial cargo crates with gold bands!
                    let cw = (mw / 2).max(6);
                    let ch = (mh_m / 2).max(3);
                    canvas.fill_rect_grad_v_hd(mx - cw, my, cw, ch, rgb(198, 148, 82), rgb(114, 78, 38));
                    canvas.stroke_rect_hd(mx - cw, my, cw, ch, HD_OUTLINE);
                    canvas.fill_rect_grad_v_hd(mx + 1, my - 2, cw, ch + 2, rgb(224, 172, 96), rgb(134, 92, 46));
                    canvas.stroke_rect_hd(mx + 1, my - 2, cw, ch + 2, HD_OUTLINE);
                }
            }

            // Riveted steel catwalk deck grating (PixelLab BunkerSnow lower tileset!)
            let floor_y = inner_y0 + inner_h - 3;
            canvas.fill_rect_hd(rx + 1, floor_y, rwidth - 2, 2, rgb(74, 80, 92));
            fill_tiled_hd(canvas, rx + 1, floor_y, rwidth - 2, 2, TileId::BunkerSnow, false, 0, 0, 0.90, 0.55);

            // Hull Breach visual: jagged dark fissure venting cyan starlight streaks
            if rm.breach > 1.0 {
                let bx = rx + rwidth - (rwidth / 4).max(6);
                let by = inner_y0 + 3;
                let crack_h = ((rm.breach / 100.0) * (inner_h as f32 * 0.48)).round().max(4.0);
                canvas.thick_line_hd(bx, by, bx - 6, by + crack_h as i32, 2, rgb(8, 10, 18));
                canvas.aa_line_hd((bx + 1) as f32, by as f32, (bx - 5) as f32, by as f32 + crack_h, rgb(146, 232, 255), 0.95);
                for k in 0..4 {
                    let ph = ((self.t * 16.0 + k as f32 * 2.5) % 10.0) as i32;
                    canvas.set_hd(bx + ph, by - ph / 2 - k, rgb(212, 246, 255));
                }
            }

            // Animated 4-frame PixelLab Fire Object State when compartment is on fire!
            if rm.fire > 1.0 {
                let inten = (rm.fire / 100.0).clamp(0.25, 1.15);
                let fcnt = (rwidth / 26).clamp(1, 3);
                let fsize = (inner_h as f32 * (0.38 + inten * 0.26)).clamp(7.0, 16.0);
                for f in 0..fcnt {
                    let fx = rx as f32 + (rwidth as f32 * (f as f32 + 0.5) / fcnt as f32);
                    draw_hd_brazier_fire(canvas, fx, floor_y as f32, fsize, inten, self.t + f as f32 * 0.7);
                }
            }

            // Room focus border
            let bdr = if sel {
                self.th.gold
            } else if rm.fire > 20.0 || rm.breach > 20.0 {
                self.th.bad
            } else {
                rgb(94, 102, 118)
            };
            canvas.stroke_rect_hd(rx, inner_y0, rwidth, inner_h, bdr);
            if sel {
                canvas.stroke_rect_hd(rx - 1, inner_y0 - 1, rwidth + 2, inner_h + 2, self.th.accent);
            }

            // Room header label + key badge `[1]..[4]`
            let hdr_row = (inner_y0 / 2) as usize;
            let hdr = format!("[{}] {}", i + 1, ROOM_NAMES[i]);
            canvas.put_text_centered(
                (rx / 2).max(0) as usize,
                (rwidth / 2).max(1) as usize,
                hdr_row,
                &hdr,
                if sel { self.th.gold } else { self.th.text },
                Some(room_top),
                sel,
            );

            // HD HP & O2 bars tucked cleanly inside bottom of room
            let bar_w = (rwidth - 8).max(8);
            let bar_x = rx + 4;
            let o2_col = if rm.o2 < 25.0 { self.th.bad } else { self.th.accent2 };
            let hp_col = if rm.hp < 35.0 { self.th.bad } else { self.th.good };
            draw_bar_hd(canvas, bar_x, inner_y0 + inner_h - 6, bar_w, 1, rm.hp / 100.0, hp_col, hp_col, rgb(18, 22, 30), None);
            draw_bar_hd(canvas, bar_x, inner_y0 + inner_h - 4, bar_w, 1, rm.o2 / 100.0, o2_col, o2_col, rgb(18, 22, 30), None);

            // Live compartment status tag directly below hull
            let info_row = ((inner_y0 + inner_h + 2) / 2).min(stage.bot_row as i32 - 1) as usize;
            let badge = if rm.venting {
                "ШЛЮЗ ОТКР".to_string()
            } else if rm.fire > 1.0 {
                format!("ОГОНЬ {:.0}%", rm.fire)
            } else if rm.breach > 1.0 {
                format!("ПРОБОИНА {:.0}%", rm.breach)
            } else {
                format!("HP {:.0}% · O2 {:.0}%", rm.hp, rm.o2)
            };
            let bcol = if rm.fire > 1.0 || rm.breach > 1.0 {
                self.th.bad
            } else if rm.venting {
                self.th.accent2
            } else {
                self.th.muted
            };
            canvas.put_text_centered(
                (rx / 2).max(0) as usize,
                (rwidth / 2).max(1) as usize,
                info_row,
                &badge,
                bcol,
                None,
                rm.fire > 1.0 || rm.breach > 1.0,
            );
        }

        // 4. 32-bit HD EVA Space Astronaut Engineer walking along interior catwalk (`draw_hd_astronaut`)!
        let crew_hx = inner_x0 as f32 + (self.crew_pos + 0.5) * rw as f32;
        let crew_feet_y = (inner_y0 + inner_h - 3) as f32;
        let crew_size = (inner_h as f32 * 0.56).clamp(9.0, 16.0);
        let moving = (self.crew_pos - self.selected as f32).abs() > 0.05;
        if self.crew_work_anim > 0.05 {
            canvas.radial_glow_hd(
                crew_hx as i32,
                (crew_feet_y - crew_size * 0.5) as i32,
                (crew_size * 1.2) as i32,
                (crew_size * 0.65) as i32,
                rgb(252, 214, 98),
                0.34,
            );
        }
        draw_hd_astronaut(
            canvas,
            crew_hx,
            crew_feet_y,
            crew_size,
            if moving { self.t * 10.0 } else { self.t * 2.0 },
            self.selected as f32 >= self.crew_pos,
        );

        // Route progress pill cleanly tucked top-left of star map
        let route_lbl = format!(
            " РЕЙС {}: {} → {} ({:>2.0}%) · ПВО УР.{} ",
            self.sector,
            STATIONS[self.from_st].name,
            STATIONS[self.to_st].name,
            self.progress * 100.0,
            self.turret_dmg
        );
        canvas.put_pill(2, stage.top_row, &route_lbl, self.th.bg, self.th.accent2, true);

        self.particles.render(canvas);
        self.popups.render(canvas);

        // Top stats + live turn banner + bottom action buttons
        let stats = [
            ("РЕЙС", format!("{}", self.sector), self.th.accent2),
            ("КОРПУС", format!("{:.0}/{:.0}", self.hull, self.max_hull), if self.hull < 35.0 { self.th.bad } else { self.th.good }),
            ("O2", format!("{:.0}%", self.avg_o2()), if self.avg_o2() < 30.0 { self.th.bad } else { self.th.accent2 }),
            ("КРЕДИТЫ", fmt_num(self.credits), self.th.gold),
        ];
        draw_top_stats(canvas, &self.th, "Cargo & Rust", &stats, None);
        draw_turn_banner(
            canvas,
            &self.th,
            1,
            &self.status_ru,
            if self.pirate.active || self.rooms.iter().any(|r| r.fire > 25.0 || r.breach > 25.0) {
                self.th.bad
            } else {
                self.th.accent
            },
        );

        if self.phase == Phase::Upgrade {
            let mw = canvas.w.saturating_sub(8).clamp(54, 108);
            let mh = 13usize.min(canvas.h.saturating_sub(6));
            let x0 = (canvas.w.saturating_sub(mw)) / 2;
            let y0 = ((canvas.h.saturating_sub(mh)) / 2).max(2);
            let bg = lerp_rgb(self.th.bg, self.th.panel, 0.95);
            canvas.draw_panel(x0, y0, mw, mh, bg, self.th.gold, Some(("ТОРГОВАЯ СТАНЦИЯ · АПГРЕЙД", self.th.gold)), true);

            let card_gap = 2usize;
            let inner_w = mw.saturating_sub(6);
            let cw = ((inner_w.saturating_sub(card_gap * 2)) / 3).max(14);
            let ch = mh.saturating_sub(5).max(5);
            for (i, up) in self.upgrades.iter().enumerate() {
                let cx = x0 + 3 + i * (cw + card_gap);
                let cy = y0 + 2;
                let active = i == self.upgrade_sel;
                let cbg = if active { lerp_rgb(self.th.panel, up.accent, 0.18) } else { self.th.bg2 };
                if active {
                    canvas.draw_focus_panel(cx, cy, cw, ch, cbg, up.accent);
                } else {
                    canvas.draw_panel(cx, cy, cw, ch, cbg, self.th.border, None, false);
                }
                canvas.put_pill(cx + 2, cy + 1, &format!("{}", i + 1), self.th.bg, up.accent, true);
                canvas.put_text_clipped(cx + 6, cy + 1, cw.saturating_sub(8), up.title, self.th.text, Some(cbg), true);
                let lines = wrap_text(up.desc, cw.saturating_sub(4));
                for (li, line) in lines.iter().take(ch.saturating_sub(3)).enumerate() {
                    canvas.put_text_clipped(cx + 2, cy + 3 + li, cw.saturating_sub(4), line, self.th.muted, Some(cbg), false);
                }
            }
            canvas.put_text_centered(
                x0 + 2,
                mw - 4,
                y0 + mh - 2,
                "Выбери улучшение [1-3 / ←→] и нажми [Space / Enter]",
                self.th.gold,
                Some(bg),
                true,
            );
            let btns = [
                ActionBtn::normal("←→ / 1-3", "Выбрать апгрейд", self.th.accent2),
                ActionBtn::primary("Space", "Установить и лететь", self.th.good),
            ];
            draw_action_buttons(canvas, &self.th, &btns);
        } else {
            let vent_lbl = if self.rooms[self.selected].venting {
                "Закрыть шлюз O2"
            } else {
                "Сброс O2"
            };
            let pvo_btn = if self.pirate.active {
                ActionBtn::primary("E", "ОГОНЬ ПВО (ПИРАТ!)", self.th.bad)
            } else {
                ActionBtn::normal("E", "Турель ПВО", self.th.warn)
            };
            let btns = [
                ActionBtn::normal("1-4 / ←→", "Отсек", self.th.accent2),
                ActionBtn::primary("Space", "Тушить / Чинить", self.th.good),
                pvo_btn,
                ActionBtn::normal("X", vent_lbl, self.th.muted),
            ];
            draw_action_buttons(canvas, &self.th, &btns);
        }

        if self.phase == Phase::Start {
            let pulse = 0.5 + 0.5 * (self.t * 4.0).sin();
            draw_here_marker(
                canvas,
                &self.th,
                (crew_hx as i32 / 2).clamp(4, (canvas.w as i32 - 4).max(4)) as usize,
                ((hy0 - 4).max(4) / 2) as usize,
                "ГРУЗОВИК",
                pulse,
            );
            draw_start_card(
                canvas,
                &self.th,
                "CARGO & RUST",
                "Вози грузы между 5 станциями сектора, чини отсеки и отбивай пиратов!",
                &[
                    ("★", self.th.gold, "Звёздная карта: спрос планет даёт до ×1.5 кредитов!"),
                    ("E", self.th.bad, "Пиратские рейдеры — сбивай лазерной турелью ПВО [E]!"),
                    ("1-4", self.th.accent2, "4 отсека: Двигатель, Реактор, О2, Трюм + шлюз [X]"),
                ],
                &[
                    ("1-4 / ←→", "Отправить инженера в нужный отсек"),
                    ("Space / Enter", "Интенсивный ремонт, сварка и тушение"),
                    ("E / F · X", "[E] Огонь ПВО по пиратам · [X] Сброс O2"),
                ],
                self.t,
            );
        } else if self.phase == Phase::GameOver {
            draw_gameover_card(
                canvas,
                &self.th,
                "КОРАБЛЬ ПОТЕРЯН",
                &self.cause_ru,
                &self.tip_ru,
                &format!(
                    "Рейс: {}  ·  Пиратов сбито: {}  ·  Кредиты: {}  ·  Рекорд: {}",
                    self.sector,
                    self.pirates_downed,
                    fmt_num(self.credits),
                    fmt_num(self.best)
                ),
                false,
                Some((crew_hx as i32 / 2, crew_feet_y as i32 - 4)),
                self.t,
            );
        }

        if self.help_open {
            draw_help_card(
                canvas,
                &self.th,
                "ПРАВИЛА: CARGO & RUST",
                &[
                    "• Сверху — звёздная карта сектора: вези грузы по торговым трассам между планетами.",
                    "• Пираты атакуют в пути — сбивай их лазерной турелью [E / F] ради наград!",
                    "• Направляй инженера по 4 отсекам [1-4 / ←→] и жми [Space] для ремонта и тушения.",
                    "• [X] открывает шлюз O2: вакуум мигом гасит пожар (не забудь закрыть [X]!).",
                    "• На каждой станции покупай бесплатный апгрейд корпуса, двигателя, трюма или ПВО!",
                ],
            );
        }
    }

    fn render_scene(&self, scene: &mut AsciiScene) {
        scene.bg = rgb(6, 9, 17);

        let mut cam = Camera3D::side_25d();
        cam.yaw = 0.22;
        cam.pitch = 0.28;
        cam.unit_px = 42.0;
        cam.zoom = self.zoom;
        cam.target_zoom = self.target_zoom;
        cam.target = Vec3::new(0.0, 0.80, 0.0);
        scene.camera = cam;

        // Space freighter exterior rim-light + interior bay glow rig
        scene.light_rig.key_dir = Vec3::new(-0.38, 0.78, 0.50).normalize();
        scene.light_rig.key_color = rgb(206, 224, 246);
        scene.light_rig.key_intensity = 0.72;
        scene.light_rig.ambient_color = rgb(44, 54, 78);
        scene.light_rig.ambient_intensity = 0.28;
        scene.light_rig.shadow_tint = rgb(14, 16, 28);

        let spd = self.ship_speed_factor();
        let bay_xs = [-4.2f32, -1.4, 1.4, 4.2];

        // 1. Deep-Space Parallax Starfield & Destination Orbital Station Backdrop
        for i in 0..42 {
            let sx = ((i as f32 * 3.71 - self.t * (1.2 + spd * 2.2) * (0.5 + (i % 3) as f32 * 0.35)).rem_euclid(18.0)) - 9.0;
            let sy = ((i * 29 % 100) as f32 / 100.0) * 6.8 - 1.2;
            let sz = -4.8 - (i % 3) as f32 * 0.6;
            let ch = if i % 7 == 0 { b'*' } else if i % 3 == 0 { b'+' } else { b'.' };
            let col = if i % 5 == 0 { rgb(174, 224, 252) } else { rgb(138, 152, 186) };
            emit_3d_glyph(scene, Vec3::new(sx, sy, sz), ch, col, 0.68, 195, -0.8);
        }

        // Destination planet orb in upper-right deep space
        let dest_st = STATIONS[self.to_st];
        let planet_pos = Vec3::new(5.8 - self.progress * 1.4, 3.2, -3.4);
        let planet_mesh = mesh_sphere(0.88, 42, dest_st.base_col, MaterialRamp::Cloth, 0.26);
        scene.emit_mesh(&planet_mesh, planet_pos, self.t * 0.25, 1.0, 0.84, None);
        scene.emit_world_glow(planet_pos, 2.2, dest_st.rim_col, 0.24);
        if dest_st.has_ring {
            emit_3d_ring(scene, planet_pos, 1.45, 0.45, 18, b'=', dest_st.rim_col, 0.72, 210);
        }

        // 2. Pirate Raider Interceptor & Point-Defense Laser Beam!
        let turret_pos = Vec3::new(2.6, 2.55, 0.0);
        if self.pirate.active {
            let px = (self.pirate.nx - 0.5) * 9.0;
            let py = 3.15 + (self.t * 3.4).sin() * 0.22;
            let ppos = Vec3::new(px, py, -0.4);
            let pcol = if self.pirate.hit_flash > 0.0 {
                rgb(255, 252, 232)
            } else {
                rgb(232, 82, 98)
            };
            scene.add_light(PointLight {
                pos: ppos,
                color: rgb(252, 86, 102),
                radius: 4.0,
                intensity: 1.4,
            });
            scene.emit_world_glow(ppos, 1.8, rgb(246, 86, 102), 0.34);
            let raider = mesh_starfighter((self.t * 2.5).sin() * 0.25, pcol, rgb(252, 212, 98));
            scene.emit_mesh(&raider, ppos, 1.45, 0.72, 0.75, None);
            // Red lock-on targeting beam
            emit_3d_line(scene, ppos, Vec3::new(0.0, 1.8, 0.0), 10, b':', rgb(238, 86, 98), 0.75, 170);
        }
        if self.laser_flash > 0.01 {
            let ltx = (self.laser_target.0 - 0.5) * 9.0;
            let lpos = Vec3::new(ltx, 3.15, -0.4);
            emit_3d_line(scene, turret_pos, lpos, 14, b'*', rgb(255, 234, 132), 1.05, 255);
            scene.emit_world_glow(lpos, 2.2, rgb(252, 178, 72), 0.45);
        }

        // 3. 3D Cutaway Orbital Freighter Deck Floor, Armored Bulkhead Wall & Roof Ribs
        for gx in -11..=11 {
            let x = gx as f32 * 0.56;
            // Catwalk floor (3 rows deep in Z)
            for gz in -2..=2 {
                let z = gz as f32 * 0.56;
                let border = gz == -2 || gz == 2 || gx == -11 || gx == 11;
                scene.emit_world_cell(WorldCell {
                    pos: Vec3::new(x, 0.0, z),
                    normal: Vec3::UP,
                    base_color: if border { rgb(124, 114, 104) } else { rgb(72, 78, 92) },
                    ramp: MaterialRamp::Metal,
                    emissive: if border { 0.08 } else { 0.04 },
                    glyph_override: None,
                    scale_mul: 0.96,
                });
            }
            // Back cutaway armored bulkhead wall (`z = -1.25`)
            for gy in 1..=4 {
                let y = gy as f32 * 0.56;
                let is_rib = gx == -11 || gx == -5 || gx == 0 || gx == 5 || gx == 11 || gy == 4;
                scene.emit_world_cell(WorldCell {
                    pos: Vec3::new(x, y, -1.25),
                    normal: Vec3::new(0.0, 0.25, 0.96).normalize(),
                    base_color: if is_rib { rgb(138, 126, 114) } else { rgb(56, 62, 76) },
                    ramp: MaterialRamp::Metal,
                    emissive: if gy == 4 { 0.08 } else { 0.03 },
                    glyph_override: if is_rib && gy < 4 { Some(b'|') } else { None },
                    scale_mul: 0.94,
                });
            }
        }

        // Sloped Armored Cockpit Prow on +X bow
        let prow = mesh_box(1.5, 1.4, 1.8, 3, rgb(146, 134, 120), MaterialRamp::Metal, 0.12);
        scene.emit_mesh(&prow, Vec3::new(6.95, 1.0, 0.0), 0.0, 1.0, 0.85, None);
        let glass = mesh_box(0.4, 0.65, 1.1, 2, rgb(134, 232, 255), MaterialRamp::Emissive, 0.78);
        scene.emit_mesh(&glass, Vec3::new(7.65, 1.15, 0.0), 0.0, 1.0, 0.82, None);
        scene.emit_world_glow(Vec3::new(7.65, 1.15, 0.0), 1.4, rgb(124, 228, 255), 0.22);

        // Twin Glowing 3D Plasma Thruster Plumes on -X Stern!
        let thrust_len = (1.6 + spd * 2.2 + (self.t * 24.0).sin() * 0.28).clamp(1.2, 4.6);
        for &tz in &[-0.65f32, 0.65f32] {
            let noz = Vec3::new(-6.45, 0.95, tz);
            scene.add_light(PointLight {
                pos: noz.add(Vec3::new(-0.8, 0.0, 0.0)),
                color: rgb(96, 206, 255),
                radius: 4.2,
                intensity: 1.55,
            });
            scene.emit_world_glow(noz.add(Vec3::new(-thrust_len * 0.45, 0.0, 0.0)), 1.9, rgb(92, 198, 255), 0.36);
            for k in 0..11 {
                let f = k as f32 / 10.0;
                let spread = (1.0 - f) * 0.28;
                let ang = self.t * 18.0 + k as f32 * 1.9 + tz;
                let fp = Vec3::new(
                    noz.x - 0.2 - f * thrust_len,
                    noz.y + ang.sin() * spread,
                    tz + ang.cos() * spread,
                );
                let col = lerp_rgb(rgb(248, 252, 255), rgb(64, 158, 248), f);
                let ch = if f < 0.35 { b'@' } else if f < 0.7 { b'*' } else { b':' };
                emit_3d_glyph(scene, fp, ch, col, (1.15 - f * 0.45).max(0.55), 255, 0.10);
            }
        }

        // 4. 4 Cutaway Hull Bays: Machinery, 3D Cargo Containers, Hull Stress Sparks & Warning Lights!
        let cargo_colors = [
            rgb(232, 152, 76), // Ore amber
            rgb(104, 214, 248), // Cryo O2 cyan
            rgb(228, 98, 92),  // Hazard alloy crimson
            rgb(186, 138, 246), // Tech chips violet
            rgb(248, 212, 102), // Refined fuel gold
        ];
        for i in 0..4 {
            let bx = bay_xs[i];
            let rm = self.rooms[i];
            let sel = i == self.selected;

            // Bay selection highlight ring on floor
            if sel {
                emit_3d_ring(scene, Vec3::new(bx, 0.08, 0.0), 1.15, 0.95, 16, b'=', self.th.gold, 0.78, 235);
            }

            // Bay-specific 3D machinery & cargo containers!
            match i {
                0 => {
                    // Engine Turbine
                    let eng = mesh_box(1.4, 0.95, 1.0, 3, rgb(118, 132, 152), MaterialRamp::Metal, 0.14);
                    scene.emit_mesh(&eng, Vec3::new(bx, 0.55, -0.2), 0.0, 1.0, 0.80, None);
                    let pist = (self.t * 9.0).sin() * 0.22;
                    emit_3d_line(
                        scene,
                        Vec3::new(bx - 0.6, 0.75 + pist, 0.35),
                        Vec3::new(bx + 0.6, 0.75 + pist, 0.35),
                        5,
                        b'=',
                        rgb(246, 186, 82),
                        0.95,
                        255,
                    );
                }
                1 => {
                    // Pulsing Fusion Reactor Core
                    let rpos = Vec3::new(bx, 1.05, -0.15);
                    let rcol = rgb(252, 196, 86);
                    scene.add_light(PointLight {
                        pos: rpos,
                        color: rcol,
                        radius: 4.5,
                        intensity: 1.55,
                    });
                    scene.emit_world_glow(rpos, 1.9, rcol, 0.34);
                    let core = mesh_sphere(0.55, 38, rcol, MaterialRamp::Emissive, 0.85);
                    scene.emit_mesh(&core, rpos, self.t * 1.4, 1.0, 0.84, None);
                    emit_3d_ring(scene, rpos, 0.82, 0.82, 14, b'~', rgb(118, 224, 252), 0.75, 220);
                }
                2 => {
                    // Twin Cryo-O2 Tanks
                    let ocol = if rm.venting { rgb(186, 244, 255) } else { rgb(98, 212, 246) };
                    scene.add_light(PointLight {
                        pos: Vec3::new(bx, 1.1, 0.0),
                        color: ocol,
                        radius: 3.4,
                        intensity: 0.95,
                    });
                    let tank = mesh_box(0.52, 1.15, 0.52, 2, ocol, MaterialRamp::Emissive, 0.42);
                    scene.emit_mesh(&tank, Vec3::new(bx - 0.42, 0.62, -0.25), 0.0, 1.0, 0.80, None);
                    scene.emit_mesh(&tank, Vec3::new(bx + 0.42, 0.62, -0.25), 0.0, 1.0, 0.80, None);
                    if rm.venting {
                        for k in 0..8 {
                            let f = (self.t * 3.5 + k as f32 * 0.13) % 1.0;
                            emit_3d_glyph(
                                scene,
                                Vec3::new(bx + (k as f32 - 3.5) * 0.16, 0.4 + f * 1.9, 0.3),
                                b':',
                                rgb(196, 248, 255),
                                0.88,
                                210,
                                0.12,
                            );
                        }
                    }
                }
                _ => {
                    // 3D Cargo Containers colored by cargo class/hazard!
                    let c0 = cargo_colors[self.to_st % cargo_colors.len()];
                    let c1 = cargo_colors[(self.to_st + 2) % cargo_colors.len()];
                    let c2 = cargo_colors[(self.to_st + 4) % cargo_colors.len()];
                    let box_a = mesh_box(0.88, 0.68, 0.76, 3, c0, MaterialRamp::Masonry, 0.20);
                    let box_b = mesh_box(0.82, 0.62, 0.72, 3, c1, MaterialRamp::Masonry, 0.20);
                    let box_c = mesh_box(0.66, 0.50, 0.60, 2, c2, MaterialRamp::Metal, 0.28);
                    scene.emit_mesh(&box_a, Vec3::new(bx - 0.48, 0.36, -0.22), 0.0, 1.0, 0.80, None);
                    scene.emit_mesh(&box_b, Vec3::new(bx + 0.48, 0.34, -0.18), 0.05, 1.0, 0.80, None);
                    scene.emit_mesh(&box_c, Vec3::new(bx, 0.96, -0.20), -0.08, 1.0, 0.80, None);
                    scene.add_light(PointLight {
                        pos: Vec3::new(bx, 1.4, 0.2),
                        color: c0,
                        radius: 3.4,
                        intensity: 0.85,
                    });
                }
            }

            // Active Fire, Hull Breach Sparks & Overhead Flashing Warning Lights!
            if rm.fire > 1.0 {
                let inten = (rm.fire / 100.0).clamp(0.25, 1.0);
                let fcol = rgb(255, 128, 56);
                scene.add_light(PointLight {
                    pos: Vec3::new(bx, 1.1, 0.2),
                    color: fcol,
                    radius: 3.8,
                    intensity: 1.5 * inten,
                });
                scene.emit_world_glow(Vec3::new(bx, 0.9, 0.2), 1.8 * inten, fcol, 0.36);
                for k in 0..8 {
                    let ph = (self.t * 7.0 + k as f32 * 0.9).sin();
                    let fy = 0.3 + ((self.t * 2.8 + k as f32 * 0.3) % 1.0) * (1.2 * inten);
                    emit_3d_glyph(
                        scene,
                        Vec3::new(bx + ph * 0.65, fy, 0.35),
                        if k % 2 == 0 { b'^' } else { b'*' },
                        lerp_rgb(rgb(255, 232, 118), rgb(246, 78, 52), fy / 1.4),
                        1.05,
                        250,
                        0.15,
                    );
                }
            }
            if rm.breach > 1.0 {
                let blink = (self.t * 10.0).sin() > 0.0;
                let bcol = if blink { rgb(252, 86, 102) } else { rgb(138, 236, 255) };
                scene.add_light(PointLight {
                    pos: Vec3::new(bx + 0.5, 1.6, 0.1),
                    color: bcol,
                    radius: 3.2,
                    intensity: 1.25,
                });
                scene.emit_world_glow(Vec3::new(bx + 0.5, 1.5, 0.1), 1.5, bcol, 0.30);
                for k in 0..7 {
                    let ph = (self.t * 11.0 + k as f32 * 1.4) % 1.0;
                    emit_3d_glyph(
                        scene,
                        Vec3::new(bx + 0.45 + ph * 0.65, 1.55 - ph * 0.75, 0.4),
                        if k % 2 == 0 { b'x' } else { b'/' },
                        bcol,
                        0.95,
                        245,
                        0.16,
                    );
                }
            }
            // Hull stress warning strobe on roof bulkhead
            if rm.fire > 10.0 || rm.breach > 10.0 || self.hull < 40.0 {
                if ((self.t * 8.0 + i as f32).sin()) > -0.1 {
                    let warn_p = Vec3::new(bx, 2.25, -0.8);
                    scene.emit_world_glow(warn_p, 1.1, rgb(255, 76, 86), 0.34);
                    emit_3d_glyph(scene, warn_p, b'!', rgb(255, 112, 118), 1.25, 255, 0.18);
                }
            }
        }

        // 5. EVA Space Engineer (`mesh_humanoid`) walking the cutaway catwalk!
        let crew_x = -4.2 + self.crew_pos * 2.8;
        let crew_pos = Vec3::new(crew_x, 0.05, 0.55);
        scene.add_shadow(ShadowCaster {
            pos: Vec3::new(crew_x, 0.0, 0.55),
            radius: 0.55,
            height: 1.5,
        });
        let moving = (self.crew_pos - self.selected as f32).abs() > 0.05;
        let eng_mesh = mesh_humanoid(
            if moving { self.t * 1.6 } else { self.t * 0.25 },
            rgb(236, 178, 86),
            rgb(138, 236, 255),
        );
        scene.emit_mesh(
            &eng_mesh,
            crew_pos,
            if self.selected as f32 >= self.crew_pos { 0.35 } else { -2.75 },
            0.88,
            0.84,
            None,
        );
        if self.crew_work_anim > 0.05 {
            scene.emit_world_glow(crew_pos.add(Vec3::new(0.0, 0.9, 0.0)), 1.3, rgb(255, 214, 102), 0.35);
            for s in 0..5 {
                let a = self.t * 14.0 + s as f32 * 1.2;
                emit_3d_glyph(
                    scene,
                    crew_pos.add(Vec3::new(a.cos() * 0.45, 0.95 + a.sin().abs() * 0.4, 0.2)),
                    b'*',
                    rgb(255, 232, 128),
                    0.9,
                    250,
                    0.18,
                );
            }
        }

        // 6. Bilingual Credits / Fuel / Contract Top Bar & Telemetry HUD
        let top_center = format!(
            "{} {}: {} → {} ({:.0}%) · {} {:.0}/{:.0} · O2 {:.0}%",
            tr(self.lang, "РЕЙС", "RUN"),
            self.sector,
            Self::station_name_lang(self.from_st, self.lang),
            Self::station_name_lang(self.to_st, self.lang),
            self.progress * 100.0,
            tr(self.lang, "КОРП.", "HULL"),
            self.hull,
            self.max_hull,
            self.avg_o2()
        );
        let top_right = format!(
            "{} {} · {} {} · {}",
            tr(self.lang, "КР.", "CR."),
            fmt_num(self.credits),
            tr(self.lang, "ПВО", "PD"),
            self.turret_dmg,
            fmt_num(self.score)
        );
        CardHud::top_bar(scene, self.th, "CARGO & RUST", top_center, top_right);

        // Contract / Route Progress + Hull Gauge strip
        scene.hud_box(HudBox {
            x: 0.015,
            y: 0.092,
            w: 0.97,
            h: 0.054,
            bg: self.th.bg2,
            border: Some(if self.pirate.active { self.th.bad } else { self.th.border }),
            alpha: 0.84,
            radius: 5.0,
        });
        let contract_line = if self.pirate.active {
            format!(
                "⚠ {}: {} HP · {:.0}s — {}",
                tr(self.lang, "ПИРАТСКИЙ ПЕРЕХВАТ", "PIRATE INTERCEPT"),
                self.pirate.hp,
                self.pirate.eta.ceil(),
                tr(self.lang, "Жми [E] ПВО!", "Fire PD [E]!")
            )
        } else if self.lang == Lang::Ru {
            self.status_ru.clone()
        } else {
            format!(
                "Contract: Deliver {} to {} (×{:.2}) · Select bay [1-4], Repair [Space], Vent O2 [X], PD [E]",
                Self::station_demand_lang(self.to_st, self.lang),
                Self::station_name_lang(self.to_st, self.lang),
                STATIONS[self.to_st].demand_mult
            )
        };
        scene.hud_text(HudText {
            x: 0.50,
            y: 0.112,
            text: contract_line,
            color: if self.pirate.active { self.th.bad } else { self.th.text },
            size: 12.0,
            bold: self.pirate.active,
            align: HudAlign::Center,
        });
        draw_hud_bar(scene, 0.03, 0.132, 0.44, 0.009, self.hull / self.max_hull.max(1.0), if self.hull < 35.0 { self.th.bad } else { self.th.good }, rgb(22, 18, 24));
        draw_hud_bar(scene, 0.53, 0.132, 0.44, 0.009, self.progress.clamp(0.0, 1.0), self.th.gold, rgb(18, 24, 34));

        // 7. 4 Clickable Hull Bay Status Cards directly above bottom bar
        if self.phase == Phase::Playing && !self.help_open {
            for i in 0..4 {
                let cx = 0.018 + i as f32 * 0.244;
                let rm = self.rooms[i];
                let sel = i == self.selected;
                let danger = rm.fire > 1.0 || rm.breach > 1.0;
                let bdr = if sel { self.th.gold } else if danger { self.th.bad } else { self.th.border };
                scene.hud_box(HudBox {
                    x: cx,
                    y: 0.800,
                    w: 0.234,
                    h: 0.098,
                    bg: if sel { lerp_rgb(self.th.panel, self.th.gold, 0.16) } else { self.th.bg2 },
                    border: Some(bdr),
                    alpha: 0.88,
                    radius: 6.0,
                });
                scene.hud_text(HudText {
                    x: cx + 0.012,
                    y: 0.825,
                    text: format!("[{}] {}", i + 1, Self::room_name_lang(i, self.lang)),
                    color: if sel { self.th.gold } else { self.th.text },
                    size: 12.0,
                    bold: true,
                    align: HudAlign::Left,
                });
                let st_txt = if rm.venting {
                    tr(self.lang, "ШЛЮЗ ОТКР", "VENTING").to_string()
                } else if rm.fire > 1.0 {
                    format!("{} {:.0}%", tr(self.lang, "ОГОНЬ", "FIRE"), rm.fire)
                } else if rm.breach > 1.0 {
                    format!("{} {:.0}%", tr(self.lang, "ПРОБОЙ", "BREACH"), rm.breach)
                } else {
                    format!("HP {:.0}% · O2 {:.0}%", rm.hp, rm.o2)
                };
                scene.hud_text(HudText {
                    x: cx + 0.012,
                    y: 0.858,
                    text: st_txt,
                    color: if danger { self.th.bad } else if rm.venting { self.th.accent2 } else { self.th.muted },
                    size: 11.0,
                    bold: danger,
                    align: HudAlign::Left,
                });
                draw_hud_bar(scene, cx + 0.012, 0.878, 0.210, 0.009, rm.hp / 100.0, if rm.hp < 35.0 { self.th.bad } else { self.th.good }, rgb(18, 22, 30));
                scene.push_hit(HitRegion {
                    x: cx,
                    y: 0.800,
                    w: 0.234,
                    h: 0.098,
                    action: HitAction::Custom(i as u32 + 1),
                    hover_label: Some(Self::room_name_lang(i, self.lang).into()),
                });
            }
        }

        // 8. Bottom Clickable Action Bar: Load / Jump / Repair / Jettison / PD + Zoom!
        let by = 0.915;
        let bh = 0.062;
        scene.hud_button(
            0.018,
            by,
            0.155,
            bh,
            tr(self.lang, "▣ Погрузка", "▣ Load"),
            HitAction::Custom(21),
            self.th.gold,
            self.selected == 3,
        );
        scene.hud_button(
            0.181,
            by,
            0.165,
            bh,
            if self.progress >= 0.85 {
                tr(self.lang, "★ Прыжок в док", "★ Dock Jump")
            } else {
                tr(self.lang, "▶ Форсаж / Прыжок", "▶ Jump Surge")
            },
            HitAction::Custom(20),
            self.th.accent2,
            self.progress >= 0.85,
        );
        scene.hud_button(
            0.354,
            by,
            0.180,
            bh,
            tr(self.lang, "✦ Ремонт [Space]", "✦ Repair [Space]"),
            HitAction::Key(Key::Space),
            self.th.good,
            true,
        );
        scene.hud_button(
            0.542,
            by,
            0.172,
            bh,
            if self.rooms[self.selected].venting {
                tr(self.lang, "◎ Закрыть O2 [X]", "◎ Seal Vent [X]")
            } else {
                tr(self.lang, "◎ Сброс O2 [X]", "◎ Jettison [X]")
            },
            HitAction::Key(Key::Alt),
            rgb(122, 206, 242),
            self.rooms[self.selected].venting,
        );
        scene.hud_button(
            0.722,
            by,
            0.164,
            bh,
            if self.pirate.active {
                tr(self.lang, "◆ ОГОНЬ ПВО [E]", "◆ FIRE PD [E]")
            } else {
                tr(self.lang, "◆ ПВО [E]", "◆ PD Gun [E]")
            },
            HitAction::Key(Key::Action),
            if self.pirate.active { self.th.bad } else { self.th.warn },
            self.pirate.active,
        );
        scene.hud_button(0.896, by, 0.042, bh, "-", HitAction::Key(Key::ZoomOut), self.th.muted, false);
        scene.hud_button(0.942, by, 0.042, bh, "+", HitAction::Key(Key::ZoomIn), self.th.muted, false);

        // 9. Modals (Upgrade Shop / Start / GameOver / Help)
        if self.phase == Phase::Upgrade {
            scene.hud_box(HudBox {
                x: 0.12,
                y: 0.24,
                w: 0.76,
                h: 0.44,
                bg: self.th.panel,
                border: Some(self.th.gold),
                alpha: 0.94,
                radius: 8.0,
            });
            scene.hud_text(HudText {
                x: 0.50,
                y: 0.285,
                text: tr(self.lang, "ТОРГОВАЯ СТАНЦИЯ · АПГРЕЙД ГРУЗОВИКА", "ORBITAL DOCK · FREIGHTER UPGRADE").into(),
                color: self.th.gold,
                size: 16.0,
                bold: true,
                align: HudAlign::Center,
            });
            for (i, up) in self.upgrades.iter().enumerate() {
                let cx = 0.145 + i as f32 * 0.242;
                let active = i == self.upgrade_sel;
                let (utitle, udesc) = Self::upgrade_copy(up.id, self.lang);
                scene.hud_box(HudBox {
                    x: cx,
                    y: 0.34,
                    w: 0.226,
                    h: 0.23,
                    bg: if active { lerp_rgb(self.th.panel, up.accent, 0.22) } else { self.th.bg2 },
                    border: Some(if active { up.accent } else { self.th.border }),
                    alpha: 0.95,
                    radius: 6.0,
                });
                scene.hud_text(HudText {
                    x: cx + 0.113,
                    y: 0.385,
                    text: format!("[{}] {}", i + 1, utitle),
                    color: up.accent,
                    size: 13.0,
                    bold: true,
                    align: HudAlign::Center,
                });
                scene.hud_text(HudText {
                    x: cx + 0.113,
                    y: 0.455,
                    text: udesc.into(),
                    color: self.th.text,
                    size: 11.5,
                    bold: false,
                    align: HudAlign::Center,
                });
                scene.hud_button(
                    cx + 0.025,
                    0.505,
                    0.176,
                    0.050,
                    tr(self.lang, "Установить", "Install"),
                    HitAction::Custom(10 + i as u32),
                    up.accent,
                    active,
                );
            }
        } else if self.phase == Phase::Start {
            let lines = vec![
                tr(self.lang, "• [1-4 / Клик] Отправляй инженера в Двигатель, Реактор, O2 или Трюм", "• [1-4 / Click] Route EVA engineer across Engine, Reactor, O2 & Cargo").into(),
                tr(self.lang, "• [Space] Ремонт, сварка пробоин и тушение · [X] Сброс O2 гасит пожар", "• [Space] Repair, weld breaches & fight fire · [X] Vent O2 kills fires").into(),
                tr(self.lang, "• [E] Лазерная турель ПВО сбивает пиратских перехватчиков за награду", "• [E] Point-Defense turret blasts pirate raiders for credit bounties").into(),
            ];
            draw_modal_card(
                scene,
                self.th,
                "CARGO & RUST",
                tr(self.lang, "3D орбитальный грузовик: рейсы, контейнеры и выживание экипажа", "3D cutaway orbital freighter: contracts, cargo bays & crisis repair"),
                &lines,
                self.th.gold,
                tr(self.lang, "В рейс! [Space]", "Launch Freighter [Space]"),
                HitAction::Key(Key::Space),
            );
        } else if self.phase == Phase::GameOver {
            let subtitle = if self.lang == Lang::Ru {
                self.cause_ru.clone()
            } else if self.hull <= 0.0 {
                format!("Freighter hull disintegrated on run {}!", self.sector)
            } else {
                "Oxygen depleted across all compartments!".into()
            };
            let lines = vec![format!(
                "{}: {} · {}: {} · {}: {}",
                tr(self.lang, "Рейс", "Run"),
                self.sector,
                tr(self.lang, "Кредиты", "Credits"),
                fmt_num(self.credits),
                tr(self.lang, "Пираты", "Pirates"),
                self.pirates_downed
            )];
            draw_modal_card(
                scene,
                self.th,
                tr(self.lang, "КОРАБЛЬ ПОТЕРЯН", "FREIGHTER LOST"),
                &subtitle,
                &lines,
                self.th.bad,
                tr(self.lang, "Новый рейс [Space]", "New Run [Space]"),
                HitAction::Key(Key::Space),
            );
        } else if self.help_open {
            let lines = vec![
                tr(self.lang, "• Доставляй контейнеры к целевой станции, сохраняя корпус и O2.", "• Deliver cargo to the target orbital dock while keeping hull & O2 alive.").into(),
                tr(self.lang, "• [E] Сбивай пиратов до залпа · [X] Открывай шлюз O2, чтобы потушить огонь.", "• [E] Shoot raiders before volley · [X] Vent airlock to suffocate fires.").into(),
                tr(self.lang, "• [+/-] Зум камеры · Кликай по отсекам и кнопкам напрямую.", "• [+/-] Camera zoom · Click bays and controls directly.").into(),
            ];
            draw_modal_card(
                scene,
                self.th,
                tr(self.lang, "ПРАВИЛА: CARGO & RUST", "RULES: CARGO & RUST"),
                tr(self.lang, "Логистика и ремонт отсеков", "Sector logistics & hull repair"),
                &lines,
                self.th.accent2,
                tr(self.lang, "Закрыть [Esc]", "Close [Esc]"),
                HitAction::Key(Key::Esc),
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

pub fn create_cargo_rust(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(CargoRustGame::new(w, h))
}
