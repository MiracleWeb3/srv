//! TTY Buckshot — Atmospheric dark duel table vs animated Dealer skull portrait,
//! GIANT pixel-art pump-action shotgun with muzzle flash & shell ejection,
//! visible red (live) / blue (blank) shell tray, and 4 pixel-art tactical items.

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::sprite::{blit_sprite_centered, ParticlePool, PopupManager, OUTLINE_DARK};
use crate::engine::ui::{
    draw_action_buttons, draw_calm_table_bg, draw_gameover_card, draw_help_card, draw_start_card,
    draw_top_stats, draw_turn_banner, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, theme_index_by_key, Game, Rgb, Rng, Theme, THEMES};
use crate::games::crypto::{
    fmt_rub, StageRect, COL_CYAN_HI, COL_CYAN_MID, COL_GOLD_HI, COL_GOLD_MID, COL_RUBY_HI,
    COL_RUBY_MID, COL_SILVER_HI, COL_SILVER_LO, COL_SILVER_MID, START_BANK,
};
use crate::term::Key;

// 22×13 Dealer Hooded Skull Portrait
const DEALER_IDLE: &[&str] = &[
    "......DDDDDDDDDD......",
    "....DDDDDDDDDDDDDD....",
    "...DDDBBBBBBBBBBBDD...",
    "..DDBBWWWWWWWWWWBBDD..",
    "..DBBWWWWWWWWWWWWBBD..",
    "..DBWWKKRRWWKKRRWWBD..",
    "..DBWWKRRKWWKRRKWWBD..",
    "..DBBWWWWKKKKWWWWBBD..",
    "...DBWWWWKKWWKKWWBD...",
    "....DBWKWKWKWKWKBD....",
    "....DDBWWWWWWWWBDD....",
    ".....DDDBBBBBBBDD.....",
    ".......DDDDDDDD.......",
];

const DEALER_AIM: &[&str] = &[
    "......DDDDDDDDDD......",
    "....DDDDDDDDDDDDDD....",
    "...DDDBBBBBBBBBBBDD...",
    "..DDBBWWWWWWWWWWBBDD..",
    "..DBBWWWWWWWWWWWWBBD..",
    "..DBWWGGGGWWGGGGWWBD..",
    "..DBWWKRRKWWKRRKWWBD..",
    "..DBBWWWWKKKKWWWWBBD..",
    "...DBWWWWWWWWWWWWBD...",
    "....DBWKWKWKWKWKBD....",
    "....DDBWWKKKKWWBDD....",
    ".....DDDBBBBBBBDD.....",
    ".......DDDDDDDD.......",
];

const DEALER_SMIRK: &[&str] = &[
    "......DDDDDDDDDD......",
    "....DDDDDDDDDDDDDD....",
    "...DDDBBBBBBBBBBBDD...",
    "..DDBBWWWWWWWWWWBBDD..",
    "..DBBWWWWWWWWWWWWBBD..",
    "..DBWWKKRRWWKKRRWWBD..",
    "..DBBWWWWWWWWWWWWBBD..",
    "..DBBWWWWKKKKWWWWBBD..",
    "...DBWKKWWWWWWKKWBD...",
    "....DBWKWKWKWKWKBD....",
    "....DDBWKKKKKKWBDD....",
    ".....DDDBBBBBBBDD.....",
    ".......DDDDDDDD.......",
];

const DEALER_PAL: &[(char, Rgb)] = &[
    ('D', rgb(26, 20, 32)),
    ('B', rgb(48, 38, 56)),
    ('W', rgb(224, 218, 204)),
    ('K', rgb(14, 12, 18)),
    ('R', rgb(238, 72, 86)),
    ('G', COL_GOLD_HI),
];

// 26×9 Pump-action shotgun pointing RIGHT (flipped or angled vertically via vertical variant)
const SHOTGUN_UP: &[&str] = &[
    ".....SS.....",
    ".....SS.....",
    ".....SM.....",
    "....SSMM....",
    "....OOMM....",
    "....OOMM....",
    "....SSMM....",
    "....SSMM....",
    "....SSSS....",
    "...OOSS.....",
    "..OOOO......",
    ".OOOO.......",
    ".OOO........",
];

const SHOTGUN_SAWED_UP: &[&str] = &[
    "............",
    "............",
    "....GG......",
    "....SSMM....",
    "....OOMM....",
    "....OOMM....",
    "....SSMM....",
    "....SSMM....",
    "....SSSS....",
    "...OOSS.....",
    "..OOOO......",
    ".OOOO.......",
    ".OOO........",
];

const SHOTGUN_DOWN: &[&str] = &[
    ".OOO........",
    ".OOOO.......",
    "..OOOO......",
    "...OOSS.....",
    "....SSSS....",
    "....SSMM....",
    "....SSMM....",
    "....OOMM....",
    "....OOMM....",
    "....SSMM....",
    ".....SM.....",
    ".....SS.....",
    ".....SS.....",
];

const SHOTGUN_SAWED_DOWN: &[&str] = &[
    ".OOO........",
    ".OOOO.......",
    "..OOOO......",
    "...OOSS.....",
    "....SSSS....",
    "....SSMM....",
    "....SSMM....",
    "....OOMM....",
    "....OOMM....",
    "....SSMM....",
    "....GG......",
    "............",
    "............",
];

const SHOTGUN_PAL: &[(char, Rgb)] = &[
    ('S', COL_SILVER_HI),
    ('M', COL_SILVER_LO),
    ('O', rgb(146, 86, 46)),
    ('G', COL_GOLD_HI),
];

// 8×8 pixel-art item icons
const ICON_LOUPE: &[&str] = &[
    "..CCCC..",
    ".CCWWCC.",
    ".CWWWWC.",
    ".CCCCCC.",
    "..CCCC..",
    "....OO..",
    ".....OO.",
    "......O.",
];

const ICON_SAW: &[&str] = &[
    ".OOOO...",
    ".O..O...",
    ".OOOOSSS",
    "....SSSS",
    "....S.S.",
    ".....S.S",
    "........",
    "........",
];

const ICON_DRINK: &[&str] = &[
    "..SSSS..",
    ".CCCCCC.",
    ".CWWWWC.",
    ".CCGGCC.",
    ".CCCCCC.",
    ".CCCCCC.",
    ".CCCCCC.",
    "..SSSS..",
];

const ICON_CIG: &[&str] = &[
    "......S.",
    ".....S..",
    "......S.",
    "........",
    "OOWWWWRG",
    "OOWWWWRG",
    "........",
    "........",
];

const ITEM_PAL: &[(char, Rgb)] = &[
    ('C', COL_CYAN_MID),
    ('W', COL_SILVER_HI),
    ('S', COL_SILVER_MID),
    ('O', rgb(172, 102, 54)),
    ('R', COL_RUBY_MID),
    ('G', COL_GOLD_HI),
];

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
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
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

    // Chamber: true = live (red), false = blank (blue); top = last element
    chamber: Vec<bool>,
    reload_live: usize,
    reload_blank: usize,
    peeked_shell: Option<bool>,
    saw_active: bool,

    // Counts of [Лупа, Пила, Напиток, Сигарета]
    player_items: [u8; 4],
    dealer_items: [u8; 4],

    turn: Turn,
    aim: AimTarget,
    shooter_is_player: bool,
    pending_live: bool,
    anim_t: f32,
    dealer_timer: f32,
    dealer_recoil: f32,
    dealer_smirk_t: f32,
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
            player_items: [1, 1, 1, 1],
            dealer_items: [1, 0, 1, 1],
            turn: Turn::Player,
            aim: AimTarget::Dealer,
            shooter_is_player: true,
            pending_live: false,
            anim_t: 0.0,
            dealer_timer: 0.0,
            dealer_recoil: 0.0,
            dealer_smirk_t: 0.0,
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
        self.player_items = [0; 4];
        self.dealer_items = [0; 4];
        if grant_items {
            self.deal_items(3);
        } else {
            self.player_items = [1, 1, 1, 1];
            self.dealer_items = [1, 0, 1, 1];
        }
        self.load_chamber(true);
    }

    fn deal_items(&mut self, count: usize) {
        for _ in 0..count {
            let tot_p: u8 = self.player_items.iter().sum();
            if tot_p < 6 {
                let idx = self.rng.range_usize(0, 4);
                self.player_items[idx] = self.player_items[idx].saturating_add(1).min(3);
            }
            let tot_d: u8 = self.dealer_items.iter().sum();
            if tot_d < 6 {
                let idx = self.rng.range_usize(0, 4);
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
        self.anim_t = if player_first { 1.45 } else { 1.65 };
        self.shooter_is_player = player_first;
        self.last_log = format!(
            "ЗАРЯДКА: {} БОЕВЫХ (красн.) · {} ХОЛОСТЫХ (син.)",
            live, blank
        );
    }

    fn spawn_eject(&mut self, live: bool) {
        let st = StageRect::compute(self.w, self.h, 2);
        self.ejected.push(EjectedShell {
            x: st.cx_px() as f32 + 4.0,
            y: st.cy_px() as f32,
            vx: self.rng.range_f32(18.0, 34.0),
            vy: self.rng.range_f32(-22.0, -10.0),
            live,
            ttl: 0.95,
        });
    }

    fn use_player_item(&mut self, idx: usize, sfx: &mut Sfx) {
        if self.turn != Turn::Player || idx >= 4 || self.player_items[idx] == 0 {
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
                        "ЛУПА: В патроннике ХОЛОСТОЙ (синий) патрон!".to_string()
                    };
                    sfx.play(SfxKind::Deflect);
                    self.popups.push(
                        (st.x0 + st.w / 2) as f32,
                        (st.y0 + st.h / 2) as f32,
                        if top { "БОЕВОЙ!" } else { "ХОЛОСТОЙ" },
                        self.th.bg,
                        if top { self.th.bad } else { self.th.accent2 },
                    );
                }
            }
            1 => {
                // Пила ×2
                if !self.saw_active {
                    self.player_items[1] -= 1;
                    self.saw_active = true;
                    self.last_log = "ПИЛА ×2: Ствол обрезан — следующий выстрел снесёт 2 жизни!".to_string();
                    sfx.play(SfxKind::Slash);
                    self.particles.burst(
                        &mut self.rng,
                        st.cx_px() as f32,
                        st.cy_px() as f32,
                        16,
                        32.0,
                        COL_GOLD_HI,
                        COL_SILVER_HI,
                        24.0,
                    );
                }
            }
            2 => {
                // Напиток (сброс патрона)
                if let Some(shell) = self.chamber.pop() {
                    self.player_items[2] -= 1;
                    self.peeked_shell = None;
                    self.spawn_eject(shell);
                    self.last_log = if shell {
                        "НАПИТОК: Из патронника выброшен БОЕВОЙ патрон!".to_string()
                    } else {
                        "НАПИТОК: Из патронника выброшен ХОЛОСТОЙ патрон!".to_string()
                    };
                    sfx.play(SfxKind::Card);
                    if self.chamber.is_empty() {
                        self.deal_items(2);
                        self.load_chamber(true);
                    }
                }
            }
            3 => {
                // Сигарета +♥
                if self.player_hp < self.max_hp {
                    self.player_items[3] -= 1;
                    self.player_hp += 1;
                    self.last_log = "СИГАРЕТА: Восстановлена +1 жизнь ♥!".to_string();
                    sfx.play(SfxKind::Coin);
                    self.popups.push(
                        (st.x0 + st.w / 2) as f32,
                        (st.y0 + st.h - 4) as f32,
                        "+1 ♥ ЖИЗНЬ",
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
        self.anim_t = 0.65;
        self.spawn_eject(live);

        let st = StageRect::compute(self.w, self.h, 2);
        let dmg = if self.saw_active { 2 } else { 1 };
        self.saw_active = false;

        if live {
            self.muzzle_t = 0.24;
            self.shake_t = 0.32;
            sfx.play(SfxKind::Crash);
            let burst_y = if target == AimTarget::Dealer {
                st.py0 as f32 + st.ph as f32 * 0.24
            } else {
                st.py0 as f32 + st.ph as f32 * 0.78
            };
            self.particles.burst(
                &mut self.rng,
                st.cx_px() as f32,
                burst_y,
                42,
                56.0,
                COL_GOLD_HI,
                COL_RUBY_MID,
                16.0,
            );

            match target {
                AimTarget::Dealer => {
                    self.dealer_hp = (self.dealer_hp - dmg).max(0);
                    self.dealer_recoil = 0.45;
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
                    self.dealer_smirk_t = 1.2;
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

        // Determine who goes next
        let keep_turn = !self.pending_live
            && ((self.shooter_is_player && self.aim == AimTarget::Player)
                || (!self.shooter_is_player && self.aim == AimTarget::Dealer));
        let next_is_player = if keep_turn {
            self.shooter_is_player
        } else {
            !self.shooter_is_player
        };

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
        // Dealer heals if hurt
        if self.dealer_hp < self.max_hp && self.dealer_items[3] > 0 {
            self.dealer_items[3] -= 1;
            self.dealer_hp += 1;
            self.last_log = "Дилер закурил Сигарету (+1 ♥)…".to_string();
            sfx.play(SfxKind::Coin);
            self.dealer_timer = 0.8;
            return;
        }

        let live_rem = self.chamber.iter().filter(|&&b| b).count();
        let blank_rem = self.chamber.len() - live_rem;

        // Dealer checks magnifier if mixed
        let mut known_live: Option<bool> = None;
        if live_rem > 0 && blank_rem > 0 && self.dealer_items[0] > 0 && self.rng.f32() < 0.55 {
            self.dealer_items[0] -= 1;
            known_live = self.chamber.last().copied();
            self.last_log = "Дилер заглянул в Лупу…".to_string();
            sfx.play(SfxKind::Select);
            if known_live == Some(true) && self.dealer_items[1] > 0 && !self.saw_active {
                self.dealer_items[1] -= 1;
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

        // Dealer uses saw if very confident live
        if prob_live >= 0.75 && self.dealer_items[1] > 0 && !self.saw_active {
            self.dealer_items[1] -= 1;
            self.saw_active = true;
            self.last_log = "Дилер применил Пилу ×2 и целится в тебя!".to_string();
            sfx.play(SfxKind::Slash);
            self.dealer_timer = 0.7;
            return;
        }

        // Dealer shoots Player if >=50% live, else shoots Self for extra turn
        let target = if prob_live >= 0.5 {
            AimTarget::Player
        } else {
            AimTarget::Dealer
        };
        self.fire_shot(false, target, sfx);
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
                Key::Digit(1) => self.use_player_item(0, sfx),
                Key::Digit(2) => self.use_player_item(1, sfx),
                Key::Digit(3) => self.use_player_item(2, sfx),
                Key::Digit(4) => self.use_player_item(3, sfx),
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
        if self.dealer_recoil > 0.0 {
            self.dealer_recoil = (self.dealer_recoil - dt).max(0.0);
        }
        if self.dealer_smirk_t > 0.0 {
            self.dealer_smirk_t = (self.dealer_smirk_t - dt).max(0.0);
        }
        self.ejected.retain_mut(|sh| {
            sh.ttl -= dt;
            sh.x += sh.vx * dt;
            sh.y += sh.vy * dt;
            sh.vy += 42.0 * dt;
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
        let felt_c = lerp_rgb(self.th.bg2, rgb(42, 22, 28), 0.55);
        let felt_e = rgb(10, 8, 13);
        draw_calm_table_bg(canvas, felt_c, felt_e);

        draw_top_stats(
            canvas,
            &self.th,
            &format!("TTY BUCKSHOT · РАУНД {}/3", self.stage_num),
            &[
                ("Приз:", fmt_rub(self.bank), self.th.gold),
                ("Патронов:", format!("{}", self.chamber.len()), self.th.accent2),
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
            Turn::ShotAnim => if self.pending_live { self.th.bad } else { self.th.accent2 },
        };
        draw_turn_banner(canvas, &self.th, 1, &self.last_log, b_col);

        let st = StageRect::compute(canvas.w, canvas.h, 2);
        let shake_x = if self.shake_t > 0.0 {
            ((self.t * 80.0).sin() * 2.5 * (self.shake_t / 0.32)).round() as i32
        } else {
            0
        };

        // Dark duel table surface border
        let table_x = st.px0 + 2 + shake_x;
        let table_y = st.py0 + 1;
        let table_w = (st.pw - 4).max(20);
        let table_h = (st.ph - 2).max(12);
        canvas.stroke_rect_px(table_x, table_y, table_w, table_h, scale_rgb(self.th.border, 0.7));

        let cx = st.cx_px() + shake_x;

        // 1. TOP ZONE: MASSIVE Animated Dealer Skull Portrait + Dealer HP
        let dealer_zone_h = (table_h as f32 * 0.34).max(12.0);
        let dealer_cy = table_y + (dealer_zone_h * 0.52) as i32;
        let d_scale = ((dealer_zone_h / 13.5).min(table_w as f32 / 46.0)).clamp(0.85, 2.6);
        let bob = if self.dealer_recoil > 0.0 {
            -3
        } else {
            ((self.t * 2.4).sin() * 1.2).round() as i32
        };
        let d_sprite = if self.turn == Turn::DealerThink {
            DEALER_AIM
        } else if self.dealer_smirk_t > 0.0 {
            DEALER_SMIRK
        } else {
            DEALER_IDLE
        };
        let d_flash = if self.dealer_recoil > 0.25 {
            Some(COL_RUBY_HI)
        } else {
            None
        };
        blit_sprite_centered(
            canvas,
            d_sprite,
            DEALER_PAL,
            cx,
            dealer_cy + bob,
            d_scale,
            d_scale,
            false,
            Some(OUTLINE_DARK),
            d_flash,
        );

        // Dealer HP strip to the right of portrait (or above if narrow)
        let max_r = (st.y0 + st.h).saturating_sub(2).max(st.y0 + 1);
        let d_hp_row = ((dealer_cy / 2).max(0) as usize).clamp(st.y0 + 1, max_r);
        let mut d_hearts = String::from("ДИЛЕР ");
        for i in 0..self.max_hp {
            d_hearts.push(if i < self.dealer_hp { '♥' } else { '♡' });
            d_hearts.push(' ');
        }
        let d_hp_x = (st.x0 + st.w / 2 + ((12.0 * d_scale) as usize).max(10))
            .min(st.x0 + st.w.saturating_sub(d_hearts.chars().count() + 2));
        canvas.put_pill(d_hp_x, d_hp_row, d_hearts.trim_end(), self.th.text, lerp_rgb(self.th.panel, self.th.bad, 0.28), true);

        // 2. CENTER ZONE: GIANT Pump-Action Shotgun + Visible Shell Tray!
        let gun_cy = table_y + (table_h as f32 * 0.58) as i32;
        let g_scale = ((table_h as f32 * 0.30 / 13.0).min(table_w as f32 / 36.0)).clamp(0.85, 2.4);
        let gun_sprite = match (self.aim, self.saw_active) {
            (AimTarget::Dealer, false) => SHOTGUN_UP,
            (AimTarget::Dealer, true) => SHOTGUN_SAWED_UP,
            (AimTarget::Player, false) => SHOTGUN_DOWN,
            (AimTarget::Player, true) => SHOTGUN_SAWED_DOWN,
        };
        blit_sprite_centered(
            canvas,
            gun_sprite,
            SHOTGUN_PAL,
            cx,
            gun_cy,
            g_scale,
            g_scale,
            false,
            Some(OUTLINE_DARK),
            None,
        );

        // Muzzle flash cone when firing live!
        if self.muzzle_t > 0.0 {
            let fy = if self.aim == AimTarget::Dealer {
                gun_cy - (7.0 * g_scale) as i32
            } else {
                gun_cy + (7.0 * g_scale) as i32
            };
            canvas.fill_circle_px(cx, fy, (4.0 * g_scale) as i32, COL_GOLD_HI);
            canvas.fill_circle_px(cx, fy, (2.2 * g_scale) as i32, rgb(255, 252, 240));
        }

        // Aim arrow cue beside shotgun
        let aim_r = ((gun_cy / 2).max(0) as usize).clamp(st.y0 + 1, max_r);
        let (aim_txt, aim_col) = if self.saw_active {
            ("▲ СТВОЛ ОБРЕЗАН ×2", self.th.warn)
        } else if self.aim == AimTarget::Dealer {
            ("▲ ПРИЦЕЛ: В ДИЛЕРА", self.th.gold)
        } else {
            ("▼ ПРИЦЕЛ: В ИГРОКА", self.th.bad)
        };
        let left_info_x = st.x0 + 3;
        if left_info_x + aim_txt.chars().count() < (cx as usize).saturating_sub(8) {
            canvas.put_text(left_info_x, aim_r, aim_txt, aim_col, None, true);
        }

        // Visible Shell Tray (left side or right side of shotgun!)
        let tray_x = (cx + (11.0 * g_scale) as i32).min(table_x + table_w - 28).max(table_x + 4);
        let tray_y = gun_cy - 4;
        let show_exact = self.turn == Turn::ReloadReveal;
        let n_shells = if show_exact {
            self.reload_live + self.reload_blank
        } else {
            self.chamber.len()
        };
        let sh_w = if table_w >= 130 { 4 } else { 3 };
        let sh_h = if table_h >= 60 { 7 } else { 5 };
        for i in 0..n_shells.min(8) {
            let sx = tray_x + (i as i32) * (sh_w + 2);
            let body_col = if show_exact {
                if i < self.reload_live { COL_RUBY_MID } else { COL_CYAN_MID }
            } else if i == 0 && self.peeked_shell.is_some() {
                if self.peeked_shell == Some(true) { COL_RUBY_MID } else { COL_CYAN_MID }
            } else {
                COL_SILVER_LO
            };
            // Brass rim + colored shell casing
            canvas.fill_rect_px(sx, tray_y, sh_w, sh_h - 2, body_col);
            canvas.fill_rect_px(sx, tray_y + sh_h - 2, sh_w, 2, COL_GOLD_MID);
            canvas.stroke_rect_px(sx, tray_y, sh_w, sh_h, OUTLINE_DARK);
        }
        let tray_lbl_r = ((tray_y + sh_h + 2) / 2).min(st.y0 as i32 + st.h as i32 - 2).max(0) as usize;
        let tray_lbl = if show_exact {
            format!("{} Боев. · {} Хол.", self.reload_live, self.reload_blank)
        } else if let Some(top) = self.peeked_shell {
            if top { "ЛУПА: БОЕВОЙ!".to_string() } else { "ЛУПА: ХОЛОСТОЙ!".to_string() }
        } else {
            format!("В магазине: {} ({}Б/{}Х старт)", self.chamber.len(), self.reload_live, self.reload_blank)
        };
        canvas.put_text_clipped(
            tray_x.max(0) as usize,
            tray_lbl_r,
            (st.x0 + st.w).saturating_sub(tray_x.max(0) as usize + 1),
            &tray_lbl,
            if self.peeked_shell == Some(true) { self.th.bad } else { self.th.text },
            None,
            true,
        );

        // Flying ejected shells
        for sh in &self.ejected {
            let c = if sh.live { COL_RUBY_HI } else { COL_CYAN_HI };
            canvas.fill_rect_px(sh.x as i32, sh.y as i32, 3, 2, c);
            canvas.set_px(sh.x as i32 + 3, sh.y as i32, COL_GOLD_HI);
        }

        // 3. BOTTOM TABLE ZONE: 4 Clear Pixel-Art Item Cards!
        let item_names: [(&str, &str, &[&str]); 4] = [
            ("[1] Лупа", "Узнать патрон", ICON_LOUPE),
            ("[2] Пила ×2", "Урон ×2", ICON_SAW),
            ("[3] Напиток", "Сброс патрона", ICON_DRINK),
            ("[4] Сигарета", "+1 жизнь ♥", ICON_CIG),
        ];
        let card_h = if st.h >= 34 { 6 } else if st.h >= 22 { 4 } else { 3 };
        let card_y = (st.y0 + st.h).saturating_sub(card_h + 1);
        let gap = if st.w >= 110 { 3 } else { 1 };
        let card_w = ((st.w.saturating_sub(6 + gap * 3)) / 4).clamp(11, 34);
        let tot_iw = card_w * 4 + gap * 3;
        let ix0 = st.x0 + st.w.saturating_sub(tot_iw) / 2;

        for (i, &(title, sub, icon)) in item_names.iter().enumerate() {
            let cx_card = ix0 + i * (card_w + gap);
            let cnt = self.player_items[i];
            let active = cnt > 0 && self.turn == Turn::Player;
            let bg = if active {
                lerp_rgb(self.th.panel, self.th.accent2, 0.12)
            } else {
                scale_rgb(self.th.bg2, 0.9)
            };
            let bdr = if active { self.th.accent2 } else { scale_rgb(self.th.border, 0.55) };
            canvas.draw_panel(cx_card, card_y, card_w, card_h, bg, bdr, None, false);

            // Pixel-art item icon inside left of card when tall enough
            let text_x = if card_h >= 5 && card_w >= 20 {
                let isc = if card_h >= 6 { 1.0 } else { 0.85 };
                blit_sprite_centered(
                    canvas,
                    icon,
                    ITEM_PAL,
                    (cx_card + 5) as i32,
                    ((card_y + card_h / 2) * 2) as i32,
                    isc,
                    isc,
                    false,
                    Some(OUTLINE_DARK),
                    if active { None } else { Some(COL_SILVER_LO) },
                );
                cx_card + 10
            } else {
                cx_card + 2
            };

            let avail_t = (cx_card + card_w - 1).saturating_sub(text_x);
            let lbl = format!("{} ×{}", title, cnt);
            canvas.put_text_clipped(
                text_x,
                card_y + 1,
                avail_t,
                &lbl,
                if active { self.th.text } else { self.th.muted },
                Some(bg),
                active,
            );
            if card_h >= 4 {
                canvas.put_text_clipped(
                    text_x,
                    card_y + 2,
                    avail_t,
                    sub,
                    if active { self.th.gold } else { scale_rgb(self.th.muted, 0.65) },
                    Some(bg),
                    false,
                );
            }
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        let btns: Vec<ActionBtn> = match self.turn {
            Turn::Player => vec![
                ActionBtn::primary("Space / ↑", "В ДИЛЕРА", self.th.bad),
                ActionBtn::primary("↓", "В СЕБЯ", self.th.accent2),
                ActionBtn::normal("1-4", "Предметы", self.th.gold),
                ActionBtn::normal("?", "Правила", self.th.muted),
            ],
            Turn::StageClear => vec![
                ActionBtn::primary("Space", "СЛЕДУЮЩИЙ РАУНД", self.th.good),
                ActionBtn::normal("R", "Начать заново", self.th.muted),
            ],
            Turn::GameOver => vec![
                ActionBtn::primary("Space / R", "РЕВАНШ (1 000 ₽)", self.th.gold),
            ],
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
                "Смертельная настольная дуэль на дробовике против Дилера!",
                &[
                    ("КРАСН.", COL_RUBY_MID, "Боевой патрон — наносит 1 урон (×2 с Пилой)"),
                    ("СИНИЙ", COL_CYAN_MID, "Холостой — выстрел в себя даёт ЕЩЁ ХОД!"),
                    ("1-4", self.th.gold, "Лупа, Пила ×2, Напиток, Сигарета +♥"),
                ],
                &[
                    ("Space / ↑", "Стрелять В ДИЛЕРА"),
                    ("↓ / X", "Стрелять В СЕБЯ (шанс на доп. ход)"),
                    ("1 / 2 / 3 / 4", "Использовать предмет со стола"),
                ],
                self.t,
            );
        } else if self.turn == Turn::GameOver {
            draw_gameover_card(
                canvas,
                &self.th,
                "ДИЛЕР ПОБЕДИЛ",
                "Твои жизни закончились в этой дуэли.",
                "Считай вышедшие патроны и используй Лупу + Пилу для гарантированного урона!",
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
                    "• Перед каждой зарядкой показывают число БОЕВЫХ (красных) и ХОЛОСТЫХ (синих) патронов.",
                    "• [Space / ↑] — выстрел в Дилера. Боевой отнимает жизнь, ход переходит Дилеру.",
                    "• [↓] — выстрел в себя. Если патрон ХОЛОСТОЙ — ты ходишь ЕЩЁ РАЗ!",
                    "• [1] Лупа — подсмотреть текущий патрон в стволе.",
                    "• [2] Пила ×2 — обрезать ствол (следующий боевой наносит 2 урона).",
                    "• [3] Напиток — передёрнуть затвор и выбросить текущий патрон.",
                    "• [4] Сигарета — восстановить +1 ♥ жизни.",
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
