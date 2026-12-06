//! AUTOWAR // CELL — Zoomed-out 32/64-bit HD Tactical Bio-Mech & Petri-Dish Auto-Battler!
//! Smooth 2×2 Quadrant HD optical glass dish lighting (`hd_pixels`), articulated 32-bit HD shaded
//! bio-mech units (`draw_hd_gladiator` + cellular membranes/organelles/HD HP bars), glowing `aa_line_hd`
//! projectile trails, double-ring AoE shockwaves, live Colony Synergies & 8-wave progression track!

use crate::audio::{Sfx, SfxKind};
use crate::engine::builders::{CardHud, World3D};
use crate::engine::canvas::PixelCanvas;
use crate::engine::hd::draw_hd_bio_cell;
use crate::engine::hd_atlas::{fill_tiled_ellipse_hd, TileId};
use crate::engine::lighting::{MaterialRamp, PointLight, ShadowCaster, Vec3};
use crate::engine::mesh3d::mesh_sphere;
use crate::engine::scene::{AsciiScene, Camera3D, HudAlign, HudBox, HudText};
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
use crate::input::HitAction;
use crate::term::Key;

const MAX_WAVES: i32 = 8;
const MAX_TEAM_CELLS: usize = 18;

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

    fn name_lang(self, lang: Lang) -> &'static str {
        match self {
            CellKind::Phalanx => tr(lang, "Фаланга", "Phalanx"),
            CellKind::Virus => tr(lang, "Вирус", "Virus"),
            CellKind::Mitosis => tr(lang, "Митоз", "Mitosis"),
            CellKind::Titan => tr(lang, "Титан", "Titan"),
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

    fn bio_kind(self) -> usize {
        match self {
            CellKind::Phalanx => 0, // BioMacrophage
            CellKind::Virus => 1,   // BioVirusStriker
            CellKind::Mitosis => 2, // BioPlasmaMicrobe
            CellKind::Titan => 3,   // BioMitosisBoss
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
    nx: f32, // normalized petri dish coords (-0.88..0.88)
    ny: f32,
    vx: f32,
    vy: f32,
    hp: f32,
    max_hp: f32,
    dmg: f32,
    spd: f32,
    rad: f32,
    atk_cd: f32,
    atk_anim: f32,
    ability_cd: f32,
    div_anim: f32,
    hit_flash: f32,
    pulse_phase: f32,
    facing_right: bool,
}

struct Shockwave {
    nx: f32,
    ny: f32,
    r: f32,
    max_r: f32,
    col: Rgb,
}

struct Projectile {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    t: f32, // 0..1
    spd: f32,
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
    rad: f32,
    phase: f32,
}

#[derive(Clone, Copy)]
struct Synergies {
    shield_wall: bool,  // 2+ Phalanx -> -15% incoming dmg
    viral_swarm: bool,  // 3+ Virus   -> +18% attack speed
    bio_division: bool, // 2+ Mitosis -> +25% bio-energy recharge
    titan_alpha: bool,  // 1+ Titan   -> +16% colony damage
}

struct AutowarCellGame {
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
    projectiles: Vec<Projectile>,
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
        let mut specks = Vec::with_capacity(48);
        for _ in 0..48 {
            let a = rng.range_f32(0.0, std::f32::consts::TAU);
            let r = rng.f32().sqrt() * 0.89;
            specks.push(SporeSpeck {
                nx: a.cos() * r,
                ny: a.sin() * r,
                rad: rng.range_f32(1.0, 2.5),
                phase: rng.range_f32(0.0, std::f32::consts::TAU),
            });
        }
        let mut g = Self {
            w,
            h,
            th: THEMES[1], // Monte Carlo velvet-emerald default
            lang: Lang::Ru,
            zoom: 1.0,
            target_zoom: 1.0,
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
            projectiles: Vec::new(),
            specks,
            draft_cards: [MUTATIONS[0], MUTATIONS[1], MUTATIONS[2]],
            draft_sel: 0,
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
            status_ru: "Управляй био-роем в чашке Петри! Высадка [Space], выбор [1-4], копи синергии!".into(),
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
        self.projectiles.clear();
        self.spawn_wave(1);
    }

    fn active_synergies(&self) -> Synergies {
        let mut c = [0usize; 4];
        for u in &self.units {
            if u.ally {
                match u.kind {
                    CellKind::Phalanx => c[0] += 1,
                    CellKind::Virus => c[1] += 1,
                    CellKind::Mitosis => c[2] += 1,
                    CellKind::Titan => c[3] += 1,
                }
            }
        }
        Synergies {
            shield_wall: c[0] >= 2,
            viral_swarm: c[1] >= 3,
            bio_division: c[2] >= 2,
            titan_alpha: c[3] >= 1,
        }
    }

    fn make_unit(&mut self, kind: CellKind, ally: bool, nx: f32, ny: f32, enemy_scale: f32) -> CellUnit {
        let (base_hp, base_dmg, spd, rad, ab_cd) = match kind {
            CellKind::Phalanx => (122.0, 14.0, 0.21, 0.068, 99.0),
            CellKind::Virus => (58.0, 19.0, 0.42, 0.054, 99.0),
            CellKind::Mitosis => (74.0, 12.0, 0.24, 0.060, 4.5),
            CellKind::Titan => (250.0, 30.0, 0.14, 0.092, 2.7),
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
            atk_anim: 0.0,
            ability_cd,
            div_anim: 0.0,
            hit_flash: 0.0,
            pulse_phase: self.rng.range_f32(0.0, std::f32::consts::TAU),
            facing_right: ally,
        }
    }

    fn spawn_wave(&mut self, wave: i32) {
        self.wave = wave;
        self.units.clear();
        self.waves_fx.clear();
        self.projectiles.clear();
        self.bio_charge = self.bio_charge.max(55.0).min(100.0);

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
                    CellKind::Virus => -0.54,
                    CellKind::Mitosis => -0.66,
                };
                let nx = (x_base + self.rng.range_f32(-0.14, 0.10)).clamp(-0.80, -0.16);
                let ny = self.rng.range_f32(-0.56, 0.56);
                let u = self.make_unit(kind, true, nx, ny, 1.0);
                self.units.push(u);
            }
        }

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
                    CellKind::Virus => 0.54,
                    CellKind::Mitosis => 0.66,
                };
                let nx = (x_base + self.rng.range_f32(-0.10, 0.14)).clamp(0.16, 0.80);
                let ny = self.rng.range_f32(-0.56, 0.56);
                let u = self.make_unit(kind, false, nx, ny, e_scale);
                self.units.push(u);
            }
        }

        self.status_ru = format!(
            "Волна {}/{}: выбери юнит [1-4 / ←→] и жми [Space] при готовности Био-заряда!",
            wave, MAX_WAVES
        );
    }

    /// Zoomed-out spacious elliptical Petri dish geometry in native 2×2 Quadrant HD coordinates!
    fn dish_geometry_hd(stage: &Stage) -> (i32, i32, i32, i32) {
        let cx = stage.hd_x0 + stage.hd_w / 2;
        let cy = stage.hd_y0 + stage.hd_h / 2 + 1;
        let rx = ((stage.hd_w as f32) * 0.45).round().clamp(58.0, 240.0) as i32;
        let ry = ((stage.hd_h as f32) * 0.43).round().clamp(14.0, 54.0) as i32;
        (cx, cy, rx, ry)
    }

    fn norm_to_hd(stage: &Stage, nx: f32, ny: f32) -> (f32, f32) {
        let (cx, cy, rx, ry) = Self::dish_geometry_hd(stage);
        (cx as f32 + nx * rx as f32, cy as f32 + ny * ry as f32)
    }

    fn drop_reinforcement(&mut self, sfx: &mut Sfx) {
        let kind = CellKind::ALL[self.selected_drop.min(3)];
        let cost = kind.bio_cost();
        if self.bio_charge < cost {
            sfx.play(SfxKind::Hit);
            self.status_ru = format!(
                "Нужно {:.0}% биомассы для юнита «{}» (сейчас {:.0}%)!",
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
        let nx = self.rng.range_f32(-0.58, -0.22);
        let ny = self.rng.range_f32(-0.44, 0.44);
        let u = self.make_unit(kind, true, nx, ny, 1.0);
        self.units.push(u);
        self.waves_fx.push(Shockwave {
            nx,
            ny,
            r: 0.02,
            max_r: 0.16,
            col: self.th.good,
        });
        sfx.play(SfxKind::Boost);

        let stage = Stage::compute(self.w, self.h);
        let (hx, hy) = Self::norm_to_hd(&stage, nx, ny);
        self.particles.burst(&mut self.rng, hx * 0.5, hy, 14, 24.0, self.th.good, self.th.accent2, 0.0);
        self.popups.push(
            hx * 0.5,
            (hy * 0.5 - 1.0).max(2.0),
            format!("+{}", kind.name()),
            self.th.bg,
            self.th.good,
        );
        self.status_ru = format!("Десант био-юнита: {} вступает в бой!", kind.name());
    }

    fn open_mutation_draft(&mut self, sfx: &mut Sfx) {
        let wave_bonus = 240 + self.wave as i64 * 90;
        self.score += wave_bonus;
        self.best = self.best.max(self.score);
        sfx.play(SfxKind::Win);

        if self.wave >= MAX_WAVES {
            self.score += 800;
            self.best = self.best.max(self.score);
            self.phase = Phase::Victory;
            self.cause_ru = "Твой штамм победил все 8 волн патогенов и захватил арену Петри!".into();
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

    fn mutation_copy(id: u8, lang: Lang) -> (&'static str, &'static str) {
        match id {
            0 => (
                tr(lang, "Хитиновая Фаланга", "Chitin Phalanx"),
                tr(lang, "+2 Фаланги и +25% прочности щитов", "+2 Phalanx cells & +25% shield HP"),
            ),
            1 => (
                tr(lang, "Стремительный Рой", "Rapid Swarm"),
                tr(lang, "+3 Вируса и +22% скорость атаки", "+3 Virus cells & +22% attack damage"),
            ),
            2 => (
                tr(lang, "Гипер-Митоз", "Hyper-Mitosis"),
                tr(lang, "+2 Митоза, деление на 30% быстрее", "+2 Mitosis cells, 30% faster cloning"),
            ),
            3 => (
                tr(lang, "Пробуждение Титана", "Titan Awakening"),
                tr(lang, "+1 Титан с ударной волной (+25% ур.)", "+1 Titan shockwave tank (+25% dmg)"),
            ),
            4 => (
                tr(lang, "Клеточная регенерация", "Cellular Regen"),
                tr(lang, "Все союзные клетки лечат +4 HP/сек", "All ally cells regenerate +4 HP/s"),
            ),
            _ => (
                tr(lang, "Фермент биомассы", "Biomass Enzyme"),
                tr(lang, "+40% скорость БИО +1 Фаланга +1 Вирус", "+40% Biomass rate +1 Phalanx +1 Virus"),
            ),
        }
    }

    fn field_mutate_boost(&mut self, sfx: &mut Sfx) {
        if self.bio_charge < 80.0 {
            sfx.play(SfxKind::Hit);
            self.status_ru = format!(
                "Для экстренной мутации нужно 80% БИО (сейчас {:.0}%)!",
                self.bio_charge
            );
            return;
        }
        self.bio_charge -= 80.0;
        self.hp_mult += 0.08;
        self.dmg_mult += 0.08;
        for u in &mut self.units {
            if u.ally {
                u.hp = (u.hp + 18.0).min(u.max_hp);
            }
        }
        self.waves_fx.push(Shockwave {
            nx: -0.32,
            ny: 0.0,
            r: 0.05,
            max_r: 0.65,
            col: self.th.gold,
        });
        sfx.play(SfxKind::Win);
        self.status_ru = "Полевая мутация штамма: +8% HP/урона и лечение всех союзников!".into();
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
                    if self.phase == Phase::Battle {
                        let idx = (c - 1) as usize;
                        if self.selected_drop == idx {
                            self.drop_reinforcement(sfx);
                        } else {
                            self.selected_drop = idx;
                            sfx.play(SfxKind::Select);
                        }
                    }
                }
                10..=12 => {
                    if self.phase == Phase::Draft {
                        self.draft_sel = (c - 10) as usize;
                        self.apply_mutation(self.draft_sel, sfx);
                    }
                }
                20 => match self.phase {
                    Phase::Draft => self.apply_mutation(self.draft_sel, sfx),
                    Phase::Battle => self.field_mutate_boost(sfx),
                    Phase::Start => {
                        self.phase = Phase::Battle;
                        self.ever_played = true;
                        sfx.play(SfxKind::Confirm);
                    }
                    _ => {}
                },
                21 => match self.phase {
                    Phase::Start => {
                        self.phase = Phase::Battle;
                        self.ever_played = true;
                        sfx.play(SfxKind::Confirm);
                    }
                    Phase::Draft => self.apply_mutation(self.draft_sel, sfx),
                    Phase::Battle => self.drop_reinforcement(sfx),
                    Phase::Victory | Phase::GameOver => {
                        self.restart();
                        sfx.play(SfxKind::Confirm);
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
        step_zoom(&mut self.zoom, self.target_zoom, dt);
        self.particles.step(dt);
        self.popups.step(dt);
        self.waves_fx.retain_mut(|sw| {
            sw.r += dt * 0.58;
            sw.r < sw.max_r
        });
        self.projectiles.retain_mut(|pr| {
            pr.t += dt * pr.spd;
            pr.t < 1.0
        });

        if self.phase != Phase::Battle || self.help_open {
            return;
        }

        let syn = self.active_synergies();
        let bio_mult = if syn.bio_division { 1.25 } else { 1.0 };
        self.bio_charge = (self.bio_charge + self.bio_rate * bio_mult * dt).min(100.0);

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
            let my_dmg = u.dmg * if my_ally && syn.titan_alpha { 1.16 } else { 1.0 };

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
                let min_d = my_rad + o.rad;
                if d2 < min_d * min_d && d2 > 0.0001 {
                    let d = d2.sqrt();
                    let push = (min_d - d) / min_d;
                    sep_x -= (dx / d) * push * 0.95;
                    sep_y -= (dy / d) * push * 0.95;
                }
                if o.ally != my_ally && d2 < best_d2 {
                    best_d2 = d2;
                    best_j = Some(j);
                }
            }

            let mut steer_x = sep_x;
            let mut steer_y = sep_y;
            let mut did_attack = false;
            let mut new_facing = self.units[i].facing_right;

            if let Some(tj) = best_j {
                let target = &self.units[tj];
                let dx = target.nx - my_x;
                let dy = target.ny - my_y;
                if dx.abs() > 0.01 {
                    new_facing = dx > 0.0;
                }
                let dist = (dx * dx + dy * dy).sqrt().max(0.001);
                // Mitosis casts ranged bio-bolts; melee classes close in
                let reach = if my_kind == CellKind::Mitosis {
                    0.28
                } else {
                    my_rad + target.rad + 0.030
                };
                if dist <= reach {
                    if self.units[i].atk_cd <= 0.0 {
                        let mut dmg_mult = if target.kind == CellKind::Phalanx { 0.75 } else { 1.0 };
                        if target.ally && syn.shield_wall {
                            dmg_mult *= 0.85;
                        }
                        dmg_events.push((tj, my_dmg * dmg_mult, dx / dist, dy / dist));
                        if target.kind == CellKind::Phalanx && my_kind != CellKind::Mitosis {
                            dmg_events.push((i, 4.0, -dx / dist, -dy / dist));
                        }
                        // Glowing combat projectile / strike trail!
                        let pcol = match (my_kind, my_ally) {
                            (CellKind::Mitosis, true) => rgb(148, 248, 186),
                            (CellKind::Mitosis, false) => rgb(214, 124, 246),
                            (CellKind::Titan, true) => rgb(252, 214, 102),
                            (CellKind::Titan, false) => rgb(246, 106, 98),
                            (_, true) => rgb(118, 232, 250),
                            (_, false) => rgb(248, 128, 102),
                        };
                        if self.projectiles.len() < 40 {
                            self.projectiles.push(Projectile {
                                x0: my_x,
                                y0: my_y,
                                x1: target.nx,
                                y1: target.ny,
                                t: 0.0,
                                spd: if my_kind == CellKind::Mitosis { 4.2 } else { 7.5 },
                                col: pcol,
                            });
                        }
                        did_attack = true;
                    }
                } else {
                    steer_x += (dx / dist) * my_spd;
                    steer_y += (dy / dist) * my_spd;
                }
            }

            let u_mut = &mut self.units[i];
            u_mut.facing_right = new_facing;
            if my_ally && self.regen_per_s > 0.0 {
                u_mut.hp = (u_mut.hp + self.regen_per_s * dt).min(u_mut.max_hp);
            }
            u_mut.hit_flash = (u_mut.hit_flash - dt).max(0.0);
            u_mut.div_anim = (u_mut.div_anim - dt).max(0.0);
            u_mut.atk_anim = (u_mut.atk_anim - dt).max(0.0);
            u_mut.atk_cd = (u_mut.atk_cd - dt).max(0.0);
            if did_attack {
                let speed_k = if my_ally && syn.viral_swarm { 0.84 } else { 1.0 };
                u_mut.atk_anim = 0.24;
                u_mut.atk_cd = match my_kind {
                    CellKind::Virus => 0.48 * speed_k,
                    CellKind::Titan => 1.05 * speed_k,
                    _ => 0.72 * speed_k,
                };
            }

            // Mitosis cell division animation & cloning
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
                        let (hx, hy) = Self::norm_to_hd(&stage, my_x, my_y);
                        let col = if my_ally { rgb(146, 238, 178) } else { rgb(228, 126, 178) };
                        self.particles.burst(&mut self.rng, hx * 0.5, hy, 8, 18.0, col, self.th.text, 0.0);
                        self.waves_fx.push(Shockwave {
                            nx: my_x,
                            ny: my_y,
                            r: 0.02,
                            max_r: 0.14,
                            col,
                        });
                    }
                }
            } else if my_kind == CellKind::Titan {
                // Titan AoE shockwave pulse!
                u_mut.ability_cd -= dt;
                if u_mut.ability_cd <= 0.0 && best_d2 < 0.27 * 0.27 {
                    u_mut.ability_cd = 2.8;
                    let col = if my_ally { self.th.gold } else { self.th.bad };
                    self.waves_fx.push(Shockwave {
                        nx: my_x,
                        ny: my_y,
                        r: 0.04,
                        max_r: 0.30,
                        col,
                    });
                    for j in 0..n {
                        if self.units[j].ally != my_ally {
                            let d = (self.units[j].nx - my_x).hypot(self.units[j].ny - my_y);
                            if d < 0.28 {
                                dmg_events.push((
                                    j,
                                    my_dmg * 0.65,
                                    (self.units[j].nx - my_x) / d.max(0.01),
                                    (self.units[j].ny - my_y) / d.max(0.01),
                                ));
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

            let r = u_mut.nx.hypot(u_mut.ny);
            if r > 0.86 {
                u_mut.nx = (u_mut.nx / r) * 0.86;
                u_mut.ny = (u_mut.ny / r) * 0.86;
            }
        }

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

        let mut i = 0;
        while i < self.units.len() {
            if self.units[i].hp <= 0.0 {
                let dead = self.units.swap_remove(i);
                let (hx, hy) = Self::norm_to_hd(&stage, dead.nx, dead.ny);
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
                    self.particles.burst(&mut self.rng, hx * 0.5, hy, 10, 22.0, self.th.bad, self.th.gold, 0.0);
                } else {
                    self.particles.burst(&mut self.rng, hx * 0.5, hy, 8, 18.0, self.th.good, self.th.muted, 0.0);
                }
            } else {
                i += 1;
            }
        }
        self.units.extend(spawns);

        let allies_left = self.units.iter().filter(|u| u.ally).count();
        let enemies_left = self.units.len() - allies_left;
        if enemies_left == 0 {
            self.open_mutation_draft(sfx);
        } else if allies_left == 0 {
            self.phase = Phase::GameOver;
            self.cause_ru = format!("Патогены поглотили твой штамм на волне {}/{}!", self.wave, MAX_WAVES);
            self.tip_ru = "Совет: сбрасывай Фаланги [1] впереди ради синергии ЩИТ, а Митоз [3] прикроет тыл!".into();
            sfx.play(SfxKind::Crash);
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let lab_top = lerp_rgb(self.th.bg, rgb(7, 15, 16), 0.78);
        let lab_bot = lerp_rgb(self.th.bg, rgb(11, 21, 22), 0.78);
        canvas.clear_grad_v(lab_top, lab_bot);

        let stage = Stage::compute(canvas.w, canvas.h);
        let (cx, cy, rx, ry) = Self::dish_geometry_hd(&stage);

        // 1. SMOOTH 2×2 QUADRANT HD OPTICAL GLASS PETRI DISH (`canvas.hd_pixels` direct write!)
        let inv_rx2 = 1.0 / (rx.max(1) as f32 * rx.max(1) as f32);
        let inv_ry2 = 1.0 / (ry.max(1) as f32 * ry.max(1) as f32);
        let agar_center = lerp_rgb(self.th.bg2, rgb(22, 54, 48), 0.72);
        let agar_mid = lerp_rgb(self.th.bg2, rgb(15, 36, 34), 0.78);
        let agar_edge = lerp_rgb(self.th.bg, rgb(10, 22, 24), 0.82);
        let glass_rim = rgb(98, 156, 164);
        let glass_hi = rgb(206, 242, 248);
        let glass_sh = rgb(34, 62, 66);

        let y0 = (cy - ry - 4).max(stage.hd_y0).max(0);
        let y1 = (cy + ry + 4).min(stage.hd_y0 + stage.hd_h - 1).min(canvas.hdh as i32 - 1);
        let x0 = (cx - rx - 6).max(0);
        let x1 = (cx + rx + 6).min(canvas.hdw as i32 - 1);

        for py in y0..=y1 {
            let dy = (py - cy) as f32;
            let dy2 = dy * dy * inv_ry2;
            let off = py as usize * canvas.hdw;
            for px in x0..=x1 {
                let dx = (px - cx) as f32;
                let d2 = dx * dx * inv_rx2 + dy2;
                if d2 > 1.09 {
                    continue;
                }
                let col = if d2 > 1.02 {
                    // Outer beveled optical glass lip with directional studio specular reflection
                    if dx < -rx as f32 * 0.15 && dy < -ry as f32 * 0.15 {
                        glass_hi
                    } else if dx > rx as f32 * 0.25 && dy > ry as f32 * 0.20 {
                        lerp_rgb(glass_rim, rgb(148, 206, 214), 0.35)
                    } else {
                        glass_rim
                    }
                } else if d2 > 0.96 {
                    // Inner glass meniscus shadow wall
                    lerp_rgb(glass_sh, glass_rim, ((d2 - 0.96) / 0.06).clamp(0.0, 1.0) * 0.5)
                } else {
                    // Smooth microscope backlit agar plate with subtle reticle rings!
                    let mut c = if d2 < 0.45 {
                        lerp_rgb(agar_center, agar_mid, d2 / 0.45)
                    } else {
                        lerp_rgb(agar_mid, agar_edge, (d2 - 0.45) / 0.51)
                    };
                    // Subtle top-left backlit specular caustics
                    let caust = (-dx * 0.35 / rx.max(1) as f32 - dy * 0.35 / ry.max(1) as f32).clamp(0.0, 0.4);
                    if caust > 0.05 {
                        c = lerp_rgb(c, rgb(58, 122, 114), caust * 0.32);
                    }
                    // Precision microscope hairline crosshair & concentric measurement rings
                    if px == cx || py == cy || (d2 - 0.25).abs() < 0.008 || (d2 - 0.62).abs() < 0.008 {
                        c = lerp_rgb(c, glass_rim, 0.18);
                    }
                    c
                };
                canvas.hd_pixels[off + px as usize] = col;
            }
        }

        // Blend seamless PixelLab AAP-64 organic microscopic agar culture texture inside glass dish!
        fill_tiled_ellipse_hd(
            canvas,
            cx,
            cy,
            (rx as f32 * 0.94) as i32,
            (ry as f32 * 0.94) as i32,
            TileId::BioPetri,
            0.70,
            0.34,
        );

        // Subtle curved top-left glass reflection arc inside petri rim
        for i in 0..34 {
            let a = std::f32::consts::PI * (1.08 + (i as f32 / 33.0) * 0.34);
            let gx = cx + (a.cos() * rx as f32 * 0.91) as i32;
            let gy = cy + (a.sin() * ry as f32 * 0.91) as i32;
            canvas.blend_hd(gx, gy, rgb(224, 248, 252), 0.45);
        }

        // Gentle floating microscopic organelles & agar bubbles
        for sp in &self.specks {
            let bx = cx + ((sp.nx + (self.t * 0.35 + sp.phase).sin() * 0.015) * rx as f32) as i32;
            let by = cy + ((sp.ny + (self.t * 0.28 + sp.phase).cos() * 0.015) * ry as f32) as i32;
            canvas.blend_hd(bx, by, rgb(86, 152, 142), 0.55);
            if sp.rad > 1.8 {
                canvas.blend_hd(bx + 1, by, rgb(124, 198, 186), 0.35);
            }
        }

        // 2. Glowing AoE Shockwave Rings (double-layered aspect-corrected HD rings!)
        for sw in &self.waves_fx {
            let (sx, sy) = Self::norm_to_hd(&stage, sw.nx, sw.ny);
            let rr_y = (sw.r * ry as f32).round().max(2.0) as i32;
            let rr_x = (sw.r * rx as f32).round().max(4.0) as i32;
            let fade = (1.0 - sw.r / sw.max_r.max(0.01)).clamp(0.0, 1.0);
            canvas.radial_glow_hd(sx as i32, sy as i32, rr_x / 2, rr_y / 2, sw.col, fade * 0.24);
            canvas.stroke_ellipse_hd(sx as i32, sy as i32, rr_x, rr_y, sw.col);
            if rr_x > 4 && rr_y > 2 {
                canvas.stroke_ellipse_hd(sx as i32, sy as i32, rr_x - 2, rr_y - 1, lerp_rgb(sw.col, rgb(252, 250, 236), 0.45));
            }
        }

        // 3. Glowing `aa_line_hd` Projectile Trails & Bio-Bolts!
        for pr in &self.projectiles {
            let (ax, ay) = Self::norm_to_hd(&stage, pr.x0, pr.y0);
            let (bx, by) = Self::norm_to_hd(&stage, pr.x1, pr.y1);
            let t1 = pr.t.clamp(0.0, 1.0);
            let t0 = (pr.t - 0.36).max(0.0);
            let px0 = ax + (bx - ax) * t0;
            let py0 = ay + (by - ay) * t0;
            let px1 = ax + (bx - ax) * t1;
            let py1 = ay + (by - ay) * t1;
            canvas.aa_line_hd(px0, py0, px1, py1, pr.col, 0.92);
            canvas.fill_circle_hd(px1 as i32, py1 as i32, 1, rgb(252, 254, 248));
            canvas.radial_glow_hd(px1 as i32, py1 as i32, 6, 3, pr.col, 0.40);
        }

        // 4. 32-BIT HD MICROSCOPIC BIO-ORGANISM UNITS (`draw_hd_bio_cell` + team membrane rings + HD HP bars!)
        // Sort by Y for clean depth layering!
        let mut order: Vec<usize> = (0..self.units.len()).collect();
        order.sort_by(|&a, &b| self.units[a].ny.total_cmp(&self.units[b].ny));

        let base_size = (ry as f32 * 0.25).clamp(8.0, 14.0);
        for &idx in &order {
            let u = &self.units[idx];
            let (ux, uy) = Self::norm_to_hd(&stage, u.nx, u.ny);
            let breath = 1.0 + 0.05 * (self.t * 4.2 + u.pulse_phase).sin();
            let kind_scale = match u.kind {
                CellKind::Titan => 1.24,
                CellKind::Phalanx => 1.04,
                CellKind::Mitosis => 0.96,
                CellKind::Virus => 0.88,
            };
            let size = (base_size * kind_scale * breath).clamp(7.5, 17.5);
            let lunge = if u.atk_anim > 0.0 {
                if u.facing_right { size * 0.22 } else { -size * 0.22 }
            } else {
                0.0
            };

            let mem_col = if u.ally {
                match u.kind {
                    CellKind::Phalanx => rgb(86, 218, 158),
                    CellKind::Virus => rgb(96, 216, 246),
                    CellKind::Mitosis => rgb(142, 236, 152),
                    CellKind::Titan => rgb(246, 206, 98),
                }
            } else {
                match u.kind {
                    CellKind::Phalanx => rgb(228, 92, 108),
                    CellKind::Virus => rgb(238, 112, 86),
                    CellKind::Mitosis => rgb(202, 112, 238),
                    CellKind::Titan => rgb(238, 86, 102),
                }
            };

            // Translucent team-colored cellular membrane aura & organelle ring!
            let mem_rx = (size * 1.15 * if u.div_anim > 0.0 { 1.25 } else { 1.0 }) as i32;
            let mem_ry = (size * 0.56) as i32;
            canvas.radial_glow_hd((ux + lunge) as i32, uy as i32, mem_rx + 4, mem_ry + 3, mem_col, if u.div_anim > 0.0 { 0.34 } else { 0.16 });
            canvas.stroke_ellipse_hd((ux + lunge) as i32, uy as i32, mem_rx, mem_ry, scale_rgb(mem_col, 0.72));

            // 32-bit AI Pixel-Art Microscopic Bio-Organism Sprite!
            draw_hd_bio_cell(
                canvas,
                ux + lunge,
                uy,
                size,
                u.kind.bio_kind(),
                self.t * 6.0 + u.pulse_phase,
                u.facing_right,
                if u.hit_flash > 0.0 { Some(rgb(252, 248, 236)) } else { None },
            );

            // Mitosis division twin-core flash
            if u.div_anim > 0.0 {
                let sp = (u.div_anim / 0.55) * size * 0.7;
                canvas.fill_circle_hd((ux - sp) as i32, uy as i32, 1, rgb(232, 255, 242));
                canvas.fill_circle_hd((ux + sp) as i32, uy as i32, 1, rgb(232, 255, 242));
            }

            // Crisp HD HP bar above damaged cells
            if u.hp < u.max_hp * 0.98 {
                let bw = (size * 1.8).round().clamp(10.0, 26.0) as i32;
                let hp_col = if u.ally { self.th.good } else { self.th.bad };
                draw_bar_hd(
                    canvas,
                    (ux + lunge) as i32 - bw / 2,
                    (uy - size * 0.58 - 3.0) as i32,
                    bw,
                    2,
                    u.hp / u.max_hp.max(1.0),
                    hp_col,
                    lerp_rgb(hp_col, rgb(252, 250, 224), 0.3),
                    rgb(14, 18, 22),
                    None,
                );
            }
        }

        // 5. Compact Bio-Drop Bar (top-left), Wave Progression Track (top-center) & Active Synergies (top-right)!
        let bio_w = (stage.hd_w / 5).clamp(28, 72);
        let sel_kind = CellKind::ALL[self.selected_drop.min(3)];
        let ready = self.bio_charge >= sel_kind.bio_cost();
        draw_bar_hd(
            canvas,
            4,
            stage.hd_y0 + 1,
            bio_w,
            3,
            self.bio_charge / 100.0,
            if ready { self.th.good } else { self.th.accent2 },
            self.th.gold,
            rgb(14, 24, 24),
            Some(rgb(56, 86, 84)),
        );
        canvas.put_text(
            (bio_w / 2 + 4) as usize,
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

        // Clear visual 8-Wave Progression Track centered at top of dish!
        let mut wave_str = String::from("ВОЛНЫ: ");
        for w in 1..=MAX_WAVES {
            if w < self.wave {
                wave_str.push('●');
            } else if w == self.wave {
                wave_str.push('◉');
            } else {
                wave_str.push('○');
            }
            if w < MAX_WAVES {
                wave_str.push(' ');
            }
        }
        let wlen = wave_str.chars().count();
        let w_col = canvas.w.saturating_sub(wlen) / 2;
        if w_col > (bio_w / 2 + 28) as usize {
            canvas.put_text(w_col, stage.top_row, &wave_str, self.th.accent2, None, true);
        }

        // Active Colony Synergy Badges on top-right!
        let syn = self.active_synergies();
        let mut syn_tags: Vec<(&str, Rgb)> = Vec::new();
        if syn.shield_wall {
            syn_tags.push(("ЩИТ -15%ур", rgb(104, 218, 158)));
        }
        if syn.viral_swarm {
            syn_tags.push(("РОЙ +18%ск", rgb(118, 224, 246)));
        }
        if syn.bio_division {
            syn_tags.push(("МИТОЗ +25%био", rgb(176, 236, 148)));
        }
        if syn.titan_alpha {
            syn_tags.push(("ТИТАН +16%ур", rgb(246, 208, 102)));
        }
        let mut s_row = stage.top_row;
        for &(tag, col) in syn_tags.iter().take(4) {
            let tw = tag.chars().count() + 2;
            let sx = canvas.w.saturating_sub(tw + 2);
            if sx > w_col + wlen + 2 && s_row < stage.bot_row {
                canvas.put_pill(sx, s_row, tag, self.th.bg, col, true);
                s_row += 1;
            }
        }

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
                ActionBtn::normal("1-4 / ←→", "Тип био-юнита", self.th.accent2),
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
            let (ax, ay) = Self::norm_to_hd(&stage, -0.44, 0.0);
            draw_here_marker(
                canvas,
                &self.th,
                (ax as i32 / 2).clamp(6, (canvas.w as i32 - 6).max(6)) as usize,
                ((ay as i32 - 10).max(6) / 2) as usize,
                "ТВОЙ ШТАММ",
                pulse,
            );
            draw_start_card(
                canvas,
                &self.th,
                "AUTOWAR // CELL",
                "Веди 32-битный био-рой в чашке Петри, собирай синергии и мутируй!",
                &[
                    ("1/2", rgb(104, 218, 162), "Фаланга (щит) и Вирус (скорость + синергия Роя)"),
                    ("3/4", self.th.gold, "Митоз (дальние болты + деление) и Титан (ударная волна!)"),
                    ("★", self.th.accent2, "Синергии активируются автоматически при сборе отряда"),
                ],
                &[
                    ("1-4 / ←→", "Выбрать тип био-юнита для высадки"),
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
                Some((cx / 2, cy)),
                self.t,
            );
        }

        if self.help_open {
            draw_help_card(
                canvas,
                &self.th,
                "ПРАВИЛА: AUTOWAR // CELL",
                &[
                    "• Твои био-мехи слева сражаются с патогенами справа автоматически.",
                    "• Копи БИО-заряд, выбирай юнит [1-4 / ←→] и жми [Space] для высадки:",
                    "  [1] Фаланга (щит) · [2] Вирус (ассасин) · [3] Митоз (маг-клон) · [4] Титан!",
                    "• Синергии: 2+ Фаланги (-15% урон), 3+ Вируса (+18% скорость),",
                    "  2+ Митоза (+25% био-заряд), 1+ Титан (+16% урон всей колонии)!",
                    "• После каждой волны выбирай 1 из 3 мутаций — победи все 8 волн!",
                ],
            );
        }
    }

    fn render_scene(&self, scene: &mut AsciiScene) {
        scene.bg = rgb(5, 13, 15);

        let mut cam = Camera3D::isometric();
        cam.yaw = 0.42;
        cam.pitch = 0.74;
        cam.unit_px = 42.0;
        cam.zoom = self.zoom;
        cam.target_zoom = self.target_zoom;
        cam.target = Vec3::new(0.0, 0.25, 0.0);
        scene.camera = cam;

        // Illuminated bioluminescent microscope light rig
        scene.light_rig.key_dir = Vec3::new(-0.45, 0.86, 0.28).normalize();
        scene.light_rig.key_color = rgb(196, 248, 236);
        scene.light_rig.key_intensity = 0.86;
        scene.light_rig.ambient_color = rgb(34, 82, 76);
        scene.light_rig.ambient_intensity = 0.34;
        scene.light_rig.shadow_tint = rgb(10, 28, 32);

        let dish_r = 5.35f32;
        // Cyan/emerald bioluminescent petri rim lights
        let rim_lights = [
            (Vec3::new(-4.8, 1.1, -1.8), rgb(78, 238, 186)),
            (Vec3::new(4.8, 1.1, -1.8), rgb(92, 224, 248)),
            (Vec3::new(0.0, 1.8, 0.0), rgb(64, 212, 182)),
        ];
        for &(pos, col) in &rim_lights {
            scene.add_light(PointLight {
                pos,
                color: col,
                radius: 6.5,
                intensity: 0.95,
            });
        }
        scene.emit_world_glow(Vec3::new(0.0, 0.1, 0.0), 4.6, rgb(42, 168, 146), 0.14);

        // 1. Illuminated 3D Circular Petri Dish (`World3D::floor_grid` masked to circle!)
        let start_idx = scene.world_cells.len();
        World3D::floor_grid(scene, 9, 9, 0.58, rgb(28, 78, 72), MaterialRamp::Water);
        let mut keep_idx = start_idx;
        for i in start_idx..scene.world_cells.len() {
            let mut wc = scene.world_cells[i];
            let r = wc.pos.x.hypot(wc.pos.z);
            if r <= dish_r {
                let frac = (r / dish_r).clamp(0.0, 1.0);
                let reticle = wc.pos.x.abs() < 0.30 || wc.pos.z.abs() < 0.30 || (frac - 0.52).abs() < 0.05;
                wc.base_color = if reticle {
                    rgb(74, 156, 148)
                } else {
                    lerp_rgb(rgb(36, 98, 88), rgb(16, 46, 50), frac)
                };
                wc.emissive = if reticle { 0.22 } else { 0.10 * (1.0 - frac * 0.6) };
                scene.world_cells[keep_idx] = wc;
                keep_idx += 1;
            }
        }
        scene.world_cells.truncate(keep_idx);

        // Glowing cyan/emerald raised optical glass dish rim wall!
        emit_3d_ring(scene, Vec3::new(0.0, 0.18, 0.0), dish_r + 0.12, dish_r + 0.12, 48, b'=', rgb(98, 224, 232), 0.92, 235);
        emit_3d_ring(scene, Vec3::new(0.0, 0.46, 0.0), dish_r + 0.16, dish_r + 0.16, 48, b'-', rgb(166, 246, 248), 0.86, 210);
        for k in 0..4 {
            let a = (k as f32 / 4.0) * std::f32::consts::TAU + self.t * 0.25;
            scene.emit_world_glow(
                Vec3::new(a.cos() * dish_r, 0.35, a.sin() * dish_r),
                1.8,
                if k % 2 == 0 { rgb(86, 238, 186) } else { rgb(104, 224, 252) },
                0.20,
            );
        }

        let norm_to_world = |nx: f32, ny: f32, y: f32| -> Vec3 {
            Vec3::new(nx * 4.65, y, ny * 4.65)
        };

        // Floating microscopic agar organelles & spores
        for sp in self.specks.iter().take(24) {
            let sx = sp.nx + (self.t * 0.35 + sp.phase).sin() * 0.02;
            let sy = sp.ny + (self.t * 0.28 + sp.phase).cos() * 0.02;
            emit_3d_glyph(
                scene,
                norm_to_world(sx, sy, 0.08),
                if sp.rad > 1.8 { b'o' } else { b'.' },
                rgb(86, 178, 166),
                0.65,
                160,
                0.02,
            );
        }

        // 2. Glowing AoE Shockwaves & Mitosis Division Bursts!
        for sw in &self.waves_fx {
            let c = norm_to_world(sw.nx, sw.ny, 0.28);
            let rw = sw.r * 4.65;
            let fade = (1.0 - sw.r / sw.max_r.max(0.01)).clamp(0.0, 1.0);
            let alpha = (fade * 240.0) as u8;
            emit_3d_ring(scene, c, rw, rw, 22, b'*', sw.col, 0.88, alpha);
            scene.emit_world_glow(c, (rw * 0.85).max(0.8), sw.col, fade * 0.30);
        }

        // 3. Glowing Combat Beams & Bio-Bolt Projectiles!
        for pr in &self.projectiles {
            let t1 = pr.t.clamp(0.0, 1.0);
            let t0 = (pr.t - 0.38).max(0.0);
            let p0 = norm_to_world(
                pr.x0 + (pr.x1 - pr.x0) * t0,
                pr.y0 + (pr.y1 - pr.y0) * t0,
                0.55,
            );
            let p1 = norm_to_world(
                pr.x0 + (pr.x1 - pr.x0) * t1,
                pr.y0 + (pr.y1 - pr.y0) * t1,
                0.55,
            );
            emit_3d_line(scene, p0, p1, 6, b'~', pr.col, 0.90, 245);
            emit_3d_glyph(scene, p1, b'*', rgb(252, 255, 244), 1.15, 255, 0.14);
            scene.emit_world_glow(p1, 0.95, pr.col, 0.28);
        }

        // 4. 3D Pulsing Organic Cell Units (`mesh_sphere`) casting soft dish shadows!
        let pts_per_cell = if self.units.len() > 20 { 30 } else if self.units.len() > 12 { 40 } else { 52 };
        let mut cell_lights = 0usize;
        for u in &self.units {
            let breath = 1.0 + 0.08 * (self.t * 4.4 + u.pulse_phase).sin();
            let base_r = match u.kind {
                CellKind::Titan => 0.56,
                CellKind::Phalanx => 0.42,
                CellKind::Mitosis => 0.38,
                CellKind::Virus => 0.32,
            };
            let r = base_r * breath;
            let lunge = if u.atk_anim > 0.0 {
                if u.facing_right { 0.14 } else { -0.14 }
            } else {
                0.0
            };
            let pos = norm_to_world(u.nx, u.ny, r + 0.12 + (self.t * 3.0 + u.pulse_phase).sin() * 0.05)
                .add(Vec3::new(lunge, 0.0, 0.0));

            let body_col = if u.hit_flash > 0.0 {
                rgb(255, 252, 238)
            } else if u.ally {
                match u.kind {
                    CellKind::Phalanx => rgb(86, 224, 162),
                    CellKind::Virus => rgb(96, 224, 252),
                    CellKind::Mitosis => rgb(156, 242, 148),
                    CellKind::Titan => rgb(252, 208, 98),
                }
            } else {
                match u.kind {
                    CellKind::Phalanx => rgb(232, 88, 108),
                    CellKind::Virus => rgb(246, 118, 82),
                    CellKind::Mitosis => rgb(212, 116, 246),
                    CellKind::Titan => rgb(246, 72, 92),
                }
            };

            // Soft shadow cast onto the agar dish floor
            scene.add_shadow(ShadowCaster {
                pos: Vec3::new(pos.x, 0.0, pos.z),
                radius: r * 1.15,
                height: r * 2.2,
            });

            if (u.kind == CellKind::Titan || u.div_anim > 0.0) && cell_lights < 6 {
                cell_lights += 1;
                scene.add_light(PointLight {
                    pos,
                    color: body_col,
                    radius: 2.8,
                    intensity: 1.0,
                });
            }

            let cell_mesh = mesh_sphere(
                r,
                pts_per_cell,
                body_col,
                if u.div_anim > 0.0 { MaterialRamp::Emissive } else { MaterialRamp::Cloth },
                if u.hit_flash > 0.0 { 0.90 } else { 0.34 },
            );
            scene.emit_mesh(&cell_mesh, pos, self.t * 0.9 + u.pulse_phase, 1.0, 0.80, None);
            scene.emit_world_glow(pos, r * 2.3, body_col, if u.div_anim > 0.0 { 0.34 } else { 0.16 });

            // Mitosis twin-nucleus division burst
            if u.div_anim > 0.0 {
                let sp = (u.div_anim / 0.55) * 0.36;
                emit_3d_glyph(scene, pos.add(Vec3::new(-sp, 0.15, 0.0)), b'@', rgb(238, 255, 244), 0.95, 255, 0.15);
                emit_3d_glyph(scene, pos.add(Vec3::new(sp, 0.15, 0.0)), b'@', rgb(238, 255, 244), 0.95, 255, 0.15);
            }
        }

        // 5. Bilingual Biomass / Wave / Genome HUD
        let allies = self.units.iter().filter(|u| u.ally).count();
        let enemies = self.units.len() - allies;
        let top_center = format!(
            "{} {}/{} · {} {:>3.0}% · {} {} vs {} {}",
            tr(self.lang, "ВОЛНА", "WAVE"),
            self.wave,
            MAX_WAVES,
            tr(self.lang, "БИО", "BIOMASS"),
            self.bio_charge,
            tr(self.lang, "СВОИ", "ALLY"),
            allies,
            tr(self.lang, "ВРАГИ", "FOE"),
            enemies
        );
        let top_right = format!(
            "{} {}/{}/{}/{} · {} {}",
            tr(self.lang, "ГЕНОМ", "GENOME"),
            self.roster[0],
            self.roster[1],
            self.roster[2],
            self.roster[3],
            tr(self.lang, "СЧЁТ", "SCORE"),
            fmt_num(self.score)
        );
        CardHud::top_bar(scene, self.th, "AUTOWAR // CELL", top_center, top_right);

        // Top-left Biomass gauge + genome stats box
        let sel_kind = CellKind::ALL[self.selected_drop.min(3)];
        let ready = self.bio_charge >= sel_kind.bio_cost();
        scene.hud_box(HudBox {
            x: 0.015,
            y: 0.092,
            w: 0.25,
            h: 0.096,
            bg: self.th.panel,
            border: Some(if ready { self.th.good } else { self.th.accent2 }),
            alpha: 0.86,
            radius: 6.0,
        });
        scene.hud_text(HudText {
            x: 0.028,
            y: 0.114,
            text: format!(
                "{} {:>3.0}% · {} ({:.0}%)",
                tr(self.lang, "БИОМАССА", "BIOMASS"),
                self.bio_charge,
                sel_kind.name_lang(self.lang),
                sel_kind.bio_cost()
            ),
            color: if ready { self.th.gold } else { self.th.text },
            size: 11.5,
            bold: ready,
            align: HudAlign::Left,
        });
        draw_hud_bar(
            scene,
            0.028,
            0.130,
            0.224,
            0.015,
            self.bio_charge / 100.0,
            if ready { self.th.good } else { self.th.accent2 },
            rgb(14, 24, 26),
        );
        scene.hud_text(HudText {
            x: 0.028,
            y: 0.164,
            text: format!(
                "HP ×{:.2} · DMG ×{:.2} · REGEN +{:.0}/s",
                self.hp_mult, self.dmg_mult, self.regen_per_s
            ),
            color: self.th.muted,
            size: 10.5,
            bold: false,
            align: HudAlign::Left,
        });

        // Top-right Active Synergies Card
        let syn = self.active_synergies();
        let mut sy_list: Vec<(&str, Rgb)> = Vec::new();
        if syn.shield_wall {
            sy_list.push((tr(self.lang, "ЩИТ -15% ур", "SHIELD -15% dmg"), rgb(104, 218, 158)));
        }
        if syn.viral_swarm {
            sy_list.push((tr(self.lang, "РОЙ +18% ск", "SWARM +18% spd"), rgb(118, 224, 246)));
        }
        if syn.bio_division {
            sy_list.push((tr(self.lang, "МИТОЗ +25% био", "MITOSIS +25% bio"), rgb(176, 236, 148)));
        }
        if syn.titan_alpha {
            sy_list.push((tr(self.lang, "ТИТАН +16% ур", "TITAN +16% dmg"), rgb(246, 208, 102)));
        }
        if !sy_list.is_empty() {
            scene.hud_box(HudBox {
                x: 0.785,
                y: 0.092,
                w: 0.200,
                h: 0.032 + sy_list.len() as f32 * 0.028,
                bg: self.th.panel,
                border: Some(self.th.good),
                alpha: 0.84,
                radius: 6.0,
            });
            for (si, &(lbl, col)) in sy_list.iter().enumerate() {
                scene.hud_text(HudText {
                    x: 0.798,
                    y: 0.114 + si as f32 * 0.028,
                    text: format!("★ {}", lbl),
                    color: col,
                    size: 11.0,
                    bold: true,
                    align: HudAlign::Left,
                });
            }
        }

        // 6. Clickable Unit Drop Selectors (4 strain buttons above action bar)
        if self.phase == Phase::Battle && !self.help_open {
            for (i, kind) in CellKind::ALL.iter().enumerate() {
                let cx = 0.018 + i as f32 * 0.244;
                let sel = i == self.selected_drop;
                let can_buy = self.bio_charge >= kind.bio_cost();
                let accent = match kind {
                    CellKind::Phalanx => rgb(86, 224, 162),
                    CellKind::Virus => rgb(96, 224, 252),
                    CellKind::Mitosis => rgb(156, 242, 148),
                    CellKind::Titan => rgb(252, 208, 98),
                };
                scene.hud_button(
                    cx,
                    0.846,
                    0.234,
                    0.056,
                    format!("[{}] {} ({:.0}%)", i + 1, kind.name_lang(self.lang), kind.bio_cost()),
                    HitAction::Custom(i as u32 + 1),
                    if can_buy { accent } else { self.th.border },
                    sel,
                );
            }
        }

        // 7. Bottom Clickable Controls: Spawn / Mutate / Start-Wave / Restart + Zoom!
        let by = 0.915;
        let bh = 0.062;
        scene.hud_button(
            0.018,
            by,
            0.235,
            bh,
            format!("✦ {} ({})", tr(self.lang, "Высадить", "Spawn"), sel_kind.name_lang(self.lang)),
            HitAction::Key(Key::Space),
            if ready { self.th.good } else { self.th.border },
            ready && self.phase == Phase::Battle,
        );
        scene.hud_button(
            0.263,
            by,
            0.220,
            bh,
            tr(self.lang, "◈ Мутация (80%)", "◈ Mutate (80%)"),
            HitAction::Custom(20),
            rgb(198, 154, 238),
            self.phase == Phase::Draft || self.bio_charge >= 80.0,
        );
        scene.hud_button(
            0.493,
            by,
            0.225,
            bh,
            match self.phase {
                Phase::Start => tr(self.lang, "▶ Старт волны", "▶ Start Wave"),
                Phase::Draft => tr(self.lang, "▶ След. волна", "▶ Next Wave"),
                _ => tr(self.lang, "▶ Высадка [Enter]", "▶ Reinforce [Enter]"),
            },
            HitAction::Custom(21),
            self.th.gold,
            self.phase != Phase::Battle,
        );
        scene.hud_button(
            0.728,
            by,
            0.156,
            bh,
            tr(self.lang, "↺ Новый штамм", "↺ New Strain"),
            HitAction::Key(Key::Restart),
            self.th.muted,
            false,
        );
        scene.hud_button(0.896, by, 0.042, bh, "-", HitAction::Key(Key::ZoomOut), self.th.muted, false);
        scene.hud_button(0.942, by, 0.042, bh, "+", HitAction::Key(Key::ZoomIn), self.th.muted, false);

        // 8. Modals (Mutation Draft / Start / Victory / GameOver / Help)
        if self.phase == Phase::Draft {
            scene.hud_box(HudBox {
                x: 0.12,
                y: 0.24,
                w: 0.76,
                h: 0.44,
                bg: self.th.panel,
                border: Some(self.th.good),
                alpha: 0.94,
                radius: 8.0,
            });
            scene.hud_text(HudText {
                x: 0.50,
                y: 0.285,
                text: tr(self.lang, "МУТАЦИЯ ГЕНОМА · ВЫБЕРИ ЭВОЛЮЦИЮ", "GENOME MUTATION · PICK EVOLUTION").into(),
                color: self.th.gold,
                size: 16.0,
                bold: true,
                align: HudAlign::Center,
            });
            for (i, m) in self.draft_cards.iter().enumerate() {
                let cx = 0.145 + i as f32 * 0.242;
                let active = i == self.draft_sel;
                let (mtitle, mdesc) = Self::mutation_copy(m.id, self.lang);
                scene.hud_box(HudBox {
                    x: cx,
                    y: 0.34,
                    w: 0.226,
                    h: 0.23,
                    bg: if active { lerp_rgb(self.th.panel, m.accent, 0.22) } else { self.th.bg2 },
                    border: Some(if active { m.accent } else { self.th.border }),
                    alpha: 0.95,
                    radius: 6.0,
                });
                scene.hud_text(HudText {
                    x: cx + 0.113,
                    y: 0.385,
                    text: format!("[{}] {}", i + 1, mtitle),
                    color: m.accent,
                    size: 13.0,
                    bold: true,
                    align: HudAlign::Center,
                });
                scene.hud_text(HudText {
                    x: cx + 0.113,
                    y: 0.455,
                    text: mdesc.into(),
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
                    tr(self.lang, "Мутировать", "Mutate"),
                    HitAction::Custom(10 + i as u32),
                    m.accent,
                    active,
                );
            }
        } else if self.phase == Phase::Start {
            let lines = vec![
                tr(self.lang, "• [1-4 / Клик] Выбери штамм: Фаланга, Вирус, Митоз или Титан", "• [1-4 / Click] Pick strain: Phalanx, Virus, Mitosis, or Titan").into(),
                tr(self.lang, "• [Space] Высади подкрепление в биолюминесцентную чашку Петри", "• [Space] Spawn bio-cells into the 3D illuminated petri dish").into(),
                tr(self.lang, "• Собирай синергии и выбирай мутации между 8 волнами патогенов!", "• Trigger colony synergies & draft mutations across 8 pathogen waves!").into(),
            ];
            draw_modal_card(
                scene,
                self.th,
                "AUTOWAR // CELL",
                tr(self.lang, "3D биолюминесцентный автобаттлер клеток в чашке Петри", "3D bioluminescent petri-dish cellular auto-battler"),
                &lines,
                self.th.good,
                tr(self.lang, "Начать волну 1 [Space]", "Start Wave 1 [Space]"),
                HitAction::Key(Key::Space),
            );
        } else if self.phase == Phase::Victory || self.phase == Phase::GameOver {
            let won = self.phase == Phase::Victory;
            let subtitle = if self.lang == Lang::Ru {
                self.cause_ru.clone()
            } else if won {
                "Your evolved strain conquered all 8 pathogen waves!".into()
            } else {
                format!("Pathogens overwhelmed your colony on Wave {}/{}.", self.wave, MAX_WAVES)
            };
            let lines = vec![format!(
                "{}: {}/{} · {}: {} · {}: {}",
                tr(self.lang, "Волна", "Wave"),
                self.wave,
                MAX_WAVES,
                tr(self.lang, "Счёт", "Score"),
                fmt_num(self.score),
                tr(self.lang, "Рекорд", "Best"),
                fmt_num(self.best)
            )];
            draw_modal_card(
                scene,
                self.th,
                if won {
                    tr(self.lang, "ШТАММ-ДОМИНАНТ!", "APEX STRAIN!")
                } else {
                    tr(self.lang, "КОЛОНИЯ ПОГЛОЩЕНА", "COLONY CONSUMED")
                },
                &subtitle,
                &lines,
                if won { self.th.gold } else { self.th.bad },
                tr(self.lang, "Новый штамм [Space]", "New Strain [Space]"),
                HitAction::Key(Key::Space),
            );
        } else if self.help_open {
            let lines = vec![
                tr(self.lang, "• Клетки сражаются автоматически — копи БИО и высаживай подкрепление [Space].", "• Cells battle automatically — charge Biomass & drop reinforcements [Space].").into(),
                tr(self.lang, "• Синергии: 2+ Фаланги (Щит), 3+ Вируса (Рой), 2+ Митоза (+БИО), 1+ Титан (+Урон).", "• Synergies: 2+ Phalanx (Shield), 3+ Virus (Swarm), 2+ Mitosis (+Bio), 1+ Titan (+Dmg).").into(),
                tr(self.lang, "• [+/-] Зум камеры · Кликай юнитов и мутации мышью.", "• [+/-] Camera zoom · Click strains and mutations directly.").into(),
            ];
            draw_modal_card(
                scene,
                self.th,
                tr(self.lang, "ПРАВИЛА: AUTOWAR // CELL", "RULES: AUTOWAR // CELL"),
                tr(self.lang, "Эволюция и синергии колонии", "Colony evolution & synergies"),
                &lines,
                self.th.good,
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

pub fn create_autowar_cell(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(AutowarCellGame::new(w, h))
}
