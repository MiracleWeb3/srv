use gpui::{div, prelude::*, rgb, AnyElement, MouseButton, SharedString, Window};

use crate::icons;
use crate::settings::DesktopSettings;
use crate::theme::{self, ThemeId, ALL_THEMES};
use crate::updater::UpdateStatus;

#[derive(Debug, Clone)]
pub enum SettingsAction {
    SetTheme(String),
    UiScaleDelta(f32),
    UiScaleReset,
    TerminalSizeDelta(f32),
    EditorSizeDelta(f32),
    SetTerminalFont(String),
    SetEditorFont(String),
    SetUiFont(String),
    ToggleShowFilesInExplorer,
    TogglePredictiveEcho,
    TerminalScrollDelta(f32),
    TerminalScrollReset,
    TuiWheelDelta(f32),
    TuiWheelReset,
    EditorScrollDelta(f32),
    EditorScrollReset,
    SetTransferStreams(usize),
    SetTransferChunkMb(usize),
    ToggleQuicP2P,
    ToggleAutoUpdate,
    CheckForUpdates,
    RestartForUpdate,
    Close,
}

pub fn render_settings_view(
    settings: &DesktopSettings,
    update_status: &UpdateStatus,
    on_action: impl Fn(SettingsAction, &mut Window, &mut gpui::App) + 'static + Clone,
) -> AnyElement {
    let act_close = on_action.clone();
    let active_theme = ThemeId::from_key(&settings.theme);

    div()
        .flex_1()
        .h_full()
        .bg(theme::bg_canvas())
        .flex()
        .flex_col()
        .overflow_hidden()
        // Settings Header
        .child(
            div()
                .h(theme::s(38.0))
                .px(theme::s(18.0))
                .bg(theme::bg_rail())
                .border_b_1()
                .border_color(theme::border_subtle())
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::s(8.0))
                        .child(icons::icon(icons::SETTINGS_GEAR, 15.0, theme::accent_link()))
                        .child(
                            div()
                                .text_size(theme::st(13.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme::ink_bright())
                                .child("Settings"),
                        )
                        .child(
                            div()
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(10.5))
                                .text_color(theme::ink_muted())
                                .child(if cfg!(windows) {
                                    "%APPDATA%\\srv\\desktop.json"
                                } else {
                                    "~/.config/srv/desktop.json"
                                }),
                        ),
                )
                .child(
                    div()
                        .id("settings-done-btn")
                        .px(theme::s(12.0))
                        .py(theme::s(4.0))
                        .rounded(theme::s(6.0))
                        .bg(theme::bg_input())
                        .border_1()
                        .border_color(theme::border_strong())
                        .hover(|el| el.bg(theme::bg_input_hover()).text_color(theme::ink_bright()))
                        .active(|s| s.opacity(0.75))
                        .text_size(theme::st(11.5))
                        .text_color(theme::ink_primary())
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            act_close(SettingsAction::Close, w, cx);
                        })
                        .child("Done"),
                ),
        )
        // Scrollable Settings Body
        .child(
            div()
                .id("settings-scroll")
                .flex_1()
                .overflow_y_scroll()
                .px(theme::s(28.0))
                .py(theme::s(20.0))
                .flex()
                .flex_col()
                .gap(theme::s(18.0))
                // Section 0: Color Themes (Live Instant Game & Studio Themes)
                .child(section_block(
                    "Color Theme",
                    "Instantly switches UI chrome, code editor syntax, and terminal ANSI palette with zero restart.",
                    vec![render_theme_grid(active_theme, on_action.clone())],
                ))
                // Section 1: Typography & Scaling
                .child(section_block(
                    "Typography & UI Scale",
                    "UI Scale resizes the entire workbench chrome uniformly. Terminal and Code Editor fonts remain independent.",
                    vec![
                        stepper_row(
                            "UI Scale",
                            "Scales title bar, activity bar, sidebar, file tree, tabs, status bar, and modals",
                            format!("{}%", (settings.ui_scale * 100.0).round() as i32),
                            {
                                let cb = on_action.clone();
                                move |w, cx| cb(SettingsAction::UiScaleDelta(-0.05), w, cx)
                            },
                            {
                                let cb = on_action.clone();
                                move |w, cx| cb(SettingsAction::UiScaleDelta(0.05), w, cx)
                            },
                            Some({
                                let cb = on_action.clone();
                                Box::new(move |w, cx| cb(SettingsAction::UiScaleReset, w, cx))
                            }),
                        ),
                        stepper_row(
                            "Terminal Font Size",
                            "Font size for remote PTY terminal sessions (Ctrl+=/-)",
                            format!("{:.1} px", settings.terminal_font_size),
                            {
                                let cb = on_action.clone();
                                move |w, cx| cb(SettingsAction::TerminalSizeDelta(-0.5), w, cx)
                            },
                            {
                                let cb = on_action.clone();
                                move |w, cx| cb(SettingsAction::TerminalSizeDelta(0.5), w, cx)
                            },
                            None,
                        ),
                        stepper_row(
                            "Code Editor Font Size",
                            "Font size for live file editor tabs",
                            format!("{:.1} px", settings.editor_font_size),
                            {
                                let cb = on_action.clone();
                                move |w, cx| cb(SettingsAction::EditorSizeDelta(-0.5), w, cx)
                            },
                            {
                                let cb = on_action.clone();
                                move |w, cx| cb(SettingsAction::EditorSizeDelta(0.5), w, cx)
                            },
                            None,
                        ),
                        choice_row(
                            "Terminal Font Family",
                            &settings.terminal_font_family,
                            if cfg!(windows) {
                                &[
                                    ("Cascadia Mono", "Cascadia Mono"),
                                    ("Consolas", "Consolas"),
                                    ("JetBrains Mono", "JetBrainsMono Nerd Font Mono"),
                                    ("Monocraft", "Monocraft"),
                                ]
                            } else {
                                &[
                                    ("SF Mono", "SFMono Nerd Font"),
                                    ("JetBrains Mono", "JetBrainsMono Nerd Font Mono"),
                                    ("Fira Code", "FiraCode Nerd Font Mono"),
                                    ("Monocraft", "Monocraft"),
                                ]
                            },
                            {
                                let cb = on_action.clone();
                                move |val, w, cx| cb(SettingsAction::SetTerminalFont(val), w, cx)
                            },
                        ),
                        choice_row(
                            "Code Editor Font Family",
                            &settings.editor_font_family,
                            if cfg!(windows) {
                                &[
                                    ("Cascadia Mono", "Cascadia Mono"),
                                    ("Consolas", "Consolas"),
                                    ("JetBrains Mono", "JetBrainsMono Nerd Font Mono"),
                                    ("Monocraft", "Monocraft"),
                                ]
                            } else {
                                &[
                                    ("Monocraft", "Monocraft"),
                                    ("SF Mono", "SFMono Nerd Font"),
                                    ("JetBrains Mono", "JetBrainsMono Nerd Font Mono"),
                                    ("Fira Code", "FiraCode Nerd Font Mono"),
                                ]
                            },
                            {
                                let cb = on_action.clone();
                                move |val, w, cx| cb(SettingsAction::SetEditorFont(val), w, cx)
                            },
                        ),
                        choice_row(
                            "UI Font Family",
                            &settings.ui_font_family,
                            if cfg!(windows) {
                                &[("Segoe UI", "Segoe UI"), ("Inter", "Inter")]
                            } else {
                                &[("Inter", "Inter"), ("SF Pro Text", "SF Pro Text")]
                            },
                            {
                                let cb = on_action.clone();
                                move |val, w, cx| cb(SettingsAction::SetUiFont(val), w, cx)
                            },
                        ),
                    ],
                ))
                // Section 2: Explorer & Workspace
                .child(section_block(
                    "Explorer & File System",
                    "Keep the VS Code-style nested remote file tree inside the left Explorer sidebar for instant browsing and Drag & Drop.",
                    vec![
                        toggle_row(
                            "Show File Tree in Left Explorer",
                            "Automatically loads the active server/session directory on startup",
                            settings.show_files_in_explorer,
                            {
                                let cb = on_action.clone();
                                move |w, cx| cb(SettingsAction::ToggleShowFilesInExplorer, w, cx)
                            },
                        ),
                        toggle_row(
                            "Predictive Local Echo",
                            "Displays typed characters immediately over high-latency links before server confirmation",
                            settings.predictive_echo,
                            {
                                let cb = on_action.clone();
                                move |w, cx| cb(SettingsAction::TogglePredictiveEcho, w, cx)
                            },
                        ),
                    ],
                ))
                // Section 2.5: Scrolling
                .child(section_block(
                    "Scrolling",
                    "Fine-tune wheel speed independently for terminal scrollback, fullscreen TUI apps, and the code editor.",
                    vec![
                        stepper_row(
                            "Terminal Scrollback Speed",
                            "Scroll speed for local terminal history (Agy, shells)",
                            format!("{}%", (settings.terminal_scroll_speed * 100.0).round() as i32),
                            {
                                let cb = on_action.clone();
                                move |w, cx| cb(SettingsAction::TerminalScrollDelta(-0.25), w, cx)
                            },
                            {
                                let cb = on_action.clone();
                                move |w, cx| cb(SettingsAction::TerminalScrollDelta(0.25), w, cx)
                            },
                            Some({
                                let cb = on_action.clone();
                                Box::new(move |w, cx| cb(SettingsAction::TerminalScrollReset, w, cx))
                            }),
                        ),
                        stepper_row(
                            "TUI Mouse Wheel Speed",
                            "Wheel sensitivity for mouse-reporting & alt-screen TUIs (Claude Code, OpenCode, Vim, tmux)",
                            format!("{}%", (settings.tui_wheel_sensitivity * 100.0).round() as i32),
                            {
                                let cb = on_action.clone();
                                move |w, cx| cb(SettingsAction::TuiWheelDelta(-0.25), w, cx)
                            },
                            {
                                let cb = on_action.clone();
                                move |w, cx| cb(SettingsAction::TuiWheelDelta(0.25), w, cx)
                            },
                            Some({
                                let cb = on_action.clone();
                                Box::new(move |w, cx| cb(SettingsAction::TuiWheelReset, w, cx))
                            }),
                        ),
                        stepper_row(
                            "Code Editor Scroll Speed",
                            "Vertical and horizontal wheel speed in live code editor tabs",
                            format!("{}%", (settings.editor_scroll_speed * 100.0).round() as i32),
                            {
                                let cb = on_action.clone();
                                move |w, cx| cb(SettingsAction::EditorScrollDelta(-0.25), w, cx)
                            },
                            {
                                let cb = on_action.clone();
                                move |w, cx| cb(SettingsAction::EditorScrollDelta(0.25), w, cx)
                            },
                            Some({
                                let cb = on_action.clone();
                                Box::new(move |w, cx| cb(SettingsAction::EditorScrollReset, w, cx))
                            }),
                        ),
                    ],
                ))
                // Section 3: High-Speed Transfer Engine
                .child(section_block(
                    "High-Speed File Transfer (Multi-TCP + Direct QUIC P2P)",
                    "Splits files into chunks with work-stealing across parallel sockets, positional pwrite zero-copy I/O, and resume support.",
                    vec![
                        toggle_row(
                            "Direct QUIC/UDP P2P Fast-Path",
                            "Connects directly over UDP (60000-61000) bypassing reverse proxy; auto-falls back to Multi-TCP in <1.2s if UDP is blocked",
                            settings.transfer_quic_p2p,
                            {
                                let cb = on_action.clone();
                                move |w, cx| cb(SettingsAction::ToggleQuicP2P, w, cx)
                            },
                        ),
                        choice_row(
                            "Parallel Transfer Streams",
                            &settings.transfer_streams.to_string(),
                            &[("4x", "4"), ("8x", "8"), ("12x", "12"), ("16x", "16")],
                            {
                                let cb = on_action.clone();
                                move |val, w, cx| {
                                    if let Ok(n) = val.parse::<usize>() {
                                        cb(SettingsAction::SetTransferStreams(n), w, cx);
                                    }
                                }
                            },
                        ),
                        choice_row(
                            "Chunk Size",
                            &settings.transfer_chunk_mb.to_string(),
                            &[("1 MiB", "1"), ("2 MiB", "2"), ("4 MiB", "4")],
                            {
                                let cb = on_action.clone();
                                move |val, w, cx| {
                                    if let Ok(n) = val.parse::<usize>() {
                                        cb(SettingsAction::SetTransferChunkMb(n), w, cx);
                                    }
                                }
                            },
                        ),
                        div()
                            .py(theme::s(6.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(theme::s(12.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(theme::s(2.0))
                                    .child(
                                        div()
                                            .text_size(theme::st(12.5))
                                            .text_color(theme::ink_primary())
                                            .child("Download Folder"),
                                    )
                                    .child(
                                        div()
                                            .text_size(theme::st(11.0))
                                            .text_color(theme::ink_muted())
                                            .child("Files downloaded from Explorer are saved here"),
                                    ),
                            )
                            .child(
                                div()
                                    .px(theme::s(10.0))
                                    .py(theme::s(4.0))
                                    .rounded(theme::s(6.0))
                                    .bg(theme::bg_canvas())
                                    .border_1()
                                    .border_color(theme::border_subtle())
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(11.0))
                                    .text_color(theme::ink_secondary())
                                    .child(SharedString::from(settings.download_dir.clone())),
                            )
                            .into_any_element(),
                    ],
                ))
                // Section 4: Auto-Updates
                .child({
                    let status_text = match update_status {
                        UpdateStatus::Idle => "Checks GitHub Releases & mirror with SHA-256 verification".to_string(),
                        UpdateStatus::Checking => "Checking for updates...".to_string(),
                        UpdateStatus::UpToDate => "Up to date (latest release)".to_string(),
                        UpdateStatus::Applied { asset } => format!("Updated {asset} — restart to apply"),
                        UpdateStatus::Error(e) => format!("Check failed: {e}"),
                    };
                    let is_applied = matches!(update_status, UpdateStatus::Applied { .. });
                    let is_checking = matches!(update_status, UpdateStatus::Checking);
                    let cb_check = on_action.clone();
                    let cb_restart = on_action.clone();
                    section_block(
                        "Auto-Updates",
                        "Automatically downloads and SHA-256 verifies new srv-desktop releases in the background.",
                        vec![
                            toggle_row(
                                "Auto-update on startup",
                                "Silently checks on launch and every 4 hours, replacing the binary atomically",
                                settings.auto_update,
                                {
                                    let cb = on_action.clone();
                                    move |w, cx| cb(SettingsAction::ToggleAutoUpdate, w, cx)
                                },
                            ),
                            div()
                                .py(theme::s(6.0))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(theme::s(12.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .text_size(theme::st(11.5))
                                        .text_color(if is_applied {
                                            theme::ready()
                                        } else {
                                            theme::ink_muted()
                                        })
                                        .child(SharedString::from(status_text)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(theme::s(6.0))
                                        .when(is_applied, |row| {
                                            row.child(
                                                div()
                                                    .id("settings-restart-update-btn")
                                                    .px(theme::s(12.0))
                                                    .py(theme::s(5.0))
                                                    .rounded(theme::s(6.0))
                                                    .bg(theme::btn_primary_bg())
                                                    .hover(|st| st.bg(theme::btn_primary_hover()))
                                                    .active(|s| s.opacity(0.75))
                                                    .text_size(theme::st(11.5))
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(theme::btn_primary_fg())
                                                    .cursor_pointer()
                                                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                                        cx.stop_propagation();
                                                        cb_restart(SettingsAction::RestartForUpdate, w, cx);
                                                    })
                                                    .child("Restart to Apply"),
                                            )
                                        })
                                        .child(
                                            div()
                                                .id("settings-check-update-btn")
                                                .px(theme::s(12.0))
                                                .py(theme::s(5.0))
                                                .rounded(theme::s(6.0))
                                                .bg(theme::bg_input())
                                                .border_1()
                                                .border_color(theme::border_strong())
                                                .hover(|st| st.bg(theme::bg_input_hover()).text_color(theme::ink_bright()))
                                                .active(|s| s.opacity(0.75))
                                                .text_size(theme::st(11.5))
                                                .text_color(theme::ink_primary())
                                                .cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                                    cx.stop_propagation();
                                                    if !is_checking {
                                                        cb_check(SettingsAction::CheckForUpdates, w, cx);
                                                    }
                                                })
                                                .child(if is_checking { "Checking..." } else { "Check Now" }),
                                        ),
                                )
                                .into_any_element(),
                        ],
                    )
                }),
        )
        .into_any_element()
}

fn render_theme_grid(
    active: ThemeId,
    on_action: impl Fn(SettingsAction, &mut Window, &mut gpui::App) + 'static + Clone,
) -> AnyElement {
    let mut rows = Vec::new();
    for pair in ALL_THEMES.chunks(2) {
        let mut row = div().flex().gap(theme::s(10.0));
        for meta in pair {
            let is_sel = meta.id == active;
            let p = theme::palette_for(meta.id);
            let cb = on_action.clone();
            let key = meta.key.to_string();

            row = row.child(
                div()
                    .id(SharedString::from(format!("theme-card-{}", meta.key)))
                    .flex_1()
                    .p(theme::s(10.0))
                    .rounded(theme::s(9.0))
                    .bg(if is_sel {
                        theme::bg_elevated()
                    } else {
                        theme::bg_canvas()
                    })
                    .border_1()
                    .border_color(if is_sel {
                        theme::accent()
                    } else {
                        theme::border_subtle()
                    })
                    .hover(|s| {
                        s.border_color(if is_sel {
                            theme::accent()
                        } else {
                            theme::border_widget()
                        })
                        .bg(theme::bg_elevated())
                    })
                    .active(|s| s.opacity(0.85))
                    .cursor_pointer()
                    .flex()
                    .flex_col()
                    .gap(theme::s(8.0))
                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                        cx.stop_propagation();
                        cb(SettingsAction::SetTheme(key.clone()), w, cx);
                    })
                    // Mini live-colored workbench thumbnail preview
                    .child(
                        div()
                            .h(theme::s(38.0))
                            .w_full()
                            .rounded(theme::s(6.0))
                            .bg(rgb(p.editor_bg))
                            .border_1()
                            .border_color(rgb(p.border_strong))
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            // Mini title bar
                            .child(
                                div()
                                    .h(theme::s(9.0))
                                    .w_full()
                                    .px(theme::s(6.0))
                                    .bg(rgb(p.chrome_bg))
                                    .border_b_1()
                                    .border_color(rgb(p.border_subtle))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(theme::s(3.0))
                                            .child(div().w(theme::s(4.0)).h(theme::s(4.0)).rounded(theme::s(2.0)).bg(rgb(p.danger)))
                                            .child(div().w(theme::s(4.0)).h(theme::s(4.0)).rounded(theme::s(2.0)).bg(rgb(p.waiting)))
                                            .child(div().w(theme::s(4.0)).h(theme::s(4.0)).rounded(theme::s(2.0)).bg(rgb(p.ready))),
                                    )
                                    .child(div().w(theme::s(36.0)).h(theme::s(4.0)).rounded(theme::s(2.0)).bg(rgb(p.surface))),
                            )
                            // Mini body: activity bar + sidebar + code lines
                            .child(
                                div()
                                    .flex_1()
                                    .w_full()
                                    .flex()
                                    .child(
                                        div()
                                            .w(theme::s(10.0))
                                            .h_full()
                                            .bg(rgb(p.chrome_bg))
                                            .border_r_1()
                                            .border_color(rgb(p.border_subtle))
                                            .pt(theme::s(4.0))
                                            .child(div().w(theme::s(2.0)).h(theme::s(8.0)).bg(rgb(p.accent))),
                                    )
                                    .child(
                                        div()
                                            .w(theme::s(44.0))
                                            .h_full()
                                            .bg(rgb(p.chrome_bg))
                                            .border_r_1()
                                            .border_color(rgb(p.border_subtle))
                                            .p(theme::s(4.0))
                                            .flex()
                                            .flex_col()
                                            .gap(theme::s(3.0))
                                            .child(div().w(theme::s(24.0)).h(theme::s(3.0)).rounded(theme::s(2.0)).bg(rgb(p.folder)))
                                            .child(div().w(theme::s(30.0)).h(theme::s(3.0)).rounded(theme::s(2.0)).bg(rgb(p.list_active)))
                                            .child(div().w(theme::s(20.0)).h(theme::s(3.0)).rounded(theme::s(2.0)).bg(rgb(p.ink_muted))),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .h_full()
                                            .p(theme::s(5.0))
                                            .flex()
                                            .flex_col()
                                            .gap(theme::s(3.0))
                                            .child(
                                                div()
                                                    .flex()
                                                    .gap(theme::s(4.0))
                                                    .child(div().w(theme::s(22.0)).h(theme::s(3.5)).rounded(theme::s(2.0)).bg(rgb(p.syn_keyword)))
                                                    .child(div().w(theme::s(34.0)).h(theme::s(3.5)).rounded(theme::s(2.0)).bg(rgb(p.syn_type))),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .gap(theme::s(4.0))
                                                    .child(div().w(theme::s(18.0)).h(theme::s(3.5)).rounded(theme::s(2.0)).bg(rgb(p.syn_func)))
                                                    .child(div().w(theme::s(40.0)).h(theme::s(3.5)).rounded(theme::s(2.0)).bg(rgb(p.syn_string))),
                                            )
                                            .child(div().w(theme::s(28.0)).h(theme::s(3.5)).rounded(theme::s(2.0)).bg(rgb(p.accent))),
                                    ),
                            ),
                    )
                    // Theme name + subtitle + color swatches
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(theme::s(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(theme::s(1.5))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(theme::s(6.0))
                                            .child(
                                                div()
                                                    .text_size(theme::st(12.5))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(if is_sel {
                                                        theme::ink_bright()
                                                    } else {
                                                        theme::ink_primary()
                                                    })
                                                    .child(meta.name),
                                            )
                                            .when(is_sel, |el| {
                                                el.child(
                                                    div()
                                                        .px(theme::s(5.0))
                                                        .py(theme::s(1.0))
                                                        .rounded(theme::s(4.0))
                                                        .bg(theme::accent())
                                                        .flex()
                                                        .items_center()
                                                        .gap(theme::s(3.0))
                                                        .child(icons::icon(
                                                            icons::CHECK,
                                                            10.0,
                                                            theme::accent_fg(),
                                                        ))
                                                        .child(
                                                            div()
                                                                .text_size(theme::st(9.0))
                                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                                .text_color(theme::accent_fg())
                                                                .child("ACTIVE"),
                                                        ),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(theme::st(10.5))
                                            .text_color(theme::ink_muted())
                                            .child(meta.subtitle),
                                    ),
                            )
                            // 4 palette dots
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap(theme::s(3.0))
                                    .child(swatch_dot(p.editor_bg, p.border_widget))
                                    .child(swatch_dot(p.accent, p.border_widget))
                                    .child(swatch_dot(p.accent_link, p.border_widget))
                                    .child(swatch_dot(p.ready, p.border_widget)),
                            ),
                    ),
            );
        }
        rows.push(row);
    }

    div()
        .flex()
        .flex_col()
        .gap(theme::s(10.0))
        .children(rows)
        .into_any_element()
}

fn swatch_dot(hex: u32, border: u32) -> impl IntoElement {
    div()
        .w(theme::s(11.0))
        .h(theme::s(11.0))
        .rounded(theme::s(6.0))
        .bg(rgb(hex))
        .border_1()
        .border_color(rgb(border))
}

fn section_block(
    title: &'static str,
    desc: &'static str,
    rows: Vec<AnyElement>,
) -> impl IntoElement {
    div()
        .max_w(theme::s(780.0))
        .p(theme::s(16.0))
        .rounded(theme::s(10.0))
        .bg(theme::bg_rail())
        .border_1()
        .border_color(theme::border_subtle())
        .flex()
        .flex_col()
        .gap(theme::s(12.0))
        .child(
            div()
                .pb(theme::s(8.0))
                .border_b_1()
                .border_color(theme::border_subtle())
                .flex()
                .flex_col()
                .gap(theme::s(3.0))
                .child(
                    div()
                        .text_size(theme::st(13.5))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme::ink_bright())
                        .child(title),
                )
                .child(
                    div()
                        .text_size(theme::st(11.5))
                        .text_color(theme::ink_muted())
                        .child(desc),
                ),
        )
        .children(rows)
}

fn stepper_row(
    label: &'static str,
    sub: &'static str,
    value: String,
    on_minus: impl Fn(&mut Window, &mut gpui::App) + 'static,
    on_plus: impl Fn(&mut Window, &mut gpui::App) + 'static,
    on_reset: Option<Box<dyn Fn(&mut Window, &mut gpui::App)>>,
) -> AnyElement {
    div()
        .py(theme::s(4.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(theme::s(12.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(theme::s(2.0))
                .child(
                    div()
                        .text_size(theme::st(12.5))
                        .text_color(theme::ink_primary())
                        .child(label),
                )
                .child(
                    div()
                        .text_size(theme::st(11.0))
                        .text_color(theme::ink_muted())
                        .child(sub),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(theme::s(6.0))
                .child(step_btn(label, "−", on_minus))
                .child(
                    div()
                        .min_w(theme::s(68.0))
                        .px(theme::s(8.0))
                        .py(theme::s(4.0))
                        .rounded(theme::s(6.0))
                        .bg(theme::bg_canvas())
                        .border_1()
                        .border_color(theme::border_subtle())
                        .flex()
                        .justify_center()
                        .font_family(theme::mono_font_family())
                        .text_size(theme::st(11.5))
                        .text_color(theme::ink_bright())
                        .child(SharedString::from(value)),
                )
                .child(step_btn(label, "+", on_plus))
                .when_some(on_reset, |row, cb| {
                    row.child(step_btn(label, "Reset", move |w, cx| cb(w, cx)))
                }),
        )
        .into_any_element()
}

fn step_btn(
    scope: &'static str,
    label: &'static str,
    on_click: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(SharedString::from(format!("step-{scope}-{label}")))
        .px(theme::s(10.0))
        .py(theme::s(4.0))
        .rounded(theme::s(6.0))
        .bg(theme::bg_input())
        .border_1()
        .border_color(theme::border_strong())
        .hover(|s| s.bg(theme::bg_input_hover()).text_color(theme::ink_bright()))
        .active(|s| s.opacity(0.75))
        .text_size(theme::st(11.5))
        .text_color(theme::ink_primary())
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
        })
        .child(label)
}

fn choice_row(
    label: &'static str,
    current: &str,
    options: &[(&'static str, &'static str)],
    on_pick: impl Fn(String, &mut Window, &mut gpui::App) + 'static + Clone,
) -> AnyElement {
    let cur = current.to_string();
    div()
        .py(theme::s(4.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(theme::s(12.0))
        .child(
            div()
                .text_size(theme::st(12.5))
                .text_color(theme::ink_primary())
                .child(label),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(theme::s(5.0))
                .children(options.iter().map(|(title, val)| {
                    let active = cur == *val;
                    let cb = on_pick.clone();
                    let val_s = (*val).to_string();
                    div()
                        .id(SharedString::from(format!("choice-{label}-{val}")))
                        .px(theme::s(10.0))
                        .py(theme::s(4.0))
                        .rounded(theme::s(6.0))
                        .bg(if active {
                            theme::bg_list_active()
                        } else {
                            theme::bg_input()
                        })
                        .border_1()
                        .border_color(if active {
                            theme::accent()
                        } else {
                            theme::border_strong()
                        })
                        .hover(|s| {
                            if active {
                                s.bg(theme::bg_list_active())
                            } else {
                                s.bg(theme::bg_input_hover())
                            }
                        })
                        .active(|s| s.opacity(0.75))
                        .text_size(theme::st(11.5))
                        .text_color(if active {
                            theme::ink_bright()
                        } else {
                            theme::ink_primary()
                        })
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            cx.stop_propagation();
                            cb(val_s.clone(), w, cx);
                        })
                        .child(*title)
                })),
        )
        .into_any_element()
}

fn toggle_row(
    label: &'static str,
    sub: &'static str,
    enabled: bool,
    on_toggle: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .py(theme::s(4.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(theme::s(12.0))
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .gap(theme::s(2.0))
                .child(
                    div()
                        .text_size(theme::st(12.5))
                        .text_color(theme::ink_primary())
                        .child(label),
                )
                .child(
                    div()
                        .text_size(theme::st(11.0))
                        .text_color(theme::ink_muted())
                        .child(sub),
                ),
        )
        .child(
            div()
                .id(SharedString::from(format!("toggle-{label}")))
                .px(theme::s(12.0))
                .py(theme::s(4.5))
                .rounded(theme::s(6.0))
                .bg(if enabled {
                    theme::btn_primary_bg()
                } else {
                    theme::bg_input()
                })
                .border_1()
                .border_color(if enabled {
                    theme::accent()
                } else {
                    theme::border_strong()
                })
                .hover(|s| {
                    if enabled {
                        s.bg(theme::btn_primary_hover())
                    } else {
                        s.bg(theme::bg_input_hover())
                    }
                })
                .active(|s| s.opacity(0.75))
                .text_size(theme::st(11.5))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(if enabled {
                    theme::btn_primary_fg()
                } else {
                    theme::ink_secondary()
                })
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    cx.stop_propagation();
                    on_toggle(w, cx);
                })
                .child(if enabled { "Enabled" } else { "Disabled" }),
        )
        .into_any_element()
}
