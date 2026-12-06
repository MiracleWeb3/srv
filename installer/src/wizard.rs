//! Full-Screen 60 FPS Interactive SRV Installer Wizard, 3D ASCII Game Browser, Download Toast & Theme Preview.

use srv_arcade::engine::font::draw_big_centered;
use srv_arcade::engine::sprite::{blit_sprite_centered, OUTLINE_DARK};
use srv_arcade::engine::ui::{draw_bar_px, fmt_num};
use srv_arcade::{
    game_badge, game_controls, game_hook, game_long_desc, lerp_rgb, project_scene_to_cells, rgb,
    tr, AsciiScene, Category, EncodedCell, GameMeta, Lang, PixelCanvas, Rgb, RoninDiorama, Theme,
    GAMES,
};

pub struct DesktopThemeChoice {
    pub key: &'static str,
    pub name: &'static str,
    pub desc: &'static str,
    pub desc_en: &'static str,
    pub bg: Rgb,
    pub sidebar: Rgb,
    pub accent: Rgb,
    pub code: Rgb,
}

impl DesktopThemeChoice {
    pub fn desc_lang(&self, lang: Lang) -> &'static str {
        tr(lang, self.desc, self.desc_en)
    }
}

pub const DESKTOP_THEMES: &[DesktopThemeChoice] = &[
    DesktopThemeChoice {
        key: "dark-modern",
        name: "Dark Modern",
        desc: "Классический графит VS Code и лазурный акцент",
        desc_en: "Classic VS Code graphite with crisp azure accent",
        bg: rgb(24, 26, 31),
        sidebar: rgb(18, 20, 24),
        accent: rgb(68, 162, 240),
        code: rgb(156, 212, 248),
    },
    DesktopThemeChoice {
        key: "deus-ex",
        name: "Deus Ex: HR",
        desc: "Обсидиан Sarif Industries и тёплое кибер-золото",
        desc_en: "Sarif obsidian with warm cyber-gold highlights",
        bg: rgb(18, 17, 15),
        sidebar: rgb(13, 12, 10),
        accent: rgb(232, 184, 76),
        code: rgb(244, 218, 138),
    },
    DesktopThemeChoice {
        key: "katana-zero",
        name: "Katana ZERO",
        desc: "Нео-нуар Нью-Мекки: полночный индиго, бирюза и роза",
        desc_en: "Neo-noir New Mecca: midnight indigo, cyan & rose",
        bg: rgb(18, 16, 28),
        sidebar: rgb(13, 11, 21),
        accent: rgb(104, 216, 240),
        code: rgb(236, 124, 168),
    },
    DesktopThemeChoice {
        key: "fallout-nv",
        name: "Fallout: New Vegas",
        desc: "Тёплый янтарь Pip-Boy 3000 пустоши Мохаве",
        desc_en: "Warm Mojave amber Pip-Boy 3000 phosphor",
        bg: rgb(22, 17, 10),
        sidebar: rgb(16, 12, 7),
        accent: rgb(240, 178, 68),
        code: rgb(248, 212, 126),
    },
    DesktopThemeChoice {
        key: "black-mesa",
        name: "Half-Life: Black Mesa",
        desc: "Сланцевый металл HEV Mark IV и оранжевая лямбда",
        desc_en: "HEV Mark IV slate steel with lambda orange",
        bg: rgb(23, 25, 28),
        sidebar: rgb(17, 19, 22),
        accent: rgb(236, 138, 62),
        code: rgb(240, 194, 124),
    },
    DesktopThemeChoice {
        key: "warm-obsidian",
        name: "Warm Obsidian",
        desc: "Матовый тёплый уголь и песчаник, ноль синего света",
        desc_en: "Matte warm charcoal & sandstone, zero blue glare",
        bg: rgb(24, 21, 18),
        sidebar: rgb(18, 16, 14),
        accent: rgb(216, 174, 124),
        code: rgb(236, 222, 198),
    },
    DesktopThemeChoice {
        key: "skip",
        name: "Оставить текущую тему",
        desc: "Не менять тему и сразу запустить / перезапустить SRV Desktop (Esc — без запуска)",
        desc_en: "Keep current theme and launch / restart SRV Desktop (Esc to skip launch)",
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

    pub fn eta_str_lang(&self, lang: Lang) -> String {
        if self.done {
            return tr(lang, "готово", "done").into();
        }
        if self.speed_bps > 2048.0 && self.tot_bytes > self.cur_bytes {
            let rem = (self.tot_bytes - self.cur_bytes) as f64 / self.speed_bps;
            if rem < 1.0 {
                tr(lang, "<1с", "<1s").into()
            } else {
                format!("~{:.0}{}", rem, tr(lang, "с", "s"))
            }
        } else {
            "...".into()
        }
    }

    pub fn compact_pill_lang(&self, t: f32, lang: Lang) -> String {
        let spin = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'][(t * 10.0) as usize % 10];
        if self.done && self.fatal.is_empty() {
            let v = if self.version.is_empty() {
                "SRV".into()
            } else {
                format!("SRV v{}", self.version)
            };
            format!("✓ {} {}", v, tr(lang, "ГОТОВ · [F2] УСТАНОВИТЬ", "READY · [F2] INSTALL"))
        } else if !self.started || self.item_rows.is_empty() {
            format!("{} {}", spin, tr(lang, "Подключение к зеркалу...", "Connecting to mirror..."))
        } else {
            let mb_s = self.speed_bps / (1024.0 * 1024.0);
            format!(
                "{} {} {:.0}% · {:.1} MB/s · {}",
                spin,
                tr(lang, "Загрузка", "Downloading"),
                self.pct(),
                mb_s,
                self.eta_str_lang(lang)
            )
        }
    }
}

pub fn fmt_mb(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / (1024.0 * 1024.0))
}

/// Projects a finalized 3D `AsciiScene` into a rectangular sub-viewport of `PixelCanvas`.
pub fn blit_scene_to_canvas(
    canvas: &mut PixelCanvas,
    scene: &AsciiScene,
    dst_x: usize,
    dst_y: usize,
    dst_w: usize,
    dst_h: usize,
    dim: Option<(Rgb, f32)>,
    scratch: &mut Vec<EncodedCell>,
) {
    if dst_w == 0 || dst_h == 0 || dst_x >= canvas.w || dst_y >= canvas.h {
        return;
    }
    let w = dst_w.min(canvas.w - dst_x);
    let h = dst_h.min(canvas.h - dst_y);
    project_scene_to_cells(scene, w, h, scratch);
    for r in 0..h {
        let row_off = r * w;
        for c in 0..w {
            let cell = scratch[row_off + c];
            let (fg, bg, bold) = match dim {
                Some((base, k)) => (lerp_rgb(base, cell.fg, k), lerp_rgb(base, cell.bg, k), false),
                None => (cell.fg, cell.bg, cell.bold),
            };
            canvas.put_char(dst_x + c, dst_y + r, cell.ch, fg, Some(bg), bold);
        }
    }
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

/// STEP 1: Full-Screen Interactive Animated Install Mode Cards Wizard with live 3D ASCII Ronin backdrop.
#[allow(clippy::too_many_arguments)]
pub fn render_step1_wizard(
    canvas: &mut PixelCanvas,
    th: &Theme,
    ronin: &RoninDiorama,
    scene: &mut AsciiScene,
    scratch: &mut Vec<EncodedCell>,
    username: &str,
    sel: usize,
    probe_info: Option<(&str, &str, u64, u64, u64)>, // (version, host_label, latency_ms, cli_size, desk_size)
    sfx_on: bool,
    lang: Lang,
) {
    canvas.clear(th.bg);
    let w = canvas.w;
    let h = canvas.h;

    // Live animated nocturnal 3D ASCII Ronin courtyard backdrop!
    if h > 2 {
        let bh = h - 2;
        scene.begin_frame(w as f32 * 9.0, bh as f32 * 18.0, th.bg);
        scene.tty_grid = Some((w, bh));
        ronin.render(scene, *th);
        scene.finalize();
        blit_scene_to_canvas(canvas, scene, 0, 1, w, bh, Some((th.bg, 0.42)), scratch);
    }

    // Top thin status bar
    canvas.fill_cell_rect(0, 0, w, 1, th.panel);
    canvas.put_text(
        2,
        0,
        "◈ SRV INSTALLER · 3D ASCII RUST",
        th.accent,
        Some(th.panel),
        true,
    );
    let right_hdr = format!(
        "{}: {} [L]  ·  {}: {} [T]  ·  {}: {} [M]",
        tr(lang, "ЯЗЫК", "LANG"),
        lang.label(),
        tr(lang, "ТЕМА", "THEME"),
        th.name,
        tr(lang, "ЗВУК", "SFX"),
        if sfx_on { tr(lang, "ВКЛ", "ON") } else { tr(lang, "ВЫКЛ", "OFF") }
    );
    canvas.put_text(
        w.saturating_sub(right_hdr.chars().count() + 2),
        0,
        &right_hdr,
        th.muted,
        Some(th.panel),
        false,
    );

    // Big sculpted SRV logo + version telemetry on a clean recessed header card
    let top_row: usize = if h >= 36 { 3 } else { 2 };
    let logo_scale: i32 = if h >= 44 && w >= 120 { 2 } else { 1 };
    let after_logo: usize = top_row + if logo_scale == 2 { 8 } else { 5 };
    let hdr_y = top_row.saturating_sub(1).max(1);
    let hdr_h = (after_logo + 4).saturating_sub(hdr_y);
    let hdr_w = w.saturating_sub(8).clamp(44.min(w), 88);
    let hdr_x = w.saturating_sub(hdr_w) / 2;
    let hdr_bg = lerp_rgb(th.bg, th.bg2, 0.72);
    canvas.draw_panel(hdr_x, hdr_y, hdr_w, hdr_h, hdr_bg, th.border, None, false);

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

    let greet = match lang {
        Lang::Ru => format!("Привет, {}! Выбери, что установить на этот компьютер:", username),
        Lang::En => format!("Welcome, {}! Choose what to install on this machine:", username),
    };
    canvas.put_text_centered(hdr_x + 2, hdr_w.saturating_sub(4), after_logo, &greet, th.text, Some(hdr_bg), true);

    let (cli_mb, desk_mb, probe_line) = if let Some((ver, host, lat, cs, ds)) = probe_info {
        let v_s = if ver.is_empty() { "latest".into() } else { format!("v{}", ver) };
        let line = match lang {
            Lang::Ru => format!("✓ Релиз {} найден на {} ({} мс) · SHA-256", v_s, host, lat),
            Lang::En => format!("✓ Release {} found on {} ({} ms) · SHA-256", v_s, host, lat),
        };
        (
            if cs > 0 { format!("~{} MB", fmt_mb(cs)) } else { "~13 MB".into() },
            if ds > 0 { format!("~{} MB", fmt_mb(ds)) } else { "~33 MB".into() },
            line,
        )
    } else {
        (
            "~13 MB".into(),
            "~33 MB".into(),
            tr(
                lang,
                "⠋ Поиск самого быстрого сервера (GitHub vs Fast Mirror)...",
                "⠋ Racing fastest mirror (GitHub vs Fast Mirror)...",
            )
            .into(),
        )
    };
    let both_mb = if let Some((_, _, _, cs, ds)) = probe_info {
        if cs + ds > 0 { format!("~{} MB", fmt_mb(cs + ds)) } else { "~46 MB".into() }
    } else {
        "~46 MB".into()
    };

    canvas.put_text_centered(
        hdr_x + 2,
        hdr_w.saturating_sub(4),
        after_logo + 2,
        &probe_line,
        if probe_info.is_some() { th.good } else { th.muted },
        Some(hdr_bg),
        false,
    );

    let cards: [(&str, Option<&str>, &[&str], [&str; 3], &str, Rgb); 3] = [
        (
            "Desktop + CLI",
            Some(tr(lang, "РЕКОМЕНДУЕМ", "RECOMMENDED")),
            ICON_BOTH,
            [
                tr(lang, "Нативное GPU-приложение SRV", "Native GPU SRV Desktop app"),
                tr(lang, "Консольный клиент и TUI (srv)", "Terminal client & TUI (srv)"),
                tr(lang, "Ярлыки меню + иконка на рабочем столе", "App menu shortcuts & desktop icons"),
            ],
            &both_mb,
            th.accent,
        ),
        (
            tr(lang, "Только Desktop", "Desktop Only"),
            None,
            ICON_DESKTOP,
            [
                tr(lang, "Только нативное GPU-приложение", "Native GPU application only"),
                tr(lang, "Без установки консольной утилиты", "Skips terminal CLI binary"),
                tr(lang, "Ярлыки меню и иконки системы", "System menu entries & icons"),
            ],
            &desk_mb,
            th.good,
        ),
        (
            tr(lang, "Только CLI", "CLI Only"),
            Some(tr(lang, "СЕРВЕР / SSH", "SERVER / SSH")),
            ICON_CLI,
            [
                tr(lang, "Только быстрый бинарник srv", "Standalone fast srv binary"),
                tr(lang, "Идеально для SSH-серверов и TUI", "Ideal for SSH servers & TUI"),
                tr(lang, "Минимальный размер загрузки", "Smallest download footprint"),
            ],
            &cli_mb,
            th.gold,
        ),
    ];

    let cards_top = hdr_y + hdr_h + 1;
    let avail_h = h.saturating_sub(cards_top + 2);

    if w >= 106 && avail_h >= 14 {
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

            canvas.put_pill(
                cx + 2,
                cy + 1,
                &format!("{}", i + 1),
                th.bg,
                if active { *acc } else { th.border },
                true,
            );
            if let Some(b) = badge {
                let bx = (cx + card_w).saturating_sub(b.chars().count() + 4);
                canvas.put_pill(bx, cy + 1, b, th.bg, if i == 0 { th.good } else { th.gold }, true);
            }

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

            let title_r = cy + if card_h >= 19 { 9 } else { 8 };
            canvas.put_text_centered(
                cx + 2,
                card_w - 4,
                title_r,
                title,
                if active { th.text } else { th.muted },
                Some(bg),
                true,
            );

            for (bi, btxt) in bullets.iter().enumerate() {
                let br = title_r + 2 + bi;
                if br + 2 < cy + card_h {
                    let line = format!("• {}", btxt);
                    canvas.put_text_clipped(
                        cx + 3,
                        br,
                        card_w - 6,
                        &line,
                        if active { th.text } else { th.muted },
                        Some(bg),
                        false,
                    );
                }
            }

            let foot_r = cy + card_h - 2;
            if active {
                let cta = format!(" ▶ {} ({}) ", tr(lang, "УСТАНОВИТЬ", "INSTALL"), size_s);
                let px = cx + card_w.saturating_sub(cta.chars().count() + 2) / 2;
                canvas.put_pill(px, foot_r, &cta, th.bg, *acc, true);
            } else {
                let sz = format!("{}: {}", tr(lang, "Размер", "Size"), size_s);
                canvas.put_text_centered(cx + 2, card_w - 4, foot_r, &sz, th.muted, Some(bg), false);
            }
        }
    } else {
        let mw = w.saturating_sub(6).clamp(44.min(w), 72);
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
            canvas.put_text_clipped(
                x0 + 2,
                cy + 1,
                mw.saturating_sub(4),
                &head,
                if active { *acc } else { th.text },
                Some(bg),
                active,
            );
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

    canvas.fill_cell_rect(0, h - 1, w, 1, th.panel);
    canvas.put_text_centered(
        0,
        w,
        h - 1,
        tr(
            lang,
            "[←/→ / 1-3] Выбор  ·  [Enter / Space] Установить  ·  [L] RU/EN  ·  [T] Тема  ·  [Ctrl+C] Выход",
            "[←/→ / 1-3] Choose  ·  [Enter / Space] Install  ·  [L] RU/EN  ·  [T] Theme  ·  [Ctrl+C] Quit",
        ),
        th.muted,
        Some(th.panel),
        false,
    );
}

/// STEP 2: Interactive Transition Dialog right after download starts in background!
pub fn render_step2_dialog(
    canvas: &mut PixelCanvas,
    th: &Theme,
    sel: usize,
    dl: &DlSummary,
    lang: Lang,
    t: f32,
) {
    draw_ambient_bg(canvas, th, t);
    let w = canvas.w;
    let h = canvas.h;

    canvas.fill_cell_rect(0, 0, w, 1, th.panel);
    canvas.put_text(
        2,
        0,
        tr(lang, "◈ SRV INSTALLER · ЗАГРУЗКА В ФОНЕ", "◈ SRV INSTALLER · BACKGROUND DOWNLOAD"),
        th.accent,
        Some(th.panel),
        true,
    );
    let pill = dl.compact_pill_lang(t, lang);
    canvas.put_text(
        w.saturating_sub(pill.chars().count() + 2),
        0,
        &pill,
        if dl.done { th.good } else { th.accent2 },
        Some(th.panel),
        true,
    );

    let mw = w.saturating_sub(8).clamp(58.min(w), 98);
    let mh = h.saturating_sub(6).clamp(22.min(h), 30);
    let x0 = (w.saturating_sub(mw)) / 2;
    let y0 = (h.saturating_sub(mh)) / 2;

    canvas.draw_panel(x0, y0, mw, mh, th.panel, if dl.done { th.good } else { th.accent }, None, false);

    let mut r = y0 + 2;
    if dl.done && dl.fatal.is_empty() {
        canvas.put_text_centered(
            x0 + 2,
            mw.saturating_sub(4),
            r,
            tr(
                lang,
                "✓  ЗАГРУЗКА SRV УЖЕ ЗАВЕРШЕНА! (SHA-256 OK)",
                "✓  SRV DOWNLOAD COMPLETE! (SHA-256 OK)",
            ),
            th.good,
            Some(th.panel),
            true,
        );
    } else {
        canvas.put_text_centered(
            x0 + 2,
            mw.saturating_sub(4),
            r,
            tr(
                lang,
                "↓  ЗАГРУЗКА SRV УЖЕ ИДЁТ В ФОНОВОМ РЕЖИМЕ!",
                "↓  SRV IS ALREADY DOWNLOADING IN THE BACKGROUND!",
            ),
            th.gold,
            Some(th.panel),
            true,
        );
    }
    r += 2;

    let bar_w = mw.saturating_sub(10) as i32;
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
        match lang {
            Lang::Ru => format!(
                "100% · {} MB проверены за {:.1}с · можно сразу нажать [F2] для установки или поиграть!",
                fmt_mb(dl.tot_bytes),
                dl.elapsed_s
            ),
            Lang::En => format!(
                "100% · {} MB verified in {:.1}s · press [F2] to finish install or play Arcade!",
                fmt_mb(dl.tot_bytes),
                dl.elapsed_s
            ),
        }
    } else if dl.tot_bytes > 0 {
        match lang {
            Lang::Ru => format!(
                "{:.1}%  ·  {} / {} MB  ·  {:.1} MB/s  ·  осталось {}  ({} потоков · {})",
                dl.pct(),
                fmt_mb(dl.cur_bytes),
                fmt_mb(dl.tot_bytes),
                dl.speed_bps / (1024.0 * 1024.0),
                dl.eta_str_lang(lang),
                dl.streams.max(1),
                dl.host_label
            ),
            Lang::En => format!(
                "{:.1}%  ·  {} / {} MB  ·  {:.1} MB/s  ·  ETA {}  ({} streams · {})",
                dl.pct(),
                fmt_mb(dl.cur_bytes),
                fmt_mb(dl.tot_bytes),
                dl.speed_bps / (1024.0 * 1024.0),
                dl.eta_str_lang(lang),
                dl.streams.max(1),
                dl.host_label
            ),
        }
    } else {
        match lang {
            Lang::Ru => format!("Подключение к самому быстрому зеркалу ({})...", dl.host_label),
            Lang::En => format!("Connecting to fastest mirror ({})...", dl.host_label),
        }
    };
    canvas.put_text_centered(x0 + 3, mw.saturating_sub(6), r, &dl_meta, th.muted, Some(th.panel), false);
    r += 2;

    let info_lines: [&str; 3] = match lang {
        Lang::Ru => [
            "Пока файлы скачиваются, вы можете поиграть в одну из 37 игр SRV Arcade прямо в терминале.",
            "Как только загрузка закончится — мы сразу покажем яркое уведомление и подадим звук,",
            "но НЕ выкинем вас из игры: вы сами решите, когда перейти к запуску SRV!",
        ],
        Lang::En => [
            "While binaries download, play any of 37 native 3D ASCII games in SRV Arcade right here.",
            "As soon as the download completes & passes SHA-256, we will show an alert and chime,",
            "without interrupting your game — you decide when to finish setup!",
        ],
    };
    for line in &info_lines {
        for wl in wrap_ru(line, mw.saturating_sub(8)) {
            if r + 10 < y0 + mh {
                canvas.put_text_centered(x0 + 3, mw.saturating_sub(6), r, &wl, th.text, Some(th.panel), false);
                r += 1;
            }
        }
    }
    r += 1;

    let options: [(&str, &str, &str, Rgb); 3] = [
        (
            "1",
            tr(lang, "▶  Открыть каталог игр SRV Arcade (37 игр)", "▶  Open SRV Arcade Catalog (37 games)"),
            tr(lang, "Живое 3D ASCII превью Ronin, карточки и описания", "Live 3D ASCII Ronin preview, cards & controls"),
            th.accent,
        ),
        (
            "2",
            tr(lang, "★  Запустить случайную хитовую игру прямо сейчас", "★  Launch a random hit game right now"),
            tr(lang, "Мгновенный старт за 0 мс — сменить игру клавишей [Tab]", "Instant 0ms launch — switch games with [Tab]"),
            th.gold,
        ),
        (
            "3",
            tr(lang, "▤  Просто следить за прогрессом загрузки", "▤  Watch download progress only"),
            tr(lang, "Спокойный экран загрузки (в игры можно зайти по [Tab])", "Calm progress screen (press [Tab] anytime for games)"),
            th.muted,
        ),
    ];

    for (idx, (num, label, desc, acc)) in options.iter().enumerate() {
        if r + 3 >= y0 + mh {
            break;
        }
        let active = idx == sel;
        let bx = x0 + 4;
        let bw = mw.saturating_sub(8);
        let bbg = if active { lerp_rgb(th.bg2, *acc, 0.16) } else { th.bg2 };
        if active {
            canvas.draw_focus_panel(bx, r, bw, 3, bbg, *acc);
        } else {
            canvas.draw_panel(bx, r, bw, 3, bbg, th.border, None, false);
        }
        canvas.put_pill(bx + 2, r + 1, num, th.bg, if active { *acc } else { th.border }, true);
        canvas.put_text_clipped(
            bx + 7,
            r + 1,
            bw.saturating_sub(9),
            label,
            if active { th.text } else { th.muted },
            Some(bbg),
            active,
        );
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
        tr(
            lang,
            "[↑/↓ / 1-3] Выбор  ·  [Enter] Далее  ·  [F2] Установить SRV!  ·  [L] RU/EN",
            "[↑/↓ / 1-3] Select  ·  [Enter] Continue  ·  [F2] Install SRV!  ·  [L] RU/EN",
        )
    } else {
        tr(
            lang,
            "[↑/↓ / 1-3] Выбор  ·  [Enter / Space] Продолжить  ·  [L] RU/EN  ·  [T] Тема  ·  [M] Звук",
            "[↑/↓ / 1-3] Select  ·  [Enter / Space] Continue  ·  [L] RU/EN  ·  [T] Theme  ·  [M] SFX",
        )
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

/// STEP 3A: Full-Screen SRV Arcade 3D ASCII Game Catalog Browser with live animated `RoninDiorama` hero!
#[allow(clippy::too_many_arguments)]
pub fn render_game_browser(
    canvas: &mut PixelCanvas,
    th: &Theme,
    ronin: &RoninDiorama,
    scene: &mut AsciiScene,
    scratch: &mut Vec<EncodedCell>,
    cat_idx: usize,
    sel: usize,
    scroll_row: usize,
    active_slug: Option<&str>,
    dl: &DlSummary,
    sfx_on: bool,
    lang: Lang,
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
    let left_hdr = format!(
        " ◈ SRV ARCADE  ·  {} {}  ·  {} ",
        GAMES.len(),
        tr(lang, "ИГР", "GAMES"),
        th.name
    );
    canvas.put_text(1, 0, &left_hdr, th.accent, Some(th.panel), true);
    let dl_pill = dl.compact_pill_lang(t, lang);
    let dl_col = if dl.done { th.good } else { th.accent2 };
    let r_extra = format!(
        " [L] {} · [T] {} · [M] {} ",
        lang.label(),
        tr(lang, "Тема", "Theme"),
        if sfx_on { tr(lang, "Звук", "SFX") } else { tr(lang, "Тихо", "Mute") }
    );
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
        let tok = format!("[{}] {} ({})", ci + 1, c.label_lang(lang), cnt);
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

    // --- BODY SPLIT: Full-Screen Proportional 58% Left Cards / 42% Right 3D ASCII Showcase ---
    let body_top = 3usize;
    let body_h = h.saturating_sub(body_top + 2);
    let show_right = w >= 104;
    let right_w = if show_right { ((w as f32) * 0.42).round() as usize } else { 0 };
    let left_w = if show_right { w - right_w - 1 } else { w };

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
                canvas.draw_panel(
                    cx,
                    cy,
                    card_w,
                    ch,
                    card_bg,
                    if is_playing { th.good } else { th.border },
                    None,
                    false,
                );
            }

            let icon_area_w = if ch >= 5 && card_w >= 34 { 14 } else { 0 };
            if icon_area_w > 0 {
                let icx = (cx + 7) as i32;
                let icy = ((cy + ch / 2) * 2 + 1) as i32;
                canvas.fill_rect_px(
                    cx as i32 + 1,
                    (cy as i32 + 1) * 2,
                    13,
                    (ch as i32 - 2) * 2,
                    lerp_rgb(th.bg, card_bg, 0.45),
                );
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
                let badge = game_badge(meta, lang);
                let title_str = if is_playing {
                    format!("★ {}", meta.title)
                } else {
                    meta.title.to_string()
                };
                canvas.put_text_clipped(
                    tx0,
                    cy + 1,
                    tw.saturating_sub(badge.chars().count() + 3),
                    &title_str,
                    if active { th.gold } else { th.text },
                    Some(card_bg),
                    true,
                );
                let b_len = badge.chars().count() + 2;
                if tw > b_len + 8 {
                    let bx = (cx + card_w - 2).saturating_sub(b_len);
                    canvas.put_pill(bx, cy + 1, badge, th.bg, cat_col, true);
                }

                if ch >= 5 {
                    let wrapped = wrap_ru(game_hook(meta, lang), tw);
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
            canvas.put_char(
                sb_x,
                r,
                if is_t { '┃' } else { '│' },
                if is_t { th.accent } else { th.border },
                Some(th.bg),
                is_t,
            );
        }
    }

    // --- RIGHT PANE: LIVE 3D ASCII RONIN DIORAMA + BILINGUAL SHOWCASE ---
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

        // 1. Live Animated 3D ASCII Ronin Courtyard Diorama Hero Viewport!
        let hero_h_cells = (body_h as f32 * 0.36).round().clamp(9.0, 19.0) as usize;
        let hero_y = body_top + 1;
        if inner_w >= 8 && hero_h_cells >= 4 {
            let hero_hdr = tr(lang, "3D ASCII · RONIN · [+/-] Зум", "3D ASCII · RONIN · [+/-] Zoom");
            canvas.draw_panel(
                pad_x,
                hero_y,
                inner_w,
                hero_h_cells,
                th.bg,
                th.border,
                Some((hero_hdr, th.accent)),
                false,
            );
            let vw = inner_w.saturating_sub(2);
            let vh = hero_h_cells.saturating_sub(2);
            scene.begin_frame(vw as f32 * 9.0, vh as f32 * 18.0, th.bg);
            scene.tty_grid = Some((vw, vh));
            ronin.render(scene, *th);
            scene.finalize();
            blit_scene_to_canvas(canvas, scene, pad_x + 1, hero_y + 1, vw, vh, None, scratch);
        }

        let mut r = body_top + 2 + hero_h_cells;

        // 2. Sculpted BigFont Title + Genre Badge
        if r + 5 < body_top + body_h && inner_w >= 34 {
            draw_big_centered(
                canvas,
                (pad_x + inner_w / 2) as i32,
                (r * 2) as i32,
                meta.title,
                1,
                1,
                th.gold,
                th.accent,
                true,
            );
            r += 4;
        } else {
            canvas.put_text_clipped(
                pad_x,
                r,
                inner_w,
                &meta.title.to_uppercase(),
                th.gold,
                Some(th.bg2),
                true,
            );
            r += 1;
        }

        // Pills strip: Category + Style + 3D ASCII 60 FPS
        let mut bx = pad_x;
        let u1 = canvas.put_pill(
            bx,
            r,
            meta.category.label_lang(lang),
            th.bg,
            meta.category.badge_rgb(),
            true,
        );
        bx += u1 + 1;
        let u2 = canvas.put_pill(bx, r, game_badge(meta, lang), th.text, th.panel, true);
        bx += u2 + 1;
        if bx + 18 < px0 + pw {
            canvas.put_pill(bx, r, "3D ASCII · 60 FPS", th.good, th.panel, false);
        }
        r += 2;

        // 3. Multi-paragraph localized description
        for para in game_long_desc(meta, lang) {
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
        let ctrls = game_controls(meta, lang);
        let ctrl_box_h = (ctrls.len() + 2).min(6);
        let ctrl_top = (body_top + body_h).saturating_sub(ctrl_box_h + 4);
        if ctrl_top > r && ctrl_box_h >= 3 {
            canvas.draw_panel(
                pad_x,
                ctrl_top,
                inner_w,
                ctrl_box_h,
                th.panel,
                th.border,
                Some((tr(lang, "УПРАВЛЕНИЕ В ИГРЕ", "GAME CONTROLS"), th.accent2)),
                false,
            );
            for (ci, (k, desc)) in ctrls.iter().take(ctrl_box_h - 2).enumerate() {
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

        // 5. Glowing Launch CTA at bottom of Showcase
        let cta_r = (body_top + body_h).saturating_sub(2);
        let pulse = 0.5 + 0.5 * (t * 4.2).sin();
        let cta_bg = lerp_rgb(th.good, th.gold, pulse * 0.25);
        let cta_txt = format!(
            "   ▶   {}: {}   [Enter]   ",
            tr(lang, "ИГРАТЬ", "PLAY"),
            meta.title
        );
        let cx = pad_x + inner_w.saturating_sub(cta_txt.chars().count() + 2) / 2;
        canvas.put_pill(cx, cta_r, &cta_txt, th.bg, cta_bg, true);
    }

    // --- BOTTOM BAR ---
    canvas.fill_cell_rect(0, h - 1, w, 1, th.panel);
    let foot_l = match lang {
        Lang::Ru => format!(
            " [←→↑↓ / WASD] Выбор ({}/{})  ·  [1-6] Категории  ·  [L] RU/EN  ·  [+/-] Зум  ·  [R] Случайная ",
            sel + 1,
            total
        ),
        Lang::En => format!(
            " [←→↑↓ / WASD] Select ({}/{})  ·  [1-6] Categories  ·  [L] RU/EN  ·  [+/-] Zoom  ·  [R] Random ",
            sel + 1,
            total
        ),
    };
    let foot_r = if active_slug.is_some() {
        tr(lang, " [Tab / Esc] Вернуться в игру ", " [Tab / Esc] Resume Game ")
    } else if dl.done {
        tr(lang, " [F2] Установить SRV · [Esc] Прогресс ", " [F2] Install SRV · [Esc] Progress ")
    } else {
        tr(lang, " [Esc] Экран загрузки ", " [Esc] Download Screen ")
    };
    canvas.put_text_clipped(
        1,
        h - 1,
        w.saturating_sub(foot_r.chars().count() + 2),
        &foot_l,
        th.muted,
        Some(th.panel),
        false,
    );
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
/// Returns the drawn `(x0, y0, w, h)` rect when visible so callers can also composite onto 3D ASCII frames.
pub fn overlay_completion_toast(
    canvas: &mut PixelCanvas,
    th: &Theme,
    dl: &DlSummary,
    lang: Lang,
    toast_age_s: f32,
) -> Option<(usize, usize, usize, usize)> {
    if toast_age_s < 0.0 || toast_age_s > 8.0 || !dl.done || !dl.fatal.is_empty() {
        return None;
    }
    let mw = canvas.w.saturating_sub(8).clamp(52.min(canvas.w), 78);
    let mh = 5usize.min(canvas.h);
    let x0 = (canvas.w.saturating_sub(mw)) / 2;
    let y0 = if toast_age_s < 0.25 { 1 } else { 2 }.min(canvas.h.saturating_sub(mh));
    let pulse = 0.5 + 0.5 * (toast_age_s * 6.0).sin();
    let bdr = lerp_rgb(th.good, th.gold, pulse * 0.45);
    let bg = lerp_rgb(th.bg, th.good, 0.16);

    canvas.draw_panel(x0, y0, mw, mh, bg, bdr, None, true);
    let ver = if dl.version.is_empty() { "SRV".into() } else { format!("SRV v{}", dl.version) };
    let line1 = match lang {
        Lang::Ru => format!(
            "✓  ЗАГРУЗКА {} ЗАВЕРШЕНА!  ({} MB · {:.1}с · SHA-256 OK)",
            ver,
            fmt_mb(dl.tot_bytes),
            dl.elapsed_s
        ),
        Lang::En => format!(
            "✓  {} DOWNLOAD COMPLETE!  ({} MB · {:.1}s · SHA-256 OK)",
            ver,
            fmt_mb(dl.tot_bytes),
            dl.elapsed_s
        ),
    };
    let line2 = tr(
        lang,
        "Доигрывай спокойно — нажми [F2] или [Ctrl+G] чтобы перейти к установке!",
        "Keep playing — press [F2] or [Ctrl+G] whenever you're ready to install!",
    );
    canvas.put_text_centered(x0 + 2, mw.saturating_sub(4), y0 + 1, &line1, th.gold, Some(bg), true);
    canvas.put_text_centered(x0 + 2, mw.saturating_sub(4), y0 + 3, line2, th.text, Some(bg), false);
    Some((x0, y0, mw, mh))
}

/// Clean Centered Pause Modal over active gameplay. Returns `(x0, y0, w, h)` for cell compositing.
pub fn overlay_pause_modal(
    canvas: &mut PixelCanvas,
    th: &Theme,
    sel: usize,
    dl_done: bool,
    lang: Lang,
) -> (usize, usize, usize, usize) {
    let mw = canvas.w.saturating_sub(8).clamp(46.min(canvas.w), 66);
    let mh = 15usize.min(canvas.h.saturating_sub(4).max(6));
    let x0 = (canvas.w.saturating_sub(mw)) / 2;
    let y0 = (canvas.h.saturating_sub(mh)) / 2;
    let bg = lerp_rgb(th.bg, th.panel, 0.96);

    let title = if dl_done {
        tr(lang, "✓ SRV ГОТОВ · ПАУЗА", "✓ SRV READY · PAUSED")
    } else {
        tr(lang, "◈ ПАУЗА · SRV ARCADE", "◈ PAUSED · SRV ARCADE")
    };
    canvas.draw_panel(
        x0,
        y0,
        mw,
        mh,
        bg,
        if dl_done { th.good } else { th.accent },
        Some((title, if dl_done { th.good } else { th.gold })),
        false,
    );

    let theme_lbl = format!(
        "◐  {} ({})",
        tr(lang, "Сменить цветовую тему", "Switch color theme"),
        th.name
    );
    let opts: [(&str, &str, Rgb); 4] = [
        (
            tr(lang, "▶  Продолжить игру", "▶  Resume game"),
            tr(lang, "Вернуться прямо туда, где остановился", "Jump right back where you left off"),
            th.accent,
        ),
        (
            tr(lang, "◈  Выбрать другую игру (37 игр)", "◈  Pick another game (37 games)"),
            tr(lang, "Открыть каталог SRV Arcade (мгновенно)", "Open the SRV Arcade catalog instantly"),
            th.accent2,
        ),
        (
            &theme_lbl,
            tr(lang, "Ночные 3D ASCII палитры без нагрузки на глаза", "Nocturnal 3D ASCII palettes easy on the eyes"),
            th.gold,
        ),
        (
            if dl_done {
                tr(lang, "✓  Перейти к установке SRV", "✓  Proceed to SRV Setup")
            } else {
                tr(lang, "▤  Смотреть прогресс загрузки", "▤  View download progress")
            },
            if dl_done {
                tr(lang, "Выбрать тему SRV Desktop и запустить!", "Pick SRV Desktop theme and launch!")
            } else {
                tr(lang, "Вернуться в игры можно клавишей [Tab]", "Return to games anytime with [Tab]")
            },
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
        canvas.fill_cell_rect(x0 + 2, r, mw.saturating_sub(4), 2, row_bg);
        let ptr = if act { "▸ " } else { "  " };
        canvas.put_text_clipped(
            x0 + 3,
            r,
            mw.saturating_sub(6),
            &format!("{}{}", ptr, lbl),
            if act { *col } else { th.text },
            Some(row_bg),
            act,
        );
        canvas.put_text_clipped(x0 + 5, r + 1, mw.saturating_sub(8), desc, th.muted, Some(row_bg), false);
    }

    canvas.put_text_centered(
        x0 + 2,
        mw.saturating_sub(4),
        y0 + mh - 2,
        tr(
            lang,
            "[↑/↓] Выбор · [Enter] Ок · [L] RU/EN · [Esc] В игру",
            "[↑/↓] Select · [Enter] OK · [L] RU/EN · [Esc] Resume",
        ),
        th.muted,
        Some(bg),
        false,
    );
    (x0, y0, mw, mh)
}

/// Clean Full-Screen Download Progress Dashboard.
pub fn render_download_dashboard(
    canvas: &mut PixelCanvas,
    th: &Theme,
    dl: &DlSummary,
    lang: Lang,
    t: f32,
) {
    draw_ambient_bg(canvas, th, t);
    let w = canvas.w;
    let h = canvas.h;
    canvas.fill_cell_rect(0, 0, w, 1, th.panel);
    canvas.put_text(
        2,
        0,
        tr(lang, "◈ SRV INSTALLER · ПРОГРЕСС ЗАГРУЗКИ", "◈ SRV INSTALLER · DOWNLOAD PROGRESS"),
        th.accent,
        Some(th.panel),
        true,
    );

    let mw = w.saturating_sub(8).clamp(52.min(w), 92);
    let mh = (12 + dl.item_rows.len() * 3).min(h.saturating_sub(6).max(8));
    let x0 = (w.saturating_sub(mw)) / 2;
    let y0 = (h.saturating_sub(mh)) / 2;

    canvas.draw_panel(x0, y0, mw, mh, th.panel, if dl.done { th.good } else { th.accent }, None, false);
    let ver = if dl.version.is_empty() { "latest".into() } else { format!("v{}", dl.version) };
    let head = match lang {
        Lang::Ru => format!("Загрузка SRV {} · {} ({} потоков)", ver, dl.host_label, dl.streams.max(1)),
        Lang::En => format!("Downloading SRV {} · {} ({} streams)", ver, dl.host_label, dl.streams.max(1)),
    };
    canvas.put_text_centered(x0 + 2, mw.saturating_sub(4), y0 + 2, &head, th.gold, Some(th.panel), true);

    let mut r = y0 + 4;
    if dl.item_rows.is_empty() {
        canvas.put_text_centered(
            x0 + 2,
            mw.saturating_sub(4),
            r,
            tr(
                lang,
                "Поиск самого быстрого зеркала (GitHub vs Fast Mirror)...",
                "Finding fastest mirror (GitHub vs Fast Mirror)...",
            ),
            th.text,
            Some(th.panel),
            false,
        );
    } else {
        for (lbl, cur, tot, verified, failed, status) in &dl.item_rows {
            if r + 3 >= y0 + mh {
                break;
            }
            let fr = if *verified {
                1.0
            } else if *tot > 0 {
                (*cur as f32 / *tot as f32).clamp(0.0, 0.999)
            } else {
                0.1
            };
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
            canvas.put_text_clipped(x0 + 4, r, mw.saturating_sub(8), &info, col, Some(th.panel), true);
            draw_bar_px(
                canvas,
                (x0 + 4) as i32,
                ((r + 1) * 2) as i32,
                mw.saturating_sub(8) as i32,
                2,
                fr,
                if *verified { th.good } else { th.accent },
                if *verified { th.good } else { th.accent2 },
                th.bg,
            );
            r += 3;
        }
    }

    let speed_line = match lang {
        Lang::Ru => format!(
            "Скорость: {:.1} MB/s  ·  Осталось: {}  ·  Нажми [Tab] чтобы поиграть в 37 игр!",
            dl.speed_bps / (1024.0 * 1024.0),
            dl.eta_str_lang(lang)
        ),
        Lang::En => format!(
            "Speed: {:.1} MB/s  ·  ETA: {}  ·  Press [Tab] to play 37 Arcade games!",
            dl.speed_bps / (1024.0 * 1024.0),
            dl.eta_str_lang(lang)
        ),
    };
    canvas.put_text_centered(x0 + 2, mw.saturating_sub(4), y0 + mh - 2, &speed_line, th.muted, Some(th.panel), false);

    canvas.fill_cell_rect(0, h - 1, w, 1, th.panel);
    canvas.put_text_centered(
        0,
        w,
        h - 1,
        tr(
            lang,
            "[Tab] Открыть SRV Arcade (37 игр)  ·  [L] RU/EN  ·  [T] Тема  ·  [Ctrl+C] Отмена",
            "[Tab] Open SRV Arcade (37 games)  ·  [L] RU/EN  ·  [T] Theme  ·  [Ctrl+C] Cancel",
        ),
        th.muted,
        Some(th.panel),
        false,
    );
}

/// STEP 4: Full-Screen Interactive Theme Picker with Live TrueColor SRV Desktop Window Mockup!
pub fn render_step4_themes(
    canvas: &mut PixelCanvas,
    th: &Theme,
    sel: usize,
    dl: &DlSummary,
    running_pids: &[u32],
    lang: Lang,
    t: f32,
) {
    draw_ambient_bg(canvas, th, t);
    let w = canvas.w;
    let h = canvas.h;
    canvas.fill_cell_rect(0, 0, w, 1, th.panel);
    let ver = if dl.version.is_empty() { "latest".into() } else { format!("v{}", dl.version) };
    let top_title = match lang {
        Lang::Ru => format!("✓ SRV {} УСТАНОВЛЕН · ВЫБОР ТЕМЫ DESKTOP", ver),
        Lang::En => format!("✓ SRV {} INSTALLED · DESKTOP THEME PICKER", ver),
    };
    canvas.put_text(2, 0, &top_title, th.good, Some(th.panel), true);

    let sub = if running_pids.is_empty() {
        match lang {
            Lang::Ru => format!(
                "✓ Загрузка завершена ({} MB за {:.1}с · SHA-256 OK). Выбери тему для запуска SRV Desktop:",
                fmt_mb(dl.tot_bytes),
                dl.elapsed_s
            ),
            Lang::En => format!(
                "✓ Download verified ({} MB in {:.1}s · SHA-256 OK). Choose a theme to launch SRV Desktop:",
                fmt_mb(dl.tot_bytes),
                dl.elapsed_s
            ),
        }
    } else {
        match lang {
            Lang::Ru => format!(
                "! Обнаружен запущенный старый SRV Desktop (PID {}). Выбери тему — закрою старое окно и запущу {}:",
                running_pids[0], ver
            ),
            Lang::En => format!(
                "! Running SRV Desktop detected (PID {}). Pick a theme to restart into {}:",
                running_pids[0], ver
            ),
        }
    };
    canvas.put_text_centered(
        2,
        w.saturating_sub(4),
        2,
        &sub,
        if running_pids.is_empty() { th.good } else { th.gold },
        None,
        true,
    );

    let list_h = DESKTOP_THEMES.len() * 3;
    let body_h = h.saturating_sub(6);
    let top = 4 + body_h.saturating_sub(list_h.max(22)) / 2;
    let split = w >= 112;
    let left_w = if split { (w * 42 / 100).clamp(50, 84) } else { w.saturating_sub(4) };
    let gap = 4usize;
    let rw = if split { (w * 42 / 100).clamp(44, 88) } else { 0 };
    let tot_w = if split { left_w + gap + rw } else { left_w };
    let lx0 = (w.saturating_sub(tot_w)) / 2;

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
        canvas.fill_rect_px((lx0 + 2) as i32, ((cy + 1) * 2) as i32, 4, 2, dt.accent);
        canvas.fill_rect_px((lx0 + 6) as i32, ((cy + 1) * 2) as i32, 3, 2, dt.bg);
        let label = if dt.key == "skip" {
            if !running_pids.is_empty() {
                tr(lang, "Оставить старое окно", "Keep current window")
            } else {
                tr(lang, dt.name, "Keep current theme")
            }
        } else {
            dt.name
        };
        canvas.put_text_clipped(lx0 + 11, cy + 1, 22, label, if act { th.text } else { th.muted }, Some(bg), act);
        if left_w > 38 {
            canvas.put_text_clipped(
                lx0 + 34,
                cy + 1,
                left_w.saturating_sub(36),
                dt.desc_lang(lang),
                th.muted,
                Some(bg),
                false,
            );
        }
    }

    if split {
        let dt = &DESKTOP_THEMES[sel.min(DESKTOP_THEMES.len() - 1)];
        let rx0 = lx0 + left_w + gap;
        let rh = list_h.min(h.saturating_sub(top + 2));
        if rw >= 36 && rh >= 14 {
            let preview_lbl = format!("{}: {}", tr(lang, "ПРЕВЬЮ", "PREVIEW"), dt.name);
            canvas.draw_panel(rx0, top, rw, rh, dt.bg, dt.accent, Some((&preview_lbl, dt.accent)), false);
            canvas.put_text(rx0 + 2, top + 1, "● ● ●   SRV Desktop · main.rs · Agent", dt.accent, Some(dt.sidebar), true);
            canvas.fill_cell_rect(rx0 + 1, top + 2, 16.min(rw / 3), rh - 4, dt.sidebar);
            let files = ["▾ srv/", "  ▸ arcade/", "  ▸ desktop/", "  ▸ installer/", "    main.rs", "    scene.rs"];
            for (fi, f) in files.iter().enumerate() {
                if top + 3 + fi < top + rh - 2 {
                    canvas.put_text_clipped(
                        rx0 + 2,
                        top + 3 + fi,
                        14,
                        f,
                        if fi == 4 { dt.accent } else { rgb(170, 174, 184) },
                        Some(dt.sidebar),
                        fi == 4,
                    );
                }
            }
            let ed_x = rx0 + 18;
            let ed_w = (rx0 + rw - 2).saturating_sub(ed_x);
            let code_lines = [
                "pub fn render_scene(&self, s: &mut AsciiScene) {",
                "    s.begin_frame(w, h, theme.bg);",
                "    self.draw_world_3d(s);",
                "    s.finalize();",
                "}",
                "",
                "❯ cargo build --release --locked",
                "  ✓ Finished in 1.8s (3D ASCII · 60 FPS)",
            ];
            for (ci, cl) in code_lines.iter().enumerate() {
                if top + 3 + ci < top + rh - 2 {
                    let col = if cl.starts_with('❯') {
                        dt.accent
                    } else if cl.contains('✓') {
                        th.good
                    } else {
                        dt.code
                    };
                    canvas.put_text_clipped(ed_x, top + 3 + ci, ed_w, cl, col, Some(dt.bg), ci == 0);
                }
            }
            canvas.fill_cell_rect(rx0 + 1, top + rh - 2, rw - 2, 1, dt.sidebar);
            canvas.put_text_clipped(
                rx0 + 2,
                top + rh - 2,
                rw - 4,
                "● Connected · GPU 60 FPS · SSH Ready",
                dt.accent,
                Some(dt.sidebar),
                false,
            );
        }
    }

    canvas.fill_cell_rect(0, h - 1, w, 1, th.panel);
    canvas.put_text_centered(
        0,
        w,
        h - 1,
        tr(
            lang,
            "[↑/↓] Выбрать тему  ·  [Enter / Space] Сохранить и запустить SRV Desktop  ·  [L] RU/EN  ·  [Esc] Пропустить",
            "[↑/↓] Select theme  ·  [Enter / Space] Save & launch SRV Desktop  ·  [L] RU/EN  ·  [Esc] Skip",
        ),
        th.muted,
        Some(th.panel),
        false,
    );
}

/// Builds a pixel-aligned final receipt card printed on normal screen (stays in terminal scrollback).
#[allow(clippy::too_many_arguments)]
pub fn build_receipt_lines(
    dl: &DlSummary,
    cli_ok: bool,
    desk_ok: bool,
    os_name: &str,
    chosen_theme: &str,
    restart_old: bool,
    launch_desk: bool,
    best_game: Option<(&str, i64)>,
    lang: Lang,
) -> Vec<String> {
    let ver = if dl.version.is_empty() { "latest".into() } else { format!("v{}", dl.version) };
    let avg_spd = if dl.elapsed_s > 0.05 {
        (dl.tot_bytes as f64 / dl.elapsed_s) / (1024.0 * 1024.0)
    } else {
        0.0
    };
    let title = format!(" ✓ SRV {} {} ", ver, tr(lang, "установлен", "installed"));
    let mut body: Vec<String> = Vec::new();
    body.push(format!(
        "◈ {:<8} {} · SHA-256 OK · {} ({:.1} MB/s · {:.1}{})",
        tr(lang, "Сборка", "Build"),
        ver,
        dl.host_label,
        avg_spd,
        dl.elapsed_s,
        tr(lang, "с", "s")
    ));
    if cli_ok {
        body.push(format!(
            "├─ CLI      ~/.local/bin/srv  ({})",
            tr(lang, "готов", "ready")
        ));
    }
    if desk_ok {
        body.push(format!(
            "├─ Desktop  ~/.local/bin/srv-desktop  ({})",
            tr(lang, "готов", "ready")
        ));
        if os_name == "linux" {
            body.push(tr(
                lang,
                "├─ Ярлыки   Меню приложений + Рабочий стол + иконки",
                "├─ Icons    Application menu + Desktop shortcut + icons",
            )
            .into());
        }
    }
    if !chosen_theme.is_empty() {
        body.push(format!(
            "├─ {:<8} {} · ~/.config/srv/desktop.json",
            tr(lang, "Тема", "Theme"),
            chosen_theme
        ));
    }
    if let Some((gtitle, gbest)) = best_game {
        body.push(format!(
            "├─ {:<8} {} · {}",
            tr(lang, "Рекорд", "Best"),
            gtitle,
            fmt_num(gbest)
        ));
    }
    if restart_old {
        body.push(format!(
            "╰─ {:<8} {} {}...",
            tr(lang, "Статус", "Status"),
            tr(lang, "Перезапускаю SRV Desktop", "Restarting SRV Desktop"),
            ver
        ));
    } else if launch_desk {
        body.push(format!(
            "╰─ {:<8} {} {}...",
            tr(lang, "Статус", "Status"),
            tr(lang, "Запускаю SRV Desktop", "Launching SRV Desktop"),
            ver
        ));
    } else {
        body.push(format!(
            "╰─ {:<8} srv-desktop (GUI) · srv (CLI / TUI) · srv update",
            tr(lang, "Запуск", "Launch")
        ));
    }

    let max_body = body.iter().map(|s| s.chars().count()).max().unwrap_or(56);
    let inner_w = max_body.max(title.chars().count() + 6).max(60) + 4;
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

/// Simple UTF-8 word-wrapper for clean RU/EN paragraphs.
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
