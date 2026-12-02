//! SRV Installer & Arcade V3 — Pure-Rust Native 60 FPS Entry Point.
//! Modes:
//! - Default (invoked by install.sh): Full interactive installer + background download + 37-game Arcade
//! - `--arcade` / `--game <slug>`: Standalone 60 FPS Arcade launcher (zero download needed!)
//! - `--bench`: Automated stress + FPS + scaling benchmark across all 37 games × 3 resolutions
//! - `--screenshot <target> <w> <h> <out.ansi>`: Deterministic frame dumper for visual PNG QA!

mod audio;
mod downloader;
mod engine;
mod games;
mod sha256;
mod term;
mod wizard;

use crate::audio::{Sfx, SfxKind};
use crate::downloader::{
    current_username, detect_running_desktop_pids, home_dir, save_desktop_theme, spawn_download,
    spawn_manifest_probe, DownloadConfig, DownloadState, ProbeState,
};
use crate::engine::canvas::PixelCanvas;
use crate::engine::catalog_art::{find_meta, GAMES};
use crate::engine::{theme_index_by_key, Game, Rng, Theme, THEMES};
use crate::term::{is_interrupted, Key, Tty};
use crate::wizard::{
    browser_layout, build_receipt_lines, overlay_completion_toast, overlay_pause_modal,
    render_download_dashboard, render_game_browser, render_step1_wizard, render_step2_dialog,
    render_step4_themes, DESKTOP_THEMES, DlSummary,
};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = std::env::args().collect();

    // Built-in automated benchmark across all 37 games × 3 resolutions
    if args.iter().any(|a| a == "--bench") {
        run_benchmark();
        return;
    }

    // Built-in deterministic ANSI screenshot dumper for automated visual PNG verification!
    if let Some(pos) = args.iter().position(|a| a == "--screenshot") {
        let target = args.get(pos + 1).map(|s| s.as_str()).unwrap_or("catalog");
        let w: usize = args.get(pos + 2).and_then(|s| s.parse().ok()).unwrap_or(270);
        let h: usize = args.get(pos + 3).and_then(|s| s.parse().ok()).unwrap_or(65);
        let out_path = args.get(pos + 4).map(|s| s.as_str()).unwrap_or("/tmp/srv-shot.ansi");
        let started = args.iter().any(|a| a == "--started");
        dump_screenshot(target, w, h, out_path, started);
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
        run_standalone_arcade(direct_game.as_deref());
        return;
    }

    run_full_installer(&install_mode);
}

fn run_standalone_arcade(initial_slug: Option<&str>) {
    let mut tty = match Tty::open() {
        Some(t) => t,
        None => {
            eprintln!("srv-installer: TTY required for interactive Arcade.");
            std::process::exit(1);
        }
    };
    let mut sfx = Sfx::new(true);
    let mut canvas = PixelCanvas::new(tty.cols, tty.rows);
    let mut theme_idx = 0usize;
    let mut cat_idx = 0usize;
    let mut sel = 0usize;
    let mut scroll_row = 0usize;
    let mut active_slug: Option<String> = initial_slug.map(|s| s.to_string());
    let mut game: Option<Box<dyn Game>> = initial_slug.map(|slug| {
        let m = find_meta(slug);
        theme_idx = theme_index_by_key(m.default_theme);
        let mut g = games::create_game(slug, tty.cols, tty.rows);
        g.set_theme(THEMES[theme_idx]);
        g
    });
    let mut browser_open = game.is_none();
    let mut pause_open = false;
    let mut pause_sel = 0usize;
    let mut rng = Rng::from_time();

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

        let keys = tty.poll_keys(Duration::ZERO);
        for k in keys {
            if k == Key::Mute {
                sfx.enabled = !sfx.enabled;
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
                    Key::Digit(d) if (1..=6).contains(&d) => {
                        cat_idx = (d - 1) as usize;
                        sel = 0;
                        scroll_row = 0;
                        sfx.play(SfxKind::Select);
                    }
                    Key::Theme => { theme_idx = (theme_idx + 1) % THEMES.len(); sfx.play(SfxKind::Select); }
                    Key::Restart => {
                        let pick = &GAMES[rng.range_usize(0, GAMES.len())];
                        theme_idx = theme_index_by_key(pick.default_theme);
                        let mut g = games::create_game(pick.slug, tty.cols, tty.rows);
                        g.set_theme(THEMES[theme_idx]);
                        active_slug = Some(pick.slug.to_string());
                        game = Some(g);
                        browser_open = false;
                        sfx.play(SfxKind::Confirm);
                    }
                    Key::Enter | Key::Space => {
                        let pick = filtered[sel.min(tot - 1)];
                        theme_idx = theme_index_by_key(pick.default_theme);
                        let mut g = games::create_game(pick.slug, tty.cols, tty.rows);
                        g.set_theme(THEMES[theme_idx]);
                        active_slug = Some(pick.slug.to_string());
                        game = Some(g);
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
                    Key::Tab | Key::Games => { browser_open = true; sfx.play(SfxKind::Select); }
                    Key::Esc => { pause_open = true; pause_sel = 0; sfx.play(SfxKind::Select); }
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
            let (_, nsel, nscr, _) = render_game_browser(
                &mut canvas,
                &THEMES[theme_idx],
                cat_idx,
                sel,
                scroll_row,
                active_slug.as_deref(),
                &dl_mock,
                sfx.enabled,
                elapsed,
            );
            sel = nsel;
            scroll_row = nscr;
        } else if let Some(ref mut g) = game {
            if !pause_open {
                g.step(dt, &mut sfx);
            }
            render_active_game_frame(&mut canvas, g.as_ref(), &THEMES[theme_idx], &dl_mock, sfx.enabled, elapsed, true);
            if pause_open {
                overlay_pause_modal(&mut canvas, &THEMES[theme_idx], pause_sel, true);
            }
        }

        let w = canvas.w;
        let h = canvas.h;
        tty.flush_canvas(w, h, canvas.encode_cells(true));

        let spent = now.elapsed();
        if spent < frame_dur {
            std::thread::sleep(frame_dur - spent);
        }
    }
}

fn render_active_game_frame(
    canvas: &mut PixelCanvas,
    game: &dyn Game,
    th: &Theme,
    dl: &DlSummary,
    sfx_on: bool,
    t: f32,
    standalone: bool,
) {
    let w = canvas.w;
    let h = canvas.h;
    canvas.clear(th.bg);
    game.render(canvas);

    // Slim uncluttered bottom chrome strip on row h-1
    let bot_r = h - 1;
    canvas.fill_cell_rect(0, bot_r, w, 1, th.panel);
    if standalone {
        let l = format!(" ◈ SRV ARCADE · {} · Рекорд: {} ", game.title(), game.best());
        let r = format!(
            " [Tab] Каталог (37 игр) · [T] Тема · [?] Правила · [M] {} · [Esc] Пауза ",
            if sfx_on { "Звук" } else { "Тихо" }
        );
        canvas.put_text(0, bot_r, &l, th.accent, Some(th.panel), true);
        canvas.put_text(w.saturating_sub(r.chars().count()), bot_r, &r, th.muted, Some(th.panel), false);
    } else if dl.done && dl.fatal.is_empty() {
        let pill = dl.compact_pill(t);
        canvas.put_pill(1, bot_r, &pill, th.bg, th.good, true);
        let r = " [F2 / Ctrl+G] Установить SRV · [Tab] Другая игра · [Esc] Пауза ";
        canvas.put_text(w.saturating_sub(r.chars().count()), bot_r, r, th.gold, Some(th.panel), true);
    } else {
        let pill = dl.compact_pill(t);
        canvas.put_text(1, bot_r, &pill, th.accent2, Some(th.panel), true);
        let r = " [Tab] Игры (37) · [T] Тема · [?] Правила · [Esc] Пауза ";
        canvas.put_text(w.saturating_sub(r.chars().count()), bot_r, r, th.muted, Some(th.panel), false);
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

fn run_full_installer(install_mode: &str) {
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
            // Non-TTY clean fallback inside Rust binary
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
    let mut theme_idx = 0usize;
    let username = current_username();
    let t0_all = Instant::now();
    let frame_dur = Duration::from_micros(16_667);

    // --- STEP 1: Interactive Install Mode Cards ---
    let mut want_cli = matches!(install_mode, "both" | "cli" | "ask");
    let mut want_desktop = !desktop_asset.is_empty() && matches!(install_mode, "both" | "desktop" | "ask");
    if install_mode == "ask" && !desktop_asset.is_empty() {
        let mut pick = 0usize;
        while !is_interrupted() {
            let now = Instant::now();
            if tty.refresh_size() {
                canvas.resize(tty.cols, tty.rows);
            }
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
            render_step1_wizard(&mut canvas, &THEMES[theme_idx], &username, pick, pref, sfx.enabled, now.duration_since(t0_all).as_secs_f32());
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

    // --- STEP 2: Interactive Transition Dialog ("Загрузка пошла — поиграй в игры, мы уведомим!") ---
    let mut dialog_sel = 0usize;
    let mut enter_mode = 0usize; // 0=browser, 1=random game, 2=progress only, 3=finish immediately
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
            tty.notify_desktop("SRV загружен!", "Загрузка завершена (SHA-256 OK) — можно устанавливать!");
        }
        render_step2_dialog(&mut canvas, &THEMES[theme_idx], dialog_sel, &dls, now.duration_since(t0_all).as_secs_f32());
        if let Some(ts) = toast_started_at {
            overlay_completion_toast(&mut canvas, &THEMES[theme_idx], &dls, ts.elapsed().as_secs_f32());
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

    // --- STEP 3: Full-Screen Game Browser / Active 60 FPS Game / Download Dashboard ---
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

    if enter_mode == 1 {
        let pick = &GAMES[rng.range_usize(0, GAMES.len())];
        theme_idx = theme_index_by_key(pick.default_theme);
        let mut g = games::create_game(pick.slug, tty.cols, tty.rows);
        g.set_theme(THEMES[theme_idx]);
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
            tty.notify_desktop("SRV загружен!", "Загрузка завершена (SHA-256 OK) — нажми F2 в терминале!");
        }
        // Only auto-advance if user explicitly chose Dashboard (no game) and download finished!
        if dls.done && show_dashboard && !browser_open {
            break;
        }

        for k in tty.poll_keys(Duration::ZERO) {
            if k == Key::Mute {
                sfx.enabled = !sfx.enabled;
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
                    Key::Digit(d) if (1..=6).contains(&d) => {
                        cat_idx = (d - 1) as usize;
                        sel = 0;
                        scroll_row = 0;
                        sfx.play(SfxKind::Select);
                    }
                    Key::Theme => { theme_idx = (theme_idx + 1) % THEMES.len(); sfx.play(SfxKind::Select); }
                    Key::Restart => {
                        let pick = &GAMES[rng.range_usize(0, GAMES.len())];
                        theme_idx = theme_index_by_key(pick.default_theme);
                        let mut g = games::create_game(pick.slug, tty.cols, tty.rows);
                        g.set_theme(THEMES[theme_idx]);
                        active_slug = Some(pick.slug.to_string());
                        game = Some(g);
                        browser_open = false;
                        show_dashboard = false;
                        sfx.play(SfxKind::Confirm);
                    }
                    Key::Enter | Key::Space => {
                        let pick = filtered[sel.min(tot - 1)];
                        theme_idx = theme_index_by_key(pick.default_theme);
                        let mut g = games::create_game(pick.slug, tty.cols, tty.rows);
                        g.set_theme(THEMES[theme_idx]);
                        active_slug = Some(pick.slug.to_string());
                        game = Some(g);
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
                    Key::Tab | Key::Games => { browser_open = true; sfx.play(SfxKind::Select); }
                    Key::Theme => {
                        theme_idx = (theme_idx + 1) % THEMES.len();
                        if let Some(ref mut g) = game { g.set_theme(THEMES[theme_idx]); }
                        sfx.play(SfxKind::Select);
                    }
                    Key::Esc => {
                        pause_open = true;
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
            let (_, nsel, nscr, _) = render_game_browser(
                &mut canvas,
                &THEMES[theme_idx],
                cat_idx,
                sel,
                scroll_row,
                active_slug.as_deref(),
                &dls,
                sfx.enabled,
                elapsed,
            );
            sel = nsel;
            scroll_row = nscr;
        } else if show_dashboard {
            render_download_dashboard(&mut canvas, &THEMES[theme_idx], &dls, elapsed);
        } else if let Some(ref mut g) = game {
            if !pause_open {
                g.step(dt, &mut sfx);
            }
            render_active_game_frame(&mut canvas, g.as_ref(), &THEMES[theme_idx], &dls, sfx.enabled, elapsed, false);
            if pause_open {
                overlay_pause_modal(&mut canvas, &THEMES[theme_idx], pause_sel, dls.done);
            }
        }

        if let Some(ts) = toast_started_at {
            overlay_completion_toast(&mut canvas, &THEMES[theme_idx], &dls, ts.elapsed().as_secs_f32());
        }

        let (cw, ch) = (canvas.w, canvas.h);
        tty.flush_canvas(cw, ch, canvas.encode_cells(true));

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
            render_step4_themes(&mut canvas, &THEMES[theme_idx], tsel, &final_dl, &running_pids, now.duration_since(t0_all).as_secs_f32());
            let (cw, ch) = (canvas.w, canvas.h);
            tty.flush_canvas(cw, ch, canvas.encode_cells(true));

            let mut done_pick = false;
            for k in tty.poll_keys(Duration::from_millis(16)) {
                match k {
                    Key::Up => { tsel = (tsel + DESKTOP_THEMES.len() - 1) % DESKTOP_THEMES.len(); sfx.play(SfxKind::Select); }
                    Key::Down => { tsel = (tsel + 1) % DESKTOP_THEMES.len(); sfx.play(SfxKind::Select); }
                    Key::Enter | Key::Space => {
                        sfx.play(SfxKind::Confirm);
                        let key = DESKTOP_THEMES[tsel].key;
                        if key != "skip" {
                            chosen_theme = key.to_string();
                            save_desktop_theme(key);
                        }
                        // Always launch (or restart existing) SRV Desktop on Enter; only Esc skips launch!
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

fn run_benchmark() {
    let mut sfx = Sfx::new(false);
    let sizes = [(80usize, 24usize), (140, 40), (270, 65)];
    let test_keys = [
        Key::Space, Key::Right, Key::Left, Key::Up, Key::Down,
        Key::Action, Key::Alt, Key::Digit(1), Key::Digit(2), Key::Help, Key::Help, Key::Restart,
    ];
    let mut worst_ms = 0.0f64;
    let mut worst_name = "";

    for meta in GAMES {
        for &(w, h) in &sizes {
            let mut g = games::create_game(meta.slug, w, h);
            g.set_theme(THEMES[theme_index_by_key(meta.default_theme)]);
            let mut canvas = PixelCanvas::new(w, h);

            // Start & step 20 frames with varied keys
            g.on_key(Key::Space, &mut sfx);
            let t0 = Instant::now();
            for frame in 0..20 {
                if frame < test_keys.len() {
                    g.on_key(test_keys[frame], &mut sfx);
                }
                g.step(1.0 / 60.0, &mut sfx);
                canvas.clear(THEMES[theme_index_by_key(meta.default_theme)].bg);
                g.render(&mut canvas);
                let rows = canvas.encode_rows(true);
                assert_eq!(rows.len(), h, "{}: bad row count at {}x{}", meta.slug, w, h);
            }
            let avg_ms = t0.elapsed().as_secs_f64() * 1000.0 / 20.0;
            if w == 270 && avg_ms > worst_ms {
                worst_ms = avg_ms;
                worst_name = meta.slug;
            }
            // Test live resize!
            g.resize(120, 36);
            canvas.resize(120, 36);
            g.render(&mut canvas);
            assert_eq!(canvas.encode_rows(true).len(), 36);
        }
        println!("OK {:22} (80x24 / 140x40 / 270x65)", meta.slug);
    }
    println!(
        "\nALL {} GAMES PASSED! Worst 270x65 avg frame: {:.3} ms ({})",
        GAMES.len(),
        worst_ms,
        worst_name
    );
}

fn dump_screenshot(target: &str, w: usize, h: usize, out_path: &str, started: bool) {
    let mut canvas = PixelCanvas::new(w, h);
    let dl_live = DlSummary {
        started: true,
        done: false,
        fatal: String::new(),
        version: "0.8.16".into(),
        host_label: "Fast Mirror".into(),
        streams: 6,
        cur_bytes: 19_400_000,
        tot_bytes: 46_200_000,
        speed_bps: 4_800_000.0,
        elapsed_s: 4.1,
        item_rows: vec![
            ("CLI".into(), 13_400_000, 13_400_000, true, false, "готово".into()),
            ("Desktop".into(), 6_000_000, 32_800_000, false, false, "загрузка".into()),
        ],
    };
    let dl_done = DlSummary {
        started: true,
        done: true,
        fatal: String::new(),
        version: "0.8.16".into(),
        host_label: "Fast Mirror".into(),
        streams: 6,
        cur_bytes: 46_200_000,
        tot_bytes: 46_200_000,
        speed_bps: 5_200_000.0,
        elapsed_s: 8.9,
        item_rows: vec![
            ("CLI".into(), 13_400_000, 13_400_000, true, false, "готово".into()),
            ("Desktop".into(), 32_800_000, 32_800_000, true, false, "готово".into()),
        ],
    };

    match target {
        "step1" => {
            render_step1_wizard(&mut canvas, &THEMES[0], "alex", 0, Some(("0.8.16", "Fast Mirror", 14, 13_600_000, 33_200_000)), true, 1.2);
        }
        "step2" => {
            render_step2_dialog(&mut canvas, &THEMES[0], 0, &dl_live, 1.6);
        }
        "catalog" => {
            render_game_browser(&mut canvas, &THEMES[0], 0, 1, 0, None, &dl_live, true, 1.8);
        }
        "step4" => {
            render_step4_themes(&mut canvas, &THEMES[0], 2, &dl_done, &[], 1.5);
        }
        "toast" => {
            let mut sfx = Sfx::new(false);
            let mut g = games::create_game("blackjack", w, h);
            g.set_theme(THEMES[theme_index_by_key("velvet")]);
            g.on_key(Key::Space, &mut sfx);
            for _ in 0..20 { g.step(1.0 / 60.0, &mut sfx); }
            render_active_game_frame(&mut canvas, g.as_ref(), &THEMES[theme_index_by_key("velvet")], &dl_done, true, 2.0, false);
            overlay_completion_toast(&mut canvas, &THEMES[theme_index_by_key("velvet")], &dl_done, 1.4);
        }
        slug => {
            let mut sfx = Sfx::new(false);
            let meta = find_meta(slug);
            let th_i = theme_index_by_key(meta.default_theme);
            let mut g = games::create_game(slug, w, h);
            g.set_theme(THEMES[th_i]);
            if started {
                g.on_key(Key::Space, &mut sfx);
                for _ in 0..45 {
                    g.step(1.0 / 60.0, &mut sfx);
                }
            } else {
                for _ in 0..10 {
                    g.step(1.0 / 60.0, &mut sfx);
                }
            }
            render_active_game_frame(&mut canvas, g.as_ref(), &THEMES[th_i], &dl_live, true, 2.0, false);
        }
    }

    let rows = canvas.encode_rows(true);
    let _ = fs::write(out_path, rows.join("\n"));
}
