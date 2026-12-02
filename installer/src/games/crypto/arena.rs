//! Gladiator Arena — Giant side-by-side scaled animated pixel-art Gladiators
//! (Рыцарь, Берсерк, Киборг, Тень) clashing in a grand Colosseum with attack lunges,
//! shield sparks, crits, huge pixel HP bars, and fair live betting odds.

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::font::draw_big_centered;
use crate::engine::sprite::{blit_sprite_centered, ParticlePool, PopupManager, OUTLINE_DARK};
use crate::engine::ui::{
    draw_action_buttons, draw_bar_px, draw_gameover_card, draw_help_card, draw_start_card,
    draw_top_stats, draw_turn_banner, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
use crate::games::crypto::{
    clamp_bet, clear_calm_stage, fmt_rub, fmt_signed_rub, step_bet, StageRect, BET_STEPS,
    COL_CYAN_HI, COL_CYAN_MID, COL_EMERALD_HI, COL_GOLD_HI, COL_GOLD_LO, COL_GOLD_MID,
    COL_RUBY_HI, COL_RUBY_MID, COL_SILVER_HI, COL_SILVER_LO, COL_SILVER_MID, START_BANK,
};
use crate::term::Key;

// 16×14 Pixel-art Gladiator Sprites (facing RIGHT; flip_x=true for Right Gladiator!)
const KNIGHT_IDLE: &[&str] = &[
    ".....GGGG.......",
    "....SSSSSS......",
    "....SCCCCS....W.",
    "....SSSSSS....W.",
    "...SSGGGGSS..WW.",
    "..BBSSSSSSBGWW..",
    "..BBSSGGSSGG....",
    "..BBBSSSSBBB....",
    "..BBBGGGGBBB....",
    "...BBSSSSBB.....",
    "....SS..SS......",
    "....SS..SS......",
    "...DDD..DDD.....",
    "...DDD..DDD.....",
];

const KNIGHT_ATK: &[&str] = &[
    "......GGGG......",
    ".....SSSSSS.....",
    ".....SCCCCS.....",
    ".....SSSSSS.....",
    "....SSGGGGSS....",
    "...BBSSSSSSGGGGW",
    "...BBSSGGSSWWWWW",
    "...BBBSSSSBB....",
    "...BBBGGGG......",
    "....BBSSSS......",
    "...SS...SS......",
    "..SS.....SS.....",
    ".DDD.....DDD....",
    ".DDD.....DDD....",
];

const BERSERK_IDLE: &[&str] = &[
    "..W........W....",
    "..WW.RRRR.WW....",
    "...WWRRRRWW.....",
    "....RGGGGGR...SS",
    "...RRRRRRRR..SSS",
    "..OORRRRRROOGSS.",
    "..OORGGGGROOO...",
    "...OORRRROO.....",
    "....OOGGOO......",
    "....RRRRRR......",
    "...RR....RR.....",
    "...RR....RR.....",
    "..DDD....DDD....",
    "..DDD....DDD....",
];

const BERSERK_ATK: &[&str] = &[
    "...W........W...",
    "...WW.RRRR.WW...",
    "....WWRRRRWW....",
    ".....RGGGGGR....",
    "....RRRRRRRR.SSS",
    "...OORRRRRROOSSS",
    "...OORGGGGROOSSS",
    "....OORRRROO.SS.",
    ".....OOGGOO.....",
    "....RRRRRR......",
    "...RR...RR......",
    "..RR.....RR.....",
    ".DDD.....DDD....",
    ".DDD.....DDD....",
];

const CYBORG_IDLE: &[&str] = &[
    "....SSSSSS......",
    "...SSCCCCSS.....",
    "...SCCCCCCSS..C.",
    "...SSSSSSSS..CC.",
    "..TTSSCCSSSTCC..",
    "..TTSSSSSSTCC...",
    "..TTTCCCCCTT....",
    "...TTSSSSTT.....",
    "...TTCCCCTT.....",
    "....SS..SS......",
    "....SS..SS......",
    "...TT....TT.....",
    "...DD....DD.....",
    "...DD....DD.....",
];

const CYBORG_ATK: &[&str] = &[
    ".....SSSSSS.....",
    "....SSCCCCSS....",
    "....SCCCCCCSS...",
    "....SSSSSSSS....",
    "...TTSSCCSSST...",
    "...TTSSSSSSTCCCC",
    "...TTTCCCCCWWWWW",
    "....TTSSSSTCCCC.",
    "....TTCCCCT.....",
    "...SS....SS.....",
    "..SS......SS....",
    ".TT........TT...",
    ".DD........DD...",
    ".DD........DD...",
];

const SHADOW_IDLE: &[&str] = &[
    "....PPPPPP......",
    "...PPPPPPPP.....",
    "...PPKGGKPP.....",
    "...PPPPPPPP..W..",
    "..DDPPPPPPDDWW..",
    "..DDPPGGPPDWW...",
    "...DDPPPPDD.....",
    "....PPGGPP......",
    "....PPPPPP......",
    "...PP....PP.....",
    "...PP....PP.....",
    "..DD......DD....",
    "..DD......DD....",
    "................",
];

const SHADOW_ATK: &[&str] = &[
    ".....PPPPPP.....",
    "....PPPPPPPP....",
    "....PPKGGKPP....",
    "....PPPPPPPP....",
    "...DDPPPPPPDDWW.",
    "...DDPPGGPPDWWWW",
    "....DDPPPPDDWW..",
    ".....PPGGPP.....",
    "....PPPPPP......",
    "...PP....PP.....",
    "..PP......PP....",
    ".DD........DD...",
    ".DD........DD...",
    "................",
];

const GLAD_PAL: &[(char, Rgb)] = &[
    ('W', rgb(246, 248, 252)),
    ('S', COL_SILVER_HI),
    ('T', COL_SILVER_MID),
    ('D', COL_SILVER_LO),
    ('G', COL_GOLD_HI),
    ('O', rgb(176, 102, 54)),
    ('R', COL_RUBY_MID),
    ('B', rgb(64, 118, 178)),
    ('C', COL_CYAN_HI),
    ('P', rgb(138, 92, 198)),
    ('K', rgb(18, 14, 24)),
];

#[derive(Clone, Copy)]
struct Archetype {
    name: &'static str,
    trait_ru: &'static str,
    accent: Rgb,
    max_hp: i32,
    atk_min: i32,
    atk_max: i32,
    crit_chance: f32,
    block_chance: f32,
    dodge_chance: f32,
    idle: &'static [&'static str],
    atk: &'static [&'static str],
}

const ARCHETYPES: &[Archetype] = &[
    Archetype {
        name: "РЫЦАРЬ",
        trait_ru: "Щит · Блок 28%",
        accent: rgb(96, 178, 232),
        max_hp: 132,
        atk_min: 14,
        atk_max: 21,
        crit_chance: 0.14,
        block_chance: 0.28,
        dodge_chance: 0.06,
        idle: KNIGHT_IDLE,
        atk: KNIGHT_ATK,
    },
    Archetype {
        name: "БЕРСЕРК",
        trait_ru: "Топор · Крит 32%",
        accent: COL_RUBY_MID,
        max_hp: 118,
        atk_min: 16,
        atk_max: 26,
        crit_chance: 0.32,
        block_chance: 0.08,
        dodge_chance: 0.08,
        idle: BERSERK_IDLE,
        atk: BERSERK_ATK,
    },
    Archetype {
        name: "КИБОРГ",
        trait_ru: "Плазма · Точность",
        accent: COL_CYAN_MID,
        max_hp: 124,
        atk_min: 16,
        atk_max: 23,
        crit_chance: 0.22,
        block_chance: 0.16,
        dodge_chance: 0.12,
        idle: CYBORG_IDLE,
        atk: CYBORG_ATK,
    },
    Archetype {
        name: "ТЕНЬ",
        trait_ru: "Клинки · Уклон 26%",
        accent: rgb(186, 134, 238),
        max_hp: 108,
        atk_min: 15,
        atk_max: 24,
        crit_chance: 0.28,
        block_chance: 0.06,
        dodge_chance: 0.26,
        idle: SHADOW_IDLE,
        atk: SHADOW_ATK,
    },
];

#[derive(Clone)]
struct Fighter {
    arch: usize,
    hp: i32,
    max_hp: i32,
    rage: f32, // 0.0..1.0
    odds: f64,
    lunge: f32,   // 0..1 forward attack lunge
    hit_flash: f32,
    shield_flash: f32,
    ko: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ArenaPhase {
    Betting,
    Fighting,
    Finished,
}

pub struct GladiatorArena {
    w: usize,
    h: usize,
    th: Theme,
    rng: Rng,
    started: bool,
    ever_played: bool,
    show_help: bool,

    bank: i64,
    best: i64,
    bet: i64,
    pick: usize, // 0 = left, 1 = right
    speed_mult: usize,

    fighters: [Fighter; 2],
    phase: ArenaPhase,
    next_attacker: usize,
    strike_cd: f32,
    winner: Option<usize>,
    last_delta: i64,
    battle_log: String,

    t: f32,
    shake_t: f32,
    particles: ParticlePool,
    popups: PopupManager,
}

impl GladiatorArena {
    fn new(w: usize, h: usize) -> Self {
        let dummy = Fighter {
            arch: 0,
            hp: 120,
            max_hp: 120,
            rage: 0.0,
            odds: 1.9,
            lunge: 0.0,
            hit_flash: 0.0,
            shield_flash: 0.0,
            ko: false,
        };
        let mut g = Self {
            w,
            h,
            th: THEMES[theme_index_by_key("noir")],
            rng: Rng::from_time(),
            started: false,
            ever_played: false,
            show_help: false,
            bank: START_BANK,
            best: START_BANK,
            bet: 100,
            pick: 0,
            speed_mult: 1,
            fighters: [dummy.clone(), dummy],
            phase: ArenaPhase::Betting,
            next_attacker: 0,
            strike_cd: 0.5,
            winner: None,
            last_delta: 0,
            battle_log: "Выбери гладиатора [←/→] и жми [Space] чтобы начать бой!".to_string(),
            t: 0.0,
            shake_t: 0.0,
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
        };
        g.new_matchup();
        g
    }

    fn rating(a: &Archetype, form_bonus: f64) -> f64 {
        let avg_dmg = (a.atk_min + a.atk_max) as f64 * 0.5 * (1.0 + a.crit_chance as f64 * 0.65);
        let ehp = a.max_hp as f64 / (1.0 - a.block_chance as f64 * 0.45 - a.dodge_chance as f64 * 0.85);
        (avg_dmg * ehp).sqrt() * form_bonus
    }

    fn new_matchup(&mut self) {
        let a0 = self.rng.range_usize(0, ARCHETYPES.len());
        let mut a1 = self.rng.range_usize(0, ARCHETYPES.len());
        if a1 == a0 {
            a1 = (a0 + 1) % ARCHETYPES.len();
        }
        let b0 = self.rng.range_f32(0.92, 1.10) as f64;
        let b1 = self.rng.range_f32(0.92, 1.10) as f64;
        let r0 = Self::rating(&ARCHETYPES[a0], b0);
        let r1 = Self::rating(&ARCHETYPES[a1], b1);
        let p0 = (r0 / (r0 + r1)).clamp(0.30, 0.70);
        let p1 = 1.0 - p0;
        let o0 = ((0.95 / p0).clamp(1.35, 3.10) * 100.0).round() / 100.0;
        let o1 = ((0.95 / p1).clamp(1.35, 3.10) * 100.0).round() / 100.0;

        self.fighters = [
            Fighter {
                arch: a0,
                hp: ARCHETYPES[a0].max_hp,
                max_hp: ARCHETYPES[a0].max_hp,
                rage: 0.0,
                odds: o0,
                lunge: 0.0,
                hit_flash: 0.0,
                shield_flash: 0.0,
                ko: false,
            },
            Fighter {
                arch: a1,
                hp: ARCHETYPES[a1].max_hp,
                max_hp: ARCHETYPES[a1].max_hp,
                rage: 0.0,
                odds: o1,
                lunge: 0.0,
                hit_flash: 0.0,
                shield_flash: 0.0,
                ko: false,
            },
        ];
        self.phase = ArenaPhase::Betting;
        self.winner = None;
        self.speed_mult = 1;
        self.bet = clamp_bet(self.bet, self.bank);
        self.battle_log = format!(
            "ДУЭЛЬ: {} (×{:.2}) ПРОТИВ {} (×{:.2}) — ДЕЛАЙ СТАВКУ!",
            ARCHETYPES[a0].name, o0, ARCHETYPES[a1].name, o1
        );
    }

    fn start_fight(&mut self, sfx: &mut Sfx) {
        if self.bank < BET_STEPS[0] {
            return;
        }
        self.bet = clamp_bet(self.bet, self.bank);
        self.bank -= self.bet;
        self.phase = ArenaPhase::Fighting;
        self.next_attacker = (self.rng.next_u64() & 1) as usize;
        self.strike_cd = 0.45;
        self.battle_log = "БОЙ НАЧАЛСЯ! ГЛАДИАТОРЫ СХОДЯТСЯ В ЦЕНТРЕ КОЛИЗЕЯ!".to_string();
        sfx.play(SfxKind::Boost);
    }

    fn execute_strike(&mut self, sfx: &mut Sfx) {
        let atk_i = self.next_attacker;
        let def_i = 1 - atk_i;
        self.next_attacker = def_i;

        let atk_a = ARCHETYPES[self.fighters[atk_i].arch];
        let def_a = ARCHETYPES[self.fighters[def_i].arch];

        self.fighters[atk_i].lunge = 1.0;

        let st = StageRect::compute(self.w, self.h, 2);
        let clash_x = st.cx_px() as f32 + if atk_i == 0 { 8.0 } else { -8.0 };
        let clash_y = st.py0 as f32 + st.ph as f32 * 0.60;
        let def_col_cell = (st.x0 + st.w / 2) as f32 + if def_i == 0 { -16.0 } else { 16.0 };
        let pop_row = (st.y0 + st.h / 2 - 2).max(st.y0 + 3) as f32;

        // Check Special Attack (when rage >= 1.0)
        let is_special = self.fighters[atk_i].rage >= 1.0;
        if is_special {
            self.fighters[atk_i].rage = 0.0;
        }

        // Check Dodge
        if !is_special && self.rng.f32() < def_a.dodge_chance {
            self.battle_log = format!("{} молниеносно УКЛОНИЛСЯ от удара {}!", def_a.name, atk_a.name);
            sfx.play(SfxKind::Jump);
            self.popups.push(def_col_cell, pop_row, "УКЛОН!", self.th.bg, self.th.accent2);
            self.fighters[def_i].rage = (self.fighters[def_i].rage + 0.25).min(1.0);
            return;
        }

        let mut dmg = self.rng.range_i32(atk_a.atk_min, atk_a.atk_max);
        let is_crit = !is_special && self.rng.f32() < atk_a.crit_chance;
        let is_block = !is_special && self.rng.f32() < def_a.block_chance;

        if is_special {
            dmg = (dmg as f32 * 1.65).round() as i32;
            self.shake_t = 0.28;
            sfx.play(SfxKind::Crash);
            self.particles.burst(&mut self.rng, clash_x, clash_y, 38, 56.0, COL_GOLD_HI, atk_a.accent, 20.0);
            self.battle_log = format!("СПЕЦУДАР! {} наносит сокрушительные -{} урона!", atk_a.name, dmg);
            self.popups.push(def_col_cell, pop_row, format!("-{} СПЕЦ!", dmg), self.th.bg, COL_GOLD_HI);
        } else if is_block {
            dmg = (dmg as f32 * 0.42).round().max(3.0) as i32;
            self.fighters[def_i].shield_flash = 0.40;
            sfx.play(SfxKind::Deflect);
            self.particles.burst(&mut self.rng, clash_x, clash_y, 18, 36.0, COL_CYAN_HI, COL_SILVER_HI, 18.0);
            self.battle_log = format!("БЛОК! {} отразил щитом удар {} (-{} HP)", def_a.name, atk_a.name, dmg);
            self.popups.push(def_col_cell, pop_row, format!("БЛОК -{}", dmg), self.th.bg, COL_CYAN_MID);
        } else if is_crit {
            dmg = (dmg as f32 * 1.55).round() as i32;
            self.shake_t = 0.24;
            sfx.play(SfxKind::Slash);
            self.particles.burst(&mut self.rng, clash_x, clash_y, 30, 48.0, COL_GOLD_HI, COL_RUBY_HI, 22.0);
            self.battle_log = format!("КРИТ! {} пробивает броню {} на -{} HP!", atk_a.name, def_a.name, dmg);
            self.popups.push(def_col_cell, pop_row, format!("-{} КРИТ!", dmg), self.th.bg, self.th.bad);
        } else {
            sfx.play(SfxKind::Hit);
            self.particles.burst(&mut self.rng, clash_x, clash_y, 14, 30.0, COL_GOLD_MID, COL_SILVER_HI, 20.0);
            self.battle_log = format!("{} бьёт {} на -{} HP!", atk_a.name, def_a.name, dmg);
            self.popups.push(def_col_cell, pop_row, format!("-{}", dmg), self.th.bg, self.th.warn);
        }

        self.fighters[def_i].hp = (self.fighters[def_i].hp - dmg).max(0);
        self.fighters[def_i].hit_flash = 0.30;
        self.fighters[atk_i].rage = (self.fighters[atk_i].rage + 0.28).min(1.0);
        self.fighters[def_i].rage = (self.fighters[def_i].rage + 0.35).min(1.0);

        if self.fighters[def_i].hp <= 0 {
            self.fighters[def_i].ko = true;
            self.winner = Some(atk_i);
            self.phase = ArenaPhase::Finished;
            self.shake_t = 0.42;

            if atk_i == self.pick {
                let payout = (self.bet as f64 * self.fighters[atk_i].odds).round() as i64;
                self.bank += payout;
                if self.bank > self.best {
                    self.best = self.bank;
                }
                self.last_delta = payout - self.bet;
                self.battle_log = format!(
                    "ПОБЕДА! {} ЧЕМПИОН АРЕНЫ! Твой выигрыш: +{}!",
                    atk_a.name,
                    fmt_rub(payout)
                );
                sfx.play(SfxKind::Win);
                self.particles.burst(&mut self.rng, st.cx_px() as f32, clash_y - 10.0, 56, 62.0, COL_GOLD_HI, COL_EMERALD_HI, 22.0);
            } else {
                self.last_delta = -self.bet;
                self.battle_log = format!(
                    "НОКАУТ! {} победил — твоя ставка {} сгорела.",
                    atk_a.name,
                    fmt_rub(self.bet)
                );
                sfx.play(SfxKind::Crash);
            }
            self.bet = clamp_bet(self.bet, self.bank);
        }
    }

    fn refill(&mut self, sfx: &mut Sfx) {
        self.bank = START_BANK;
        self.bet = 100;
        self.new_matchup();
        sfx.play(SfxKind::Coin);
    }
}

impl Game for GladiatorArena {
    fn title(&self) -> &str {
        "Gladiator Arena"
    }

    fn resize(&mut self, w: usize, h: usize) {
        self.w = w;
        self.h = h;
    }

    fn set_theme(&mut self, theme: Theme) {
        self.th = theme;
    }

    fn on_key(&mut self, key: Key, sfx: &mut Sfx) {
        if self.show_help {
            if matches!(key, Key::Help | Key::Space | Key::Enter | Key::Esc) {
                self.show_help = false;
                sfx.play(SfxKind::Select);
            }
            return;
        }
        if key == Key::Help {
            self.show_help = true;
            sfx.play(SfxKind::Select);
            return;
        }

        if !self.started {
            if matches!(key, Key::Space | Key::Enter) {
                self.started = true;
                self.ever_played = true;
                sfx.play(SfxKind::Confirm);
            }
            return;
        }

        let broke = self.phase != ArenaPhase::Fighting && self.bank < BET_STEPS[0];
        if key == Key::Restart {
            if broke {
                self.refill(sfx);
            } else if self.phase != ArenaPhase::Fighting {
                self.new_matchup();
                sfx.play(SfxKind::Select);
            }
            return;
        }
        if broke {
            if matches!(key, Key::Space | Key::Enter) {
                self.refill(sfx);
            }
            return;
        }

        match self.phase {
            ArenaPhase::Betting => match key {
                Key::Left | Key::Digit(1) => {
                    self.pick = 0;
                    sfx.play(SfxKind::Select);
                }
                Key::Right | Key::Digit(2) => {
                    self.pick = 1;
                    sfx.play(SfxKind::Select);
                }
                Key::Up => {
                    self.bet = step_bet(self.bet, 1, self.bank);
                    sfx.play(SfxKind::Chip);
                }
                Key::Down => {
                    self.bet = step_bet(self.bet, -1, self.bank);
                    sfx.play(SfxKind::Chip);
                }
                Key::Alt => {
                    self.new_matchup();
                    sfx.play(SfxKind::Select);
                }
                Key::Space | Key::Enter => self.start_fight(sfx),
                _ => {}
            },
            ArenaPhase::Fighting => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.speed_mult = if self.speed_mult == 1 { 2 } else { 1 };
                    sfx.play(SfxKind::Select);
                }
            }
            ArenaPhase::Finished => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.new_matchup();
                    sfx.play(SfxKind::Confirm);
                }
            }
        }
    }

    fn step(&mut self, dt: f32, sfx: &mut Sfx) {
        self.t += dt;
        self.particles.step(dt);
        self.popups.step(dt);
        if self.shake_t > 0.0 {
            self.shake_t = (self.shake_t - dt).max(0.0);
        }
        for f in &mut self.fighters {
            if f.lunge > 0.0 {
                f.lunge = (f.lunge - dt * 3.8).max(0.0);
            }
            if f.hit_flash > 0.0 {
                f.hit_flash = (f.hit_flash - dt * 2.5).max(0.0);
            }
            if f.shield_flash > 0.0 {
                f.shield_flash = (f.shield_flash - dt * 2.5).max(0.0);
            }
        }

        if self.started && self.phase == ArenaPhase::Fighting {
            self.strike_cd -= dt * self.speed_mult as f32;
            if self.strike_cd <= 0.0 {
                self.execute_strike(sfx);
                self.strike_cd = self.rng.range_f32(0.58, 0.84);
            }
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        clear_calm_stage(canvas, &self.th);

        let broke = self.phase != ArenaPhase::Fighting && self.bank < BET_STEPS[0];
        let a0 = ARCHETYPES[self.fighters[0].arch];
        let a1 = ARCHETYPES[self.fighters[1].arch];
        let chosen_name = if self.pick == 0 { a0.name } else { a1.name };
        let chosen_odds = self.fighters[self.pick].odds;

        draw_top_stats(
            canvas,
            &self.th,
            "GLADIATOR ARENA · КОЛИЗЕЙ",
            &[
                ("Банк:", fmt_rub(self.bank), self.th.gold),
                ("Ставка:", fmt_rub(self.bet), self.th.accent2),
                ("Боец:", format!("{} ×{:.2}", chosen_name, chosen_odds), self.th.accent),
                ("Рекорд:", fmt_rub(self.best), self.th.good),
            ],
            None,
        );

        let b_col = match self.phase {
            ArenaPhase::Betting => self.th.gold,
            ArenaPhase::Fighting => self.th.accent,
            ArenaPhase::Finished => {
                if self.winner == Some(self.pick) { self.th.good } else { self.th.bad }
            }
        };
        draw_turn_banner(canvas, &self.th, 1, &self.battle_log, b_col);

        let st = StageRect::compute(canvas.w, canvas.h, 2);
        let shake_x = if self.shake_t > 0.0 {
            ((self.t * 82.0).sin() * 2.8 * (self.shake_t / 0.42)).round() as i32
        } else {
            0
        };

        // Grand Colosseum Backdrop!
        let sky_top = rgb(20, 14, 24);
        let wall_col = rgb(40, 31, 36);
        let sand_top = rgb(58, 44, 34);
        let sand_bot = rgb(36, 26, 21);

        let wall_h = (st.ph as f32 * 0.56) as i32;
        let floor_y = st.py0 + wall_h;
        canvas.fill_rect_grad_v(st.px0, st.py0, st.pw, wall_h, sky_top, wall_col);
        canvas.fill_rect_grad_v(st.px0, floor_y, st.pw, (st.ph - wall_h).max(4), sand_top, sand_bot);
        canvas.fill_rect_px(st.px0, floor_y, st.pw, 2, rgb(86, 66, 52));

        // Colosseum stone arches silhouette across the upper wall!
        let arch_w = (st.pw / 9).clamp(10, 28);
        let arch_h = (wall_h / 2).clamp(6, 22);
        let arch_y = floor_y - arch_h;
        let arch_dark = rgb(18, 13, 20);
        let mut ax = st.px0 + 4;
        while ax + arch_w < st.px0 + st.pw - 3 {
            canvas.fill_rect_px(ax + 2, arch_y + 2, arch_w - 4, arch_h - 2, arch_dark);
            canvas.stroke_rect_px(ax + 1, arch_y + 1, arch_w - 2, arch_h - 1, rgb(64, 50, 52));
            // Subtle flickering torch beside every second pillar
            let flick = 0.5 + 0.5 * (self.t * 9.0 + ax as f32).sin();
            canvas.fill_rect_px(ax, arch_y + arch_h / 2, 1, 2, lerp_rgb(COL_GOLD_LO, COL_GOLD_HI, flick));
            ax += arch_w + 2;
        }

        // Arena central combat ring oval on the sand floor!
        let ring_cy = floor_y + ((st.ph - wall_h) as f32 * 0.56) as i32;
        let ring_rx = (st.pw as f32 * 0.36) as i32;
        let ring_ry = ((st.ph - wall_h) as f32 * 0.36).max(4.0) as i32;
        canvas.fill_ellipse_px(st.cx_px() + shake_x, ring_cy, ring_rx, ring_ry, rgb(68, 52, 40));
        canvas.fill_ellipse_px(st.cx_px() + shake_x, ring_cy, (ring_rx - 3).max(4), (ring_ry - 2).max(2), rgb(54, 41, 32));

        // HUGE Side-by-side HP Bars & Fighter Headers at top of Colosseum!
        let bar_w = ((st.pw - 22) / 2).clamp(14, 96);
        let bar_h = if st.ph >= 72 { 5 } else { 3 };
        let bar_y = st.py0 + 6;
        let left_bx = st.px0 + 4;
        let right_bx = st.px0 + st.pw - bar_w - 4;

        for side in 0..2 {
            let f = &self.fighters[side];
            let arch = ARCHETYPES[f.arch];
            let bx = if side == 0 { left_bx } else { right_bx };
            let is_pick = self.pick == side;
            let hp_frac = f.hp as f32 / f.max_hp.max(1) as f32;

            // Header name + odds + pick star
            let hdr_r = (st.y0 + 1).min(st.y0 + st.h - 2);
            let hdr_txt = format!(
                "{}{} ({}) · ×{:.2} · {}/{} HP",
                if is_pick { "★ " } else { "" },
                arch.name,
                arch.trait_ru,
                f.odds,
                f.hp,
                f.max_hp
            );
            canvas.put_text_clipped(
                bx.max(0) as usize,
                hdr_r,
                bar_w as usize,
                &hdr_txt,
                if is_pick { COL_GOLD_HI } else { arch.accent },
                None,
                true,
            );

            // Huge pixel HP bar
            let hp_left = if hp_frac > 0.35 { arch.accent } else { self.th.bad };
            let hp_right = if hp_frac > 0.35 { COL_GOLD_HI } else { COL_RUBY_HI };
            draw_bar_px(canvas, bx, bar_y, bar_w, bar_h, hp_frac, hp_left, hp_right, rgb(22, 18, 24));
            canvas.stroke_rect_px(bx - 1, bar_y - 1, bar_w + 2, bar_h + 2, if is_pick { COL_GOLD_HI } else { self.th.border });

            // Rage / Special meter slim bar right below HP
            draw_bar_px(canvas, bx, bar_y + bar_h + 2, bar_w, 2, f.rage, COL_GOLD_LO, COL_GOLD_HI, rgb(18, 16, 22));
        }

        // Dramatic VS medallion in upper center!
        if st.ph >= 48 {
            draw_big_centered(canvas, st.cx_px(), st.py0 + 3, "VS", 1, 1, COL_GOLD_HI, self.th.bad, true);
        } else {
            canvas.put_pill(st.x0 + st.w / 2 - 2, st.y0 + 2, "VS", self.th.bg, self.th.gold, true);
        }

        // GIANT Side-by-Side Scaled Animated Pixel-Art Gladiators (~28×26px+ on 270×65!)
        let glad_sc_y = ((st.ph as f32 * 0.44 / 14.0).min(st.pw as f32 * 0.24 / 16.0)).clamp(0.95, 2.55);
        let glad_sc_x = (glad_sc_y * 1.12).clamp(1.0, 2.8);

        let base_sep = (st.pw as f32 * 0.19).clamp(14.0, 56.0) as i32;
        let glad_cy = floor_y + ((st.ph - wall_h) as f32 * 0.24) as i32;

        for side in 0..2 {
            let f = &self.fighters[side];
            let arch = ARCHETYPES[f.arch];
            let dir: i32 = if side == 0 { 1 } else { -1 };
            let lunge_px = (f.lunge * (base_sep as f32 * 0.65)).round() as i32;
            let bob = if f.ko {
                (6.0 * glad_sc_y * 0.5) as i32
            } else {
                ((self.t * 3.8 + side as f32 * 1.9).sin() * 1.5).round() as i32
            };
            let gx = st.cx_px() + shake_x - dir * base_sep + dir * lunge_px;
            let gy = glad_cy + bob;

            // Ground shadow oval beneath each gladiator
            let sh_y = gy + (7.0 * glad_sc_y) as i32;
            canvas.fill_ellipse_px(gx, sh_y, (7.0 * glad_sc_x) as i32, (2.2 * glad_sc_y).max(2.0) as i32, rgb(24, 18, 15));

            // Selection spotlight under picked fighter in betting phase
            if self.pick == side && self.phase == ArenaPhase::Betting {
                let rad = (9.0 * glad_sc_x) as i32;
                canvas.stroke_circle_px(gx, sh_y, rad.min(20), COL_GOLD_HI);
            }

            let spr = if f.lunge > 0.25 { arch.atk } else { arch.idle };
            let flash = if f.hit_flash > 0.12 {
                Some(COL_RUBY_HI)
            } else if f.ko {
                Some(COL_SILVER_LO)
            } else {
                None
            };
            blit_sprite_centered(
                canvas,
                spr,
                GLAD_PAL,
                gx,
                gy,
                glad_sc_x,
                glad_sc_y,
                side == 1,
                Some(OUTLINE_DARK),
                flash,
            );

            // Shield block energy arc!
            if f.shield_flash > 0.0 {
                canvas.stroke_circle_px(gx + dir * (4.0 * glad_sc_x) as i32, gy, (8.0 * glad_sc_y) as i32, COL_CYAN_HI);
            }
        }

        // Finished banner pill at bottom of arena
        if self.phase == ArenaPhase::Finished {
            if let Some(wi) = self.winner {
                let w_arch = ARCHETYPES[self.fighters[wi].arch];
                let res_txt = format!(
                    " ★ ЧЕМПИОН: {} (×{:.2}) · Итог ставки: {} ",
                    w_arch.name,
                    self.fighters[wi].odds,
                    fmt_signed_rub(self.last_delta)
                );
                let pill_c = if wi == self.pick { self.th.good } else { self.th.bad };
                let rx = st.x0 + st.w.saturating_sub(res_txt.chars().count() + 2) / 2;
                canvas.put_pill(rx, st.y0 + st.h - 2, &res_txt, self.th.bg, pill_c, true);
            }
        }

        canvas.stroke_rect_px(st.px0, st.py0, st.pw, st.ph, self.th.border);
        self.particles.render(canvas);
        self.popups.render(canvas);

        let btns: Vec<ActionBtn> = if broke {
            vec![ActionBtn::primary("R / Space", "Новые 1 000 ₽", self.th.gold)]
        } else {
            match self.phase {
                ArenaPhase::Betting => vec![
                    ActionBtn::primary("Space", "НАЧАТЬ БОЙ!", self.th.gold),
                    ActionBtn::normal("←/→", "Выбор бойца", self.th.accent),
                    ActionBtn::normal("↑/↓", "Ставка", self.th.accent2),
                    ActionBtn::normal("X", "Другая пара", self.th.muted),
                ],
                ArenaPhase::Fighting => vec![
                    ActionBtn::primary("Space", if self.speed_mult == 1 { "УСКОРИТЬ ×2" } else { "ОБЫЧНАЯ ×1" }, self.th.gold),
                ],
                ArenaPhase::Finished => vec![
                    ActionBtn::primary("Space", "СЛЕДУЮЩИЙ БОЙ", self.th.gold),
                    ActionBtn::normal("?", "Правила", self.th.muted),
                ],
            }
        };
        draw_action_buttons(canvas, &self.th, &btns);

        if !self.started {
            draw_start_card(
                canvas,
                &self.th,
                "GLADIATOR ARENA",
                "Выбери своего чемпиона Колизея, поставь фишки и болей в живом бою!",
                &[
                    ("БОЙЦЫ", self.th.accent, "Рыцарь, Берсерк, Киборг и Тень — у каждого свой стиль"),
                    ("КОЭФ.", self.th.gold, "Честные коэффициенты рассчитываются по силе пары"),
                    ("СПЕЦ", self.th.bad, "Шкала ярости заряжает сокрушительный спецудар!"),
                ],
                &[
                    ("← / → / 1-2", "Выбрать левого или правого гладиатора"),
                    ("↑ / ↓", "Изменить размер ставки"),
                    ("Space", "НАЧАТЬ БОЙ / Ускорить ×2"),
                    ("X", "Подобрать другую пару бойцов"),
                ],
                self.t,
            );
        } else if broke {
            draw_gameover_card(
                canvas,
                &self.th,
                "КАЗНА ПУСТА",
                "У тебя не осталось фишек для ставок в Колизее.",
                "Нажми [R] или [Space] — мгновенно получишь новые 1 000 ₽!",
                &format!("Лучший банк: {}", fmt_rub(self.best)),
                false,
                None,
                self.t,
            );
        } else if self.show_help {
            draw_help_card(
                canvas,
                &self.th,
                "ПРАВИЛА: GLADIATOR ARENA",
                &[
                    "• На арену выходят 2 из 4 классов: Рыцарь (щит), Берсерк (крит), Киборг (плазма), Тень (уклон).",
                    "• Выбирай бойца клавишами [←/→] или [1/2], ставку — [↑/↓], другую пару — [X].",
                    "• Нажми [Space] — начнётся живой поединок с критами, блоками, уклонениями и спецударами!",
                    "• Если твой чемпион победит, ты забираешь Ставка × Коэффициент.",
                    "• Закончился банк? Нажми [R] для мгновенных новых 1 000 ₽.",
                ],
            );
        }
    }

    fn score(&self) -> i64 {
        self.bank
    }

    fn best(&self) -> i64 {
        self.best
    }

    fn ever_played(&self) -> bool {
        self.ever_played
    }
}

pub fn create_tty_arena(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(GladiatorArena::new(w, h))
}
