use gpui::{
    div, prelude::*, px, relative, rgb, Animation, AnimationExt, AnyElement, Context, Entity,
    FocusHandle, Focusable, FontWeight, KeyDownEvent, MouseButton, Pixels, Point, SharedString,
    Subscription, Window,
};
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::icons;
use crate::settings::DesktopSettings;
use crate::theme::{self, ThemeId};
use crate::transfer::engine::format_speed;
use crate::updater::{self, UpdateStatus};
use crate::views::file_tree::format_size;
use crate::views::text_input::TextInput;
use crate::views::tooltip;
use crate::views::ui::{self, ButtonStyle, PopupMenuState, PopupOption};
use crate::views::workspace::Workspace;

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
            Self::Terminal => 2,
            Self::Editor => 3,
            Self::Workbench => 4,
            Self::Notifications => 5,
            Self::Transfers => 6,
            Self::Updates => 7,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All | Self::Appearance => "Appearance",
            Self::Terminal => "Terminal",
            Self::Editor => "Editor",
            Self::Workbench => "Workspace",
            Self::Notifications => "Notifications",
            Self::Transfers => "Transfers",
            Self::Updates => "Updates",
        }
    }

    pub fn normalized(self) -> Self {
        if self == Self::All {
            Self::Appearance
        } else {
            self
        }
    }

    fn icon_and_tint(self) -> (&'static str, u32) {
        match self {
            Self::All | Self::Appearance => (icons::SCREEN_FULL, 0x0A84FF),
            Self::Terminal => (icons::TERMINAL, 0x48484A),
            Self::Editor => (icons::FILE_CODE, 0x5E5CE6),
            Self::Workbench => (icons::SPLIT_HORIZONTAL, 0xBF5AF2),
            Self::Notifications => (icons::BELL, 0xFF453A),
            Self::Transfers => (icons::CLOUD_DOWNLOAD, 0x30D158),
            Self::Updates => (icons::SETTINGS_GEAR, 0x636366),
        }
    }
}

pub const SIDEBAR_SETTINGS_TABS: &[SettingsTab] = &[
    SettingsTab::Appearance,
    SettingsTab::Terminal,
    SettingsTab::Editor,
    SettingsTab::Workbench,
    SettingsTab::Notifications,
    SettingsTab::Transfers,
    SettingsTab::Updates,
];

#[derive(Debug, Clone)]
pub enum SettingsAction {
    SelectTab(SettingsTab),
    HoverTab(SettingsTab, bool),
    SetTheme(String),
    SetAdaptiveChrome(String),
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
    ToggleSmoothCursor,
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
    SetAnnouncerVerbosity(String),
    SetNotifyStyle(String),
    SetUiFoley(String),
    SelectVoicePack(String),
    UpgradeGladosPack,
    DeleteVoicePack(String),
    CancelVoicePackInstall,
    RefreshVoiceCatalog,
    #[allow(dead_code)]
    TestNotificationSound(crate::notifications::NotificationKind),
    TestAnnouncerCue(crate::notifications::AnnouncerCue),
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
    // Local UI state interactions (pop-up menus & progressive disclosure)
    OpenPopup(Point<Pixels>, Vec<PopupOption>),
    ToggleDisclosure(DisclosureSection),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisclosureSection {
    CustomThemes,
    TypographyAdvanced,
    TerminalAdvanced,
    EditorAdvanced,
    TransfersAdvanced,
    UpdatesAdvanced,
}

#[derive(Debug, Clone, Default)]
pub struct VoicePackViewState {
    pub catalog: Vec<crate::sound_packs::RegistryPack>,
    pub installed: std::collections::HashSet<String>,
    pub installing: Option<String>,
    pub install_progress: Option<String>,
    pub registry_loading: bool,
    pub status_note: Option<String>,
    #[allow(dead_code)]
    pub search_query: String,
}

/// UI-only disclosure, pop-up menu, and toggle animation state for Settings.
#[derive(Default)]
pub struct SettingsUiState {
    pub popup_menu: PopupMenuState,
    pub custom_themes_open: bool,
    pub typography_advanced_open: bool,
    pub terminal_advanced_open: bool,
    pub editor_advanced_open: bool,
    pub transfers_advanced_open: bool,
    pub updates_advanced_open: bool,
    pub toggle_anim_seq: u64,
    pub last_toggled_key: Option<&'static str>,
    pub toggle_anim_at: Option<Instant>,
    pub disclosure_anim_seq: u64,
    pub last_opened_disclosure: Option<DisclosureSection>,
    pub disclosure_anim_at: Option<Instant>,
}

impl SettingsUiState {
    pub fn for_settings(settings: &DesktopSettings) -> Self {
        let is_custom = is_custom_theme_pref(&settings.theme);
        Self {
            custom_themes_open: is_custom,
            ..Default::default()
        }
    }

    pub fn toggle_disclosure(&mut self, sec: DisclosureSection) {
        // Clear any stale toggle animation so expanding a section never replays an unrelated knob.
        self.last_toggled_key = None;
        self.toggle_anim_at = None;
        let now_open = match sec {
            DisclosureSection::CustomThemes => {
                self.custom_themes_open = !self.custom_themes_open;
                self.custom_themes_open
            }
            DisclosureSection::TypographyAdvanced => {
                self.typography_advanced_open = !self.typography_advanced_open;
                self.typography_advanced_open
            }
            DisclosureSection::TerminalAdvanced => {
                self.terminal_advanced_open = !self.terminal_advanced_open;
                self.terminal_advanced_open
            }
            DisclosureSection::EditorAdvanced => {
                self.editor_advanced_open = !self.editor_advanced_open;
                self.editor_advanced_open
            }
            DisclosureSection::TransfersAdvanced => {
                self.transfers_advanced_open = !self.transfers_advanced_open;
                self.transfers_advanced_open
            }
            DisclosureSection::UpdatesAdvanced => {
                self.updates_advanced_open = !self.updates_advanced_open;
                self.updates_advanced_open
            }
        };
        if now_open {
            self.disclosure_anim_seq = self.disclosure_anim_seq.wrapping_add(1);
            self.last_opened_disclosure = Some(sec);
            self.disclosure_anim_at = Some(Instant::now());
        } else if self.last_opened_disclosure == Some(sec) {
            self.last_opened_disclosure = None;
            self.disclosure_anim_at = None;
        }
    }

    pub fn clear_transient_anims(&mut self) {
        self.last_toggled_key = None;
        self.toggle_anim_at = None;
        self.last_opened_disclosure = None;
        self.disclosure_anim_at = None;
    }

    pub fn note_toggle(&mut self, key: &'static str) {
        self.toggle_anim_seq = self.toggle_anim_seq.wrapping_add(1);
        self.last_toggled_key = Some(key);
        self.toggle_anim_at = Some(Instant::now());
    }

    fn anim_seq_for(&self, key: &'static str) -> Option<u64> {
        let fresh = self
            .toggle_anim_at
            .is_some_and(|t| t.elapsed() < Duration::from_millis(240));
        (fresh && self.last_toggled_key == Some(key)).then_some(self.toggle_anim_seq)
    }

    fn disclosure_anim_seq_for(&self, sec: DisclosureSection) -> Option<u64> {
        let fresh = self
            .disclosure_anim_at
            .is_some_and(|t| t.elapsed() < Duration::from_millis(220));
        (fresh && self.last_opened_disclosure == Some(sec)).then_some(self.disclosure_anim_seq)
    }
}

pub fn is_custom_theme_pref(pref: &str) -> bool {
    if theme::is_auto_theme_key(pref) {
        return false;
    }
    !matches!(
        ThemeId::from_key(pref),
        ThemeId::AppleGlass | ThemeId::AppleLight
    )
}

/// Dedicated native macOS Settings window (`⌘,` / `Ctrl+,`, HIG `settings.md`).
/// Single category sidebar + focused detail pane, zero workspace toolbar clutter,
/// dynamic OS window title tracking the visible pane, and live OS appearance observation.
pub struct SettingsWindow {
    ws: Entity<Workspace>,
    focus_handle: FocusHandle,
    last_title: String,
    ui_state: SettingsUiState,
    tab_hover: theme::HoverCrossfade<SettingsTab>,
    last_ws_digest: u64,
    _ws_sub: Subscription,
    _appearance_sub: Subscription,
    _activation_sub: Subscription,
}

impl SettingsWindow {
    pub fn new(
        ws: Entity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let win_handle = window.window_handle();
        let (initial_settings, initial_tab, initial_digest) = {
            let ws_r = ws.read(cx);
            (
                ws_r.settings.clone(),
                ws_r.settings_tab.normalized(),
                ws_r.settings_window_digest(win_handle, cx),
            )
        };
        let ui_state = SettingsUiState::for_settings(&initial_settings);
        // Only repaint Settings when Settings-visible workspace state actually changes
        // (zero-allocation u64 digest check ignores main-window terminal/motion/music ticks).
        let _ws_sub = cx.observe(&ws, move |sw, ws_ent, cx| {
            let digest = ws_ent.read(cx).settings_window_digest(win_handle, cx);
            if digest != sw.last_ws_digest {
                sw.last_ws_digest = digest;
                cx.notify();
            }
        });
        let ws_app = ws.downgrade();
        let _appearance_sub = window.observe_window_appearance(move |window, cx| {
            let appearance = window.appearance();
            if let Some(ent) = ws_app.upgrade() {
                ent.update(cx, |ws, cx| ws.on_system_appearance_changed(appearance, cx));
            }
        });
        let _activation_sub = cx.observe_window_activation(window, |_, window, cx| {
            window.set_background_appearance(theme::preferred_window_background());
            cx.notify();
        });
        let focus_handle = cx.focus_handle();
        ws.update(cx, |ws, _| {
            ws.set_settings_window_focus(Some(focus_handle.clone()));
        });
        focus_handle.focus(window);
        Self {
            ws,
            focus_handle,
            last_title: initial_tab.label().to_string(),
            ui_state,
            tab_hover: theme::HoverCrossfade::default(),
            last_ws_digest: initial_digest,
            _ws_sub,
            _appearance_sub,
            _activation_sub,
        }
    }

    pub fn focus_window(&self, window: &mut Window) {
        self.focus_handle.focus(window);
    }

    fn close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ui_state.popup_menu.close();
        self.ws
            .update(cx, |ws, cx| ws.on_settings_window_closed(cx));
        window.remove_window();
    }

    fn dispatch_action(
        &mut self,
        act: SettingsAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match act {
            SettingsAction::HoverTab(tab, entered) => {
                // Keep sidebar hover strictly local so mouse motion never repaints the terminal window.
                if self.tab_hover.set(tab, entered) {
                    cx.notify();
                }
            }
            SettingsAction::SelectTab(tab) => {
                self.ui_state.clear_transient_anims();
                self.ui_state.popup_menu.close();
                self.ws
                    .update(cx, |ws, cx| ws.handle_settings_action(SettingsAction::SelectTab(tab), window, cx));
            }
            SettingsAction::OpenPopup(pos, opts) => {
                self.ui_state.popup_menu.show(pos, opts);
                cx.notify();
            }
            SettingsAction::ToggleDisclosure(sec) => {
                self.ui_state.toggle_disclosure(sec);
                cx.notify();
            }
            SettingsAction::Close => {
                self.close_window(window, cx);
            }
            other => {
                if let Some(key) = toggle_action_key(&other) {
                    self.ui_state.note_toggle(key);
                }
                if matches!(&other, SettingsAction::SetTheme(k) if is_custom_theme_pref(k)) {
                    self.ui_state.custom_themes_open = true;
                }
                self.ws
                    .update(cx, |ws, cx| ws.handle_settings_action(other, window, cx));
                cx.notify();
            }
        }
    }

    fn step_category(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.ws.read(cx).settings_tab.normalized();
        let idx = SIDEBAR_SETTINGS_TABS
            .iter()
            .position(|&t| t == current)
            .unwrap_or(0) as isize;
        let len = SIDEBAR_SETTINGS_TABS.len() as isize;
        let next = SIDEBAR_SETTINGS_TABS[((idx + delta).rem_euclid(len)) as usize];
        self.dispatch_action(SettingsAction::SelectTab(next), window, cx);
    }

    fn handle_capture_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        let mods = ks.modifiers;
        let key = ks.key.to_ascii_lowercase();
        let has_confirm = {
            let ws_r = self.ws.read(cx);
            ws_r.confirm_modal.is_some()
                && ws_r.confirm_modal_window == Some(window.window_handle())
        };

        let text_focused = {
            let ws_r = self.ws.read(cx);
            ws_r.settings_download_input
                .read(cx)
                .focus_handle
                .is_focused(window)
                || ws_r
                    .settings_mirror_input
                    .read(cx)
                    .focus_handle
                    .is_focused(window)
                || ws_r
                    .settings_voice_search_input
                    .read(cx)
                    .focus_handle
                    .is_focused(window)
        };

        if !mods.control && !mods.alt && !mods.platform && key == "escape" {
            cx.stop_propagation();
            if self.ui_state.popup_menu.open {
                self.ui_state.popup_menu.close();
                cx.notify();
                return;
            }
            if has_confirm {
                self.ws
                    .update(cx, |ws, cx| ws.dismiss_confirm_modal(Some(window), cx));
                return;
            }
            if text_focused {
                self.focus_handle.focus(window);
                cx.notify();
                return;
            }
            self.close_window(window, cx);
            return;
        }

        if self.ui_state.popup_menu.open && !mods.control && !mods.alt && !mods.platform {
            if key == "up" {
                cx.stop_propagation();
                self.ui_state.popup_menu.step(-1);
                cx.notify();
                return;
            } else if key == "down" {
                cx.stop_propagation();
                self.ui_state.popup_menu.step(1);
                cx.notify();
                return;
            } else if key == "enter" || key == "return" {
                cx.stop_propagation();
                self.ui_state.popup_menu.confirm(window, cx);
                cx.notify();
                return;
            }
        }

        if has_confirm
            && !mods.control
            && !mods.alt
            && !mods.platform
            && (key == "enter" || key == "return")
        {
            cx.stop_propagation();
            // Never auto-confirm destructive alerts on Return; also defer to explicitly focused modal buttons.
            let allow = self.ws.read(cx).confirm_modal_allows_enter(window);
            if allow && self.focus_handle.is_focused(window) {
                self.ws
                    .update(cx, |ws, cx| ws.confirm_modal_primary(Some(window), cx));
            }
            return;
        }

        // Full Keyboard Access: Tab / Shift+Tab traps strictly inside confirm modals when open,
        // otherwise traverses Settings controls cleanly.
        if !mods.control && !mods.alt && !mods.platform && !self.ui_state.popup_menu.open && key == "tab" {
            cx.stop_propagation();
            window.prevent_default();
            if has_confirm {
                self.ws
                    .update(cx, |ws, _| ws.cycle_confirm_modal_focus(mods.shift, window));
            } else if mods.shift {
                window.focus_prev();
            } else {
                window.focus_next();
            }
            cx.notify();
            return;
        }

        // Standard Cmd/Ctrl+W or Cmd/Ctrl+, closes the Settings window cleanly.
        let primary_mod = if cfg!(target_os = "macos") {
            mods.platform && !mods.control && !mods.alt
        } else {
            (mods.control || mods.platform) && !mods.alt
        };
        if !has_confirm && primary_mod && !mods.shift && (key == "w" || key == ",") {
            cx.stop_propagation();
            self.close_window(window, cx);
            return;
        }

        // Keyboard category navigation with Up/Down when no text field is editing.
        if !mods.control
            && !mods.alt
            && !mods.platform
            && !self.ui_state.popup_menu.open
            && !has_confirm
            && !text_focused
        {
            if key == "up" {
                cx.stop_propagation();
                self.step_category(-1, window, cx);
            } else if key == "down" {
                cx.stop_propagation();
                self.step_category(1, window, cx);
            }
        }
    }
}

impl Focusable for SettingsWindow {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (
            settings,
            active_tab,
            update_status,
            agent_choices,
            download_input,
            mirror_input,
            voice_search_input,
            voice_state,
            confirm_modal,
        ) = {
            let ws_r = self.ws.read(cx);
            let show_confirm = ws_r.confirm_modal_window == Some(window.window_handle());
            let search_query = ws_r.settings_voice_search_input.read(cx).value.clone();
            (
                ws_r.settings.clone(),
                ws_r.settings_tab.normalized(),
                ws_r.update_status.clone(),
                ws_r.available_agents(&ws_r.active_server),
                ws_r.settings_download_input.clone(),
                ws_r.settings_mirror_input.clone(),
                ws_r.settings_voice_search_input.clone(),
                VoicePackViewState {
                    catalog: ws_r.voice_pack_catalog.clone(),
                    installed: ws_r.voice_packs_installed.clone(),
                    installing: ws_r.voice_pack_installing.clone(),
                    install_progress: ws_r.voice_pack_progress.clone(),
                    registry_loading: ws_r.voice_registry_loading,
                    status_note: ws_r.voice_pack_status.clone(),
                    search_query,
                },
                if show_confirm {
                    ws_r.confirm_modal.clone()
                } else {
                    None
                },
            )
        };

        // HIG settings.md: "Update the window's title to reflect the currently visible pane."
        let desired_title = active_tab.label();
        if self.last_title != desired_title {
            self.last_title = desired_title.to_string();
            window.set_window_title(desired_title);
        }

        let reduced_motion = settings.reduced_motion || theme::reduced_motion();
        let window_active = window.is_window_active();
        let macos_traffic_lights = cfg!(target_os = "macos") && !window.is_fullscreen();
        let self_ent = cx.entity().clone();
        let body = render_settings_view(
            &settings,
            active_tab,
            &self.tab_hover,
            &update_status,
            &agent_choices,
            &download_input,
            &mirror_input,
            &voice_search_input,
            &voice_state,
            &self.ui_state,
            false,
            macos_traffic_lights,
            move |act, w, cx| {
                self_ent.update(cx, |win, cx| win.dispatch_action(act, w, cx));
            },
        );

        let popup_el = if self.ui_state.popup_menu.open {
            let self_h = cx.entity().clone();
            let self_c = cx.entity().clone();
            Some(ui::render_popup_menu(
                &self.ui_state.popup_menu,
                window.viewport_size(),
                reduced_motion,
                move |idx, _, cx| {
                    self_h.update(cx, |win, cx| {
                        if win.ui_state.popup_menu.set_highlighted(idx) {
                            cx.notify();
                        }
                    });
                },
                move |_, cx| {
                    self_c.update(cx, |win, cx| {
                        win.ui_state.popup_menu.close();
                        cx.notify();
                    });
                },
            ))
        } else {
            None
        };

        let confirm_el = confirm_modal.map(|modal| {
            let ws_r = self.ws.read(cx);
            let handles = ws_r.confirm_modal_focus_handles();
            crate::views::workspace::render_confirm_modal_view(
                &modal,
                reduced_motion,
                self.ws.clone(),
                handles,
            )
        });

        div()
            .id("settings-window-root")
            .size_full()
            .relative()
            .bg(theme::bg_window_root())
            .when(!cfg!(target_os = "macos"), |el| {
                el.border_1().border_color(theme::border_strong())
            })
            .text_color(theme::ink_primary())
            .font_family(settings.ui_font_family.clone())
            .track_focus(&self.focus_handle)
            .capture_key_down(cx.listener(Self::handle_capture_key_down))
            .flex()
            .overflow_hidden()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .h_full()
                    .flex()
                    .when(!window_active, |el| el.opacity(0.84))
                    .child(body),
            )
            .when_some(popup_el, |el, p| el.child(p))
            .when_some(confirm_el, |el, c| el.child(c))
    }
}

fn toggle_action_key(act: &SettingsAction) -> Option<&'static str> {
    match act {
        SettingsAction::ToggleReducedMotion => Some("Reduced Motion"),
        SettingsAction::ToggleSmoothCursor => Some("Smooth Smear Cursor"),
        SettingsAction::ToggleShowFilesInExplorer => Some("Show File Tree in Sidebar"),
        SettingsAction::ToggleAutoOpenSession => Some("Auto-Open First Session"),
        SettingsAction::ToggleOpenFilesInWindow => Some("Open Files in Separate Window"),
        SettingsAction::ToggleFollowAgentCode => Some("Follow Agent Live Edits"),
        SettingsAction::TogglePredictiveEcho => Some("Predictive Local Echo"),
        SettingsAction::ToggleCopyOnSelect => Some("Copy Selection on Release"),
        SettingsAction::ToggleNotifyOnWaiting => Some("Enable Notifications"),
        SettingsAction::ToggleNotifySound => Some("Play Alert Sounds"),
        SettingsAction::ToggleNotifyBackgroundOnly => Some("Only When in Background"),
        SettingsAction::ToggleNotifySystemOverlay => Some("Floating System Overlay"),
        SettingsAction::ToggleNotifyOnQuestion => Some("Questions & Approvals"),
        SettingsAction::ToggleNotifyOnCompleted => Some("Task Completed"),
        SettingsAction::ToggleNotifyOnError => Some("Errors, Stalls & Exits"),
        SettingsAction::ToggleNotifyOnBell => Some("Checkpoints & Terminal Bell"),
        SettingsAction::ToggleQuicP2P => Some("Direct Fast-Path (QUIC)"),
        SettingsAction::ToggleAutoUpdate => Some("Automatic Updates"),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_settings_view(
    settings: &DesktopSettings,
    active_tab: SettingsTab,
    tab_hover: &theme::HoverCrossfade<SettingsTab>,
    update_status: &UpdateStatus,
    agent_choices: &[(String, String)],
    download_input: &Entity<TextInput>,
    mirror_input: &Entity<TextInput>,
    voice_search_input: &Entity<TextInput>,
    voice_state: &VoicePackViewState,
    ui_state: &SettingsUiState,
    show_done_button: bool,
    macos_traffic_lights: bool,
    on_action: impl Fn(SettingsAction, &mut Window, &mut gpui::App) + 'static + Clone,
) -> AnyElement {
    let current_tab = active_tab.normalized();
    let reduced_motion = settings.reduced_motion || theme::reduced_motion();
    let act_close = on_action.clone();

    let mut default_agent_opts: Vec<(String, String)> =
        vec![("auto".into(), "Auto (Most Used)".into())];
    for (id, name) in agent_choices {
        default_agent_opts.push((id.clone(), name.clone()));
    }

    let detail_sections: Vec<AnyElement> = match current_tab {
        SettingsTab::All | SettingsTab::Appearance => {
            render_appearance_pane(settings, ui_state, on_action.clone())
        }
        SettingsTab::Terminal => render_terminal_pane(settings, ui_state, on_action.clone()),
        SettingsTab::Editor => render_editor_pane(settings, ui_state, on_action.clone()),
        SettingsTab::Workbench => {
            render_workspace_pane(settings, &default_agent_opts, ui_state, on_action.clone())
        }
        SettingsTab::Notifications => render_notifications_pane(
            settings,
            voice_search_input,
            voice_state,
            ui_state,
            on_action.clone(),
        ),
        SettingsTab::Transfers => {
            render_transfers_pane(settings, download_input, ui_state, on_action.clone())
        }
        SettingsTab::Updates => {
            render_updates_pane(settings, update_status, mirror_input, ui_state, on_action.clone())
        }
    };

    // Single macOS System Settings Category Source List (borderless floating surface)
    let sidebar = div()
        .h_full()
        .flex_shrink_0()
        .p(theme::s(10.0))
        .when(macos_traffic_lights, |el| el.pt(px(36.0)))
        .child(
            div()
                .w(px(theme::sf(196.0).min(240.0).round()))
                .h_full()
                .rounded(theme::s(14.0))
                .bg(if cfg!(target_os = "macos") && !show_done_button {
                    theme::bg_rail_vibrant()
                } else {
                    theme::bg_rail()
                })
                .when(theme::is_light_theme(), |el| el.shadow_sm())
                .px(theme::s(8.0))
                .py(theme::s(10.0))
                .flex()
                .flex_col()
                .gap(theme::s(2.0))
                .children(SIDEBAR_SETTINGS_TABS.iter().map(|&tab| {
                    let selected = tab == current_tab;
                    let hovered = tab_hover.is_hovered(&tab);
                    let (icon_path, badge_hex) = tab.icon_and_tint();
                    let cb_sel = on_action.clone();
                    let cb_hov = on_action.clone();
                    let hov_bg = if selected || reduced_motion {
                        None
                    } else {
                        theme::hover_backdrop(
                            &format!("set-cat-hov-{}", tab.index()),
                            tab_hover.entering(&tab),
                            tab_hover.leaving(&tab),
                            theme::bg_elevated(),
                            theme::s(8.0),
                        )
                    };

                    div()
                        .id(SharedString::from(format!("settings-tab-{}", tab.label())))
                        .relative()
                        .h(theme::s(32.0))
                        .px(theme::s(8.0))
                        .rounded(theme::s(8.0))
                        .when(selected, |el| el.bg(theme::bg_list_active()))
                        .when(!selected && reduced_motion && hovered, |el| {
                            el.bg(theme::bg_elevated())
                        })
                        .tab_index(0)
                        .focus(|s| s.shadow(ui::focus_ring_shadow()))
                        .on_hover(move |&entered, w, cx| {
                            cb_hov(SettingsAction::HoverTab(tab, entered), w, cx);
                        })
                        .active(|s| s.opacity(0.82))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(theme::s(9.0))
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .on_click(move |_, w, cx| {
                            cx.stop_propagation();
                            cb_sel(SettingsAction::SelectTab(tab), w, cx);
                        })
                        .when_some(hov_bg, |el, bg| el.child(bg))
                        .child(
                            div()
                                .w(theme::s(22.0))
                                .h(theme::s(22.0))
                                .flex_shrink_0()
                                .rounded(theme::s(6.0))
                                .bg(rgb(badge_hex))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icons::icon(icon_path, 12.5, rgb(0xFFFFFF))),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(theme::st(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if selected || hovered {
                                    theme::ink_bright()
                                } else {
                                    theme::ink_primary()
                                })
                                .child(tab.label()),
                        )
                })),
        );

    let detail_header = div()
        .w_full()
        .flex_shrink_0()
        .px(theme::s(24.0))
        .pt(theme::s(if macos_traffic_lights { 24.0 } else { 18.0 }))
        .pb(theme::s(10.0))
        .when(!show_done_button && cfg!(target_os = "macos"), |el| {
            el.window_control_area(gpui::WindowControlArea::Drag)
                .on_mouse_down(MouseButton::Left, |ev, window, _| {
                    if ev.click_count == 2 {
                        window.titlebar_double_click();
                    }
                })
        })
        .flex()
        .justify_center()
        .child(
            div()
                .w_full()
                .max_w(theme::s(540.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(theme::s(12.0))
                .child(
                    div()
                        .text_size(theme::st(19.0))
                        .line_height(relative(1.15))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme::ink_bright())
                        .child(current_tab.label()),
                )
                .when(show_done_button, |row| {
                    row.child(ui::push_button(
                        "settings-done-btn",
                        "Done",
                        ButtonStyle::Plain,
                        false,
                        move |w, cx| act_close(SettingsAction::Close, w, cx),
                    ))
                }),
        );

    let detail_content = div()
        .w_full()
        .max_w(theme::s(540.0))
        .flex_shrink_0()
        .pb(theme::s(28.0))
        .flex()
        .flex_col()
        .gap(theme::s(18.0))
        .children(detail_sections);

    let detail_content_el: AnyElement = if reduced_motion {
        detail_content.into_any_element()
    } else {
        detail_content
            .with_animation(
                SharedString::from(format!("settings-pane-enter-{}", current_tab.index())),
                Animation::new(Duration::from_millis(165)).with_easing(theme::ease_apple_spring),
                |el, d| {
                    el.mt(px(theme::sf((1.0 - d) * 8.0)))
                        .opacity(0.25 + 0.75 * d)
                },
            )
            .into_any_element()
    };

    let detail_scroll = div()
        .id(SharedString::from(format!(
            "settings-scroll-{}",
            current_tab.index()
        )))
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .px(theme::s(24.0))
        .pt(theme::s(4.0))
        .flex()
        .flex_col()
        .items_center()
        .child(detail_content_el);

    let detail_pane = div()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .h_full()
        .bg(theme::bg_canvas())
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(detail_header)
        .child(
            div()
                .relative()
                .flex_1()
                .w_full()
                .min_h_0()
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(detail_scroll)
                .child(crate::motion::render_scroll_edge_fade(
                    true,
                    theme::bg_canvas(),
                    theme::s(10.0),
                ))
                .child(crate::motion::render_scroll_edge_fade(
                    false,
                    theme::bg_canvas(),
                    theme::s(18.0),
                )),
        );

    div()
        .flex_1()
        .min_h_0()
        .h_full()
        .bg(if show_done_button {
            theme::bg_canvas()
        } else {
            theme::bg_window_root()
        })
        .flex()
        .overflow_hidden()
        .child(sidebar)
        .child(detail_pane)
        .into_any_element()
}

fn make_popup_options(
    options: &[(String, String)],
    current: &str,
    on_pick: impl Fn(String, &mut Window, &mut gpui::App) + 'static + Clone,
) -> Vec<PopupOption> {
    options
        .iter()
        .map(|(val, label)| {
            let cb = on_pick.clone();
            let v = val.clone();
            PopupOption {
                label: label.clone(),
                value: val.clone(),
                selected: current == val,
                on_select: Rc::new(move |w, cx| cb(v.clone(), w, cx)),
            }
        })
        .collect()
}

fn label_for_option(options: &[(&'static str, &'static str)], current: &str) -> String {
    options
        .iter()
        .find(|(_, val)| *val == current)
        .map(|(label, _)| (*label).to_string())
        .unwrap_or_else(|| current.to_string())
}

fn label_for_owned_option(options: &[(String, String)], current: &str) -> String {
    options
        .iter()
        .find(|(val, _)| val == current)
        .map(|(_, label)| label.clone())
        .unwrap_or_else(|| current.to_string())
}

fn static_pairs_owned(pairs: &[(&'static str, &'static str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(label, val)| ((*val).to_string(), (*label).to_string()))
        .collect()
}

fn render_appearance_pane(
    settings: &DesktopSettings,
    ui_state: &SettingsUiState,
    on_action: impl Fn(SettingsAction, &mut Window, &mut gpui::App) + 'static + Clone,
) -> Vec<AnyElement> {
    #[cfg(target_os = "windows")]
    const MONO_FONTS: &[(&str, &str)] = &[
        ("Cascadia Mono", "Cascadia Mono"),
        ("Consolas", "Consolas"),
        ("JetBrains Mono", "JetBrainsMono Nerd Font Mono"),
        ("Fira Code", "FiraCode Nerd Font Mono"),
        ("Monocraft", "Monocraft"),
    ];
    #[cfg(target_os = "macos")]
    const MONO_FONTS: &[(&str, &str)] = &[
        ("SF Mono", "SF Mono"),
        ("Menlo", "Menlo"),
        ("SF Mono Nerd Font", "SFMono Nerd Font"),
        ("JetBrains Mono", "JetBrainsMono Nerd Font Mono"),
        ("Fira Code", "FiraCode Nerd Font Mono"),
        ("Monocraft", "Monocraft"),
    ];
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    const MONO_FONTS: &[(&str, &str)] = &[
        ("SF Mono", "SFMono Nerd Font"),
        ("JetBrains Mono", "JetBrainsMono Nerd Font Mono"),
        ("DejaVu Mono", "DejaVu Sans Mono"),
        ("Fira Code", "FiraCode Nerd Font Mono"),
        ("Monocraft", "Monocraft"),
    ];

    #[cfg(target_os = "windows")]
    const UI_FONTS: &[(&str, &str)] = &[("Segoe UI", "Segoe UI"), ("Inter", "Inter")];
    #[cfg(target_os = "macos")]
    const UI_FONTS: &[(&str, &str)] = &[
        ("SF Pro (System)", ".SystemUIFont"),
        ("SF Pro Text", "SF Pro Text"),
        ("Inter", "Inter"),
    ];
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    const UI_FONTS: &[(&str, &str)] = &[
        ("Inter", "Inter"),
        ("SF Pro", "SF Pro Text"),
        ("Noto Sans", "Noto Sans"),
        ("DejaVu Sans", "DejaVu Sans"),
    ];

    let ui_scale_non_default = (settings.ui_scale - theme::DEFAULT_UI_SCALE).abs() > 0.005;
    let term_size_non_default = (settings.terminal_font_size - theme::DEFAULT_FONT_SIZE).abs() > 0.05;
    let term_lh_non_default = (settings.terminal_line_height - 1.30).abs() > 0.005;
    let ed_size_non_default = (settings.editor_font_size - theme::DEFAULT_FONT_SIZE).abs() > 0.05;
    let ed_lh_non_default = (settings.editor_line_height - 1.42).abs() > 0.005;
    let term_reset_delta = theme::DEFAULT_FONT_SIZE - settings.terminal_font_size;
    let editor_reset_delta = theme::DEFAULT_FONT_SIZE - settings.editor_font_size;

    let reduced_motion = settings.reduced_motion || theme::reduced_motion();

    // 1. Primary macOS Appearance card: Auto | Light | Dark + Dynamic Chameleon Chrome
    let appearance_card = ui::inset_group(
        None,
        Some("Auto adapts to system Light/Dark Mode. Dynamic Chrome tints chrome and accents smoothly from the active agent or server."),
        vec![
            div()
                .px(theme::s(14.0))
                .py(theme::s(14.0))
                .child(render_primary_appearance_picker(
                    &settings.theme,
                    reduced_motion,
                    on_action.clone(),
                ))
                .into_any_element(),
            ui::segmented_row(
                "Dynamic Chrome",
                Some("Keep base material pure (Keycaps / Cartridge OLED) or tint chrome from active agent"),
                &settings.adaptive_chrome,
                &[
                    ("Off", "off"),
                    ("Keycaps", "keycaps"),
                    ("Cartridge", "cartridge"),
                    ("Subtle", "subtle"),
                    ("Vivid", "vivid"),
                ],
                {
                    let cb = on_action.clone();
                    move |val, w, cx| cb(SettingsAction::SetAdaptiveChrome(val), w, cx)
                },
            ),
        ],
    );

    // 2. Typography card with native macOS Pop-Up buttons (zero web pill clutter)
    let ui_font_opts = static_pairs_owned(UI_FONTS);
    let mono_font_opts = static_pairs_owned(MONO_FONTS);

    let typography_card = ui::inset_group(
        Some("Typography"),
        None,
        vec![
            ui::stepper_row(
                "Interface Scale",
                Some("Scales panels, controls, and menus uniformly"),
                format!("{}%", (settings.ui_scale * 100.0).round() as i32),
                ui_scale_non_default,
                false,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::UiScaleDelta(-0.05), w, cx)
                },
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::UiScaleDelta(0.05), w, cx)
                },
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::UiScaleReset, w, cx)
                },
            ),
            ui::popup_row(
                "popup-ui-font",
                "Interface Font",
                None,
                label_for_option(UI_FONTS, &settings.ui_font_family),
                false,
                {
                    let cb = on_action.clone();
                    let cur = settings.ui_font_family.clone();
                    let opts = ui_font_opts;
                    move |pos, w, cx| {
                        let pick_cb = cb.clone();
                        let menu_opts = make_popup_options(&opts, &cur, move |val, w, cx| {
                            pick_cb(SettingsAction::SetUiFont(val), w, cx);
                        });
                        cb(SettingsAction::OpenPopup(pos, menu_opts), w, cx);
                    }
                },
            ),
            ui::popup_row(
                "popup-term-font",
                "Terminal Font",
                Some("Monospace typeface for terminal sessions"),
                label_for_option(MONO_FONTS, &settings.terminal_font_family),
                false,
                {
                    let cb = on_action.clone();
                    let cur = settings.terminal_font_family.clone();
                    let opts = mono_font_opts.clone();
                    move |pos, w, cx| {
                        let pick_cb = cb.clone();
                        let menu_opts = make_popup_options(&opts, &cur, move |val, w, cx| {
                            pick_cb(SettingsAction::SetTerminalFont(val), w, cx);
                        });
                        cb(SettingsAction::OpenPopup(pos, menu_opts), w, cx);
                    }
                },
            ),
            ui::stepper_row(
                "Terminal Size",
                None,
                format!("{:.1} pt", settings.terminal_font_size),
                term_size_non_default,
                false,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::TerminalSizeDelta(-0.5), w, cx)
                },
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::TerminalSizeDelta(0.5), w, cx)
                },
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::TerminalSizeDelta(term_reset_delta), w, cx)
                },
            ),
            ui::popup_row(
                "popup-editor-font",
                "Editor Font",
                Some("Monospace typeface for live code tabs"),
                label_for_option(MONO_FONTS, &settings.editor_font_family),
                false,
                {
                    let cb = on_action.clone();
                    let cur = settings.editor_font_family.clone();
                    let opts = mono_font_opts;
                    move |pos, w, cx| {
                        let pick_cb = cb.clone();
                        let menu_opts = make_popup_options(&opts, &cur, move |val, w, cx| {
                            pick_cb(SettingsAction::SetEditorFont(val), w, cx);
                        });
                        cb(SettingsAction::OpenPopup(pos, menu_opts), w, cx);
                    }
                },
            ),
            ui::stepper_row(
                "Editor Size",
                None,
                format!("{:.1} pt", settings.editor_font_size),
                ed_size_non_default,
                false,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::EditorSizeDelta(-0.5), w, cx)
                },
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::EditorSizeDelta(0.5), w, cx)
                },
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::EditorSizeDelta(editor_reset_delta), w, cx)
                },
            ),
        ],
    );

    // 3. Accessibility & Motion
    let accessibility_card = ui::inset_group(
        Some("Accessibility"),
        None,
        vec![ui::toggle_row(
            "Reduced Motion",
            Some("Replaces interface animations and hover fades with instant updates"),
            settings.reduced_motion,
            false,
            ui_state.anim_seq_for("Reduced Motion"),
            settings.reduced_motion,
            {
                let cb = on_action.clone();
                move |w, cx| cb(SettingsAction::ToggleReducedMotion, w, cx)
            },
        )],
    );

    // 4. Progressive Disclosure: Custom Themes (tucked cleanly so Appearance stays uncluttered)
    let custom_themes_card = ui::disclosure_card(
        "disc-custom-themes",
        "Custom Color Palettes",
        "Warm Obsidian, Dark Modern, and specialty studio themes",
        ui_state.custom_themes_open,
        ui_state.disclosure_anim_seq_for(DisclosureSection::CustomThemes),
        settings.reduced_motion,
        {
            let cb = on_action.clone();
            move |w, cx| {
                cb(
                    SettingsAction::ToggleDisclosure(DisclosureSection::CustomThemes),
                    w,
                    cx,
                )
            }
        },
        vec![div()
            .px(theme::s(14.0))
            .py(theme::s(12.0))
            .child(render_custom_theme_grid(
                &settings.theme,
                reduced_motion,
                on_action.clone(),
            ))
            .into_any_element()],
    );

    // 5. Progressive Disclosure: Line Height fine-tuning
    let line_height_card = ui::disclosure_card(
        "disc-typography-adv",
        "Line Spacing",
        "Fine-tune terminal and code editor row density",
        ui_state.typography_advanced_open,
        ui_state.disclosure_anim_seq_for(DisclosureSection::TypographyAdvanced),
        settings.reduced_motion,
        {
            let cb = on_action.clone();
            move |w, cx| {
                cb(
                    SettingsAction::ToggleDisclosure(DisclosureSection::TypographyAdvanced),
                    w,
                    cx,
                )
            }
        },
        vec![
            ui::stepper_row(
                "Terminal Line Height",
                None,
                format!("{:.2}×", settings.terminal_line_height),
                term_lh_non_default,
                false,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::TerminalLineHeightDelta(-0.05), w, cx)
                },
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::TerminalLineHeightDelta(0.05), w, cx)
                },
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::TerminalLineHeightReset, w, cx)
                },
            ),
            ui::stepper_row(
                "Editor Line Height",
                None,
                format!("{:.2}×", settings.editor_line_height),
                ed_lh_non_default,
                false,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::EditorLineHeightDelta(-0.05), w, cx)
                },
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::EditorLineHeightDelta(0.05), w, cx)
                },
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::EditorLineHeightReset, w, cx)
                },
            ),
        ],
    );

    vec![
        appearance_card,
        typography_card,
        accessibility_card,
        custom_themes_card,
        line_height_card,
    ]
}

fn render_terminal_pane(
    settings: &DesktopSettings,
    ui_state: &SettingsUiState,
    on_action: impl Fn(SettingsAction, &mut Window, &mut gpui::App) + 'static + Clone,
) -> Vec<AnyElement> {
    const SCROLLBACK_OPTS: &[(&str, &str)] = &[
        ("2,000 lines", "2000"),
        ("4,000 lines", "4000"),
        ("10,000 lines", "10000"),
        ("25,000 lines", "25000"),
        ("50,000 lines", "50000"),
    ];
    let scroll_non_default = (settings.terminal_scroll_speed - 1.0).abs() > 0.01;
    let tui_non_default = (settings.tui_wheel_sensitivity - 1.0).abs() > 0.01;

    let display_card = ui::inset_group(
        None,
        None,
        vec![
            ui::segmented_row(
                "Cursor Shape",
                None,
                &settings.terminal_cursor_shape,
                &[
                    ("Auto", "auto"),
                    ("Block", "block"),
                    ("Beam", "beam"),
                    ("Underline", "underline"),
                ],
                {
                    let cb = on_action.clone();
                    move |val, w, cx| cb(SettingsAction::SetTerminalCursorShape(val), w, cx)
                },
            ),
            ui::toggle_row(
                "Smooth Smear Cursor",
                Some("GPU cursor glide trail while typing or navigating"),
                settings.smooth_cursor,
                false,
                ui_state.anim_seq_for("Smooth Smear Cursor"),
                settings.reduced_motion,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleSmoothCursor, w, cx)
                },
            ),
            ui::popup_row(
                "popup-scrollback",
                "Scrollback History",
                Some("Lines retained for newly opened tabs"),
                label_for_option(SCROLLBACK_OPTS, &settings.terminal_scrollback.to_string()),
                false,
                {
                    let cb = on_action.clone();
                    let cur = settings.terminal_scrollback.to_string();
                    let opts = static_pairs_owned(SCROLLBACK_OPTS);
                    move |pos, w, cx| {
                        let pick_cb = cb.clone();
                        let menu_opts = make_popup_options(&opts, &cur, move |val, w, cx| {
                            if let Ok(n) = val.parse::<usize>() {
                                pick_cb(SettingsAction::SetTerminalScrollback(n), w, cx);
                            }
                        });
                        cb(SettingsAction::OpenPopup(pos, menu_opts), w, cx);
                    }
                },
            ),
            ui::toggle_row(
                "Copy Selection on Release",
                Some("Automatically copy highlighted terminal text to clipboard"),
                settings.copy_on_select,
                false,
                ui_state.anim_seq_for("Copy Selection on Release"),
                settings.reduced_motion,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleCopyOnSelect, w, cx)
                },
            ),
        ],
    );

    let advanced_card = ui::disclosure_card(
        "disc-terminal-adv",
        "Input & Scroll Tuning",
        "Predictive local echo and wheel sensitivity",
        ui_state.terminal_advanced_open,
        ui_state.disclosure_anim_seq_for(DisclosureSection::TerminalAdvanced),
        settings.reduced_motion,
        {
            let cb = on_action.clone();
            move |w, cx| {
                cb(
                    SettingsAction::ToggleDisclosure(DisclosureSection::TerminalAdvanced),
                    w,
                    cx,
                )
            }
        },
        vec![
            ui::toggle_row(
                "Predictive Local Echo",
                Some("Display typed characters immediately on high-latency links"),
                settings.predictive_echo,
                false,
                ui_state.anim_seq_for("Predictive Local Echo"),
                settings.reduced_motion,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::TogglePredictiveEcho, w, cx)
                },
            ),
            ui::stepper_row(
                "Scroll Speed",
                Some("Wheel multiplier for local scrollback"),
                format!("{}%", (settings.terminal_scroll_speed * 100.0).round() as i32),
                scroll_non_default,
                false,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::TerminalScrollDelta(-0.25), w, cx)
                },
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::TerminalScrollDelta(0.25), w, cx)
                },
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::TerminalScrollReset, w, cx)
                },
            ),
            ui::stepper_row(
                "Full-Screen App Wheel",
                Some("Scroll speed inside Claude Code, OpenCode, Vim, and tmux"),
                format!("{}%", (settings.tui_wheel_sensitivity * 100.0).round() as i32),
                tui_non_default,
                false,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::TuiWheelDelta(-0.25), w, cx)
                },
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::TuiWheelDelta(0.25), w, cx)
                },
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::TuiWheelReset, w, cx)
                },
            ),
        ],
    );

    vec![display_card, advanced_card]
}

fn render_editor_pane(
    settings: &DesktopSettings,
    ui_state: &SettingsUiState,
    on_action: impl Fn(SettingsAction, &mut Window, &mut gpui::App) + 'static + Clone,
) -> Vec<AnyElement> {
    let scroll_non_default = (settings.editor_scroll_speed - 1.0).abs() > 0.01;

    let files_card = ui::inset_group(
        None,
        None,
        vec![
            ui::toggle_row(
                "Open Files in Separate Window",
                Some("Open clicked files and previews in a standalone window"),
                settings.open_files_in_window,
                false,
                ui_state.anim_seq_for("Open Files in Separate Window"),
                settings.reduced_motion,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleOpenFilesInWindow, w, cx)
                },
            ),
            ui::toggle_row(
                "Follow Agent Live Edits",
                Some("Automatically open files modified by your active AI agent"),
                settings.follow_agent_code,
                false,
                ui_state.anim_seq_for("Follow Agent Live Edits"),
                settings.reduced_motion,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleFollowAgentCode, w, cx)
                },
            ),
            ui::segmented_row(
                "Tab Width",
                Some("Spaces per indentation level"),
                &settings.editor_tab_size.to_string(),
                &[("2", "2"), ("4", "4"), ("8", "8")],
                {
                    let cb = on_action.clone();
                    move |val, w, cx| {
                        if let Ok(n) = val.parse::<usize>() {
                            cb(SettingsAction::SetEditorTabSize(n), w, cx);
                        }
                    }
                },
            ),
        ],
    );

    let advanced_card = ui::disclosure_card(
        "disc-editor-adv",
        "Scroll Tuning",
        "Adjust wheel speed in code tabs",
        ui_state.editor_advanced_open,
        ui_state.disclosure_anim_seq_for(DisclosureSection::EditorAdvanced),
        settings.reduced_motion,
        {
            let cb = on_action.clone();
            move |w, cx| {
                cb(
                    SettingsAction::ToggleDisclosure(DisclosureSection::EditorAdvanced),
                    w,
                    cx,
                )
            }
        },
        vec![ui::stepper_row(
            "Editor Scroll Speed",
            None,
            format!("{}%", (settings.editor_scroll_speed * 100.0).round() as i32),
            scroll_non_default,
            false,
            {
                let cb = on_action.clone();
                move |w, cx| cb(SettingsAction::EditorScrollDelta(-0.25), w, cx)
            },
            {
                let cb = on_action.clone();
                move |w, cx| cb(SettingsAction::EditorScrollDelta(0.25), w, cx)
            },
            {
                let cb = on_action.clone();
                move |w, cx| cb(SettingsAction::EditorScrollReset, w, cx)
            },
        )],
    );

    vec![files_card, advanced_card]
}

fn render_workspace_pane(
    settings: &DesktopSettings,
    default_agent_opts: &[(String, String)],
    ui_state: &SettingsUiState,
    on_action: impl Fn(SettingsAction, &mut Window, &mut gpui::App) + 'static + Clone,
) -> Vec<AnyElement> {
    let session_card = ui::inset_group(
        Some("Sessions"),
        None,
        vec![
            ui::popup_row(
                "popup-default-agent",
                "Default Agent",
                Some("Pre-selected agent when starting a new session"),
                label_for_owned_option(default_agent_opts, &settings.default_agent),
                false,
                {
                    let cb = on_action.clone();
                    let cur = settings.default_agent.clone();
                    let opts = default_agent_opts.to_vec();
                    move |pos, w, cx| {
                        let pick_cb = cb.clone();
                        let menu_opts = make_popup_options(&opts, &cur, move |val, w, cx| {
                            pick_cb(SettingsAction::SetDefaultAgent(val), w, cx);
                        });
                        cb(SettingsAction::OpenPopup(pos, menu_opts), w, cx);
                    }
                },
            ),
            ui::toggle_row(
                "Auto-Open First Session",
                Some("Open the first live session automatically once per connection"),
                settings.auto_open_session,
                false,
                ui_state.anim_seq_for("Auto-Open First Session"),
                settings.reduced_motion,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleAutoOpenSession, w, cx)
                },
            ),
        ],
    );

    let layout_card = ui::inset_group(
        Some("Layout"),
        None,
        vec![
            ui::segmented_row(
                "Sidebar Side",
                None,
                if settings.sidebar_right { "right" } else { "left" },
                &[("Left", "left"), ("Right", "right")],
                {
                    let cb = on_action.clone();
                    let is_right = settings.sidebar_right;
                    move |val, w, cx| {
                        if (val == "right") != is_right {
                            cb(SettingsAction::ToggleSidebarRight, w, cx);
                        }
                    }
                },
            ),
            ui::segmented_row(
                "Split Arrangement",
                None,
                if settings.swap_blocks {
                    "agent-left"
                } else {
                    "code-left"
                },
                &[("Code | Agent", "code-left"), ("Agent | Code", "agent-left")],
                {
                    let cb = on_action.clone();
                    let swapped = settings.swap_blocks;
                    move |val, w, cx| {
                        if (val == "agent-left") != swapped {
                            cb(SettingsAction::ToggleSwapBlocks, w, cx);
                        }
                    }
                },
            ),
            ui::toggle_row(
                "Show File Tree in Sidebar",
                Some("Sync and browse the active server directory in the sidebar"),
                settings.show_files_in_explorer,
                false,
                ui_state.anim_seq_for("Show File Tree in Sidebar"),
                settings.reduced_motion,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleShowFilesInExplorer, w, cx)
                },
            ),
        ],
    );

    vec![session_card, layout_card]
}

fn render_notifications_pane(
    settings: &DesktopSettings,
    voice_search_input: &Entity<TextInput>,
    voice_state: &VoicePackViewState,
    ui_state: &SettingsUiState,
    on_action: impl Fn(SettingsAction, &mut Window, &mut gpui::App) + 'static + Clone,
) -> Vec<AnyElement> {
    use crate::notifications::{SoundCategory, SoundPreset};

    let notif_disabled = !settings.notify_on_waiting;
    let sound_disabled = !settings.notify_sound;
    let vol_non_default = (settings.notify_sound_volume - 0.75).abs() > 0.01;
    let active_voice_pack = settings.active_voice_pack_id().map(str::to_string);
    let active_preset = if active_voice_pack.is_some() {
        None
    } else {
        Some(settings.sound_preset())
    };

    let delivery_card = ui::inset_group(
        Some("Delivery"),
        None,
        vec![
            ui::toggle_row(
                "Enable Notifications",
                Some("In-app Liquid Glass banners, floating overlays, and system alerts"),
                settings.notify_on_waiting,
                false,
                ui_state.anim_seq_for("Enable Notifications"),
                settings.reduced_motion,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleNotifyOnWaiting, w, cx)
                },
            ),
            ui::segmented_row(
                "Banner Style",
                Some("Liquid Trophy adds specular sheen, Codec wave, elapsed time & Kill-Feed stack"),
                &settings.notify_style,
                &[
                    ("Liquid Trophy", "liquid-trophy"),
                    ("Classic", "classic-apple"),
                    ("Kill-Feed", "compact-feed"),
                ],
                {
                    let cb = on_action.clone();
                    move |val, w, cx| cb(SettingsAction::SetNotifyStyle(val), w, cx)
                },
            ),
            ui::toggle_row(
                "Only When in Background",
                Some("Silence alerts while actively working in SRV"),
                settings.notify_background_only,
                notif_disabled,
                ui_state.anim_seq_for("Only When in Background"),
                settings.reduced_motion,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleNotifyBackgroundOnly, w, cx)
                },
            ),
            ui::toggle_row(
                "Floating System Overlay",
                Some("Show compact cards above other windows when unfocused"),
                settings.notify_system_overlay,
                notif_disabled,
                ui_state.anim_seq_for("Floating System Overlay"),
                settings.reduced_motion,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleNotifySystemOverlay, w, cx)
                },
            ),
        ],
    );

    let events_card = ui::inset_group(
        Some("Events"),
        None,
        vec![
            ui::toggle_row(
                "Questions & Approvals",
                None,
                settings.notify_on_question,
                notif_disabled,
                ui_state.anim_seq_for("Questions & Approvals"),
                settings.reduced_motion,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleNotifyOnQuestion, w, cx)
                },
            ),
            ui::toggle_row(
                "Task Completed",
                None,
                settings.notify_on_completed,
                notif_disabled,
                ui_state.anim_seq_for("Task Completed"),
                settings.reduced_motion,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleNotifyOnCompleted, w, cx)
                },
            ),
            ui::toggle_row(
                "Errors, Stalls & Exits",
                None,
                settings.notify_on_error,
                notif_disabled,
                ui_state.anim_seq_for("Errors, Stalls & Exits"),
                settings.reduced_motion,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleNotifyOnError, w, cx)
                },
            ),
            ui::toggle_row(
                "Checkpoints & Terminal Bell",
                None,
                settings.notify_on_bell,
                notif_disabled,
                ui_state.anim_seq_for("Checkpoints & Terminal Bell"),
                settings.reduced_motion,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleNotifyOnBell, w, cx)
                },
            ),
        ],
    );

    let render_sound_group = |title: &'static str, cat: SoundCategory| -> AnyElement {
        let presets: Vec<SoundPreset> = SoundPreset::VISIBLE
            .iter()
            .copied()
            .filter(|p| p.category() == cat)
            .collect();
        let rows: Vec<AnyElement> = presets
            .chunks(2)
            .map(|pair| {
                let mut row = div().w_full().flex().gap(theme::s(6.0));
                for &preset in pair {
                    let selected = active_preset == Some(preset);
                    let key = preset.key().to_string();
                    let cb = on_action.clone();
                    row = row.child(
                        div()
                            .id(SharedString::from(format!("sound-pack-{}", preset.key())))
                            .flex_1()
                            .w_full()
                            .min_w_0()
                            .px(theme::s(10.0))
                            .py(theme::s(7.5))
                            .rounded(theme::s(8.0))
                            .bg(if selected {
                                theme::accent_tint()
                            } else {
                                theme::bg_surface()
                            })
                            .border_1()
                            .border_color(if selected {
                                theme::accent_link()
                            } else {
                                theme::border_subtle()
                            })
                            .when(!sound_disabled, |el| {
                                el.tab_index(0)
                                    .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                    .cursor_pointer()
                                    .hover(|s| {
                                        s.bg(if selected {
                                            theme::accent_tint()
                                        } else {
                                            theme::bg_elevated()
                                        })
                                    })
                                    .active(|s| s.opacity(0.82))
                                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                                        window.prevent_default();
                                    })
                                    .on_click(move |_, w, cx| {
                                        cx.stop_propagation();
                                        cb(
                                            SettingsAction::SetNotifySoundPreset(key.clone()),
                                            w,
                                            cx,
                                        );
                                    })
                            })
                            .flex()
                            .items_center()
                            .gap(theme::s(8.0))
                            .child(
                                div()
                                    .w(theme::s(15.0))
                                    .h(theme::s(15.0))
                                    .rounded_full()
                                    .flex_shrink_0()
                                    .bg(if selected {
                                        theme::accent_link()
                                    } else {
                                        theme::bg_elevated()
                                    })
                                    .border_1()
                                    .border_color(if selected {
                                        theme::accent_link()
                                    } else {
                                        theme::border_strong()
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when(selected, |el| {
                                        el.child(icons::icon(
                                            icons::CHECK,
                                            9.5,
                                            theme::btn_primary_fg(),
                                        ))
                                    }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(1.0))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(theme::st(12.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(if selected {
                                                theme::ink_bright()
                                            } else {
                                                theme::ink_primary()
                                            })
                                            .child(preset.label()),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(theme::st(10.5))
                                            .text_color(theme::ink_secondary())
                                            .child(preset.tagline()),
                                    ),
                            ),
                    );
                }
                if pair.len() == 1 {
                    row = row.child(div().flex_1().w_full().min_w_0());
                }
                row.into_any_element()
            })
            .collect();

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(theme::s(6.0))
            .child(
                div()
                    .text_size(theme::st(11.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::ink_secondary())
                    .child(title),
            )
            .children(rows)
            .into_any_element()
    };

    // ── Aperture Science GLaDOS Flagship + Curated SRV Facility Announcer ──
    let _ = voice_search_input;
    let glados_pack = voice_state
        .catalog
        .iter()
        .find(|p| p.name == crate::sound_packs::GLADOS_PACK_ID);
    let glados_selected =
        active_voice_pack.as_deref() == Some(crate::sound_packs::GLADOS_PACK_ID);
    let glados_installed = voice_state
        .installed
        .contains(crate::sound_packs::GLADOS_PACK_ID);
    let glados_installing =
        voice_state.installing.as_deref() == Some(crate::sound_packs::GLADOS_PACK_ID);
    let glados_needs_upgrade =
        glados_installed && crate::sound_packs::glados_needs_upgrade();
    let glados_stats = crate::sound_packs::pack_stats_in(
        &crate::sound_packs::sound_packs_dir(),
        crate::sound_packs::GLADOS_PACK_ID,
    );
    let glados_badge = if glados_installing {
        voice_state
            .install_progress
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|s| format!("Installing · {s}"))
            .unwrap_or_else(|| "Installing…".to_string())
    } else if glados_needs_upgrade {
        "Upgrade Available".to_string()
    } else if glados_selected && glados_installed {
        "Active · Core".to_string()
    } else if glados_installed {
        "Offline Ready".to_string()
    } else {
        "Install 400+ Lines".to_string()
    };
    let glados_meta = match glados_stats {
        Some(ref st)
            if st.unique_clips >= 240
                && st.version == crate::sound_packs::GLADOS_APERTURE_VERSION =>
        {
            format!(
                "{} studio lines · {} pooled categories · Portal 1/2/Co-op & Aperture SRV",
                st.unique_clips, st.categories
            )
        }
        Some(ref st) => format!(
            "v{} ({} lines) installed · click Upgrade for 420+ Portal 1/2/Co-op pooled lines",
            if st.version.is_empty() {
                "1.0"
            } else {
                st.version.as_str()
            },
            st.unique_clips
        ),
        None => glados_pack
            .map(|p| p.subtitle())
            .unwrap_or_else(|| "420+ Portal 1/2/Co-op lines with pooled shuffle diversity".to_string()),
    };

    let cb_glados_click = on_action.clone();
    let cb_glados_upgrade = on_action.clone();
    let cb_glados_cancel = on_action.clone();
    let cb_glados_delete = on_action.clone();
    let glados_hero_card = div()
        .id("voice-pack-glados-hero")
        .w_full()
        .px(theme::s(12.0))
        .py(theme::s(10.0))
        .rounded(theme::s(10.0))
        .bg(if glados_selected {
            theme::accent_tint()
        } else {
            theme::bg_surface()
        })
        .border_1()
        .border_color(if glados_selected {
            theme::accent_link()
        } else if glados_installing {
            theme::waiting()
        } else {
            theme::border_strong()
        })
        .when(!sound_disabled && !glados_installing, |el| {
            el.tab_index(0)
                .focus(|s| s.shadow(ui::focus_ring_shadow()))
                .cursor_pointer()
                .hover(|s| {
                    s.bg(if glados_selected {
                        theme::accent_tint()
                    } else {
                        theme::bg_elevated()
                    })
                })
                .active(|s| s.opacity(0.86))
                .on_mouse_down(MouseButton::Left, |_, window, _| {
                    window.prevent_default();
                })
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    if glados_needs_upgrade {
                        cb_glados_click(SettingsAction::UpgradeGladosPack, w, cx);
                    } else {
                        cb_glados_click(
                            SettingsAction::SelectVoicePack(
                                crate::sound_packs::GLADOS_PACK_ID.to_string(),
                            ),
                            w,
                            cx,
                        );
                    }
                })
        })
        .flex()
        .items_center()
        .gap(theme::s(10.0))
        .child(
            div()
                .w(theme::s(20.0))
                .h(theme::s(20.0))
                .rounded_full()
                .flex_shrink_0()
                .bg(if glados_selected {
                    theme::accent_link()
                } else if glados_installed {
                    theme::ready_tint()
                } else {
                    theme::bg_elevated()
                })
                .border_1()
                .border_color(if glados_selected {
                    theme::accent_link()
                } else if glados_installed {
                    theme::ready()
                } else {
                    theme::border_strong()
                })
                .flex()
                .items_center()
                .justify_center()
                .when(glados_selected, |el| {
                    el.child(icons::icon(icons::CHECK, 11.0, theme::btn_primary_fg()))
                })
                .when(!glados_selected && glados_installed, |el| {
                    el.child(icons::icon(icons::CHECK, 10.0, theme::ready()))
                }),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(theme::s(6.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(theme::st(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme::ink_bright())
                                .child("GLaDOS · Aperture Science Core"),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .whitespace_nowrap()
                                .px(theme::s(7.0))
                                .py(px(1.5))
                                .rounded_full()
                                .bg(if glados_installing || glados_needs_upgrade {
                                    theme::waiting_tint()
                                } else if glados_selected {
                                    theme::accent_tint()
                                } else if glados_installed {
                                    theme::ready_tint()
                                } else {
                                    theme::bg_elevated()
                                })
                                .text_size(theme::st(10.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if glados_installing || glados_needs_upgrade {
                                    theme::waiting()
                                } else if glados_selected {
                                    theme::accent_link()
                                } else if glados_installed {
                                    theme::ready()
                                } else {
                                    theme::ink_secondary()
                                })
                                .child(SharedString::from(glados_badge)),
                        ),
                )
                .child(
                    div()
                        .text_size(theme::st(11.0))
                        .text_color(theme::ink_secondary())
                        .child(SharedString::from(glados_meta)),
                ),
        )
        .when(glados_installing, |row| {
            row.child(ui::push_button(
                "glados-cancel-btn",
                "Cancel",
                ButtonStyle::Secondary,
                false,
                move |w, cx| cb_glados_cancel(SettingsAction::CancelVoicePackInstall, w, cx),
            ))
        })
        .when(glados_needs_upgrade && !glados_installing, |row| {
            row.child(ui::push_button(
                "glados-upgrade-btn",
                "Upgrade",
                ButtonStyle::Prominent,
                sound_disabled,
                move |w, cx| cb_glados_upgrade(SettingsAction::UpgradeGladosPack, w, cx),
            ))
        })
        .when(glados_installed && !glados_installing, |row| {
            let cb_del = cb_glados_delete.clone();
            row.child(
                div()
                    .id("voice-pack-delete-glados")
                    .w(theme::s(26.0))
                    .h(theme::s(26.0))
                    .rounded(theme::s(6.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::danger_tint()))
                    .active(|s| s.opacity(0.75))
                    .tooltip(tooltip::tip("Delete GLaDOS pack from disk", None))
                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                        cx.stop_propagation();
                        window.prevent_default();
                    })
                    .on_click(move |_, w, cx| {
                        cx.stop_propagation();
                        cb_del(
                            SettingsAction::DeleteVoicePack(
                                crate::sound_packs::GLADOS_PACK_ID.to_string(),
                            ),
                            w,
                            cx,
                        );
                    })
                    .child(icons::icon(icons::TRASH, 13.0, theme::danger())),
            )
        });

    let secondary_packs: Vec<&crate::sound_packs::RegistryPack> = voice_state
        .catalog
        .iter()
        .filter(|p| p.name != crate::sound_packs::GLADOS_PACK_ID)
        .collect();
    let voice_pack_rows: Vec<AnyElement> = secondary_packs
        .chunks(2)
        .map(|pair| {
            let mut row = div().w_full().flex().gap(theme::s(6.0));
            for pack in pair {
                let pack_id = pack.name.clone();
                let pack_id_del = pack.name.clone();
                let pack_title_del = pack.title().to_string();
                let selected = active_voice_pack.as_deref() == Some(pack_id.as_str());
                let installed = voice_state.installed.contains(&pack_id) || pack.is_custom;
                let installing = voice_state.installing.as_deref() == Some(pack_id.as_str());
                let status_label: SharedString = if installing {
                    SharedString::from(
                        voice_state
                            .install_progress
                            .as_deref()
                            .filter(|s| !s.is_empty())
                            .map(|s| format!("{s}"))
                            .unwrap_or_else(|| "Installing…".to_string()),
                    )
                } else if selected && installed {
                    SharedString::from("Active")
                } else if installed {
                    SharedString::from("Ready")
                } else {
                    SharedString::from("Install")
                };
                let cb = on_action.clone();
                let cb_del = on_action.clone();
                let cb_cancel = on_action.clone();
                row = row.child(
                    div()
                        .id(SharedString::from(format!("voice-pack-{pack_id}")))
                        .flex_1()
                        .w_full()
                        .min_w_0()
                        .px(theme::s(10.0))
                        .py(theme::s(7.5))
                        .rounded(theme::s(8.0))
                        .bg(if selected {
                            theme::accent_tint()
                        } else {
                            theme::bg_surface()
                        })
                        .border_1()
                        .border_color(if selected {
                            theme::accent_link()
                        } else if installing {
                            theme::waiting()
                        } else {
                            theme::border_subtle()
                        })
                        .when(!sound_disabled && !installing, |el| {
                            el.tab_index(0)
                                .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                .cursor_pointer()
                                .hover(|s| {
                                    s.bg(if selected {
                                        theme::accent_tint()
                                    } else {
                                        theme::bg_elevated()
                                    })
                                })
                                .active(|s| s.opacity(0.82))
                                .on_mouse_down(MouseButton::Left, |_, window, _| {
                                    window.prevent_default();
                                })
                                .on_click(move |_, w, cx| {
                                    cx.stop_propagation();
                                    cb(SettingsAction::SelectVoicePack(pack_id.clone()), w, cx);
                                })
                        })
                        .flex()
                        .items_center()
                        .gap(theme::s(8.0))
                        .child(
                            div()
                                .w(theme::s(15.0))
                                .h(theme::s(15.0))
                                .rounded_full()
                                .flex_shrink_0()
                                .bg(if selected {
                                    theme::accent_link()
                                } else if installed {
                                    theme::ready_tint()
                                } else {
                                    theme::bg_elevated()
                                })
                                .border_1()
                                .border_color(if selected {
                                    theme::accent_link()
                                } else if installed {
                                    theme::ready()
                                } else {
                                    theme::border_strong()
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(selected, |el| {
                                    el.child(icons::icon(
                                        icons::CHECK,
                                        9.5,
                                        theme::btn_primary_fg(),
                                    ))
                                })
                                .when(!selected && installed, |el| {
                                    el.child(icons::icon(icons::CHECK, 8.5, theme::ready()))
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(1.0))
                                .child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(theme::s(5.0))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(theme::st(12.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(if selected {
                                                    theme::ink_bright()
                                                } else {
                                                    theme::ink_primary()
                                                })
                                                .child(SharedString::from(pack.title().to_string())),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .flex()
                                                .items_center()
                                                .gap(theme::s(4.0))
                                                .child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .whitespace_nowrap()
                                                        .px(theme::s(5.0))
                                                        .py(px(1.0))
                                                        .rounded_full()
                                                        .bg(if installing {
                                                            theme::waiting_tint()
                                                        } else if selected {
                                                            theme::accent_tint()
                                                        } else if installed {
                                                            theme::ready_tint()
                                                        } else {
                                                            theme::bg_elevated()
                                                        })
                                                        .text_size(theme::st(9.5))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(if installing {
                                                            theme::waiting()
                                                        } else if selected {
                                                            theme::accent_link()
                                                        } else if installed {
                                                            theme::ready()
                                                        } else {
                                                            theme::ink_secondary()
                                                        })
                                                        .child(status_label),
                                                )
                                                .when(installing, |el| {
                                                    el.child(
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "voice-pack-cancel-{pack_id_del}"
                                                            )))
                                                            .px(theme::s(5.0))
                                                            .py(px(1.0))
                                                            .rounded(theme::s(4.0))
                                                            .bg(theme::bg_elevated())
                                                            .text_size(theme::st(9.5))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(theme::danger())
                                                            .cursor_pointer()
                                                            .hover(|s| s.bg(theme::danger_tint()))
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                |_, window, cx| {
                                                                    cx.stop_propagation();
                                                                    window.prevent_default();
                                                                },
                                                            )
                                                            .on_click(move |_, w, cx| {
                                                                cx.stop_propagation();
                                                                cb_cancel(
                                                                    SettingsAction::CancelVoicePackInstall,
                                                                    w,
                                                                    cx,
                                                                );
                                                            })
                                                            .child("Cancel"),
                                                    )
                                                })
                                                .when(installed && !installing, |el| {
                                                    let del_id = pack_id_del.clone();
                                                    el.child(
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "voice-pack-delete-{pack_id_del}"
                                                            )))
                                                            .w(theme::s(20.0))
                                                            .h(theme::s(20.0))
                                                            .rounded(theme::s(5.0))
                                                            .flex_shrink_0()
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .cursor_pointer()
                                                            .hover(|s| s.bg(theme::danger_tint()))
                                                            .active(|s| s.opacity(0.75))
                                                            .tooltip(tooltip::tip(
                                                                format!("Delete {pack_title_del}"),
                                                                None,
                                                            ))
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                |_, window, cx| {
                                                                    cx.stop_propagation();
                                                                    window.prevent_default();
                                                                },
                                                            )
                                                            .on_click(move |_, w, cx| {
                                                                cx.stop_propagation();
                                                                cb_del(
                                                                    SettingsAction::DeleteVoicePack(
                                                                        del_id.clone(),
                                                                    ),
                                                                    w,
                                                                    cx,
                                                                );
                                                            })
                                                            .child(icons::icon(
                                                                icons::TRASH,
                                                                11.0,
                                                                theme::danger(),
                                                            )),
                                                    )
                                                }),
                                        ),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(theme::st(10.5))
                                        .text_color(theme::ink_secondary())
                                        .child(SharedString::from(pack.subtitle())),
                                ),
                        ),
                );
            }
            if pair.len() == 1 {
                row = row.child(div().flex_1().w_full().min_w_0());
            }
            row.into_any_element()
        })
        .collect();

    let cb_refresh_packs = on_action.clone();
    let voice_packs_section = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(theme::s(7.0))
        .child(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(theme::s(6.0))
                .child(
                    div()
                        .text_size(theme::st(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme::ink_secondary())
                        .child("SRV Facility Announcer · Aperture & Mainframe Voices"),
                )
                .child(ui::push_button(
                    "voice-packs-sync-btn",
                    if voice_state.registry_loading {
                        "Scanning…"
                    } else {
                        "Rescan"
                    },
                    ButtonStyle::Secondary,
                    voice_state.registry_loading,
                    move |w, cx| cb_refresh_packs(SettingsAction::RefreshVoiceCatalog, w, cx),
                )),
        )
        .child(glados_hero_card)
        .when_some(voice_state.status_note.clone(), |col, note| {
            let is_err = note.to_ascii_lowercase().contains("failed")
                || note.to_ascii_lowercase().contains("error");
            col.child(
                div()
                    .text_size(theme::st(11.0))
                    .text_color(if is_err {
                        theme::danger_ink()
                    } else {
                        theme::accent_link()
                    })
                    .child(SharedString::from(note)),
            )
        })
        .when_some(crate::notifications::last_audio_error(), |col, err| {
            col.child(
                div()
                    .text_size(theme::st(10.5))
                    .text_color(theme::danger_ink())
                    .child(SharedString::from(format!("Audio playback issue: {err}"))),
            )
        })
        .children(voice_pack_rows)
        .child(
            div()
                .text_size(theme::st(10.5))
                .text_color(theme::ink_muted())
                .child("Shuffle-bag zero-repeat rotation · single-lane voice arbiter · drop custom folders in ~/.config/srv/sound-packs/."),
        );

    let sound_gallery_row = div()
        .w_full()
        .px(theme::s(14.0))
        .py(theme::s(12.0))
        .when(sound_disabled, |el| el.opacity(0.45))
        .flex()
        .flex_col()
        .gap(theme::s(12.0))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(theme::s(8.0))
                .overflow_hidden()
                .child(
                    div()
                        .flex_shrink_0()
                        .whitespace_nowrap()
                        .text_size(theme::st(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::ink_bright())
                        .child("Alert Sound"),
                )
                .child(
                    div()
                        .min_w_0()
                        .text_size(theme::st(11.5))
                        .text_color(theme::ink_secondary())
                        .child("Click any facility voice or studio tone to select & audition"),
                ),
        )
        .child(voice_packs_section)
        .child(render_sound_group("Apple Studio", SoundCategory::Apple))
        .child(render_sound_group("Aperture & Lab Synths", SoundCategory::Game))
        .child(render_sound_group("Minimal Tones", SoundCategory::Classic))
        .into_any_element();

    let cb_card = on_action.clone();
    let audition_cues: &[crate::notifications::AnnouncerCue] = &[
        crate::notifications::AnnouncerCue::Boot,
        crate::notifications::AnnouncerCue::DoneStandard,
        crate::notifications::AnnouncerCue::DoneMarathon,
        crate::notifications::AnnouncerCue::DoneStreak,
        crate::notifications::AnnouncerCue::NeedApproval,
        crate::notifications::AnnouncerCue::RateLimitQuota,
        crate::notifications::AnnouncerCue::ErrorStreak,
        crate::notifications::AnnouncerCue::FleetLaunch,
        crate::notifications::AnnouncerCue::RageInput,
    ];
    let mut audition_bar = div()
        .flex()
        .flex_wrap()
        .justify_end()
        .items_center()
        .gap(theme::s(5.0));
    for &cue in audition_cues {
        let cb_cue = on_action.clone();
        audition_bar = audition_bar.child(ui::push_button(
            SharedString::from(format!("test-cue-{cue:?}")),
            cue.label(),
            ButtonStyle::Secondary,
            sound_disabled,
            move |w, cx| {
                cb_cue(SettingsAction::TestAnnouncerCue(cue), w, cx);
            },
        ));
    }
    audition_bar = audition_bar.child(ui::push_button(
        "settings-test-notification-btn",
        "Test Banner",
        ButtonStyle::Prominent,
        notif_disabled,
        move |w, cx| cb_card(SettingsAction::TestNotification, w, cx),
    ));

    let sounds_card = ui::inset_group(
        Some("Announcer, Sounds & Tactile Foley"),
        None,
        vec![
            ui::toggle_row(
                "Play Alert Sounds",
                None,
                settings.notify_sound,
                false,
                ui_state.anim_seq_for("Play Alert Sounds"),
                settings.reduced_motion,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleNotifySound, w, cx)
                },
            ),
            ui::segmented_row(
                "Announcer Coverage",
                Some("Focused: core alerts · Standard: +boot, fleet, rage, offline · Full: all 20 situations + nudges"),
                &settings.notify_announcer_verbosity,
                &[
                    ("Focused", "focused"),
                    ("Standard", "standard"),
                    ("Full Aperture", "full"),
                ],
                {
                    let cb = on_action.clone();
                    move |val, w, cx| cb(SettingsAction::SetAnnouncerVerbosity(val), w, cx)
                },
            ),
            ui::stepper_row(
                "Volume",
                None,
                format!("{}%", (settings.notify_sound_volume * 100.0).round() as i32),
                vol_non_default,
                sound_disabled,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::NotifyVolumeDelta(-0.10), w, cx)
                },
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::NotifyVolumeDelta(0.10), w, cx)
                },
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::NotifyVolumeReset, w, cx)
                },
            ),
            ui::segmented_row(
                "Tactile UI Foley",
                Some("Quiet Taptic clicks on split 50/50 snaps, Radial Ring & Mission Control"),
                &settings.ui_foley,
                &[("Off", "off"), ("Subtle", "subtle"), ("Tactile", "tactile")],
                {
                    let cb = on_action.clone();
                    move |val, w, cx| cb(SettingsAction::SetUiFoley(val), w, cx)
                },
            ),
            sound_gallery_row,
            ui::form_row(
                "Situations Audition",
                Some("Hear GLaDOS react to each SRV scenario"),
                sound_disabled && notif_disabled,
                audition_bar.into_any_element(),
            ),
        ],
    );

    vec![delivery_card, sounds_card, events_card]
}

fn render_transfers_pane(
    settings: &DesktopSettings,
    download_input: &Entity<TextInput>,
    ui_state: &SettingsUiState,
    on_action: impl Fn(SettingsAction, &mut Window, &mut gpui::App) + 'static + Clone,
) -> Vec<AnyElement> {
    let cb_dl_apply = on_action.clone();
    let cb_dl_home = on_action.clone();
    let cb_dl_desk = on_action.clone();

    let dest_card = ui::inset_group(
        Some("Downloads"),
        None,
        vec![div()
            .px(theme::s(14.0))
            .py(theme::s(12.0))
            .flex()
            .flex_col()
            .gap(theme::s(10.0))
            .child(
                div()
                    .flex()
                    .flex_wrap()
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
                                    .text_size(theme::st(13.0))
                                    .text_color(theme::ink_primary())
                                    .child("Download Folder"),
                            )
                            .child(
                                div()
                                    .text_size(theme::st(11.0))
                                    .text_color(theme::ink_muted())
                                    .child("Destination for files downloaded from remote servers"),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(theme::s(6.0))
                            .child(ui::push_button(
                                "dl-preset-downloads",
                                "~/Downloads",
                                ButtonStyle::Secondary,
                                false,
                                move |w, cx| {
                                    cb_dl_home(
                                        SettingsAction::SetDownloadDirPreset("~/Downloads".into()),
                                        w,
                                        cx,
                                    );
                                },
                            ))
                            .child(ui::push_button(
                                "dl-preset-desktop",
                                "~/Desktop",
                                ButtonStyle::Secondary,
                                false,
                                move |w, cx| {
                                    cb_dl_desk(
                                        SettingsAction::SetDownloadDirPreset("~/Desktop".into()),
                                        w,
                                        cx,
                                    );
                                },
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme::s(8.0))
                    .child(div().flex_1().min_w_0().child(download_input.clone()))
                    .child(ui::push_button(
                        "dl-dir-apply",
                        "Save",
                        ButtonStyle::Secondary,
                        false,
                        move |w, cx| cb_dl_apply(SettingsAction::ApplyDownloadDir, w, cx),
                    )),
            )
            .into_any_element()],
    );

    let tuning_card = ui::disclosure_card(
        "disc-transfers-adv",
        "Advanced Transfer Tuning",
        "QUIC direct fast-path, parallel streams, and chunk sizing",
        ui_state.transfers_advanced_open,
        ui_state.disclosure_anim_seq_for(DisclosureSection::TransfersAdvanced),
        settings.reduced_motion,
        {
            let cb = on_action.clone();
            move |w, cx| {
                cb(
                    SettingsAction::ToggleDisclosure(DisclosureSection::TransfersAdvanced),
                    w,
                    cx,
                )
            }
        },
        vec![
            ui::toggle_row(
                "Direct Fast-Path (QUIC)",
                Some("Use direct UDP when reachable with automatic HTTPS fallback"),
                settings.transfer_quic_p2p,
                false,
                ui_state.anim_seq_for("Direct Fast-Path (QUIC)"),
                settings.reduced_motion,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleQuicP2P, w, cx)
                },
            ),
            ui::segmented_row(
                "Parallel Streams",
                None,
                &settings.transfer_streams.to_string(),
                &[("4×", "4"), ("8×", "8"), ("12×", "12"), ("16×", "16")],
                {
                    let cb = on_action.clone();
                    move |val, w, cx| {
                        if let Ok(n) = val.parse::<usize>() {
                            cb(SettingsAction::SetTransferStreams(n), w, cx);
                        }
                    }
                },
            ),
            ui::segmented_row(
                "Chunk Size",
                None,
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
        ],
    );

    vec![dest_card, tuning_card]
}

fn render_updates_pane(
    settings: &DesktopSettings,
    update_status: &UpdateStatus,
    mirror_input: &Entity<TextInput>,
    ui_state: &SettingsUiState,
    on_action: impl Fn(SettingsAction, &mut Window, &mut gpui::App) + 'static + Clone,
) -> Vec<AnyElement> {
    const UPDATE_SOURCES: &[(&str, &str)] = &[
        ("Auto (Fastest)", "auto"),
        ("Mirror First", "mirror"),
        ("GitHub First", "github"),
    ];

    let cur_ver = updater::app_version();
    let target = updater::target_label();
    let exe_path = updater::current_exe_display();
    let manual_cmd = updater::manual_update_command();
    let config_display = if cfg!(windows) {
        "%APPDATA%\\srv\\desktop.json"
    } else {
        "~/.config/srv/desktop.json"
    };
    let (status_text, status_color, dl_frac) = format_update_status_line(update_status, cur_ver);

    let is_applied = matches!(update_status, UpdateStatus::Applied { .. });
    let is_busy = update_status.is_busy();
    let cb_check = on_action.clone();
    let cb_cancel = on_action.clone();
    let cb_restart = on_action.clone();
    let cb_mirror_apply = on_action.clone();
    let cb_copy_cfg = on_action.clone();
    let cb_copy_cmd = on_action.clone();
    let cb_open_rel = on_action.clone();
    let cb_reset = on_action.clone();

    let software_update_card = ui::inset_group(
        Some("Software Update"),
        None,
        vec![
            div()
                .px(theme::s(14.0))
                .py(theme::s(13.0))
                .flex()
                .flex_col()
                .gap(theme::s(10.0))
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
                                .flex()
                                .items_center()
                                .gap(theme::s(12.0))
                                .child(crate::views::sidebar::render_srv_brand_badge(38.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(theme::s(2.0))
                                        .child(
                                            div()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .flex()
                                                .items_center()
                                                .gap(theme::s(8.0))
                                                .child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .whitespace_nowrap()
                                                        .text_size(theme::st(14.0))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(theme::ink_bright())
                                                        .child("SRV Desktop"),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_size(theme::st(11.5))
                                                        .text_color(theme::ink_muted())
                                                        .child(SharedString::from(format!(
                                                            "v{cur_ver} · {target}"
                                                        ))),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(theme::st(11.5))
                                                .text_color(status_color)
                                                .child(SharedString::from(status_text)),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap(theme::s(6.0))
                                .when(is_applied, |row| {
                                    row.child(ui::push_button(
                                        "settings-restart-update-btn",
                                        "Restart to Apply",
                                        ButtonStyle::Prominent,
                                        false,
                                        move |w, cx| {
                                            cb_restart(SettingsAction::RestartForUpdate, w, cx);
                                        },
                                    ))
                                })
                                .when(is_busy, |row| {
                                    row.child(ui::push_button(
                                        "settings-cancel-update-btn",
                                        "Cancel",
                                        ButtonStyle::Secondary,
                                        false,
                                        move |w, cx| {
                                            cb_cancel(SettingsAction::CancelUpdate, w, cx);
                                        },
                                    ))
                                })
                                .when(!is_busy && !is_applied, |row| {
                                    row.child(ui::push_button(
                                        "settings-check-update-btn",
                                        "Check for Updates",
                                        ButtonStyle::Secondary,
                                        false,
                                        move |w, cx| {
                                            cb_check(SettingsAction::CheckForUpdates, w, cx);
                                        },
                                    ))
                                }),
                        ),
                )
                .when_some(dl_frac, |el, frac| {
                    el.child(
                        div()
                            .h(theme::s(4.0))
                            .w_full()
                            .rounded(theme::s(2.0))
                            .bg(ui::recessed_control_bg())
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(frac))
                                    .rounded(theme::s(2.0))
                                    .bg(theme::accent()),
                            ),
                    )
                })
                .into_any_element(),
            ui::toggle_row(
                "Automatic Updates",
                Some("Automatically check and install releases in the background"),
                settings.auto_update,
                false,
                ui_state.anim_seq_for("Automatic Updates"),
                settings.reduced_motion,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(SettingsAction::ToggleAutoUpdate, w, cx)
                },
            ),
        ],
    );

    // Technical mirror, binary path & manual curl command tucked cleanly inside progressive disclosure.
    let advanced_card = ui::disclosure_card(
        "disc-updates-adv",
        "Advanced & Diagnostics",
        "Release source, custom mirror, config file, and manual installer",
        ui_state.updates_advanced_open,
        ui_state.disclosure_anim_seq_for(DisclosureSection::UpdatesAdvanced),
        settings.reduced_motion,
        {
            let cb = on_action.clone();
            move |w, cx| {
                cb(
                    SettingsAction::ToggleDisclosure(DisclosureSection::UpdatesAdvanced),
                    w,
                    cx,
                )
            }
        },
        vec![
            ui::popup_row(
                "popup-update-source",
                "Update Source",
                None,
                label_for_option(UPDATE_SOURCES, &settings.update_source),
                false,
                {
                    let cb = on_action.clone();
                    let cur = settings.update_source.clone();
                    let opts = static_pairs_owned(UPDATE_SOURCES);
                    move |pos, w, cx| {
                        let pick_cb = cb.clone();
                        let menu_opts = make_popup_options(&opts, &cur, move |val, w, cx| {
                            pick_cb(SettingsAction::SetUpdateSource(val), w, cx);
                        });
                        cb(SettingsAction::OpenPopup(pos, menu_opts), w, cx);
                    }
                },
            ),
            div()
                .px(theme::s(14.0))
                .py(theme::s(10.0))
                .flex()
                .flex_col()
                .gap(theme::s(6.0))
                .child(
                    div()
                        .text_size(theme::st(13.0))
                        .text_color(theme::ink_primary())
                        .child("Custom Mirror URL"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::s(8.0))
                        .child(div().flex_1().min_w_0().child(mirror_input.clone()))
                        .child(ui::push_button(
                            "mirror-url-apply",
                            "Save",
                            ButtonStyle::Secondary,
                            false,
                            move |w, cx| {
                                cb_mirror_apply(SettingsAction::ApplyCustomReleaseUrl, w, cx);
                            },
                        )),
                )
                .into_any_element(),
            info_action_row(
                "settings-cfg-path",
                "Configuration File",
                config_display.to_string(),
                "Copy Path",
                move |w, cx| cb_copy_cfg(SettingsAction::CopyConfigPath, w, cx),
            ),
            info_action_row(
                "settings-open-releases",
                "Installed Binary",
                exe_path,
                "Releases",
                move |w, cx| cb_open_rel(SettingsAction::OpenReleasesPage, w, cx),
            ),
            info_action_row(
                "settings-copy-manual-cmd",
                "Manual Update Command",
                manual_cmd.to_string(),
                "Copy",
                move |w, cx| cb_copy_cmd(SettingsAction::CopyManualUpdateCmd, w, cx),
            ),
        ],
    );

    let reset_card = ui::inset_group(
        None,
        None,
        vec![ui::form_row(
            "Reset All Settings",
            Some("Restore appearance, terminal, editor, and notification defaults"),
            false,
            ui::push_button(
                "settings-reset-all-btn",
                "Reset Defaults…",
                ButtonStyle::Destructive,
                false,
                move |w, cx| cb_reset(SettingsAction::ResetDefaults, w, cx),
            ),
        )],
    );

    vec![software_update_card, advanced_card, reset_card]
}

fn info_action_row(
    id: &'static str,
    label: &'static str,
    value: String,
    btn_label: &'static str,
    on_click: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .px(theme::s(14.0))
        .py(theme::s(10.0))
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
                        .text_size(theme::st(13.0))
                        .text_color(theme::ink_primary())
                        .child(label),
                )
                .child(
                    div()
                        .truncate()
                        .font_family(theme::mono_font_family())
                        .text_size(theme::st(11.0))
                        .text_color(theme::ink_muted())
                        .child(SharedString::from(value)),
                ),
        )
        .child(ui::push_button(
            id,
            btn_label,
            ButtonStyle::Secondary,
            false,
            on_click,
        ))
        .into_any_element()
}

fn format_update_status_line(
    update_status: &UpdateStatus,
    cur_ver: &str,
) -> (String, gpui::Rgba, Option<f32>) {
    match update_status {
        UpdateStatus::Idle => (
            if updater::is_running_dev_build() {
                "Local development build".to_string()
            } else {
                "Up to date — checks automatically".to_string()
            },
            theme::ink_muted(),
            None,
        ),
        UpdateStatus::Checking => (
            "Checking for updates…".to_string(),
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
                "Verifying {}…",
                version.as_deref().unwrap_or(asset.as_str())
            ),
            theme::accent_link(),
            Some(1.0),
        ),
        UpdateStatus::UpToDate { latest } => {
            let ver_info = latest
                .as_deref()
                .map(|t| format!(" (v{cur_ver}, latest {t})"))
                .unwrap_or_else(|| format!(" (v{cur_ver})"));
            (
                format!("SRV Desktop is up to date{ver_info}"),
                theme::ready(),
                None,
            )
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
                format!("Updated to {ver}{cli_note} — restart to apply"),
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

/// Iconic macOS System Settings 3-up Appearance Picker: Auto (split Light/Dark) | Light | Dark.
fn render_primary_appearance_picker(
    theme_pref: &str,
    reduced_motion: bool,
    on_action: impl Fn(SettingsAction, &mut Window, &mut gpui::App) + 'static + Clone,
) -> AnyElement {
    let is_auto = theme::is_auto_theme_key(theme_pref);
    let active_concrete = ThemeId::from_key(theme_pref);
    let light_p = theme::palette_for(ThemeId::AppleLight);
    let dark_p = theme::palette_for(ThemeId::AppleGlass);

    let make_tile = |id: &'static str,
                     key: &'static str,
                     label: &'static str,
                     tip: &'static str,
                     selected: bool,
                     preview: AnyElement| {
        let cb = on_action.clone();
        div()
            .id(id)
            .flex_1()
            .min_w_0()
            .rounded(theme::s(10.0))
            .tab_index(0)
            .focus(|s| s.shadow(ui::focus_ring_shadow()))
            .cursor_pointer()
            .active(|s| s.opacity(0.84))
            .tooltip(tooltip::tip(tip, None))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(move |_, w, cx| {
                cx.stop_propagation();
                cb(SettingsAction::SetTheme(key.to_string()), w, cx);
            })
            .flex()
            .flex_col()
            .items_center()
            .gap(theme::s(7.0))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(theme::s(72.0))
                    .rounded(theme::s(10.0))
                    .overflow_hidden()
                    // Constant 2px border prevents 1px interior shift on selection change.
                    .border_2()
                    .border_color(if selected {
                        theme::accent()
                    } else {
                        theme::border_subtle()
                    })
                    .when(!selected, |el| {
                        el.hover(|s| s.border_color(theme::border_widget()))
                    })
                    .child(preview)
                    .when(selected && !reduced_motion, |el| {
                        el.child(crate::motion::render_cursor_glint(
                            0.5,
                            0.0,
                            theme::accent_link(),
                            theme::s(8.0),
                        ))
                    }),
            )
            .child(
                div()
                    .text_size(theme::st(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if selected {
                        theme::ink_bright()
                    } else {
                        theme::ink_secondary()
                    })
                    .child(label),
            )
    };

    let auto_preview = div()
        .size_full()
        .rounded(theme::s(8.0))
        .overflow_hidden()
        .flex()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .rounded_l(theme::s(8.0))
                .bg(rgb(light_p.editor_bg))
                .p(theme::s(6.0))
                .overflow_hidden()
                .flex()
                .flex_col()
                .gap(theme::s(5.0))
                .child(traffic_dots())
                .child(
                    div()
                        .w_full()
                        .h(theme::s(16.0))
                        .rounded(theme::s(4.0))
                        .bg(rgb(light_p.surface))
                        .shadow_sm(),
                )
                .child(
                    div()
                        .w(relative(0.65))
                        .h(theme::s(4.0))
                        .rounded(theme::s(2.0))
                        .bg(rgb(light_p.accent)),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .rounded_r(theme::s(8.0))
                .bg(rgb(dark_p.editor_bg))
                .p(theme::s(6.0))
                .overflow_hidden()
                .flex()
                .flex_col()
                .justify_center()
                .gap(theme::s(5.0))
                .child(
                    div()
                        .w_full()
                        .h(theme::s(16.0))
                        .rounded(theme::s(4.0))
                        .bg(rgb(dark_p.surface)),
                )
                .child(
                    div()
                        .w(relative(0.72))
                        .h(theme::s(4.0))
                        .rounded(theme::s(2.0))
                        .bg(rgb(dark_p.accent)),
                ),
        )
        .into_any_element();

    let single_preview = |p: &theme::ThemePalette| -> AnyElement {
        div()
            .size_full()
            .rounded(theme::s(8.0))
            .overflow_hidden()
            .bg(rgb(p.editor_bg))
            .flex()
            .child(
                div()
                    .w(relative(0.32))
                    .h_full()
                    .rounded_l(theme::s(8.0))
                    .bg(rgb(p.chrome_bg))
                    .p(theme::s(5.0))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .gap(theme::s(4.0))
                    .child(traffic_dots())
                    .child(
                        div()
                            .w(relative(0.85))
                            .h(theme::s(4.0))
                            .rounded(theme::s(2.0))
                            .bg(rgb(p.list_active)),
                    )
                    .child(
                        div()
                            .w(relative(0.65))
                            .h(theme::s(3.0))
                            .rounded(theme::s(1.5))
                            .bg(rgb(p.ink_muted)),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .p(theme::s(6.0))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .gap(theme::s(5.0))
                    .child(
                        div()
                            .w_full()
                            .h(theme::s(16.0))
                            .rounded(theme::s(4.0))
                            .bg(rgb(p.surface))
                            .px(theme::s(5.0))
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(theme::s(4.0))
                            .child(
                                div()
                                    .w(relative(0.55))
                                    .h(theme::s(3.5))
                                    .rounded(theme::s(2.0))
                                    .bg(rgb(p.ink_secondary)),
                            )
                            .child(
                                div()
                                    .w(relative(0.24))
                                    .h(theme::s(6.0))
                                    .rounded(theme::s(3.0))
                                    .bg(rgb(p.accent)),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .gap(theme::s(4.0))
                            .child(
                                div()
                                    .w(relative(0.36))
                                    .h(theme::s(3.0))
                                    .rounded(theme::s(1.5))
                                    .bg(rgb(p.syn_keyword)),
                            )
                            .child(
                                div()
                                    .w(relative(0.48))
                                    .h(theme::s(3.0))
                                    .rounded(theme::s(1.5))
                                    .bg(rgb(p.syn_string)),
                            ),
                    ),
            )
            .into_any_element()
    };

    div()
        .w_full()
        .flex()
        .gap(theme::s(12.0))
        .child(make_tile(
            "theme-card-auto",
            theme::AUTO_THEME_KEY,
            "Auto",
            "Automatically match your system Light or Dark appearance",
            is_auto,
            auto_preview,
        ))
        .child(make_tile(
            "theme-card-apple-light",
            "apple-light",
            "Light",
            "Always use Apple Light appearance",
            !is_auto && active_concrete == ThemeId::AppleLight,
            single_preview(light_p),
        ))
        .child(make_tile(
            "theme-card-apple-glass",
            "apple-glass",
            "Dark",
            "Always use Apple Dark appearance",
            !is_auto && active_concrete == ThemeId::AppleGlass,
            single_preview(dark_p),
        ))
        .into_any_element()
}

fn traffic_dots() -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(theme::s(2.5))
        .child(div().w(theme::s(4.5)).h(theme::s(4.5)).rounded(theme::s(2.5)).bg(rgb(0xFF5F57)))
        .child(div().w(theme::s(4.5)).h(theme::s(4.5)).rounded(theme::s(2.5)).bg(rgb(0xFEBC2E)))
        .child(div().w(theme::s(4.5)).h(theme::s(4.5)).rounded(theme::s(2.5)).bg(rgb(0x28C840)))
}

fn short_theme_label(id: ThemeId) -> &'static str {
    match id {
        ThemeId::AppleGlass => "Apple Dark",
        ThemeId::AppleLight => "Apple Light",
        ThemeId::AnodizedObsidian => "Anodized Obsidian",
        ThemeId::SwissCeramic => "Swiss Ceramic",
        ThemeId::WarmObsidian => "Warm Obsidian",
        ThemeId::DarkModern => "Dark Modern",
        ThemeId::DeusEx => "Deus Ex",
        ThemeId::FalloutNewVegas => "Fallout",
        ThemeId::KatanaZero => "Katana ZERO",
        ThemeId::BlackMesa => "Black Mesa",
    }
}

fn render_custom_theme_grid(
    theme_pref: &str,
    reduced_motion: bool,
    on_action: impl Fn(SettingsAction, &mut Window, &mut gpui::App) + 'static + Clone,
) -> AnyElement {
    const CUSTOM_ROWS: &[&[ThemeId]] = &[
        &[ThemeId::AnodizedObsidian, ThemeId::SwissCeramic],
        &[ThemeId::WarmObsidian, ThemeId::DarkModern, ThemeId::DeusEx],
        &[
            ThemeId::FalloutNewVegas,
            ThemeId::KatanaZero,
            ThemeId::BlackMesa,
        ],
    ];
    let is_auto = theme::is_auto_theme_key(theme_pref);
    let active = ThemeId::from_key(theme_pref);

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(theme::s(8.0))
        .children(CUSTOM_ROWS.iter().map(|group| {
            div()
                .w_full()
                .flex()
                .gap(theme::s(8.0))
                .children(group.iter().map(|&tid| {
                    let meta = tid.meta();
                    let is_sel = !is_auto && meta.id == active;
                    let p = theme::palette_for(meta.id);
                    let cb = on_action.clone();
                    let key = meta.key.to_string();

                    div()
                        .id(SharedString::from(format!("theme-card-{}", meta.key)))
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .h(theme::s(52.0))
                        .rounded(theme::s(8.0))
                        .overflow_hidden()
                        .bg(rgb(p.editor_bg))
                        // Constant 2px border prevents 1px interior jump when switching themes.
                        .border_2()
                        .border_color(if is_sel {
                            theme::accent()
                        } else {
                            theme::border_subtle()
                        })
                        .when(!is_sel, |el| {
                            el.hover(|s| s.border_color(theme::border_widget()))
                        })
                        .tab_index(0)
                        .focus(|s| s.shadow(ui::focus_ring_shadow()))
                        .active(|s| s.opacity(0.84))
                        .tooltip(tooltip::tip(
                            format!("{} — {}", meta.name, meta.subtitle),
                            None,
                        ))
                        .cursor_pointer()
                        .flex()
                        .flex_col()
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .on_click(move |_, w, cx| {
                            cx.stop_propagation();
                            cb(SettingsAction::SetTheme(key.clone()), w, cx);
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .px(theme::s(8.0))
                                .flex()
                                .items_center()
                                .gap(theme::s(5.0))
                                .child(
                                    div()
                                        .w(theme::s(18.0))
                                        .h(theme::s(3.5))
                                        .rounded(theme::s(2.0))
                                        .bg(rgb(p.accent)),
                                )
                                .child(
                                    div()
                                        .w(theme::s(22.0))
                                        .h(theme::s(3.0))
                                        .rounded(theme::s(1.5))
                                        .bg(rgb(p.syn_keyword)),
                                )
                                .child(
                                    div()
                                        .w(theme::s(26.0))
                                        .h(theme::s(3.0))
                                        .rounded(theme::s(1.5))
                                        .bg(rgb(p.syn_string)),
                                ),
                        )
                        .child(
                            div()
                                .h(theme::s(22.0))
                                .px(theme::s(8.0))
                                .rounded_b(theme::s(6.0))
                                .bg(rgb(p.chrome_bg))
                                .overflow_hidden()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(theme::s(4.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(theme::st(11.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(p.ink_bright))
                                        .child(short_theme_label(tid)),
                                )
                                .when(is_sel, |el| {
                                    el.child(
                                        div()
                                            .flex_shrink_0()
                                            .flex()
                                            .items_center()
                                            .child(icons::icon(icons::CHECK, 10.0, rgb(p.accent_link))),
                                    )
                                }),
                        )
                        .when(is_sel && !reduced_motion, |el| {
                            el.child(crate::motion::render_cursor_glint(
                                0.5,
                                0.0,
                                theme::accent_link(),
                                theme::s(8.0),
                            ))
                        })
                }))
        }))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_state_disclosure_and_tab_switch_clear_stale_toggle_animations() {
        let mut st = SettingsUiState::default();
        st.note_toggle("Direct Fast-Path (QUIC)");
        assert!(st.anim_seq_for("Direct Fast-Path (QUIC)").is_some());

        // Expanding a disclosure clears any previous toggle animation and arms only disclosure reveal.
        st.toggle_disclosure(DisclosureSection::TransfersAdvanced);
        assert!(st.transfers_advanced_open);
        assert!(st.anim_seq_for("Direct Fast-Path (QUIC)").is_none());
        assert!(st.disclosure_anim_seq_for(DisclosureSection::TransfersAdvanced).is_some());

        // Collapsing disarms the disclosure reveal; switching tabs clears all transient animations.
        st.toggle_disclosure(DisclosureSection::TransfersAdvanced);
        assert!(!st.transfers_advanced_open);
        assert!(st.disclosure_anim_seq_for(DisclosureSection::TransfersAdvanced).is_none());

        st.note_toggle("Reduced Motion");
        st.toggle_disclosure(DisclosureSection::TypographyAdvanced);
        st.clear_transient_anims();
        assert!(st.anim_seq_for("Reduced Motion").is_none());
        assert!(st.disclosure_anim_seq_for(DisclosureSection::TypographyAdvanced).is_none());
    }
}
