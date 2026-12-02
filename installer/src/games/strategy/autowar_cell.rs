//! AUTOWAR // CELL — Full-screen calm petri-dish organic cell auto-battler!
//! Scaled animated organic units (Фаланга, Вирус, Митоз, Титан) with membrane breathing pulse,
//! cell division animations, Titan shockwaves, active spore drop, and 3-card Russian mutation draft!

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::sprite::{blit_sprite_centered, ParticlePool, PopupManager, OUTLINE_DARK};
use crate::engine::ui::{
    draw_action_buttons, draw_bar_px, draw_gameover_card, draw_help_card, draw_here_marker,
    draw_start_card, draw_top_stats, draw_turn_banner, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::strategy::{wrap_text, Stage};
use crate::term::Key;

const MAX_WAVES: i32 = 8;
const MAX_TEAM_CELLS: usize = 18;

const PHALANX_SPRITE: &[&str] = &[
    "..SSSS..",
    ".SCCCCS.",
    "SCWWWWCS",
    "SCWNNWCS",
    "SCWWWWCS",
    ".SCCCCS.",
    "..SSSS..",
];

const VIRUS_SPRITE: &[&str] = &[
    "...S...",
    ".S.C.S.",
    "..CCC..",
    "SCCWCCS",
    "..CCC..",
    ".S.C.S.",
    "...S...",
];

const MITOSIS_SPRITE: &[&str] = &[
    "..CCCC..",
    ".CWWWWC.",
    "CWNCNCWC",
    "CWWCCWWC",
    ".CWWWWC.",
    "..CCCC..",
];

const TITAN_SPRITE: &[&str] = &[
    "...SSSS...",
    ".SSCCCCSS.",
    "SCCWWWWCCS",
    "SCWNNNNWCS",
    "SCWNWWNNCS",
    "SCWNNNNWCS",
    "SCCWWWWCCS",
    ".SSCCCCSS.",
    "...SSSS...",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum CellKind {
    Phalanx, // Фаланга (щит)
    Virus,   // Вирус (скорость)
    Mitosis, // Митоз (деление)
    Titan,   // Титан (танк + ударная волна)
}

impl CellKind {
    const ALL: [CellKind; 4] = [
        CellKind::Phalanx,
        CellKind::Virus,
        CellKind::Mitosis,
        CellKind::Titan,
    ];

    fn name(self) -> &'static str {
        match self {
            CellKind::Phalanx => "Фаланга",
            CellKind::Virus => "Вирус",
            CellKind::Mitosis => "Митоз",
            CellKind::Titan => "Титан",
        }
    }

    fn bio_cost(self) -> f32 {
        match self {
            CellKind::Virus => 45.0,
            CellKind::Phalanx => 60.0,
            CellKind::Mitosis => 75.0,
            CellKind::Titan => 95.0,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Start,
    Battle,
    Draft,
    Victory,
    GameOver,
}

#[derive(Clone)]
struct CellUnit {
    kind: CellKind,
    ally: bool,
    nx: f32, // normalized petri dish coords (-0.9..0.9)
    ny: f32,
    vx: f32,
    vy: f32,
    hp: f32,
    max_hp: f32,
    dmg: f32,
    spd: f32,
    rad: f32,
    atk_cd: f32,
    ability_cd: f32,
    div_anim: f32,
    hit_flash: f32,
    pulse_phase: f32,
}

struct Shockwave {
    nx: f32,
    ny: f32,
    r: f32,
    max_r: f32,
    col: Rgb,
}

#[derive(Clone, Copy)]
struct MutationCard {
    id: u8,
    title: &'static str,
    desc: &'static str,
    accent: Rgb,
}

const MUTATIONS: &[MutationCard] = &[
    MutationCard {
        id: 0,
        title: "Хитиновая Фаланга",
        desc: "+2 Фаланги в строй и +25% прочности всех щитов",
        accent: rgb(104, 214, 152),
    },
    MutationCard {
        id: 1,
        title: "Стремительный Рой",
        desc: "+3 Вируса в строй и +22% скорость атаки колонии",
        accent: rgb(110, 208, 236),
    },
    MutationCard {
        id: 2,
        title: "Гипер-Митоз",
        desc: "+2 Митоза в строй, клетки делятся на 30% быстрее",
        accent: rgb(176, 232, 148),
    },
    MutationCard {
        id: 3,
        title: "Пробуждение Титана",
        desc: "+1 Титан с мощной ударной волной (+25% урона)",
        accent: rgb(244, 204, 108),
    },
    MutationCard {
        id: 4,
        title: "Клеточная регенерация",
        desc: "Все союзные клетки восстанавливают +4 HP/сек в бою",
        accent: rgb(118, 224, 198),
    },
    MutationCard {
        id: 5,
        title: "Фермент биомассы",
        desc: "Био-заряд копится на 40% быстрее +1 Фаланга и +1 Вирус",
        accent: rgb(198, 154, 238),
    },
];

struct SporeSpeck {
    nx: f32,
    ny: f32,
    phase: f32,
}

struct AutowarCellGame {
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

    wave: i32,
    roster: [usize; 4], // Base colony counts [Phalanx, Virus, Mitosis, Titan]
    hp_mult: f32,
    dmg_mult: f32,
    mitosis_mult: f32,
    regen_per_s: f32,
    bio_rate: f32,

    bio_charge: f32, // 0..100
    selected_drop: usize,
    units: Vec<CellUnit>,
    waves_fx: Vec<Shockwave>,
    specks: Vec<SporeSpeck>,

    draft_cards: [MutationCard; 3],
    draft_sel: usize,

    particles: ParticlePool,
    popups: PopupManager,
    status_ru: String,
    cause_ru: String,
    tip_ru: String,
}

impl AutowarCellGame {
    fn new(w: usize, h: usize) -> Self {
        let mut rng = Rng::from_time();
        let mut specks = Vec::with_capacity(38);
        for _ in 0..38 {
            let a = rng.range_f32(0.0, std::f32::consts::TAU);
            let r = rng.f32().sqrt() * 0.88;
            specks.push(SporeSpeck {
                nx: a.cos() * r,
                ny: a.sin() * r,
                phase: rng.range_f32(0.0, 6.28),
            });
        }
        let mut g = Self {
            w,
            h,
            th: THEMES[1], // Monte Carlo velvet-emerald default
            rng,
            phase: Phase::Start,
            help_open: false,
            ever_played: false,
            score: 0,
            best: 0,
            t: 0.0,
            wave: 1,
            roster: [2, 3, 1, 0],
            hp_mult: 1.0,
            dmg_mult: 1.0,
            mitosis_mult: 1.0,
            regen_per_s: 0.0,
            bio_rate: 16.0,
            bio_charge: 55.0,
            selected_drop: 1,
            units: Vec::new(),
            waves_fx: Vec::new(),
            specks,
            draft_cards: [MUTATIONS[0], MUTATIONS[1], MUTATIONS[2]],
            draft_sel: 0,
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
            status_ru: "Управляй клеточным роем в чашке Петри! Сброс подкрепления [Space], выбор [1-4].".into(),
            cause_ru: String::new(),
            tip_ru: String::new(),
        };
        g.spawn_wave(1);
        g
    }

    fn restart(&mut self) {
        self.phase = Phase::Battle;
        self.ever_played = true;
        self.score = 0;
        self.wave = 1;
        self.roster = [2, 3, 1, 0];
        self.hp_mult = 1.0;
        self.dmg_mult = 1.0;
        self.mitosis_mult = 1.0;
        self.regen_per_s = 0.0;
        self.bio_rate = 16.0;
        self.bio_charge = 55.0;
        self.selected_drop = 1;
        self.particles.clear();
        self.popups.clear();
        self.spawn_wave(1);
    }

    fn make_unit(&mut self, kind: CellKind, ally: bool, nx: f32, ny: f32, enemy_scale: f32) -> CellUnit {
        let (base_hp, base_dmg, spd, rad, ab_cd) = match kind {
            CellKind::Phalanx => (118.0, 14.0, 0.21, 0.068, 99.0),
            CellKind::Virus => (56.0, 19.0, 0.42, 0.054, 99.0),
            CellKind::Mitosis => (72.0, 11.0, 0.25, 0.060, 4.5),
            CellKind::Titan => (245.0, 29.0, 0.14, 0.092, 2.7),
        };
        let hp = if ally {
            base_hp * self.hp_mult
        } else {
            base_hp * enemy_scale
        };
        let dmg = if ally {
            base_dmg * self.dmg_mult
        } else {
            base_dmg * (0.85 + enemy_scale * 0.22)
        };
        let ability_cd = if ally && kind == CellKind::Mitosis {
            ab_cd / self.mitosis_mult
        } else {
            ab_cd
        };
        CellUnit {
            kind,
            ally,
            nx,
            ny,
            vx: 0.0,
            vy: 0.0,
            hp,
            max_hp: hp,
            dmg,
            spd,
            rad,
            atk_cd: self.rng.range_f32(0.0, 0.35),
            ability_cd,
            div_anim: 0.0,
            hit_flash: 0.0,
            pulse_phase: self.rng.range_f32(0.0, std::f32::consts::TAU),
        }
    }

    fn spawn_wave(&mut self, wave: i32) {
        self.wave = wave;
        self.units.clear();
        self.waves_fx.clear();
        self.bio_charge = self.bio_charge.max(55.0).min(100.0);

        // Spawn player colony on left arc of petri dish
        let kinds = CellKind::ALL;
        let roster = self.roster;
        for (ki, cnt) in roster.into_iter().enumerate() {
            let kind = kinds[ki];
            for _ in 0..cnt {
                if self.units.iter().filter(|u| u.ally).count() >= MAX_TEAM_CELLS {
                    break;
                }
                let x_base = match kind {
                    CellKind::Phalanx | CellKind::Titan => -0.34,
                    CellKind::Virus => -0.52,
                    CellKind::Mitosis => -0.62,
                };
                let nx = (x_base + self.rng.range_f32(-0.14, 0.10)).clamp(-0.78, -0.15);
                let ny = self.rng.range_f32(-0.52, 0.52);
                let u = self.make_unit(kind, true, nx, ny, 1.0);
                self.units.push(u);
            }
        }

        // Spawn enemy pathogen swarm on right arc (escalating nicely across 8 waves)
        let e_scale = 0.85 + (wave - 1) as f32 * 0.14;
        let e_phalanx = 1 + (wave / 2) as usize;
        let e_virus = 2 + wave as usize;
        let e_mitosis = if wave >= 2 { (wave / 3) as usize + 1 } else { 0 };
        let e_titan = if wave >= 4 { ((wave - 2) / 3) as usize } else { 0 };

        let enemy_counts = [
            (CellKind::Phalanx, e_phalanx),
            (CellKind::Virus, e_virus),
            (CellKind::Mitosis, e_mitosis),
            (CellKind::Titan, e_titan),
        ];
        for (kind, cnt) in enemy_counts {
            for _ in 0..cnt {
                if self.units.iter().filter(|u| !u.ally).count() >= MAX_TEAM_CELLS {
                    break;
                }
                let x_base = match kind {
                    CellKind::Phalanx | CellKind::Titan => 0.34,
                    CellKind::Virus => 0.52,
                    CellKind::Mitosis => 0.62,
                };
                let nx = (x_base + self.rng.range_f32(-0.10, 0.14)).clamp(0.15, 0.78);
                let ny = self.rng.range_f32(-0.52, 0.52);
                let u = self.make_unit(kind, false, nx, ny, e_scale);
                self.units.push(u);
            }
        }

        self.status_ru = format!(
            "Волна {}/{}: выбери клетку [1-4 / ←→] и жми [Space] при готовности Био-заряда!",
            wave, MAX_WAVES
        );
    }

    fn dish_geometry(stage: &Stage) -> (i32, i32, i32, i32) {
        let cx = stage.px_x0 + stage.px_w / 2;
        let cy = stage.px_y0 + stage.px_h / 2;
        let rx = ((stage.px_w as f32) * 0.43).round().clamp(28.0, 114.0) as i32;
        let ry = ((stage.px_h as f32) * 0.44).round().clamp(13.0, 52.0) as i32;
        (cx, cy, rx, ry)
    }

    fn norm_to_px(stage: &Stage, nx: f32, ny: f32) -> (i32, i32) {
        let (cx, cy, rx, ry) = Self::dish_geometry(stage);
        (
            cx + (nx * rx as f32).round() as i32,
            cy + (ny * ry as f32).round() as i32,
        )
    }

    fn drop_reinforcement(&mut self, sfx: &mut Sfx) {
        let kind = CellKind::ALL[self.selected_drop.min(3)];
        let cost = kind.bio_cost();
        if self.bio_charge < cost {
            sfx.play(SfxKind::Hit);
            self.status_ru = format!(
                "Нужно {:.0}% биомассы для клетки «{}» (сейчас {:.0}%)!",
                cost, kind.name(), self.bio_charge
            );
            return;
        }
        let ally_cnt = self.units.iter().filter(|u| u.ally).count();
        if ally_cnt >= MAX_TEAM_CELLS {
            sfx.play(SfxKind::Hit);
            self.status_ru = "Чашка переполнена союзниками — дождись освобождения места!".into();
            return;
        }
        self.bio_charge = (self.bio_charge - cost).max(0.0);
        let nx = self.rng.range_f32(-0.56, -0.22);
        let ny = self.rng.range_f32(-0.42, 0.42);
        let u = self.make_unit(kind, true, nx, ny, 1.0);
        self.units.push(u);
        sfx.play(SfxKind::Boost);

        let stage = Stage::compute(self.w, self.h);
        let (px, py) = Self::norm_to_px(&stage, nx, ny);
        self.particles.burst(&mut self.rng, px as f32, py as f32, 14, 24.0, self.th.good, self.th.accent2, 0.0);
        self.popups.push(
            px as f32,
            (py / 2).saturating_sub(1) as f32,
            format!("+{}", kind.name()),
            self.th.bg,
            self.th.good,
        );
        self.status_ru = format!("Высадка подкрепления: {} вступает в бой!", kind.name());
    }

    fn open_mutation_draft(&mut self, sfx: &mut Sfx) {
        let wave_bonus = 240 + self.wave as i64 * 90;
        self.score += wave_bonus;
        self.best = self.best.max(self.score);
        sfx.play(SfxKind::Win);

        if self.wave >= MAX_WAVES {
            self.score += 750;
            self.best = self.best.max(self.score);
            self.phase = Phase::Victory;
            self.cause_ru = "Твой штамм победил все 8 волн патогенов и захватил чашку Петри!".into();
            self.tip_ru = "Эволюционное превосходство! Нажми [Space], чтобы собрать новый билд мутаций.".into();
            return;
        }

        let mut pool: Vec<MutationCard> = MUTATIONS.to_vec();
        self.rng.shuffle(&mut pool);
        self.draft_cards = [pool[0], pool[1], pool[2]];
        self.draft_sel = 0;
        self.phase = Phase::Draft;
        self.status_ru = format!(
            "ВОЛНА {} ПРОЙДЕНА! +{} очков — выбери мутацию [1-3 / ←→] + [Space]!",
            self.wave, wave_bonus
        );
    }

    fn apply_mutation(&mut self, idx: usize, sfx: &mut Sfx) {
        let m = self.draft_cards[idx.min(2)];
        match m.id {
            0 => {
                self.roster[0] += 2;
                self.hp_mult += 0.25;
            }
            1 => {
                self.roster[1] += 3;
                self.dmg_mult += 0.22;
            }
            2 => {
                self.roster[2] += 2;
                self.mitosis_mult += 0.30;
            }
            3 => {
                self.roster[3] += 1;
                self.dmg_mult += 0.25;
            }
            4 => {
                self.regen_per_s += 4.0;
                self.roster[0] += 1;
            }
            _ => {
                self.bio_rate *= 1.40;
                self.roster[0] += 1;
                self.roster[1] += 1;
            }
        }
        sfx.play(SfxKind::Confirm);
        let next_w = self.wave + 1;
        self.phase = Phase::Battle;
        self.spawn_wave(next_w);
    }
}

impl Game for AutowarCellGame {
    fn title(&self) -> &str {
        "AUTOWAR // CELL"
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
                    self.phase = Phase::Battle;
                    self.ever_played = true;
                    sfx.play(SfxKind::Confirm);
                }
            }
            Phase::GameOver | Phase::Victory => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.restart();
                    sfx.play(SfxKind::Confirm);
                }
            }
            Phase::Draft => match key {
                Key::Left | Key::Up => {
                    self.draft_sel = (self.draft_sel + 2) % 3;
                    sfx.play(SfxKind::Select);
                }
                Key::Right | Key::Down => {
                    self.draft_sel = (self.draft_sel + 1) % 3;
                    sfx.play(SfxKind::Select);
                }
                Key::Digit(d) if (1..=3).contains(&d) => {
                    self.draft_sel = (d - 1) as usize;
                    sfx.play(SfxKind::Select);
                }
                Key::Space | Key::Enter => {
                    self.apply_mutation(self.draft_sel, sfx);
                }
                _ => {}
            },
            Phase::Battle => match key {
                Key::Left => {
                    self.selected_drop = (self.selected_drop + 3) % 4;
                    sfx.play(SfxKind::Select);
                }
                Key::Right => {
                    self.selected_drop = (self.selected_drop + 1) % 4;
                    sfx.play(SfxKind::Select);
                }
                Key::Digit(d) if (1..=4).contains(&d) => {
                    self.selected_drop = (d - 1) as usize;
                    sfx.play(SfxKind::Select);
                }
                Key::Space | Key::Enter | Key::Action => {
                    self.drop_reinforcement(sfx);
                }
                _ => {}
            },
        }
    }

    fn step(&mut self, dt: f32, sfx: &mut Sfx) {
        self.t += dt;
        self.particles.step(dt);
        self.popups.step(dt);
        self.waves_fx.retain_mut(|sw| {
            sw.r += dt * 0.55;
            sw.r < sw.max_r
        });

        if self.phase != Phase::Battle || self.help_open {
            return;
        }

        // Recharge bio-energy smoothly
        self.bio_charge = (self.bio_charge + self.bio_rate * dt).min(100.0);

        let n = self.units.len();
        let mut dmg_events: Vec<(usize, f32, f32, f32)> = Vec::new();
        let mut spawns: Vec<CellUnit> = Vec::new();
        let stage = Stage::compute(self.w, self.h);

        let ally_count = self.units.iter().filter(|u| u.ally).count();
        let enemy_count = n - ally_count;

        for i in 0..n {
            let u = &self.units[i];
            let my_ally = u.ally;
            let my_x = u.nx;
            let my_y = u.ny;
            let my_rad = u.rad;
            let my_spd = u.spd;
            let my_kind = u.kind;
            let my_dmg = u.dmg;

            // Find nearest opposing cell
            let mut best_j = None;
            let mut best_d2 = f32::MAX;
            let mut sep_x = 0.0f32;
            let mut sep_y = 0.0f32;

            for j in 0..n {
                if i == j {
                    continue;
                }
                let o = &self.units[j];
                let dx = o.nx - my_x;
                let dy = o.ny - my_y;
                let d2 = dx * dx + dy * dy;
                // Soft crowding repulsion so cells form clean readable organic swarms!
                let min_d = my_rad + o.rad;
                if d2 < min_d * min_d && d2 > 0.0001 {
                    let d = d2.sqrt();
                    let push = (min_d - d) / min_d;
                    sep_x -= (dx / d) * push * 0.9;
                    sep_y -= (dy / d) * push * 0.9;
                }
                if o.ally != my_ally && d2 < best_d2 {
                    best_d2 = d2;
                    best_j = Some(j);
                }
            }

            let mut steer_x = sep_x;
            let mut steer_y = sep_y;
            let mut did_attack = false;

            if let Some(tj) = best_j {
                let target = &self.units[tj];
                let dx = target.nx - my_x;
                let dy = target.ny - my_y;
                let dist = (dx * dx + dy * dy).sqrt().max(0.001);
                let reach = my_rad + target.rad + 0.025;
                if dist <= reach {
                    if self.units[i].atk_cd <= 0.0 {
                        let dmg_mult = if target.kind == CellKind::Phalanx { 0.75 } else { 1.0 };
                        dmg_events.push((tj, my_dmg * dmg_mult, dx / dist, dy / dist));
                        // Phalanx shield reflects small thorns damage
                        if target.kind == CellKind::Phalanx {
                            dmg_events.push((i, 4.0, -dx / dist, -dy / dist));
                        }
                        did_attack = true;
                    }
                } else {
                    steer_x += (dx / dist) * my_spd;
                    steer_y += (dy / dist) * my_spd;
                }
            }

            let u_mut = &mut self.units[i];
            if my_ally && self.regen_per_s > 0.0 {
                u_mut.hp = (u_mut.hp + self.regen_per_s * dt).min(u_mut.max_hp);
            }
            u_mut.hit_flash = (u_mut.hit_flash - dt).max(0.0);
            u_mut.div_anim = (u_mut.div_anim - dt).max(0.0);
            u_mut.atk_cd = (u_mut.atk_cd - dt).max(0.0);
            if did_attack {
                u_mut.atk_cd = match my_kind {
                    CellKind::Virus => 0.48,
                    CellKind::Titan => 1.05,
                    _ => 0.72,
                };
            }

            // Mitosis cell division animation & cloning!
            if my_kind == CellKind::Mitosis {
                u_mut.ability_cd -= dt;
                if u_mut.ability_cd <= 0.55 && u_mut.div_anim <= 0.0 {
                    u_mut.div_anim = 0.55;
                }
                if u_mut.ability_cd <= 0.0 {
                    let team_cnt = if my_ally { ally_count } else { enemy_count };
                    u_mut.ability_cd = if my_ally { 4.6 / self.mitosis_mult } else { 5.2 };
                    if team_cnt + spawns.len() < MAX_TEAM_CELLS {
                        let ox = my_x + self.rng.range_f32(-0.07, 0.07);
                        let oy = my_y + self.rng.range_f32(-0.07, 0.07);
                        let mut child = self.make_unit(CellKind::Mitosis, my_ally, ox, oy, 0.85 + (self.wave - 1) as f32 * 0.12);
                        child.hp = child.max_hp * 0.85;
                        spawns.push(child);
                        let (px, py) = Self::norm_to_px(&stage, my_x, my_y);
                        let col = if my_ally { rgb(146, 238, 178) } else { rgb(228, 126, 178) };
                        self.particles.burst(&mut self.rng, px as f32, py as f32, 8, 18.0, col, self.th.text, 0.0);
                    }
                }
            } else if my_kind == CellKind::Titan {
                // Titan AoE shockwave pulse!
                u_mut.ability_cd -= dt;
                if u_mut.ability_cd <= 0.0 && best_d2 < 0.25 * 0.25 {
                    u_mut.ability_cd = 2.8;
                    let col = if my_ally { self.th.gold } else { self.th.bad };
                    self.waves_fx.push(Shockwave {
                        nx: my_x,
                        ny: my_y,
                        r: 0.04,
                        max_r: 0.28,
                        col,
                    });
                    for j in 0..n {
                        if self.units[j].ally != my_ally {
                            let d = (self.units[j].nx - my_x).hypot(self.units[j].ny - my_y);
                            if d < 0.26 {
                                dmg_events.push((j, my_dmg * 0.65, (self.units[j].nx - my_x) / d.max(0.01), (self.units[j].ny - my_y) / d.max(0.01)));
                            }
                        }
                    }
                    sfx.play(SfxKind::Hit);
                }
            }

            let u_mut = &mut self.units[i];
            u_mut.vx += (steer_x - u_mut.vx) * (dt * 6.0).min(1.0);
            u_mut.vy += (steer_y - u_mut.vy) * (dt * 6.0).min(1.0);
            u_mut.nx += u_mut.vx * dt;
            u_mut.ny += u_mut.vy * dt;

            // Keep smoothly inside elliptical petri dish boundary
            let r = u_mut.nx.hypot(u_mut.ny);
            if r > 0.86 {
                u_mut.nx = (u_mut.nx / r) * 0.86;
                u_mut.ny = (u_mut.ny / r) * 0.86;
            }
        }

        // Apply combat damage & knockback
        let mut played_hit = false;
        for (idx, dmg, kx, ky) in dmg_events {
            if idx < self.units.len() {
                self.units[idx].hp -= dmg;
                self.units[idx].hit_flash = 0.12;
                self.units[idx].vx += kx * 0.14;
                self.units[idx].vy += ky * 0.14;
                if !played_hit {
                    sfx.play(SfxKind::Chip);
                    played_hit = true;
                }
            }
        }

        // Collect death bursts & score
        let mut i = 0;
        while i < self.units.len() {
            if self.units[i].hp <= 0.0 {
                let dead = self.units.swap_remove(i);
                let (px, py) = Self::norm_to_px(&stage, dead.nx, dead.ny);
                if !dead.ally {
                    let pts = match dead.kind {
                        CellKind::Titan => 110,
                        CellKind::Mitosis => 55,
                        CellKind::Phalanx => 45,
                        CellKind::Virus => 30,
                    };
                    self.score += pts;
                    self.best = self.best.max(self.score);
                    self.bio_charge = (self.bio_charge + 10.0).min(100.0);
                    self.particles.burst(&mut self.rng, px as f32, py as f32, 10, 22.0, self.th.bad, self.th.gold, 0.0);
                } else {
                    self.particles.burst(&mut self.rng, px as f32, py as f32, 8, 18.0, self.th.good, self.th.muted, 0.0);
                }
            } else {
                i += 1;
            }
        }
        self.units.extend(spawns);

        // Check wave victory / defeat
        let allies_left = self.units.iter().filter(|u| u.ally).count();
        let enemies_left = self.units.len() - allies_left;
        if enemies_left == 0 {
            self.open_mutation_draft(sfx);
        } else if allies_left == 0 {
            self.phase = Phase::GameOver;
            self.cause_ru = format!("Патогены поглотили твой штамм на волне {}/{}!", self.wave, MAX_WAVES);
            self.tip_ru = "Совет: сбрасывай Фаланги [1] впереди, а Митоз [3] прикроет тыл делением!".into();
            sfx.play(SfxKind::Crash);
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let lab_bg = lerp_rgb(self.th.bg, rgb(9, 17, 16), 0.72);
        canvas.clear(lab_bg);

        let stage = Stage::compute(canvas.w, canvas.h);
        let (cx, cy, rx, ry) = Self::dish_geometry(&stage);

        // Render calm elliptical Petri Dish (fast squared-distance loop — zero sqrt!)
        let inv_rx2 = 1.0 / (rx.max(1) as f32 * rx.max(1) as f32);
        let inv_ry2 = 1.0 / (ry.max(1) as f32 * ry.max(1) as f32);
        let agar_center = lerp_rgb(self.th.bg2, rgb(22, 46, 40), 0.68);
        let agar_edge = lerp_rgb(self.th.bg, rgb(12, 26, 24), 0.78);
        let glass_rim = rgb(104, 152, 156);
        let glass_hi = rgb(176, 222, 226);

        let y0 = (cy - ry - 2).max(stage.px_y0).max(0);
        let y1 = (cy + ry + 2).min(stage.px_y0 + stage.px_h - 1).min(canvas.ph as i32 - 1);
        let x0 = (cx - rx - 2).max(0);
        let x1 = (cx + rx + 2).min(canvas.pw as i32 - 1);

        for py in y0..=y1 {
            let dy = (py - cy) as f32;
            let dy2 = dy * dy * inv_ry2;
            let off = py as usize * canvas.pw;
            for px in x0..=x1 {
                let dx = (px - cx) as f32;
                let d2 = dx * dx * inv_rx2 + dy2;
                if d2 > 1.08 {
                    continue;
                }
                let col = if d2 > 0.99 {
                    if dx < 0.0 && dy < 0.0 { glass_hi } else { glass_rim }
                } else if d2 > 0.94 {
                    rgb(28, 54, 52)
                } else {
                    let mut c = lerp_rgb(agar_center, agar_edge, d2);
                    // Subtle microscope hairline crosshair
                    if px == cx || py == cy {
                        c = lerp_rgb(c, glass_rim, 0.16);
                    }
                    c
                };
                canvas.pixels[off + px as usize] = col;
            }
        }

        // Gentle floating microscopic agar bubbles
        for sp in &self.specks {
            let bx = cx + ((sp.nx + (self.t * 0.35 + sp.phase).sin() * 0.015) * rx as f32) as i32;
            let by = cy + ((sp.ny + (self.t * 0.28 + sp.phase).cos() * 0.015) * ry as f32) as i32;
            canvas.set_px(bx, by, rgb(52, 92, 84));
        }

        // Render Titan shockwave rings
        for sw in &self.waves_fx {
            let (sx, sy) = Self::norm_to_px(&stage, sw.nx, sw.ny);
            let rr = (sw.r * ry as f32).round().max(2.0) as i32;
            canvas.stroke_circle_px(sx, sy, rr, sw.col);
        }

        // Render scaled animated organic cell units!
        let base_scale = (ry as f32 / 26.0).clamp(0.70, 1.95);
        for u in &self.units {
            let (ux, uy) = Self::norm_to_px(&stage, u.nx, u.ny);
            let breath = 1.0 + 0.08 * (self.t * 4.4 + u.pulse_phase).sin();
            let mut sx = base_scale * breath;
            let mut sy = base_scale * breath;
            if u.div_anim > 0.0 {
                // Organic Mitosis pinch/stretch division animation!
                let stretch = (u.div_anim / 0.55).clamp(0.0, 1.0);
                sx *= 1.0 + 0.42 * stretch;
                sy *= 1.0 - 0.22 * stretch;
            }
            let (sprite, pal): (&[&str], &[(char, Rgb)]) = match (u.kind, u.ally) {
                (CellKind::Phalanx, true) => (
                    PHALANX_SPRITE,
                    &[
                        ('S', rgb(104, 218, 162)),
                        ('C', rgb(56, 152, 114)),
                        ('W', rgb(198, 246, 222)),
                        ('N', rgb(246, 214, 112)),
                    ],
                ),
                (CellKind::Phalanx, false) => (
                    PHALANX_SPRITE,
                    &[
                        ('S', rgb(228, 102, 112)),
                        ('C', rgb(156, 52, 66)),
                        ('W', rgb(248, 198, 202)),
                        ('N', rgb(246, 184, 92)),
                    ],
                ),
                (CellKind::Virus, true) => (
                    VIRUS_SPRITE,
                    &[
                        ('S', rgb(118, 224, 246)),
                        ('C', rgb(62, 166, 202)),
                        ('W', rgb(242, 248, 252)),
                    ],
                ),
                (CellKind::Virus, false) => (
                    VIRUS_SPRITE,
                    &[
                        ('S', rgb(236, 128, 92)),
                        ('C', rgb(186, 68, 76)),
                        ('W', rgb(252, 226, 178)),
                    ],
                ),
                (CellKind::Mitosis, true) => (
                    MITOSIS_SPRITE,
                    &[
                        ('C', rgb(156, 232, 152)),
                        ('W', rgb(224, 250, 220)),
                        ('N', rgb(72, 178, 122)),
                    ],
                ),
                (CellKind::Mitosis, false) => (
                    MITOSIS_SPRITE,
                    &[
                        ('C', rgb(206, 124, 228)),
                        ('W', rgb(244, 212, 252)),
                        ('N', rgb(138, 62, 168)),
                    ],
                ),
                (CellKind::Titan, true) => (
                    TITAN_SPRITE,
                    &[
                        ('S', rgb(244, 204, 104)),
                        ('C', rgb(72, 176, 136)),
                        ('W', rgb(238, 246, 224)),
                        ('N', rgb(246, 216, 118)),
                    ],
                ),
                (CellKind::Titan, false) => (
                    TITAN_SPRITE,
                    &[
                        ('S', rgb(236, 92, 108)),
                        ('C', rgb(136, 42, 66)),
                        ('W', rgb(250, 198, 196)),
                        ('N', rgb(244, 156, 86)),
                    ],
                ),
            };
            blit_sprite_centered(
                canvas,
                sprite,
                pal,
                ux,
                uy,
                sx,
                sy,
                false,
                Some(OUTLINE_DARK),
                if u.hit_flash > 0.0 { Some(rgb(252, 248, 236)) } else { None },
            );

            // Crisp miniature HP bar above damaged cells
            if u.hp < u.max_hp * 0.98 {
                let bw = (7.0 * base_scale).round() as i32;
                let hp_col = if u.ally { self.th.good } else { self.th.bad };
                draw_bar_px(
                    canvas,
                    ux - bw / 2,
                    uy - (4.5 * base_scale) as i32 - 2,
                    bw,
                    1,
                    u.hp / u.max_hp.max(1.0),
                    hp_col,
                    hp_col,
                    rgb(16, 20, 24),
                );
            }
        }

        // Clean compact Spore Drop selector bar in top-left of stage
        let bio_w = (canvas.w as i32 / 5).clamp(16, 36);
        let sel_kind = CellKind::ALL[self.selected_drop.min(3)];
        let ready = self.bio_charge >= sel_kind.bio_cost();
        draw_bar_px(
            canvas,
            2,
            stage.px_y0 + 1,
            bio_w,
            2,
            self.bio_charge / 100.0,
            if ready { self.th.good } else { self.th.accent2 },
            self.th.gold,
            rgb(18, 28, 26),
        );
        canvas.put_text(
            (bio_w + 4) as usize,
            stage.top_row,
            &format!(
                "БИО {:>3.0}% · [{}] {} ({:.0}%)",
                self.bio_charge,
                self.selected_drop + 1,
                sel_kind.name(),
                sel_kind.bio_cost()
            ),
            if ready { self.th.gold } else { self.th.text },
            None,
            ready,
        );

        self.particles.render(canvas);
        self.popups.render(canvas);

        // Top stats + live banner
        let allies = self.units.iter().filter(|u| u.ally).count();
        let enemies = self.units.len() - allies;
        let stats = [
            ("ВОЛНА", format!("{}/{}", self.wave, MAX_WAVES), self.th.accent2),
            ("СВОИ", format!("{}", allies), self.th.good),
            ("ВРАГИ", format!("{}", enemies), self.th.bad),
            ("СЧЁТ", fmt_num(self.score), self.th.gold),
        ];
        draw_top_stats(canvas, &self.th, "AUTOWAR // CELL", &stats, None);
        draw_turn_banner(
            canvas,
            &self.th,
            1,
            &self.status_ru,
            if ready && self.phase == Phase::Battle { self.th.good } else { self.th.accent },
        );

        if self.phase == Phase::Draft {
            // Clean 3-card Russian Mutation Draft Modal!
            let mw = canvas.w.saturating_sub(8).clamp(54, 110);
            let mh = 13usize.min(canvas.h.saturating_sub(6));
            let x0 = (canvas.w.saturating_sub(mw)) / 2;
            let y0 = ((canvas.h.saturating_sub(mh)) / 2).max(2);
            let bg = lerp_rgb(self.th.bg, self.th.panel, 0.95);
            canvas.draw_panel(
                x0,
                y0,
                mw,
                mh,
                bg,
                self.th.good,
                Some(("МУТАЦИЯ КОЛОНИИ · ВЫБЕРИ ЭВОЛЮЦИЮ", self.th.gold)),
                true,
            );

            let gap = 2usize;
            let inner = mw.saturating_sub(6);
            let cw = ((inner.saturating_sub(gap * 2)) / 3).max(14);
            let ch = mh.saturating_sub(5).max(5);
            for (i, m) in self.draft_cards.iter().enumerate() {
                let cx_c = x0 + 3 + i * (cw + gap);
                let cy_c = y0 + 2;
                let active = i == self.draft_sel;
                let cbg = if active { lerp_rgb(self.th.panel, m.accent, 0.18) } else { self.th.bg2 };
                if active {
                    canvas.draw_focus_panel(cx_c, cy_c, cw, ch, cbg, m.accent);
                } else {
                    canvas.draw_panel(cx_c, cy_c, cw, ch, cbg, self.th.border, None, false);
                }
                canvas.put_pill(cx_c + 2, cy_c + 1, &format!("{}", i + 1), self.th.bg, m.accent, true);
                canvas.put_text_clipped(cx_c + 6, cy_c + 1, cw.saturating_sub(8), m.title, self.th.text, Some(cbg), true);
                let lines = wrap_text(m.desc, cw.saturating_sub(4));
                for (li, line) in lines.iter().take(ch.saturating_sub(3)).enumerate() {
                    canvas.put_text_clipped(cx_c + 2, cy_c + 3 + li, cw.saturating_sub(4), line, self.th.muted, Some(cbg), false);
                }
            }
            canvas.put_text_centered(
                x0 + 2,
                mw - 4,
                y0 + mh - 2,
                "Выбери мутацию [1-3 / ←→] и нажми [Space / Enter] для следующей волны!",
                self.th.gold,
                Some(bg),
                true,
            );
            let btns = [
                ActionBtn::normal("←→ / 1-3", "Выбрать мутацию", self.th.accent2),
                ActionBtn::primary("Space", "Применить и в бой!", self.th.good),
            ];
            draw_action_buttons(canvas, &self.th, &btns);
        } else {
            let drop_lbl = format!("Высадить: {}", sel_kind.name());
            let btns = [
                ActionBtn::normal("1-4 / ←→", "Тип клетки", self.th.accent2),
                if ready {
                    ActionBtn::primary("Space", &drop_lbl, self.th.good)
                } else {
                    ActionBtn::disabled("Space", &drop_lbl, self.th.muted)
                },
                ActionBtn::normal("R", "Новый штамм", self.th.muted),
            ];
            draw_action_buttons(canvas, &self.th, &btns);
        }

        if self.phase == Phase::Start {
            let pulse = 0.5 + 0.5 * (self.t * 4.0).sin();
            let (ax, ay) = Self::norm_to_px(&stage, -0.42, 0.0);
            draw_here_marker(
                canvas,
                &self.th,
                ax.clamp(6, canvas.w as i32 - 6) as usize,
                ((ay - 8).max(6) / 2) as usize,
                "ТВОЙ ШТАММ",
                pulse,
            );
            draw_start_card(
                canvas,
                &self.th,
                "AUTOWAR // CELL",
                "Веди клеточный рой в чашке Петри, высаживай подкрепление и мутируй!",
                &[
                    ("1", rgb(104, 218, 162), "Фаланга — крепкий щит, отражает урон"),
                    ("2", rgb(118, 224, 246), "Вирус — высокая скорость и частые удары"),
                    ("3/4", self.th.gold, "Митоз делится сам · Титан бьёт ударной волной!"),
                ],
                &[
                    ("1-4 / ←→", "Выбрать тип клетки для сброса в чашку"),
                    ("Space / Enter", "Высадить подкрепление / Выбрать мутацию"),
                    ("R", "Начать с нового штамма (Волна 1)"),
                ],
                self.t,
            );
        } else if self.phase == Phase::GameOver || self.phase == Phase::Victory {
            let won = self.phase == Phase::Victory;
            draw_gameover_card(
                canvas,
                &self.th,
                if won { "ШТАММ-ДОМИНАНТ!" } else { "КОЛОНИЯ ПОГЛОЩЕНА" },
                &self.cause_ru,
                &self.tip_ru,
                &format!(
                    "Волна: {}/{}  ·  Счёт: {}  ·  Рекорд: {}",
                    self.wave,
                    MAX_WAVES,
                    fmt_num(self.score),
                    fmt_num(self.best)
                ),
                won,
                Some((cx, cy)),
                self.t,
            );
        }

        if self.help_open {
            draw_help_card(
                canvas,
                &self.th,
                "ПРАВИЛА: AUTOWAR // CELL",
                &[
                    "• Твои зелёно-голубые клетки слева сражаются с патогенами справа автоматически.",
                    "• Во время боя копится БИО-заряд (ускоряется за уничтожение врагов).",
                    "• Выбирай клетку [1-4 / ←→] и жми [Space] для тактической высадки в бой:",
                    "  [1] Фаланга (щит) · [2] Вирус (скорость) · [3] Митоз (деление) · [4] Титан!",
                    "• После каждой победной волны открывается драфт 1 из 3 мощных мутаций.",
                    "• Победи все 8 волн патогенов, чтобы вывести идеальный штамм!",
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

pub fn create_autowar_cell(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(AutowarCellGame::new(w, h))
}
