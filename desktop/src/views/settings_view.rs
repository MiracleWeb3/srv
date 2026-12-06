use gpui::{
    div, prelude::*, px, relative, rgb, Animation, AnimationExt, AnyElement, Entity, MouseButton,
    SharedString, Window,
};
use std::time::Duration;

use crate::icons;
use crate::settings::DesktopSettings;
use crate::theme::{self, ThemeId, ALL_THEMES};
use crate::transfer::engine::format_speed;
use crate::updater::{self, UpdateStatus};
use crate::views::file_tree::format_size;
use crate::views::text_input::TextInput;
use crate::views::tooltip;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    All,
    Appearance,
    Workbench,
    Notifications,
    Terminal,
    Editor,
    Transfers,
    Updates,
}

impl SettingsTab {
    pub fn index(self) -> usize {
        match self {
            Self::All => 0,
            Self::Appearance => 1,
            Self::Workbench => 2,
            Self::Notifications => 3,
            Self::Terminal => 4,
            Self::Editor => 5,
            Self::Transfers => 6,
            Self::Updates => 7,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Appearance => "Appearance",
            Self::Workbench => "Workbench",
            Self::Notifications => "Notifications & Sounds",
            Self::Terminal => "Terminal",
            Self::Editor => "Code Editor",
            Self::Transfers => "Transfers",
            Self::Updates => "Updates & About",
        }
    }
}

const ALL_SETTINGS_TABS: &[SettingsTab] = &[
    SettingsTab::All,
    SettingsTab::Appearance,
    SettingsTab::Workbench,
    SettingsTab::Notifications,
    SettingsTab::Terminal,
    SettingsTab::Editor,
    SettingsTab::Transfers,
    SettingsTab::Updates,
];

#[derive(Debug, Clone)]
pub enum SettingsAction {
    SelectTab(SettingsTab),
    HoverTab(SettingsTab, bool),
    SetTheme(String),
    ToggleReducedMotion,
    UiScaleDelta(f32),
    UiScaleReset,
    TerminalSizeDelta(f32),
    EditorSizeDelta(f32),
    TerminalLineHeightDelta(f32),
    TerminalLineHeightReset,
    EditorLineHeightDelta(f32),
    EditorLineHeightReset,
    SetTerminalFont(String),
    SetEditorFont(String),
    SetUiFont(String),
    SetTerminalCursorShape(String),
    SetTerminalScrollback(usize),
    ToggleShowFilesInExplorer,
    ToggleAutoOpenSession,
    ToggleSidebarRight,
    ToggleSwapBlocks,
    ToggleOpenFilesInWindow,
    ToggleFollowAgentCode,
    SetDefaultAgent(String),
    TogglePredictiveEcho,
    ToggleCopyOnSelect,
    ToggleNotifyOnWaiting,
    ToggleNotifySound,
    ToggleNotifyBackgroundOnly,
    ToggleNotifySystemOverlay,
    ToggleNotifyOnQuestion,
    ToggleNotifyOnCompleted,
    ToggleNotifyOnError,
    ToggleNotifyOnBell,
    NotifyVolumeDelta(f32),
    NotifyVolumeReset,
    SetNotifySoundPreset(String),
    TestNotificationSound(crate::notifications::NotificationKind),
    TestNotification,
    SetEditorTabSize(usize),
    TerminalScrollDelta(f32),
    TerminalScrollReset,
    TuiWheelDelta(f32),
    TuiWheelReset,
    EditorScrollDelta(f32),
    EditorScrollReset,
    SetTransferStreams(usize),
    SetTransferChunkMb(usize),
    ToggleQuicP2P,
    ApplyDownloadDir,
    SetDownloadDirPreset(String),
    SetUpdateSource(String),
    ApplyCustomReleaseUrl,
    ToggleAutoUpdate,
    CheckForUpdates,
    CancelUpdate,
    RestartForUpdate,
    CopyManualUpdateCmd,
    OpenReleasesPage,
    CopyConfigPath,
    ResetDefaults,
    Close,
}

#[allow(clippy::too_many_arguments)]
pub fn render_settings_view(
    settings: &DesktopSettings,
    active_tab: SettingsTab,
    tab_anim_seq: u64,
    _tab_anim_dir: i8,
    tab_hover: &theme::HoverCrossfade<SettingsTab>,
    update_status: &UpdateStatus,
    agent_choices: &[(String, String)],
    download_input: &Entity<TextInput>,
    mirror_input: &Entity<TextInput>,
    on_action: impl Fn(SettingsAction, &mut Window, &mut gpui::App) + 'static + Clone,
) -> AnyElement {
    let act_close = on_action.clone();
    let act_reset = on_action.clone();
    let act_cfg = on_action.clone();
    let active_theme = ThemeId::from_key(&settings.theme);
    let version_str = format!("v{}", updater::app_version());

    let mut default_agent_opts: Vec<(String, String)> = vec![("auto".into(), "Auto (Most Used)".into())];
    for (id, name) in agent_choices {
        default_agent_opts.push((id.clone(), name.clone()));
    }

    let make_theme_card = || {
        section_block(
            "Color Theme",
            "Switches the interface, editor syntax colors, and terminal palette immediately.",
            vec![render_theme_grid(active_theme, on_action.clone())],
        )
        .into_any_element()
    };

    let make_scale_rows = || {
        let term_reset_delta = theme::DEFAULT_FONT_SIZE - settings.terminal_font_size;
        let editor_reset_delta = theme::DEFAULT_FONT_SIZE - settings.editor_font_size;
        vec![
            stepper_row(
                "UI Scale",
                "Scales panels, menus, tabs, and controls uniformly (Ctrl+Shift+=/-)",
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
                "Font size for terminal sessions (Ctrl+=/-)",
                format!("{:.1} px", settings.terminal_font_size),
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::TerminalSizeDelta(-0.5), w, cx)
                },
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::TerminalSizeDelta(0.5), w, cx)
                },
                Some({
                    let cb = on_action.clone();
                    Box::new(move |w, cx| cb(SettingsAction::TerminalSizeDelta(term_reset_delta), w, cx))
                }),
            ),
            stepper_row(
                "Terminal Line Height",
                "Vertical row spacing multiplier in terminal panes",
                format!("{:.2}x", settings.terminal_line_height),
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::TerminalLineHeightDelta(-0.05), w, cx)
                },
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::TerminalLineHeightDelta(0.05), w, cx)
                },
                Some({
                    let cb = on_action.clone();
                    Box::new(move |w, cx| cb(SettingsAction::TerminalLineHeightReset, w, cx))
                }),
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
                Some({
                    let cb = on_action.clone();
                    Box::new(move |w, cx| cb(SettingsAction::EditorSizeDelta(editor_reset_delta), w, cx))
                }),
            ),
            stepper_row(
                "Code Editor Line Height",
                "Vertical row spacing multiplier in live code editor tabs",
                format!("{:.2}x", settings.editor_line_height),
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::EditorLineHeightDelta(-0.05), w, cx)
                },
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::EditorLineHeightDelta(0.05), w, cx)
                },
                Some({
                    let cb = on_action.clone();
                    Box::new(move |w, cx| cb(SettingsAction::EditorLineHeightReset, w, cx))
                }),
            ),
        ]
    };

    let make_font_rows = || {
        #[cfg(target_os = "windows")]
        const TERM_FONTS: &[(&str, &str)] = &[
            ("Cascadia Mono", "Cascadia Mono"),
            ("Consolas", "Consolas"),
            ("JetBrains Mono", "JetBrainsMono Nerd Font Mono"),
            ("Fira Code", "FiraCode Nerd Font Mono"),
            ("Monocraft", "Monocraft"),
        ];
        #[cfg(target_os = "macos")]
        const TERM_FONTS: &[(&str, &str)] = &[
            ("SF Mono", "SFMono Nerd Font"),
            ("Menlo", "Menlo"),
            ("JetBrains Mono", "JetBrainsMono Nerd Font Mono"),
            ("Fira Code", "FiraCode Nerd Font Mono"),
            ("Monocraft", "Monocraft"),
        ];
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        const TERM_FONTS: &[(&str, &str)] = &[
            ("SF Mono", "SFMono Nerd Font"),
            ("JetBrains Mono", "JetBrainsMono Nerd Font Mono"),
            ("DejaVu Sans Mono", "DejaVu Sans Mono"),
            ("Fira Code", "FiraCode Nerd Font Mono"),
            ("Monocraft", "Monocraft"),
        ];

        #[cfg(target_os = "windows")]
        const EDITOR_FONTS: &[(&str, &str)] = &[
            ("Cascadia Mono", "Cascadia Mono"),
            ("Consolas", "Consolas"),
            ("JetBrains Mono", "JetBrainsMono Nerd Font Mono"),
            ("Fira Code", "FiraCode Nerd Font Mono"),
            ("Monocraft", "Monocraft"),
        ];
        #[cfg(target_os = "macos")]
        const EDITOR_FONTS: &[(&str, &str)] = &[
            ("SF Mono", "SFMono Nerd Font"),
            ("JetBrains Mono", "JetBrainsMono Nerd Font Mono"),
            ("Fira Code", "FiraCode Nerd Font Mono"),
            ("Menlo", "Menlo"),
            ("Monocraft", "Monocraft"),
        ];
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        const EDITOR_FONTS: &[(&str, &str)] = &[
            ("SF Mono", "SFMono Nerd Font"),
            ("JetBrains Mono", "JetBrainsMono Nerd Font Mono"),
            ("DejaVu Sans Mono", "DejaVu Sans Mono"),
            ("Fira Code", "FiraCode Nerd Font Mono"),
            ("Monocraft", "Monocraft"),
        ];

        #[cfg(target_os = "windows")]
        const UI_FONTS: &[(&str, &str)] = &[("Segoe UI", "Segoe UI"), ("Inter", "Inter")];
        #[cfg(target_os = "macos")]
        const UI_FONTS: &[(&str, &str)] = &[("SF Pro Text", "SF Pro Text"), ("Inter", "Inter")];
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        const UI_FONTS: &[(&str, &str)] = &[
            ("Inter", "Inter"),
            ("SF Pro Text", "SF Pro Text"),
            ("Noto Sans", "Noto Sans"),
            ("DejaVu Sans", "DejaVu Sans"),
        ];

        vec![
            choice_row("Terminal Font Family", &settings.terminal_font_family, TERM_FONTS, {
                let cb = on_action.clone();
                move |val, w, cx| cb(SettingsAction::SetTerminalFont(val), w, cx)
            }),
            choice_row("Code Editor Font Family", &settings.editor_font_family, EDITOR_FONTS, {
                let cb = on_action.clone();
                move |val, w, cx| cb(SettingsAction::SetEditorFont(val), w, cx)
            }),
            choice_row("UI Font Family", &settings.ui_font_family, UI_FONTS, {
                let cb = on_action.clone();
                move |val, w, cx| cb(SettingsAction::SetUiFont(val), w, cx)
            }),
        ]
    };

    let make_motion_rows = || {
        vec![toggle_row(
            "Reduced Motion",
            "Disables interface transitions and animated hover fades across the workbench",
            settings.reduced_motion,
            {
                let cb = on_action.clone();
                move |w, cx| cb(SettingsAction::ToggleReducedMotion, w, cx)
            },
        )]
    };

    let make_wb_layout_rows = || {
        vec![
            choice_row(
                "Explorer Sidebar Side",
                if settings.sidebar_right { "right" } else { "left" },
                &[("Left", "left"), ("Right", "right")],
                {
                    let cb = on_action.clone();
                    let is_right = settings.sidebar_right;
                    move |val, w, cx| {
                        let want_right = val == "right";
                        if want_right != is_right {
                            cb(SettingsAction::ToggleSidebarRight, w, cx);
                        }
                    }
                },
            ),
            choice_row(
                "Split Pane Arrangement",
                if settings.swap_blocks { "agent-left" } else { "code-left" },
                &[("Code | Agent", "code-left"), ("Agent | Code", "agent-left")],
                {
                    let cb = on_action.clone();
                    let swapped = settings.swap_blocks;
                    move |val, w, cx| {
                        let want_swap = val == "agent-left";
                        if want_swap != swapped {
                            cb(SettingsAction::ToggleSwapBlocks, w, cx);
                        }
                    }
                },
            ),
            toggle_row(
                "Show File Tree in Explorer",
                "Automatically syncs and loads the active server/session directory",
                settings.show_files_in_explorer,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleShowFilesInExplorer, w, cx)
                },
            ),
        ]
    };

    let make_wb_session_rows = || {
        vec![
            toggle_row(
                "Auto-Open First Session on Launch",
                "Opens the first live session automatically once per server connection",
                settings.auto_open_session,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleAutoOpenSession, w, cx)
                },
            ),
            choice_row_owned(
                "Default New-Session Agent",
                &settings.default_agent,
                &default_agent_opts,
                {
                    let cb = on_action.clone();
                    move |val, w, cx| cb(SettingsAction::SetDefaultAgent(val), w, cx)
                },
            ),
        ]
    };

    let make_notif_delivery_rows = || {
        let notif_disabled = !settings.notify_on_waiting;
        vec![
            toggle_row(
                "Enable Notifications",
                "Master switch for in-app cards, floating desktop overlays, and OS alerts",
                settings.notify_on_waiting,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleNotifyOnWaiting, w, cx)
                },
            ),
            toggle_row_opt(
                "Only When SRV Is in Background",
                "Suppress alerts and sounds while you are actively viewing the SRV window",
                settings.notify_background_only,
                notif_disabled,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleNotifyBackgroundOnly, w, cx)
                },
            ),
            toggle_row_opt(
                "Floating System Overlay / OS Push",
                "Show desktop-wide cards over other apps when unfocused (disable for in-app cards only)",
                settings.notify_system_overlay,
                notif_disabled,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleNotifySystemOverlay, w, cx)
                },
            ),
            toggle_row_opt(
                "Questions & Approvals",
                "Notify when an agent asks a question or waits for permission",
                settings.notify_on_question,
                notif_disabled,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleNotifyOnQuestion, w, cx)
                },
            ),
            toggle_row_opt(
                "Task Completed (Done)",
                "Notify when an agent finishes a run and settles back to idle",
                settings.notify_on_completed,
                notif_disabled,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleNotifyOnCompleted, w, cx)
                },
            ),
            toggle_row_opt(
                "Errors, Stalls & Exits",
                "Notify on rate limits, crashes, stalls, or exited sessions",
                settings.notify_on_error,
                notif_disabled,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleNotifyOnError, w, cx)
                },
            ),
            toggle_row_opt(
                "Checkpoints & Terminal Bell",
                "Show quiet alerts for background tab progress pings and terminal bell chimes",
                settings.notify_on_bell,
                notif_disabled,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleNotifyOnBell, w, cx)
                },
            ),
        ]
    };

    let make_notif_sound_rows = || {
        use crate::notifications::NotificationKind;
        let sound_disabled = !settings.notify_sound;
        let card_disabled = !settings.notify_on_waiting;
        let cb_q = on_action.clone();
        let cb_d = on_action.clone();
        let cb_e = on_action.clone();
        let cb_card = on_action.clone();
        vec![
            toggle_row(
                "Enable Sound Alerts",
                "Master switch for audible chimes (right-click the status bar bell to mute anytime)",
                settings.notify_sound,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleNotifySound, w, cx)
                },
            ),
            stepper_row_opt(
                "Sound Volume",
                "Volume level for alert chimes (0% mutes audio)",
                format!("{}%", (settings.notify_sound_volume * 100.0).round() as i32),
                sound_disabled,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::NotifyVolumeDelta(-0.10), w, cx)
                },
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::NotifyVolumeDelta(0.10), w, cx)
                },
                Some(Box::new({
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::NotifyVolumeReset, w, cx)
                })),
            ),
            choice_row_opt(
                "Sound Style",
                &settings.notify_sound_preset,
                &[
                    ("Warm Chime", "chime"),
                    ("Soft Bell", "bell"),
                    ("Glass Ping", "ping"),
                    ("Arcade Blip", "retro"),
                    ("Quiet Tick", "subtle"),
                ],
                sound_disabled,
                {
                    let cb = on_action.clone();
                    move |val, w, cx| cb(SettingsAction::SetNotifySoundPreset(val.to_string()), w, cx)
                },
            ),
            div()
                .py(theme::s(6.0))
                .flex()
                .flex_col()
                .gap(theme::s(8.0))
                .child(
                    div()
                        .when(sound_disabled && card_disabled, |el| el.opacity(0.42))
                        .flex()
                        .flex_col()
                        .gap(theme::s(2.0))
                        .child(
                            div()
                                .text_size(theme::st(12.5))
                                .text_color(theme::ink_primary())
                                .child("Preview Sounds & Alert Card"),
                        )
                        .child(
                            div()
                                .text_size(theme::st(11.0))
                                .text_color(theme::ink_muted())
                                .child("Audition each event tone or trigger a live notification card right now"),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(theme::s(6.0))
                        .child(small_btn_opt(
                            "test-snd-question",
                            "Question Tone",
                            sound_disabled,
                            move |w, cx| {
                                cb_q(
                                    SettingsAction::TestNotificationSound(
                                        NotificationKind::Question,
                                    ),
                                    w,
                                    cx,
                                );
                            },
                        ))
                        .child(small_btn_opt(
                            "test-snd-done",
                            "Done Tone",
                            sound_disabled,
                            move |w, cx| {
                                cb_d(
                                    SettingsAction::TestNotificationSound(
                                        NotificationKind::Completed,
                                    ),
                                    w,
                                    cx,
                                );
                            },
                        ))
                        .child(small_btn_opt(
                            "test-snd-error",
                            "Error Tone",
                            sound_disabled,
                            move |w, cx| {
                                cb_e(
                                    SettingsAction::TestNotificationSound(
                                        NotificationKind::Stalled,
                                    ),
                                    w,
                                    cx,
                                );
                            },
                        ))
                        .child(small_btn_opt(
                            "settings-test-notification-btn",
                            "Test Alert Card",
                            card_disabled,
                            move |w, cx| {
                                cb_card(SettingsAction::TestNotification, w, cx);
                            },
                        )),
                )
                .into_any_element(),
        ]
    };

    let make_term_render_rows = || {
        vec![
            choice_row(
                "Terminal Cursor Shape",
                &settings.terminal_cursor_shape,
                &[
                    ("Auto (App)", "auto"),
                    ("Block", "block"),
                    ("Beam |", "beam"),
                    ("Underline _", "underline"),
                ],
                {
                    let cb = on_action.clone();
                    move |val, w, cx| cb(SettingsAction::SetTerminalCursorShape(val), w, cx)
                },
            ),
            choice_row(
                "Scrollback Buffer (New Tabs)",
                &settings.terminal_scrollback.to_string(),
                &[
                    ("2k lines", "2000"),
                    ("4k lines", "4000"),
                    ("10k lines", "10000"),
                    ("25k lines", "25000"),
                    ("50k lines", "50000"),
                ],
                {
                    let cb = on_action.clone();
                    move |val, w, cx| {
                        if let Ok(n) = val.parse::<usize>() {
                            cb(SettingsAction::SetTerminalScrollback(n), w, cx);
                        }
                    }
                },
            ),
            toggle_row(
                "Predictive Local Echo",
                "Shows typed characters immediately on slow connections before the server replies",
                settings.predictive_echo,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::TogglePredictiveEcho, w, cx)
                },
            ),
            toggle_row(
                "Copy Selection on Mouse Release",
                "Automatically copies highlighted terminal text to the clipboard when releasing Left click",
                settings.copy_on_select,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleCopyOnSelect, w, cx)
                },
            ),
        ]
    };

    let make_term_scroll_rows = || {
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
                "Full-Screen App Wheel Speed",
                "Wheel sensitivity inside full-screen terminal apps (Claude Code, OpenCode, Vim, tmux)",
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
        ]
    };

    let make_editor_follow_rows = || {
        vec![
            toggle_row(
                "Open Files in Separate Window",
                "Open clicked files, images, and links in a separate window instead of an inline split pane",
                settings.open_files_in_window,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleOpenFilesInWindow, w, cx)
                },
            ),
            toggle_row(
                "Follow Agent Live Edits",
                "Automatically opens, scrolls to, and highlights files as your AI agent reads or modifies them",
                settings.follow_agent_code,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleFollowAgentCode, w, cx)
                },
            ),
            choice_row(
                "Tab Width",
                &settings.editor_tab_size.to_string(),
                &[("2 spaces", "2"), ("4 spaces", "4"), ("8 spaces", "8")],
                {
                    let cb = on_action.clone();
                    move |val, w, cx| {
                        if let Ok(n) = val.parse::<usize>() {
                            cb(SettingsAction::SetEditorTabSize(n), w, cx);
                        }
                    }
                },
            ),
        ]
    };

    let make_editor_scroll_rows = || {
        vec![stepper_row(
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
        )]
    };

    let make_xfer_engine_rows = || {
        vec![
            toggle_row(
                "Direct Fast-Path Transfers",
                "Uses a fast direct UDP connection when available, falling back automatically if blocked",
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
        ]
    };

    let make_xfer_dest_rows = || {
        let cb_dl_apply = on_action.clone();
        let cb_dl_home = on_action.clone();
        let cb_dl_desk = on_action.clone();
        vec![div()
            .py(theme::s(4.0))
            .flex()
            .flex_col()
            .gap(theme::s(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(theme::s(10.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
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
                                    .child("Enter a local folder path (supports ~ or full paths), then press Enter or Save"),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(theme::s(5.0))
                            .child(small_btn("dl-preset-downloads", "~/Downloads", move |w, cx| {
                                cb_dl_home(SettingsAction::SetDownloadDirPreset("~/Downloads".into()), w, cx);
                            }))
                            .child(small_btn("dl-preset-desktop", "~/Desktop", move |w, cx| {
                                cb_dl_desk(SettingsAction::SetDownloadDirPreset("~/Desktop".into()), w, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme::s(8.0))
                    .child(div().flex_1().min_w_0().child(download_input.clone()))
                    .child(small_btn("dl-dir-apply", "Save Path", move |w, cx| {
                        cb_dl_apply(SettingsAction::ApplyDownloadDir, w, cx);
                    })),
            )
            .into_any_element()]
    };

    let mut content = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(theme::s(16.0));

    match active_tab {
        SettingsTab::All => {
            let mut typo_rows = make_scale_rows();
            typo_rows.extend(make_font_rows());
            typo_rows.extend(make_motion_rows());
            let mut wb_rows = make_wb_layout_rows();
            wb_rows.extend(make_wb_session_rows());
            let mut term_rows = make_term_render_rows();
            term_rows.extend(make_term_scroll_rows());
            let mut ed_rows = make_editor_follow_rows();
            ed_rows.extend(make_editor_scroll_rows());
            let mut xfer_rows = make_xfer_engine_rows();
            xfer_rows.extend(make_xfer_dest_rows());

            content = content
                .child(make_theme_card())
                .child(two_col_row(
                    section_block(
                        "Typography, Scale & Motion",
                        "UI Scale resizes the interface uniformly. Terminal and Editor fonts stay independent.",
                        typo_rows,
                    )
                    .into_any_element(),
                    section_block(
                        "Workbench & Layout",
                        "Control Explorer docking, split arrangement, and session startup.",
                        wb_rows,
                    )
                    .into_any_element(),
                ))
                .child(two_col_row(
                    section_block(
                        "Notifications & Delivery",
                        "Choose which agent events trigger alerts and whether they appear only in background.",
                        make_notif_delivery_rows(),
                    )
                    .into_any_element(),
                    section_block(
                        "Sound Alerts & Chimes",
                        "Adjust alert volume, switch chime styles, and audition tones directly.",
                        make_notif_sound_rows(),
                    )
                    .into_any_element(),
                ))
                .child(two_col_row(
                    section_block(
                        "Terminal & Agent Streaming",
                        "Tune terminal rendering, cursor style, clipboard selection, instant typing, and wheel speed.",
                        term_rows,
                    )
                    .into_any_element(),
                    section_block(
                        "Code Editor & Live Agent Follow",
                        "Configure live file diff watching, indent width, and code scrolling.",
                        ed_rows,
                    )
                    .into_any_element(),
                ))
                .child(two_col_row(
                    section_block(
                        "Fast File Transfers",
                        "Splits large files across parallel connections with automatic resume.",
                        xfer_rows,
                    )
                    .into_any_element(),
                    render_updates_section(
                        settings,
                        update_status,
                        mirror_input,
                        on_action.clone(),
                    ),
                ));
        }
        SettingsTab::Appearance => {
            let right_col = div()
                .w_full()
                .flex()
                .flex_col()
                .gap(theme::s(16.0))
                .child(section_block(
                    "Font Families",
                    "Select monospace faces for Terminal and Code Editor, plus clean sans-serif for the interface.",
                    make_font_rows(),
                ))
                .child(section_block(
                    "Motion & Accessibility",
                    "Reduce visual motion for calmer navigation and instant panel transitions.",
                    make_motion_rows(),
                ))
                .into_any_element();
            content = content.child(make_theme_card()).child(two_col_row(
                section_block(
                    "Scale & Sizing",
                    "Resize interface controls uniformly while keeping terminal and editor font sizes independent.",
                    make_scale_rows(),
                )
                .into_any_element(),
                right_col,
            ));
        }
        SettingsTab::Workbench => {
            content = content.child(two_col_row(
                section_block(
                    "Layout & Explorer",
                    "Control Explorer docking side, Code | Agent split orientation, and file tree sync.",
                    make_wb_layout_rows(),
                )
                .into_any_element(),
                section_block(
                    "Sessions & Startup",
                    "Configure startup session restore and default AI agent.",
                    make_wb_session_rows(),
                )
                .into_any_element(),
            ));
        }
        SettingsTab::Notifications => {
            content = content.child(two_col_row(
                section_block(
                    "Notifications & Delivery",
                    "Choose which events notify you, background-only mode, and floating desktop overlays.",
                    make_notif_delivery_rows(),
                )
                .into_any_element(),
                section_block(
                    "Sound Alerts & Chimes",
                    "Configure sound volume, pick your preferred chime style, and test tones live.",
                    make_notif_sound_rows(),
                )
                .into_any_element(),
            ));
        }
        SettingsTab::Terminal => {
            content = content.child(two_col_row(
                section_block(
                    "Rendering & Clipboard",
                    "Cursor shape, scrollback history capacity, predictive local echo, and copy-on-select.",
                    make_term_render_rows(),
                )
                .into_any_element(),
                section_block(
                    "Scrolling & Wheel Sensitivity",
                    "Separate wheel speeds for terminal history and full-screen terminal apps.",
                    make_term_scroll_rows(),
                )
                .into_any_element(),
            ));
        }
        SettingsTab::Editor => {
            content = content.child(two_col_row(
                section_block(
                    "Live Agent Follow & Formatting",
                    "Automatically track files edited by your AI agent and configure indentation width.",
                    make_editor_follow_rows(),
                )
                .into_any_element(),
                section_block(
                    "Scrolling & Navigation",
                    "Tune vertical and horizontal scroll speed inside File View & Code Editor tabs.",
                    make_editor_scroll_rows(),
                )
                .into_any_element(),
            ));
        }
        SettingsTab::Transfers => {
            content = content.child(two_col_row(
                section_block(
                    "Transfer Engine",
                    "Accelerates large uploads and downloads across parallel connections with automatic fallback.",
                    make_xfer_engine_rows(),
                )
                .into_any_element(),
                section_block(
                    "Download Destination",
                    "Choose where explicit PC file downloads are saved (images & code open directly in SRV).",
                    make_xfer_dest_rows(),
                )
                .into_any_element(),
            ));
        }
        SettingsTab::Updates => {
            let (upd_left, upd_right) = render_updates_split_cards(
                settings,
                update_status,
                mirror_input,
                on_action.clone(),
            );
            content = content.child(two_col_row(upd_left, upd_right));
        }
    }

    // Separated danger footer row for resetting all preferences (never placed next to "Done").
    content = content.child(
        div()
            .mt(theme::s(8.0))
            .p(theme::s(14.0))
            .rounded(theme::s(10.0))
            .bg(theme::bg_rail())
            .border_1()
            .border_color(theme::border_subtle())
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
                            .text_size(theme::st(12.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme::ink_primary())
                            .child("Reset All Settings"),
                    )
                    .child(
                        div()
                            .text_size(theme::st(11.0))
                            .text_color(theme::ink_muted())
                            .child("Restore appearance, notifications, terminal, editor, and transfer preferences to defaults."),
                    ),
            )
            .child(
                div()
                    .id("settings-reset-all-btn")
                    .flex_shrink_0()
                    .px(theme::s(11.0))
                    .py(theme::s(5.0))
                    .rounded(theme::s(6.0))
                    .bg(theme::danger_tint())
                    .border_1()
                    .border_color(theme::danger())
                    .hover(|el| el.bg(theme::danger()).text_color(theme::ink_bright()))
                    .active(|s| s.opacity(0.75))
                    .tooltip(tooltip::tip(
                        "Restore all settings to defaults (asks for confirmation)",
                        None,
                    ))
                    .text_size(theme::st(11.5))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(theme::danger())
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                        cx.stop_propagation();
                        act_reset(SettingsAction::ResetDefaults, w, cx);
                    })
                    .child("Reset Defaults..."),
            ),
    );

    let animated_content: AnyElement = if settings.reduced_motion || tab_anim_seq == 0 {
        content.into_any_element()
    } else {
        content
            .with_animation(
                SharedString::from(format!("settings-tab-body-{tab_anim_seq}")),
                Animation::new(Duration::from_millis(120)).with_easing(theme::ease_out_cubic),
                |el, d| el.opacity(0.25 + 0.75 * d),
            )
            .into_any_element()
    };

    let body = div()
        .id("settings-scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .px(theme::s(18.0))
        .py(theme::s(14.0))
        .child(animated_content);

    div()
        .flex_1()
        .min_h_0()
        .h_full()
        .bg(theme::bg_canvas())
        .flex()
        .flex_col()
        .overflow_hidden()
        // Settings Header
        .child(
            div()
                .h(theme::s(38.0))
                .px(theme::s(16.0))
                .bg(theme::bg_rail())
                .border_b_1()
                .border_color(theme::border_subtle())
                .flex()
                .items_center()
                .justify_between()
                .gap(theme::s(10.0))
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
                                .px(theme::s(6.0))
                                .py(theme::s(1.5))
                                .rounded(theme::s(5.0))
                                .bg(theme::bg_elevated())
                                .border_1()
                                .border_color(theme::border_strong())
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(10.5))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme::accent_link())
                                .child(SharedString::from(format!(
                                    "{version_str} · {}",
                                    updater::target_label()
                                ))),
                        )
                        .child(
                            div()
                                .id("settings-cfg-path")
                                .h(theme::s(24.0))
                                .px(theme::s(8.0))
                                .rounded(theme::s(5.0))
                                .bg(theme::bg_canvas())
                                .border_1()
                                .border_color(theme::border_subtle())
                                .hover(|s| {
                                    s.bg(theme::bg_elevated())
                                        .border_color(theme::border_strong())
                                        .text_color(theme::ink_primary())
                                })
                                .active(|s| s.opacity(0.75))
                                .tooltip(tooltip::tip("Copy config file path", None))
                                .flex()
                                .items_center()
                                .gap(theme::s(5.0))
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(10.5))
                                .text_color(theme::ink_muted())
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                    cx.stop_propagation();
                                    act_cfg(SettingsAction::CopyConfigPath, w, cx);
                                })
                                .child(icons::icon(icons::COPY, 11.5, theme::ink_muted()))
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
                        .flex()
                        .items_center()
                        .gap(theme::s(6.0))
                        .text_size(theme::st(11.5))
                        .text_color(theme::ink_primary())
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            cx.stop_propagation();
                            act_close(SettingsAction::Close, w, cx);
                        })
                        .child("Done")
                        .child(
                            div()
                                .px(theme::s(4.5))
                                .py(theme::s(0.5))
                                .rounded(theme::s(3.0))
                                .bg(theme::bg_canvas())
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(10.0))
                                .text_color(theme::ink_muted())
                                .child("Esc"),
                        ),
                ),
        )
        // Quick Category Filter Bar with animated active indicator
        .child(
            div()
                .px(theme::s(18.0))
                .py(theme::s(8.0))
                .bg(theme::bg_canvas())
                .border_b_1()
                .border_color(theme::border_subtle())
                .flex()
                .flex_wrap()
                .items_center()
                .gap(theme::s(6.0))
                .children(ALL_SETTINGS_TABS.iter().map(|&tab| {
                    let selected = tab == active_tab;
                    let cb = on_action.clone();
                    let cb_hov = on_action.clone();
                    let hov_bg = if selected || settings.reduced_motion {
                        None
                    } else {
                        theme::hover_backdrop(
                            &format!("set-tab-hov-{}", tab.index()),
                            tab_hover.entering(&tab),
                            tab_hover.leaving(&tab),
                            theme::bg_elevated(),
                            theme::s(7.0),
                        )
                    };
                    let pill = div()
                        .id(SharedString::from(format!("settings-tab-{}", tab.label())))
                        .relative()
                        .overflow_hidden()
                        .px(theme::s(11.0))
                        .py(theme::s(4.5))
                        .rounded(theme::s(7.0))
                        .bg(if selected {
                            theme::bg_list_active()
                        } else if settings.reduced_motion && tab_hover.is_hovered(&tab) {
                            theme::bg_elevated()
                        } else {
                            theme::bg_rail()
                        })
                        .border_1()
                        .border_color(if selected {
                            theme::accent()
                        } else {
                            theme::border_subtle()
                        })
                        .on_hover(move |&entered, w, cx| {
                            cb_hov(SettingsAction::HoverTab(tab, entered), w, cx);
                        })
                        .active(|s| s.opacity(0.8))
                        .text_size(theme::st(11.5))
                        .font_weight(if selected {
                            gpui::FontWeight::SEMIBOLD
                        } else {
                            gpui::FontWeight::NORMAL
                        })
                        .text_color(if selected || tab_hover.is_hovered(&tab) {
                            theme::ink_bright()
                        } else {
                            theme::ink_secondary()
                        })
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            cx.stop_propagation();
                            cb(SettingsAction::SelectTab(tab), w, cx);
                        })
                        .when_some(hov_bg, |el, b| el.child(b))
                        .child(tab.label())
                        .when(selected, |el| {
                            let bar = div()
                                .absolute()
                                .bottom_0()
                                .left_0()
                                .h(px(2.0))
                                .bg(theme::accent());
                            if settings.reduced_motion {
                                el.child(bar.w_full())
                            } else {
                                el.child(bar.with_animation(
                                    SharedString::from(format!(
                                        "settings-tab-ind-{}-{tab_anim_seq}",
                                        tab.index()
                                    )),
                                    Animation::new(Duration::from_millis(130))
                                        .with_easing(theme::ease_out_cubic),
                                    |bar, d| {
                                        bar.w(relative(0.2 + 0.8 * d))
                                            .opacity(0.3 + 0.7 * d)
                                    },
                                ))
                            }
                        });
                    if selected && tab_anim_seq > 0 && !settings.reduced_motion {
                        pill.with_animation(
                            SharedString::from(format!(
                                "settings-tab-pill-{}-{tab_anim_seq}",
                                tab.index()
                            )),
                            Animation::new(Duration::from_millis(120))
                                .with_easing(theme::ease_out_cubic),
                            |el, d| el.opacity(0.72 + 0.28 * d),
                        )
                        .into_any_element()
                    } else {
                        pill.into_any_element()
                    }
                })),
        )
        // Scrollable Settings Body
        .child(body)
        .into_any_element()
}

fn render_updates_split_cards(
    settings: &DesktopSettings,
    update_status: &UpdateStatus,
    mirror_input: &Entity<TextInput>,
    on_action: impl Fn(SettingsAction, &mut Window, &mut gpui::App) + 'static + Clone,
) -> (AnyElement, AnyElement) {
    let cur_ver = updater::app_version();
    let target = updater::target_label();
    let exe_path = updater::current_exe_display();
    let manual_cmd = updater::manual_update_command();
    let (status_text, status_color, dl_frac) = format_update_status_line(update_status, cur_ver);

    let is_applied = matches!(update_status, UpdateStatus::Applied { .. });
    let is_busy = update_status.is_busy();
    let cb_check = on_action.clone();
    let cb_cancel = on_action.clone();
    let cb_restart = on_action.clone();
    let cb_mirror_apply = on_action.clone();
    let cb_copy_cmd = on_action.clone();
    let cb_open_rel = on_action.clone();

    let left = section_block(
        "Installed Version & 1-Click Update",
        "Checks Mirror and GitHub for updates with fast parallel downloads and checksum verification.",
        vec![
            div()
                .p(theme::s(10.0))
                .rounded(theme::s(8.0))
                .bg(theme::bg_canvas())
                .border_1()
                .border_color(theme::border_subtle())
                .flex()
                .flex_col()
                .gap(theme::s(5.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(theme::s(10.0))
                        .child(
                            div()
                                .text_size(theme::st(12.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme::ink_bright())
                                .child(SharedString::from(format!("SRV Desktop v{cur_ver}"))),
                        )
                        .child(
                            div()
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(10.5))
                                .text_color(theme::ink_secondary())
                                .child(SharedString::from(target)),
                        ),
                )
                .child(
                    div()
                        .font_family(theme::mono_font_family())
                        .text_size(theme::st(10.5))
                        .text_color(theme::ink_muted())
                        .child(SharedString::from(format!("Binary: {exe_path}"))),
                )
                .into_any_element(),
            div()
                .py(theme::s(4.0))
                .flex()
                .flex_col()
                .gap(theme::s(8.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(theme::s(12.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(theme::st(11.5))
                                .text_color(status_color)
                                .child(SharedString::from(status_text)),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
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
                                .when(is_busy, |row| {
                                    row.child(small_btn(
                                        "settings-cancel-update-btn",
                                        "Cancel",
                                        move |w, cx| cb_cancel(SettingsAction::CancelUpdate, w, cx),
                                    ))
                                })
                                .when(!is_busy, |row| {
                                    row.child(
                                        div()
                                            .id("settings-check-update-btn")
                                            .px(theme::s(12.0))
                                            .py(theme::s(5.0))
                                            .rounded(theme::s(6.0))
                                            .bg(theme::bg_input())
                                            .border_1()
                                            .border_color(theme::border_strong())
                                            .hover(|st| {
                                                st.bg(theme::bg_input_hover())
                                                    .text_color(theme::ink_bright())
                                            })
                                            .active(|s| s.opacity(0.75))
                                            .text_size(theme::st(11.5))
                                            .text_color(theme::ink_primary())
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                                cx.stop_propagation();
                                                cb_check(SettingsAction::CheckForUpdates, w, cx);
                                            })
                                            .child("Check & Update"),
                                    )
                                }),
                        ),
                )
                .when_some(dl_frac, |el, frac| {
                    el.child(
                        div()
                            .h(theme::s(6.0))
                            .w_full()
                            .rounded(theme::s(3.0))
                            .bg(theme::bg_canvas())
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(frac))
                                    .rounded(theme::s(3.0))
                                    .bg(theme::accent()),
                            ),
                    )
                })
                .into_any_element(),
            toggle_row(
                "Auto-update on startup",
                "Checks for updates on launch and every 4 hours, installing safely in the background",
                settings.auto_update,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleAutoUpdate, w, cx)
                },
            ),
        ],
    )
    .into_any_element();

    let right = section_block(
        "Update Source & Manual Fallback",
        "Choose Mirror vs GitHub priority, configure a custom release mirror, or copy the 1-line installer.",
        vec![
            choice_row(
                "Update Source Priority",
                &settings.update_source,
                &[
                    ("Auto (Mirror + GitHub)", "auto"),
                    ("Mirror First", "mirror"),
                    ("GitHub Direct", "github"),
                ],
                {
                    let cb = on_action.clone();
                    move |val, w, cx| cb(SettingsAction::SetUpdateSource(val), w, cx)
                },
            ),
            div()
                .py(theme::s(4.0))
                .flex()
                .flex_col()
                .gap(theme::s(6.0))
                .child(
                    div()
                        .text_size(theme::st(11.5))
                        .text_color(theme::ink_secondary())
                        .child("Custom Mirror URL (optional, e.g. https://mirror.example.com)"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::s(8.0))
                        .child(div().flex_1().min_w_0().child(mirror_input.clone()))
                        .child(small_btn("mirror-url-apply", "Save URL", move |w, cx| {
                            cb_mirror_apply(SettingsAction::ApplyCustomReleaseUrl, w, cx);
                        })),
                )
                .into_any_element(),
            div()
                .p(theme::s(10.0))
                .rounded(theme::s(8.0))
                .bg(theme::bg_canvas())
                .border_1()
                .border_color(theme::border_subtle())
                .flex()
                .flex_col()
                .gap(theme::s(6.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(theme::s(8.0))
                        .child(
                            div()
                                .text_size(theme::st(11.0))
                                .text_color(theme::ink_secondary())
                                .child("Manual 1-line update / installer fallback:"),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap(theme::s(6.0))
                                .child(small_btn(
                                    "settings-copy-manual-cmd",
                                    "Copy Command",
                                    move |w, cx| {
                                        cb_copy_cmd(SettingsAction::CopyManualUpdateCmd, w, cx)
                                    },
                                ))
                                .child(small_btn(
                                    "settings-open-releases",
                                    "Open Releases",
                                    move |w, cx| {
                                        cb_open_rel(SettingsAction::OpenReleasesPage, w, cx)
                                    },
                                )),
                        ),
                )
                .child(
                    div()
                        .font_family(theme::mono_font_family())
                        .text_size(theme::st(10.5))
                        .text_color(theme::ink_muted())
                        .child(SharedString::from(manual_cmd)),
                )
                .into_any_element(),
        ],
    )
    .into_any_element();

    (left, right)
}

fn format_update_status_line(
    update_status: &UpdateStatus,
    cur_ver: &str,
) -> (String, gpui::Rgba, Option<f32>) {
    match update_status {
        UpdateStatus::Idle => (
            "Ready — checks Mirror & GitHub Releases with verified downloads".to_string(),
            theme::ink_muted(),
            None,
        ),
        UpdateStatus::Checking => (
            "Checking Mirror & GitHub Releases for latest version...".to_string(),
            theme::ink_secondary(),
            None,
        ),
        UpdateStatus::Downloading {
            asset,
            version,
            bytes_done,
            bytes_total,
            speed_bps,
            source,
        } => {
            let ver = version.as_deref().unwrap_or(asset.as_str());
            let total = (*bytes_total).max(*bytes_done).max(1);
            let frac = ((*bytes_done as f64) / (total as f64)).clamp(0.0, 1.0) as f32;
            let pct = (frac * 100.0).round() as u32;
            (
                format!(
                    "Downloading {ver} via {source} — {} / {} ({pct}% · {})",
                    format_size(*bytes_done as i64),
                    format_size(*bytes_total as i64),
                    format_speed(*speed_bps)
                ),
                theme::accent_link(),
                Some(frac),
            )
        }
        UpdateStatus::Verifying { asset, version } => (
            format!(
                "Verifying SHA-256 for {}...",
                version.as_deref().unwrap_or(asset.as_str())
            ),
            theme::accent_link(),
            Some(1.0),
        ),
        UpdateStatus::UpToDate { latest } => {
            let ver_info = latest
                .as_deref()
                .map(|t| format!(" (installed v{cur_ver}, latest {t})"))
                .unwrap_or_else(|| format!(" (v{cur_ver})"));
            (format!("Up to date{ver_info}"), theme::ready(), None)
        }
        UpdateStatus::Applied {
            asset,
            version,
            cli_updated,
            ..
        } => {
            let ver = version.as_deref().unwrap_or(asset.as_str());
            let cli_note = if *cli_updated { " + CLI updated" } else { "" };
            (
                format!("Updated to {ver}{cli_note} — restart to launch new build"),
                theme::ready(),
                Some(1.0),
            )
        }
        UpdateStatus::ManualAction {
            version, message, ..
        } => {
            let ver_tag = version
                .as_deref()
                .map(|v| format!("{v}: "))
                .unwrap_or_default();
            (format!("{ver_tag}{message}"), theme::waiting(), None)
        }
        UpdateStatus::Error(e) => (format!("Update check failed: {e}"), theme::danger(), None),
    }
}

fn render_updates_section(
    settings: &DesktopSettings,
    update_status: &UpdateStatus,
    mirror_input: &Entity<TextInput>,
    on_action: impl Fn(SettingsAction, &mut Window, &mut gpui::App) + 'static + Clone,
) -> AnyElement {
    let cur_ver = updater::app_version();
    let target = updater::target_label();
    let exe_path = updater::current_exe_display();
    let manual_cmd = updater::manual_update_command();
    let (status_text, status_color, dl_frac) = format_update_status_line(update_status, cur_ver);

    let is_applied = matches!(update_status, UpdateStatus::Applied { .. });
    let is_busy = update_status.is_busy();
    let cb_check = on_action.clone();
    let cb_cancel = on_action.clone();
    let cb_restart = on_action.clone();
    let cb_mirror_apply = on_action.clone();
    let cb_copy_cmd = on_action.clone();
    let cb_open_rel = on_action.clone();

    section_block(
        "Updates & About",
        "Fast verified update downloads with automatic mirror fallback.",
        vec![
            div()
                .p(theme::s(10.0))
                .rounded(theme::s(8.0))
                .bg(theme::bg_canvas())
                .border_1()
                .border_color(theme::border_subtle())
                .flex()
                .flex_col()
                .gap(theme::s(5.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(theme::s(10.0))
                        .child(
                            div()
                                .text_size(theme::st(12.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme::ink_bright())
                                .child(SharedString::from(format!("SRV Desktop v{cur_ver}"))),
                        )
                        .child(
                            div()
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(10.5))
                                .text_color(theme::ink_secondary())
                                .child(SharedString::from(target)),
                        ),
                )
                .child(
                    div()
                        .font_family(theme::mono_font_family())
                        .text_size(theme::st(10.5))
                        .text_color(theme::ink_muted())
                        .child(SharedString::from(format!("Binary: {exe_path}"))),
                )
                .into_any_element(),
            toggle_row(
                "Auto-update on startup",
                "Checks for updates on launch and every 4 hours, installing safely in the background",
                settings.auto_update,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleAutoUpdate, w, cx)
                },
            ),
            choice_row(
                "Update Source Priority",
                &settings.update_source,
                &[
                    ("Auto (Mirror + GitHub)", "auto"),
                    ("Mirror First", "mirror"),
                    ("GitHub Direct", "github"),
                ],
                {
                    let cb = on_action.clone();
                    move |val, w, cx| cb(SettingsAction::SetUpdateSource(val), w, cx)
                },
            ),
            div()
                .py(theme::s(4.0))
                .flex()
                .flex_col()
                .gap(theme::s(6.0))
                .child(
                    div()
                        .text_size(theme::st(11.5))
                        .text_color(theme::ink_secondary())
                        .child("Custom Mirror URL (optional, e.g. https://mirror.example.com)"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::s(8.0))
                        .child(div().flex_1().child(mirror_input.clone()))
                        .child(small_btn("mirror-url-apply", "Save URL", move |w, cx| {
                            cb_mirror_apply(SettingsAction::ApplyCustomReleaseUrl, w, cx);
                        })),
                )
                .into_any_element(),
            div()
                .py(theme::s(6.0))
                .flex()
                .flex_col()
                .gap(theme::s(8.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(theme::s(12.0))
                        .child(
                            div()
                                .flex_1()
                                .text_size(theme::st(11.5))
                                .text_color(status_color)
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
                                .when(is_busy, |row| {
                                    row.child(small_btn(
                                        "settings-cancel-update-btn",
                                        "Cancel",
                                        move |w, cx| cb_cancel(SettingsAction::CancelUpdate, w, cx),
                                    ))
                                })
                                .when(!is_busy, |row| {
                                    row.child(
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
                                                cb_check(SettingsAction::CheckForUpdates, w, cx);
                                            })
                                            .child("Check & Update"),
                                    )
                                }),
                        ),
                )
                .when_some(dl_frac, |el, frac| {
                    el.child(
                        div()
                            .h(theme::s(6.0))
                            .w_full()
                            .rounded(theme::s(3.0))
                            .bg(theme::bg_canvas())
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(frac))
                                    .rounded(theme::s(3.0))
                                    .bg(theme::accent()),
                            ),
                    )
                })
                // Manual update fallback bar (always visible so users know how to update manually)
                .child(
                    div()
                        .p(theme::s(10.0))
                        .rounded(theme::s(8.0))
                        .bg(theme::bg_canvas())
                        .border_1()
                        .border_color(theme::border_subtle())
                        .flex()
                        .flex_col()
                        .gap(theme::s(6.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(theme::s(8.0))
                                .child(
                                    div()
                                        .text_size(theme::st(11.0))
                                        .text_color(theme::ink_secondary())
                                        .child("Manual 1-line update / installer fallback:"),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(theme::s(6.0))
                                        .child(small_btn(
                                            "settings-copy-manual-cmd",
                                            "Copy Command",
                                            move |w, cx| {
                                                cb_copy_cmd(SettingsAction::CopyManualUpdateCmd, w, cx)
                                            },
                                        ))
                                        .child(small_btn(
                                            "settings-open-releases",
                                            "Open Releases",
                                            move |w, cx| {
                                                cb_open_rel(SettingsAction::OpenReleasesPage, w, cx)
                                            },
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(10.5))
                                .text_color(theme::ink_muted())
                                .child(SharedString::from(manual_cmd)),
                        ),
                )
                .into_any_element(),
        ],
    )
    .into_any_element()
}

fn small_btn(
    id: impl Into<SharedString>,
    label: &'static str,
    on_click: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    small_btn_opt(id, label, false, on_click)
}

fn small_btn_opt(
    id: impl Into<SharedString>,
    label: &'static str,
    disabled: bool,
    on_click: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id.into())
        .px(theme::s(10.0))
        .py(theme::s(4.5))
        .rounded(theme::s(6.0))
        .bg(theme::bg_input())
        .border_1()
        .border_color(theme::border_strong())
        .when(disabled, |el| el.opacity(0.42))
        .when(!disabled, |el| {
            el.hover(|s| s.bg(theme::bg_input_hover()).text_color(theme::ink_bright()))
                .active(|s| s.opacity(0.75))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    cx.stop_propagation();
                    on_click(w, cx);
                })
        })
        .text_size(theme::st(11.0))
        .text_color(theme::ink_primary())
        .child(label)
}

fn render_theme_grid(
    active: ThemeId,
    on_action: impl Fn(SettingsAction, &mut Window, &mut gpui::App) + 'static + Clone,
) -> AnyElement {
    let mut rows = Vec::new();
    for group in ALL_THEMES.chunks(3) {
        let mut row = div().w_full().flex().gap(theme::s(10.0));
        for meta in group {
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
                                    .child({
                                        #[cfg(target_os = "macos")]
                                        {
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(theme::s(3.0))
                                                .child(div().w(theme::s(4.0)).h(theme::s(4.0)).rounded(theme::s(2.0)).bg(rgb(p.danger)))
                                                .child(div().w(theme::s(4.0)).h(theme::s(4.0)).rounded(theme::s(2.0)).bg(rgb(p.waiting)))
                                                .child(div().w(theme::s(4.0)).h(theme::s(4.0)).rounded(theme::s(2.0)).bg(rgb(p.ready)))
                                        }
                                        #[cfg(not(target_os = "macos"))]
                                        {
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(theme::s(3.0))
                                                .child(div().w(theme::s(4.5)).h(theme::s(4.5)).rounded(theme::s(1.5)).bg(rgb(p.accent)))
                                                .child(div().w(theme::s(18.0)).h(theme::s(3.0)).rounded(theme::s(1.5)).bg(rgb(p.ink_muted)))
                                        }
                                    })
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
                                                                .text_size(theme::st(10.0))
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

fn two_col_row(left: AnyElement, right: AnyElement) -> AnyElement {
    div()
        .w_full()
        .flex()
        .items_start()
        .gap(theme::s(16.0))
        .child(div().flex_1().min_w_0().child(left))
        .child(div().flex_1().min_w_0().child(right))
        .into_any_element()
}

fn section_block(
    title: &'static str,
    desc: &'static str,
    rows: Vec<AnyElement>,
) -> impl IntoElement {
    div()
        .w_full()
        .min_w_0()
        .p(theme::s(13.0))
        .rounded(theme::s(9.0))
        .bg(theme::bg_rail())
        .border_1()
        .border_color(theme::border_subtle())
        .flex()
        .flex_col()
        .gap(theme::s(9.0))
        .child(
            div()
                .pb(theme::s(6.0))
                .border_b_1()
                .border_color(theme::border_subtle())
                .flex()
                .flex_col()
                .gap(theme::s(2.0))
                .child(
                    div()
                        .text_size(theme::st(13.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme::ink_bright())
                        .child(title),
                )
                .child(
                    div()
                        .text_size(theme::st(11.0))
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
    stepper_row_opt(label, sub, value, false, on_minus, on_plus, on_reset)
}

fn stepper_row_opt(
    label: &'static str,
    sub: &'static str,
    value: String,
    disabled: bool,
    on_minus: impl Fn(&mut Window, &mut gpui::App) + 'static,
    on_plus: impl Fn(&mut Window, &mut gpui::App) + 'static,
    on_reset: Option<Box<dyn Fn(&mut Window, &mut gpui::App)>>,
) -> AnyElement {
    div()
        .py(theme::s(4.0))
        .when(disabled, |el| el.opacity(0.42))
        .flex()
        .items_center()
        .justify_between()
        .gap(theme::s(12.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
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
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(theme::s(6.0))
                .child(step_btn(label, "−", disabled, on_minus))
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
                .child(step_btn(label, "+", disabled, on_plus))
                .when_some(on_reset, |row, cb| {
                    row.child(step_btn(label, "Reset", disabled, move |w, cx| cb(w, cx)))
                }),
        )
        .into_any_element()
}

fn step_btn(
    scope: &'static str,
    label: &'static str,
    disabled: bool,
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
        .when(!disabled, |el| {
            el.hover(|s| s.bg(theme::bg_input_hover()).text_color(theme::ink_bright()))
                .active(|s| s.opacity(0.75))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    cx.stop_propagation();
                    on_click(w, cx);
                })
        })
        .text_size(theme::st(11.5))
        .text_color(theme::ink_primary())
        .child(label)
}

fn choice_row(
    label: &'static str,
    current: &str,
    options: &[(&'static str, &'static str)],
    on_pick: impl Fn(String, &mut Window, &mut gpui::App) + 'static + Clone,
) -> AnyElement {
    choice_row_opt(label, current, options, false, on_pick)
}

fn choice_row_opt(
    label: &'static str,
    current: &str,
    options: &[(&'static str, &'static str)],
    disabled: bool,
    on_pick: impl Fn(String, &mut Window, &mut gpui::App) + 'static + Clone,
) -> AnyElement {
    let owned: Vec<(String, String)> = options
        .iter()
        .map(|(t, v)| ((*v).to_string(), (*t).to_string()))
        .collect();
    choice_row_owned_opt(label, current, &owned, disabled, on_pick)
}

fn choice_row_owned(
    label: &'static str,
    current: &str,
    options: &[(String, String)],
    on_pick: impl Fn(String, &mut Window, &mut gpui::App) + 'static + Clone,
) -> AnyElement {
    choice_row_owned_opt(label, current, options, false, on_pick)
}

fn choice_row_owned_opt(
    label: &'static str,
    current: &str,
    options: &[(String, String)],
    disabled: bool,
    on_pick: impl Fn(String, &mut Window, &mut gpui::App) + 'static + Clone,
) -> AnyElement {
    let cur = current.to_string();
    div()
        .py(theme::s(4.0))
        .when(disabled, |el| el.opacity(0.42))
        .flex()
        .items_center()
        .justify_between()
        .gap(theme::s(12.0))
        .child(
            div()
                .flex_shrink_0()
                .text_size(theme::st(12.5))
                .text_color(theme::ink_primary())
                .child(label),
        )
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_wrap()
                .justify_end()
                .gap(theme::s(5.0))
                .children(options.iter().map(|(val, title)| {
                    let active = cur == *val;
                    let cb = on_pick.clone();
                    let val_s = val.clone();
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
                        .when(!disabled, |el| {
                            el.hover(move |s| {
                                if active {
                                    s.bg(theme::bg_list_active())
                                } else {
                                    s.bg(theme::bg_input_hover())
                                }
                            })
                            .active(|s| s.opacity(0.75))
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                cx.stop_propagation();
                                cb(val_s.clone(), w, cx);
                            })
                        })
                        .text_size(theme::st(11.5))
                        .text_color(if active {
                            theme::ink_bright()
                        } else {
                            theme::ink_primary()
                        })
                        .child(SharedString::from(title.clone()))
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
    toggle_row_opt(label, sub, enabled, false, on_toggle)
}

fn toggle_row_opt(
    label: &'static str,
    sub: &'static str,
    enabled: bool,
    disabled: bool,
    on_toggle: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .py(theme::s(4.0))
        .when(disabled, |el| el.opacity(0.42))
        .flex()
        .items_center()
        .justify_between()
        .gap(theme::s(12.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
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
                .flex_shrink_0()
                .w(theme::s(38.0))
                .h(theme::s(22.0))
                .px(theme::s(3.0))
                .rounded(theme::s(11.0))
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
                .flex()
                .items_center()
                .when(enabled, |el| el.justify_end())
                .when(!enabled, |el| el.justify_start())
                .when(!disabled, |el| {
                    el.hover(move |s| {
                        if enabled {
                            s.bg(theme::btn_primary_hover())
                        } else {
                            s.bg(theme::bg_input_hover())
                        }
                    })
                    .active(|s| s.opacity(0.8))
                    .tooltip(tooltip::tip(
                        if enabled {
                            "On — click to turn off"
                        } else {
                            "Off — click to turn on"
                        },
                        None,
                    ))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                        cx.stop_propagation();
                        on_toggle(w, cx);
                    })
                })
                .child(
                    div()
                        .w(theme::s(14.0))
                        .h(theme::s(14.0))
                        .rounded(theme::s(7.0))
                        .bg(if enabled {
                            theme::btn_primary_fg()
                        } else {
                            theme::ink_secondary()
                        })
                        .shadow_sm(),
                ),
        )
        .into_any_element()
}
