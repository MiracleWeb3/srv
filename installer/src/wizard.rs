//! Full-Screen 60 FPS Interactive SRV Installer Wizard, Game Browser, Download Toast & Theme Preview.

use crate::engine::canvas::PixelCanvas;
use crate::engine::catalog_art::{render_hero_preview, GAMES};
use crate::engine::font::draw_big_centered;
use crate::engine::sprite::{blit_sprite_centered, OUTLINE_DARK};
use crate::engine::ui::{draw_bar_px, fmt_num};
use crate::engine::{lerp_rgb, rgb, Category, GameMeta, Rgb, Theme};

pub struct DesktopThemeChoice {
    pub key: &'static str,
    pub name: &'static str,
    pub desc: &'static str,
    pub bg: Rgb,
    pub sidebar: Rgb,
    pub accent: Rgb,
    pub code: Rgb,
}

pub const DESKTOP_THEMES: &[DesktopThemeChoice] = &[
    DesktopThemeChoice {
        key: "dark-modern",
        name: "Dark Modern",
        desc: "Классический графит VS Code и лазурный акцент",
        bg: rgb(24, 26, 31),
        sidebar: rgb(18, 20, 24),
        accent: rgb(68, 162, 240),
        code: rgb(156, 212, 248),
    },
    DesktopThemeChoice {
        key: "deus-ex",
        name: "Deus Ex: HR",
        desc: "Обсидиан Sarif Industries и тёплое кибер-золото",
        bg: rgb(18, 17, 15),
        sidebar: rgb(13, 12, 10),
        accent: rgb(232, 184, 76),
        code: rgb(244, 218, 138),
    },
    DesktopThemeChoice {
        key: "katana-zero",
        name: "Katana ZERO",
        desc: "Нео-нуар Нью-Мекки: полночный индиго, бирюза и роза",
        bg: rgb(18, 16, 28),
        sidebar: rgb(13, 11, 21),
        accent: rgb(104, 216, 240),
        code: rgb(236, 124, 168),
    },
    DesktopThemeChoice {
        key: "fallout-nv",
        name: "Fallout: New Vegas",
        desc: "Тёплый янтарь Pip-Boy 3000 пустоши Мохаве",
        bg: rgb(22, 17, 10),
        sidebar: rgb(16, 12, 7),
        accent: rgb(240, 178, 68),
        code: rgb(248, 212, 126),
    },
    DesktopThemeChoice {
        key: "black-mesa",
        name: "Half-Life: Black Mesa",
        desc: "Сланцевый металл HEV Mark IV и оранжевая лямбда",
        bg: rgb(23, 25, 28),
        sidebar: rgb(17, 19, 22),
        accent: rgb(236, 138, 62),
        code: rgb(240, 194, 124),
    },
    DesktopThemeChoice {
        key: "warm-obsidian",
        name: "Warm Obsidian",
        desc: "Матовый тёплый уголь и песчаник, ноль синего света",
        bg: rgb(24, 21, 18),
        sidebar: rgb(18, 16, 14),
        accent: rgb(216, 174, 124),
        code: rgb(236, 222, 198),
    },
    DesktopThemeChoice {
        key: "skip",
        name: "Оставить текущую тему",
        desc: "Не менять тему и сразу запустить / перезапустить SRV Desktop (Esc — без запуска)",
        bg: rgb(20, 21, 25),
        sidebar: rgb(15, 16, 19),
        accent: rgb(136, 142, 158),
        code: rgb(164, 170, 184),
    },
];

pub struct DlSummary {
    pub started: bool,
    pub done: bool,
    pub fatal: String,
    pub version: String,
    pub host_label: String,
    pub streams: usize,
    pub cur_bytes: u64,
    pub tot_bytes: u64,
    pub speed_bps: f64,
    pub elapsed_s: f64,
    pub item_rows: Vec<(String, u64, u64, bool, bool, String)>, // (label, cur, tot, verified, failed, status)
}

impl DlSummary {
    pub fn frac(&self) -> f32 {
        if self.done && self.fatal.is_empty() {
            1.0
        } else if self.tot_bytes > 0 {
            (self.cur_bytes as f64 / self.tot_bytes as f64).clamp(0.0, 0.999) as f32
        } else {
            0.0
        }
    }

    pub fn pct(&self) -> f64 {
        if self.done && self.fatal.is_empty() {
            100.0
        } else {
            (self.frac() as f64 * 100.0).min(99.9)
        }
    }

    pub fn eta_str(&self) -> String {
        if self.done {
            return "готово".into();
        }
        if self.speed_bps > 2048.0 && self.tot_bytes > self.cur_bytes {
            let rem = (self.tot_bytes - self.cur_bytes) as f64 / self.speed_bps;
            if rem < 1.0 {
                "<1с".into()
            } else {
                format!("~{:.0}с", rem)
            }
        } else {
            "...".into()
        }
    }

    pub fn compact_pill(&self, t: f32) -> String {
        let spin = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'][(t * 10.0) as usize % 10];
        if self.done && self.fatal.is_empty() {
            let v = if self.version.is_empty() { "SRV".into() } else { format!("SRV v{}", self.version) };
            format!("✓ {} ГОТОВ · [F2] УСТАНОВИТЬ", v)
        } else if !self.started || self.item_rows.is_empty() {
            format!("{} Подключение к зеркалу...", spin)
        } else {
            let mb_s = self.speed_bps / (1024.0 * 1024.0);
            format!(
                "{} Загрузка {:.0}% · {:.1} MB/s · {}",
                spin,
                self.pct(),
                mb_s,
                self.eta_str()
            )
        }
    }
}

pub fn fmt_mb(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / (1024.0 * 1024.0))
}

/// Subtle calm animated star/grid backdrop (zero harsh glare!).
fn draw_ambient_bg(canvas: &mut PixelCanvas, th: &Theme, t: f32) {
    let top = th.bg;
    let bot = lerp_rgb(th.bg, th.bg2, 0.85);
    canvas.clear_grad_v(top, bot);
    let dot_col = lerp_rgb(th.bg2, th.border, 0.30);
    let count = ((canvas.pw * canvas.ph) / 520).clamp(16, 70);
    for i in 0..count {
        let seed = (i as u32).wrapping_mul(2654435761);
        let x0 = (seed % canvas.pw as u32) as f32;
        let y0 = ((seed >> 11) % canvas.ph as u32) as i32;
        let spd = 1.2 + ((seed >> 20) % 4) as f32 * 0.45;
        let x = ((x0 - t * spd).rem_euclid(canvas.pw as f32)) as i32;
        canvas.set_px(x, y0, dot_col);
    }
}

// Pixel-art icons for Step 1 Install Mode Cards (14 wide × 10 tall)
const ICON_PAL: &[(char, Rgb)] = &[
    ('A', rgb(104, 208, 240)),
    ('G', rgb(236, 194, 96)),
    ('E', rgb(104, 214, 152)),
    ('W', rgb(238, 240, 246)),
    ('D', rgb(38, 44, 58)),
    ('S', rgb(64, 74, 96)),
];

const ICON_BOTH: &[&str] = &[
    ".AAAAAAAAAAAA.",
    "ADDDDDDDDDDDDA",
    "ADWW..DDDDDDDA",
    "AD..WWDDGGG..A",
    "ADWW..DDDDDDDA",
    "ADDDDDDDEEEEDA",
    ".AAAAAAAAAAAA.",
    ".....SSSS.....",
    "...SSSSSSSS...",
    "..............",
];

const ICON_DESKTOP: &[&str] = &[
    ".EEEEEEEEEEEE.",
    "EDDDDDDDDDDDDE",
    "EDSS.GGGGGG.DE",
    "EDSS.DDDDDD.DE",
    "EDSS.AAAAAA.DE",
    "EDDDDDDDDDDDDE",
    ".EEEEEEEEEEEE.",
    ".....SSSS.....",
    "...SSSSSSSS...",
    "..............",
];

const ICON_CLI: &[&str] = &[
    ".GGGGGGGGGGGG.",
    "GDDDDDDDDDDDDG",
    "GDWW.........G",
    "GD..WW..EEEE.G",
    "GDWW.........G",
    "GD..SSSSSS...G",
    "GDDDDDDDDDDDDG",
    ".GGGGGGGGGGGG.",
    "..............",
    "..............",
];

/// STEP 1: Full-Screen Interactive Animated Install Mode Cards Wizard.
pub fn render_step1_wizard(
    canvas: &mut PixelCanvas,
    th: &Theme,
    username: &str,
    sel: usize,
    probe_info: Option<(&str, &str, u64, u64, u64)>, // (version, host_label, latency_ms, cli_size, desk_size)
    sfx_on: bool,
    t: f32,
) {
    draw_ambient_bg(canvas, th, t);
    let w = canvas.w;
    let h = canvas.h;

    // Top thin status bar
    canvas.fill_cell_rect(0, 0, w, 1, th.panel);
    canvas.put_text(2, 0, "◈ SRV INSTALLER · NATIVE RUST", th.accent, Some(th.panel), true);
    let right_hdr = format!(
        "ТЕМА: {} [T]  ·  ЗВУК: {} [M]",
        th.name,
        if sfx_on { "ВКЛ" } else { "ВЫКЛ" }
    );
    canvas.put_text(
        w.saturating_sub(right_hdr.chars().count() + 2),
        0,
        &right_hdr,
        th.muted,
        Some(th.panel),
        false,
    );

    // Big sculpted SRV logo + version telemetry
    let top_row = if h >= 36 { 4 } else { 2 };
    let logo_scale = if h >= 42 && w >= 120 { 2 } else { 1 };
    draw_big_centered(
        canvas,
        (w / 2) as i32,
        (top_row * 2) as i32,
        "SRV",
        logo_scale,
        logo_scale,
        th.gold,
        th.accent,
        true,
    );
    let after_logo = top_row + if logo_scale == 2 { 8 } else { 5 };

    let greet = format!("Привет, {}! Выбери, что установить на этот компьютер:", username);
    canvas.put_text_centered(2, w - 4, after_logo, &greet, th.text, None, true);

    let (cli_mb, desk_mb, probe_line) = if let Some((ver, host, lat, cs, ds)) = probe_info {
        let v_s = if ver.is_empty() { "latest".into() } else { format!("v{}", ver) };
        (
            if cs > 0 { format!("~{} MB", fmt_mb(cs)) } else { "~13 MB".into() },
            if ds > 0 { format!("~{} MB", fmt_mb(ds)) } else { "~33 MB".into() },
            format!("✓ Релиз {} найден на {} ({} мс) · SHA-256", v_s, host, lat),
        )
    } else {
        (
            "~13 MB".into(),
            "~33 MB".into(),
            "⠋ Поиск самого быстрого сервера (GitHub vs Fast Mirror)...".into(),
        )
    };
    let both_mb = if let Some((_, _, _, cs, ds)) = probe_info {
        if cs + ds > 0 { format!("~{} MB", fmt_mb(cs + ds)) } else { "~46 MB".into() }
    } else {
        "~46 MB".into()
    };

    canvas.put_text_centered(
        2,
        w - 4,
        after_logo + 2,
        &probe_line,
        if probe_info.is_some() { th.good } else { th.muted },
        None,
        false,
    );

    let cards: [(&str, Option<&str>, &[&str], &[&str], &str, Rgb); 3] = [
        (
            "Desktop + CLI",
            Some("РЕКОМЕНДУЕМ"),
            ICON_BOTH,
            &[
                "Нативное GPU-приложение SRV",
                "Консольный клиент и TUI (srv)",
                "Ярлыки меню + иконка на рабочем столе",
            ],
            &both_mb,
            th.accent,
        ),
        (
            "Только Desktop",
            None,
            ICON_DESKTOP,
            &[
                "Только нативное GPU-приложение",
                "Без установки консольной утилиты",
                "Ярлыки меню и иконки системы",
            ],
            &desk_mb,
            th.good,
        ),
        (
            "Только CLI",
            Some("СЕРВЕР / SSH"),
            ICON_CLI,
            &[
                "Только быстрый бинарник srv",
                "Идеально для SSH-серверов и TUI",
                "Минимальный размер загрузки",
            ],
            &cli_mb,
            th.gold,
        ),
    ];

    let cards_top = after_logo + 4;
    let avail_h = h.saturating_sub(cards_top + 4);

    if w >= 106 && avail_h >= 14 {
        // 3 large side-by-side interactive cards!
        let gap = if w >= 160 { 4 } else { 2 };
        let card_w = ((w.saturating_sub(12 + gap * 2)) / 3).clamp(30, 48);
        let card_h = avail_h.clamp(15, 22);
        let tot_w = card_w * 3 + gap * 2;
        let x0 = (w.saturating_sub(tot_w)) / 2;

        for (i, (title, badge, icon, bullets, size_s, acc)) in cards.iter().enumerate() {
            let active = i == sel;
            let cx = x0 + i * (card_w + gap);
            let cy = if active { cards_top } else { cards_top + 1 };
            let bg = if active { lerp_rgb(th.panel, *acc, 0.12) } else { th.bg2 };
            if active {
                canvas.draw_focus_panel(cx, cy, card_w, card_h, bg, *acc);
            } else {
                canvas.draw_panel(cx, cy, card_w, card_h, bg, th.border, None, false);
            }

            // Number pill + optional badge at top of card
            canvas.put_pill(cx + 2, cy + 1, &format!("{}", i + 1), th.bg, if active { *acc } else { th.border }, true);
            if let Some(b) = badge {
                let bx = (cx + card_w).saturating_sub(b.chars().count() + 4);
                canvas.put_pill(bx, cy + 1, b, th.bg, if i == 0 { th.good } else { th.gold }, true);
            }

            // Scaled pixel-art icon in center upper area
            let icon_cy_px = ((cy + 5) * 2) as i32;
            let sc = if card_h >= 19 { 1.45 } else { 1.15 };
            blit_sprite_centered(
                canvas,
                icon,
                ICON_PAL,
                (cx + card_w / 2) as i32,
                icon_cy_px,
                sc,
                sc,
                false,
                Some(OUTLINE_DARK),
                None,
            );

            // Card Title
            let title_r = cy + if card_h >= 19 { 9 } else { 8 };
            canvas.put_text_centered(cx + 2, card_w - 4, title_r, title, if active { th.text } else { th.muted }, Some(bg), true);

            // Bullets
            for (bi, btxt) in bullets.iter().enumerate() {
                let br = title_r + 2 + bi;
                if br + 2 < cy + card_h {
                    let line = format!("• {}", btxt);
                    canvas.put_text_clipped(cx + 3, br, card_w - 6, &line, if active { th.text } else { th.muted }, Some(bg), false);
                }
            }

            // Size & active CTA at bottom of card
            let foot_r = cy + card_h - 2;
            if active {
                let cta = format!(" ▶ УСТАНОВИТЬ ({}) ", size_s);
                let px = cx + card_w.saturating_sub(cta.chars().count() + 2) / 2;
                canvas.put_pill(px, foot_r, &cta, th.bg, *acc, true);
            } else {
                let sz = format!("Размер: {}", size_s);
                canvas.put_text_centered(cx + 2, card_w - 4, foot_r, &sz, th.muted, Some(bg), false);
            }
        }
    } else {
        // Compact stacked cards for narrow terminals
        let mw = w.saturating_sub(6).clamp(44, 72);
        let x0 = (w.saturating_sub(mw)) / 2;
        for (i, (title, badge, _, bullets, size_s, acc)) in cards.iter().enumerate() {
            let active = i == sel;
            let cy = cards_top + i * 4;
            if cy + 3 >= h - 1 {
                break;
            }
            let bg = if active { lerp_rgb(th.panel, *acc, 0.14) } else { th.bg2 };
            if active {
                canvas.draw_focus_panel(x0, cy, mw, 3, bg, *acc);
            } else {
                canvas.draw_panel(x0, cy, mw, 3, bg, th.border, None, false);
            }
            let ptr = if active { "▸" } else { " " };
            let head = format!("{} [{}] {}  ({})", ptr, i + 1, title, size_s);
            canvas.put_text_clipped(x0 + 2, cy + 1, mw - 4, &head, if active { *acc } else { th.text }, Some(bg), active);
            if let Some(b) = badge {
                let bx = (x0 + mw).saturating_sub(b.chars().count() + 4);
                canvas.put_pill(bx, cy + 1, b, th.bg, th.good, true);
            } else if mw > 48 {
                let d = bullets[0];
                let bx = (x0 + mw).saturating_sub(d.chars().count() + 3);
                canvas.put_text_clipped(bx, cy + 1, mw / 2, d, th.muted, Some(bg), false);
            }
        }
    }

    // Bottom hint bar
    canvas.fill_cell_rect(0, h - 1, w, 1, th.panel);
    canvas.put_text_centered(
        0,
        w,
        h - 1,
        "[←/→ / 1-3] Выбрать вариант   ·   [Enter / Space] Начать установку   ·   [T] Сменить тему   ·   [Ctrl+C] Выход",
        th.muted,
        Some(th.panel),
        false,
    );
}

/// STEP 2: Interactive Transition Dialog right after download starts in background!
/// Explains clearly that download is already running & invites the user to play while waiting.
pub fn render_step2_dialog(
    canvas: &mut PixelCanvas,
    th: &Theme,
    sel: usize,
    dl: &DlSummary,
    t: f32,
) {
    draw_ambient_bg(canvas, th, t);
    let w = canvas.w;
    let h = canvas.h;

    canvas.fill_cell_rect(0, 0, w, 1, th.panel);
    canvas.put_text(2, 0, "◈ SRV INSTALLER · ЗАГРУЗКА В ФОНЕ", th.accent, Some(th.panel), true);
    let pill = dl.compact_pill(t);
    canvas.put_text(
        w.saturating_sub(pill.chars().count() + 2),
        0,
        &pill,
        if dl.done { th.good } else { th.accent2 },
        Some(th.panel),
        true,
    );

    let mw = w.saturating_sub(8).clamp(58, 98);
    let mh = h.saturating_sub(6).clamp(22, 30);
    let x0 = (w.saturating_sub(mw)) / 2;
    let y0 = (h.saturating_sub(mh)) / 2;

    canvas.draw_panel(x0, y0, mw, mh, th.panel, if dl.done { th.good } else { th.accent }, None, false);

    // Big friendly title
    let mut r = y0 + 2;
    if dl.done && dl.fatal.is_empty() {
        canvas.put_text_centered(
            x0 + 2,
            mw - 4,
            r,
            "✓  ЗАГРУЗКА SRV УЖЕ ЗАВЕРШЕНА! (SHA-256 OK)",
            th.good,
            Some(th.panel),
            true,
        );
    } else {
        canvas.put_text_centered(
            x0 + 2,
            mw - 4,
            r,
            "↓  ЗАГРУЗКА SRV УЖЕ ИДЁТ В ФОНОВОМ РЕЖИМЕ!",
            th.gold,
            Some(th.panel),
            true,
        );
    }
    r += 2;

    // Live smooth pixel progress bar inside dialog
    let bar_w = (mw - 10) as i32;
    let bar_x = (x0 + 5) as i32;
    let bar_y_px = (r * 2) as i32;
    let frac = if dl.tot_bytes > 0 || dl.done {
        dl.frac()
    } else {
        0.15 + 0.15 * (t * 3.0).sin().abs()
    };
    draw_bar_px(
        canvas,
        bar_x,
        bar_y_px,
        bar_w,
        2,
        frac,
        if dl.done { th.good } else { th.accent },
        if dl.done { th.good } else { th.accent2 },
        th.bg,
    );
    r += 1;

    let dl_meta = if dl.done && dl.fatal.is_empty() {
        format!(
            "100% · {} MB проверены за {:.1}с · можно сразу нажать [F2] для установки или поиграть!",
            fmt_mb(dl.tot_bytes),
            dl.elapsed_s
        )
    } else if dl.tot_bytes > 0 {
        format!(
            "{:.1}%  ·  {} / {} MB  ·  {:.1} MB/s  ·  осталось {}  ({} потоков · {})",
            dl.pct(),
            fmt_mb(dl.cur_bytes),
            fmt_mb(dl.tot_bytes),
            dl.speed_bps / (1024.0 * 1024.0),
            dl.eta_str(),
            dl.streams.max(1),
            dl.host_label
        )
    } else {
        format!("Подключение к самому быстрому зеркалу ({})...", dl.host_label)
    };
    canvas.put_text_centered(x0 + 3, mw - 6, r, &dl_meta, th.muted, Some(th.panel), false);
    r += 2;

    // Clear calm explanation block (properly wrapped so never clips!)
    let info_lines = [
        "Пока файлы скачиваются, вы можете поиграть в одну из 37 игр SRV Arcade прямо в терминале.",
        "Как только загрузка закончится — мы сразу покажем яркое уведомление и подадим звук,",
        "но НЕ выкинем вас из игры: вы сами решите, когда перейти к запуску SRV!",
    ];
    for line in &info_lines {
        for wl in wrap_ru(line, mw.saturating_sub(8)) {
            if r + 10 < y0 + mh {
                canvas.put_text_centered(x0 + 3, mw - 6, r, &wl, th.text, Some(th.panel), false);
                r += 1;
            }
        }
    }
    r += 1;

    // 3 big interactive choice buttons (single-width crisp icons!)
    let options: [(&str, &str, &str, Rgb); 3] = [
        (
            "1",
            "▶  Открыть каталог игр SRV Arcade (37 игр)",
            "Крупные карточки с пиксель-иконками, живым превью и описанием",
            th.accent,
        ),
        (
            "2",
            "★  Запустить случайную хитовую игру прямо сейчас",
            "Мгновенный старт за 0 мс — сменить игру клавишей [Tab]",
            th.gold,
        ),
        (
            "3",
            "▤  Просто следить за прогрессом загрузки",
            "Спокойный экран загрузки (в игры можно зайти по [Tab])",
            th.muted,
        ),
    ];

    for (idx, (num, label, desc, acc)) in options.iter().enumerate() {
        if r + 3 >= y0 + mh {
            break;
        }
        let active = idx == sel;
        let bx = x0 + 4;
        let bw = mw - 8;
        let bbg = if active { lerp_rgb(th.bg2, *acc, 0.16) } else { th.bg2 };
        if active {
            canvas.draw_focus_panel(bx, r, bw, 3, bbg, *acc);
        } else {
            canvas.draw_panel(bx, r, bw, 3, bbg, th.border, None, false);
        }
        canvas.put_pill(bx + 2, r + 1, num, th.bg, if active { *acc } else { th.border }, true);
        canvas.put_text_clipped(bx + 7, r + 1, bw - 9, label, if active { th.text } else { th.muted }, Some(bbg), active);
        if active && bw > 64 {
            let d_x = (bx + bw).saturating_sub(desc.chars().count().min(36) + 3);
            if d_x > bx + 7 + label.chars().count() + 2 {
                canvas.put_text_clipped(d_x, r + 1, bw, desc, th.muted, Some(bbg), false);
            }
        }
        r += 3;
        if r + 1 < y0 + mh && mh >= 26 {
            r += 1;
        }
    }

    canvas.fill_cell_rect(0, h - 1, w, 1, th.panel);
    let foot = if dl.done {
        "[↑/↓ / 1-3] Выбор  ·  [Enter] Далее  ·  [F2] Сразу перейти к установке SRV!"
    } else {
        "[↑/↓ / 1-3] Выбор  ·  [Enter / Space] Продолжить  ·  [T] Тема  ·  [M] Звук"
    };
    canvas.put_text_centered(0, w, h - 1, foot, th.muted, Some(th.panel), false);
}

/// O(1) pure layout helper for Game Browser key handling (avoids re-rendering the entire canvas per keypress!).
pub fn browser_layout(w: usize, cat_idx: usize) -> (Vec<&'static GameMeta>, usize) {
    let cat = Category::ALL[cat_idx.min(Category::ALL.len() - 1)];
    let filtered: Vec<&'static GameMeta> = GAMES
        .iter()
        .filter(|g| cat == Category::All || g.category == cat)
        .collect();
    let show_right = w >= 104;
    let right_w = if show_right { ((w as f32) * 0.42).round() as usize } else { 0 };
    let left_w = if show_right { w - right_w - 1 } else { w };
    let grid_cols: usize = if left_w >= 88 { 2 } else { 1 };
    (filtered, grid_cols)
}

/// STEP 3A: Completely Redesigned Full-Screen SRV Arcade Game Catalog Browser!
/// Solves every issue in `/tmp/clip_1796177574_4148773568.png`:
/// - Left ~58%: Spacious 2-column visual Game Cards with unique 12×8 pixel-art icons + genre badges
/// - Right ~42% (never capped at 46!): Live animated hero preview + BigFont title + large clear Russian description + keycaps!
pub fn render_game_browser(
    canvas: &mut PixelCanvas,
    th: &Theme,
    cat_idx: usize,
    sel: usize,
    scroll_row: usize,
    active_slug: Option<&str>,
    dl: &DlSummary,
    sfx_on: bool,
    t: f32,
) -> (Vec<&'static GameMeta>, usize, usize, usize) {
    let w = canvas.w;
    let h = canvas.h;
    canvas.clear(th.bg);

    let cat = Category::ALL[cat_idx.min(Category::ALL.len() - 1)];
    let filtered: Vec<&'static GameMeta> = GAMES
        .iter()
        .filter(|g| cat == Category::All || g.category == cat)
        .collect();
    let total = filtered.len().max(1);
    let sel = sel.min(total - 1);

    // --- ROW 0: Top Brand + Live Download Pill ---
    canvas.fill_cell_rect(0, 0, w, 1, th.panel);
    let left_hdr = format!(" ◈ SRV ARCADE  ·  {} ИГР  ·  {} ", GAMES.len(), th.name);
    canvas.put_text(1, 0, &left_hdr, th.accent, Some(th.panel), true);
    let dl_pill = dl.compact_pill(t);
    let dl_col = if dl.done { th.good } else { th.accent2 };
    let r_extra = format!(" [T] Тема · [M] {} ", if sfx_on { "Звук" } else { "Тихо" });
    let dl_x = w.saturating_sub(dl_pill.chars().count() + r_extra.chars().count() + 4);
    canvas.put_pill(dl_x, 0, &dl_pill, th.bg, dl_col, true);
    canvas.put_text(
        w.saturating_sub(r_extra.chars().count() + 1),
        0,
        &r_extra,
        th.muted,
        Some(th.panel),
        false,
    );

    // --- ROW 1: Clean Spacious Category Pills ---
    canvas.fill_cell_rect(0, 1, w, 1, th.bg2);
    let mut tx = 2usize;
    for (ci, &c) in Category::ALL.iter().enumerate() {
        let cnt = if c == Category::All {
            GAMES.len()
        } else {
            GAMES.iter().filter(|g| g.category == c).count()
        };
        let tok = format!("[{}] {} ({})", ci + 1, c.label(), cnt);
        if tx + tok.chars().count() + 3 >= w {
            break;
        }
        if ci == cat_idx {
            let used = canvas.put_pill(tx, 1, &tok, th.bg, th.accent, true);
            tx += used + 2;
        } else {
            canvas.put_text(tx, 1, &tok, th.muted, Some(th.bg2), false);
            tx += tok.chars().count() + 3;
        }
    }

    // Row 2: crisp subtle divider
    for c in 0..w {
        canvas.put_char(c, 2, '─', th.border, Some(th.bg), false);
    }

    // --- BODY SPLIT: Full-Screen Proportional 56% Left Cards / 44% Right Showcase ---
    let body_top = 3usize;
    let body_h = h.saturating_sub(body_top + 2);
    let show_right = w >= 104;
    let right_w = if show_right { ((w as f32) * 0.42).round() as usize } else { 0 };
    let left_w = if show_right { w - right_w - 1 } else { w };

    // Determine card grid dimensions inside left pane
    let grid_cols: usize = if left_w >= 88 { 2 } else { 1 };
    let card_h: usize = if body_h >= 24 { 6 } else { 4 };
    let vis_rows = (body_h / card_h).max(1);
    let total_rows = (total + grid_cols - 1) / grid_cols;
    let sel_row = sel / grid_cols;
    let mut scroll_row = scroll_row;
    if sel_row < scroll_row {
        scroll_row = sel_row;
    } else if sel_row >= scroll_row + vis_rows {
        scroll_row = sel_row + 1 - vis_rows;
    }
    scroll_row = scroll_row.min(total_rows.saturating_sub(vis_rows));

    let gap_x = if grid_cols == 2 { 2 } else { 0 };
    let card_w = ((left_w.saturating_sub(4 + gap_x)) / grid_cols).max(28);
    let pad_l = 2usize;

    for vr in 0..vis_rows {
        let gr = scroll_row + vr;
        if gr >= total_rows {
            break;
        }
        let cy = body_top + vr * card_h;
        for gc in 0..grid_cols {
            let idx = gr * grid_cols + gc;
            if idx >= total {
                break;
            }
            let meta = filtered[idx];
            let active = idx == sel;
            let is_playing = active_slug == Some(meta.slug);
            let cx = pad_l + gc * (card_w + gap_x);
            let ch = card_h.saturating_sub(1).max(3);
            let cat_col = meta.category.badge_rgb();
            let card_bg = if active {
                lerp_rgb(th.panel, th.accent, 0.14)
            } else {
                th.bg2
            };

            if active {
                canvas.draw_focus_panel(cx, cy, card_w, ch, card_bg, th.accent);
            } else {
                canvas.draw_panel(cx, cy, card_w, ch, card_bg, if is_playing { th.good } else { th.border }, None, false);
            }

            // Left side of card: Crisp unique 12×8 pixel-art icon!
            let icon_area_w = if ch >= 5 && card_w >= 34 { 14 } else { 0 };
            if icon_area_w > 0 {
                let icx = (cx + 7) as i32;
                let icy = ((cy + ch / 2) * 2 + 1) as i32;
                canvas.fill_rect_px(cx as i32 + 1, (cy as i32 + 1) * 2, 13, (ch as i32 - 2) * 2, lerp_rgb(th.bg, card_bg, 0.45));
                blit_sprite_centered(
                    canvas,
                    meta.icon_pixels,
                    meta.icon_palette,
                    icx,
                    icy,
                    1.0,
                    1.0,
                    false,
                    Some(OUTLINE_DARK),
                    None,
                );
            }

            let tx0 = cx + 2 + icon_area_w;
            let tw = (cx + card_w - 2).saturating_sub(tx0);
            if tw >= 10 {
                // Title + playing indicator
                let title_str = if is_playing {
                    format!("★ {}", meta.title)
                } else {
                    meta.title.to_string()
                };
                canvas.put_text_clipped(
                    tx0,
                    cy + 1,
                    tw.saturating_sub(meta.badge.chars().count() + 3),
                    &title_str,
                    if active { th.gold } else { th.text },
                    Some(card_bg),
                    true,
                );
                // Category / Style badge pill on top-right of card
                let b_len = meta.badge.chars().count() + 2;
                if tw > b_len + 8 {
                    let bx = (cx + card_w - 2).saturating_sub(b_len);
                    canvas.put_pill(bx, cy + 1, meta.badge, th.bg, cat_col, true);
                }

                // Clean wrapped 1-2 line hook underneath title
                if ch >= 5 {
                    let wrapped = wrap_ru(meta.short_hook, tw);
                    for (li, wline) in wrapped.iter().take(2).enumerate() {
                        canvas.put_text_clipped(
                            tx0,
                            cy + 2 + li,
                            tw,
                            wline,
                            if active { th.text } else { th.muted },
                            Some(card_bg),
                            false,
                        );
                    }
                }
            }
        }
    }

    // Subtle scrollbar on right edge of left pane
    if total_rows > vis_rows && left_w >= 4 {
        let sb_x = left_w - 1;
        let thumb_h = ((vis_rows as f32 / total_rows as f32) * body_h as f32).round().max(2.0) as usize;
        let max_sc = (total_rows - vis_rows).max(1) as f32;
        let thumb_y = body_top + ((scroll_row as f32 / max_sc) * (body_h.saturating_sub(thumb_h)) as f32).round() as usize;
        for r in body_top..(body_top + body_h) {
            let is_t = r >= thumb_y && r < thumb_y + thumb_h;
            canvas.put_char(sb_x, r, if is_t { '┃' } else { '│' }, if is_t { th.accent } else { th.border }, Some(th.bg), is_t);
        }
    }

    // --- RIGHT PANE: RICH INTERACTIVE GAME SHOWCASE ---
    if show_right {
        let rx0 = left_w;
        for r in body_top..(body_top + body_h) {
            canvas.put_char(rx0, r, '│', th.border, Some(th.bg), false);
        }
        let px0 = rx0 + 1;
        let pw = right_w;
        canvas.fill_cell_rect(px0, body_top, pw, body_h, th.bg2);

        let meta = filtered[sel];
        let pad_x = px0 + 3;
        let inner_w = pw.saturating_sub(6);

        // 1. Live Animated Hero Key-Art Preview Box!
        let hero_h_cells = (body_h as f32 * 0.34).round().clamp(8.0, 17.0) as usize;
        let hero_x0 = pad_x as i32;
        let hero_y0 = ((body_top + 1) * 2) as i32;
        let hero_pw = inner_w as i32;
        let hero_ph = (hero_h_cells * 2) as i32;
        render_hero_preview(canvas, meta.slug, hero_x0, hero_y0, hero_pw, hero_ph, t, th);

        let mut r = body_top + 2 + hero_h_cells;

        // 2. Sculpted BigFont Title (if room) + Genre Badge
        if r + 5 < body_top + body_h && inner_w >= 34 {
            let sc_x = if inner_w >= 72 && meta.title.chars().count() <= 14 { 1 } else { 1 };
            draw_big_centered(
                canvas,
                (pad_x + inner_w / 2) as i32,
                (r * 2) as i32,
                meta.title,
                sc_x,
                1,
                th.gold,
                th.accent,
                true,
            );
            r += 4;
        } else {
            canvas.put_text_clipped(pad_x, r, inner_w, &meta.title.to_uppercase(), th.gold, Some(th.bg2), true);
            r += 1;
        }

        // Pills strip: Category + Style + Native 60 FPS
        let mut bx = pad_x;
        let u1 = canvas.put_pill(bx, r, meta.category.label(), th.bg, meta.category.badge_rgb(), true);
        bx += u1 + 1;
        let u2 = canvas.put_pill(bx, r, meta.badge, th.text, th.panel, true);
        bx += u2 + 1;
        if bx + 18 < px0 + pw {
            canvas.put_pill(bx, r, "RUST · 60 FPS · 0мс", th.good, th.panel, false);
        }
        r += 2;

        // 3. LARGE, CLEAR, MULTI-PARAGRAPH RUSSIAN DESCRIPTION
        for para in meta.long_desc {
            let lines = wrap_ru(para, inner_w);
            for ln in lines {
                if r + 7 >= body_top + body_h {
                    break;
                }
                canvas.put_text_clipped(pad_x, r, inner_w, &ln, th.text, Some(th.bg2), false);
                r += 1;
            }
            if r + 7 < body_top + body_h {
                r += 1;
            }
        }

        // 4. Dedicated Keycap Controls Card
        let ctrl_box_h = (meta.controls.len() + 2).min(6);
        let ctrl_top = (body_top + body_h).saturating_sub(ctrl_box_h + 4);
        if ctrl_top > r && ctrl_box_h >= 3 {
            canvas.draw_panel(
                pad_x,
                ctrl_top,
                inner_w,
                ctrl_box_h,
                th.panel,
                th.border,
                Some(("УПРАВЛЕНИЕ В ИГРЕ", th.accent2)),
                false,
            );
            for (ci, (k, desc)) in meta.controls.iter().take(ctrl_box_h - 2).enumerate() {
                let cr = ctrl_top + 1 + ci;
                let u = canvas.put_pill(pad_x + 2, cr, k, th.bg, th.accent2, true);
                canvas.put_text_clipped(
                    pad_x + 2 + u + 2,
                    cr,
                    inner_w.saturating_sub(u + 6),
                    desc,
                    th.text,
                    Some(th.panel),
                    false,
                );
            }
        }

        // 5. Big Glowing Launch CTA at bottom of Showcase
        let cta_r = (body_top + body_h).saturating_sub(2);
        let pulse = 0.5 + 0.5 * (t * 4.2).sin();
        let cta_bg = lerp_rgb(th.good, th.gold, pulse * 0.25);
        let cta_txt = format!("   ▶   ИГРАТЬ: {}   [Enter]   ", meta.title);
        let cx = pad_x + inner_w.saturating_sub(cta_txt.chars().count() + 2) / 2;
        canvas.put_pill(cx, cta_r, &cta_txt, th.bg, cta_bg, true);
    }

    // --- BOTTOM BAR ---
    canvas.fill_cell_rect(0, h - 1, w, 1, th.panel);
    let foot_l = format!(
        " [←→↑↓ / WASD] Выбор ({}/{})  ·  [1-6] Категории  ·  [Enter] Играть  ·  [R] Случайная игра ",
        sel + 1,
        total
    );
    let foot_r = if active_slug.is_some() {
        " [Tab / Esc] Вернуться в игру "
    } else if dl.done {
        " [F2] Установить SRV · [Esc] Прогресс "
    } else {
        " [Esc] Экран загрузки "
    };
    canvas.put_text_clipped(1, h - 1, w.saturating_sub(foot_r.chars().count() + 2), &foot_l, th.muted, Some(th.panel), false);
    canvas.put_text(
        w.saturating_sub(foot_r.chars().count() + 1),
        h - 1,
        foot_r,
        if dl.done { th.good } else { th.accent },
        Some(th.panel),
        true,
    );

    (filtered, sel, scroll_row, grid_cols)
}

/// Non-blocking, unmissable floating Download Completion Notification Toast!
/// Renders cleanly near top-center over ANY screen (game, catalog, dialog, pause) without blocking keys.
pub fn overlay_completion_toast(canvas: &mut PixelCanvas, th: &Theme, dl: &DlSummary, toast_age_s: f32) {
    if toast_age_s < 0.0 || toast_age_s > 8.0 || !dl.done || !dl.fatal.is_empty() {
        return;
    }
    let mw = canvas.w.saturating_sub(8).clamp(52, 78);
    let mh = 5usize;
    let x0 = (canvas.w.saturating_sub(mw)) / 2;
    let y0 = if toast_age_s < 0.25 {
        1
    } else {
        2
    };
    let pulse = 0.5 + 0.5 * (toast_age_s * 6.0).sin();
    let bdr = lerp_rgb(th.good, th.gold, pulse * 0.45);
    let bg = lerp_rgb(th.bg, th.good, 0.16);

    canvas.draw_panel(x0, y0, mw, mh, bg, bdr, None, true);
    let ver = if dl.version.is_empty() { "SRV".into() } else { format!("SRV v{}", dl.version) };
    let line1 = format!(
        "✓  ЗАГРУЗКА {} ЗАВЕРШЕНА!  ({} MB · {:.1}с · SHA-256 OK)",
        ver,
        fmt_mb(dl.tot_bytes),
        dl.elapsed_s
    );
    let line2 = "Доигрывай спокойно — нажми [F2] или [Ctrl+G] чтобы перейти к установке!";
    canvas.put_text_centered(x0 + 2, mw - 4, y0 + 1, &line1, th.gold, Some(bg), true);
    canvas.put_text_centered(x0 + 2, mw - 4, y0 + 3, line2, th.text, Some(bg), false);
}

/// Clean Centered Pause Modal over active gameplay.
pub fn overlay_pause_modal(canvas: &mut PixelCanvas, th: &Theme, sel: usize, dl_done: bool) {
    let mw = canvas.w.saturating_sub(8).clamp(46, 66);
    let mh = 15usize.min(canvas.h.saturating_sub(4));
    let x0 = (canvas.w.saturating_sub(mw)) / 2;
    let y0 = (canvas.h.saturating_sub(mh)) / 2;
    let bg = lerp_rgb(th.bg, th.panel, 0.96);

    let title = if dl_done { "✓ SRV ГОТОВ · ПАУЗА" } else { "◈ ПАУЗА · SRV ARCADE" };
    canvas.draw_panel(x0, y0, mw, mh, bg, if dl_done { th.good } else { th.accent }, Some((title, if dl_done { th.good } else { th.gold })), false);

    let theme_lbl = format!("◐  Сменить цветовую тему ({})", th.name);
    let opts: [(&str, &str, Rgb); 4] = [
        ("▶  Продолжить игру", "Вернуться прямо туда, где остановился", th.accent),
        ("◈  Выбрать другую игру (37 игр)", "Открыть каталог SRV Arcade (мгновенно)", th.accent2),
        (&theme_lbl, "Спокойные палитры без нагрузки на глаза", th.gold),
        (
            if dl_done { "✓  Перейти к установке SRV" } else { "▤  Смотреть прогресс загрузки" },
            if dl_done { "Выбрать тему SRV Desktop и запустить!" } else { "Вернуться в игры можно клавишей [Tab]" },
            if dl_done { th.good } else { th.muted },
        ),
    ];

    for (i, (lbl, desc, col)) in opts.iter().enumerate() {
        let r = y0 + 2 + i * 3;
        if r + 2 >= y0 + mh {
            break;
        }
        let act = i == sel;
        let row_bg = if act { lerp_rgb(bg, *col, 0.16) } else { bg };
        canvas.fill_cell_rect(x0 + 2, r, mw - 4, 2, row_bg);
        let ptr = if act { "▸ " } else { "  " };
        canvas.put_text_clipped(x0 + 3, r, mw - 6, &format!("{}{}", ptr, lbl), if act { *col } else { th.text }, Some(row_bg), act);
        canvas.put_text_clipped(x0 + 5, r + 1, mw - 8, desc, th.muted, Some(row_bg), false);
    }

    canvas.put_text_centered(
        x0 + 2,
        mw - 4,
        y0 + mh - 2,
        "[↑/↓] Выбор · [Enter] Ок · [Esc] Вернуться в игру",
        th.muted,
        Some(bg),
        false,
    );
}

/// Clean Full-Screen Download Progress Dashboard (when user chooses "Просто смотреть прогресс").
pub fn render_download_dashboard(canvas: &mut PixelCanvas, th: &Theme, dl: &DlSummary, t: f32) {
    draw_ambient_bg(canvas, th, t);
    let w = canvas.w;
    let h = canvas.h;
    canvas.fill_cell_rect(0, 0, w, 1, th.panel);
    canvas.put_text(2, 0, "◈ SRV INSTALLER · ПРОГРЕСС ЗАГРУЗКИ", th.accent, Some(th.panel), true);

    let mw = w.saturating_sub(8).clamp(52, 92);
    let mh = (12 + dl.item_rows.len() * 3).min(h.saturating_sub(6));
    let x0 = (w.saturating_sub(mw)) / 2;
    let y0 = (h.saturating_sub(mh)) / 2;

    canvas.draw_panel(x0, y0, mw, mh, th.panel, if dl.done { th.good } else { th.accent }, None, false);
    let ver = if dl.version.is_empty() { "latest".into() } else { format!("v{}", dl.version) };
    let head = format!("Загрузка SRV {} · {} ({} потоков)", ver, dl.host_label, dl.streams.max(1));
    canvas.put_text_centered(x0 + 2, mw - 4, y0 + 2, &head, th.gold, Some(th.panel), true);

    let mut r = y0 + 4;
    if dl.item_rows.is_empty() {
        canvas.put_text_centered(x0 + 2, mw - 4, r, "Поиск самого быстрого зеркала (GitHub vs Fast Mirror)...", th.text, Some(th.panel), false);
    } else {
        for (lbl, cur, tot, verified, failed, status) in &dl.item_rows {
            if r + 3 >= y0 + mh {
                break;
            }
            let fr = if *verified { 1.0 } else if *tot > 0 { (*cur as f32 / *tot as f32).clamp(0.0, 0.999) } else { 0.1 };
            let pct = fr * 100.0;
            let info = format!(
                "{:<8}  {:>5.1}%   {} / {} MB   [{}]",
                lbl,
                pct,
                fmt_mb(*cur),
                fmt_mb(*tot),
                status
            );
            let col = if *verified { th.good } else if *failed { th.bad } else { th.text };
            canvas.put_text_clipped(x0 + 4, r, mw - 8, &info, col, Some(th.panel), true);
            draw_bar_px(
                canvas,
                (x0 + 4) as i32,
                ((r + 1) * 2) as i32,
                (mw - 8) as i32,
                2,
                fr,
                if *verified { th.good } else { th.accent },
                if *verified { th.good } else { th.accent2 },
                th.bg,
            );
            r += 3;
        }
    }

    let speed_line = format!(
        "Скорость: {:.1} MB/s  ·  Осталось: {}  ·  Нажми [Tab] чтобы поиграть в 37 игр!",
        dl.speed_bps / (1024.0 * 1024.0),
        dl.eta_str()
    );
    canvas.put_text_centered(x0 + 2, mw - 4, y0 + mh - 2, &speed_line, th.muted, Some(th.panel), false);

    canvas.fill_cell_rect(0, h - 1, w, 1, th.panel);
    canvas.put_text_centered(0, w, h - 1, "[Tab] Открыть SRV Arcade (37 игр)  ·  [T] Тема  ·  [Ctrl+C] Отмена", th.muted, Some(th.panel), false);
}

/// STEP 4: Full-Screen Interactive Theme Picker with Live TrueColor SRV Desktop Window Mockup!
pub fn render_step4_themes(
    canvas: &mut PixelCanvas,
    th: &Theme,
    sel: usize,
    dl: &DlSummary,
    running_pids: &[u32],
    t: f32,
) {
    draw_ambient_bg(canvas, th, t);
    let w = canvas.w;
    let h = canvas.h;
    canvas.fill_cell_rect(0, 0, w, 1, th.panel);
    let ver = if dl.version.is_empty() { "latest".into() } else { format!("v{}", dl.version) };
    canvas.put_text(2, 0, &format!("✓ SRV {} УСТАНОВЛЕН · ВЫБОР ТЕМЫ DESKTOP", ver), th.good, Some(th.panel), true);

    let sub = if running_pids.is_empty() {
        format!(
            "✓ Загрузка завершена ({} MB за {:.1}с · SHA-256 OK). Выбери тему для запуска SRV Desktop:",
            fmt_mb(dl.tot_bytes),
            dl.elapsed_s
        )
    } else {
        format!(
            "! Обнаружен запущенный старый SRV Desktop (PID {}). Выбери тему — закрою старое окно и запущу {}:",
            running_pids[0], ver
        )
    };
    canvas.put_text_centered(2, w - 4, 2, &sub, if running_pids.is_empty() { th.good } else { th.gold }, None, true);

    let list_h = DESKTOP_THEMES.len() * 3;
    let body_h = h.saturating_sub(6);
    let top = 4 + body_h.saturating_sub(list_h.max(22)) / 2;
    let split = w >= 112;
    let left_w = if split { (w * 42 / 100).clamp(50, 84) } else { w - 4 };
    let gap = 4usize;
    let rw = if split { (w * 42 / 100).clamp(44, 88) } else { 0 };
    let tot_w = if split { left_w + gap + rw } else { left_w };
    let lx0 = (w.saturating_sub(tot_w)) / 2;

    // Left: Theme Cards
    for (i, dt) in DESKTOP_THEMES.iter().enumerate() {
        let cy = top + i * 3;
        if cy + 3 > h - 1 {
            break;
        }
        let act = i == sel;
        let bg = if act { lerp_rgb(th.panel, dt.accent, 0.16) } else { th.bg2 };
        if act {
            canvas.draw_focus_panel(lx0, cy, left_w, 3, bg, dt.accent);
        } else {
            canvas.draw_panel(lx0, cy, left_w, 3, bg, th.border, None, false);
        }
        // Color swatch pill
        canvas.fill_rect_px((lx0 + 2) as i32, ((cy + 1) * 2) as i32, 4, 2, dt.accent);
        canvas.fill_rect_px((lx0 + 6) as i32, ((cy + 1) * 2) as i32, 3, 2, dt.bg);
        let label = if dt.key == "skip" && !running_pids.is_empty() {
            "Оставить старое окно"
        } else {
            dt.name
        };
        canvas.put_text_clipped(lx0 + 11, cy + 1, 22, label, if act { th.text } else { th.muted }, Some(bg), act);
        if left_w > 38 {
            canvas.put_text_clipped(lx0 + 34, cy + 1, left_w.saturating_sub(36), dt.desc, th.muted, Some(bg), false);
        }
    }

    // Right: Live Miniature SRV Desktop GPU Window Mockup!
    if split {
        let dt = &DESKTOP_THEMES[sel.min(DESKTOP_THEMES.len() - 1)];
        let rx0 = lx0 + left_w + gap;
        let rh = list_h.min(h.saturating_sub(top + 2));
        if rw >= 36 && rh >= 14 {
            canvas.draw_panel(rx0, top, rw, rh, dt.bg, dt.accent, Some((&format!("ПРЕВЬЮ: {}", dt.name), dt.accent)), false);
            // Titlebar dots
            canvas.put_text(rx0 + 2, top + 1, "● ● ●   SRV Desktop · main.rs · Agent", dt.accent, Some(dt.sidebar), true);
            canvas.fill_cell_rect(rx0 + 1, top + 2, 16.min(rw / 3), rh - 4, dt.sidebar);
            let files = ["▾ srv/", "  ▸ cmd/", "  ▸ desktop/", "  ▸ installer/", "    main.rs", "    canvas.rs"];
            for (fi, f) in files.iter().enumerate() {
                if top + 3 + fi < top + rh - 2 {
                    canvas.put_text_clipped(rx0 + 2, top + 3 + fi, 14, f, if fi == 4 { dt.accent } else { rgb(170, 174, 184) }, Some(dt.sidebar), fi == 4);
                }
            }
            let ed_x = rx0 + 18;
            let ed_w = (rx0 + rw - 2).saturating_sub(ed_x);
            let code_lines = [
                "pub fn render_frame(&mut self) {",
                "    canvas.clear(theme.bg);",
                "    self.draw_stage(canvas);",
                "    self.draw_buttons(canvas);",
                "}",
                "",
                "❯ cargo build --release --musl",
                "  ✓ Finished in 1.8s (60 FPS)",
            ];
            for (ci, cl) in code_lines.iter().enumerate() {
                if top + 3 + ci < top + rh - 2 {
                    let col = if cl.starts_with('❯') { dt.accent } else if cl.contains('✓') { th.good } else { dt.code };
                    canvas.put_text_clipped(ed_x, top + 3 + ci, ed_w, cl, col, Some(dt.bg), ci == 0);
                }
            }
            // Status bar
            canvas.fill_cell_rect(rx0 + 1, top + rh - 2, rw - 2, 1, dt.sidebar);
            canvas.put_text_clipped(rx0 + 2, top + rh - 2, rw - 4, "● Connected · GPU 60 FPS · SSH Ready", dt.accent, Some(dt.sidebar), false);
        }
    }

    canvas.fill_cell_rect(0, h - 1, w, 1, th.panel);
    canvas.put_text_centered(
        0,
        w,
        h - 1,
        "[↑/↓] Выбрать тему  ·  [Enter / Space] Сохранить и запустить SRV Desktop  ·  [Esc] Пропустить",
        th.muted,
        Some(th.panel),
        false,
    );
}

/// Builds a pixel-aligned final receipt card printed on normal screen (stays in terminal scrollback).
pub fn build_receipt_lines(
    dl: &DlSummary,
    cli_ok: bool,
    desk_ok: bool,
    os_name: &str,
    chosen_theme: &str,
    restart_old: bool,
    launch_desk: bool,
    best_game: Option<(&str, i64)>,
) -> Vec<String> {
    let ver = if dl.version.is_empty() { "latest".into() } else { format!("v{}", dl.version) };
    let avg_spd = if dl.elapsed_s > 0.05 {
        (dl.tot_bytes as f64 / dl.elapsed_s) / (1024.0 * 1024.0)
    } else {
        0.0
    };
    let title = format!(" ✓ SRV {} установлен ", ver);
    let mut body: Vec<String> = Vec::new();
    body.push(format!(
        "◈ Сборка    {} · SHA-256 OK · {} ({:.1} MB/s · {:.1}с)",
        ver, dl.host_label, avg_spd, dl.elapsed_s
    ));
    if cli_ok {
        body.push("├─ CLI      ~/.local/bin/srv  (готов)".into());
    }
    if desk_ok {
        body.push("├─ Desktop  ~/.local/bin/srv-desktop  (готов)".into());
        if os_name == "linux" {
            body.push("├─ Ярлыки   Меню приложений + Рабочий стол + иконки".into());
        }
    }
    if !chosen_theme.is_empty() {
        body.push(format!("├─ Тема     {} · ~/.config/srv/desktop.json", chosen_theme));
    }
    if let Some((gtitle, gbest)) = best_game {
        body.push(format!("├─ Рекорд   {} · {}", gtitle, fmt_num(gbest)));
    }
    if restart_old {
        body.push(format!("╰─ Статус   Перезапускаю SRV Desktop {}...", ver));
    } else if launch_desk {
        body.push(format!("╰─ Статус   Запускаю SRV Desktop {}...", ver));
    } else {
        body.push("╰─ Запуск   srv-desktop (GUI) · srv (CLI / TUI) · srv update".into());
    }

    let max_body = body.iter().map(|s| s.chars().count()).max().unwrap_or(56);
    let inner_w = max_body.max(title.chars().count() + 6).max(60) + 4; // 2 left + 2 right padding
    let title_chars = title.chars().count();
    let dashes_after = inner_w.saturating_sub(1 + title_chars);

    let g = "\x1b[1;38;2;98;206;146m";
    let g_thin = "\x1b[38;2;98;206;146m";
    let rst = "\x1b[0m";

    let mut rows = Vec::with_capacity(body.len() + 2);
    rows.push(format!("{}╭─{}{}╮{}", g, title, "─".repeat(dashes_after), rst));
    for line in body {
        let len = line.chars().count();
        let pad = inner_w.saturating_sub(2 + len);
        rows.push(format!("{}│{}  {}{}{}│{}", g_thin, rst, line, " ".repeat(pad), g_thin, rst));
    }
    rows.push(format!("{}╰{}╯{}", g, "─".repeat(inner_w), rst));
    rows
}

/// Simple UTF-8 word-wrapper for clean Russian paragraphs.
pub fn wrap_ru(text: &str, max_w: usize) -> Vec<String> {
    if max_w < 8 {
        return vec![text.to_string()];
    }
    let mut lines = Vec::new();
    let mut cur = String::new();
    let mut cur_len = 0usize;
    for word in text.split_whitespace() {
        let wlen = word.chars().count();
        if cur_len > 0 && cur_len + 1 + wlen > max_w {
            lines.push(cur);
            cur = word.to_string();
            cur_len = wlen;
        } else {
            if cur_len > 0 {
                cur.push(' ');
                cur_len += 1;
            }
            cur.push_str(word);
            cur_len += wlen;
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}
