//! Gladiator Arena — Zoomed-out 32/64-bit HD Colosseum with tiled stone floor & glowing torches,
//! 5 articulated `draw_hd_gladiator` classes (Рыцарь, Лучник, Маг, Убийца, Киборг),
//! HP / Stamina / Ultimate bars, sword slash arcs & arcane spell shockwaves,
//! combo hits, and live Russian fight commentary.

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::font::draw_big_centered;
use crate::engine::hd::{draw_hd_gladiator, HD_OUTLINE};
use crate::engine::hd_atlas::{fill_tiled_hd, TileId};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_start_card, draw_top_stats,
    draw_turn_banner, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
use crate::games::crypto::{
    clamp_bet, clear_calm_stage, fmt_rub, fmt_signed_rub, step_bet, StageRect, BET_STEPS,
    COL_CYAN_HI, COL_CYAN_MID, COL_EMERALD_HI, COL_EMERALD_MID, COL_GOLD_HI, COL_GOLD_LO,
    COL_GOLD_MID, COL_RUBY_HI, COL_RUBY_MID, COL_SILVER_HI, COL_SILVER_LO, START_BANK,
};
use crate::term::Key;

#[derive(Clone, Copy)]
struct Archetype {
    class_id: usize, // 0=Knight, 1=Archer, 2=Mage, 3=Assassin, 4=SiegeMech
    name: &'static str,
    trait_ru: &'static str,
    body_col: Rgb,
    accent: Rgb,
    max_hp: i32,
    atk_min: i32,
    atk_max: i32,
    crit_chance: f32,
    block_chance: f32,
    dodge_chance: f32,
    combo_chance: f32,
    ranged: bool,
}

const ARCHETYPES: &[Archetype] = &[
    Archetype {
        class_id: 0,
        name: "РЫЦАРЬ",
        trait_ru: "Щит · Блок 28%",
        body_col: rgb(164, 186, 214),
        accent: rgb(96, 182, 242),
        max_hp: 136,
        atk_min: 14,
        atk_max: 21,
        crit_chance: 0.14,
        block_chance: 0.28,
        dodge_chance: 0.06,
        combo_chance: 0.14,
        ranged: false,
    },
    Archetype {
        class_id: 1,
        name: "ЛУЧНИК",
        trait_ru: "Лук · Крит 30%",
        body_col: rgb(104, 178, 134),
        accent: COL_GOLD_HI,
        max_hp: 112,
        atk_min: 15,
        atk_max: 23,
        crit_chance: 0.30,
        block_chance: 0.06,
        dodge_chance: 0.22,
        combo_chance: 0.26,
        ranged: true,
    },
    Archetype {
        class_id: 2,
        name: "МАГ",
        trait_ru: "Посох · Волна",
        body_col: rgb(148, 108, 214),
        accent: COL_CYAN_HI,
        max_hp: 116,
        atk_min: 17,
        atk_max: 26,
        crit_chance: 0.24,
        block_chance: 0.14,
        dodge_chance: 0.10,
        combo_chance: 0.18,
        ranged: true,
    },
    Archetype {
        class_id: 3,
        name: "УБИЙЦА",
        trait_ru: "Клинки · Комбо",
        body_col: rgb(176, 78, 102),
        accent: COL_RUBY_HI,
        max_hp: 108,
        atk_min: 14,
        atk_max: 22,
        crit_chance: 0.32,
        block_chance: 0.06,
        dodge_chance: 0.26,
        combo_chance: 0.38,
        ranged: false,
    },
    Archetype {
        class_id: 4,
        name: "КИБОРГ",
        trait_ru: "Пушка · Броня",
        body_col: rgb(156, 168, 192),
        accent: rgb(252, 168, 72),
        max_hp: 142,
        atk_min: 16,
        atk_max: 24,
        crit_chance: 0.18,
        block_chance: 0.20,
        dodge_chance: 0.05,
        combo_chance: 0.16,
        ranged: true,
    },
];

#[derive(Clone, Copy)]
enum VfxKind {
    SlashArc { dir: f32 },
    SpellWave,
    EnergyBolt { x0: f32, y0: f32 },
}

#[derive(Clone, Copy)]
struct CombatVfx {
    hx: f32,
    hy: f32,
    col: Rgb,
    ttl: f32,
    max_ttl: f32,
    kind: VfxKind,
}

#[derive(Clone)]
struct Fighter {
    arch: usize,
    hp: i32,
    max_hp: i32,
    stamina: f32, // 0.0..1.0
    ult: f32,     // 0.0..1.0
    combo: u32,
    odds: f64,
    lunge: f32,
    hit_flash: f32,
    shield_flash: f32,
    phase: f32,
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
    pick: usize,
    speed_mult: usize,

    fighters: [Fighter; 2],
    phase: ArenaPhase,
    next_attacker: usize,
    strike_cd: f32,
    winner: Option<usize>,
    last_delta: i64,
    battle_log: String,
    vfx: Vec<CombatVfx>,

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
            stamina: 1.0,
            ult: 0.0,
            combo: 0,
            odds: 1.9,
            lunge: 0.0,
            hit_flash: 0.0,
            shield_flash: 0.0,
            phase: 0.0,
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
            vfx: Vec::new(),
            t: 0.0,
            shake_t: 0.0,
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
        };
        g.new_matchup();
        g
    }

    fn rating(a: &Archetype, form_bonus: f64) -> f64 {
        let avg_dmg = (a.atk_min + a.atk_max) as f64
            * 0.5
            * (1.0 + a.crit_chance as f64 * 0.62 + a.combo_chance as f64 * 0.32);
        let ehp = a.max_hp as f64 / (1.0 - a.block_chance as f64 * 0.45 - a.dodge_chance as f64 * 0.82);
        (avg_dmg * ehp).sqrt() * form_bonus
    }

    fn new_matchup(&mut self) {
        let a0 = self.rng.range_usize(0, ARCHETYPES.len());
        let mut a1 = self.rng.range_usize(0, ARCHETYPES.len());
        if a1 == a0 {
            a1 = (a0 + 1 + self.rng.range_usize(0, ARCHETYPES.len() - 1)) % ARCHETYPES.len();
        }
        let b0 = self.rng.range_f32(0.92, 1.10) as f64;
        let b1 = self.rng.range_f32(0.92, 1.10) as f64;
        let r0 = Self::rating(&ARCHETYPES[a0], b0);
        let r1 = Self::rating(&ARCHETYPES[a1], b1);
        let p0 = (r0 / (r0 + r1)).clamp(0.30, 0.70);
        let p1 = 1.0 - p0;
        let o0 = ((0.95 / p0).clamp(1.35, 3.15) * 100.0).round() / 100.0;
        let o1 = ((0.95 / p1).clamp(1.35, 3.15) * 100.0).round() / 100.0;

        self.fighters = [
            Fighter {
                arch: a0,
                hp: ARCHETYPES[a0].max_hp,
                max_hp: ARCHETYPES[a0].max_hp,
                stamina: 1.0,
                ult: 0.0,
                combo: 0,
                odds: o0,
                lunge: 0.0,
                hit_flash: 0.0,
                shield_flash: 0.0,
                phase: 0.0,
                ko: false,
            },
            Fighter {
                arch: a1,
                hp: ARCHETYPES[a1].max_hp,
                max_hp: ARCHETYPES[a1].max_hp,
                stamina: 1.0,
                ult: 0.0,
                combo: 0,
                odds: o1,
                lunge: 0.0,
                hit_flash: 0.0,
                shield_flash: 0.0,
                phase: 1.7,
                ko: false,
            },
        ];
        self.vfx.clear();
        self.phase = ArenaPhase::Betting;
        self.winner = None;
        self.speed_mult = 1;
        self.bet = clamp_bet(self.bet, self.bank);
        self.battle_log = format!(
            "КОЛИЗЕЙ: {} (×{:.2}) ПРОТИВ {} (×{:.2}) — ВЫБЕРИ ЧЕМПИОНА!",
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
        self.strike_cd = 0.42;
        self.battle_log = "ГОНГ ПРОЗВУЧАЛ! ГЛАДИАТОРЫ СХОДЯТСЯ НА КАМЕННОЙ АРЕНЕ!".to_string();
        sfx.play(SfxKind::Boost);
    }

    fn fighter_coords_hd(st: &StageRect, side: usize, lunge: f32) -> (f32, f32, f32) {
        let wall_h = (st.hdh() as f32 * 0.52) as i32;
        let floor_y = st.hy0() + wall_h;
        let base_sep = (st.hdw() as f32 * 0.21).clamp(32.0, 112.0);
        let dir = if side == 0 { 1.0 } else { -1.0 };
        let lunge_hx = lunge * base_sep * 0.62;
        let hcx = st.hcx() as f32 - dir * base_sep + dir * lunge_hx;
        let feet_y = floor_y as f32 + (st.hdh() - wall_h) as f32 * 0.68;
        let size = (st.hdh() as f32 * 0.27).clamp(10.0, 20.5);
        (hcx, feet_y, size)
    }

    fn execute_strike(&mut self, sfx: &mut Sfx) {
        let atk_i = self.next_attacker;
        let def_i = 1 - atk_i;

        let atk_a = ARCHETYPES[self.fighters[atk_i].arch];
        let def_a = ARCHETYPES[self.fighters[def_i].arch];

        self.fighters[atk_i].lunge = if atk_a.ranged { 0.42 } else { 1.0 };
        self.fighters[atk_i].stamina = (self.fighters[atk_i].stamina - 0.34).max(0.05);

        let st = StageRect::compute(self.w, self.h, 2);
        let (ax, a_feet, a_s) = Self::fighter_coords_hd(&st, atk_i, self.fighters[atk_i].lunge);
        let (dx, d_feet, d_s) = Self::fighter_coords_hd(&st, def_i, self.fighters[def_i].lunge);
        let clash_hx = dx;
        let clash_hy = d_feet - d_s * 0.52;
        let def_col_cell = (dx * 0.5).clamp(st.x0 as f32 + 4.0, (st.x0 + st.w - 4) as f32);
        let pop_row = ((clash_hy * 0.5) - 2.0).max(st.y0 as f32 + 3.0);
        let dir = if atk_i == 0 { 1.0 } else { -1.0 };

        // Spawn class-appropriate HD weapon/spell VFX!
        if atk_a.class_id == 2 {
            // Mage: arcane shockwave + beam
            self.vfx.push(CombatVfx {
                hx: clash_hx,
                hy: clash_hy,
                col: atk_a.accent,
                ttl: 0.42,
                max_ttl: 0.42,
                kind: VfxKind::SpellWave,
            });
            self.vfx.push(CombatVfx {
                hx: clash_hx,
                hy: clash_hy,
                col: atk_a.accent,
                ttl: 0.26,
                max_ttl: 0.26,
                kind: VfxKind::EnergyBolt { x0: ax + dir * a_s * 0.8, y0: a_feet - a_s * 0.6 },
            });
        } else if atk_a.ranged {
            // Archer / Cyborg: glowing energy bolt
            self.vfx.push(CombatVfx {
                hx: clash_hx,
                hy: clash_hy,
                col: atk_a.accent,
                ttl: 0.28,
                max_ttl: 0.28,
                kind: VfxKind::EnergyBolt { x0: ax + dir * a_s * 0.8, y0: a_feet - a_s * 0.55 },
            });
        } else {
            // Knight / Assassin: crescent sword/dagger slash arc!
            self.vfx.push(CombatVfx {
                hx: clash_hx - dir * d_s * 0.3,
                hy: clash_hy,
                col: atk_a.accent,
                ttl: 0.34,
                max_ttl: 0.34,
                kind: VfxKind::SlashArc { dir },
            });
        }

        // Ultimate check
        let is_ult = self.fighters[atk_i].ult >= 1.0;
        if is_ult {
            self.fighters[atk_i].ult = 0.0;
            self.vfx.push(CombatVfx {
                hx: clash_hx,
                hy: clash_hy,
                col: COL_GOLD_HI,
                ttl: 0.50,
                max_ttl: 0.50,
                kind: VfxKind::SpellWave,
            });
        }

        // Dodge check (costs defender stamina)
        if !is_ult && self.fighters[def_i].stamina >= 0.22 && self.rng.f32() < def_a.dodge_chance {
            self.fighters[def_i].stamina = (self.fighters[def_i].stamina - 0.22).max(0.0);
            self.fighters[atk_i].combo = 0;
            self.battle_log = format!("УКЛОН! {} уходит от выпада {} и готовит контратаку!", def_a.name, atk_a.name);
            sfx.play(SfxKind::Jump);
            self.popups.push(def_col_cell, pop_row, "УКЛОН!", self.th.bg, self.th.accent2);
            self.fighters[def_i].ult = (self.fighters[def_i].ult + 0.26).min(1.0);
            self.next_attacker = def_i;
            return;
        }

        let mut dmg = self.rng.range_i32(atk_a.atk_min, atk_a.atk_max);
        let is_crit = !is_ult && self.rng.f32() < atk_a.crit_chance;
        let is_block = !is_ult && self.rng.f32() < def_a.block_chance;

        // Combo streak multiplier!
        if !is_block {
            self.fighters[atk_i].combo = (self.fighters[atk_i].combo + 1).min(5);
        } else {
            self.fighters[atk_i].combo = 0;
        }
        let combo = self.fighters[atk_i].combo;
        if combo >= 2 {
            dmg = (dmg as f32 * (1.0 + (combo - 1) as f32 * 0.14)).round() as i32;
        }

        if is_ult {
            dmg = (dmg as f32 * 1.68).round() as i32;
            self.shake_t = 0.30;
            sfx.play(SfxKind::Crash);
            self.particles.burst(&mut self.rng, clash_hx * 0.5, clash_hy, 42, 58.0, COL_GOLD_HI, atk_a.accent, 20.0);
            self.battle_log = format!("УЛЬТА! {} обрушивает сокрушительный удар на -{} HP!", atk_a.name, dmg);
            self.popups.push(def_col_cell, pop_row, format!("-{} УЛЬТА!", dmg), self.th.bg, COL_GOLD_HI);
        } else if is_block {
            dmg = (dmg as f32 * 0.40).round().max(3.0) as i32;
            self.fighters[def_i].shield_flash = 0.44;
            sfx.play(SfxKind::Deflect);
            self.particles.burst(&mut self.rng, clash_hx * 0.5, clash_hy, 18, 36.0, COL_CYAN_HI, COL_SILVER_HI, 18.0);
            self.battle_log = format!("БЛОК ЩИТОМ! {} гасит атаку {} (-{} HP)", def_a.name, atk_a.name, dmg);
            self.popups.push(def_col_cell, pop_row, format!("БЛОК -{}", dmg), self.th.bg, COL_CYAN_MID);
        } else if is_crit {
            dmg = (dmg as f32 * 1.52).round() as i32;
            self.shake_t = 0.24;
            sfx.play(SfxKind::Slash);
            self.particles.burst(&mut self.rng, clash_hx * 0.5, clash_hy, 32, 48.0, COL_GOLD_HI, COL_RUBY_HI, 22.0);
            self.battle_log = if combo >= 2 {
                format!("КРИТ КОМБО ×{}! {} разрывает оборону {} на -{} HP!", combo, atk_a.name, def_a.name, dmg)
            } else {
                format!("КРИТ! {} пробивает броню {} на -{} HP!", atk_a.name, def_a.name, dmg)
            };
            self.popups.push(def_col_cell, pop_row, format!("-{} КРИТ!", dmg), self.th.bg, self.th.bad);
        } else {
            sfx.play(SfxKind::Hit);
            self.particles.burst(&mut self.rng, clash_hx * 0.5, clash_hy, 14, 30.0, COL_GOLD_MID, atk_a.accent, 20.0);
            self.battle_log = if combo >= 2 {
                format!("СЕРИЯ ×{}! {} наносит -{} HP бойцу {}!", combo, atk_a.name, dmg, def_a.name)
            } else {
                format!("{} атакует {} и наносит -{} HP!", atk_a.name, def_a.name, dmg)
            };
            self.popups.push(
                def_col_cell,
                pop_row,
                if combo >= 2 { format!("-{} ×{}", dmg, combo) } else { format!("-{}", dmg) },
                self.th.bg,
                self.th.warn,
            );
        }

        self.fighters[def_i].hp = (self.fighters[def_i].hp - dmg).max(0);
        self.fighters[def_i].hit_flash = 0.30;
        self.fighters[atk_i].ult = (self.fighters[atk_i].ult + 0.28).min(1.0);
        self.fighters[def_i].ult = (self.fighters[def_i].ult + 0.34).min(1.0);

        if self.fighters[def_i].hp <= 0 {
            self.fighters[def_i].ko = true;
            self.winner = Some(atk_i);
            self.phase = ArenaPhase::Finished;
            self.shake_t = 0.44;
            if atk_i == self.pick {
                let payout = (self.bet as f64 * self.fighters[atk_i].odds).round() as i64;
                self.bank += payout;
                if self.bank > self.best {
                    self.best = self.bank;
                }
                self.last_delta = payout - self.bet;
                self.battle_log = format!(
                    "ПОБЕДА! {} — ЧЕМПИОН КОЛИЗЕЯ! Выигрыш: +{}!",
                    atk_a.name,
                    fmt_rub(payout)
                );
                sfx.play(SfxKind::Win);
                self.particles.burst(&mut self.rng, st.cx_px() as f32, clash_hy - 8.0, 56, 62.0, COL_GOLD_HI, COL_EMERALD_HI, 22.0);
            } else {
                self.last_delta = -self.bet;
                self.battle_log = format!(
                    "НОКАУТ! {} одержал победу — ставка {} сгорела.",
                    atk_a.name,
                    fmt_rub(self.bet)
                );
                sfx.play(SfxKind::Crash);
            }
            self.bet = clamp_bet(self.bet, self.bank);
            return;
        }

        // Combo follow-up chance when attacker still has stamina!
        let do_chain = !is_block
            && !is_ult
            && self.fighters[atk_i].stamina >= 0.35
            && self.fighters[atk_i].combo < 3
            && self.rng.f32() < atk_a.combo_chance;
        if do_chain {
            self.next_attacker = atk_i;
            self.strike_cd = 0.30;
        } else {
            self.next_attacker = def_i;
            self.strike_cd = self.rng.range_f32(0.56, 0.80);
        }
    }

    fn refill(&mut self, sfx: &mut Sfx) {
        self.bank = START_BANK;
        self.bet = 100;
        self.new_matchup();
        sfx.play(SfxKind::Coin);
    }

    fn draw_hd_bar(canvas: &mut PixelCanvas, hx: i32, hy: i32, w: i32, h: i32, frac: f32, col_l: Rgb, col_r: Rgb) {
        let f = frac.clamp(0.0, 1.0);
        canvas.fill_rect_hd(hx, hy, w, h, rgb(16, 15, 24));
        let fw = ((w as f32) * f).round() as i32;
        if fw > 0 {
            canvas.fill_rect_grad_h_hd(hx, hy, fw, h, col_l, col_r);
            if h >= 3 {
                canvas.fill_rect_alpha_hd(hx, hy, fw, 1, rgb(255, 255, 255), 0.30);
            }
        }
        canvas.stroke_rect_hd(hx, hy, w, h, HD_OUTLINE);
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
        self.vfx.retain_mut(|v| {
            v.ttl -= dt;
            v.ttl > 0.0
        });
        for f in &mut self.fighters {
            if !f.ko {
                f.phase += dt * if self.phase == ArenaPhase::Fighting { 6.5 } else { 3.2 };
                f.stamina = (f.stamina + dt * 0.28 * self.speed_mult as f32).min(1.0);
            }
            if f.lunge > 0.0 {
                f.lunge = (f.lunge - dt * 3.8).max(0.0);
            }
            if f.hit_flash > 0.0 {
                f.hit_flash = (f.hit_flash - dt * 2.6).max(0.0);
            }
            if f.shield_flash > 0.0 {
                f.shield_flash = (f.shield_flash - dt * 2.4).max(0.0);
            }
        }

        if self.started && self.phase == ArenaPhase::Fighting {
            self.strike_cd -= dt * self.speed_mult as f32;
            if self.strike_cd <= 0.0 {
                self.execute_strike(sfx);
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
            "GLADIATOR ARENA · КОЛИЗЕЙ HD",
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
                if self.winner == Some(self.pick) {
                    self.th.good
                } else {
                    self.th.bad
                }
            }
        };
        draw_turn_banner(canvas, &self.th, 1, &self.battle_log, b_col);

        let st = StageRect::compute(canvas.w, canvas.h, 2);
        let shake_hx = if self.shake_t > 0.0 {
            ((self.t * 82.0).sin() * 5.0 * (self.shake_t / 0.44)).round() as i32
        } else {
            0
        };

        // 1. ZOOMED-OUT GRAND COLOSSEUM WALLS, ARCHES, TORCHES & PERSPECTIVE TILED FLOOR!
        let wall_h = (st.hdh() as f32 * 0.52) as i32;
        let floor_hy = st.hy0() + wall_h;
        let floor_h = (st.hdh() - wall_h).max(8);

        // Evening twilight sky -> Colosseum limestone tiers
        canvas.fill_rect_grad_v_hd(st.hx0(), st.hy0(), st.hdw(), wall_h / 2, rgb(16, 14, 28), rgb(34, 25, 38));
        canvas.fill_rect_grad_v_hd(st.hx0(), st.hy0() + wall_h / 2, st.hdw(), wall_h - wall_h / 2, rgb(44, 34, 40), rgb(30, 24, 30));

        // Colosseum stone colonnade arches + flickering wall torches with volumetric orange glow!
        let arch_w = (st.hdw() / 9).clamp(24, 56);
        let arch_h = (wall_h * 52 / 100).clamp(8, 22);
        let arch_y = floor_hy - arch_h;
        let mut ax = st.hx0() + 8;
        let mut pillar_i = 0;
        while ax + arch_w < st.hx0() + st.hdw() - 6 {
            // Recessed arch alcove
            canvas.fill_rect_grad_v_hd(ax + 4, arch_y + 3, arch_w - 8, arch_h - 3, rgb(14, 11, 20), rgb(22, 17, 26));
            canvas.fill_ellipse_hd(ax + arch_w / 2, arch_y + 4, (arch_w - 8) / 2, 3, rgb(14, 11, 20));
            canvas.stroke_rect_hd(ax + 3, arch_y + 2, arch_w - 6, arch_h - 2, rgb(66, 54, 54));
            // Stone pillar highlight
            canvas.fill_rect_grad_h_hd(ax - 2, arch_y, 5, arch_h, rgb(76, 62, 58), rgb(38, 30, 32));
            // Flickering wall torch sconce on every pillar!
            let tx = ax;
            let ty = arch_y + arch_h / 2;
            let fl = 0.65 + 0.35 * (self.t * 11.0 + pillar_i as f32 * 1.9).sin();
            canvas.radial_glow_hd(tx, ty - 1, 18, 10, rgb(252, 148, 56), 0.34 * fl);
            canvas.fill_rect_hd(tx - 1, ty, 3, 3, rgb(92, 74, 58));
            canvas.fill_sphere_hd(tx, ty - 2, 1.5 + fl * 0.6, COL_GOLD_HI, rgb(255, 252, 232), COL_RUBY_MID, None);
            ax += arch_w + 4;
            pillar_i += 1;
        }

        // Perspective tiled sandstone & marble Colosseum floor!
        canvas.fill_rect_grad_v_hd(st.hx0(), floor_hy, st.hdw(), floor_h, rgb(64, 50, 38), rgb(34, 25, 20));
        // Wall baseboard cornice + seamless PixelLab stone Colosseum floor texture!
        canvas.fill_rect_grad_v_hd(st.hx0(), floor_hy - 1, st.hdw(), 3, rgb(104, 82, 64), rgb(48, 36, 28));
        fill_tiled_hd(canvas, st.hx0(), floor_hy + 2, st.hdw(), (floor_h - 2).max(1), TileId::CathedralStone, false, 0, 0, 0.85, 0.34);

        // Perspective stone tile grid lines
        let seam_c = rgb(44, 34, 26);
        for row_i in 1..=4 {
            let f = (row_i as f32 / 4.5).powf(1.35);
            let gy = floor_hy + (f * floor_h as f32) as i32;
            canvas.fill_rect_alpha_hd(st.hx0(), gy, st.hdw(), 1, seam_c, 0.55);
        }
        let vp_x = st.hcx() as f32 + shake_hx as f32;
        for k in -6..=6 {
            let x_top = vp_x + k as f32 * (st.hdw() as f32 * 0.08);
            let x_bot = vp_x + k as f32 * (st.hdw() as f32 * 0.14);
            canvas.aa_line_hd(x_top, floor_hy as f32, x_bot, (floor_hy + floor_h) as f32, seam_c, 0.45);
        }

        // Carved central Colosseum battle ring oval!
        let ring_cy = floor_hy + (floor_h * 56) / 100;
        let ring_rx = (st.hdw() as f32 * 0.36) as i32;
        let ring_ry = (floor_h as f32 * 0.36).max(4.0) as i32;
        canvas.stroke_ellipse_hd(st.hcx() + shake_hx, ring_cy, ring_rx, ring_ry, rgb(118, 92, 68));
        canvas.stroke_ellipse_hd(st.hcx() + shake_hx, ring_cy, (ring_rx - 8).max(8), (ring_ry - 2).max(2), rgb(88, 66, 48));

        // 2. TOP HUD: HD HP / STAMINA / ULTIMATE BARS + FIGHTER HEADERS!
        let bar_hdw = ((st.hdw() - 52) / 2).clamp(30, 190);
        let hp_h = if st.hdh() >= 70 { 4 } else { 3 };
        let bar_hy = st.hy0() + 5;
        let left_bhx = st.hx0() + 8;
        let right_bhx = st.hx0() + st.hdw() - bar_hdw - 8;

        for side in 0..2 {
            let f = &self.fighters[side];
            let arch = ARCHETYPES[f.arch];
            let bhx = if side == 0 { left_bhx } else { right_bhx };
            let is_pick = self.pick == side;
            let hp_frac = f.hp as f32 / f.max_hp.max(1) as f32;

            let hdr_r = (st.y0 + 1).min(st.y0 + st.h - 2);
            let combo_str = if f.combo >= 2 { format!(" · ×{}", f.combo) } else { String::new() };
            let hdr_txt = format!(
                "{}{} ({}) · ×{:.2} · {}/{} HP{}",
                if is_pick { "★ " } else { "" },
                arch.name,
                arch.trait_ru,
                f.odds,
                f.hp,
                f.max_hp,
                combo_str
            );
            canvas.put_text_clipped(
                (bhx / 2).max(0) as usize,
                hdr_r,
                (bar_hdw / 2).max(8) as usize,
                &hdr_txt,
                if is_pick { COL_GOLD_HI } else { arch.accent },
                None,
                true,
            );

            // HP bar
            let hp_l = if hp_frac > 0.35 { arch.accent } else { self.th.bad };
            let hp_r = if hp_frac > 0.35 { COL_EMERALD_HI } else { COL_RUBY_HI };
            Self::draw_hd_bar(canvas, bhx, bar_hy, bar_hdw, hp_h, hp_frac, hp_l, hp_r);
            if is_pick {
                canvas.stroke_rect_hd(bhx - 1, bar_hy - 1, bar_hdw + 2, hp_h + 2, COL_GOLD_HI);
            }
            // Stamina bar (cyan) + Ultimate charge bar (gold) side-by-side or stacked!
            let half_w = (bar_hdw - 4) / 2;
            Self::draw_hd_bar(canvas, bhx, bar_hy + hp_h + 1, half_w, 2, f.stamina, rgb(42, 134, 186), COL_CYAN_HI);
            let ult_glow = if f.ult >= 0.99 { COL_GOLD_HI } else { COL_GOLD_MID };
            Self::draw_hd_bar(canvas, bhx + half_w + 4, bar_hy + hp_h + 1, bar_hdw - half_w - 4, 2, f.ult, COL_GOLD_LO, ult_glow);
        }

        // Dramatic VS medallion in upper center
        if st.hdh() >= 48 {
            draw_big_centered(canvas, st.cx_px(), st.py0 + 3, "VS", 1, 1, COL_GOLD_HI, self.th.bad, true);
        } else {
            canvas.put_pill(st.x0 + st.w / 2 - 2, st.y0 + 2, "VS", self.th.bg, self.th.gold, true);
        }

        // 3. ZOOMED-OUT 32/64-BIT HD GLADIATORS (`draw_hd_gladiator`)!
        for side in 0..2 {
            let f = &self.fighters[side];
            let arch = ARCHETYPES[f.arch];
            let (mut gx, mut feet_y, g_size) = Self::fighter_coords_hd(&st, side, f.lunge);
            gx += shake_hx as f32;
            if f.ko {
                feet_y += g_size * 0.25;
            }

            // Pick spotlight aura on floor in betting phase
            if self.pick == side && self.phase == ArenaPhase::Betting {
                let rad_y = (g_size * 0.34).max(3.0) as i32;
                canvas.radial_glow_hd(gx as i32, feet_y as i32, rad_y * 3, rad_y, COL_GOLD_HI, 0.34);
                canvas.stroke_ellipse_hd(gx as i32, feet_y as i32, rad_y * 2, rad_y, COL_GOLD_HI);
            }
            // Ultimate ready aura!
            if f.ult >= 0.99 && !f.ko {
                canvas.radial_glow_hd(
                    gx as i32,
                    (feet_y - g_size * 0.5) as i32,
                    (g_size * 1.4) as i32,
                    (g_size * 0.8) as i32,
                    COL_GOLD_HI,
                    0.28 + 0.12 * (self.t * 9.0).sin(),
                );
            }

            let flash = if f.hit_flash > 0.12 {
                Some(COL_RUBY_HI)
            } else if f.ko {
                Some(COL_SILVER_LO)
            } else {
                None
            };

            draw_hd_gladiator(
                canvas,
                gx,
                feet_y,
                g_size,
                arch.class_id,
                f.phase,
                side == 0,
                f.lunge > 0.22,
                arch.body_col,
                arch.accent,
                flash,
            );

            // Curved glowing cyan shield energy dome on Block!
            if f.shield_flash > 0.0 {
                let dir = if side == 0 { 1.0 } else { -1.0 };
                let shx = (gx + dir * g_size * 0.72) as i32;
                let shy = (feet_y - g_size * 0.48) as i32;
                canvas.radial_glow_hd(shx, shy, (g_size * 0.9) as i32, (g_size * 0.7) as i32, COL_CYAN_HI, f.shield_flash);
                canvas.stroke_ellipse_hd(shx, shy, (g_size * 0.75) as i32, (g_size * 0.55) as i32, COL_CYAN_HI);
            }
        }

        // 4. SWORD SLASH ARCS, ARCANE SPELL SHOCKWAVES & ENERGY BOLTS!
        for v in &self.vfx {
            let p = 1.0 - (v.ttl / v.max_ttl.max(0.01)).clamp(0.0, 1.0);
            let alpha = (1.0 - p).clamp(0.0, 1.0);
            match v.kind {
                VfxKind::SlashArc { dir } => {
                    canvas.radial_glow_hd(v.hx as i32, v.hy as i32, 22, 12, v.col, alpha * 0.45);
                    let r = 10.0 + p * 8.0;
                    let mut prev_pt: Option<(f32, f32)> = None;
                    for s in 0..=8 {
                        let a = -1.25 + (s as f32 / 8.0) * 2.50;
                        let px = v.hx + dir * a.cos() * r * 1.8;
                        let py = v.hy + a.sin() * r;
                        if let Some((lx, ly)) = prev_pt {
                            canvas.aa_line_hd(lx, ly, px, py, rgb(255, 254, 244), alpha);
                            canvas.aa_line_hd(lx - dir * 2.0, ly, px - dir * 2.0, py, v.col, alpha * 0.85);
                        }
                        prev_pt = Some((px, py));
                    }
                }
                VfxKind::SpellWave => {
                    let ry = (4.0 + p * 22.0) as i32;
                    let rx = ry * 2;
                    canvas.radial_glow_hd(v.hx as i32, v.hy as i32, rx, ry, v.col, alpha * 0.42);
                    canvas.stroke_ellipse_hd(v.hx as i32, v.hy as i32, rx, ry, lerp_rgb(rgb(20, 18, 28), v.col, alpha));
                    canvas.stroke_ellipse_hd(v.hx as i32, v.hy as i32, (rx * 7) / 10, (ry * 7) / 10, lerp_rgb(rgb(20, 18, 28), rgb(255, 255, 255), alpha * 0.8));
                }
                VfxKind::EnergyBolt { x0, y0 } => {
                    canvas.aa_line_hd(x0, y0, v.hx, v.hy, v.col, alpha * 0.95);
                    canvas.aa_line_hd(x0, y0 - 0.8, v.hx, v.hy - 0.8, rgb(255, 254, 240), alpha * 0.85);
                    canvas.radial_glow_hd(v.hx as i32, v.hy as i32, 16, 8, v.col, alpha * 0.55);
                }
            }
        }

        // Finished banner pill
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

        canvas.stroke_rect_hd(st.hx0(), st.hy0(), st.hdw(), st.hdh(), self.th.border);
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
                ArenaPhase::Fighting => vec![ActionBtn::primary(
                    "Space",
                    if self.speed_mult == 1 { "УСКОРИТЬ ×2" } else { "ОБЫЧНАЯ ×1" },
                    self.th.gold,
                )],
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
                "Колизей HD: 5 классов гладиаторов, комбо-серии, щиты и волны заклинаний!",
                &[
                    ("5 КЛАССОВ", self.th.accent, "Рыцарь, Лучник, Маг, Убийца и Киборг"),
                    ("КОМБО", COL_EMERALD_MID, "Выносливость даёт уклоны и серии ударов!"),
                    ("УЛЬТА", self.th.gold, "Золотая шкала запускает сокрушительную ульту"),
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
                    "• 5 классов: Рыцарь (щит), Лучник (крит), Маг (волна), Убийца (комбо), Киборг (пушка).",
                    "• Выбирай бойца [←/→] или [1/2], ставку [↑/↓], другую пару [X].",
                    "• У бойцов 3 шкалы: HP, Выносливость (голубая — комбо и уклоны) и Ульта (золотая).",
                    "• Победа твоего чемпиона платит Ставка × Коэффициент!",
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
