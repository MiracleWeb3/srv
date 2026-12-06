//! SRV Installer & 3D ASCII Arcade — Pure-Rust Native 60 FPS Entry Point.
//! Modes:
//! - Default (invoked by install.sh): Full interactive installer + background download + 37-game 3D ASCII Arcade
//! - `--arcade` / `--game <slug>`: Standalone 60 FPS 3D ASCII Arcade launcher (zero download needed!)
//! - `--lang ru|en`: Initial UI & game language (default: `ru`, live toggle with `[L]`)
//! - `--bench`: Automated stress + FPS + scaling benchmark across all 37 games × 3 resolutions
//! - `--screenshot <target> <w> <h> <out.ansi>`: Deterministic TrueColor ANSI frame dumper for visual QA!

mod downloader;
mod term;
mod wizard;

use crate::downloader::{
    current_username, detect_running_desktop_pids, home_dir, save_desktop_theme, spawn_download,
    spawn_manifest_probe, DownloadConfig, DownloadState, ProbeState,
};
use crate::term::{is_interrupted, Key, KeyEvent, Tty};
use crate::wizard::{
    browser_layout, build_receipt_lines, overlay_completion_toast, overlay_pause_modal,
    render_download_dashboard, render_game_browser, render_step1_wizard, render_step2_dialog,
    render_step4_themes, DESKTOP_THEMES, DlSummary,
};
use srv_arcade::{
    create_game, find_meta, project_scene_to_cells, render_scene_to_ansi, theme_index_by_key, tr,
    unpack, AsciiScene, EncodedCell, Game, HeldKeys, Lang, PixelCanvas, Rgb, Rng, RoninDiorama,
    Sfx, SfxKind, Theme, GAMES, THEMES,
};

/// Bridges both true hardware key-release terminals (Kitty CSI u / Win32 Console) and
/// legacy SSH/VT100 terminals into smooth simultaneous 8-way (including diagonal!) `HeldKeys`.
#[derive(Default)]
struct TtyHoldTracker {
    has_hw_release: bool,
    hw_held: HeldKeys,
    /// Orthogonal hold timers `[up, down, left, right]` for terminals without key-up events.
    decay: [f32; 4],
}

impl TtyHoldTracker {
    fn clear(&mut self) {
        self.hw_held.clear();
        self.decay = [0.0; 4];
    }

    fn on_event(&mut self, ev: KeyEvent) {
        if ev.released {
            self.has_hw_release = true;
            self.hw_held.set_key(ev.key, false);
            match ev.key {
                Key::Up => self.decay[0] = 0.0,
                Key::Down => self.decay[1] = 0.0,
                Key::Left => self.decay[2] = 0.0,
                Key::Right => self.decay[3] = 0.0,
                _ => {}
            }
            return;
        }
        if ev.from_csi {
            self.hw_held.set_key(ev.key, true);
            if self.has_hw_release {
                return;
            }
        }
        // Opposite axis cancels immediately; orthogonal axes combine cleanly into diagonals!
        const HOLD_SECS: f32 = 0.26;
        match ev.key {
            Key::Up => {
                self.decay[0] = HOLD_SECS;
                self.decay[1] = 0.0;
            }
            Key::Down => {
                self.decay[1] = HOLD_SECS;
                self.decay[0] = 0.0;
            }
            Key::Left => {
                self.decay[2] = HOLD_SECS;
                self.decay[3] = 0.0;
            }
            Key::Right => {
                self.decay[3] = HOLD_SECS;
                self.decay[2] = 0.0;
            }
            _ => {}
        }
    }

    fn tick(&mut self, dt: f32) {
        for t in &mut self.decay {
            *t = (*t - dt).max(0.0);
        }
    }

    fn held_keys(&self) -> HeldKeys {
        if self.has_hw_release {
            HeldKeys {
                up: self.hw_held.up || self.decay[0] > 0.0,
                down: self.hw_held.down || self.decay[1] > 0.0,
                left: self.hw_held.left || self.decay[2] > 0.0,
                right: self.hw_held.right || self.decay[3] > 0.0,
                ..self.hw_held
            }
        } else {
            HeldKeys {
                up: self.decay[0] > 0.0,
                down: self.decay[1] > 0.0,
                left: self.decay[2] > 0.0,
                right: self.decay[3] > 0.0,
                ..Default::default()
            }
        }
    }
}

fn should_suppress_game_repeat(slug: Option<&str>, key: Key) -> bool {
    let continuous_move = matches!(
        slug,
        Some(
            "katana-zero"
                | "vampire-shell"
                | "space-blaster"
                | "typerunner-kinetic"
                | "sigkill-rootkit"
        )
    ) && matches!(key, Key::Up | Key::Down | Key::Left | Key::Right);
    continuous_move
        || matches!(
            key,
            Key::Alt | Key::Dash | Key::Restart | Key::Theme | Key::Lang | Key::Mute | Key::Tab | Key::Esc
        )
}
use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

fn parse_lang_arg(args: &[String]) -> Lang {
    let mut i = 1usize;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--lang" {
            if let Some(v) = args.get(i + 1) {
                return Lang::from_str_lossy(v);
            }
        } else if let Some(v) = a.strip_prefix("--lang=") {
            return Lang::from_str_lossy(v);
        }
        i += 1;
    }
    Lang::Ru
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let lang = parse_lang_arg(&args);

    // Built-in automated 3D ASCII benchmark across all 37 games × 3 resolutions
    if args.iter().any(|a| a == "--bench") {
        run_benchmark(lang);
        return;
    }

    // Built-in deterministic TrueColor ANSI screenshot dumper for automated visual QA!
    if let Some(pos) = args.iter().position(|a| a == "--screenshot") {
        let target = args.get(pos + 1).map(|s| s.as_str()).unwrap_or("lobby");
        let w: usize = args.get(pos + 2).and_then(|s| s.parse().ok()).unwrap_or(180);
        let h: usize = args.get(pos + 3).and_then(|s| s.parse().ok()).unwrap_or(50);
        let out_path = args.get(pos + 4).map(|s| s.as_str()).unwrap_or("/tmp/srv-shot.ansi");
        let started = args.iter().any(|a| a == "--started");
        dump_screenshot(target, w, h, out_path, started, lang);
        return;
    }

    let arcade_only = args.iter().any(|a| a == "--arcade");
    let direct_game = args
        .iter()
        .position(|a| a == "--game")
        .and_then(|p| args.get(p + 1))
        .cloned();

    let mut install_mode = std::env::var("SRV_INSTALL_MODE").unwrap_or_else(|_| "ask".into());
    for a in &args[1..] {
        match a.as_str() {
            "--desktop" => install_mode = "both".into(),
            "--desktop-only" => install_mode = "desktop".into(),
            "--cli-only" | "--no-desktop" => install_mode = "cli".into(),
            _ => {}
        }
    }

    if arcade_only || direct_game.is_some() {
        run_standalone_arcade(direct_game.as_deref(), lang);
        return;
    }

    run_full_installer(&install_mode, lang);
}

fn spawn_arcade_game(slug: &str, cols: usize, rows: usize, lang: Lang) -> (Box<dyn Game>, usize) {
    let m = find_meta(slug);
    let theme_idx = theme_index_by_key(m.default_theme);
    let mut g = create_game(slug, cols, rows);
    g.set_theme(THEMES[theme_idx]);
    g.set_lang(lang);
    (g, theme_idx)
}

fn stamp_cells_text(
    cells: &mut [EncodedCell],
    row_off: usize,
    cols: usize,
    start_col: usize,
    text: &str,
    fg: Rgb,
    bg: Rgb,
    bold: bool,
) {
    let mut c = start_col;
    for ch in text.chars() {
        if c >= cols {
            break;
        }
        cells[row_off + c] = EncodedCell { ch, fg, bg, bold };
        c += 1;
    }
}

fn blit_canvas_rect_into_cells(
    canvas: &mut PixelCanvas,
    dst: &mut [EncodedCell],
    dst_cols: usize,
    dst_rows: usize,
    rect: (usize, usize, usize, usize),
) {
    let (x0, y0, rw, rh) = rect;
    let (sw, sh) = (canvas.w, canvas.h);
    let src = canvas.encode_cells(true);
    let r_end = (y0 + rh).min(dst_rows).min(sh);
    let c_end = (x0 + rw).min(dst_cols).min(sw);
    for r in y0..r_end {
        let s_off = r * sw;
        let d_off = r * dst_cols;
        for c in x0..c_end {
            dst[d_off + c] = src[s_off + c];
        }
    }
}

fn encode_cells_to_ansi(cells: &[EncodedCell], cols: usize, rows: usize) -> String {
    let cols = cols.max(1);
    let rows = rows.max(1);
    let mut out = String::with_capacity(cols * rows * 18);
    for r in 0..rows {
        let mut cur_fg = u32::MAX;
        let mut cur_bg = u32::MAX;
        let mut cur_bold = false;
        let row_off = r * cols;
        for c in 0..cols {
            let cell = cells[row_off + c];
            if cell.ch == '\0' {
                continue;
            }
            if cur_bold && !cell.bold {
                out.push_str("\x1b[22m");
                cur_bold = false;
            }
            let need_bold = !cur_bold && cell.bold && cell.ch != ' ';
            let need_fg = cell.ch != ' ' && (cell.fg != cur_fg || need_bold);
            let need_bg = cell.bg != cur_bg;
            if need_bold || need_fg || need_bg {
                out.push_str("\x1b[");
                let mut first = true;
                if need_bold {
                    out.push('1');
                    cur_bold = true;
                    first = false;
                }
                if need_fg {
                    if !first {
                        out.push(';');
                    }
                    let (fr, fg, fb) = unpack(cell.fg);
                    let _ = write!(out, "38;2;{};{};{}", fr, fg, fb);
                    cur_fg = cell.fg;
                    first = false;
                }
                if need_bg {
                    if !first {
                        out.push(';');
                    }
                    let (br, bg, bb) = unpack(cell.bg);
                    let _ = write!(out, "48;2;{};{};{}", br, bg, bb);
                    cur_bg = cell.bg;
                }
                out.push('m');
            }
            out.push(cell.ch);
        }
        out.push_str("\x1b[0m");
        if r + 1 < rows {
            out.push('\n');
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn render_active_game_cells(
    scene: &mut AsciiScene,
    cells: &mut Vec<EncodedCell>,
    cols: usize,
    rows: usize,
    game: &dyn Game,
    th: &Theme,
    dl: &DlSummary,
    sfx_on: bool,
    lang: Lang,
    t: f32,
    standalone: bool,
) {
    let cols = cols.max(1);
    let rows = rows.max(1);
    let game_rows = if rows >= 2 { rows - 1 } else { 1 };
    scene.begin_frame(cols as f32 * 9.0, game_rows as f32 * 18.0, th.bg);
    scene.tty_grid = Some((cols, game_rows));
    game.render_scene(scene);
    scene.finalize();
    project_scene_to_cells(scene, cols, game_rows, cells);

    if rows >= 2 {
        cells.resize(
            cols * rows,
            EncodedCell {
                ch: ' ',
                fg: th.muted,
                bg: th.panel,
                bold: false,
            },
        );
        let row_off = (rows - 1) * cols;
        if standalone {
            let l = format!(
                " ◈ SRV ARCADE · {} · {}: {} ",
                game.title(),
                tr(lang, "Рекорд", "Best"),
                game.best()
            );
            let r = format!(
                " [Tab] {} · [L] {} · [+/-] {} · [T] {} · [M] {} · [Esc] {} ",
                tr(lang, "Каталог", "Catalog"),
                lang.label(),
                tr(lang, "Зум", "Zoom"),
                tr(lang, "Тема", "Theme"),
                if sfx_on { tr(lang, "Звук", "SFX") } else { tr(lang, "Тихо", "Mute") },
                tr(lang, "Пауза", "Pause"),
            );
            stamp_cells_text(cells, row_off, cols, 0, &l, th.accent, th.panel, true);
            let rx = cols.saturating_sub(r.chars().count());
            stamp_cells_text(cells, row_off, cols, rx, &r, th.muted, th.panel, false);
        } else if dl.done && dl.fatal.is_empty() {
            let pill = format!(" {} ", dl.compact_pill_lang(t, lang));
            stamp_cells_text(cells, row_off, cols, 1, &pill, th.bg, th.good, true);
            let r = tr(
                lang,
                " [F2] Установить SRV · [Tab] Игры · [L] RU/EN · [Esc] Пауза ",
                " [F2] Install SRV · [Tab] Games · [L] RU/EN · [Esc] Pause ",
            );
            let rx = cols.saturating_sub(r.chars().count());
            stamp_cells_text(cells, row_off, cols, rx, r, th.gold, th.panel, true);
        } else {
            let pill = dl.compact_pill_lang(t, lang);
            stamp_cells_text(cells, row_off, cols, 1, &pill, th.accent2, th.panel, true);
            let r = tr(
                lang,
                " [Tab] Игры (37) · [L] RU/EN · [T] Тема · [Esc] Пауза ",
                " [Tab] Games (37) · [L] RU/EN · [T] Theme · [Esc] Pause ",
            );
            let rx = cols.saturating_sub(r.chars().count());
            stamp_cells_text(cells, row_off, cols, rx, r, th.muted, th.panel, false);
        }
    }
}

fn run_standalone_arcade(initial_slug: Option<&str>, mut lang: Lang) {
    let mut tty = match Tty::open() {
        Some(t) => t,
        None => {
            eprintln!("srv-installer: TTY required for interactive Arcade.");
            std::process::exit(1);
        }
    };
    let mut sfx = Sfx::new(true);
    let mut canvas = PixelCanvas::new(tty.cols, tty.rows);
    let mut scene = AsciiScene::new();
    let mut cells: Vec<EncodedCell> = Vec::with_capacity(tty.cols * tty.rows);
    let mut ronin = RoninDiorama::new();
    let mut theme_idx = 0usize; // THEMES[0] = RONIN INK
    let mut cat_idx = 0usize;
    let mut sel = 0usize;
    let mut scroll_row = 0usize;
    let mut active_slug: Option<String> = initial_slug.map(|s| s.to_string());
    let mut game: Option<Box<dyn Game>> = initial_slug.map(|slug| {
        let (g, ti) = spawn_arcade_game(slug, tty.cols, tty.rows, lang);
        theme_idx = ti;
        g
    });
    let mut browser_open = game.is_none();
    let mut pause_open = false;
    let mut pause_sel = 0usize;
    let mut rng = Rng::from_time();
    let mut hold_tracker = TtyHoldTracker::default();

    let dl_mock = DlSummary {
        started: true,
        done: true,
        fatal: String::new(),
        version: env!("CARGO_PKG_VERSION").into(),
        host_label: "SRV Arcade".into(),
        streams: 0,
        cur_bytes: 0,
        tot_bytes: 0,
        speed_bps: 0.0,
        elapsed_s: 0.0,
        item_rows: Vec::new(),
    };

    let t0_all = Instant::now();
    let mut last_t = t0_all;
    let frame_dur = Duration::from_micros(16_667);

    while !is_interrupted() {
        let now = Instant::now();
        let dt = now.duration_since(last_t).as_secs_f32().min(0.05);
        last_t = now;
        let elapsed = now.duration_since(t0_all).as_secs_f32();

        if tty.refresh_size() {
            canvas.resize(tty.cols, tty.rows);
            if let Some(ref mut g) = game {
                g.resize(tty.cols, tty.rows);
            }
        }

        hold_tracker.tick(dt);
        let events = tty.poll_events(Duration::ZERO);
        for ev in events {
            if !browser_open && !pause_open {
                hold_tracker.on_event(ev);
                if let Some(ref mut g) = game {
                    g.set_held_keys(hold_tracker.held_keys());
                }
            }
            if ev.released {
                continue;
            }
            let k = ev.key;
            if ev.repeat {
                if browser_open || pause_open {
                    if !matches!(k, Key::Up | Key::Down | Key::Left | Key::Right | Key::PgUp | Key::PgDn) {
                        continue;
                    }
                } else if should_suppress_game_repeat(active_slug.as_deref(), k) {
                    continue;
                }
            }
            if k == Key::Mute {
                sfx.enabled = !sfx.enabled;
                continue;
            }
            if k == Key::Lang {
                lang = lang.toggle();
                if let Some(ref mut g) = game {
                    g.set_lang(lang);
                }
                sfx.play(SfxKind::Select);
                continue;
            }
            if k == Key::Theme && !browser_open {
                theme_idx = (theme_idx + 1) % THEMES.len();
                if let Some(ref mut g) = game {
                    g.set_theme(THEMES[theme_idx]);
                }
                sfx.play(SfxKind::Select);
                continue;
            }
            if browser_open {
                let (filtered, gcols) = browser_layout(tty.cols, cat_idx);
                let tot = filtered.len().max(1);
                match k {
                    Key::Up => { sel = sel.saturating_sub(gcols); sfx.play(SfxKind::Select); }
                    Key::Down => { sel = (sel + gcols).min(tot - 1); sfx.play(SfxKind::Select); }
                    Key::Left => { sel = sel.saturating_sub(1); sfx.play(SfxKind::Select); }
                    Key::Right => { sel = (sel + 1).min(tot - 1); sfx.play(SfxKind::Select); }
                    Key::PgUp => { sel = sel.saturating_sub(gcols * 4); sfx.play(SfxKind::Select); }
                    Key::PgDn => { sel = (sel + gcols * 4).min(tot - 1); sfx.play(SfxKind::Select); }
                    Key::ZoomIn => { ronin.adjust_zoom(0.18); sfx.play(SfxKind::Select); }
                    Key::ZoomOut => { ronin.adjust_zoom(-0.18); sfx.play(SfxKind::Select); }
                    Key::Digit(d) if (1..=6).contains(&d) => {
                        cat_idx = (d - 1) as usize;
                        sel = 0;
                        scroll_row = 0;
                        sfx.play(SfxKind::Select);
                    }
                    Key::Theme => { theme_idx = (theme_idx + 1) % THEMES.len(); sfx.play(SfxKind::Select); }
                    Key::Restart => {
                        let pick = &GAMES[rng.range_usize(0, GAMES.len())];
                        let (g, ti) = spawn_arcade_game(pick.slug, tty.cols, tty.rows, lang);
                        theme_idx = ti;
                        active_slug = Some(pick.slug.to_string());
                        game = Some(g);
                        hold_tracker.clear();
                        browser_open = false;
                        sfx.play(SfxKind::Confirm);
                    }
                    Key::Enter | Key::Space => {
                        let pick = filtered[sel.min(tot - 1)];
                        let (g, ti) = spawn_arcade_game(pick.slug, tty.cols, tty.rows, lang);
                        theme_idx = ti;
                        active_slug = Some(pick.slug.to_string());
                        game = Some(g);
                        hold_tracker.clear();
                        browser_open = false;
                        sfx.play(SfxKind::Confirm);
                    }
                    Key::Esc | Key::Tab => {
                        if game.is_some() {
                            browser_open = false;
                        } else {
                            return;
                        }
                    }
                    Key::Quit => return,
                    _ => {}
                }
            } else if pause_open {
                match k {
                    Key::Up => { pause_sel = (pause_sel + 3) % 4; sfx.play(SfxKind::Select); }
                    Key::Down => { pause_sel = (pause_sel + 1) % 4; sfx.play(SfxKind::Select); }
                    Key::Esc => { pause_open = false; sfx.play(SfxKind::Select); }
                    Key::Tab | Key::Games => { pause_open = false; browser_open = true; sfx.play(SfxKind::Select); }
                    Key::Enter | Key::Space => {
                        sfx.play(SfxKind::Confirm);
                        match pause_sel {
                            0 => pause_open = false,
                            1 => { pause_open = false; browser_open = true; }
                            2 => {
                                theme_idx = (theme_idx + 1) % THEMES.len();
                                if let Some(ref mut g) = game { g.set_theme(THEMES[theme_idx]); }
                            }
                            _ => return,
                        }
                    }
                    Key::Quit => return,
                    _ => {}
                }
            } else {
                match k {
                    Key::Tab | Key::Games => { browser_open = true; hold_tracker.clear(); sfx.play(SfxKind::Select); }
                    Key::Esc => { pause_open = true; pause_sel = 0; hold_tracker.clear(); sfx.play(SfxKind::Select); }
                    Key::Finish => return,
                    other => {
                        if let Some(ref mut g) = game {
                            g.on_key(other, &mut sfx);
                        }
                    }
                }
            }
        }

        if browser_open {
            ronin.step(dt);
            let (_, nsel, nscr, _) = render_game_browser(
                &mut canvas,
                &THEMES[theme_idx],
                &ronin,
                &mut scene,
                &mut cells,
                cat_idx,
                sel,
                scroll_row,
                active_slug.as_deref(),
                &dl_mock,
                sfx.enabled,
                lang,
                elapsed,
            );
            sel = nsel;
            scroll_row = nscr;
            let (w, h) = (canvas.w, canvas.h);
            tty.flush_canvas(w, h, canvas.encode_cells(true));
        } else if let Some(ref mut g) = game {
            if !pause_open {
                g.set_held_keys(hold_tracker.held_keys());
                g.step(dt, &mut sfx);
            }
            let (cols, rows) = (tty.cols, tty.rows);
            render_active_game_cells(
                &mut scene,
                &mut cells,
                cols,
                rows,
                g.as_ref(),
                &THEMES[theme_idx],
                &dl_mock,
                sfx.enabled,
                lang,
                elapsed,
                true,
            );
            if pause_open {
                let rect = overlay_pause_modal(&mut canvas, &THEMES[theme_idx], pause_sel, true, lang);
                blit_canvas_rect_into_cells(&mut canvas, &mut cells, cols, rows, rect);
            }
            tty.flush_canvas(cols, rows, &cells);
        }

        let spent = now.elapsed();
        if spent < frame_dur {
            std::thread::sleep(frame_dur - spent);
        }
    }
}

fn snapshot_dl(dl: &Arc<Mutex<DownloadState>>, speed_ewma: &mut f64, last_bytes: &mut u64, last_t: &mut Instant) -> DlSummary {
    let s = dl.lock().unwrap();
    let mut cur_b = 0u64;
    let mut tot_b = 0u64;
    let mut rows = Vec::with_capacity(s.items.len());
    for it in &s.items {
        let c = it.current_bytes();
        let t = it.total.load(Ordering::Relaxed);
        cur_b += c;
        tot_b += t;
        rows.push((
            it.label.to_string(),
            c,
            t,
            it.verified.load(Ordering::Relaxed),
            it.failed.load(Ordering::Relaxed),
            it.status.lock().unwrap().clone(),
        ));
    }
    let now = Instant::now();
    if !s.done && now.duration_since(*last_t) >= Duration::from_millis(160) {
        let dt = now.duration_since(*last_t).as_secs_f64();
        let inst = cur_b.saturating_sub(*last_bytes) as f64 / dt.max(0.01);
        *speed_ewma = if *speed_ewma == 0.0 { inst } else { 0.35 * inst + 0.65 * *speed_ewma };
        *last_bytes = cur_b;
        *last_t = now;
    }
    let elapsed_s = match (s.started_at, s.done_at) {
        (Some(st), Some(dn)) => dn.duration_since(st).as_secs_f64().max(0.1),
        (Some(st), None) => st.elapsed().as_secs_f64(),
        _ => 0.0,
    };
    DlSummary {
        started: s.started,
        done: s.done,
        fatal: s.fatal.clone(),
        version: s.version.clone(),
        host_label: s.host_label.clone(),
        streams: s.streams,
        cur_bytes: cur_b,
        tot_bytes: tot_b,
        speed_bps: *speed_ewma,
        elapsed_s,
        item_rows: rows,
    }
}

fn run_full_installer(install_mode: &str, mut lang: Lang) {
    let primary = std::env::var("SRV_PRIMARY")
        .unwrap_or_else(|_| "https://github.com/MiracleWeb3/srv/releases/latest/download".into());
    let fallback = std::env::var("SRV_FALLBACK")
        .unwrap_or_else(|_| "https://get.95.133.236.222.sslip.io".into());
    let explicit = std::env::var("SRV_EXPLICIT").map(|v| !v.is_empty()).unwrap_or(false);
    let bin_dir = PathBuf::from(std::env::var("SRV_BIN").unwrap_or_else(|_| {
        if cfg!(windows) {
            std::env::var_os("LOCALAPPDATA")
                .map(|p| PathBuf::from(p).join("SRV"))
                .unwrap_or_else(|| home_dir().join("SRV"))
                .to_string_lossy()
                .into()
        } else {
            home_dir().join(".local/bin").to_string_lossy().into()
        }
    }));
    let cli_asset = std::env::var("SRV_CLI_ASSET").unwrap_or_else(|_| {
        if cfg!(windows) {
            "srv-windows-amd64.exe".into()
        } else {
            "srv-linux-amd64".into()
        }
    });
    let desktop_asset = std::env::var("SRV_DESKTOP_ASSET").unwrap_or_else(|_| {
        if cfg!(windows) {
            "srv-desktop-windows-amd64.exe".into()
        } else {
            String::new()
        }
    });
    let os_name = std::env::var("SRV_OS").unwrap_or_else(|_| {
        if cfg!(windows) {
            "windows".into()
        } else {
            "linux".into()
        }
    });
    let icon_png = PathBuf::from(
        std::env::var("SRV_ICON_PNG")
            .unwrap_or_else(|_| home_dir().join(".local/share/icons/hicolor/512x512/apps/srv-desktop.png").to_string_lossy().into()),
    );
    let icon_svg = PathBuf::from(
        std::env::var("SRV_ICON_SVG")
            .unwrap_or_else(|_| home_dir().join(".local/share/icons/hicolor/scalable/apps/srv-desktop.svg").to_string_lossy().into()),
    );
    let state_file = std::env::var("SRV_STATE_FILE").ok();

    let cfg = DownloadConfig {
        primary: primary.trim_end_matches('/').to_string(),
        fallback: fallback.trim_end_matches('/').to_string(),
        explicit,
        bin_dir,
        cli_asset: cli_asset.clone(),
        desktop_asset: desktop_asset.clone(),
        os_name: os_name.clone(),
        icon_png,
        icon_svg,
    };

    let probe = Arc::new((
        Mutex::new(ProbeState { done: false, primary: None, alt: None }),
        Condvar::new(),
    ));
    spawn_manifest_probe(cfg.clone(), probe.clone());

    let dl = Arc::new(Mutex::new(DownloadState::new(&cfg.primary)));
    let cancel = Arc::new(AtomicBool::new(false));

    let mut tty = match Tty::open() {
        Some(t) => t,
        None => {
            let want_cli = matches!(install_mode, "both" | "cli" | "ask");
            let want_desktop = !desktop_asset.is_empty() && matches!(install_mode, "both" | "desktop" | "ask");
            spawn_download(cfg, want_cli, want_desktop, probe, dl.clone(), cancel);
            loop {
                std::thread::sleep(Duration::from_millis(120));
                if dl.lock().unwrap().done {
                    break;
                }
            }
            let s = dl.lock().unwrap();
            if !s.fatal.is_empty() {
                eprintln!("{}", s.fatal);
                std::process::exit(1);
            }
            write_state_file(state_file.as_deref(), &s, false, false, &[], "", false);
            return;
        }
    };

    let mut sfx = Sfx::new(true);
    let mut canvas = PixelCanvas::new(tty.cols, tty.rows);
    let mut scene = AsciiScene::new();
    let mut cells: Vec<EncodedCell> = Vec::with_capacity(tty.cols * tty.rows);
    let mut ronin = RoninDiorama::new();
    let mut theme_idx = 0usize; // THEMES[0] = RONIN INK
    let username = current_username();
    let t0_all = Instant::now();
    let frame_dur = Duration::from_micros(16_667);

    // --- STEP 1: Interactive Install Mode Cards with live 3D ASCII Ronin backdrop ---
    let mut want_cli = matches!(install_mode, "both" | "cli" | "ask");
    let mut want_desktop = !desktop_asset.is_empty() && matches!(install_mode, "both" | "desktop" | "ask");
    if install_mode == "ask" && !desktop_asset.is_empty() {
        let mut pick = 0usize;
        let mut last_s1 = Instant::now();
        while !is_interrupted() {
            let now = Instant::now();
            let dt = now.duration_since(last_s1).as_secs_f32().min(0.05);
            last_s1 = now;
            if tty.refresh_size() {
                canvas.resize(tty.cols, tty.rows);
            }
            ronin.step(dt);
            let pinfo = {
                let st = probe.0.lock().unwrap();
                st.primary.as_ref().map(|p| {
                    let cs = p.assets.get(&cli_asset).map(|a| a.size).unwrap_or(0);
                    let ds = p.assets.get(&desktop_asset).map(|a| a.size).unwrap_or(0);
                    (p.version.clone(), p.label.clone(), p.latency_ms, cs, ds)
                })
            };
            let pref = pinfo
                .as_ref()
                .map(|(v, l, lat, cs, ds)| (v.as_str(), l.as_str(), *lat, *cs, *ds));
            render_step1_wizard(
                &mut canvas,
                &THEMES[theme_idx],
                &ronin,
                &mut scene,
                &mut cells,
                &username,
                pick,
                pref,
                sfx.enabled,
                lang,
            );
            let (cw, ch) = (canvas.w, canvas.h);
            tty.flush_canvas(cw, ch, canvas.encode_cells(true));

            let mut confirmed = false;
            for k in tty.poll_keys(Duration::from_millis(16)) {
                match k {
                    Key::Left | Key::Up => { pick = (pick + 2) % 3; sfx.play(SfxKind::Select); }
                    Key::Right | Key::Down => { pick = (pick + 1) % 3; sfx.play(SfxKind::Select); }
                    Key::Digit(1) => { pick = 0; sfx.play(SfxKind::Select); }
                    Key::Digit(2) => { pick = 1; sfx.play(SfxKind::Select); }
                    Key::Digit(3) => { pick = 2; sfx.play(SfxKind::Select); }
                    Key::Lang => { lang = lang.toggle(); sfx.play(SfxKind::Select); }
                    Key::ZoomIn => { ronin.adjust_zoom(0.18); }
                    Key::ZoomOut => { ronin.adjust_zoom(-0.18); }
                    Key::Theme => { theme_idx = (theme_idx + 1) % THEMES.len(); sfx.play(SfxKind::Select); }
                    Key::Mute => { sfx.enabled = !sfx.enabled; }
                    Key::Enter | Key::Space => { sfx.play(SfxKind::Confirm); confirmed = true; break; }
                    Key::Esc => { cancel.store(true, Ordering::Relaxed); drop(tty); std::process::exit(130); }
                    _ => {}
                }
            }
            if confirmed {
                match pick {
                    0 => { want_cli = true; want_desktop = true; }
                    1 => { want_cli = false; want_desktop = true; }
                    _ => { want_cli = true; want_desktop = false; }
                }
                break;
            }
        }
    }
    if is_interrupted() {
        cancel.store(true, Ordering::Relaxed);
        drop(tty);
        std::process::exit(130);
    }

    // --- IMMEDIATELY START BACKGROUND DOWNLOAD RIGHT AFTER STEP 1! ---
    spawn_download(cfg, want_cli, want_desktop, probe, dl.clone(), cancel.clone());

    let mut speed_ewma = 0.0f64;
    let mut last_bytes = 0u64;
    let mut last_spd_t = Instant::now();
    let mut notified_done = false;
    let mut toast_started_at: Option<Instant> = None;

    // --- STEP 2: Interactive Transition Dialog ---
    let mut dialog_sel = 0usize;
    let mut enter_mode = 0usize;
    while !is_interrupted() {
        let now = Instant::now();
        if tty.refresh_size() {
            canvas.resize(tty.cols, tty.rows);
        }
        let dls = snapshot_dl(&dl, &mut speed_ewma, &mut last_bytes, &mut last_spd_t);
        if dls.done && !dls.fatal.is_empty() {
            break;
        }
        if dls.done && !notified_done {
            notified_done = true;
            toast_started_at = Some(now);
            sfx.play(SfxKind::DownloadDone);
            tty.notify_desktop(
                tr(lang, "SRV загружен!", "SRV downloaded!"),
                tr(
                    lang,
                    "Загрузка завершена (SHA-256 OK) — можно устанавливать!",
                    "Download verified (SHA-256 OK) — ready to install!",
                ),
            );
        }
        render_step2_dialog(&mut canvas, &THEMES[theme_idx], dialog_sel, &dls, lang, now.duration_since(t0_all).as_secs_f32());
        if let Some(ts) = toast_started_at {
            overlay_completion_toast(&mut canvas, &THEMES[theme_idx], &dls, lang, ts.elapsed().as_secs_f32());
        }
        let (cw, ch) = (canvas.w, canvas.h);
        tty.flush_canvas(cw, ch, canvas.encode_cells(true));

        let mut chosen = false;
        for k in tty.poll_keys(Duration::from_millis(16)) {
            match k {
                Key::Up => { dialog_sel = (dialog_sel + 2) % 3; sfx.play(SfxKind::Select); }
                Key::Down => { dialog_sel = (dialog_sel + 1) % 3; sfx.play(SfxKind::Select); }
                Key::Digit(1) => { dialog_sel = 0; sfx.play(SfxKind::Select); }
                Key::Digit(2) => { dialog_sel = 1; sfx.play(SfxKind::Select); }
                Key::Digit(3) => { dialog_sel = 2; sfx.play(SfxKind::Select); }
                Key::Lang => { lang = lang.toggle(); sfx.play(SfxKind::Select); }
                Key::Tab | Key::Games => { sfx.play(SfxKind::Confirm); enter_mode = 0; chosen = true; break; }
                Key::Theme => { theme_idx = (theme_idx + 1) % THEMES.len(); sfx.play(SfxKind::Select); }
                Key::Mute => { sfx.enabled = !sfx.enabled; }
                Key::Finish if dls.done => { enter_mode = 3; chosen = true; break; }
                Key::Enter | Key::Space => { sfx.play(SfxKind::Confirm); enter_mode = dialog_sel; chosen = true; break; }
                Key::Esc => { enter_mode = 2; chosen = true; break; }
                _ => {}
            }
        }
        if chosen {
            break;
        }
    }

    // --- STEP 3: Full-Screen 3D ASCII Game Browser / Active 60 FPS Game / Download Dashboard ---
    let mut rng = Rng::from_time();
    let mut cat_idx = 0usize;
    let mut sel = 0usize;
    let mut scroll_row = 0usize;
    let mut active_slug: Option<String> = None;
    let mut game: Option<Box<dyn Game>> = None;
    let mut browser_open = enter_mode == 0;
    let mut show_dashboard = enter_mode == 2;
    let mut pause_open = false;
    let mut pause_sel = 0usize;
    let mut finish_requested = enter_mode == 3;
    let mut best_played: Option<(String, i64)> = None;
    let mut hold_tracker = TtyHoldTracker::default();

    if enter_mode == 1 {
        let pick = &GAMES[rng.range_usize(0, GAMES.len())];
        let (g, ti) = spawn_arcade_game(pick.slug, tty.cols, tty.rows, lang);
        theme_idx = ti;
        active_slug = Some(pick.slug.to_string());
        game = Some(g);
    }

    let mut last_t = Instant::now();
    while !is_interrupted() && !finish_requested {
        let now = Instant::now();
        let dt = now.duration_since(last_t).as_secs_f32().min(0.05);
        last_t = now;
        let elapsed = now.duration_since(t0_all).as_secs_f32();

        if tty.refresh_size() {
            canvas.resize(tty.cols, tty.rows);
            if let Some(ref mut g) = game {
                g.resize(tty.cols, tty.rows);
            }
        }

        let dls = snapshot_dl(&dl, &mut speed_ewma, &mut last_bytes, &mut last_spd_t);
        if dls.done && !dls.fatal.is_empty() {
            break;
        }
        if dls.done && !notified_done {
            notified_done = true;
            toast_started_at = Some(now);
            sfx.play(SfxKind::DownloadDone);
            tty.notify_desktop(
                tr(lang, "SRV загружен!", "SRV downloaded!"),
                tr(
                    lang,
                    "Загрузка завершена (SHA-256 OK) — нажми F2 в терминале!",
                    "Download verified (SHA-256 OK) — press F2 in terminal!",
                ),
            );
        }
        if dls.done && show_dashboard && !browser_open {
            break;
        }

        hold_tracker.tick(dt);
        for ev in tty.poll_events(Duration::ZERO) {
            if !browser_open && !show_dashboard && !pause_open {
                hold_tracker.on_event(ev);
                if let Some(ref mut g) = game {
                    g.set_held_keys(hold_tracker.held_keys());
                }
            }
            if ev.released {
                continue;
            }
            let k = ev.key;
            if ev.repeat {
                if browser_open || pause_open || show_dashboard {
                    if !matches!(k, Key::Up | Key::Down | Key::Left | Key::Right | Key::PgUp | Key::PgDn) {
                        continue;
                    }
                } else if should_suppress_game_repeat(active_slug.as_deref(), k) {
                    continue;
                }
            }
            if k == Key::Mute {
                sfx.enabled = !sfx.enabled;
                continue;
            }
            if k == Key::Lang {
                lang = lang.toggle();
                if let Some(ref mut g) = game {
                    g.set_lang(lang);
                }
                sfx.play(SfxKind::Select);
                continue;
            }
            if k == Key::Finish && dls.done {
                finish_requested = true;
                break;
            }
            if browser_open {
                let (filtered, gcols) = browser_layout(tty.cols, cat_idx);
                let tot = filtered.len().max(1);
                match k {
                    Key::Up => { sel = sel.saturating_sub(gcols); sfx.play(SfxKind::Select); }
                    Key::Down => { sel = (sel + gcols).min(tot - 1); sfx.play(SfxKind::Select); }
                    Key::Left => { sel = sel.saturating_sub(1); sfx.play(SfxKind::Select); }
                    Key::Right => { sel = (sel + 1).min(tot - 1); sfx.play(SfxKind::Select); }
                    Key::PgUp => { sel = sel.saturating_sub(gcols * 4); sfx.play(SfxKind::Select); }
                    Key::PgDn => { sel = (sel + gcols * 4).min(tot - 1); sfx.play(SfxKind::Select); }
                    Key::ZoomIn => { ronin.adjust_zoom(0.18); sfx.play(SfxKind::Select); }
                    Key::ZoomOut => { ronin.adjust_zoom(-0.18); sfx.play(SfxKind::Select); }
                    Key::Digit(d) if (1..=6).contains(&d) => {
                        cat_idx = (d - 1) as usize;
                        sel = 0;
                        scroll_row = 0;
                        sfx.play(SfxKind::Select);
                    }
                    Key::Theme => { theme_idx = (theme_idx + 1) % THEMES.len(); sfx.play(SfxKind::Select); }
                    Key::Restart => {
                        let pick = &GAMES[rng.range_usize(0, GAMES.len())];
                        let (g, ti) = spawn_arcade_game(pick.slug, tty.cols, tty.rows, lang);
                        theme_idx = ti;
                        active_slug = Some(pick.slug.to_string());
                        game = Some(g);
                        hold_tracker.clear();
                        browser_open = false;
                        show_dashboard = false;
                        sfx.play(SfxKind::Confirm);
                    }
                    Key::Enter | Key::Space => {
                        let pick = filtered[sel.min(tot - 1)];
                        let (g, ti) = spawn_arcade_game(pick.slug, tty.cols, tty.rows, lang);
                        theme_idx = ti;
                        active_slug = Some(pick.slug.to_string());
                        game = Some(g);
                        hold_tracker.clear();
                        browser_open = false;
                        show_dashboard = false;
                        sfx.play(SfxKind::Confirm);
                    }
                    Key::Esc | Key::Tab => {
                        browser_open = false;
                        if game.is_none() {
                            show_dashboard = true;
                        }
                        sfx.play(SfxKind::Select);
                    }
                    _ => {}
                }
            } else if show_dashboard {
                match k {
                    Key::Tab | Key::Games => { browser_open = true; show_dashboard = false; sfx.play(SfxKind::Select); }
                    Key::Theme => { theme_idx = (theme_idx + 1) % THEMES.len(); sfx.play(SfxKind::Select); }
                    Key::Esc | Key::Enter | Key::Space if dls.done => { finish_requested = true; }
                    _ => {}
                }
            } else if pause_open {
                match k {
                    Key::Up => { pause_sel = (pause_sel + 3) % 4; sfx.play(SfxKind::Select); }
                    Key::Down => { pause_sel = (pause_sel + 1) % 4; sfx.play(SfxKind::Select); }
                    Key::Esc => { pause_open = false; sfx.play(SfxKind::Select); }
                    Key::Tab | Key::Games => { pause_open = false; browser_open = true; sfx.play(SfxKind::Select); }
                    Key::Enter | Key::Space => {
                        sfx.play(SfxKind::Confirm);
                        match pause_sel {
                            0 => pause_open = false,
                            1 => { pause_open = false; browser_open = true; }
                            2 => {
                                theme_idx = (theme_idx + 1) % THEMES.len();
                                if let Some(ref mut g) = game { g.set_theme(THEMES[theme_idx]); }
                            }
                            _ => {
                                if dls.done {
                                    finish_requested = true;
                                } else {
                                    pause_open = false;
                                    show_dashboard = true;
                                }
                            }
                        }
                    }
                    Key::Quit if dls.done => { finish_requested = true; }
                    _ => {}
                }
            } else {
                match k {
                    Key::Tab | Key::Games => { browser_open = true; hold_tracker.clear(); sfx.play(SfxKind::Select); }
                    Key::Theme => {
                        theme_idx = (theme_idx + 1) % THEMES.len();
                        if let Some(ref mut g) = game { g.set_theme(THEMES[theme_idx]); }
                        sfx.play(SfxKind::Select);
                    }
                    Key::Esc => {
                        pause_open = true;
                        hold_tracker.clear();
                        pause_sel = if dls.done { 3 } else { 0 };
                        sfx.play(SfxKind::Select);
                    }
                    other => {
                        if let Some(ref mut g) = game {
                            g.on_key(other, &mut sfx);
                        }
                    }
                }
            }
        }

        if let Some(ref g) = game {
            if g.ever_played() {
                best_played = Some((g.title().to_string(), g.best()));
            }
        }

        if browser_open {
            ronin.step(dt);
            let (_, nsel, nscr, _) = render_game_browser(
                &mut canvas,
                &THEMES[theme_idx],
                &ronin,
                &mut scene,
                &mut cells,
                cat_idx,
                sel,
                scroll_row,
                active_slug.as_deref(),
                &dls,
                sfx.enabled,
                lang,
                elapsed,
            );
            sel = nsel;
            scroll_row = nscr;
            if let Some(ts) = toast_started_at {
                overlay_completion_toast(&mut canvas, &THEMES[theme_idx], &dls, lang, ts.elapsed().as_secs_f32());
            }
            let (cw, ch) = (canvas.w, canvas.h);
            tty.flush_canvas(cw, ch, canvas.encode_cells(true));
        } else if show_dashboard {
            render_download_dashboard(&mut canvas, &THEMES[theme_idx], &dls, lang, elapsed);
            if let Some(ts) = toast_started_at {
                overlay_completion_toast(&mut canvas, &THEMES[theme_idx], &dls, lang, ts.elapsed().as_secs_f32());
            }
            let (cw, ch) = (canvas.w, canvas.h);
            tty.flush_canvas(cw, ch, canvas.encode_cells(true));
        } else if let Some(ref mut g) = game {
            if !pause_open {
                g.set_held_keys(hold_tracker.held_keys());
                g.step(dt, &mut sfx);
            }
            let (cols, rows) = (tty.cols, tty.rows);
            render_active_game_cells(
                &mut scene,
                &mut cells,
                cols,
                rows,
                g.as_ref(),
                &THEMES[theme_idx],
                &dls,
                sfx.enabled,
                lang,
                elapsed,
                false,
            );
            if pause_open {
                let rect = overlay_pause_modal(&mut canvas, &THEMES[theme_idx], pause_sel, dls.done, lang);
                blit_canvas_rect_into_cells(&mut canvas, &mut cells, cols, rows, rect);
            }
            if let Some(ts) = toast_started_at {
                if let Some(rect) = overlay_completion_toast(&mut canvas, &THEMES[theme_idx], &dls, lang, ts.elapsed().as_secs_f32()) {
                    blit_canvas_rect_into_cells(&mut canvas, &mut cells, cols, rows, rect);
                }
            }
            tty.flush_canvas(cols, rows, &cells);
        }

        let spent = now.elapsed();
        if spent < frame_dur {
            std::thread::sleep(frame_dur - spent);
        }
    }

    if is_interrupted() {
        cancel.store(true, Ordering::Relaxed);
        drop(tty);
        eprintln!("\nsrv: installation cancelled.");
        std::process::exit(130);
    }

    let final_dl = snapshot_dl(&dl, &mut speed_ewma, &mut last_bytes, &mut last_spd_t);
    if !final_dl.fatal.is_empty() {
        drop(tty);
        eprintln!("\n{}", final_dl.fatal);
        std::process::exit(1);
    }

    // --- STEP 4: Full-Screen Interactive Theme Picker ---
    let (cli_ok, desk_ok) = {
        let s = dl.lock().unwrap();
        (s.cli_installed, s.desktop_installed)
    };
    let running_pids = if desk_ok { detect_running_desktop_pids() } else { Vec::new() };
    let mut chosen_theme = String::new();
    let mut launch_desktop = false;
    let mut restart_old = false;

    if desk_ok {
        let mut tsel = 0usize;
        while !is_interrupted() {
            let now = Instant::now();
            if tty.refresh_size() {
                canvas.resize(tty.cols, tty.rows);
            }
            render_step4_themes(
                &mut canvas,
                &THEMES[theme_idx],
                tsel,
                &final_dl,
                &running_pids,
                lang,
                now.duration_since(t0_all).as_secs_f32(),
            );
            let (cw, ch) = (canvas.w, canvas.h);
            tty.flush_canvas(cw, ch, canvas.encode_cells(true));

            let mut done_pick = false;
            for k in tty.poll_keys(Duration::from_millis(16)) {
                match k {
                    Key::Up => { tsel = (tsel + DESKTOP_THEMES.len() - 1) % DESKTOP_THEMES.len(); sfx.play(SfxKind::Select); }
                    Key::Down => { tsel = (tsel + 1) % DESKTOP_THEMES.len(); sfx.play(SfxKind::Select); }
                    Key::Lang => { lang = lang.toggle(); sfx.play(SfxKind::Select); }
                    Key::Enter | Key::Space => {
                        sfx.play(SfxKind::Confirm);
                        let key = DESKTOP_THEMES[tsel].key;
                        if key != "skip" {
                            chosen_theme = key.to_string();
                            save_desktop_theme(key);
                        }
                        launch_desktop = true;
                        if !running_pids.is_empty() {
                            restart_old = true;
                        }
                        done_pick = true;
                        break;
                    }
                    Key::Esc => { done_pick = true; break; }
                    _ => {}
                }
            }
            if done_pick {
                break;
            }
        }
    }

    // Print crisp final receipt on normal screen
    let bp_ref = best_played.as_ref().map(|(t, b)| (t.as_str(), *b));
    let receipt = build_receipt_lines(
        &final_dl,
        cli_ok,
        desk_ok,
        &os_name,
        &chosen_theme,
        restart_old,
        launch_desktop,
        bp_ref,
        lang,
    );
    tty.print_normal_lines(&receipt);
    drop(tty);

    let s = dl.lock().unwrap();
    write_state_file(
        state_file.as_deref(),
        &s,
        launch_desktop,
        restart_old,
        &running_pids,
        &chosen_theme,
        true,
    );
}

fn write_state_file(
    path: Option<&str>,
    s: &DownloadState,
    launch_desktop: bool,
    restart_old: bool,
    running_pids: &[u32],
    chosen_theme: &str,
    receipt_shown: bool,
) {
    let Some(p) = path else { return };
    let pids_s = running_pids
        .iter()
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join(" ");
    let body = format!(
        "release={}\ncli_installed={}\ndesktop_installed={}\nicons_fetched={}\nlaunch_desktop={}\nrestart_old_desktop={}\nrunning_pids={}\nchosen_theme={}\nreceipt_shown={}\n",
        s.release_base,
        s.cli_installed,
        s.desktop_installed,
        s.icons_fetched,
        launch_desktop,
        restart_old,
        pids_s,
        chosen_theme,
        receipt_shown
    );
    let _ = fs::write(p, body);
}

fn run_benchmark(lang: Lang) {
    let mut sfx = Sfx::new(false);
    let sizes = [(120usize, 36usize), (180, 50), (270, 65)];
    let test_keys = [
        Key::Space, Key::Right, Key::Left, Key::Up, Key::Down,
        Key::Action, Key::Alt, Key::ZoomIn, Key::ZoomOut,
        Key::Digit(1), Key::Digit(2), Key::Help, Key::Help, Key::Restart,
    ];
    let mut scene = AsciiScene::new();
    let mut cells = Vec::with_capacity(270 * 65);
    let mut worst_ms = 0.0f64;
    let mut worst_name = "";

    // Benchmark RoninDiorama across all 3 resolutions first.
    let mut dio = RoninDiorama::new();
    for &(w, h) in &sizes {
        let t0 = Instant::now();
        for _ in 0..20 {
            dio.step(1.0 / 60.0);
            scene.begin_frame(w as f32 * 9.0, h as f32 * 18.0, THEMES[0].bg);
            scene.tty_grid = Some((w, h));
            dio.render(&mut scene, THEMES[0]);
            scene.finalize();
            project_scene_to_cells(&scene, w, h, &mut cells);
            assert_eq!(cells.len(), w * h);
        }
        let avg_ms = t0.elapsed().as_secs_f64() * 1000.0 / 20.0;
        if w == 270 && avg_ms > worst_ms {
            worst_ms = avg_ms;
            worst_name = "ronin-diorama";
        }
    }
    println!("OK {:22} (120x36 / 180x50 / 270x65)", "ronin-diorama");

    for meta in GAMES {
        let theme = THEMES[theme_index_by_key(meta.default_theme)];
        for &(w, h) in &sizes {
            let mut g = create_game(meta.slug, w, h);
            g.set_theme(theme);
            g.set_lang(lang);

            g.on_key(Key::Space, &mut sfx);
            let t0 = Instant::now();
            for frame in 0..20 {
                if frame < test_keys.len() {
                    g.on_key(test_keys[frame], &mut sfx);
                }
                g.step(1.0 / 60.0, &mut sfx);
                scene.begin_frame(w as f32 * 9.0, h as f32 * 18.0, theme.bg);
                scene.tty_grid = Some((w, h));
                g.render_scene(&mut scene);
                scene.finalize();
                project_scene_to_cells(&scene, w, h, &mut cells);
                assert_eq!(cells.len(), w * h, "{}: bad cell count at {}x{}", meta.slug, w, h);
            }
            let avg_ms = t0.elapsed().as_secs_f64() * 1000.0 / 20.0;
            if w == 270 && avg_ms > worst_ms {
                worst_ms = avg_ms;
                worst_name = meta.slug;
            }
            // Test live resize through 3D ASCII pipeline
            g.resize(120, 36);
            scene.begin_frame(120.0 * 9.0, 36.0 * 18.0, theme.bg);
            scene.tty_grid = Some((120, 36));
            g.render_scene(&mut scene);
            scene.finalize();
            project_scene_to_cells(&scene, 120, 36, &mut cells);
            assert_eq!(cells.len(), 120 * 36);
        }
        println!("OK {:22} (120x36 / 180x50 / 270x65)", meta.slug);
    }
    println!(
        "\nALL {} GAMES PASSED (3D ASCII)! Worst 270x65 avg frame: {:.3} ms ({})",
        GAMES.len(),
        worst_ms,
        worst_name
    );
}

fn dump_screenshot(target: &str, w: usize, h: usize, out_path: &str, started: bool, lang: Lang) {
    let w = w.max(1);
    let h = h.max(1);
    let mut canvas = PixelCanvas::new(w, h);
    let mut scene = AsciiScene::new();
    let mut cells = Vec::with_capacity(w * h);

    let dl_live = DlSummary {
        started: true,
        done: false,
        fatal: String::new(),
        version: env!("CARGO_PKG_VERSION").into(),
        host_label: "Fast Mirror".into(),
        streams: 6,
        cur_bytes: 19_400_000,
        tot_bytes: 46_200_000,
        speed_bps: 4_800_000.0,
        elapsed_s: 4.1,
        item_rows: vec![
            ("CLI".into(), 13_400_000, 13_400_000, true, false, tr(lang, "готово", "done").into()),
            ("Desktop".into(), 6_000_000, 32_800_000, false, false, tr(lang, "загрузка", "downloading").into()),
        ],
    };
    let dl_done = DlSummary {
        started: true,
        done: true,
        fatal: String::new(),
        version: env!("CARGO_PKG_VERSION").into(),
        host_label: "Fast Mirror".into(),
        streams: 6,
        cur_bytes: 46_200_000,
        tot_bytes: 46_200_000,
        speed_bps: 5_200_000.0,
        elapsed_s: 8.9,
        item_rows: vec![
            ("CLI".into(), 13_400_000, 13_400_000, true, false, tr(lang, "готово", "done").into()),
            ("Desktop".into(), 32_800_000, 32_800_000, true, false, tr(lang, "готово", "done").into()),
        ],
    };

    let ansi = match target {
        "lobby" | "ronin" => {
            let mut dio = RoninDiorama::new();
            for _ in 0..24 {
                dio.step(1.0 / 60.0);
            }
            dio.trigger_slash();
            for _ in 0..6 {
                dio.step(1.0 / 60.0);
            }
            scene.begin_frame(w as f32 * 9.0, h as f32 * 18.0, THEMES[0].bg);
            scene.tty_grid = Some((w, h));
            dio.render(&mut scene, THEMES[0]);
            scene.finalize();
            render_scene_to_ansi(&scene, w, h)
        }
        "wizard" | "step1" => {
            let mut dio = RoninDiorama::new();
            for _ in 0..20 {
                dio.step(1.0 / 60.0);
            }
            render_step1_wizard(
                &mut canvas,
                &THEMES[0],
                &dio,
                &mut scene,
                &mut cells,
                "alex",
                0,
                Some((env!("CARGO_PKG_VERSION"), "Fast Mirror", 14, 13_600_000, 33_200_000)),
                true,
                lang,
            );
            canvas.encode_rows(true).join("\n")
        }
        "step2" => {
            render_step2_dialog(&mut canvas, &THEMES[0], 0, &dl_live, lang, 1.6);
            canvas.encode_rows(true).join("\n")
        }
        "catalog" => {
            let mut dio = RoninDiorama::new();
            for _ in 0..24 {
                dio.step(1.0 / 60.0);
            }
            render_game_browser(
                &mut canvas,
                &THEMES[0],
                &dio,
                &mut scene,
                &mut cells,
                0,
                1,
                0,
                None,
                &dl_live,
                true,
                lang,
                1.8,
            );
            canvas.encode_rows(true).join("\n")
        }
        "step4" => {
            render_step4_themes(&mut canvas, &THEMES[0], 2, &dl_done, &[], lang, 1.5);
            canvas.encode_rows(true).join("\n")
        }
        "toast" => {
            let mut sfx = Sfx::new(false);
            let th = THEMES[theme_index_by_key("velvet")];
            let mut g = create_game("blackjack", w, h);
            g.set_theme(th);
            g.set_lang(lang);
            g.on_key(Key::Space, &mut sfx);
            for _ in 0..20 {
                g.step(1.0 / 60.0, &mut sfx);
            }
            render_active_game_cells(&mut scene, &mut cells, w, h, g.as_ref(), &th, &dl_done, true, lang, 2.0, false);
            if let Some(rect) = overlay_completion_toast(&mut canvas, &th, &dl_done, lang, 1.4) {
                blit_canvas_rect_into_cells(&mut canvas, &mut cells, w, h, rect);
            }
            encode_cells_to_ansi(&cells, w, h)
        }
        slug => {
            let mut sfx = Sfx::new(false);
            let meta = find_meta(slug);
            let th = THEMES[theme_index_by_key(meta.default_theme)];
            let mut g = create_game(slug, w, h);
            g.set_theme(th);
            g.set_lang(lang);
            if started {
                g.on_key(Key::Space, &mut sfx);
                for _ in 0..45 {
                    g.step(1.0 / 60.0, &mut sfx);
                }
            } else {
                for _ in 0..15 {
                    g.step(1.0 / 60.0, &mut sfx);
                }
            }
            scene.begin_frame(w as f32 * 9.0, h as f32 * 18.0, th.bg);
            scene.tty_grid = Some((w, h));
            g.render_scene(&mut scene);
            scene.finalize();
            render_scene_to_ansi(&scene, w, h)
        }
    };

    let _ = fs::write(out_path, ansi);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lang_cli_arguments() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(parse_lang_arg(&s(&["srv-installer"])), Lang::Ru);
        assert_eq!(parse_lang_arg(&s(&["srv-installer", "--lang", "en"])), Lang::En);
        assert_eq!(parse_lang_arg(&s(&["srv-installer", "--lang", "EN"])), Lang::En);
        assert_eq!(parse_lang_arg(&s(&["srv-installer", "--lang", "ru"])), Lang::Ru);
        assert_eq!(parse_lang_arg(&s(&["srv-installer", "--arcade", "--lang=en"])), Lang::En);
        assert_eq!(parse_lang_arg(&s(&["srv-installer", "--lang=unknown"])), Lang::Ru);
    }

    #[test]
    fn ronin_diorama_and_wizard_render_cells_in_ru_and_en() {
        let mut dio = RoninDiorama::new();
        for _ in 0..12 {
            dio.step(1.0 / 60.0);
        }
        dio.adjust_zoom(0.15);
        dio.step(1.0 / 60.0);

        let mut scene = AsciiScene::new();
        let mut cells = Vec::new();
        scene.begin_frame(120.0 * 9.0, 36.0 * 18.0, THEMES[0].bg);
        scene.tty_grid = Some((120, 36));
        dio.render(&mut scene, THEMES[0]);
        scene.finalize();
        project_scene_to_cells(&scene, 120, 36, &mut cells);
        assert_eq!(cells.len(), 120 * 36);
        assert!(cells.iter().filter(|c| c.ch != ' ').count() > 200);

        let mut canvas = PixelCanvas::new(140, 40);
        let dl = DlSummary {
            started: true,
            done: false,
            fatal: String::new(),
            version: "0.8.21".into(),
            host_label: "Fast Mirror".into(),
            streams: 4,
            cur_bytes: 10_000_000,
            tot_bytes: 40_000_000,
            speed_bps: 4_000_000.0,
            elapsed_s: 2.5,
            item_rows: Vec::new(),
        };
        for lang in [Lang::Ru, Lang::En] {
            render_step1_wizard(&mut canvas, &THEMES[0], &dio, &mut scene, &mut cells, "tester", 0, None, true, lang);
            assert_eq!(canvas.encode_cells(true).len(), 140 * 40);

            let (filtered, _, _, _) = render_game_browser(
                &mut canvas,
                &THEMES[0],
                &dio,
                &mut scene,
                &mut cells,
                0,
                1,
                0,
                None,
                &dl,
                true,
                lang,
                1.0,
            );
            assert_eq!(filtered.len(), 37);
            assert_eq!(canvas.encode_cells(true).len(), 140 * 40);
        }
    }

    #[test]
    fn active_game_3d_pipeline_zoom_and_lang_toggle() {
        let mut sfx = Sfx::new(false);
        let mut scene = AsciiScene::new();
        let mut cells = Vec::new();
        let mut canvas = PixelCanvas::new(120, 36);
        let dl = DlSummary {
            started: true,
            done: true,
            fatal: String::new(),
            version: "0.8.21".into(),
            host_label: "SRV Arcade".into(),
            streams: 0,
            cur_bytes: 0,
            tot_bytes: 0,
            speed_bps: 0.0,
            elapsed_s: 0.0,
            item_rows: Vec::new(),
        };

        for slug in ["katana-zero", "blackjack", "roulette"] {
            let (mut g, ti) = spawn_arcade_game(slug, 120, 36, Lang::Ru);
            g.on_key(Key::Space, &mut sfx);
            g.on_key(Key::ZoomIn, &mut sfx);
            g.on_key(Key::ZoomOut, &mut sfx);
            g.set_lang(Lang::En);
            for _ in 0..8 {
                g.step(1.0 / 60.0, &mut sfx);
            }
            render_active_game_cells(
                &mut scene,
                &mut cells,
                120,
                36,
                g.as_ref(),
                &THEMES[ti],
                &dl,
                true,
                Lang::En,
                1.0,
                true,
            );
            assert_eq!(cells.len(), 120 * 36);
            assert!(cells.iter().filter(|c| c.ch != ' ').count() > 50);

            let rect = overlay_pause_modal(&mut canvas, &THEMES[ti], 0, true, Lang::En);
            blit_canvas_rect_into_cells(&mut canvas, &mut cells, 120, 36, rect);
            assert_eq!(cells.len(), 120 * 36);
        }
    }

    #[test]
    fn screenshot_targets_write_nonempty_ansi() {
        let base = std::env::temp_dir().join(format!("srv-inst-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&base);
        for (target, lang) in [
            ("ronin", Lang::Ru),
            ("lobby", Lang::En),
            ("wizard", Lang::En),
            ("catalog", Lang::Ru),
            ("katana-zero", Lang::En),
        ] {
            let out = base.join(format!("{}.ansi", target));
            dump_screenshot(target, 100, 30, out.to_str().unwrap(), true, lang);
            let data = fs::read_to_string(&out).expect("screenshot written");
            assert!(data.contains("\x1b["), "{} missing ANSI escapes", target);
            assert_eq!(data.lines().count(), 30, "{} wrong row count", target);
            let _ = fs::remove_file(&out);
        }
        let _ = fs::remove_dir(&base);
    }

    #[test]
    fn tty_hold_tracker_supports_diagonal_hw_release_and_legacy_decay() {
        // Legacy SSH/VT100 terminal (no release events): orthogonal axes combine into diagonals,
        // opposite axes cancel immediately, and hold decays cleanly after release.
        let mut legacy = TtyHoldTracker::default();
        legacy.on_event(KeyEvent { key: Key::Up, released: false, repeat: false, from_csi: false });
        legacy.on_event(KeyEvent { key: Key::Right, released: false, repeat: false, from_csi: false });
        let (dx, dy) = legacy.held_keys().move_vec();
        assert!(dx > 0.6 && dy < -0.6, "expected diagonal NE, got ({dx}, {dy})");
        legacy.on_event(KeyEvent { key: Key::Left, released: false, repeat: false, from_csi: false });
        let (dx2, dy2) = legacy.held_keys().move_vec();
        assert!(dx2 < -0.6 && dy2 < -0.6, "expected Left to cancel Right -> NW, got ({dx2}, {dy2})");
        legacy.tick(0.30);
        assert!(!legacy.held_keys().any_move());

        // Kitty / Win32 terminal (with hardware release events): exact simultaneous state!
        let mut hw = TtyHoldTracker::default();
        hw.on_event(KeyEvent { key: Key::Up, released: false, repeat: false, from_csi: true });
        hw.on_event(KeyEvent { key: Key::Right, released: false, repeat: false, from_csi: true });
        hw.on_event(KeyEvent { key: Key::Space, released: true, repeat: false, from_csi: true }); // flips has_hw_release = true
        hw.tick(1.0); // never decays while CSI key is held
        let (hx, hy) = hw.held_keys().move_vec();
        assert!(hx > 0.6 && hy < -0.6);
        hw.on_event(KeyEvent { key: Key::Up, released: true, repeat: false, from_csi: true });
        let (hx2, hy2) = hw.held_keys().move_vec();
        assert!((hx2 - 1.0).abs() < 1e-4 && hy2.abs() < 1e-4);
        hw.on_event(KeyEvent { key: Key::Right, released: true, repeat: false, from_csi: true });
        assert!(!hw.held_keys().any_move());

        // Partial Kitty terminal safety: raw non-CSI byte after a CSI release still decays cleanly (never sticks!).
        hw.on_event(KeyEvent { key: Key::Left, released: false, repeat: false, from_csi: false });
        assert!(hw.held_keys().left);
        hw.tick(0.30);
        assert!(!hw.held_keys().left, "raw VT100 byte must never stick in hw_held");

        // Same-batch direction reversal + legacy VT100 Enter Dash must sync held_keys immediately.
        let mut sfx = Sfx::new(false);
        let (mut kz, _) = spawn_arcade_game("katana-zero", 120, 36, Lang::En);
        kz.on_key(Key::Space, &mut sfx);
        let mut trk = TtyHoldTracker::default();
        trk.on_event(KeyEvent { key: Key::Left, released: false, repeat: false, from_csi: false });
        kz.set_held_keys(trk.held_keys());
        kz.on_key(Key::Left, &mut sfx);
        kz.step(1.0 / 60.0, &mut sfx);
        // Same frame: reverse to Right and trigger legacy Enter Dash.
        for key in [Key::Right, Key::Enter] {
            let ev = KeyEvent { key, released: false, repeat: false, from_csi: false };
            trk.on_event(ev);
            kz.set_held_keys(trk.held_keys());
            kz.on_key(key, &mut sfx);
        }
        assert!(trk.held_keys().right && !trk.held_keys().left);
    }
}
