//! ASHEN COLONY — Zoomed-out 32/64-bit HD arctic frost bunker cutaway survival strategy!
//! Northern aurora borealis, jagged snow-capped mountains, watchtower searchlight, smoking steel chimney,
//! roaring central Steam Generator with radial thermal glow & Steam Overdrive [X], 4 richly illustrated HD decks
//! (Living Quarters, Hydroponic Greenhouse, Coal Mine, Medbay & HQ) with parka-clad HD workers & Russian decrees!

use crate::audio::{Sfx, SfxKind};
use crate::engine::builders::{CardHud, World3D};
use crate::engine::canvas::PixelCanvas;
use crate::engine::hd::{draw_hd_brazier_fire, draw_hd_worker, HD_OUTLINE};
use crate::engine::hd_atlas::{fill_tiled_hd, TileId};
use crate::engine::lighting::{MaterialRamp, PointLight, ShadowCaster, Vec3};
use crate::engine::mesh3d::{mesh_box, mesh_sphere};
use crate::engine::scene::{AsciiScene, Camera3D, HudAlign, HudBox, HudText};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_here_marker, draw_start_card,
    draw_top_stats, draw_turn_banner, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::strategy::{
    draw_bar_hd, draw_hud_bar, draw_modal_card, emit_3d_glyph, emit_3d_line, emit_3d_ring,
    handle_zoom_key, step_zoom, wrap_text, Stage,
};
use crate::i18n::{tr, Lang};
use crate::input::{HitAction, HitRegion};
use crate::term::Key;

const TOTAL_DAYS: usize = 12;
const EXT_TEMPS: [i32; TOTAL_DAYS] = [-45, -48, -52, -55, -60, -65, -70, -72, -78, -82, -86, -90];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Start,
    Playing,
    Victory,
    GameOver,
}

#[derive(Clone, Copy)]
struct Decree {
    id: u8,
    title: &'static str,
    effect: &'static str,
    d_coal: i32,
    d_food: i32,
    d_hope: i32,
    d_insul: i32,
    d_pop: i32,
    accent: Rgb,
}

const DECREE_POOL: &[Decree] = &[
    Decree {
        id: 0,
        title: "Ударная смена в шахте",
        effect: "+30 Угля, -7% Надежды",
        d_coal: 30,
        d_food: 0,
        d_hope: -7,
        d_insul: 0,
        d_pop: 0,
        accent: rgb(236, 178, 82),
    },
    Decree {
        id: 1,
        title: "Горячий паёк и теплица",
        effect: "+24 Еды, +8% Надежды, -6 Угля",
        d_coal: -6,
        d_food: 24,
        d_hope: 8,
        d_insul: 0,
        d_pop: 0,
        accent: rgb(104, 214, 152),
    },
    Decree {
        id: 2,
        title: "Утепление переборок",
        effect: "+8°C тепла навсегда, -12 Угля, -6 Еды",
        d_coal: -12,
        d_food: -6,
        d_hope: 3,
        d_insul: 8,
        d_pop: 0,
        accent: rgb(118, 214, 236),
    },
    Decree {
        id: 3,
        title: "Медблок и лекарства",
        effect: "+14% Надежды, +3 Жителя, -8 Еды",
        d_coal: 0,
        d_food: -8,
        d_hope: 14,
        d_insul: 0,
        d_pop: 3,
        accent: rgb(126, 224, 186),
    },
    Decree {
        id: 4,
        title: "Вылазка к складам",
        effect: "+24 Угля, +14 Еды, -6% Надежды",
        d_coal: 24,
        d_food: 14,
        d_hope: -6,
        d_insul: 0,
        d_pop: 0,
        accent: rgb(242, 206, 112),
    },
    Decree {
        id: 5,
        title: "Вечер у очага",
        effect: "+16% Надежды, -8 Угля",
        d_coal: -8,
        d_food: 0,
        d_hope: 16,
        d_insul: 0,
        d_pop: 0,
        accent: rgb(238, 162, 92),
    },
    Decree {
        id: 6,
        title: "Гидропоника 24/7",
        effect: "+30 Еды, -6% Надежды",
        d_coal: 0,
        d_food: 30,
        d_hope: -6,
        d_insul: 0,
        d_pop: 0,
        accent: rgb(116, 218, 148),
    },
    Decree {
        id: 7,
        title: "Глубокий забой",
        effect: "+36 Угля, -10 Еды",
        d_coal: 36,
        d_food: -10,
        d_hope: 0,
        d_insul: 0,
        d_pop: 0,
        accent: rgb(228, 174, 88),
    },
    Decree {
        id: 8,
        title: "Продувка турбин котла",
        effect: "Сброс стресса котла до 0%, +16 Угля, +6% Надежды",
        d_coal: 16,
        d_food: 0,
        d_hope: 6,
        d_insul: 0,
        d_pop: 0,
        accent: rgb(138, 208, 242),
    },
];

struct SnowFlake {
    x: f32,
    y: f32,
    spd: f32,
    bright: f32,
    streak: f32,
}

struct Worker {
    deck: usize, // 0=UL(Жилой), 1=UR(Теплица), 2=LL(Шахта), 3=LR(Медблок)
    pos: f32,    // 0.14..0.86 within deck width
    dir: f32,
    spd: f32,
    phase: f32,
    carrying: bool,
}

struct AshenColonyGame {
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

    day: usize,    // 1..=12
    throttle: i32, // 1..=4
    overdrive: bool,
    coal: i32,
    food: i32,
    hope: i32, // 0..=100
    colonists: i32,
    insulation_c: i32,
    gen_stress: i32, // 0..=100

    daily_decrees: [Decree; 3],
    selected_decree: usize,
    day_anim_t: f32,

    snow: Vec<SnowFlake>,
    workers: Vec<Worker>,
    particles: ParticlePool,
    popups: PopupManager,

    status_ru: String,
    cause_ru: String,
    tip_ru: String,
}

impl AshenColonyGame {
    fn new(w: usize, h: usize) -> Self {
        let mut rng = Rng::from_time();
        let mut snow = Vec::with_capacity(140);
        for _ in 0..140 {
            snow.push(SnowFlake {
                x: rng.f32(),
                y: rng.f32(),
                spd: rng.range_f32(0.18, 0.62),
                bright: rng.range_f32(0.45, 1.0),
                streak: rng.range_f32(2.0, 5.5),
            });
        }
        let mut workers = Vec::with_capacity(8);
        for deck in 0..4 {
            for k in 0..2 {
                workers.push(Worker {
                    deck,
                    pos: if k == 0 { 0.28 } else { 0.72 },
                    dir: if k == 0 { 1.0 } else { -1.0 },
                    spd: rng.range_f32(0.11, 0.21),
                    phase: rng.range_f32(0.0, std::f32::consts::TAU),
                    carrying: deck == 2 || (deck == 1 && k == 0),
                });
            }
        }
        let mut g = Self {
            w,
            h,
            th: THEMES[4], // Arctic Mist default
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
            day: 1,
            throttle: 2,
            overdrive: false,
            coal: 58,
            food: 46,
            hope: 78,
            colonists: 40,
            insulation_c: 6,
            gen_stress: 0,
            daily_decrees: [DECREE_POOL[0], DECREE_POOL[1], DECREE_POOL[2]],
            selected_decree: 0,
            day_anim_t: 0.0,
            snow,
            workers,
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
            status_ru: "Настрой печь [↑/↓], Форсаж пара [X], выбери указ [1-3 / ←→] и жми [Space]!".into(),
            cause_ru: String::new(),
            tip_ru: String::new(),
        };
        g.roll_decrees();
        g
    }

    fn restart(&mut self) {
        self.phase = Phase::Playing;
        self.ever_played = true;
        self.score = 0;
        self.day = 1;
        self.throttle = 2;
        self.overdrive = false;
        self.coal = 58;
        self.food = 46;
        self.hope = 78;
        self.colonists = 40;
        self.insulation_c = 6;
        self.gen_stress = 0;
        self.day_anim_t = 0.0;
        self.particles.clear();
        self.popups.clear();
        self.roll_decrees();
        self.status_ru = "День 1/12: снаружи -45°C. Следи за теплом, стрессом котла и указами!".into();
    }

    fn ext_temp(&self) -> i32 {
        EXT_TEMPS[(self.day.saturating_sub(1)).min(TOTAL_DAYS - 1)]
    }

    fn throttle_heat_c(throttle: i32) -> i32 {
        match throttle {
            1 => 32,
            2 => 48,
            3 => 64,
            _ => 80,
        }
    }

    fn throttle_coal_cost(throttle: i32) -> i32 {
        match throttle {
            1 => 10,
            2 => 18,
            3 => 28,
            _ => 40,
        }
    }

    fn throttle_name(throttle: i32) -> &'static str {
        match throttle {
            1 => "ЭКОНОМ",
            2 => "НОРМА",
            3 => "МАКС",
            _ => "АВАРИЙН.",
        }
    }

    fn throttle_name_lang(throttle: i32, lang: Lang) -> &'static str {
        match throttle {
            1 => tr(lang, "ЭКОНОМ", "ECO"),
            2 => tr(lang, "НОРМА", "NORM"),
            3 => tr(lang, "МАКС", "HIGH"),
            _ => tr(lang, "АВАРИЙН.", "OVER"),
        }
    }

    fn decree_copy(id: u8, lang: Lang) -> (&'static str, &'static str) {
        match id {
            0 => (
                tr(lang, "Ударная смена", "Mine Shift"),
                tr(lang, "+30 Угля, -7% Над.", "+30 Coal, -7% Hope"),
            ),
            1 => (
                tr(lang, "Горячий паёк", "Hot Rations"),
                tr(lang, "+24 Еды, +8% Над., -6 Уг.", "+24 Food, +8% Hope, -6 Coal"),
            ),
            2 => (
                tr(lang, "Утепление стен", "Bulkhead Insul."),
                tr(lang, "+8°C навсегда, -12 Уг., -6 Ед.", "+8°C perm., -12 Coal, -6 Food"),
            ),
            3 => (
                tr(lang, "Медблок", "Medbay Care"),
                tr(lang, "+14% Над., +3 Жит., -8 Ед.", "+14% Hope, +3 Pop, -8 Food"),
            ),
            4 => (
                tr(lang, "Вылазка к складам", "Supply Raid"),
                tr(lang, "+24 Уг., +14 Ед., -6% Над.", "+24 Coal, +14 Food, -6% Hope"),
            ),
            5 => (
                tr(lang, "Вечер у очага", "Hearth Night"),
                tr(lang, "+16% Над., -8 Угля", "+16% Hope, -8 Coal"),
            ),
            6 => (
                tr(lang, "Гидропоника 24/7", "Hydroponics 24/7"),
                tr(lang, "+30 Еды, -6% Над.", "+30 Food, -6% Hope"),
            ),
            7 => (
                tr(lang, "Глубокий забой", "Deep Seam"),
                tr(lang, "+36 Угля, -10 Еды", "+36 Coal, -10 Food"),
            ),
            _ => (
                tr(lang, "Продувка турбин", "Purge Turbines"),
                tr(lang, "Стресс 0%, +16 Уг., +6% Над.", "Stress 0%, +16 Coal, +6% Hope"),
            ),
        }
    }

    fn inner_temp(&self) -> i32 {
        let gen_heat = if self.coal > 0 {
            Self::throttle_heat_c(self.throttle) + if self.overdrive { 22 } else { 0 }
        } else {
            8
        };
        self.ext_temp() + gen_heat + self.insulation_c
    }

    fn base_coal_prod(&self) -> i32 {
        (12 + self.colonists / 6).max(8)
    }

    fn base_food_prod(&self) -> i32 {
        (9 + self.colonists / 10).max(6)
    }

    fn daily_food_need(&self) -> i32 {
        (self.colonists / 4).max(6)
    }

    fn roll_decrees(&mut self) {
        let mut pool: Vec<Decree> = DECREE_POOL.to_vec();
        self.rng.shuffle(&mut pool);
        let mut chosen = Vec::with_capacity(3);
        if let Some(p) = pool.iter().position(|d| d.d_coal >= 20) {
            chosen.push(pool.remove(p));
        }
        if let Some(p) = pool.iter().position(|d| d.d_food >= 20 || d.d_hope >= 12) {
            chosen.push(pool.remove(p));
        }
        while chosen.len() < 3 && !pool.is_empty() {
            chosen.push(pool.remove(0));
        }
        self.daily_decrees = [chosen[0], chosen[1], chosen[2]];
        self.selected_decree = 0;
    }

    fn toggle_overdrive(&mut self, sfx: &mut Sfx) {
        self.overdrive = !self.overdrive;
        if self.overdrive {
            sfx.play(SfxKind::Boost);
            self.popups.push(
                (self.w as f32) * 0.50,
                7.0,
                "ФОРСАЖ ПАРА ВКЛ! +22°C",
                self.th.bg,
                rgb(252, 148, 66),
            );
            self.status_ru = format!(
                "ФОРСАЖ ПАРА ВКЛЮЧЁН (+22°C без угля, но +36% стресса котла/д)! В бункере: {}°C",
                self.inner_temp()
            );
        } else {
            sfx.play(SfxKind::Select);
            self.popups.push(
                (self.w as f32) * 0.50,
                7.0,
                "ФОРСАЖ ПАРА ВЫКЛ",
                self.th.bg,
                self.th.accent2,
            );
            self.status_ru = format!(
                "Форсаж пара отключён — давление спадает. В бункере: {}°C",
                self.inner_temp()
            );
        }
    }

    fn advance_day(&mut self, sfx: &mut Sfx) {
        let dec = self.daily_decrees[self.selected_decree.min(2)];
        self.day_anim_t = 0.65;

        // Apply selected decree
        self.coal += dec.d_coal;
        self.food += dec.d_food;
        self.hope = (self.hope + dec.d_hope).clamp(0, 100);
        self.insulation_c = (self.insulation_c + dec.d_insul).min(38);
        self.colonists = (self.colonists + dec.d_pop).clamp(0, 48);
        if dec.id == 8 {
            self.gen_stress = 0;
        }

        // Daily production & consumption
        let coal_in = self.base_coal_prod();
        let coal_out = Self::throttle_coal_cost(self.throttle);
        let food_in = self.base_food_prod();
        let food_out = self.daily_food_need();

        self.coal += coal_in - coal_out;
        self.food += food_in - food_out;

        // Boiler stress from Steam Overdrive and Level 4 throttle
        let mut stress_delta = 0i32;
        if self.overdrive {
            stress_delta += 36;
        }
        if self.throttle == 4 {
            stress_delta += 28;
        }
        if stress_delta > 0 {
            self.gen_stress = (self.gen_stress + stress_delta).min(100);
        } else {
            self.gen_stress = (self.gen_stress - 25).max(0);
        }

        let mut crisis_msg = String::new();
        if self.gen_stress >= 100 {
            self.gen_stress = 45;
            self.overdrive = false;
            if self.throttle == 4 {
                self.throttle = 2;
            }
            self.coal = (self.coal - 12).max(0);
            self.hope = (self.hope - 10).max(0);
            self.colonists = (self.colonists - 2).max(0);
            crisis_msg = "⚠ ПРОРЫВ ПАРОВОГО КОТЛА! Аварийный сброс (-12 угля, -2 жит., форсаж откл.)!".into();
            sfx.play(SfxKind::Crash);
        }

        let out_of_coal = self.coal <= 0;
        if out_of_coal {
            self.coal = 0;
            self.overdrive = false;
        }

        // Thermal check
        let in_temp = self.inner_temp();
        if out_of_coal || in_temp < -18 {
            let freeze_loss = if out_of_coal { 8 } else if in_temp < -32 { 6 } else { 3 };
            self.colonists = (self.colonists - freeze_loss).max(0);
            self.hope = (self.hope - if out_of_coal { 18 } else { 11 }).max(0);
            crisis_msg = format!(
                "❄ ОБМОРОЖЕНИЕ ({}°C)! Потеряно жителей: {}, надежда падает!",
                in_temp, freeze_loss
            );
            sfx.play(SfxKind::Hit);
        } else if in_temp >= -6 {
            self.hope = (self.hope + 4).min(100);
        }

        // Hunger check
        if self.food < 0 {
            self.food = 0;
            self.colonists = (self.colonists - 4).max(0);
            self.hope = (self.hope - 12).max(0);
            crisis_msg = "⚠ ГОЛОД В БУНКЕРЕ! Не хватило пайков (-4 жителя, -12% надежды)!".into();
            sfx.play(SfxKind::Hit);
        }

        // Daily survival score + tactile sparks
        let day_pts = 150 + self.colonists as i64 * 4 + self.hope as i64 * 2 + if self.overdrive { 40 } else { 0 };
        self.score += day_pts;
        self.best = self.best.max(self.score);

        self.particles.burst(
            &mut self.rng,
            (self.w as f32) * 0.50,
            (self.h as f32) * 0.62,
            18,
            26.0,
            rgb(252, 206, 98),
            rgb(228, 108, 56),
            -16.0,
        );
        self.popups.push(
            (self.w as f32) * 0.50,
            6.0,
            format!("ДЕНЬ {} ПЕРЕЖИТ! +{}", self.day, day_pts),
            self.th.bg,
            self.th.gold,
        );

        // Defeat checks
        if self.colonists <= 0 {
            self.phase = Phase::GameOver;
            self.cause_ru = format!("Колония вымерла на дне {}/{} при {}°C!", self.day, TOTAL_DAYS, self.ext_temp());
            self.tip_ru = "Совет: включай Форсаж пара [X] в пик бури (-80°C..-90°C) и утепляй переборки!".into();
            sfx.play(SfxKind::Crash);
            return;
        }
        if self.hope <= 0 {
            self.phase = Phase::GameOver;
            self.cause_ru = format!("Бунт в бункере на дне {}/{} — надежда упала до 0%!", self.day, TOTAL_DAYS);
            self.tip_ru = "Совет: чередуй ударные смены с горячим пайком, медблоком или вечером у очага!".into();
            sfx.play(SfxKind::Crash);
            return;
        }

        // Victory check!
        if self.day >= TOTAL_DAYS {
            let win_bonus = 850 + self.colonists as i64 * 25 + self.hope as i64 * 8;
            self.score += win_bonus;
            self.best = self.best.max(self.score);
            self.phase = Phase::Victory;
            self.cause_ru = format!(
                "ВЕЛИКАЯ СТУЖА ОТСТУПИЛА! Спасено жителей: {}, надежда: {}%!",
                self.colonists, self.hope
            );
            self.tip_ru = "Наступает рассвет! Нажми [Space], чтобы возглавить колонию ещё раз.".into();
            sfx.play(SfxKind::Win);
            return;
        }

        self.day += 1;
        self.roll_decrees();
        sfx.play(SfxKind::Confirm);
        if !crisis_msg.is_empty() {
            self.status_ru = crisis_msg;
        } else {
            self.status_ru = format!(
                "День {}/{}: снаружи {}°C, в бункере {}°C. Принят указ «{}»!",
                self.day,
                TOTAL_DAYS,
                self.ext_temp(),
                self.inner_temp(),
                dec.title
            );
        }
    }

    fn draw_surface_world(&self, canvas: &mut PixelCanvas, y0: i32, ground_y: i32, bk_cx: i32, bk_w: i32) {
        let hdw = canvas.hdw as i32;
        let surf_h = (ground_y - y0).max(8);

        // 1. Arctic sky gradient (warm golden aurora dawn on Victory!)
        let (sky_top, sky_mid, sky_bot) = if self.phase == Phase::Victory {
            (rgb(28, 38, 66), rgb(96, 68, 86), rgb(214, 146, 86))
        } else {
            let storm_t = ((-self.ext_temp() - 45) as f32 / 45.0).clamp(0.0, 1.0);
            (
                lerp_rgb(rgb(8, 14, 28), rgb(5, 9, 18), storm_t),
                lerp_rgb(rgb(14, 26, 44), rgb(11, 18, 32), storm_t),
                lerp_rgb(rgb(30, 50, 74), rgb(22, 34, 54), storm_t),
            )
        };
        let mid_y = y0 + surf_h / 2;
        canvas.fill_rect_grad_v_hd(0, y0, hdw, mid_y - y0, sky_top, sky_mid);
        canvas.fill_rect_grad_v_hd(0, mid_y, hdw, ground_y - mid_y, sky_mid, sky_bot);

        // Crisp arctic stars in upper sky
        let stars = (hdw / 14).clamp(16, 46);
        for i in 0..stars {
            let sx = (i * 97 + 23) % hdw.max(1);
            let sy = y0 + 1 + ((i * 37 + 7) % (surf_h / 2).max(2));
            let tw = 0.45 + 0.55 * (self.t * 2.1 + i as f32 * 1.4).sin().abs();
            canvas.set_hd(sx, sy, lerp_rgb(sky_top, rgb(224, 238, 252), tw * 0.72));
        }

        // 2. Northern Aurora Borealis curtains (shimmering emerald-cyan-violet ribbons!)
        if surf_h >= 12 && self.phase != Phase::Victory {
            let aur_h = (surf_h * 52 / 100).max(4);
            let step = (hdw / 90).max(2);
            let mut ax = 0;
            while ax < hdw {
                let fx = ax as f32 / hdw.max(1) as f32;
                let wave = (fx * 7.5 + self.t * 0.65).sin() * 0.5 + (fx * 13.0 - self.t * 0.42).cos() * 0.35;
                let ribbon_y = y0 + 2 + ((wave * 0.5 + 0.5) * (aur_h as f32 * 0.55)) as i32;
                let intensity = (0.35 + 0.45 * (fx * 5.0 - self.t * 0.5).sin().abs()) * (1.0 - (fx - 0.5).abs() * 0.6);
                let col_top = lerp_rgb(rgb(48, 232, 168), rgb(138, 108, 236), (fx * 2.0 + self.t * 0.12).sin().abs());
                let col_bot = rgb(72, 224, 212);
                let cur_h = (aur_h / 2).clamp(3, 9);
                for dy in 0..cur_h {
                    let f = dy as f32 / cur_h.max(1) as f32;
                    let c = lerp_rgb(col_bot, col_top, f);
                    let a = intensity * (1.0 - f) * 0.42;
                    for dx in 0..step {
                        canvas.add_hd(ax + dx, ribbon_y + dy, c, a);
                    }
                }
                ax += step;
            }
        }

        // 3. Distant jagged snow-capped mountain range (2 parallax layers!)
        let far_peaks: &[(f32, f32)] = &[
            (0.0, 0.25), (0.08, 0.68), (0.16, 0.34), (0.25, 0.84), (0.34, 0.42),
            (0.44, 0.72), (0.56, 0.36), (0.68, 0.88), (0.78, 0.46), (0.89, 0.76), (1.0, 0.30),
        ];
        for win in far_peaks.windows(2) {
            let x0 = win[0].0 * hdw as f32;
            let x1 = win[1].0 * hdw as f32;
            let xm = (x0 + x1) * 0.5;
            let h_peak = (win[0].1.max(win[1].1) * surf_h as f32 * 0.72).max(4.0);
            let py = (ground_y as f32 - h_peak).max(y0 as f32 + 1.0);
            let mtn = [(x0, ground_y as f32), (xm, py), (x1, ground_y as f32)];
            canvas.fill_poly_grad_hd(&mtn, rgb(66, 92, 122), rgb(24, 38, 58), None);
            // Bright moonlit snow cap on left windward ridge!
            let cap_y = py + (ground_y as f32 - py) * 0.38;
            let cap_xl = xm - (xm - x0) * 0.38;
            let cap_xr = xm + (x1 - xm) * 0.26;
            let cap = [(xm, py), (cap_xr, cap_y), (xm - 2.0, cap_y - 1.5), (cap_xl, cap_y)];
            canvas.fill_poly_grad_hd(&cap, rgb(228, 240, 252), rgb(146, 178, 206), None);
        }

        // 4. Arctic Watchtower on the left snow ridge with sweeping searchlight cone!
        let wt_x = (bk_cx - bk_w / 3).clamp(24, (hdw - 30).max(24));
        let wt_h = (surf_h * 66 / 100).clamp(8, 22);
        let wt_top = ground_y - wt_h;
        // Sweeping volumetric searchlight beam
        let sweep = (self.t * 0.85).sin();
        let beam_x = wt_x as f32 - 18.0 + sweep * 38.0;
        let beam_y = (wt_top + 2) as f32 - 2.0;
        for step_i in 1..=6 {
            let f = step_i as f32 / 6.0;
            let gx = wt_x as f32 + (beam_x - wt_x as f32) * f * 1.4;
            let gy = (wt_top + 2) as f32 + (beam_y - wt_top as f32) * f;
            canvas.radial_glow_hd(gx as i32, gy as i32, (6.0 + f * 16.0) as i32, (3.0 + f * 6.0) as i32, rgb(198, 228, 248), (1.0 - f * 0.7) * 0.18);
        }
        // Steel lattice legs & cross braces
        let leg_col = rgb(72, 86, 104);
        canvas.line_hd(wt_x - 6, ground_y, wt_x - 3, wt_top + 4, leg_col);
        canvas.line_hd(wt_x + 6, ground_y, wt_x + 3, wt_top + 4, leg_col);
        canvas.line_hd(wt_x - 5, ground_y - wt_h / 3, wt_x + 4, wt_top + 5, rgb(52, 64, 80));
        canvas.line_hd(wt_x + 5, ground_y - wt_h / 3, wt_x - 4, wt_top + 5, rgb(52, 64, 80));
        // Watchtower cabin + sloped snow roof + warm lantern window
        canvas.fill_rect_grad_h_hd(wt_x - 5, wt_top + 1, 10, 4, rgb(84, 96, 114), rgb(44, 52, 66));
        canvas.stroke_rect_hd(wt_x - 5, wt_top + 1, 10, 4, HD_OUTLINE);
        let roof = [(wt_x as f32 - 8.0, (wt_top + 1) as f32), (wt_x as f32, (wt_top - 2) as f32), (wt_x as f32 + 8.0, (wt_top + 1) as f32)];
        canvas.fill_poly_grad_hd(&roof, rgb(228, 240, 250), rgb(138, 168, 194), Some(HD_OUTLINE));
        canvas.fill_rect_hd(wt_x - 2, wt_top + 2, 4, 2, rgb(252, 214, 108));
        canvas.radial_glow_hd(wt_x, wt_top + 3, 10, 5, rgb(250, 196, 92), 0.25);

        // Right-side cold weather radar/beacon antenna on snow ridge
        let ant_x = (bk_cx + bk_w / 3).clamp(30, (hdw - 24).max(30));
        let ant_h = (surf_h * 52 / 100).clamp(6, 16);
        canvas.line_hd(ant_x, ground_y, ant_x, ground_y - ant_h, rgb(92, 108, 128));
        canvas.line_hd(ant_x - 4, ground_y - ant_h + 3, ant_x + 4, ground_y - ant_h + 3, rgb(124, 146, 168));
        if (self.t * 3.0).sin() > 0.1 {
            canvas.set_hd(ant_x, ground_y - ant_h, rgb(246, 96, 108));
            canvas.radial_glow_hd(ant_x, ground_y - ant_h, 6, 3, rgb(246, 96, 108), 0.32);
        }

        // 5. Smoking 32-bit shaded steel chimney rising above central generator!
        let stack_w = (bk_w / 18).clamp(8, 22);
        let stack_h = (surf_h * 76 / 100).clamp(8, 24);
        let st_x0 = bk_cx - stack_w / 2;
        let st_y0 = ground_y - stack_h;
        canvas.fill_rect_grad_h_hd(st_x0, st_y0, stack_w, stack_h + 3, rgb(114, 126, 142), rgb(44, 52, 64));
        canvas.stroke_rect_hd(st_x0, st_y0, stack_w, stack_h + 3, HD_OUTLINE);
        // Iron flange collars & glowing furnace vent
        canvas.fill_rect_hd(st_x0 - 2, st_y0, stack_w + 4, 2, rgb(134, 148, 166));
        canvas.fill_rect_hd(st_x0 - 1, st_y0 + stack_h / 2, stack_w + 2, 1, rgb(94, 106, 122));
        if self.overdrive || self.throttle >= 3 {
            let glow_c = if self.overdrive { rgb(252, 134, 62) } else { rgb(236, 158, 72) };
            canvas.fill_rect_hd(st_x0 + 2, st_y0 + 2, (stack_w - 4).max(2), 2, glow_c);
            canvas.radial_glow_hd(bk_cx, st_y0, stack_w + 8, 6, glow_c, if self.overdrive { 0.45 } else { 0.22 });
        }

        // Volumetric drifting coal smoke & steam plumes!
        let puffs = 4 + self.throttle as usize * 2 + if self.overdrive { 4 } else { 0 };
        for p in 0..puffs {
            let phase = (self.t * (0.75 + self.throttle as f32 * 0.22) + p as f32 / puffs as f32) % 1.0;
            let px = bk_cx - (phase * 48.0) as i32 - (phase * phase * 18.0) as i32;
            let py = (st_y0 - 2 - (phase * (surf_h as f32 * 0.42)) as i32).max(y0 + 1);
            let rx = (4.0 + phase * 11.0) as i32;
            let ry = (2.0 + phase * 4.2) as i32;
            let base_c = if self.overdrive {
                lerp_rgb(rgb(242, 186, 132), rgb(96, 114, 136), phase)
            } else {
                lerp_rgb(rgb(184, 198, 214), rgb(64, 78, 98), phase)
            };
            canvas.fill_ellipse_hd(px, py, rx, ry, base_c);
            if self.overdrive && phase < 0.45 {
                canvas.set_hd(px + ((p as i32 * 3) % 5) - 2, py, rgb(255, 212, 118));
            }
        }

        // 6. Sculpted Snowdrifts along ground line
        let drift_l = [
            (0.0, ground_y as f32 + 2.0),
            (0.0, (ground_y - 3) as f32),
            (hdw as f32 * 0.18, (ground_y - 5) as f32),
            (hdw as f32 * 0.36, (ground_y - 2) as f32),
            (hdw as f32 * 0.50, (ground_y - 1) as f32),
            (hdw as f32 * 0.68, (ground_y - 4) as f32),
            (hdw as f32 * 0.86, (ground_y - 5) as f32),
            (hdw as f32, (ground_y - 2) as f32),
            (hdw as f32, ground_y as f32 + 2.0),
        ];
        canvas.fill_poly_grad_hd(&drift_l, rgb(228, 240, 250), rgb(146, 178, 206), None);
        canvas.fill_rect_hd(0, ground_y, hdw, 2, rgb(176, 204, 224));
    }

    fn draw_room_interior(
        &self,
        canvas: &mut PixelCanvas,
        di: usize,
        x0: i32,
        y0: i32,
        w: i32,
        h: i32,
        warmth: f32,
    ) {
        if w < 12 || h < 8 {
            return;
        }
        // Base wall gradient tinted by room archetype + ambient warmth
        let (wall_top, wall_bot, floor_col) = match di {
            0 => (
                lerp_rgb(rgb(26, 36, 54), rgb(64, 48, 38), warmth),
                lerp_rgb(rgb(18, 26, 40), rgb(44, 34, 28), warmth),
                rgb(66, 52, 42),
            ),
            1 => (
                lerp_rgb(rgb(22, 34, 52), rgb(34, 56, 62), warmth),
                lerp_rgb(rgb(16, 24, 38), rgb(24, 42, 46), warmth),
                rgb(46, 58, 66),
            ),
            2 => (
                lerp_rgb(rgb(22, 26, 36), rgb(46, 38, 34), warmth),
                lerp_rgb(rgb(14, 16, 24), rgb(30, 26, 24), warmth),
                rgb(44, 44, 52),
            ),
            _ => (
                lerp_rgb(rgb(24, 38, 52), rgb(46, 58, 70), warmth),
                lerp_rgb(rgb(18, 28, 42), rgb(32, 44, 54), warmth),
                rgb(54, 66, 78),
            ),
        };
        canvas.fill_rect_grad_v_hd(x0, y0, w, h, wall_top, wall_bot);

        // Floor deck riveted steel plating (PixelLab BunkerSnow lower tileset!)
        let floor_y = y0 + h - 3;
        canvas.fill_rect_hd(x0, floor_y, w, 3, floor_col);
        fill_tiled_hd(canvas, x0, floor_y, w, 3, TileId::BunkerSnow, false, 0, 0, 0.85, 0.55);
        canvas.fill_rect_hd(x0, floor_y, w, 1, lerp_rgb(floor_col, rgb(164, 182, 198), 0.35));

        // Thermal steam radiator pipe along upper back wall of every room!
        let pipe_col = if self.overdrive {
            rgb(252, 152, 74)
        } else if self.coal > 0 {
            lerp_rgb(rgb(104, 120, 138), rgb(232, 146, 68), warmth)
        } else {
            rgb(84, 114, 142)
        };
        canvas.fill_rect_hd(x0 + 2, y0 + 4, w - 4, 2, pipe_col);

        match di {
            0 => {
                // LIVING QUARTERS: wooden bunk beds + warm hanging brass lamps!
                let bunks = (w / 34).clamp(2, 4);
                let step = w / (bunks + 1).max(1);
                for k in 0..bunks {
                    let bx = x0 + step * (k + 1) - 10;
                    if bx + 20 < x0 + w - 2 {
                        let bh = (h / 2).clamp(6, 12);
                        let by = floor_y - bh;
                        // Wooden posts
                        canvas.fill_rect_hd(bx, by, 2, bh, rgb(124, 82, 48));
                        canvas.fill_rect_hd(bx + 18, by, 2, bh, rgb(124, 82, 48));
                        // Upper & lower mattresses + cozy quilts + pillows
                        canvas.fill_rect_grad_h_hd(bx + 2, by + 2, 16, 2, rgb(198, 124, 78), rgb(156, 86, 52));
                        canvas.fill_rect_hd(bx + 2, by + 1, 4, 2, rgb(236, 232, 220));
                        canvas.fill_rect_grad_h_hd(bx + 2, floor_y - 3, 16, 2, rgb(116, 164, 184), rgb(78, 118, 142));
                        canvas.fill_rect_hd(bx + 14, floor_y - 4, 4, 2, rgb(236, 232, 220));
                        // Hanging warm brass lamp casting golden glow!
                        let lx = bx + 10;
                        let ly = y0 + 5;
                        canvas.line_hd(lx, y0 + 1, lx, ly, rgb(134, 120, 92));
                        canvas.fill_rect_hd(lx - 2, ly, 4, 2, rgb(252, 214, 114));
                        canvas.radial_glow_hd(lx, ly + 2, 16, 9, rgb(250, 198, 96), 0.24 * warmth.max(0.35));
                    }
                }
            }
            1 => {
                // HYDROPONIC GREENHOUSE: violet-cyan UV grow lights + leafy green plant beds!
                let beds = (w / 36).clamp(2, 4);
                let step = w / (beds + 1).max(1);
                for k in 0..beds {
                    let gx = x0 + step * (k + 1) - 11;
                    if gx + 22 < x0 + w - 2 {
                        // UV grow light fixture & violet-cyan volumetric beam
                        let ly = y0 + 6;
                        canvas.fill_rect_hd(gx + 2, ly, 18, 2, rgb(196, 142, 252));
                        canvas.fill_rect_hd(gx + 5, ly + 1, 12, 1, rgb(138, 236, 252));
                        canvas.radial_glow_hd(gx + 11, ly + 5, 18, 10, rgb(164, 112, 246), 0.24);
                        canvas.radial_glow_hd(gx + 11, ly + 7, 14, 8, rgb(86, 224, 236), 0.16);
                        // Raised metallic hydroponic planter trough
                        let py = floor_y - 4;
                        canvas.fill_rect_grad_h_hd(gx, py, 22, 4, rgb(92, 110, 124), rgb(52, 64, 76));
                        canvas.stroke_rect_hd(gx, py, 22, 4, HD_OUTLINE);
                        // Lush leafy green plants & glowing berries
                        for p in 0..4 {
                            let px = gx + 3 + p * 5;
                            let sway = ((self.t * 2.2 + (k * 4 + p) as f32).sin() * 1.0) as i32;
                            canvas.fill_ellipse_hd(px + sway, py - 2, 4, 3, rgb(64, 178, 108));
                            canvas.fill_ellipse_hd(px + sway - 1, py - 3, 2, 2, rgb(124, 236, 152));
                        }
                    }
                }
            }
            2 => {
                // COAL MINE: dark rock seam, timber supports, steel rails & glowing coal ore cart!
                // Left coal vein wall
                let seam_w = (w / 5).clamp(8, 28);
                let seam = [
                    (x0 as f32, (y0 + 6) as f32),
                    ((x0 + seam_w) as f32, (y0 + 10) as f32),
                    ((x0 + seam_w - 4) as f32, (floor_y - 5) as f32),
                    ((x0 + seam_w + 2) as f32, floor_y as f32),
                    (x0 as f32, floor_y as f32),
                ];
                canvas.fill_poly_grad_hd(&seam, rgb(42, 44, 54), rgb(18, 20, 28), Some(HD_OUTLINE));
                // Gleaming coal crystals / amber ore veins
                for k in 0..4 {
                    let cx = x0 + 3 + (k * 5) % (seam_w - 4).max(2);
                    let cy = y0 + 9 + (k * 3) % (h - 14).max(2);
                    canvas.fill_rect_hd(cx, cy, 3, 2, rgb(238, 168, 72));
                }
                // Heavy timber mine arch supports
                let sup_cnt = (w / 32).clamp(2, 4);
                for s in 1..=sup_cnt {
                    let sx = x0 + (w * s) / (sup_cnt + 1);
                    canvas.fill_rect_grad_h_hd(sx - 1, y0 + 6, 3, floor_y - y0 - 6, rgb(128, 86, 48), rgb(74, 48, 26));
                    canvas.line_hd(sx - 5, y0 + 7, sx + 5, y0 + 7, rgb(116, 78, 44));
                }
                // Steel mine rails along floor!
                canvas.aa_line_hd((x0 + 4) as f32, (floor_y - 1) as f32, (x0 + w - 4) as f32, (floor_y - 1) as f32, rgb(174, 194, 212), 0.9);
                // 3D shaded coal ore cart rolling gently on rails
                let cart_x = x0 + w / 2 + ((self.t * 0.9).sin() * (w as f32 * 0.14)) as i32;
                let cart_y = floor_y - 7;
                // Glowing coal heap inside cart
                canvas.fill_ellipse_hd(cart_x, cart_y, 8, 3, rgb(34, 32, 38));
                canvas.fill_ellipse_hd(cart_x - 2, cart_y - 1, 4, 2, rgb(246, 152, 58));
                canvas.radial_glow_hd(cart_x, cart_y, 14, 7, rgb(246, 148, 56), 0.22);
                let cart_body = [
                    ((cart_x - 10) as f32, cart_y as f32),
                    ((cart_x + 10) as f32, cart_y as f32),
                    ((cart_x + 8) as f32, (floor_y - 2) as f32),
                    ((cart_x - 8) as f32, (floor_y - 2) as f32),
                ];
                canvas.fill_poly_grad_hd(&cart_body, rgb(118, 126, 140), rgb(54, 60, 72), Some(HD_OUTLINE));
                canvas.fill_circle_hd(cart_x - 5, floor_y - 1, 1, rgb(196, 206, 218));
                canvas.fill_circle_hd(cart_x + 5, floor_y - 1, 1, rgb(196, 206, 218));
            }
            _ => {
                // MEDBAY & HQ: glowing green ECG monitors, medical beds & red cross cabinet!
                // Red cross medical supply cabinet
                let cab_x = x0 + 6;
                let cab_y = y0 + 7;
                canvas.fill_rect_grad_h_hd(cab_x, cab_y, 14, 8, rgb(228, 236, 244), rgb(172, 186, 202));
                canvas.stroke_rect_hd(cab_x, cab_y, 14, 8, HD_OUTLINE);
                canvas.fill_rect_hd(cab_x + 6, cab_y + 1, 2, 6, rgb(228, 72, 86));
                canvas.fill_rect_hd(cab_x + 3, cab_y + 3, 8, 2, rgb(228, 72, 86));

                // Live Glowing Green ECG Vital Monitor Screen!
                let mon_x = x0 + w / 2 - 12;
                let mon_y = y0 + 7;
                let mon_w = 24.min(w - 16).max(12);
                let mon_h = (h / 3).clamp(5, 8);
                canvas.fill_rect_hd(mon_x, mon_y, mon_w, mon_h, rgb(10, 26, 22));
                canvas.stroke_rect_hd(mon_x, mon_y, mon_w, mon_h, rgb(92, 134, 146));
                canvas.radial_glow_hd(mon_x + mon_w / 2, mon_y + mon_h / 2, mon_w, mon_h + 2, rgb(86, 236, 152), 0.22);
                // Live animated tiny ECG waveform on the monitor!
                let mid = mon_y + mon_h / 2;
                let mut prev = (mon_x + 1, mid);
                for k in 1..(mon_w - 1) {
                    let ph = ((k as f32 / mon_w as f32) + self.t * 0.9) % 1.0;
                    let dy = if (0.42..0.48).contains(&ph) {
                        -(mon_h / 2 - 1).max(1)
                    } else if (0.48..0.54).contains(&ph) {
                        (mon_h / 3).max(1)
                    } else {
                        0
                    };
                    let cur = (mon_x + k, (mid + dy).clamp(mon_y + 1, mon_y + mon_h - 2));
                    canvas.aa_line_hd(prev.0 as f32, prev.1 as f32, cur.0 as f32, cur.1 as f32, rgb(118, 248, 174), 0.95);
                    prev = cur;
                }

                // Clean medical beds & HQ console
                let bed_x = x0 + w - 26;
                if bed_x > x0 + 18 {
                    canvas.fill_rect_grad_h_hd(bed_x, floor_y - 4, 20, 3, rgb(228, 236, 244), rgb(168, 184, 200));
                    canvas.fill_rect_hd(bed_x + 2, floor_y - 5, 5, 2, rgb(118, 214, 236));
                    canvas.fill_rect_hd(bed_x, floor_y - 2, 2, 2, rgb(94, 108, 124));
                    canvas.fill_rect_hd(bed_x + 18, floor_y - 2, 2, 2, rgb(94, 108, 124));
                }
            }
        }
    }
}

impl Game for AshenColonyGame {
    fn title(&self) -> &str {
        "ASHEN COLONY"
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
                1..=3 => {
                    if self.phase == Phase::Playing {
                        let idx = (c - 1) as usize;
                        if self.selected_decree == idx {
                            self.advance_day(sfx);
                        } else {
                            self.selected_decree = idx;
                            sfx.play(SfxKind::Select);
                        }
                    }
                }
                10 => {
                    if self.phase == Phase::Start {
                        self.phase = Phase::Playing;
                        self.ever_played = true;
                        sfx.play(SfxKind::Confirm);
                    } else if self.phase == Phase::Playing {
                        self.selected_decree = (self.selected_decree + 1) % 3;
                        sfx.play(SfxKind::Select);
                    }
                }
                11 => {
                    if self.phase == Phase::Playing {
                        self.toggle_overdrive(sfx);
                    }
                }
                12 => match self.phase {
                    Phase::Start => {
                        self.phase = Phase::Playing;
                        self.ever_played = true;
                        sfx.play(SfxKind::Confirm);
                    }
                    Phase::Playing => self.advance_day(sfx),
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
                    self.phase = Phase::Playing;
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
            Phase::Playing => match key {
                Key::Up => {
                    if self.throttle < 4 {
                        self.throttle += 1;
                        sfx.play(SfxKind::Boost);
                        self.status_ru = format!(
                            "Печь: ур.{} ({}) · В бункере: {}°C · Расход угля: -{}/день",
                            self.throttle,
                            Self::throttle_name(self.throttle),
                            self.inner_temp(),
                            Self::throttle_coal_cost(self.throttle)
                        );
                    }
                }
                Key::Down => {
                    if self.throttle > 1 {
                        self.throttle -= 1;
                        sfx.play(SfxKind::Select);
                        self.status_ru = format!(
                            "Печь: ур.{} ({}) · В бункере: {}°C · Расход угля: -{}/день",
                            self.throttle,
                            Self::throttle_name(self.throttle),
                            self.inner_temp(),
                            Self::throttle_coal_cost(self.throttle)
                        );
                    }
                }
                Key::Left => {
                    self.selected_decree = (self.selected_decree + 2) % 3;
                    sfx.play(SfxKind::Select);
                }
                Key::Right => {
                    self.selected_decree = (self.selected_decree + 1) % 3;
                    sfx.play(SfxKind::Select);
                }
                Key::Digit(d) if (1..=3).contains(&d) => {
                    self.selected_decree = (d - 1) as usize;
                    sfx.play(SfxKind::Select);
                }
                Key::Alt => {
                    self.toggle_overdrive(sfx);
                }
                Key::Space | Key::Enter | Key::Action => {
                    self.advance_day(sfx);
                }
                _ => {}
            },
        }
    }

    fn step(&mut self, dt: f32, _sfx: &mut Sfx) {
        self.t += dt;
        step_zoom(&mut self.zoom, self.target_zoom, dt);
        self.particles.step(dt);
        self.popups.step(dt);
        self.day_anim_t = (self.day_anim_t - dt).max(0.0);

        let storm_k = 1.0 + ((-self.ext_temp() - 45) as f32 / 45.0).clamp(0.0, 1.4);
        let boost = if self.day_anim_t > 0.0 { 2.4 } else { 1.0 };
        for sf in &mut self.snow {
            sf.x -= sf.spd * 0.45 * storm_k * boost * dt;
            sf.y += sf.spd * 0.62 * storm_k * boost * dt;
            if sf.x < 0.0 {
                sf.x += 1.0;
            }
            if sf.y > 1.0 {
                sf.y -= 1.0;
                sf.x = self.rng.f32();
            }
        }

        let work_spd = if self.day_anim_t > 0.0 { 2.6 } else { 1.0 };
        for wk in &mut self.workers {
            wk.pos += wk.dir * wk.spd * work_spd * dt;
            if wk.pos > 0.86 {
                wk.pos = 0.86;
                wk.dir = -1.0;
            } else if wk.pos < 0.14 {
                wk.pos = 0.14;
                wk.dir = 1.0;
            }
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        canvas.clear(self.th.bg);
        let stage = Stage::compute(canvas.w, canvas.h);
        let decree_rows = (stage.cell_h * 22 / 100).clamp(4, 7);
        let scene_bot_row = stage.bot_row.saturating_sub(decree_rows);
        let scene_y0 = stage.hd_y0;
        let scene_y1 = (scene_bot_row * 2) as i32;
        let scene_h = (scene_y1 - scene_y0).max(20);

        // Zoomed-out cutaway split: Top 28% Frozen Surface + Aurora + Mountains, Bottom 72% Underground Bunker!
        let surface_h = ((scene_h as f32) * 0.28).round().clamp(10.0, 32.0) as i32;
        let ground_y = scene_y0 + surface_h;

        // Bunker dimensions in native 2×2 HD space (`540×130` at `270×65`)
        let bk_w = ((stage.hd_w as f32) * 0.88).round().clamp(112.0, 480.0) as i32;
        let bk_h = ((scene_y1 - ground_y - 3) as f32).clamp(18.0, 74.0) as i32;
        let bk_x0 = (stage.hd_w - bk_w) / 2;
        let bk_y0 = ground_y + 2;
        let bk_cx = bk_x0 + bk_w / 2;

        // 1. Frozen Surface World (Aurora, Mountains, Watchtower, Chimney, Snowdrifts)
        self.draw_surface_world(canvas, scene_y0, ground_y, bk_cx, bk_w);

        // 2. Permafrost subterranean earth strata around bunker
        canvas.fill_rect_grad_v_hd(
            0,
            ground_y + 1,
            stage.hd_w,
            (canvas.hdh as i32 - ground_y).max(1),
            rgb(20, 30, 44),
            rgb(10, 14, 22),
        );
        // Subtle permafrost rock strata lines
        let mut sy = ground_y + 8;
        while sy < scene_y1 {
            canvas.fill_rect_alpha_hd(0, sy, stage.hd_w, 1, rgb(56, 76, 98), 0.16);
            sy += 9;
        }

        // 3. Central Steam Generator & 4 Flanking Worker Decks geometry (HD coords)
        let gen_w = (bk_w * 18 / 100).clamp(24, 82);
        let gen_x0 = bk_cx - gen_w / 2;
        let wing_w = (bk_w - gen_w - 8) / 2;
        let left_x0 = bk_x0 + 3;
        let right_x0 = gen_x0 + gen_w + 2;
        let mid_y = bk_y0 + bk_h / 2;

        let in_temp = self.inner_temp();
        let warmth = ((in_temp + 50) as f32 / 65.0).clamp(0.08, 1.0);

        let decks = [
            (left_x0, bk_y0 + 3, wing_w, (mid_y - bk_y0 - 3).max(6), "Жилой отсек"),
            (right_x0, bk_y0 + 3, wing_w, (mid_y - bk_y0 - 3).max(6), "Теплица"),
            (left_x0, mid_y + 2, wing_w, (bk_y0 + bk_h - mid_y - 4).max(6), "Угольная шахта"),
            (right_x0, mid_y + 2, wing_w, (bk_y0 + bk_h - mid_y - 4).max(6), "Медблок и Штаб"),
        ];

        // Render all 4 richly illustrated HD rooms
        for (di, &(dx, dy, dw, dh, _)) in decks.iter().enumerate() {
            self.draw_room_interior(canvas, di, dx, dy, dw, dh, warmth);
        }

        // 4. ROARING 32-BIT SHADED CENTRAL STEAM GENERATOR CORE + RADIATING THERMAL BLOOM!
        let fire_cy = bk_y0 + bk_h * 60 / 100;
        let pulse = 0.92 + 0.08 * (self.t * 5.8).sin();
        let heat_rad_scale = if self.coal > 0 {
            (0.45 + self.throttle as f32 * 0.18 + if self.overdrive { 0.34 } else { 0.0 }) * pulse
        } else {
            0.18
        };
        let glow_col = if self.overdrive {
            rgb(252, 128, 56)
        } else if self.coal > 0 {
            rgb(238, 152, 68)
        } else {
            rgb(76, 134, 178)
        };
        // Smooth radial thermal glow washing organically across the central core and inner wings!
        canvas.radial_glow_hd(
            bk_cx,
            fire_cy,
            ((bk_w as f32) * 0.44 * heat_rad_scale.min(1.18)) as i32,
            ((bk_h as f32) * 0.54 * heat_rad_scale.min(1.18)) as i32,
            glow_col,
            if self.overdrive { 0.38 } else { 0.28 },
        );

        // Reinforced concrete outer bunker shell & steel girders
        canvas.stroke_rect_hd(bk_x0, bk_y0, bk_w, bk_h, rgb(138, 164, 188));
        canvas.stroke_rect_hd(bk_x0 + 1, bk_y0 + 1, bk_w - 2, bk_h - 2, rgb(52, 64, 78));
        canvas.stroke_rect_hd(bk_x0 + 2, bk_y0 + 2, bk_w - 4, bk_h - 4, HD_OUTLINE);

        // Floor separator I-beams & generator shaft steel bulkheads
        canvas.fill_rect_grad_v_hd(left_x0, mid_y, wing_w, 2, rgb(104, 118, 136), rgb(44, 52, 64));
        canvas.fill_rect_grad_v_hd(right_x0, mid_y, wing_w, 2, rgb(104, 118, 136), rgb(44, 52, 64));
        canvas.fill_rect_grad_h_hd(gen_x0 - 2, bk_y0 + 2, 3, bk_h - 4, rgb(108, 122, 140), rgb(42, 48, 60));
        canvas.fill_rect_grad_h_hd(gen_x0 + gen_w - 1, bk_y0 + 2, 3, bk_h - 4, rgb(108, 122, 140), rgb(42, 48, 60));

        // Central Boiler Shaft interior & cylindrical brass/iron furnace vessel
        canvas.fill_rect_grad_v_hd(gen_x0 + 1, bk_y0 + 2, gen_w - 2, bk_h - 4, rgb(32, 36, 46), rgb(18, 20, 28));
        let core_w = (gen_w * 64 / 100).clamp(12, 46);
        let core_x = bk_cx - core_w / 2;
        let core_y = bk_y0 + 6;
        let core_h = (bk_h - 13).max(8);

        // Horizontal pressurized steam distribution capsules into all 4 rooms!
        let pipe_hi = if self.overdrive { rgb(255, 186, 98) } else { rgb(212, 162, 92) };
        let pipe_lo = if self.overdrive { rgb(196, 78, 42) } else { rgb(98, 72, 48) };
        for &py in &[bk_y0 + 7, mid_y + 5] {
            canvas.fill_capsule_hd((gen_x0 - 12) as f32, py as f32, (gen_x0 + gen_w + 12) as f32, py as f32, 1.4, pipe_hi, pipe_lo, Some(HD_OUTLINE));
        }

        // Cylindrical 3D shaded boiler casing + pressure dome
        canvas.fill_rect_grad_h_hd(core_x, core_y, core_w, core_h, rgb(118, 124, 138), rgb(48, 52, 64));
        canvas.stroke_rect_hd(core_x, core_y, core_w, core_h, HD_OUTLINE);
        canvas.fill_sphere_hd(bk_cx, core_y + 2, (core_w as f32 * 0.24).clamp(2.5, 6.0), rgb(172, 138, 86), rgb(252, 232, 178), rgb(72, 54, 34), Some(HD_OUTLINE));

        // Glowing recessed firebox hearth with live PixelLab Object State Fire Loop!
        let hear_w = (core_w - 6).max(6);
        let hear_x = bk_cx - hear_w / 2;
        let hear_h = (core_h * 66 / 100).max(5);
        let hear_y = core_y + core_h - hear_h - 2;
        canvas.fill_rect_hd(hear_x, hear_y, hear_w, hear_h, rgb(22, 16, 18));
        if self.coal > 0 {
            let intensity = (0.25 + self.throttle as f32 * 0.20 + if self.overdrive { 0.32 } else { 0.0 }).clamp(0.15, 1.25);
            let base_y = (hear_y + hear_h) as f32;
            draw_hd_brazier_fire(canvas, bk_cx as f32, base_y, (hear_h as f32 * 0.92).clamp(8.0, 22.0), intensity, self.t);
        }
        // Horizontal iron boiler grate bars
        let mut gy = hear_y + 2;
        while gy < hear_y + hear_h {
            canvas.fill_rect_hd(hear_x - 1, gy, hear_w + 2, 1, rgb(64, 68, 78));
            gy += 3;
        }
        // Boiler stress HD bar tucked neatly below hearth
        let stress_col = if self.gen_stress >= 70 { self.th.bad } else if self.gen_stress >= 35 { self.th.warn } else { self.th.accent2 };
        draw_bar_hd(
            canvas,
            gen_x0 + 4,
            bk_y0 + bk_h - 6,
            (gen_w - 8).max(8),
            3,
            self.gen_stress as f32 / 100.0,
            self.th.warn,
            stress_col,
            rgb(20, 22, 30),
            Some(rgb(76, 84, 96)),
        );

        // 5. Parka-Clad 32-bit HD Workers striding across all 4 decks!
        let wk_size = ((bk_h as f32) * 0.25).clamp(7.0, 14.0);
        let cold_workers = in_temp < -18;
        for wk in &self.workers {
            let (dx, dy, dw, dh, _) = decks[wk.deck];
            let wx = dx as f32 + wk.pos * dw as f32;
            let feet_y = (dy + dh - 3) as f32;
            let coat_col = if cold_workers {
                rgb(122, 178, 218)
            } else {
                match wk.deck {
                    0 => rgb(198, 122, 72), // Living quarters russet parka
                    1 => rgb(78, 178, 118), // Botanist emerald parka
                    2 => rgb(232, 168, 66), // Coal miner amber parka
                    _ => rgb(118, 186, 224), // Medic ice-blue parka
                }
            };
            draw_hd_worker(
                canvas,
                wx,
                feet_y,
                wk_size,
                self.t * 6.5 + wk.phase,
                wk.carrying,
                coat_col,
            );
        }

        // 6. Clear Russian Room Titles & Live Operational Status Badges!
        let thermal_tag = if in_temp < -18 {
            ("МОРОЗ!", self.th.bad)
        } else if in_temp < -6 {
            ("ПРОХЛАДНО", self.th.warn)
        } else {
            ("ТЕПЛО", self.th.good)
        };
        let room_details = [
            format!("{} жит · {}", self.colonists, thermal_tag.0),
            format!("+{} ед/д · UV", self.base_food_prod()),
            format!("+{} уг/д · {}", self.base_coal_prod(), thermal_tag.0),
            format!("Над {}% · {}", self.hope, thermal_tag.0),
        ];
        for (di, &(dx, dy, dw, _, dname)) in decks.iter().enumerate() {
            let cell_x = (dx / 2).max(0) as usize;
            let cell_w = (dw / 2).max(1) as usize;
            let lbl_row = (dy / 2) as usize;
            canvas.put_text_clipped(cell_x + 1, lbl_row, cell_w.saturating_sub(2), dname, self.th.text, None, true);
            let badge = &room_details[di];
            let blen = badge.chars().count();
            if cell_w > dname.chars().count() + blen + 4 {
                let bx = cell_x + cell_w - blen - 2;
                let bcol = if di == 1 {
                    rgb(142, 232, 182)
                } else {
                    thermal_tag.1
                };
                canvas.put_text_clipped(bx, lbl_row, blen + 1, badge, bcol, None, true);
            }
        }

        // Generator crown labels (Throttle + Overdrive + Inner Temp + Boiler Stress)
        let gen_col0 = (gen_x0 / 2).max(0) as usize;
        let gen_cw = (gen_w / 2).max(1) as usize;
        let gen_row = ((bk_y0 + 2) / 2) as usize;
        let t_lbl = if self.overdrive {
            format!("УР.{} + ПАР!", self.throttle)
        } else {
            format!("ПЕЧЬ УР.{}", self.throttle)
        };
        canvas.put_text_centered(
            gen_col0,
            gen_cw,
            gen_row,
            &t_lbl,
            if self.overdrive { rgb(255, 198, 96) } else { self.th.gold },
            Some(rgb(30, 32, 42)),
            true,
        );
        let tmp_row = ((bk_y0 + bk_h - 4) / 2) as usize;
        let tmp_col = if in_temp < -18 { self.th.bad } else if in_temp < -6 { self.th.warn } else { self.th.good };
        canvas.put_text_centered(
            gen_col0,
            gen_cw,
            tmp_row,
            &format!("{}°C · СТР {}%", in_temp, self.gen_stress),
            tmp_col,
            Some(rgb(22, 24, 32)),
            true,
        );

        // 7. Blowing Blizzard Snow Streaks over surface sky & mountain ridges!
        let wind_dx = 2.0 + ((-self.ext_temp() - 45) as f32 / 15.0).max(0.0);
        for sf in &self.snow {
            let sx = sf.x * stage.hd_w as f32;
            let sy = scene_y0 as f32 + sf.y * (surface_h + 2) as f32;
            if sy >= scene_y0 as f32 && sy <= (ground_y + 1) as f32 {
                let c = lerp_rgb(rgb(142, 184, 218), rgb(244, 250, 255), sf.bright);
                if sf.bright > 0.72 {
                    canvas.aa_line_hd(sx, sy, sx - sf.streak * wind_dx * 0.45, sy + sf.streak * 0.45, c, 0.72);
                } else {
                    canvas.set_hd(sx as i32, sy as i32, c);
                }
            }
        }

        // Compact sky telemetry pills
        let ext_lbl = format!(
            " БУРЯ: {}°C  ·  ДЕНЬ {}/{}  ·  УТЕПЛЕНИЕ +{}°C ",
            self.ext_temp(),
            self.day,
            TOTAL_DAYS,
            self.insulation_c
        );
        canvas.put_pill(2, stage.top_row, &ext_lbl, self.th.bg, self.th.accent2, true);

        let coal_net = self.base_coal_prod() - Self::throttle_coal_cost(self.throttle);
        let pred_lbl = format!(
            " БАЛАНС: УГОЛЬ {:+}/д · ЕДА {:+}/д · СТРЕСС {}% ",
            coal_net,
            self.base_food_prod() - self.daily_food_need(),
            self.gen_stress
        );
        let px_r = canvas.w.saturating_sub(pred_lbl.chars().count() + 4);
        if px_r > ext_lbl.chars().count() + 6 {
            canvas.put_pill(px_r, stage.top_row, &pred_lbl, self.th.text, rgb(22, 32, 48), false);
        }

        // HD Coal / Hope gauge bars embedded along bunker roof!
        let g_w = (bk_w / 4).clamp(24, 84);
        let g_y = bk_y0 - 1;
        draw_bar_hd(
            canvas,
            bk_x0 + 4,
            g_y,
            g_w,
            2,
            (self.coal as f32 / 100.0).clamp(0.0, 1.0),
            self.th.warn,
            self.th.gold,
            rgb(20, 24, 34),
            None,
        );
        draw_bar_hd(
            canvas,
            bk_x0 + bk_w - g_w - 4,
            g_y,
            g_w,
            2,
            (self.hope as f32 / 100.0).clamp(0.0, 1.0),
            self.th.bad,
            self.th.good,
            rgb(20, 24, 34),
            None,
        );

        // 8. Daily Russian Decrees Strip (3 crisp selectable cards above action buttons)
        let margin_x = (canvas.w / 32).clamp(2, 6);
        let usable_w = canvas.w.saturating_sub(margin_x * 2);
        let gap = 2usize;
        let cw = (usable_w.saturating_sub(gap * 2)) / 3;
        for (i, dec) in self.daily_decrees.iter().enumerate() {
            let cx_c = margin_x + i * (cw + gap);
            let sel = i == self.selected_decree;
            let card_bg = if sel {
                lerp_rgb(self.th.panel, dec.accent, 0.16)
            } else {
                self.th.bg2
            };
            let bdr = if sel { dec.accent } else { self.th.border };
            if sel {
                canvas.draw_focus_panel(cx_c, scene_bot_row, cw, decree_rows, card_bg, bdr);
            } else {
                canvas.draw_panel(cx_c, scene_bot_row, cw, decree_rows, card_bg, bdr, None, false);
            }
            let used = canvas.put_pill(cx_c + 2, scene_bot_row + 1, &format!("{}", i + 1), self.th.bg, bdr, true);
            canvas.put_text_clipped(
                cx_c + 2 + used + 1,
                scene_bot_row + 1,
                cw.saturating_sub(used + 5),
                dec.title,
                if sel { self.th.gold } else { self.th.text },
                Some(card_bg),
                true,
            );
            let lines = wrap_text(dec.effect, cw.saturating_sub(4));
            for (li, line) in lines.iter().take(decree_rows.saturating_sub(3)).enumerate() {
                canvas.put_text_clipped(
                    cx_c + 2,
                    scene_bot_row + 2 + li,
                    cw.saturating_sub(4),
                    line,
                    if sel { self.th.text } else { self.th.muted },
                    Some(card_bg),
                    false,
                );
            }
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        // Top stats + live banner + bottom action buttons
        let stats = [
            ("ДЕНЬ", format!("{}/{}", self.day, TOTAL_DAYS), self.th.accent2),
            ("УГОЛЬ", format!("{}", self.coal), if self.coal < 18 { self.th.bad } else { self.th.warn }),
            ("ЕДА", format!("{}", self.food), if self.food < 14 { self.th.bad } else { self.th.good }),
            ("НАДЕЖДА", format!("{}%", self.hope), if self.hope < 28 { self.th.bad } else { self.th.gold }),
        ];
        draw_top_stats(canvas, &self.th, "ASHEN COLONY", &stats, None);
        draw_turn_banner(
            canvas,
            &self.th,
            1,
            &self.status_ru,
            if in_temp < -18 || self.coal < 15 || self.gen_stress >= 70 {
                self.th.bad
            } else if self.overdrive {
                rgb(252, 152, 66)
            } else {
                self.th.accent
            },
        );

        let throttle_lbl = format!("Печь ур.{} ({})", self.throttle, Self::throttle_name(self.throttle));
        let od_lbl = if self.overdrive { "Форсаж пара: ВКЛ" } else { "Форсаж пара (+22°C)" };
        let btns = [
            ActionBtn::normal("↑ / ↓", &throttle_lbl, self.th.warn),
            ActionBtn::normal("X", od_lbl, if self.overdrive { self.th.bad } else { rgb(246, 158, 72) }),
            ActionBtn::normal("1-3 / ←→", "Указ", self.th.accent2),
            ActionBtn::primary("Space", "Принять указ (след. день)", self.th.good),
        ];
        draw_action_buttons(canvas, &self.th, &btns);

        if self.phase == Phase::Start {
            let pulse = 0.5 + 0.5 * (self.t * 4.0).sin();
            draw_here_marker(
                canvas,
                &self.th,
                (bk_cx / 2).clamp(6, (canvas.w as i32 - 6).max(6)) as usize,
                ((bk_y0 - 3).max(4) / 2) as usize,
                "ПАРОВОЙ КОТЁЛ",
                pulse,
            );
            draw_start_card(
                canvas,
                &self.th,
                "ASHEN COLONY",
                "Управляй паровым котлом, форсажем и указами, чтобы пережить 12 дней Стужи!",
                &[
                    ("▲", self.th.warn, "Котёл [↑/↓]: греет 4 палубы, но сжигает уголь"),
                    ("✦", rgb(252, 148, 66), "Форсаж пара [X]: +22°C без угля, но копит стресс!"),
                    ("1-3", self.th.good, "Ежедневные указы: шахта, теплица, медблок, утепление"),
                ],
                &[
                    ("↑ / ↓", "Мощность печи (ур.1 Эконом .. ур.4 Аварийная)"),
                    ("X / C", "Включить/выключить Форсаж пара (+22°C, риск стресса)"),
                    ("1-3 / Space", "Выбрать указ дня и пережить сутки"),
                ],
                self.t,
            );
        } else if self.phase == Phase::GameOver || self.phase == Phase::Victory {
            let won = self.phase == Phase::Victory;
            draw_gameover_card(
                canvas,
                &self.th,
                if won { "БУРЯ ПЕРЕЖИТА · РАССВЕТ!" } else { "БУНКЕР ЗАМЁРЗ" },
                &self.cause_ru,
                &self.tip_ru,
                &format!(
                    "День: {}/{}  ·  Жители: {}  ·  Счёт: {}  ·  Рекорд: {}",
                    self.day,
                    TOTAL_DAYS,
                    self.colonists,
                    fmt_num(self.score),
                    fmt_num(self.best)
                ),
                won,
                Some((bk_cx / 2, fire_cy)),
                self.t,
            );
        }

        if self.help_open {
            draw_help_card(
                canvas,
                &self.th,
                "ПРАВИЛА: ASHEN COLONY",
                &[
                    "• Продержись 12 дней Великой Стужи (снаружи от -45°C до -90°C).",
                    "• Регулируй мощность центрального котла клавишами [↑ / ↓].",
                    "• [X] Форсаж пара даёт +22°C без траты угля, но повышает стресс котла (+36%/д)!",
                    "• При 100% стресса происходит прорыв труб (-12 угля, -2 жителя).",
                    "• Держи температуру выше -18°C, иначе начнётся обморожение колонистов.",
                    "• Каждый день выбирай 1 из 3 указов [1-3 / ←→] и жми [Space] для нового дня.",
                ],
            );
        }
    }

    fn render_scene(&self, scene: &mut AsciiScene) {
        let storm_t = ((-self.ext_temp() - 45) as f32 / 45.0).clamp(0.0, 1.0);
        scene.bg = if self.phase == Phase::Victory {
            rgb(18, 22, 38)
        } else {
            lerp_rgb(rgb(8, 14, 24), rgb(5, 9, 18), storm_t)
        };

        let mut cam = Camera3D::isometric();
        cam.yaw = 0.68;
        cam.pitch = 0.56;
        cam.unit_px = 42.0;
        cam.zoom = self.zoom;
        cam.target_zoom = self.target_zoom;
        cam.target = Vec3::new(0.0, 0.72, 0.0);
        scene.camera = cam;

        // Arctic moonlight + crisp ice ambience
        scene.light_rig.key_dir = Vec3::new(-0.66, 0.62, 0.42).normalize();
        scene.light_rig.key_color = if self.phase == Phase::Victory {
            rgb(252, 212, 146)
        } else {
            rgb(186, 216, 248)
        };
        scene.light_rig.key_intensity = 0.72;
        scene.light_rig.ambient_color = rgb(48, 72, 104);
        scene.light_rig.ambient_intensity = 0.28;
        scene.light_rig.shadow_tint = rgb(24, 38, 62);

        let pulse = 0.90 + 0.10 * (self.t * 5.8).sin();
        let heat_power = if self.coal > 0 {
            (0.42 + self.throttle as f32 * 0.22 + if self.overdrive { 0.45 } else { 0.0 }) * pulse
        } else {
            0.14
        };
        let core_col = if self.overdrive {
            rgb(255, 134, 58)
        } else if self.coal > 0 {
            rgb(252, 178, 76)
        } else {
            rgb(88, 146, 198)
        };

        // Central thermal generator PointLight & radial melting GlowQuad!
        let melt_r = if self.coal > 0 {
            1.45 + self.throttle as f32 * 0.68 + if self.overdrive { 1.35 } else { 0.0 }
        } else {
            0.6
        };
        scene.add_light(PointLight {
            pos: Vec3::new(0.0, 1.35, 0.0),
            color: core_col,
            radius: 3.8 + melt_r * 1.45,
            intensity: 1.4 + heat_power * 1.5,
        });
        scene.emit_world_glow(Vec3::new(0.0, 0.85, 0.0), 2.4 + heat_power * 1.8, core_col, 0.34);

        // Cast shadows from central generator & 4 surrounding colony structures
        scene.add_shadow(ShadowCaster {
            pos: Vec3::new(0.0, 0.0, 0.0),
            radius: 1.15,
            height: 2.8,
        });
        let struct_specs: [(Vec3, Rgb, Rgb, f32); 4] = [
            // Living Quarters (NW), Hydroponic Greenhouse (NE), Coal Mine (SW), Medbay & HQ (SE)
            (Vec3::new(-3.2, 0.0, -2.0), rgb(166, 114, 78), rgb(252, 206, 108), 1.4),
            (Vec3::new(3.2, 0.0, -2.0), rgb(84, 172, 136), rgb(138, 232, 252), 1.3),
            (Vec3::new(-3.2, 0.0, 2.2), rgb(96, 102, 118), rgb(246, 162, 68), 1.6),
            (Vec3::new(3.2, 0.0, 2.2), rgb(156, 178, 198), rgb(104, 238, 168), 1.4),
        ];
        for &(pos, _, lcol, h) in &struct_specs {
            scene.add_shadow(ShadowCaster {
                pos,
                radius: 0.95,
                height: h,
            });
            scene.add_light(PointLight {
                pos: pos.add(Vec3::new(0.0, 1.0, 0.0)),
                color: lcol,
                radius: 3.1,
                intensity: 0.78,
            });
        }

        // 1. Frozen Arctic Crater Floor (`World3D::floor_grid`) with snow melting around central core!
        let start_idx = scene.world_cells.len();
        World3D::floor_grid(scene, 10, 7, 0.58, rgb(192, 218, 240), MaterialRamp::Stone);
        for wc in &mut scene.world_cells[start_idx..] {
            let r = wc.pos.x.hypot(wc.pos.z);
            if r < melt_r {
                let mf = (1.0 - r / melt_r).clamp(0.0, 1.0);
                wc.base_color = lerp_rgb(rgb(148, 168, 188), rgb(104, 84, 72), mf);
                wc.emissive = 0.06 + mf * 0.14 * heat_power.min(1.0);
            } else if r > 4.6 {
                // Raised icy crater rim ridge around perimeter
                let rim = ((r - 4.6) * 0.55).min(0.85);
                wc.pos.y = rim;
                wc.base_color = lerp_rgb(rgb(186, 214, 238), rgb(228, 242, 255), rim);
                wc.ramp = MaterialRamp::Masonry;
            }
        }

        // Thermal melt perimeter shimmer ring
        if self.coal > 0 {
            emit_3d_ring(scene, Vec3::new(0.0, 0.08, 0.0), melt_r * 0.92, melt_r * 0.92, 24, b'~', core_col, 0.80, 190);
        }

        // 2. Central Glowing Thermal Generator Core (`mesh_box` base + glowing furnace + smokestack)
        let base_mesh = mesh_box(1.5, 0.7, 1.5, 3, rgb(92, 102, 118), MaterialRamp::Metal, 0.08);
        scene.emit_mesh(&base_mesh, Vec3::new(0.0, 0.35, 0.0), 0.0, 1.0, 0.9, None);
        let furnace_mesh = mesh_box(1.15, 1.15, 1.15, 3, core_col, MaterialRamp::Emissive, if self.coal > 0 { 0.88 } else { 0.18 });
        scene.emit_mesh(&furnace_mesh, Vec3::new(0.0, 1.25, 0.0), 0.2, 1.0, 0.88, None);
        let stack_mesh = mesh_box(0.55, 1.2, 0.55, 2, rgb(76, 86, 102), MaterialRamp::Metal, 0.08);
        scene.emit_mesh(&stack_mesh, Vec3::new(0.0, 2.35, 0.0), 0.0, 1.0, 0.85, None);

        // Rising thermal smoke & overdrive embers above smokestack
        let puffs = 6 + self.throttle as usize * 2 + if self.overdrive { 4 } else { 0 };
        for p in 0..puffs {
            let ph = (self.t * (0.65 + self.throttle as f32 * 0.18) + p as f32 / puffs as f32) % 1.0;
            let sp = Vec3::new(
                -ph * 1.9 + (ph * 6.0 + p as f32).sin() * 0.16,
                3.0 + ph * 1.8,
                -ph * 0.4,
            );
            let sc = if self.overdrive && ph < 0.45 {
                rgb(255, 196, 92)
            } else {
                lerp_rgb(rgb(186, 202, 218), rgb(78, 92, 114), ph)
            };
            let ch = if ph < 0.35 && self.overdrive { b'*' } else if ph < 0.6 { b'o' } else { b'.' };
            emit_3d_glyph(scene, sp, ch, sc, 0.95 + ph * 0.4, ((1.0 - ph) * 230.0) as u8, 0.08);
        }

        // 3. Surrounding 3D Colony Structures (Shelters, Greenhouse, Coal Mine, Medbay) + Steam Pipes
        let pipe_col = if self.overdrive {
            rgb(255, 168, 78)
        } else if self.coal > 0 {
            rgb(218, 152, 76)
        } else {
            rgb(96, 134, 168)
        };
        for (i, &(pos, wall_c, glow_c, h)) in struct_specs.iter().enumerate() {
            // Insulated steam conduit connecting central generator to structure
            emit_3d_line(
                scene,
                Vec3::new(0.0, 0.45, 0.0),
                Vec3::new(pos.x, 0.45, pos.z),
                7,
                b'=',
                pipe_col,
                0.78,
                220,
            );
            let b_mesh = mesh_box(1.5, h, 1.25, 3, wall_c, MaterialRamp::Masonry, 0.08);
            scene.emit_mesh(&b_mesh, pos.add(Vec3::new(0.0, h * 0.5, 0.0)), 0.0, 1.0, 0.84, None);
            if i == 1 {
                // Hydroponic dome glass canopy
                let dome = mesh_sphere(0.62, 28, rgb(126, 232, 204), MaterialRamp::Emissive, 0.45);
                scene.emit_mesh(&dome, pos.add(Vec3::new(0.0, h + 0.25, 0.0)), 0.0, 1.0, 0.78, None);
            }
            scene.emit_world_glow(pos.add(Vec3::new(0.0, h * 0.65, 0.0)), 1.5, glow_c, 0.22);
            let roof_glyph = match i {
                0 => b'H', // Shelter
                1 => b'G', // Greenhouse
                2 => b'M', // Coal Mine
                _ => b'+', // Medbay
            };
            emit_3d_glyph(scene, pos.add(Vec3::new(0.0, h + 0.35, 0.0)), roof_glyph, glow_c, 1.1, 255, 0.14);
        }

        // Moving 3D colony workers patrolling between generator & structures
        for wk in &self.workers {
            let target_s = struct_specs[wk.deck % 4].0;
            let frac = wk.pos;
            let wp = Vec3::new(target_s.x * frac * 0.82, 0.38, target_s.z * frac * 0.82);
            let wcol = if self.inner_temp() < -18 {
                rgb(132, 198, 242)
            } else {
                rgb(248, 198, 96)
            };
            emit_3d_glyph(scene, wp, b'&', wcol, 0.92, 255, 0.10);
        }

        // 4. Shimmering Northern Aurora Borealis Ribbons along far horizon
        for k in 0..32 {
            let fx = (k as f32 / 31.0) * 2.0 - 1.0;
            let wx = fx * 6.8;
            let wave = (fx * 4.5 + self.t * 0.85).sin() * 0.55 + (fx * 8.2 - self.t * 0.5).cos() * 0.28;
            let wy = 3.8 + wave;
            let wz = -4.8;
            let acol = lerp_rgb(rgb(64, 238, 178), rgb(146, 118, 246), (fx * 1.5 + self.t * 0.25).sin().abs());
            emit_3d_glyph(scene, Vec3::new(wx, wy, wz), b'~', acol, 1.05, 200, -0.2);
            emit_3d_glyph(scene, Vec3::new(wx, wy + 0.45, wz), b'|', lerp_rgb(acol, rgb(120, 236, 252), 0.4), 0.92, 155, -0.2);
            if k % 8 == 3 {
                scene.emit_world_glow(Vec3::new(wx, wy, wz), 2.4, acol, 0.14);
            }
        }

        // 5. Swirling Cold Arctic Wind & Blizzard Snow Glyphs
        for (i, sf) in self.snow.iter().take(64).enumerate() {
            let wx = (sf.x - 0.5) * 11.5;
            let wz = ((i as f32 * 0.37).sin()) * 4.2;
            let wy = (1.0 - sf.y) * 4.2 + 0.2;
            let col = lerp_rgb(rgb(138, 184, 224), rgb(240, 248, 255), sf.bright);
            let ch = if sf.bright > 0.72 { b'/' } else if sf.bright > 0.48 { b'*' } else { b'.' };
            emit_3d_glyph(scene, Vec3::new(wx, wy, wz), ch, col, 0.72, 185, 0.12);
        }

        // 6. Bilingual Resource / Temp / Morale HUD
        let in_temp = self.inner_temp();
        let top_center = format!(
            "{} {}/{} · {}°C / {}°C · {} {} · {} {} · {} {}%",
            tr(self.lang, "ДЕНЬ", "DAY"),
            self.day,
            TOTAL_DAYS,
            self.ext_temp(),
            in_temp,
            tr(self.lang, "УГОЛЬ", "COAL"),
            self.coal,
            tr(self.lang, "ЕДА", "FOOD"),
            self.food,
            tr(self.lang, "НАДЕЖДА", "HOPE"),
            self.hope
        );
        let top_right = format!(
            "{} {} · {} {}% · {} {}",
            tr(self.lang, "ЖИТ.", "POP"),
            self.colonists,
            tr(self.lang, "СТРЕСС", "STRESS"),
            self.gen_stress,
            tr(self.lang, "СЧЁТ", "SCORE"),
            fmt_num(self.score)
        );
        CardHud::top_bar(scene, self.th, "ASHEN COLONY", top_center, top_right);

        // Left Telemetry Card (Heat, Coal, Hope, Boiler Stress)
        scene.hud_box(HudBox {
            x: 0.015,
            y: 0.092,
            w: 0.23,
            h: 0.19,
            bg: self.th.panel,
            border: Some(if in_temp < -18 { self.th.bad } else { self.th.accent2 }),
            alpha: 0.86,
            radius: 6.0,
        });
        let temp_col = if in_temp < -18 { self.th.bad } else if in_temp < -6 { self.th.warn } else { self.th.good };
        scene.hud_text(HudText {
            x: 0.028,
            y: 0.114,
            text: format!(
                "{}: {}°C ({} +{}°C)",
                tr(self.lang, "ТЕПЛО", "TEMP"),
                in_temp,
                tr(self.lang, "УТ.", "INS"),
                self.insulation_c
            ),
            color: temp_col,
            size: 11.5,
            bold: true,
            align: HudAlign::Left,
        });
        draw_hud_bar(scene, 0.028, 0.128, 0.204, 0.013, ((in_temp + 50) as f32 / 70.0).clamp(0.0, 1.0), temp_col, rgb(18, 26, 38));

        let coal_net = self.base_coal_prod() - Self::throttle_coal_cost(self.throttle);
        scene.hud_text(HudText {
            x: 0.028,
            y: 0.158,
            text: format!("{}: {} ({:+}/d)", tr(self.lang, "УГОЛЬ", "COAL"), self.coal, coal_net),
            color: if self.coal < 18 { self.th.bad } else { self.th.warn },
            size: 11.5,
            bold: false,
            align: HudAlign::Left,
        });
        draw_hud_bar(scene, 0.028, 0.172, 0.204, 0.013, (self.coal as f32 / 100.0).clamp(0.0, 1.0), self.th.warn, rgb(18, 22, 30));

        scene.hud_text(HudText {
            x: 0.028,
            y: 0.202,
            text: format!("{}: {}% · {}: {}%", tr(self.lang, "МОРАЛЬ", "MORALE"), self.hope, tr(self.lang, "КОТЁЛ", "STRESS"), self.gen_stress),
            color: if self.gen_stress >= 70 { self.th.bad } else { self.th.good },
            size: 11.5,
            bold: false,
            align: HudAlign::Left,
        });
        draw_hud_bar(scene, 0.028, 0.216, 0.204, 0.013, self.hope as f32 / 100.0, self.th.good, rgb(18, 26, 28));
        draw_hud_bar(scene, 0.028, 0.238, 0.204, 0.012, self.gen_stress as f32 / 100.0, if self.gen_stress >= 70 { self.th.bad } else { self.th.warn }, rgb(22, 18, 24));

        // Bilingual status strip
        let status_line = if self.lang == Lang::Ru {
            self.status_ru.clone()
        } else {
            format!(
                "Day {}/{}: Ext {}°C, Inside {}°C · Boiler Lv.{} ({}) · Pick decree & advance cycle!",
                self.day,
                TOTAL_DAYS,
                self.ext_temp(),
                in_temp,
                self.throttle,
                Self::throttle_name_lang(self.throttle, self.lang)
            )
        };
        scene.hud_box(HudBox {
            x: 0.255,
            y: 0.092,
            w: 0.73,
            h: 0.044,
            bg: self.th.bg2,
            border: Some(self.th.border),
            alpha: 0.80,
            radius: 5.0,
        });
        scene.hud_text(HudText {
            x: 0.62,
            y: 0.114,
            text: status_line,
            color: if in_temp < -18 || self.gen_stress >= 70 { self.th.bad } else { self.th.text },
            size: 12.0,
            bold: false,
            align: HudAlign::Center,
        });

        // 7. 3 Clickable Daily Build/Decree Cards directly above bottom bar
        if self.phase == Phase::Playing && !self.help_open {
            for (i, dec) in self.daily_decrees.iter().enumerate() {
                let cx = 0.018 + i as f32 * 0.326;
                let sel = i == self.selected_decree;
                let (dtitle, deff) = Self::decree_copy(dec.id, self.lang);
                scene.hud_box(HudBox {
                    x: cx,
                    y: 0.785,
                    w: 0.312,
                    h: 0.112,
                    bg: if sel { lerp_rgb(self.th.panel, dec.accent, 0.22) } else { self.th.bg2 },
                    border: Some(if sel { dec.accent } else { self.th.border }),
                    alpha: 0.90,
                    radius: 6.0,
                });
                scene.hud_text(HudText {
                    x: cx + 0.015,
                    y: 0.816,
                    text: format!("[{}] {}", i + 1, dtitle),
                    color: if sel { self.th.gold } else { self.th.text },
                    size: 12.5,
                    bold: true,
                    align: HudAlign::Left,
                });
                scene.hud_text(HudText {
                    x: cx + 0.015,
                    y: 0.858,
                    text: deff.into(),
                    color: if sel { self.th.text } else { self.th.muted },
                    size: 11.5,
                    bold: false,
                    align: HudAlign::Left,
                });
                scene.push_hit(HitRegion {
                    x: cx,
                    y: 0.785,
                    w: 0.312,
                    h: 0.112,
                    action: HitAction::Custom(i as u32 + 1),
                    hover_label: Some(dtitle.into()),
                });
            }
        }

        // 8. Bottom Clickable Controls: Heat -/+ / Overclock / Build / Next Cycle + Zoom!
        let by = 0.915;
        let bh = 0.062;
        scene.hud_button(
            0.018,
            by,
            0.120,
            bh,
            tr(self.lang, "▼ Печь -", "▼ Heat -"),
            HitAction::Key(Key::Down),
            self.th.accent2,
            false,
        );
        scene.hud_button(
            0.146,
            by,
            0.130,
            bh,
            format!("{} {}", tr(self.lang, "▲ Печь", "▲ Heat"), self.throttle),
            HitAction::Key(Key::Up),
            self.th.warn,
            self.throttle >= 3,
        );
        scene.hud_button(
            0.284,
            by,
            0.185,
            bh,
            if self.overdrive {
                tr(self.lang, "✦ Форсаж: ВКЛ", "✦ Overclock: ON")
            } else {
                tr(self.lang, "✦ Форсаж [X]", "✦ Overclock [X]")
            },
            HitAction::Custom(11),
            if self.overdrive { self.th.bad } else { rgb(246, 158, 72) },
            self.overdrive,
        );
        scene.hud_button(
            0.478,
            by,
            0.175,
            bh,
            tr(self.lang, "▣ Указ / Строить", "▣ Build / Decree"),
            HitAction::Custom(10),
            self.th.accent2,
            false,
        );
        scene.hud_button(
            0.662,
            by,
            0.222,
            bh,
            tr(self.lang, "▶ След. цикл [Space]", "▶ Next Cycle [Space]"),
            HitAction::Custom(12),
            self.th.good,
            true,
        );
        scene.hud_button(0.896, by, 0.042, bh, "-", HitAction::Key(Key::ZoomOut), self.th.muted, false);
        scene.hud_button(0.942, by, 0.042, bh, "+", HitAction::Key(Key::ZoomIn), self.th.muted, false);

        // 9. Modals (Start / Victory / GameOver / Help)
        if self.phase == Phase::Start {
            let lines = vec![
                tr(self.lang, "• [↑/↓] Мощность котла — топит снег вокруг ядра, но сжигает уголь", "• [↑/↓] Boiler throttle — melts snow around the core at a coal cost").into(),
                tr(self.lang, "• [X] Форсаж пара — +22°C без угля, но повышает стресс котла (+36%/д)", "• [X] Steam Overclock — +22°C free heat, adds +36% boiler stress/cycle").into(),
                tr(self.lang, "• [1-3 / Клик] Выбери указ строительства и нажми [Space] (12 циклов)", "• [1-3 / Click] Pick a daily build decree & press [Space] to survive 12 cycles").into(),
            ];
            draw_modal_card(
                scene,
                self.th,
                "ASHEN COLONY",
                tr(self.lang, "Выживи 12 циклов Великой Стужи в арктическом кратере", "Survive 12 cycles of the Great Frost inside the arctic crater"),
                &lines,
                self.th.warn,
                tr(self.lang, "Запустить генератор [Space]", "Ignite Generator [Space]"),
                HitAction::Key(Key::Space),
            );
        } else if self.phase == Phase::Victory || self.phase == Phase::GameOver {
            let won = self.phase == Phase::Victory;
            let subtitle = if self.lang == Lang::Ru {
                self.cause_ru.clone()
            } else if won {
                format!("The storm broke! Survivors: {} · Hope: {}%", self.colonists, self.hope)
            } else if self.colonists <= 0 {
                format!("The colony froze on Day {}/{} ({}°C).", self.day, TOTAL_DAYS, self.ext_temp())
            } else {
                format!("Revolt on Day {}/{} — morale fell to 0%.", self.day, TOTAL_DAYS)
            };
            let lines = vec![format!(
                "{}: {}/{} · {}: {} · {}: {}",
                tr(self.lang, "Цикл", "Cycle"),
                self.day,
                TOTAL_DAYS,
                tr(self.lang, "Жители", "Colonists"),
                self.colonists,
                tr(self.lang, "Счёт", "Score"),
                fmt_num(self.score)
            )];
            draw_modal_card(
                scene,
                self.th,
                if won {
                    tr(self.lang, "БУРЯ ПЕРЕЖИТА · РАССВЕТ!", "STORM SURVIVED · DAWN!")
                } else {
                    tr(self.lang, "КОЛОНИЯ ЗАМЁРЗЛА", "COLONY FROZEN")
                },
                &subtitle,
                &lines,
                if won { self.th.gold } else { self.th.bad },
                tr(self.lang, "Новая колония [Space]", "New Colony [Space]"),
                HitAction::Key(Key::Space),
            );
        } else if self.help_open {
            let lines = vec![
                tr(self.lang, "• Держи температуру выше -18°C, иначе жители погибнут от мороза.", "• Keep interior temp above -18°C to prevent frostbite losses.").into(),
                tr(self.lang, "• [X] Форсаж спасает в пик шторма (-80°C), но при 100% стресса котёл прорвёт.", "• [X] Overclock saves you at -80°C, but 100% stress causes a boiler rupture.").into(),
                tr(self.lang, "• [+/-] Зум камеры · Кликай указы и кнопки напрямую.", "• [+/-] Camera zoom · Click decrees and generator controls directly.").into(),
            ];
            draw_modal_card(
                scene,
                self.th,
                tr(self.lang, "ПРАВИЛА: ASHEN COLONY", "RULES: ASHEN COLONY"),
                tr(self.lang, "Тепло, уголь, еда и мораль колонии", "Heat, coal, food & colony morale"),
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

pub fn create_ashen_colony(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(AshenColonyGame::new(w, h))
}
