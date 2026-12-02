//! ASHEN COLONY — Massive cutaway underground frost bunker survival strategy!
//! Roaring central coal generator radiating smooth pixel thermal glow across 4 worker decks,
//! exterior falling blizzard snow at -45°C..-90°C, animated worker sprites, generator throttle [↑/↓],
//! coal/food/hope gauges, and daily Russian decrees [1-3] + [Space] to survive 12 days!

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

const TOTAL_DAYS: usize = 12;
const EXT_TEMPS: [i32; TOTAL_DAYS] = [-45, -48, -52, -55, -60, -65, -70, -72, -78, -82, -86, -90];

const WORKER_A: &[&str] = &[
    ".YY.",
    "YYYY",
    ".OO.",
    "OOOO",
    ".BB.",
    "B..B",
];

const WORKER_B: &[&str] = &[
    ".YY.",
    "YYYY",
    ".OO.",
    "OOOO",
    ".BB.",
    ".BB.",
];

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
        title: "Продувка турбин печи",
        effect: "Сброс перегрева, +14 Угля, +6% Надежды",
        d_coal: 14,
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
}

struct Worker {
    deck: usize, // 0=UL(Жилой), 1=UR(Теплица), 2=LL(Шахта), 3=LR(Медблок)
    pos: f32,    // 0.12..0.88 within deck width
    dir: f32,
    spd: f32,
    phase: f32,
}

struct AshenColonyGame {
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

    day: usize, // 1..=12
    throttle: i32, // 1..=4
    coal: i32,
    food: i32,
    hope: i32,     // 0..=100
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
        let mut snow = Vec::with_capacity(110);
        for _ in 0..110 {
            snow.push(SnowFlake {
                x: rng.f32(),
                y: rng.f32(),
                spd: rng.range_f32(0.18, 0.55),
                bright: rng.range_f32(0.45, 1.0),
            });
        }
        let mut workers = Vec::with_capacity(8);
        for deck in 0..4 {
            for k in 0..2 {
                workers.push(Worker {
                    deck,
                    pos: if k == 0 { 0.28 } else { 0.72 },
                    dir: if k == 0 { 1.0 } else { -1.0 },
                    spd: rng.range_f32(0.12, 0.22),
                    phase: rng.range_f32(0.0, 6.28),
                });
            }
        }
        let mut g = Self {
            w,
            h,
            th: THEMES[4], // Arctic Mist default
            rng,
            phase: Phase::Start,
            help_open: false,
            ever_played: false,
            score: 0,
            best: 0,
            t: 0.0,
            day: 1,
            throttle: 2,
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
            status_ru: "Настрой мощность печи [↑/↓], выбери указ [1-3 / ←→] и жми [Space]!".into(),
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
        self.status_ru = "День 1/12: снаружи -45°C. Следи за теплом в бункере, углём и едой!".into();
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
            3 => "ФОРСАЖ",
            _ => "ПЕРЕГРУЗКА",
        }
    }

    fn inner_temp(&self) -> i32 {
        let gen_heat = if self.coal > 0 {
            Self::throttle_heat_c(self.throttle)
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
        // Ensure at least one coal-positive and one food/hope option so player is never soft-locked!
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

    fn advance_day(&mut self, sfx: &mut Sfx) {
        let dec = self.daily_decrees[self.selected_decree.min(2)];
        self.day_anim_t = 0.60;

        // Apply selected decree
        self.coal += dec.d_coal;
        self.food += dec.d_food;
        self.hope = (self.hope + dec.d_hope).clamp(0, 100);
        self.insulation_c = (self.insulation_c + dec.d_insul).min(36);
        self.colonists = (self.colonists + dec.d_pop).clamp(0, 48);
        if dec.id == 8 {
            self.gen_stress = 0;
        }

        // Daily production and consumption
        let coal_in = self.base_coal_prod();
        let coal_out = Self::throttle_coal_cost(self.throttle);
        let food_in = self.base_food_prod();
        let food_out = self.daily_food_need();

        self.coal += coal_in - coal_out;
        self.food += food_in - food_out;

        // Generator stress when running Overdrive (throttle 4)
        if self.throttle == 4 {
            self.gen_stress = (self.gen_stress + 34).min(100);
        } else {
            self.gen_stress = (self.gen_stress - 22).max(0);
        }

        let mut crisis_msg = String::new();
        if self.gen_stress >= 100 {
            self.gen_stress = 45;
            self.throttle = 2;
            self.coal = (self.coal - 10).max(0);
            self.hope = (self.hope - 8).max(0);
            crisis_msg = "⚠ Перегрузка генератора! Аварийный сброс клапанов (-10 угля).".into();
        }

        let out_of_coal = self.coal <= 0;
        if out_of_coal {
            self.coal = 0;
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
        let day_pts = 150 + self.colonists as i64 * 4 + self.hope as i64 * 2;
        self.score += day_pts;
        self.best = self.best.max(self.score);

        self.particles.burst(
            &mut self.rng,
            (self.w as f32) * 0.50,
            (self.h as f32) * 0.62,
            16,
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
            self.tip_ru = "Совет: держи температуру в бункере выше -18°C и утепляй переборки до пика бури!".into();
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
            let win_bonus = 800 + self.colonists as i64 * 25 + self.hope as i64 * 8;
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

        // Move to next day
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
                Key::Space | Key::Enter | Key::Action => {
                    self.advance_day(sfx);
                }
                _ => {}
            },
        }
    }

    fn step(&mut self, dt: f32, _sfx: &mut Sfx) {
        self.t += dt;
        self.particles.step(dt);
        self.popups.step(dt);
        self.day_anim_t = (self.day_anim_t - dt).max(0.0);

        // Exterior falling blizzard snow (faster & windier at -80°C..-90°C!)
        let storm_k = 1.0 + ((-self.ext_temp() - 45) as f32 / 45.0).clamp(0.0, 1.3);
        let boost = if self.day_anim_t > 0.0 { 2.4 } else { 1.0 };
        for sf in &mut self.snow {
            sf.x -= sf.spd * 0.42 * storm_k * boost * dt;
            sf.y += sf.spd * 0.65 * storm_k * boost * dt;
            if sf.x < 0.0 {
                sf.x += 1.0;
            }
            if sf.y > 1.0 {
                sf.y -= 1.0;
                sf.x = self.rng.f32();
            }
        }

        // Animated workers pacing across all 4 bunker decks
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
        let decree_rows = (stage.cell_h * 23 / 100).clamp(4, 7);
        let scene_bot_row = stage.bot_row.saturating_sub(decree_rows);
        let scene_y0 = stage.px_y0;
        let scene_y1 = (scene_bot_row * 2) as i32;
        let scene_h = (scene_y1 - scene_y0).max(16);

        // Divide cutaway vertically: Top 24% Frozen Blizzard Surface, Bottom 76% Underground Bunker!
        let surface_h = ((scene_h as f32) * 0.24).round().clamp(6.0, 26.0) as i32;
        let ground_y = scene_y0 + surface_h;

        // 1. Exterior arctic blizzard sky (or warm golden sunrise on Victory!)
        let (sky_top, sky_bot) = if self.phase == Phase::Victory {
            (rgb(36, 48, 76), rgb(168, 114, 72))
        } else {
            let storm_t = ((-self.ext_temp() - 45) as f32 / 45.0).clamp(0.0, 1.0);
            (
                lerp_rgb(rgb(14, 24, 38), rgb(10, 16, 28), storm_t),
                lerp_rgb(rgb(28, 46, 68), rgb(22, 34, 52), storm_t),
            )
        };
        canvas.fill_rect_grad_v(0, scene_y0, canvas.pw as i32, surface_h, sky_top, sky_bot);

        // Distant snowy jagged mountain silhouette
        for x in 0..canvas.pw as i32 {
            let ridge = ((x as f32 * 0.08).sin() * 2.5 + (x as f32 * 0.21).cos() * 1.4).round() as i32;
            let ry = (ground_y - 3 - ridge.abs()).max(scene_y0);
            canvas.fill_rect_px(x, ry, 1, ground_y - ry, rgb(42, 62, 84));
        }
        // Snowpack crust on ground surface
        canvas.fill_rect_px(0, ground_y - 2, canvas.pw as i32, 3, rgb(184, 206, 224));
        canvas.fill_rect_px(0, ground_y - 2, canvas.pw as i32, 1, rgb(224, 238, 248));

        // 2. Frozen subterranean earth bedrock below ground_y
        canvas.fill_rect_grad_v(
            0,
            ground_y + 1,
            canvas.pw as i32,
            (canvas.ph as i32 - ground_y).max(1),
            rgb(20, 28, 38),
            rgb(12, 16, 24),
        );

        // 3. MASSIVE UNDERGROUND CUTAWAY FROST BUNKER!
        let bk_w = ((stage.px_w as f32) * 0.84).round().clamp(58.0, 230.0) as i32;
        let bk_h = ((scene_y1 - ground_y - 3) as f32).clamp(14.0, 74.0) as i32;
        let bk_x0 = (stage.px_w - bk_w) / 2;
        let bk_y0 = ground_y + 2;
        let bk_cx = bk_x0 + bk_w / 2;

        // Exhaust smokestack rising through the snow into the blizzard!
        let stack_w = (bk_w / 18).clamp(4, 12);
        let stack_h = (surface_h - 2).clamp(4, 18);
        canvas.fill_rect_px(bk_cx - stack_w / 2, ground_y - stack_h, stack_w, stack_h + 3, rgb(58, 66, 76));
        canvas.stroke_rect_px(bk_cx - stack_w / 2, ground_y - stack_h, stack_w, stack_h + 3, rgb(98, 112, 128));
        // Curling exhaust coal smoke puffs proportional to throttle!
        let puffs = 2 + self.throttle as usize * 2;
        for p in 0..puffs {
            let phase = (self.t * (0.9 + self.throttle as f32 * 0.25) + p as f32 * 0.42) % 1.0;
            let px = bk_cx - (phase * 18.0) as i32;
            let py = (ground_y - stack_h - 1 - (phase * 9.0) as i32).max(scene_y0);
            let col = lerp_rgb(rgb(186, 152, 118), rgb(72, 86, 102), phase);
            canvas.fill_circle_px(px, py, if phase > 0.5 { 2 } else { 1 }, col);
        }

        // Central Generator dimensions & 4 flanking worker decks
        let gen_w = (bk_w * 20 / 100).clamp(12, 42);
        let gen_x0 = bk_cx - gen_w / 2;
        let wing_w = (bk_w - gen_w - 6) / 2;
        let left_x0 = bk_x0 + 2;
        let right_x0 = gen_x0 + gen_w + 1;
        let mid_y = bk_y0 + bk_h / 2;

        // SMOOTH PIXEL THERMAL GLOW radiating outward from the central coal generator!
        let heat_power = if self.coal > 0 {
            0.32 + (self.throttle as f32) * 0.21 + (self.insulation_c as f32 * 0.012)
        } else {
            0.12
        };
        let pulse = 0.94 + 0.06 * (self.t * 5.2).sin();
        let max_rx = (bk_w as f32 * 0.52).max(1.0);
        let max_ry = (bk_h as f32 * 0.65).max(1.0);
        let inv_rx2 = 1.0 / (max_rx * max_rx);
        let inv_ry2 = 1.0 / (max_ry * max_ry);
        let fire_cy = bk_y0 + bk_h * 64 / 100;

        let warm_core = rgb(164, 86, 36);
        let warm_mid = rgb(88, 56, 38);
        let chill_cold = rgb(24, 42, 64);

        let py_lo = (bk_y0 + 1).max(0);
        let py_hi = (bk_y0 + bk_h - 1).min(canvas.ph as i32);
        let px_lo = (bk_x0 + 1).max(0);
        let px_hi = (bk_x0 + bk_w - 1).min(canvas.pw as i32);
        for py in py_lo..py_hi {
            let dy = (py - fire_cy) as f32;
            let dy2 = dy * dy * inv_ry2;
            let off = py as usize * canvas.pw;
            for px in px_lo..px_hi {
                let dx = (px - bk_cx) as f32;
                let d2 = dx * dx * inv_rx2 + dy2;
                let warmth = ((1.0 - d2 / (heat_power * 1.15).max(0.15)) * pulse).clamp(0.0, 1.0);
                let col = if warmth > 0.52 {
                    lerp_rgb(warm_mid, warm_core, (warmth - 0.52) / 0.48)
                } else {
                    lerp_rgb(chill_cold, warm_mid, warmth / 0.52)
                };
                canvas.pixels[off + px as usize] = col;
            }
        }

        // Bunker concrete outer retaining shell & frost trim
        canvas.stroke_rect_px(bk_x0, bk_y0, bk_w, bk_h, rgb(124, 146, 168));
        canvas.stroke_rect_px(bk_x0 + 1, bk_y0 + 1, bk_w - 2, bk_h - 2, rgb(48, 58, 70));

        // Deck floor girders separating upper & lower levels
        canvas.fill_rect_px(left_x0, mid_y, wing_w, 2, rgb(64, 72, 82));
        canvas.fill_rect_px(right_x0, mid_y, wing_w, 2, rgb(64, 72, 82));
        // Shaft walls separating decks from Central Generator
        canvas.fill_rect_px(gen_x0 - 1, bk_y0 + 1, 2, bk_h - 2, rgb(76, 84, 94));
        canvas.fill_rect_px(gen_x0 + gen_w, bk_y0 + 1, 2, bk_h - 2, rgb(76, 84, 94));

        // 4 Worker Decks — props & clear Russian deck labels!
        let decks = [
            (left_x0, bk_y0 + 2, wing_w, (mid_y - bk_y0 - 2).max(4), "Жилой отсек"),
            (right_x0, bk_y0 + 2, wing_w, (mid_y - bk_y0 - 2).max(4), "Теплица (Еда)"),
            (left_x0, mid_y + 2, wing_w, (bk_y0 + bk_h - mid_y - 3).max(4), "Угольная шахта"),
            (right_x0, mid_y + 2, wing_w, (bk_y0 + bk_h - mid_y - 3).max(4), "Медблок и Штаб"),
        ];
        for (di, &(dx, dy, dw, dh, dname)) in decks.iter().enumerate() {
            // Subtle room props scaled to deck dimensions
            let prop_y = dy + dh - 4;
            match di {
                0 => {
                    // Bunks & warm wall lamps
                    for k in 0..3 {
                        let bx = dx + 3 + k * (dw / 3).max(5);
                        if bx + 4 < dx + dw {
                            canvas.fill_rect_px(bx, prop_y, 5, 3, rgb(92, 74, 56));
                            canvas.fill_rect_px(bx, prop_y, 5, 1, rgb(164, 134, 96));
                        }
                    }
                }
                1 => {
                    // Hydroponic green plant beds + grow lights
                    for k in 0..3 {
                        let gx = dx + 3 + k * (dw / 3).max(5);
                        if gx + 5 < dx + dw {
                            canvas.fill_rect_px(gx, prop_y + 1, 6, 2, rgb(74, 148, 96));
                            canvas.fill_rect_px(gx + 1, dy + 2, 4, 1, rgb(246, 224, 136));
                        }
                    }
                }
                2 => {
                    // Coal seam & ore cart
                    canvas.fill_rect_px(dx + 2, prop_y - 1, (dw / 4).max(4), 4, rgb(32, 34, 42));
                    canvas.fill_rect_px(dx + dw / 2, prop_y, 6, 3, rgb(84, 72, 62));
                    canvas.fill_rect_px(dx + dw / 2 + 1, prop_y - 1, 4, 1, rgb(28, 30, 36));
                }
                _ => {
                    // Infirmary cots + glowing medical cross
                    canvas.fill_rect_px(dx + dw / 2 - 1, dy + 3, 2, 4, rgb(228, 96, 108));
                    canvas.fill_rect_px(dx + dw / 2 - 2, dy + 4, 4, 2, rgb(228, 96, 108));
                    canvas.fill_rect_px(dx + 3, prop_y + 1, 6, 2, rgb(186, 198, 212));
                }
            }
            let lbl_row = (dy / 2) as usize;
            canvas.put_text_centered(dx.max(0) as usize, dw.max(1) as usize, lbl_row, dname, self.th.text, None, false);
        }

        // Animated Worker Sprites walking along the 4 bunker decks!
        let in_temp = self.inner_temp();
        let cold_workers = in_temp < -18;
        let wk_scale = (bk_h as f32 / 38.0).clamp(0.65, 1.45);
        let wk_pal: &[(char, Rgb)] = if cold_workers {
            &[
                ('Y', rgb(168, 222, 246)),
                ('O', rgb(88, 142, 186)),
                ('B', rgb(48, 66, 92)),
            ]
        } else {
            &[
                ('Y', rgb(246, 206, 112)),
                ('O', rgb(214, 128, 62)),
                ('B', rgb(56, 68, 84)),
            ]
        };
        for wk in &self.workers {
            let (dx, dy, dw, dh, _) = decks[wk.deck];
            let wx = dx + (wk.pos * dw as f32) as i32;
            let wy = dy + dh - 3;
            let spr = if ((self.t * 6.0 + wk.phase) as i32) % 2 == 0 {
                WORKER_A
            } else {
                WORKER_B
            };
            blit_sprite_centered(
                canvas,
                spr,
                wk_pal,
                wx,
                wy,
                wk_scale,
                wk_scale,
                wk.dir < 0.0,
                Some(OUTLINE_DARK),
                None,
            );
        }

        // Roaring Central Coal Generator Furnace & Glowing Core!
        let core_w = (gen_w * 56 / 100).clamp(6, 22);
        let core_x = bk_cx - core_w / 2;
        canvas.fill_rect_px(gen_x0 + 1, bk_y0 + 2, gen_w - 2, bk_h - 4, rgb(42, 46, 56));
        // Vertical glowing boiler conduit
        let pipe_col = match self.throttle {
            1 => rgb(164, 104, 52),
            2 => rgb(224, 142, 58),
            3 => rgb(246, 174, 72),
            _ => rgb(248, 108, 72),
        };
        canvas.fill_rect_px(core_x, bk_y0 + 3, core_w, bk_h - 8, rgb(28, 26, 30));
        let flame_h = (((bk_h - 10) as f32) * (0.28 + self.throttle as f32 * 0.18)).round().max(4.0) as i32;
        let fire_base = bk_y0 + bk_h - 5;
        for dy in 0..flame_h {
            let f = dy as f32 / flame_h.max(1) as f32;
            let sway = ((self.t * 10.0 + dy as f32 * 0.5).sin() * 1.4).round() as i32;
            let w_sl = ((core_w as f32) * (1.0 - f * 0.55)).round().max(2.0) as i32;
            let c = if f < 0.35 {
                rgb(252, 232, 138)
            } else if f < 0.72 {
                pipe_col
            } else {
                rgb(212, 74, 52)
            };
            canvas.fill_rect_px(bk_cx + sway - w_sl / 2, fire_base - dy, w_sl, 1, c);
        }
        // Horizontal iron boiler ribs
        let mut ry = bk_y0 + 5;
        while ry < fire_base - 1 {
            canvas.fill_rect_px(core_x - 1, ry, core_w + 2, 1, rgb(76, 82, 92));
            ry += 5;
        }
        // Throttle & inner temp badge right on the generator crown!
        let gen_row = ((bk_y0 + 2) / 2) as usize;
        let t_lbl = format!("ПЕЧЬ УР.{}", self.throttle);
        canvas.put_text_centered(gen_x0.max(0) as usize, gen_w.max(1) as usize, gen_row, &t_lbl, self.th.gold, Some(rgb(36, 38, 46)), true);
        let tmp_row = ((bk_y0 + bk_h - 3) / 2) as usize;
        let tmp_col = if in_temp < -18 { self.th.bad } else if in_temp < -6 { self.th.warn } else { self.th.good };
        canvas.put_text_centered(
            gen_x0.max(0) as usize,
            gen_w.max(1) as usize,
            tmp_row,
            &format!("{}°C", in_temp),
            tmp_col,
            Some(rgb(28, 28, 34)),
            true,
        );

        // 4. Exterior falling blizzard snow particles (layered crisply over sky & mountain edges!)
        for sf in &self.snow {
            let sx = (sf.x * canvas.pw as f32) as i32;
            let sy = scene_y0 + (sf.y * (surface_h + 2) as f32) as i32;
            if sy >= scene_y0 && sy <= ground_y + 1 {
                let c = lerp_rgb(rgb(138, 178, 212), rgb(242, 248, 255), sf.bright);
                canvas.set_px(sx, sy, c);
            }
        }

        // Exterior blizzard weather badge & compact thermal/coal forecast in top-left/right sky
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
            " БАЛАНС: УГОЛЬ {:+}/д · ЕДА {:+}/д · ЖИТЕЛИ {} ",
            coal_net,
            self.base_food_prod() - self.daily_food_need(),
            self.colonists
        );
        let px_r = canvas.w.saturating_sub(pred_lbl.chars().count() + 4);
        if px_r > ext_lbl.chars().count() + 6 {
            canvas.put_pill(
                px_r,
                stage.top_row,
                &pred_lbl,
                self.th.text,
                rgb(26, 36, 50),
                false,
            );
        }

        // 5. Daily Russian Decrees Strip (3 crisp selectable cards above action buttons!)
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

        // Compact Coal / Food / Hope pixel gauge bars tucked inside bunker roof border
        let g_w = (bk_w / 4).clamp(12, 34);
        let g_y = bk_y0 - 1;
        draw_bar_px(canvas, bk_x0 + 2, g_y, g_w, 1, (self.coal as f32 / 100.0).clamp(0.0, 1.0), self.th.warn, self.th.gold, rgb(22, 26, 34));
        draw_bar_px(canvas, bk_x0 + bk_w - g_w - 2, g_y, g_w, 1, (self.hope as f32 / 100.0).clamp(0.0, 1.0), self.th.bad, self.th.good, rgb(22, 26, 34));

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
            if in_temp < -18 || self.coal < 15 { self.th.bad } else { self.th.accent },
        );

        let throttle_lbl = format!("Печь ур.{} ({})", self.throttle, Self::throttle_name(self.throttle));
        let btns = [
            ActionBtn::normal("↑ / ↓", &throttle_lbl, self.th.warn),
            ActionBtn::normal("1-3 / ←→", "Выбрать указ", self.th.accent2),
            ActionBtn::primary("Space", "Принять указ (след. день)", self.th.good),
            ActionBtn::normal("R", "Заново", self.th.muted),
        ];
        draw_action_buttons(canvas, &self.th, &btns);

        if self.phase == Phase::Start {
            let pulse = 0.5 + 0.5 * (self.t * 4.0).sin();
            draw_here_marker(
                canvas,
                &self.th,
                bk_cx.clamp(6, canvas.w as i32 - 6) as usize,
                ((bk_y0 - 3).max(4) / 2) as usize,
                "ГЕНЕРАТОР",
                pulse,
            );
            draw_start_card(
                canvas,
                &self.th,
                "ASHEN COLONY",
                "Управляй угольным генератором и указами, чтобы пережить 12 дней Стужи!",
                &[
                    ("▲", self.th.warn, "Генератор [↑/↓]: греет 4 палубы, но сжигает уголь"),
                    ("❄", self.th.accent2, "Мороз падает с -45°C до -90°C — утепляй бункер!"),
                    ("1-3", self.th.good, "Ежедневные указы: уголь, еда, надежда и утепление"),
                ],
                &[
                    ("↑ / ↓", "Мощность печи (1: Эконом .. 4: Перегрузка)"),
                    ("1-3 / ←→", "Выбрать указ дня на нижней панели"),
                    ("Space / Enter", "Принять указ и пережить сутки"),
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
                Some((bk_cx, fire_cy)),
                self.t,
            );
        }

        if self.help_open {
            draw_help_card(
                canvas,
                &self.th,
                "ПРАВИЛА: ASHEN COLONY",
                &[
                    "• Продержись все 12 дней Великой Стужи (мороз усиливается с -45°C до -90°C).",
                    "• Регулируй мощность центрального угольного генератора клавишами [↑ / ↓].",
                    "• Держи температуру внутри бункера выше -18°C, иначе жители начнут замерзать!",
                    "• Каждый день выбирай 1 из 3 указов [1-3 / ←→] и жми [Space], чтобы прожить день.",
                    "• Уровень 4 (Перегрузка) даёт максимум тепла, но накапливает перегрев печи.",
                    "• Утепление переборок навсегда повышает тепло бункера — бери его до бури!",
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

pub fn create_ashen_colony(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(AshenColonyGame::new(w, h))
}
