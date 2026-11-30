use gpui::{div, prelude::*, px, AnyElement, MouseButton, SharedString, Window};

use crate::icons;
use crate::settings::DesktopSettings;
use crate::theme;
use crate::updater::UpdateStatus;

#[derive(Debug, Clone)]
pub enum SettingsAction {
    UiScaleDelta(f32),
    UiScaleReset,
    TerminalSizeDelta(f32),
    EditorSizeDelta(f32),
    SetTerminalFont(String),
    SetEditorFont(String),
    SetUiFont(String),
    ToggleShowFilesInExplorer,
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
    let s = settings.ui_scale;
    let act_close = on_action.clone();

    div()
        .flex_1()
        .h_full()
        .bg(theme::bg_canvas())
        .flex()
        .flex_col()
        .overflow_hidden()
        // Header (VS Code Settings tab header)
        .child(
            div()
                .h(px(36.0))
                .px(px(16.0))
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
                        .gap(px(8.0))
                        .child(icons::icon(icons::SETTINGS_GEAR, 15.0, theme::accent_link()))
                        .child(
                            div()
                                .text_size(theme::ui_px(13.0, s))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme::ink_bright())
                                .child("Settings"),
                        )
                        .child(
                            div()
                                .font_family(theme::mono_font_family())
                                .text_size(theme::ui_px(10.5, s))
                                .text_color(theme::ink_muted())
                                .child("~/.config/srv/desktop.json"),
                        ),
                )
                .child(
                    div()
                        .px(px(10.0))
                        .py(px(3.0))
                        .rounded(px(2.0))
                        .bg(theme::bg_input())
                        .border_1()
                        .border_color(theme::border_strong())
                        .hover(|el| el.bg(theme::bg_input_hover()).text_color(theme::ink_bright()))
                        .text_size(theme::ui_px(11.5, s))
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
                .px(px(28.0))
                .py(px(20.0))
                .flex()
                .flex_col()
                .gap(px(22.0))
                // Section 1: Typography & Scaling
                .child(section_block(
                    "Typography & UI Scale",
                    "Separate sizing for UI chrome, GPU terminal, and Live Code Editor. Shortcuts: Ctrl+=/- (active font), Ctrl+Shift+=/- (UI scale).",
                    s,
                    vec![
                        stepper_row(
                            "UI Scale",
                            "Scales sidebar, tabs, breadcrumbs, status bar, and explorer rows",
                            format!("{}%", (settings.ui_scale * 100.0).round() as i32),
                            s,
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
                            "Font size for remote PTY terminal sessions",
                            format!("{:.1} px", settings.terminal_font_size),
                            s,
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
                            s,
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
                            &[
                                ("SF Mono", "SFMono Nerd Font"),
                                ("JetBrains Mono", "JetBrainsMono Nerd Font Mono"),
                                ("Fira Code", "FiraCode Nerd Font Mono"),
                                ("Monocraft", "Monocraft"),
                            ],
                            s,
                            {
                                let cb = on_action.clone();
                                move |val, w, cx| cb(SettingsAction::SetTerminalFont(val), w, cx)
                            },
                        ),
                        choice_row(
                            "Code Editor Font Family",
                            &settings.editor_font_family,
                            &[
                                ("Monocraft", "Monocraft"),
                                ("SF Mono", "SFMono Nerd Font"),
                                ("JetBrains Mono", "JetBrainsMono Nerd Font Mono"),
                                ("Fira Code", "FiraCode Nerd Font Mono"),
                            ],
                            s,
                            {
                                let cb = on_action.clone();
                                move |val, w, cx| cb(SettingsAction::SetEditorFont(val), w, cx)
                            },
                        ),
                        choice_row(
                            "UI Font Family",
                            &settings.ui_font_family,
                            &[("Inter", "Inter"), ("SF Pro Text", "SF Pro Text")],
                            s,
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
                    "Keep the remote project filesystem directly inside the left Explorer sidebar for instant file editing and Drag & Drop.",
                    s,
                    vec![toggle_row(
                        "Show FILES in left Explorer",
                        "Automatically loads the active server/session directory on startup",
                        settings.show_files_in_explorer,
                        s,
                        {
                            let cb = on_action.clone();
                            move |w, cx| cb(SettingsAction::ToggleShowFilesInExplorer, w, cx)
                        },
                    )],
                ))
                // Section 3: High-Speed Transfer Engine
                .child(section_block(
                    "High-Speed File Transfer (Multi-TCP + Direct QUIC P2P)",
                    "Splits files into chunks with work-stealing across parallel sockets, positional pwrite zero-copy I/O, and resume support.",
                    s,
                    vec![
                        toggle_row(
                            "Direct QUIC/UDP P2P Fast-Path",
                            "Connects directly over UDP (60000-61000) bypassing reverse proxy; auto-falls back to Multi-TCP in <1.2s if UDP is blocked",
                            settings.transfer_quic_p2p,
                            s,
                            {
                                let cb = on_action.clone();
                                move |w, cx| cb(SettingsAction::ToggleQuicP2P, w, cx)
                            },
                        ),
                        choice_row(
                            "Parallel Transfer Streams",
                            &settings.transfer_streams.to_string(),
                            &[("4x", "4"), ("8x", "8"), ("12x", "12"), ("16x", "16")],
                            s,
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
                            s,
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
                            .py(px(6.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(theme::ui_px(12.5, s))
                                            .text_color(theme::ink_primary())
                                            .child("Download Folder"),
                                    )
                                    .child(
                                        div()
                                            .text_size(theme::ui_px(11.0, s))
                                            .text_color(theme::ink_muted())
                                            .child("Files downloaded from Explorer are saved here"),
                                    ),
                            )
                            .child(
                                div()
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .rounded(px(2.0))
                                    .bg(theme::bg_rail())
                                    .border_1()
                                    .border_color(theme::border_subtle())
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::ui_px(11.0, s))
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
                        s,
                        vec![
                            toggle_row(
                                "Auto-update on startup",
                                "Silently checks on launch and every 4 hours, replacing the binary atomically",
                                settings.auto_update,
                                s,
                                {
                                    let cb = on_action.clone();
                                    move |w, cx| cb(SettingsAction::ToggleAutoUpdate, w, cx)
                                },
                            ),
                            div()
                                .py(px(6.0))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(12.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .text_size(theme::ui_px(11.5, s))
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
                                        .gap(px(6.0))
                                        .when(is_applied, |row| {
                                            row.child(
                                                div()
                                                    .px(px(11.0))
                                                    .py(px(4.0))
                                                    .rounded(px(2.0))
                                                    .bg(theme::btn_primary_bg())
                                                    .hover(|st| st.bg(theme::btn_primary_hover()))
                                                    .text_size(theme::ui_px(11.5, s))
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(theme::ink_bright())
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
                                                .px(px(11.0))
                                                .py(px(4.0))
                                                .rounded(px(2.0))
                                                .bg(theme::bg_input())
                                                .border_1()
                                                .border_color(theme::border_strong())
                                                .hover(|st| st.bg(theme::bg_input_hover()).text_color(theme::ink_bright()))
                                                .text_size(theme::ui_px(11.5, s))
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

fn section_block(
    title: &'static str,
    desc: &'static str,
    scale: f32,
    rows: Vec<AnyElement>,
) -> impl IntoElement {
    div()
        .max_w(px(760.0))
        .p(px(16.0))
        .rounded(px(4.0))
        .bg(theme::bg_rail())
        .border_1()
        .border_color(theme::border_subtle())
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div()
                .pb(px(8.0))
                .border_b_1()
                .border_color(theme::border_subtle())
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(
                    div()
                        .text_size(theme::ui_px(13.5, scale))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme::ink_bright())
                        .child(title),
                )
                .child(
                    div()
                        .text_size(theme::ui_px(11.5, scale))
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
    scale: f32,
    on_minus: impl Fn(&mut Window, &mut gpui::App) + 'static,
    on_plus: impl Fn(&mut Window, &mut gpui::App) + 'static,
    on_reset: Option<Box<dyn Fn(&mut Window, &mut gpui::App)>>,
) -> AnyElement {
    div()
        .py(px(4.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(theme::ui_px(12.5, scale))
                        .text_color(theme::ink_primary())
                        .child(label),
                )
                .child(
                    div()
                        .text_size(theme::ui_px(11.0, scale))
                        .text_color(theme::ink_muted())
                        .child(sub),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(step_btn("−", scale, on_minus))
                .child(
                    div()
                        .min_w(px(68.0))
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded(px(2.0))
                        .bg(theme::bg_canvas())
                        .border_1()
                        .border_color(theme::border_subtle())
                        .flex()
                        .justify_center()
                        .font_family(theme::mono_font_family())
                        .text_size(theme::ui_px(11.5, scale))
                        .text_color(theme::ink_bright())
                        .child(SharedString::from(value)),
                )
                .child(step_btn("+", scale, on_plus))
                .when_some(on_reset, |row, cb| {
                    row.child(step_btn("Reset", scale, move |w, cx| cb(w, cx)))
                }),
        )
        .into_any_element()
}

fn step_btn(
    label: &'static str,
    scale: f32,
    on_click: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .px(px(9.0))
        .py(px(3.0))
        .rounded(px(2.0))
        .bg(theme::bg_input())
        .border_1()
        .border_color(theme::border_strong())
        .hover(|s| s.bg(theme::bg_input_hover()).text_color(theme::ink_bright()))
        .text_size(theme::ui_px(11.5, scale))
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
    scale: f32,
    on_pick: impl Fn(String, &mut Window, &mut gpui::App) + 'static + Clone,
) -> AnyElement {
    let cur = current.to_string();
    div()
        .py(px(4.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .text_size(theme::ui_px(12.5, scale))
                .text_color(theme::ink_primary())
                .child(label),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(5.0))
                .children(options.iter().map(|(title, val)| {
                    let active = cur == *val;
                    let cb = on_pick.clone();
                    let val_s = (*val).to_string();
                    div()
                        .px(px(9.0))
                        .py(px(3.5))
                        .rounded(px(2.0))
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
                        .text_size(theme::ui_px(11.5, scale))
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
    scale: f32,
    on_toggle: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .py(px(4.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(theme::ui_px(12.5, scale))
                        .text_color(theme::ink_primary())
                        .child(label),
                )
                .child(
                    div()
                        .text_size(theme::ui_px(11.0, scale))
                        .text_color(theme::ink_muted())
                        .child(sub),
                ),
        )
        .child(
            div()
                .px(px(11.0))
                .py(px(4.0))
                .rounded(px(2.0))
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
                .text_size(theme::ui_px(11.5, scale))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(if enabled {
                    theme::ink_bright()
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
