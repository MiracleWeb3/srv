//! TTY Buckshot — 32/64-bit Moody Noir Tabletop Duel vs Hooded Dealer Silhouette,
//! 3D shaded pump/double-barrel shotgun (`fill_capsule_hd` + wood stock + volumetric muzzle flash),
//! glossy 3D red LIVE / cyan BLANK shotgun shells, and 5 tactical items
//! (Лупа, Пиво, Наручники, Пила, Аптечка) with clear Russian tooltips.

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::hd::{draw_hd_felt_table, draw_hd_shotgun, HD_OUTLINE};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_start_card, draw_top_stats,
    draw_turn_banner, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
use crate::games::crypto::{
    draw_bevel_tile_hd, fmt_rub, StageRect, COL_CYAN_HI, COL_CYAN_MID, COL_GOLD_HI, COL_GOLD_LO,
    COL_GOLD_MID, COL_RUBY_HI, COL_RUBY_MID, COL_SILVER_HI, COL_SILVER_LO, COL_SILVER_MID,
    START_BANK,
};
use crate::term::Key;

const ITEM_COUNT: usize = 5;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Turn {
    ReloadReveal,
    Player,
    DealerThink,
    ShotAnim,
    StageClear,
    GameOver,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AimTarget {
    Dealer,
    Player,
}

#[derive(Clone, Copy)]
struct EjectedShell {
    hx: f32,
    hy: f32,
    vhx: f32,
    vhy: f32,
    live: bool,
    ttl: f32,
}

pub struct TtyBuckshot {
    w: usize,
    h: usize,
    th: Theme,
    rng: Rng,
    started: bool,
    ever_played: bool,
    show_help: bool,

    stage_num: usize,
    bank: i64,
    best: i64,
    max_hp: i32,
    player_hp: i32,
    dealer_hp: i32,

    // Chamber: true = live (red), false = blank (cyan); top = last element
    chamber: Vec<bool>,
    reload_live: usize,
    reload_blank: usize,
    peeked_shell: Option<bool>,
    saw_active: bool,
    dealer_cuffed: bool,

    // Counts of [0:Лупа, 1:Пиво, 2:Наручники, 3:Пила, 4:Аптечка]
    player_items: [u8; ITEM_COUNT],
    dealer_items: [u8; ITEM_COUNT],

    turn: Turn,
    aim: AimTarget,
    shooter_is_player: bool,
    pending_live: bool,
    anim_t: f32,
    dealer_timer: f32,
    dealer_recoil: f32,
    dealer_smirk_t: f32,
    gun_kick: f32,
    shake_t: f32,
    muzzle_t: f32,
    last_log: String,
    ejected: Vec<EjectedShell>,

    t: f32,
    particles: ParticlePool,
    popups: PopupManager,
}

impl TtyBuckshot {
    fn new(w: usize, h: usize) -> Self {
        let mut g = Self {
            w,
            h,
            th: THEMES[theme_index_by_key("noir")],
            rng: Rng::from_time(),
            started: false,
            ever_played: false,
            show_help: false,
            stage_num: 1,
            bank: START_BANK,
            best: START_BANK,
            max_hp: 3,
            player_hp: 3,
            dealer_hp: 3,
            chamber: Vec::new(),
            reload_live: 0,
            reload_blank: 0,
            peeked_shell: None,
            saw_active: false,
            dealer_cuffed: false,
            player_items: [1, 1, 1, 1, 1],
            dealer_items: [1, 1, 0, 1, 1],
            turn: Turn::Player,
            aim: AimTarget::Dealer,
            shooter_is_player: true,
            pending_live: false,
            anim_t: 0.0,
            dealer_timer: 0.0,
            dealer_recoil: 0.0,
            dealer_smirk_t: 0.0,
            gun_kick: 0.0,
            shake_t: 0.0,
            muzzle_t: 0.0,
            last_log: "Заряжен новый магазин — твой ход!".to_string(),
            ejected: Vec::new(),
            t: 0.0,
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
        };
        g.start_stage(1, false);
        g
    }

    fn start_stage(&mut self, stage: usize, grant_items: bool) {
        self.stage_num = stage;
        self.max_hp = match stage {
            1 => 3,
            2 => 4,
            _ => 5,
        };
        self.player_hp = self.max_hp;
        self.dealer_hp = self.max_hp;
        self.dealer_cuffed = false;
        self.player_items = [0; ITEM_COUNT];
        self.dealer_items = [0; ITEM_COUNT];
        if grant_items {
            self.deal_items(4);
        } else {
            self.player_items = [1, 1, 1, 1, 1];
            self.dealer_items = [1, 1, 0, 1, 1];
        }
        self.load_chamber(true);
    }

    fn deal_items(&mut self, count: usize) {
        for _ in 0..count {
            let tot_p: u8 = self.player_items.iter().sum();
            if tot_p < 8 {
                let idx = self.rng.range_usize(0, ITEM_COUNT);
                self.player_items[idx] = self.player_items[idx].saturating_add(1).min(3);
            }
            let tot_d: u8 = self.dealer_items.iter().sum();
            if tot_d < 6 {
                // Dealer sticks to Loupe(0), Beer(1), Saw(3), Medkit(4)
                let pool = [0usize, 1, 3, 4];
                let idx = pool[self.rng.range_usize(0, pool.len())];
                self.dealer_items[idx] = self.dealer_items[idx].saturating_add(1).min(3);
            }
        }
    }

    fn load_chamber(&mut self, player_first: bool) {
        let total = self.rng.range_usize(3, 8);
        let live = self.rng.range_usize(1, total).clamp(1, total - 1);
        let blank = total - live;
        self.chamber.clear();
        for _ in 0..live {
            self.chamber.push(true);
        }
        for _ in 0..blank {
            self.chamber.push(false);
        }
        self.rng.shuffle(&mut self.chamber);
        self.reload_live = live;
        self.reload_blank = blank;
        self.peeked_shell = None;
        self.saw_active = false;
        self.aim = AimTarget::Dealer;
        self.turn = Turn::ReloadReveal;
        self.anim_t = if player_first { 1.55 } else { 1.70 };
        self.shooter_is_player = player_first;
        self.last_log = format!(
            "ЗАРЯДКА МАГАЗИНА: {} БОЕВЫХ (красн.) · {} ХОЛОСТЫХ (голуб.)",
            live, blank
        );
    }

    fn spawn_eject(&mut self, live: bool) {
        let st = StageRect::compute(self.w, self.h, 2);
        self.ejected.push(EjectedShell {
            hx: st.hcx() as f32 + 10.0,
            hy: st.hcy() as f32,
            vhx: self.rng.range_f32(36.0, 68.0),
            vhy: self.rng.range_f32(-24.0, -11.0),
            live,
            ttl: 0.95,
        });
    }

    fn use_player_item(&mut self, idx: usize, sfx: &mut Sfx) {
        if self.turn != Turn::Player || idx >= ITEM_COUNT || self.player_items[idx] == 0 {
            return;
        }
        let st = StageRect::compute(self.w, self.h, 2);
        match idx {
            0 => {
                // Лупа
                if let Some(&top) = self.chamber.last() {
                    self.player_items[0] -= 1;
                    self.peeked_shell = Some(top);
                    self.last_log = if top {
                        "ЛУПА: В патроннике БОЕВОЙ (красный) патрон!".to_string()
                    } else {
                        "ЛУПА: В патроннике ХОЛОСТОЙ (голубой) патрон!".to_string()
                    };
                    sfx.play(SfxKind::Deflect);
                    self.popups.push(
                        (st.x0 + st.w / 2) as f32,
                        (st.y0 + st.h / 2) as f32,
                        if top { "ЛУПА: БОЕВОЙ!" } else { "ЛУПА: ХОЛОСТОЙ" },
                        self.th.bg,
                        if top { self.th.bad } else { self.th.accent2 },
                    );
                }
            }
            1 => {
                // Пиво (сбросить патрон из патронника)
                if let Some(shell) = self.chamber.pop() {
                    self.player_items[1] -= 1;
                    self.peeked_shell = None;
                    self.spawn_eject(shell);
                    self.last_log = if shell {
                        "ПИВО: Передёрнул затвор — выброшен БОЕВОЙ патрон!".to_string()
                    } else {
                        "ПИВО: Передёрнул затвор — выброшен ХОЛОСТОЙ патрон!".to_string()
                    };
                    sfx.play(SfxKind::Card);
                    if self.chamber.is_empty() {
                        self.deal_items(2);
                        self.load_chamber(true);
                    }
                }
            }
            2 => {
                // Наручники (Дилер пропустит следующий ход!)
                if !self.dealer_cuffed {
                    self.player_items[2] -= 1;
                    self.dealer_cuffed = true;
                    self.last_log = "НАРУЧНИКИ: Дилер скован и пропустит свой следующий ход!".to_string();
                    sfx.play(SfxKind::Confirm);
                    self.popups.push(
                        (st.x0 + st.w / 2) as f32,
                        (st.y0 + 5) as f32,
                        "ДИЛЕР В НАРУЧНИКАХ!",
                        self.th.bg,
                        COL_SILVER_HI,
                    );
                } else {
                    self.last_log = "Дилер уже скован наручниками!".to_string();
                    sfx.play(SfxKind::Select);
                }
            }
            3 => {
                // Пила ×2
                if !self.saw_active {
                    self.player_items[3] -= 1;
                    self.saw_active = true;
                    self.last_log = "ПИЛА ×2: Стволы обрезаны — следующий боевой выстрел нанесёт 2 ♥!".to_string();
                    sfx.play(SfxKind::Slash);
                    self.particles.burst(
                        &mut self.rng,
                        st.cx_px() as f32,
                        st.cy_px() as f32,
                        18,
                        34.0,
                        COL_GOLD_HI,
                        COL_SILVER_HI,
                        24.0,
                    );
                } else {
                    self.last_log = "Стволы уже обрезаны для этого выстрела!".to_string();
                    sfx.play(SfxKind::Select);
                }
            }
            4 => {
                // Аптечка +1 ♥
                if self.player_hp < self.max_hp {
                    self.player_items[4] -= 1;
                    self.player_hp += 1;
                    self.last_log = "АПТЕЧКА: Восстановлена +1 жизнь ♥!".to_string();
                    sfx.play(SfxKind::Coin);
                    self.popups.push(
                        (st.x0 + st.w / 2) as f32,
                        (st.y0 + st.h - 5) as f32,
                        "+1 ♥ АПТЕЧКА",
                        self.th.bg,
                        self.th.good,
                    );
                } else {
                    self.last_log = "Здоровье уже на максимуме!".to_string();
                    sfx.play(SfxKind::Select);
                }
            }
            _ => {}
        }
    }

    fn fire_shot(&mut self, shooter_is_player: bool, target: AimTarget, sfx: &mut Sfx) {
        let Some(live) = self.chamber.pop() else {
            self.deal_items(2);
            self.load_chamber(shooter_is_player);
            return;
        };
        self.peeked_shell = None;
        self.shooter_is_player = shooter_is_player;
        self.aim = target;
        self.pending_live = live;
        self.turn = Turn::ShotAnim;
        self.anim_t = 0.68;
        self.spawn_eject(live);

        let st = StageRect::compute(self.w, self.h, 2);
        let dmg = if self.saw_active { 2 } else { 1 };
        self.saw_active = false;

        if live {
            self.muzzle_t = 0.28;
            self.gun_kick = 1.0;
            self.shake_t = 0.34;
            sfx.play(SfxKind::Crash);
            let burst_y = if target == AimTarget::Dealer {
                st.py0 as f32 + st.ph as f32 * 0.22
            } else {
                st.py0 as f32 + st.ph as f32 * 0.74
            };
            self.particles.burst(
                &mut self.rng,
                st.cx_px() as f32,
                burst_y,
                46,
                58.0,
                COL_GOLD_HI,
                COL_RUBY_MID,
                16.0,
            );

            match target {
                AimTarget::Dealer => {
                    self.dealer_hp = (self.dealer_hp - dmg).max(0);
                    self.dealer_recoil = 0.48;
                    self.last_log = format!("БАХ! БОЕВОЙ! Дилер получил -{} ♥!", dmg);
                    self.popups.push(
                        (st.x0 + st.w / 2) as f32,
                        (st.y0 + 5) as f32,
                        format!("ДИЛЕР -{} ♥", dmg),
                        self.th.bg,
                        self.th.good,
                    );
                }
                AimTarget::Player => {
                    self.player_hp = (self.player_hp - dmg).max(0);
                    self.dealer_smirk_t = 1.25;
                    self.last_log = format!("БАХ! БОЕВОЙ! Ты получил -{} ♥!", dmg);
                    self.popups.push(
                        (st.x0 + st.w / 2) as f32,
                        (st.y0 + st.h - 5) as f32,
                        format!("ТЫ -{} ♥", dmg),
                        self.th.bg,
                        self.th.bad,
                    );
                }
            }
        } else {
            self.gun_kick = 0.25;
            sfx.play(SfxKind::Select);
            match (shooter_is_player, target) {
                (true, AimTarget::Player) => {
                    self.last_log = "ЩЁЛК… ХОЛОСТОЙ! Повезло — дополнительный ход твой!".to_string();
                    self.popups.push(
                        (st.x0 + st.w / 2) as f32,
                        (st.y0 + st.h / 2) as f32,
                        "ХОЛОСТОЙ · ЕЩЁ ХОД!",
                        self.th.bg,
                        self.th.accent2,
                    );
                }
                (true, AimTarget::Dealer) => {
                    self.dealer_smirk_t = 0.9;
                    self.last_log = "ЩЁЛК… ХОЛОСТОЙ в Дилера! Ход переходит Дилеру.".to_string();
                }
                (false, AimTarget::Dealer) => {
                    self.last_log = "Дилер выстрелил в себя: ХОЛОСТОЙ! Он ходит снова…".to_string();
                }
                (false, AimTarget::Player) => {
                    self.last_log = "Дилер нажал курок… ЩЁЛК! ХОЛОСТОЙ! Твой ход!".to_string();
                }
            }
        }
    }

    fn finish_shot_resolution(&mut self, sfx: &mut Sfx) {
        if self.dealer_hp <= 0 {
            let prize = match self.stage_num {
                1 => 500,
                2 => 1200,
                _ => 2500,
            };
            self.bank += prize;
            if self.bank > self.best {
                self.best = self.bank;
            }
            self.turn = Turn::StageClear;
            self.last_log = format!("ДИЛЕР ПОВЕРЖЕН! Награда за раунд {}: +{}!", self.stage_num, fmt_rub(prize));
            sfx.play(SfxKind::Win);
            return;
        }
        if self.player_hp <= 0 {
            self.turn = Turn::GameOver;
            self.last_log = "ТЫ ПАЛ В ДУЭЛИ С ДИЛЕРОМ!".to_string();
            sfx.play(SfxKind::Hit);
            return;
        }

        let keep_turn = !self.pending_live
            && ((self.shooter_is_player && self.aim == AimTarget::Player)
                || (!self.shooter_is_player && self.aim == AimTarget::Dealer));
        let mut next_is_player = if keep_turn {
            self.shooter_is_player
        } else {
            !self.shooter_is_player
        };

        // Handcuffs skip Dealer's turn!
        if !next_is_player && self.dealer_cuffed {
            self.dealer_cuffed = false;
            next_is_player = true;
            self.last_log = "НАРУЧНИКИ СРАБОТАЛИ! Дилер пропускает ход — снова ходишь ты!".to_string();
            let st = StageRect::compute(self.w, self.h, 2);
            self.popups.push(
                (st.x0 + st.w / 2) as f32,
                (st.y0 + 6) as f32,
                "ПРОПУСК ХОДА ДИЛЕРА!",
                self.th.bg,
                COL_GOLD_HI,
            );
            sfx.play(SfxKind::Deflect);
        }

        if self.chamber.is_empty() {
            self.deal_items(2);
            self.load_chamber(next_is_player);
        } else if next_is_player {
            self.turn = Turn::Player;
            self.aim = AimTarget::Dealer;
        } else {
            self.turn = Turn::DealerThink;
            self.dealer_timer = 0.85;
            self.aim = AimTarget::Player;
        }
    }

    fn run_dealer_ai(&mut self, sfx: &mut Sfx) {
        // Dealer heals with Medkit(4) if hurt
        if self.dealer_hp < self.max_hp && self.dealer_items[4] > 0 {
            self.dealer_items[4] -= 1;
            self.dealer_hp += 1;
            self.last_log = "Дилер достал Аптечку (+1 ♥)…".to_string();
            sfx.play(SfxKind::Coin);
            self.dealer_timer = 0.8;
            return;
        }

        let live_rem = self.chamber.iter().filter(|&&b| b).count();
        let blank_rem = self.chamber.len() - live_rem;

        // Dealer checks Loupe(0) if mixed
        let mut known_live: Option<bool> = None;
        if live_rem > 0 && blank_rem > 0 && self.dealer_items[0] > 0 && self.rng.f32() < 0.55 {
            self.dealer_items[0] -= 1;
            known_live = self.chamber.last().copied();
            self.last_log = "Дилер заглянул в Лупу…".to_string();
            sfx.play(SfxKind::Select);
            if known_live == Some(true) && self.dealer_items[3] > 0 && !self.saw_active {
                self.dealer_items[3] -= 1;
                self.saw_active = true;
                self.last_log = "Дилер обрезал ствол Пилой ×2!".to_string();
                sfx.play(SfxKind::Slash);
            }
        }

        let prob_live = match known_live {
            Some(true) => 1.0,
            Some(false) => 0.0,
            None => live_rem as f32 / self.chamber.len().max(1) as f32,
        };

        // Dealer uses Saw(3) if confident live
        if prob_live >= 0.75 && self.dealer_items[3] > 0 && !self.saw_active {
            self.dealer_items[3] -= 1;
            self.saw_active = true;
            self.last_log = "Дилер применил Пилу ×2 и целится в тебя!".to_string();
            sfx.play(SfxKind::Slash);
            self.dealer_timer = 0.7;
            return;
        }

        let target = if prob_live >= 0.5 {
            AimTarget::Player
        } else {
            AimTarget::Dealer
        };
        self.fire_shot(false, target, sfx);
    }

    /// 32/64-bit HD Procedural Hooded Noir Dealer Silhouette across the table!
    fn draw_hd_dealer(&self, canvas: &mut PixelCanvas, hcx: f32, hcy: f32, s: f32) {
        let sx = s * 2.0;
        let recoil = if self.dealer_recoil > 0.0 { -s * 0.22 } else { 0.0 };
        let cy = hcy + recoil + (self.t * 2.1).sin() * 0.8;
        let hurt = self.dealer_recoil > 0.22;

        // Atmospheric smoky rim halo behind hooded silhouette
        let aura = if hurt {
            COL_RUBY_HI
        } else if self.turn == Turn::DealerThink {
            COL_GOLD_HI
        } else {
            rgb(142, 62, 74)
        };
        canvas.radial_glow_hd(hcx as i32, cy as i32, (sx * 1.45) as i32, (s * 1.15) as i32, aura, 0.26);

        // Draped noir trench shoulders
        let coat_hi = if hurt { rgb(124, 42, 52) } else { rgb(46, 38, 56) };
        let coat_lo = rgb(14, 11, 20);
        let shoulders = [
            (hcx - sx * 1.25, cy + s * 0.92),
            (hcx - sx * 0.88, cy + s * 0.22),
            (hcx - sx * 0.42, cy - s * 0.05),
            (hcx + sx * 0.42, cy - s * 0.05),
            (hcx + sx * 0.88, cy + s * 0.22),
            (hcx + sx * 1.25, cy + s * 0.92),
        ];
        canvas.fill_poly_grad_hd(&shoulders, coat_hi, coat_lo, Some(HD_OUTLINE));

        // Sculpted pointed Noir Cowl Hood
        let hood_hi = if hurt { rgb(162, 52, 66) } else { rgb(66, 54, 78) };
        let hood_lo = rgb(18, 14, 24);
        let hood = [
            (hcx, cy - s * 0.96),
            (hcx + sx * 0.56, cy - s * 0.62),
            (hcx + sx * 0.66, cy + s * 0.14),
            (hcx + sx * 0.36, cy + s * 0.48),
            (hcx - sx * 0.36, cy + s * 0.48),
            (hcx - sx * 0.66, cy + s * 0.14),
            (hcx - sx * 0.56, cy - s * 0.62),
        ];
        canvas.fill_poly_grad_hd(&hood, hood_hi, hood_lo, Some(HD_OUTLINE));

        // Deep abyssal shadow cavity inside hood
        canvas.fill_ellipse_hd(
            hcx as i32,
            (cy - s * 0.14) as i32,
            (sx * 0.42) as i32,
            (s * 0.50) as i32,
            rgb(7, 6, 11),
        );

        // Piercing glowing eyes (crimson idle, blazing gold when aiming, narrow smirk)
        let eye_col = if self.turn == Turn::DealerThink {
            COL_GOLD_HI
        } else {
            rgb(246, 72, 88)
        };
        let eye_y = (cy - s * 0.20) as i32;
        let eye_h = if self.dealer_smirk_t > 0.0 { 1 } else { 2 };
        let look_x = (self.t * 1.4).sin() * sx * 0.03;
        for side in [-1.0f32, 1.0] {
            let ex = (hcx + side * sx * 0.18 + look_x) as i32;
            canvas.radial_glow_hd(ex, eye_y, (sx * 0.20) as i32, (s * 0.22) as i32, eye_col, 0.52);
            canvas.fill_rect_hd(ex - 2, eye_y - eye_h / 2, 4, eye_h, eye_col);
            canvas.set_hd(ex, eye_y, rgb(255, 250, 240));
        }

        // Subtle skeletal grin glint inside shadow
        let grin_y = (cy + s * 0.14) as i32;
        let grin_w = (sx * if self.dealer_smirk_t > 0.0 { 0.32 } else { 0.22 }) as i32;
        for gx in (-grin_w / 2..=grin_w / 2).step_by(3) {
            canvas.fill_rect_hd(hcx as i32 + gx, grin_y, 2, 1, rgb(186, 178, 168));
        }

        // Gloved hands resting on table edge — or locked in gleaming steel Handcuffs!
        let hand_y = cy + s * 0.78;
        canvas.fill_sphere_hd((hcx - sx * 0.62) as i32, hand_y as i32, (s * 0.15).max(1.5), rgb(52, 46, 62), rgb(118, 110, 134), HD_OUTLINE, Some(HD_OUTLINE));
        canvas.fill_sphere_hd((hcx + sx * 0.62) as i32, hand_y as i32, (s * 0.15).max(1.5), rgb(52, 46, 62), rgb(118, 110, 134), HD_OUTLINE, Some(HD_OUTLINE));
        if self.dealer_cuffed {
            canvas.stroke_ellipse_hd((hcx - sx * 0.62) as i32, hand_y as i32, (sx * 0.20) as i32, (s * 0.20) as i32, COL_SILVER_HI);
            canvas.stroke_ellipse_hd((hcx + sx * 0.62) as i32, hand_y as i32, (sx * 0.20) as i32, (s * 0.20) as i32, COL_SILVER_HI);
            canvas.aa_line_hd(hcx - sx * 0.42, hand_y, hcx + sx * 0.42, hand_y, COL_SILVER_HI, 0.95);
        }
    }

    /// 32-bit AI Pixel-Art Noir Tactical Shotgun (`draw_hd_shotgun`) + sawed-off heat glow + volumetric muzzle flash!
    fn draw_hd_shotgun_scene(&self, canvas: &mut PixelCanvas, hcx: f32, hcy: f32, s: f32) {
        let aiming_dealer = self.aim == AimTarget::Dealer;
        let dir = if aiming_dealer { -1.0f32 } else { 1.0f32 };
        let kick = -dir * self.gun_kick * s * 0.35;
        let cx = hcx;
        let cy = hcy + kick;

        // Overhead desk-lamp warm spotlight + contact shadow on felt
        canvas.radial_glow_hd(hcx as i32, hcy as i32, (s * 3.4) as i32, (s * 1.4) as i32, rgb(228, 184, 116), 0.16);
        canvas.fill_ellipse_hd(cx as i32, (cy + s * 0.44) as i32, (s * 1.9) as i32, (s * 0.28).max(2.0) as i32, rgb(8, 6, 10));

        // Subtle heated amber barrel glow when Пила ×2 is active
        let flash = if self.muzzle_t > 0.18 {
            Some(rgb(255, 244, 210))
        } else {
            None
        };
        let gun_size = (s * 1.35).clamp(7.0, 20.0);
        // Flip horizontally depending on whether targeting Dealer (pointing right-up) or Player (pointing left-down)
        let flip_x = !aiming_dealer;
        let muzzle_hx = cx + if flip_x { -gun_size * 1.45 } else { gun_size * 1.45 };
        let muzzle_hy = cy - gun_size * 0.12;

        if self.saw_active {
            canvas.radial_glow_hd(
                muzzle_hx as i32,
                muzzle_hy as i32,
                (gun_size * 1.1) as i32,
                (gun_size * 0.55) as i32,
                rgb(252, 142, 52),
                0.48 + 0.16 * (self.t * 10.0).sin().abs(),
            );
        }

        draw_hd_shotgun(canvas, cx, cy, gun_size, flip_x, flash);

        // Aim target directional laser / neon sight arrow toward Dealer (UP) or Player (DOWN)
        let arrow_col = if self.saw_active {
            COL_GOLD_HI
        } else if aiming_dealer {
            rgb(236, 186, 86)
        } else {
            COL_RUBY_HI
        };
        let a_y0 = cy + dir * (gun_size * 0.55);
        let a_y1 = cy + dir * (gun_size * 0.92);
        canvas.aa_line_hd(cx, a_y0, cx, a_y1, arrow_col, 0.85);
        canvas.aa_line_hd(cx - 5.0, a_y1 - dir * 3.0, cx, a_y1, arrow_col, 0.90);
        canvas.aa_line_hd(cx + 5.0, a_y1 - dir * 3.0, cx, a_y1, arrow_col, 0.90);

        // Dramatic volumetric Muzzle Flash Cone on live blast!
        if self.muzzle_t > 0.0 {
            let f = (self.muzzle_t / 0.28).clamp(0.0, 1.0);
            let mdir = if flip_x { -1.0f32 } else { 1.0f32 };
            let fl = gun_size * (1.2 + 0.8 * f);
            canvas.radial_glow_hd(
                (muzzle_hx + mdir * fl * 0.45) as i32,
                muzzle_hy as i32,
                (gun_size * 2.4 * f) as i32,
                (gun_size * 1.2 * f) as i32,
                rgb(252, 168, 62),
                0.82 * f,
            );
            let outer = [
                (muzzle_hx, muzzle_hy - gun_size * 0.34),
                (muzzle_hx + mdir * fl * 1.6, muzzle_hy),
                (muzzle_hx, muzzle_hy + gun_size * 0.34),
            ];
            let inner = [
                (muzzle_hx, muzzle_hy - gun_size * 0.16),
                (muzzle_hx + mdir * fl * 1.0, muzzle_hy),
                (muzzle_hx, muzzle_hy + gun_size * 0.16),
            ];
            canvas.fill_poly_grad_hd(&outer, rgb(252, 146, 52), COL_RUBY_MID, None);
            canvas.fill_poly_grad_hd(&inner, rgb(255, 254, 232), COL_GOLD_HI, None);
        }
    }

    /// Glossy 3D shotgun shell in HD space (cylindrical shading + brass rim + specular gleam).
    fn draw_hd_shell(canvas: &mut PixelCanvas, hx: i32, hy: i32, w: i32, h: i32, col_hi: Rgb, col_lo: Rgb) {
        let rim_h = (h / 3).clamp(2, 3);
        let body_h = (h - rim_h).max(2);
        canvas.fill_rect_grad_h_hd(hx, hy, w, body_h, col_hi, col_lo);
        // Glossy top-left vertical highlight streak
        canvas.fill_rect_hd(hx + 1, hy + 1, 1, (body_h - 1).max(1), lerp_rgb(col_hi, rgb(255, 255, 255), 0.55));
        // Brass metallic base
        canvas.fill_rect_grad_h_hd(hx, hy + body_h, w, rim_h, COL_GOLD_HI, COL_GOLD_LO);
        canvas.stroke_rect_hd(hx, hy, w, h, HD_OUTLINE);
    }

    /// Procedural 32-bit HD icons for all 5 tactical items!
    fn draw_item_icon_hd(canvas: &mut PixelCanvas, idx: usize, hcx: i32, hcy: i32, active: bool) {
        let dim = |c: Rgb| if active { c } else { scale_rgb(c, 0.42) };
        match idx {
            0 => {
                // Лупа (Magnifying glass)
                canvas.fill_capsule_hd((hcx + 2) as f32, (hcy + 1) as f32, (hcx + 6) as f32, (hcy + 4) as f32, 1.0, dim(rgb(186, 122, 66)), dim(rgb(96, 54, 28)), Some(HD_OUTLINE));
                canvas.fill_sphere_hd(hcx - 1, hcy - 1, 2.5, dim(COL_CYAN_MID), dim(rgb(245, 254, 255)), dim(COL_SILVER_HI), Some(HD_OUTLINE));
            }
            1 => {
                // Пиво (Frothy amber beer mug)
                canvas.fill_rect_grad_h_hd(hcx - 3, hcy - 2, 6, 5, dim(COL_GOLD_HI), dim(rgb(174, 102, 34)));
                canvas.fill_rect_hd(hcx - 4, hcy - 3, 8, 2, dim(rgb(248, 246, 236)));
                canvas.stroke_rect_hd(hcx - 3, hcy - 2, 6, 5, HD_OUTLINE);
                canvas.stroke_rect_hd(hcx + 3, hcy - 1, 2, 3, dim(COL_SILVER_HI));
            }
            2 => {
                // Наручники (Twin steel cuffs)
                canvas.stroke_ellipse_hd(hcx - 3, hcy, 3, 2, dim(COL_SILVER_HI));
                canvas.stroke_ellipse_hd(hcx + 3, hcy, 3, 2, dim(COL_SILVER_HI));
                canvas.fill_rect_hd(hcx - 1, hcy, 2, 1, dim(COL_GOLD_HI));
            }
            3 => {
                // Пила (Hacksaw)
                canvas.fill_rect_grad_v_hd(hcx - 5, hcy - 2, 4, 4, dim(rgb(188, 112, 58)), dim(rgb(104, 54, 24)));
                canvas.fill_rect_grad_v_hd(hcx - 1, hcy - 1, 7, 2, dim(COL_SILVER_HI), dim(COL_SILVER_LO));
                canvas.set_hd(hcx + 1, hcy + 1, dim(COL_GOLD_HI));
                canvas.set_hd(hcx + 4, hcy + 1, dim(COL_GOLD_HI));
            }
            _ => {
                // Аптечка (Medkit with red cross)
                canvas.fill_rect_grad_v_hd(hcx - 4, hcy - 3, 8, 6, dim(rgb(242, 246, 250)), dim(rgb(172, 184, 198)));
                canvas.stroke_rect_hd(hcx - 4, hcy - 3, 8, 6, HD_OUTLINE);
                canvas.fill_rect_hd(hcx - 1, hcy - 2, 2, 4, dim(COL_RUBY_MID));
                canvas.fill_rect_hd(hcx - 3, hcy - 1, 6, 2, dim(COL_RUBY_MID));
            }
        }
    }
}

impl Game for TtyBuckshot {
    fn title(&self) -> &str {
        "TTY Buckshot"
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
                self.start_stage(1, false);
                sfx.play(SfxKind::Confirm);
            }
            return;
        }

        if key == Key::Restart {
            self.bank = START_BANK;
            self.start_stage(1, false);
            sfx.play(SfxKind::Confirm);
            return;
        }

        match self.turn {
            Turn::ReloadReveal => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.anim_t = 0.0;
                }
            }
            Turn::Player => match key {
                Key::Space | Key::Enter | Key::Up => {
                    self.fire_shot(true, AimTarget::Dealer, sfx);
                }
                Key::Down | Key::Alt => {
                    self.fire_shot(true, AimTarget::Player, sfx);
                }
                Key::Digit(d) if (1..=5).contains(&d) => self.use_player_item((d - 1) as usize, sfx),
                _ => {}
            },
            Turn::StageClear => {
                if matches!(key, Key::Space | Key::Enter) {
                    let next_s = if self.stage_num >= 3 { 1 } else { self.stage_num + 1 };
                    self.start_stage(next_s, true);
                    sfx.play(SfxKind::Confirm);
                }
            }
            Turn::GameOver => {
                if matches!(key, Key::Space | Key::Enter) {
                    if self.bank < 100 {
                        self.bank = START_BANK;
                    }
                    self.start_stage(1, false);
                    sfx.play(SfxKind::Confirm);
                }
            }
            _ => {}
        }
    }

    fn step(&mut self, dt: f32, sfx: &mut Sfx) {
        self.t += dt;
        self.particles.step(dt);
        self.popups.step(dt);
        if self.shake_t > 0.0 {
            self.shake_t = (self.shake_t - dt).max(0.0);
        }
        if self.muzzle_t > 0.0 {
            self.muzzle_t = (self.muzzle_t - dt).max(0.0);
        }
        if self.gun_kick > 0.0 {
            self.gun_kick = (self.gun_kick - dt * 5.2).max(0.0);
        }
        if self.dealer_recoil > 0.0 {
            self.dealer_recoil = (self.dealer_recoil - dt).max(0.0);
        }
        if self.dealer_smirk_t > 0.0 {
            self.dealer_smirk_t = (self.dealer_smirk_t - dt).max(0.0);
        }
        self.ejected.retain_mut(|sh| {
            sh.ttl -= dt;
            sh.hx += sh.vhx * dt;
            sh.hy += sh.vhy * dt;
            sh.vhy += 48.0 * dt;
            sh.ttl > 0.0
        });

        if !self.started {
            return;
        }

        match self.turn {
            Turn::ReloadReveal => {
                self.anim_t -= dt;
                if self.anim_t <= 0.0 {
                    if self.shooter_is_player {
                        self.turn = Turn::Player;
                        self.aim = AimTarget::Dealer;
                    } else {
                        self.turn = Turn::DealerThink;
                        self.dealer_timer = 0.85;
                    }
                }
            }
            Turn::ShotAnim => {
                self.anim_t -= dt;
                if self.anim_t <= 0.0 {
                    self.finish_shot_resolution(sfx);
                }
            }
            Turn::DealerThink => {
                self.dealer_timer -= dt;
                if self.dealer_timer <= 0.0 {
                    self.run_dealer_ai(sfx);
                }
            }
            _ => {}
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        canvas.clear(rgb(9, 8, 12));

        draw_top_stats(
            canvas,
            &self.th,
            &format!("TTY BUCKSHOT · NOIR ДУЭЛЬ {}/3", self.stage_num),
            &[
                ("Приз:", fmt_rub(self.bank), self.th.gold),
                ("Магазин:", format!("{}", self.chamber.len()), self.th.accent2),
                ("Рекорд:", fmt_rub(self.best), self.th.good),
            ],
            Some((self.player_hp, self.max_hp)),
        );

        let b_col = match self.turn {
            Turn::ReloadReveal => self.th.gold,
            Turn::Player => self.th.accent,
            Turn::DealerThink => self.th.bad,
            Turn::StageClear => self.th.good,
            Turn::GameOver => self.th.bad,
            Turn::ShotAnim => {
                if self.pending_live {
                    self.th.bad
                } else {
                    self.th.accent2
                }
            }
        };
        draw_turn_banner(canvas, &self.th, 1, &self.last_log, b_col);

        let st = StageRect::compute(canvas.w, canvas.h, 2);
        let shake_hx = if self.shake_t > 0.0 {
            ((self.t * 80.0).sin() * 5.0 * (self.shake_t / 0.34)).round() as i32
        } else {
            0
        };

        // 1. MOODY NOIR FELT & MAHOGANY DUEL TABLETOP!
        draw_hd_felt_table(
            canvas,
            st.hy0(),
            st.hy0() + st.hdh(),
            rgb(42, 23, 28),
            rgb(11, 9, 14),
            rgb(62, 34, 24),
            rgb(186, 142, 62),
        );

        let hcx = st.hcx() + shake_hx;
        let table_hy = st.hy0() + 2;
        let table_hdh = (st.hdh() - 4).max(16);

        // 2. TOP ZONE: 32/64-BIT HOODED NOIR DEALER SILHOUETTE + DEALER HP!
        let dealer_zone_h = (table_hdh as f32 * 0.34).max(12.0);
        let dealer_hcy = table_hy as f32 + dealer_zone_h * 0.50;
        let dealer_s = (dealer_zone_h * 0.44).clamp(5.5, 14.0);
        self.draw_hd_dealer(canvas, hcx as f32, dealer_hcy, dealer_s);

        let max_r = (st.y0 + st.h).saturating_sub(2).max(st.y0 + 1);
        let d_hp_row = ((dealer_hcy as i32 / 2).max(0) as usize).clamp(st.y0 + 1, max_r);
        let mut d_hearts = String::from("ДИЛЕР ");
        for i in 0..self.max_hp {
            d_hearts.push(if i < self.dealer_hp { '♥' } else { '♡' });
            d_hearts.push(' ');
        }
        if self.dealer_cuffed {
            d_hearts.push_str("[СКОВАН]");
        }
        let d_hp_x = (st.x0 + st.w / 2 + ((dealer_s * 1.4) as usize).max(10))
            .min(st.x0 + st.w.saturating_sub(d_hearts.chars().count() + 2));
        canvas.put_pill(
            d_hp_x,
            d_hp_row,
            d_hearts.trim_end(),
            self.th.text,
            lerp_rgb(self.th.panel, self.th.bad, 0.30),
            true,
        );

        // 3. CENTER ZONE: 3D SHADED DOUBLE-BARREL / PUMP SHOTGUN + GLOSSY 3D SHELL TRAY!
        let gun_hcy = table_hy as f32 + table_hdh as f32 * 0.56;
        let gun_s = (table_hdh as f32 * 0.16).clamp(5.0, 12.5);
        self.draw_hd_shotgun_scene(canvas, hcx as f32, gun_hcy, gun_s);

        // Aim & status callout to the left of shotgun
        let aim_r = ((gun_hcy as i32 / 2).max(0) as usize).clamp(st.y0 + 1, max_r);
        let (aim_txt, aim_col) = if self.saw_active {
            ("▲ СТВОЛ ОБРЕЗАН ×2 УРОН!", self.th.warn)
        } else if self.aim == AimTarget::Dealer {
            ("▲ ПРИЦЕЛ: В ДИЛЕРА", COL_GOLD_HI)
        } else {
            ("▼ ПРИЦЕЛ: В ИГРОКА", self.th.bad)
        };
        let left_info_x = st.x0 + 4;
        if left_info_x + aim_txt.chars().count() < ((hcx / 2) as usize).saturating_sub(7) {
            canvas.put_text(left_info_x, aim_r, aim_txt, aim_col, None, true);
        }

        // Glossy 3D Red LIVE / Cyan BLANK Shotgun Shell Tray on the right of the shotgun!
        let show_exact = self.turn == Turn::ReloadReveal;
        let n_shells = if show_exact {
            self.reload_live + self.reload_blank
        } else {
            self.chamber.len()
        };
        let sh_w = if st.hdw() >= 220 { 8 } else { 6 };
        let sh_h = if table_hdh >= 60 { 9 } else { 6 };
        let sh_gap = 3;
        let tray_w = (n_shells.clamp(1, 8) as i32) * (sh_w + sh_gap) + 8;
        let tray_hx = (hcx + (gun_s * 3.85) as i32 + 20)
            .min(st.hx0() + st.hdw() - tray_w - 8)
            .max(st.hx0() + 8);
        let tray_hy = gun_hcy as i32 - sh_h / 2 - 2;

        draw_bevel_tile_hd(
            canvas,
            tray_hx - 4,
            tray_hy - 2,
            tray_w,
            sh_h + 4,
            rgb(34, 22, 20),
            rgb(18, 12, 12),
            rgb(82, 52, 36),
            rgb(8, 6, 8),
            Some(rgb(138, 98, 48)),
        );

        for i in 0..n_shells.min(8) {
            let sx = tray_hx + (i as i32) * (sh_w + sh_gap);
            let (c_hi, c_lo) = if show_exact {
                if i < self.reload_live {
                    (COL_RUBY_HI, rgb(124, 24, 38))
                } else {
                    (COL_CYAN_HI, rgb(32, 96, 138))
                }
            } else if i == 0 && self.peeked_shell.is_some() {
                if self.peeked_shell == Some(true) {
                    (COL_RUBY_HI, rgb(124, 24, 38))
                } else {
                    (COL_CYAN_HI, rgb(32, 96, 138))
                }
            } else {
                (COL_SILVER_MID, rgb(44, 48, 62))
            };
            Self::draw_hd_shell(canvas, sx, tray_hy, sh_w, sh_h, c_hi, c_lo);
        }

        let tray_lbl_r = ((tray_hy + sh_h + 4) / 2)
            .clamp(st.y0 as i32 + 1, ((st.y0 + st.h) as i32 - 2).max(st.y0 as i32 + 1))
            as usize;
        let tray_lbl = if show_exact {
            format!("{} Боев. (красн.) · {} Хол. (гол.)", self.reload_live, self.reload_blank)
        } else if let Some(top) = self.peeked_shell {
            if top {
                "ЛУПА: В СТВОЛЕ БОЕВОЙ!".to_string()
            } else {
                "ЛУПА: В СТВОЛЕ ХОЛОСТОЙ!".to_string()
            }
        } else {
            format!("Патронов: {} ({}Б / {}Х старт)", self.chamber.len(), self.reload_live, self.reload_blank)
        };
        canvas.put_text_clipped(
            (tray_hx / 2).max(st.x0 as i32) as usize,
            tray_lbl_r,
            (st.x0 + st.w).saturating_sub((tray_hx / 2).max(st.x0 as i32) as usize + 2),
            &tray_lbl,
            if self.peeked_shell == Some(true) {
                self.th.bad
            } else {
                self.th.text
            },
            None,
            true,
        );

        // Flying 3D ejected shotgun shells!
        for sh in &self.ejected {
            let (hi, lo) = if sh.live {
                (COL_RUBY_HI, COL_RUBY_MID)
            } else {
                (COL_CYAN_HI, COL_CYAN_MID)
            };
            canvas.fill_rect_grad_h_hd(sh.hx as i32, sh.hy as i32, 5, 2, hi, lo);
            canvas.fill_rect_hd(sh.hx as i32 + 5, sh.hy as i32, 2, 2, COL_GOLD_HI);
        }

        // 4. BOTTOM TABLE ZONE: 5 CRISP TACTICAL ITEM CARDS WITH CLEAR RUSSIAN TOOLTIPS!
        let item_meta: [(&str, &str); ITEM_COUNT] = [
            ("[1] Лупа", "Узнать патрон"),
            ("[2] Пиво", "Сброс патрона"),
            ("[3] Наручники", "Скип Дилера"),
            ("[4] Пила", "Урон ×2"),
            ("[5] Аптечка", "+1 жизнь ♥"),
        ];
        let card_h = if st.h >= 34 { 5 } else if st.h >= 22 { 4 } else { 3 };
        let card_y = (st.y0 + st.h).saturating_sub(card_h + 1);
        let gap = if st.w >= 120 { 2 } else { 1 };
        let card_w = ((st.w.saturating_sub(6 + gap * (ITEM_COUNT - 1))) / ITEM_COUNT).clamp(11, 28);
        let tot_iw = card_w * ITEM_COUNT + gap * (ITEM_COUNT - 1);
        let ix0 = st.x0 + st.w.saturating_sub(tot_iw) / 2;

        for (i, &(title, sub)) in item_meta.iter().enumerate() {
            let cx_card = ix0 + i * (card_w + gap);
            let cnt = self.player_items[i];
            let active = cnt > 0 && self.turn == Turn::Player;
            let c_hx = (cx_card * 2) as i32;
            let c_hy = (card_y * 2) as i32;
            let c_hw = (card_w * 2) as i32;
            let c_hh = (card_h * 2) as i32;
            let top_c = if active {
                lerp_rgb(rgb(36, 28, 34), COL_GOLD_MID, 0.14)
            } else {
                rgb(20, 17, 22)
            };
            let bot_c = if active { rgb(22, 18, 24) } else { rgb(14, 12, 16) };
            let bdr = if active { COL_GOLD_MID } else { scale_rgb(self.th.border, 0.5) };
            draw_bevel_tile_hd(
                canvas,
                c_hx,
                c_hy,
                c_hw,
                c_hh,
                top_c,
                bot_c,
                lerp_rgb(top_c, COL_SILVER_HI, 0.22),
                rgb(8, 7, 10),
                Some(bdr),
            );

            let text_x = if card_w >= 17 && card_h >= 4 {
                Self::draw_item_icon_hd(canvas, i, c_hx + 8, c_hy + c_hh / 2, active);
                cx_card + 7
            } else {
                cx_card + 1
            };

            let avail_t = (cx_card + card_w).saturating_sub(text_x + 1);
            let lbl = format!("{} ×{}", title, cnt);
            canvas.put_text_clipped(
                text_x,
                card_y + 1,
                avail_t,
                &lbl,
                if active { self.th.text } else { self.th.muted },
                Some(top_c),
                active,
            );
            if card_h >= 4 {
                canvas.put_text_clipped(
                    text_x,
                    card_y + 2,
                    avail_t,
                    sub,
                    if active { COL_GOLD_HI } else { scale_rgb(self.th.muted, 0.6) },
                    Some(bot_c),
                    false,
                );
            }
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        let btns: Vec<ActionBtn> = match self.turn {
            Turn::Player => vec![
                ActionBtn::primary("Space / ↑", "В ДИЛЕРА", self.th.bad),
                ActionBtn::primary("↓ / X", "В СЕБЯ", self.th.accent2),
                ActionBtn::normal("1-5", "Предметы", self.th.gold),
                ActionBtn::normal("?", "Правила", self.th.muted),
            ],
            Turn::StageClear => vec![
                ActionBtn::primary("Space", "СЛЕДУЮЩИЙ РАУНД", self.th.good),
                ActionBtn::normal("R", "Начать заново", self.th.muted),
            ],
            Turn::GameOver => vec![ActionBtn::primary("Space / R", "РЕВАНШ (1 000 ₽)", self.th.gold)],
            _ => vec![
                ActionBtn::normal("Space", "Ход Дилера…", self.th.muted),
                ActionBtn::normal("?", "Правила", self.th.muted),
            ],
        };
        draw_action_buttons(canvas, &self.th, &btns);

        if !self.started {
            draw_start_card(
                canvas,
                &self.th,
                "TTY BUCKSHOT",
                "Нуарная дуэль на двуствольном дробовике против Дилера в капюшоне!",
                &[
                    ("КРАСН.", COL_RUBY_MID, "Боевой патрон — наносит 1 ♥ (×2 с Пилой)"),
                    ("ГОЛУБ.", COL_CYAN_MID, "Холостой — выстрел в себя даёт ЕЩЁ ХОД!"),
                    ("1-5", self.th.gold, "Лупа, Пиво, Наручники, Пила ×2, Аптечка +♥"),
                ],
                &[
                    ("Space / ↑", "Стрелять В ДИЛЕРА"),
                    ("↓ / X", "Стрелять В СЕБЯ (шанс на доп. ход)"),
                    ("1 / 2 / 3 / 4 / 5", "Применить тактический предмет со стола"),
                ],
                self.t,
            );
        } else if self.turn == Turn::GameOver {
            draw_gameover_card(
                canvas,
                &self.th,
                "ДИЛЕР ПОБЕДИЛ",
                "Твои жизни закончились в этой дуэли.",
                "Комбинируй Лупу, Наручники и Пилу для смертельных серий!",
                &format!("Раунд: {}/3 · Рекорд банка: {}", self.stage_num, fmt_rub(self.best)),
                false,
                None,
                self.t,
            );
        } else if self.show_help {
            draw_help_card(
                canvas,
                &self.th,
                "ПРАВИЛА: TTY BUCKSHOT",
                &[
                    "• Перед каждой зарядкой показывают число БОЕВЫХ (красных) и ХОЛОСТЫХ (голубых) патронов.",
                    "• [Space / ↑] — выстрел в Дилера. [↓ / X] — выстрел в себя (холостой даёт доп. ход!).",
                    "• [1] Лупа — узнать патрон в патроннике.",
                    "• [2] Пиво — передёрнуть затвор и выбросить текущий патрон.",
                    "• [3] Наручники — сковать Дилера, он пропустит свой следующий ход!",
                    "• [4] Пила — обрезать стволы (следующий боевой нанесёт 2 ♥ урона).",
                    "• [5] Аптечка — восстановить +1 ♥ жизни.",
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

pub fn create_tty_buckshot(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(TtyBuckshot::new(w, h))
}
