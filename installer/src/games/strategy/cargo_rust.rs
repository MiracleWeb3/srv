//! Cargo & Rust — Full-screen cutaway pixel-art freighter spaceship survival simulator.
//! 4 interactive compartments (Двигатель, Реактор, О2-Отсек, Трюм), animated crew sprite walking
//! between rooms, roaring pixel fires, hull breaches venting stars, O2 gauges, sector deliveries & upgrades!

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::sprite::{blit_sprite_centered, ParticlePool, PopupManager, OUTLINE_DARK};
use crate::engine::ui::{
    draw_action_buttons, draw_bar_px, draw_gameover_card, draw_help_card, draw_here_marker,
    draw_start_card, draw_top_stats, draw_turn_banner, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::strategy::Stage;
use crate::term::Key;

const CREW_IDLE: &[&str] = &[
    "..CCCC..",
    ".CWWWWC.",
    "..CCCC..",
    ".OOOOOO.",
    "OOYYYYOO",
    ".OOOOOO.",
    "..O..O..",
    ".GG..GG.",
];

const CREW_WALK: &[&str] = &[
    "..CCCC..",
    ".CWWWWC.",
    "..CCCC..",
    ".OOOOOO.",
    "OOYYYYOO",
    ".OOOOOO.",
    ".O....O.",
    "GG....GG",
];

const ROOM_NAMES: [&str; 4] = ["Двигатель", "Реактор", "О2-Отсек", "Трюм"];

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
        title: "Турбо-инжектор",
        desc: "+35% скорость полёта и +30% скорость ремонта",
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
        title: "Контрабандный трюм",
        desc: "+250 кредитов сразу и +35% к оплате за сектор",
        accent: rgb(246, 212, 116),
    },
];

struct Star {
    x: f32,
    y: f32,
    speed: f32,
    bright: f32,
}

struct CargoRustGame {
    w: usize,
    h: usize,
    th: Theme,
    rng: Rng,
    phase: Phase,
    help_open: bool,
    ever_played: bool,
    score: i64,
    best: i64,
    t: f32,

    sector: i32,
    progress: f32, // 0..1
    hull: f32,
    max_hull: f32,
    credits: i64,

    // Permanent upgrade multipliers
    speed_mult: f32,
    repair_mult: f32,
    fire_resist: f32,
    o2_mult: f32,
    credit_mult: f32,

    rooms: [Room; 4],
    selected: usize,
    crew_pos: f32, // 0.0..3.0 room coordinate
    crew_facing_left: bool,
    crew_work_anim: f32,

    hazard_cd: f32,
    stars: Vec<Star>,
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
        let mut rng = Rng::from_time();
        let mut stars = Vec::with_capacity(75);
        for _ in 0..75 {
            stars.push(Star {
                x: rng.f32(),
                y: rng.f32(),
                speed: rng.range_f32(0.04, 0.24),
                bright: rng.range_f32(0.35, 1.0),
            });
        }
        let mut g = Self {
            w,
            h,
            th: THEMES[3], // Warm Sandstone default
            rng,
            phase: Phase::Start,
            help_open: false,
            ever_played: false,
            score: 0,
            best: 0,
            t: 0.0,
            sector: 1,
            progress: 0.08,
            hull: 100.0,
            max_hull: 100.0,
            credits: 0,
            speed_mult: 1.0,
            repair_mult: 1.0,
            fire_resist: 1.0,
            o2_mult: 1.0,
            credit_mult: 1.0,
            rooms: [Room::healthy(); 4],
            selected: 1,
            crew_pos: 1.0,
            crew_facing_left: false,
            crew_work_anim: 0.0,
            hazard_cd: 3.4,
            stars,
            upgrades: [UPGRADE_POOL[0], UPGRADE_POOL[1], UPGRADE_POOL[2]],
            upgrade_sel: 0,
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
            status_ru: "Управляй отсеками [1-4], туши пожары [Space] и сбрасывай O2 [X]!".into(),
            cause_ru: String::new(),
            tip_ru: String::new(),
        };
        // Seed one tiny visual fire on Start preview so the ship looks alive immediately!
        g.rooms[1].fire = 22.0;
        g
    }

    fn restart(&mut self) {
        self.phase = Phase::Playing;
        self.ever_played = true;
        self.score = 0;
        self.sector = 1;
        self.progress = 0.0;
        self.max_hull = 100.0;
        self.hull = 100.0;
        self.credits = 0;
        self.speed_mult = 1.0;
        self.repair_mult = 1.0;
        self.fire_resist = 1.0;
        self.o2_mult = 1.0;
        self.credit_mult = 1.0;
        self.rooms = [Room::healthy(); 4];
        self.selected = 1;
        self.crew_pos = 1.0;
        self.hazard_cd = 2.6;
        self.particles.clear();
        self.popups.clear();
        self.status_ru = "Сектор 1: доставляем груз! Выбирай отсек [1-4] и чини поломки [Space].".into();
    }

    fn crew_room_idx(&self) -> usize {
        self.crew_pos.round().clamp(0.0, 3.0) as usize
    }

    fn avg_o2(&self) -> f32 {
        self.rooms.iter().map(|r| r.o2).sum::<f32>() * 0.25
    }

    fn ship_speed_factor(&self) -> f32 {
        let eng = (self.rooms[0].hp / 100.0).clamp(0.0, 1.0);
        let rea = (self.rooms[1].hp / 100.0).clamp(0.0, 1.0);
        let base = if eng < 0.12 || rea < 0.12 {
            0.05
        } else {
            0.25 + 0.50 * eng + 0.25 * rea
        };
        base * self.speed_mult
    }

    fn room_center_px(stage: &Stage, room_idx: usize) -> (i32, i32) {
        let (hx0, hy0, hw, hh) = Self::hull_rect(stage);
        let pad_x = (hw / 10).max(4);
        let inner_x0 = hx0 + pad_x;
        let inner_w = (hw - pad_x * 2).max(16);
        let rw = inner_w / 4;
        let cx = inner_x0 + (room_idx as i32) * rw + rw / 2;
        let cy = hy0 + hh / 2;
        (cx, cy)
    }

    fn hull_rect(stage: &Stage) -> (i32, i32, i32, i32) {
        let hw = ((stage.px_w as f32) * 0.78).round() as i32;
        let hh = ((stage.px_h as f32) * 0.62).round().clamp(18.0, 68.0) as i32;
        let hx0 = stage.px_x0 + (stage.px_w - hw) / 2;
        let hy0 = stage.px_y0 + (stage.px_h - hh) / 2 + 2;
        (hx0, hy0, hw, hh)
    }

    fn spawn_hazard(&mut self, sfx: &mut Sfx) {
        let r_idx = self.rng.range_usize(0, 4);
        let is_fire = self.rng.f32() < 0.54;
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
                    "⚠ ПОЖАР: {} [{}]! Жми [{}] + [Space] для тушения или [X] — сброс O2!",
                    ROOM_NAMES[r_idx],
                    r_idx + 1,
                    r_idx + 1
                );
            } else {
                // Vented room gets a breach instead
                self.rooms[r_idx].breach = (self.rooms[r_idx].breach + sev).min(100.0);
                self.rooms[r_idx].hp = (self.rooms[r_idx].hp - 12.0).max(5.0);
                sfx.play(SfxKind::Crash);
                self.status_ru = format!(
                    "⚠ ПРОБОИНА: {} [{}]! Срочно залатай обшивку [Space]!",
                    ROOM_NAMES[r_idx],
                    r_idx + 1
                );
            }
        } else {
            self.rooms[r_idx].breach = (self.rooms[r_idx].breach + sev).min(100.0);
            self.rooms[r_idx].hp = (self.rooms[r_idx].hp - 12.0).max(5.0);
            let cargo_shield = if self.rooms[3].hp > 50.0 { 0.72 } else { 1.0 };
            self.hull = (self.hull - 5.0 * cargo_shield).max(0.0);
            sfx.play(SfxKind::Crash);
            self.particles.burst(&mut self.rng, cx as f32, cy as f32, 14, 30.0, rgb(148, 224, 250), rgb(64, 118, 178), 0.0);
            self.popups.push(cx as f32, (cy / 2).saturating_sub(2) as f32, "ПРОБОИНА!", self.th.bg, self.th.warn);
            self.status_ru = format!(
                "⚠ МИКРОМЕТЕОРИТ пробил {} [{}]! Отправь техника [{}] и жми [Space]!",
                ROOM_NAMES[r_idx],
                r_idx + 1,
                r_idx + 1
            );
        }
    }

    fn do_repair_action(&mut self, sfx: &mut Sfx) {
        let idx = self.selected;
        // Require crew to be close to selected room, or give immediate dash boost + work
        if (self.crew_pos - idx as f32).abs() > 0.45 {
            self.crew_pos += (idx as f32 - self.crew_pos).signum() * 0.42;
            self.crew_work_anim = 0.25;
            sfx.play(SfxKind::Select);
            self.status_ru = format!("Техник бежит в отсек «{}»...", ROOM_NAMES[idx]);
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
        let reward = ((320 + self.sector * 110) as f32 * cargo_bonus * self.credit_mult) as i64;
        self.credits += reward;
        self.score += reward + 250;
        self.best = self.best.max(self.score);
        self.hull = (self.hull + 22.0).min(self.max_hull);
        for r in &mut self.rooms {
            r.fire = 0.0;
            r.breach = 0.0;
            r.venting = false;
            r.hp = (r.hp + 30.0).min(100.0);
            r.o2 = 100.0;
        }

        // Pick 3 unique upgrades
        let mut pool: Vec<UpgradeChoice> = UPGRADE_POOL.to_vec();
        self.rng.shuffle(&mut pool);
        self.upgrades = [pool[0], pool[1], pool[2]];
        self.upgrade_sel = 0;
        self.phase = Phase::Upgrade;
        sfx.play(SfxKind::Win);
        self.status_ru = format!(
            "ГРУЗ ДОСТАВЛЕН В СЕКТОР {}! +{} кредитов — выбери апгрейд корабля [1-3] + [Space]",
            self.sector, reward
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
            _ => {
                self.credits += 250;
                self.score += 250;
                self.best = self.best.max(self.score);
                self.credit_mult += 0.35;
            }
        }
        self.sector += 1;
        self.progress = 0.0;
        self.hazard_cd = 2.8;
        self.phase = Phase::Playing;
        sfx.play(SfxKind::Confirm);
        self.status_ru = format!(
            "Установлено: {}! Курс на сектор {} — береги отсеки!",
            up.title, self.sector
        );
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

    fn on_key(&mut self, key: Key, sfx: &mut Sfx) {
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
                Key::Space | Key::Enter | Key::Action => {
                    self.do_repair_action(sfx);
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
        self.particles.step(dt);
        self.popups.step(dt);

        // Animate scrolling deep-space stars
        let star_spd = if self.phase == Phase::Playing {
            0.35 + self.ship_speed_factor() * 0.95
        } else {
            0.45
        };
        for s in &mut self.stars {
            s.x -= s.speed * star_spd * dt;
            if s.x < 0.0 {
                s.x += 1.0;
                s.y = self.rng.f32();
            }
        }

        if self.phase != Phase::Playing || self.help_open {
            return;
        }

        self.crew_work_anim = (self.crew_work_anim - dt).max(0.0);

        // Walk crew smoothly along interior catwalk toward selected room
        let target = self.selected as f32;
        let diff = target - self.crew_pos;
        if diff.abs() > 0.02 {
            self.crew_facing_left = diff < 0.0;
            let walk_spd = 2.4 * self.repair_mult.sqrt();
            let step_d = diff.signum() * (walk_spd * dt).min(diff.abs());
            self.crew_pos += step_d;
        }

        // Passive auto-repair by crew when standing inside room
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
                    // Vacuum extinguishes fire rapidly!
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

        // Advance sector flight progress
        let spd = self.ship_speed_factor();
        let sector_dur = 26.0 + (self.sector - 1) as f32 * 4.0;
        self.progress += (spd / sector_dur) * dt;
        self.score += (spd * 12.0 * dt) as i64;
        self.best = self.best.max(self.score);

        // Dynamic hazards
        self.hazard_cd -= dt;
        if self.hazard_cd <= 0.0 {
            self.spawn_hazard(sfx);
            let base_cd = (6.8 - (self.sector as f32 - 1.0) * 0.45).max(3.6);
            self.hazard_cd = self.rng.range_f32(base_cd * 0.85, base_cd * 1.25);
        }

        // Check sector completion!
        if self.progress >= 1.0 {
            self.enter_upgrade_shop(sfx);
            return;
        }

        // Check defeat conditions
        if self.hull <= 0.0 {
            self.phase = Phase::GameOver;
            self.cause_ru = format!("Корпус грузовика развалился в секторе {}!", self.sector);
            self.tip_ru = "Совет: чини пробоины [Space] в первую очередь и держи Трюм [4] целым для щита!".into();
            sfx.play(SfxKind::Crash);
        } else if self.avg_o2() <= 3.0 {
            self.phase = Phase::GameOver;
            self.cause_ru = "Кислород иссяк во всех отсеках корабля!".into();
            self.tip_ru = "Совет: закрывай шлюз [X] сразу после тушения огня и береги О2-Отсек [3]!".into();
            sfx.play(SfxKind::Crash);
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let space_top = lerp_rgb(self.th.bg, rgb(8, 10, 18), 0.78);
        let space_bot = lerp_rgb(self.th.bg, rgb(14, 15, 25), 0.72);
        canvas.clear_grad_v(space_top, space_bot);

        let stage = Stage::compute(canvas.w, canvas.h);

        // Parallax starfield + subtle nebula ribbon
        for s in &self.stars {
            let sx = (s.x * stage.px_w as f32) as i32;
            let sy = stage.px_y0 + (s.y * stage.px_h as f32) as i32;
            let col = lerp_rgb(rgb(64, 78, 112), rgb(236, 232, 214), s.bright);
            canvas.set_px(sx, sy, col);
            if s.speed > 0.18 && sx + 1 < canvas.pw as i32 {
                canvas.set_px(sx + 1, sy, scale_rgb(col, 0.45));
            }
        }

        // Sector travel progress strip cleanly above hull
        let prog_row = stage.top_row;
        let prog_w = ((canvas.w as i32) * 58 / 100).clamp(24, 96);
        let prog_x = (canvas.w as i32 - prog_w) / 2;
        draw_bar_px(
            canvas,
            prog_x,
            (prog_row * 2) as i32 + 1,
            prog_w,
            2,
            self.progress,
            self.th.accent2,
            self.th.gold,
            rgb(26, 30, 42),
        );
        let ship_mark = prog_x + ((prog_w - 1) as f32 * self.progress.clamp(0.0, 1.0)) as i32;
        canvas.put_char(ship_mark.max(0) as usize, prog_row, '▸', self.th.gold, None, true);
        let dest_lbl = format!(" СТАНЦИЯ {} ({:>2.0}%)", self.sector, self.progress * 100.0);
        canvas.put_text(
            (prog_x + prog_w + 1).min(canvas.w as i32 - 1) as usize,
            prog_row,
            &dest_lbl,
            self.th.text,
            None,
            true,
        );

        // === MASSIVE CUTAWAY SPACESHIP HULL (X+Y SCALED) ===
        let (hx0, hy0, hw, hh) = Self::hull_rect(&stage);
        let hull_outer = rgb(82, 74, 68);
        let hull_plate = rgb(58, 52, 50);
        let hull_dark = rgb(30, 28, 32);
        let hull_hi = rgb(124, 110, 96);

        // Twin plasma thruster plumes on left!
        let thrust_len = ((hw as f32 * 0.11) * (0.35 + self.ship_speed_factor())).round() as i32;
        let flick = ((self.t * 22.0).sin() * 2.0) as i32;
        for &ty_frac in &[0.28f32, 0.72f32] {
            let ty = hy0 + (hh as f32 * ty_frac) as i32;
            let noz_h = (hh / 6).clamp(3, 9);
            // Thruster bell
            canvas.fill_rect_px(hx0 - 4, ty - noz_h / 2, 5, noz_h, rgb(66, 62, 64));
            canvas.stroke_rect_px(hx0 - 4, ty - noz_h / 2, 5, noz_h, hull_hi);
            // Layered plasma flame
            let fl = (thrust_len + flick).max(4);
            let outer_h = (noz_h - 1).max(2);
            canvas.fill_rect_px(hx0 - 4 - fl, ty - outer_h / 2, fl, outer_h, rgb(74, 152, 224));
            canvas.fill_rect_px(hx0 - 4 - fl * 2 / 3, ty - (outer_h / 2).max(1) / 2, fl * 2 / 3, (outer_h / 2).max(1), rgb(228, 240, 252));
        }

        // Sloped armored prow on right!
        let prow_w = (hw / 9).clamp(6, 22);
        for dx in 0..prow_w {
            let frac = dx as f32 / prow_w.max(1) as f32;
            let inset = (frac * (hh as f32 * 0.34)) as i32;
            let y_top = hy0 + inset;
            let h_col = (hh - inset * 2).max(4);
            let col = lerp_rgb(hull_outer, hull_plate, frac);
            canvas.fill_rect_px(hx0 + hw + dx, y_top, 1, h_col, col);
            canvas.set_px(hx0 + hw + dx, y_top, hull_hi);
            canvas.set_px(hx0 + hw + dx, y_top + h_col - 1, hull_dark);
        }
        // Cockpit glass viewport on prow
        let glass_w = (prow_w / 2).max(3);
        let glass_h = (hh / 5).clamp(3, 10);
        canvas.fill_rect_px(
            hx0 + hw + 2,
            hy0 + hh / 2 - glass_h / 2,
            glass_w,
            glass_h,
            rgb(110, 198, 226),
        );

        // Dorsal antenna mast on top of hull
        let ant_x = hx0 + hw * 3 / 4;
        canvas.fill_rect_px(ant_x, hy0 - 4, 2, 4, hull_hi);
        let blink = if ((self.t * 2.5) as i32) % 2 == 0 { self.th.good } else { self.th.warn };
        canvas.set_px(ant_x, hy0 - 5, blink);

        // Main armored rectangular hull frame
        canvas.fill_rect_px(hx0, hy0, hw, hh, hull_plate);
        canvas.stroke_rect_px(hx0, hy0, hw, hh, hull_hi);
        canvas.stroke_rect_px(hx0 + 1, hy0 + 1, hw - 2, hh - 2, hull_dark);

        // Hull integrity stripe along dorsal spine
        draw_bar_px(
            canvas,
            hx0 + 4,
            hy0 + 2,
            hw - 8,
            2,
            self.hull / self.max_hull.max(1.0),
            self.th.bad,
            self.th.good,
            rgb(26, 22, 24),
        );

        // Interior cutaway cavity & 4 big interactive rooms!
        let pad_x = (hw / 16).clamp(3, 10);
        let pad_top = (hh / 6).clamp(5, 9);
        let pad_bot = (hh / 8).clamp(3, 7);
        let inner_x0 = hx0 + pad_x;
        let inner_y0 = hy0 + pad_top;
        let inner_w = (hw - pad_x * 2).max(20);
        let inner_h = (hh - pad_top - pad_bot).max(10);
        let rw = inner_w / 4;

        for i in 0..4 {
            let rx = inner_x0 + (i as i32) * rw + 1;
            let rwidth = (rw - 2).max(4);
            let rm = self.rooms[i];
            let sel = i == self.selected;

            // Room floor/wall background tinted gently by O2 and fire warmth
            let o2_tint = lerp_rgb(rgb(22, 24, 38), rgb(34, 42, 52), rm.o2 / 100.0);
            let room_bg = if rm.fire > 5.0 {
                lerp_rgb(o2_tint, rgb(92, 44, 24), (rm.fire / 130.0).clamp(0.0, 0.7))
            } else {
                o2_tint
            };
            canvas.fill_rect_px(rx, inner_y0, rwidth, inner_h, room_bg);

            // Interior machinery pixel-art unique per room!
            let mx = rx + rwidth / 2;
            let my = inner_y0 + inner_h / 2;
            let mw = (rwidth / 3).clamp(3, 14);
            let mh = (inner_h / 3).clamp(3, 12);
            match i {
                0 => {
                    // Двигатель: horizontal pistons + glowing manifold
                    canvas.fill_rect_px(mx - mw / 2, my - mh / 2, mw, mh, rgb(76, 86, 102));
                    let pist = ((self.t * 8.0).sin() * 2.0) as i32;
                    canvas.fill_rect_px(mx - mw / 2 + 1, my - 1 + pist / 2, mw - 2, 2, rgb(232, 166, 78));
                }
                1 => {
                    // Реактор: pulsing fusion core!
                    let pulse = 0.7 + 0.3 * (self.t * 4.0).sin();
                    let rad = (mw.min(mh) / 2).max(2);
                    canvas.fill_circle_px(mx, my, rad, scale_rgb(rgb(238, 186, 76), pulse));
                    canvas.stroke_circle_px(mx, my, rad + 1, rgb(120, 206, 232));
                }
                2 => {
                    // О2-Отсек: twin cyan oxygen cylinders + scrubber
                    let tw = (mw / 3).max(2);
                    canvas.fill_rect_px(mx - tw - 1, my - mh / 2, tw, mh, rgb(76, 174, 212));
                    canvas.fill_rect_px(mx + 1, my - mh / 2, tw, mh, rgb(92, 198, 224));
                    canvas.fill_rect_px(mx - tw - 1, my - 1, tw * 2 + 2, 1, rgb(202, 228, 240));
                }
                _ => {
                    // Трюм: stacked industrial cargo crates
                    canvas.fill_rect_px(mx - mw / 2, my, mw / 2, mh / 2, rgb(164, 122, 68));
                    canvas.fill_rect_px(mx + 1, my - 1, mw / 2, mh / 2 + 1, rgb(192, 146, 82));
                    canvas.stroke_rect_px(mx - mw / 2, my, mw / 2, mh / 2, rgb(92, 66, 36));
                }
            }

            // Catwalk deck floor line
            let floor_y = inner_y0 + inner_h - 3;
            canvas.fill_rect_px(rx + 1, floor_y, rwidth - 2, 2, rgb(68, 72, 82));

            // Hull breach visual: jagged dark crack venting starlight streaks!
            if rm.breach > 1.0 {
                let bx = rx + rwidth - (rwidth / 4).max(3);
                let by = inner_y0 + 3;
                let crack_h = ((rm.breach / 100.0) * (inner_h as f32 * 0.45)).round().max(3.0) as i32;
                canvas.thick_line_px(bx, by, bx - 3, by + crack_h, 2, rgb(10, 12, 20));
                canvas.line_px(bx + 1, by, bx - 2, by + crack_h, rgb(138, 218, 248));
                // Venting air streaks
                for k in 0..3 {
                    let phase = ((self.t * 14.0 + k as f32 * 2.7) as i32) % 8;
                    canvas.set_px(bx + phase, by - phase / 2 - k, rgb(188, 236, 255));
                }
            }

            // Roaring pixel-art flames when on fire!
            if rm.fire > 1.0 {
                let flame_cnt = ((rwidth / 6).clamp(2, 6)) as i32;
                let max_fh = ((rm.fire / 100.0) * (inner_h as f32 * 0.58)).round().max(3.0) as i32;
                for f in 0..flame_cnt {
                    let fx = rx + 3 + f * ((rwidth - 6) / flame_cnt.max(1));
                    let sway = ((self.t * 11.0 + f as f32 * 1.9).sin() * 2.0) as i32;
                    let fh = (max_fh + ((self.t * 15.0 + f as f32 * 2.3).cos() * 2.0) as i32).max(2);
                    for dy in 0..fh {
                        let frac = dy as f32 / fh.max(1) as f32;
                        let col = if frac < 0.35 {
                            rgb(252, 224, 124)
                        } else if frac < 0.72 {
                            rgb(238, 146, 56)
                        } else {
                            rgb(206, 68, 56)
                        };
                        let w_sl = ((1.0 - frac) * 4.0).round().max(1.0) as i32;
                        canvas.fill_rect_px(fx + sway / 2 - w_sl / 2, floor_y - 1 - dy, w_sl, 1, col);
                    }
                }
            }

            // Crisp room border (golden highlight on selected compartment!)
            let bdr = if sel {
                self.th.gold
            } else if rm.fire > 20.0 || rm.breach > 20.0 {
                self.th.bad
            } else {
                rgb(94, 98, 112)
            };
            canvas.stroke_rect_px(rx, inner_y0, rwidth, inner_h, bdr);
            if sel {
                canvas.stroke_rect_px(rx - 1, inner_y0 - 1, rwidth + 2, inner_h + 2, self.th.accent);
            }

            // Room header label + key badge `[1]`..`[4]`
            let hdr_row = (inner_y0 / 2) as usize;
            let hdr = format!("[{}] {}", i + 1, ROOM_NAMES[i]);
            canvas.put_text_centered(
                rx.max(0) as usize,
                rwidth.max(1) as usize,
                hdr_row,
                &hdr,
                if sel { self.th.gold } else { self.th.text },
                Some(room_bg),
                sel,
            );

            // Status tags & O2/HP pixel bars at bottom of room
            let bar_w = (rwidth - 4).max(4);
            let bar_x = rx + 2;
            let o2_col = if rm.o2 < 25.0 { self.th.bad } else { self.th.accent2 };
            let hp_col = if rm.hp < 35.0 { self.th.bad } else { self.th.good };
            draw_bar_px(canvas, bar_x, inner_y0 + inner_h - 6, bar_w, 1, rm.hp / 100.0, hp_col, hp_col, rgb(22, 26, 34));
            draw_bar_px(canvas, bar_x, inner_y0 + inner_h - 4, bar_w, 1, rm.o2 / 100.0, o2_col, o2_col, rgb(22, 26, 34));

            let info_row = ((inner_y0 + inner_h + 1) / 2).min(stage.bot_row as i32 - 1) as usize;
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
                rx.max(0) as usize,
                rwidth.max(1) as usize,
                info_row,
                &badge,
                bcol,
                None,
                rm.fire > 1.0 || rm.breach > 1.0,
            );
        }

        // Animated Engineer Crew Sprite walking along interior catwalk!
        let crew_x = inner_x0 + ((self.crew_pos + 0.5) * rw as f32).round() as i32;
        let crew_y = inner_y0 + inner_h - 8;
        let crew_scale = (inner_h as f32 / 22.0).clamp(0.75, 1.8);
        let moving = (self.crew_pos - self.selected as f32).abs() > 0.05;
        let sprite = if moving && ((self.t * 10.0) as i32 % 2 == 0) {
            CREW_WALK
        } else {
            CREW_IDLE
        };
        let crew_pal: &[(char, Rgb)] = &[
            ('C', rgb(118, 214, 236)),
            ('W', rgb(246, 248, 252)),
            ('O', rgb(236, 152, 68)),
            ('Y', rgb(248, 214, 108)),
            ('G', rgb(112, 122, 138)),
        ];
        blit_sprite_centered(
            canvas,
            sprite,
            crew_pal,
            crew_x,
            crew_y,
            crew_scale,
            crew_scale,
            self.crew_facing_left,
            Some(OUTLINE_DARK),
            if self.crew_work_anim > 0.22 { Some(self.th.gold) } else { None },
        );

        self.particles.render(canvas);
        self.popups.render(canvas);

        // Top stats + live turn banner + bottom action buttons
        let stats = [
            ("СЕКТОР", format!("{}", self.sector), self.th.accent2),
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
            if self.rooms.iter().any(|r| r.fire > 25.0 || r.breach > 25.0) {
                self.th.bad
            } else {
                self.th.accent
            },
        );

        if self.phase == Phase::Upgrade {
            // Clean 3-card Russian Upgrade Shop modal!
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
                let lines = crate::games::strategy::wrap_text(up.desc, cw.saturating_sub(4));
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
                "Сброс O2 (тушит огонь)"
            };
            let btns = [
                ActionBtn::normal("1-4 / ←→", "Выбрать отсек", self.th.accent2),
                ActionBtn::primary("Space", "Тушить / Чинить", self.th.good),
                ActionBtn::normal("X", vent_lbl, self.th.warn),
                ActionBtn::normal("R", "Заново", self.th.muted),
            ];
            draw_action_buttons(canvas, &self.th, &btns);
        }

        if self.phase == Phase::Start {
            let pulse = 0.5 + 0.5 * (self.t * 4.0).sin();
            draw_here_marker(
                canvas,
                &self.th,
                crew_x.clamp(4, canvas.w as i32 - 4) as usize,
                ((hy0 - 4).max(4) / 2) as usize,
                "ТЕХНИК",
                pulse,
            );
            draw_start_card(
                canvas,
                &self.th,
                "CARGO & RUST",
                "Доставь груз до станции, туши пожары и латай пробоины 4 отсеков!",
                &[
                    ("1-4", self.th.accent2, "Отсеки: Двигатель, Реактор, О2, Трюм"),
                    ("▲", self.th.bad, "Пожары жгут корпус — туши [Space] или вакуумом [X]"),
                    ("★", self.th.gold, "Долети до станции — получи кредиты и апгрейд!"),
                ],
                &[
                    ("1-4 / ←→", "Отправить техника в нужный отсек"),
                    ("Space / Enter", "Интенсивный ремонт, сварка и тушение"),
                    ("X / C", "Открыть/закрыть шлюз сброса O2 (гасит огонь)"),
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
                    "Сектор: {}  ·  Кредиты: {}  ·  Счёт: {}  ·  Рекорд: {}",
                    self.sector,
                    fmt_num(self.credits),
                    fmt_num(self.score),
                    fmt_num(self.best)
                ),
                false,
                Some((crew_x, crew_y)),
                self.t,
            );
        }

        if self.help_open {
            draw_help_card(
                canvas,
                &self.th,
                "ПРАВИЛА: CARGO & RUST",
                &[
                    "• Направляй инженера по 4 отсекам клавишами [1-4] или [← / →].",
                    "• [Space] ускоряет тушение пожаров, заваривание пробоин и ремонт систем.",
                    "• [X] открывает шлюз в отсеке: вакуум мгновенно гасит сильный пожар!",
                    "• Не забудь закрыть шлюз [X] после тушения, чтобы восстановился кислород.",
                    "• Двигатель [1] и Реактор [2] влияют на скорость полёта к торговой станции.",
                    "• После каждого сектора выбирай 1 из 3 улучшений для грузовика!",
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

pub fn create_cargo_rust(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(CargoRustGame::new(w, h))
}
