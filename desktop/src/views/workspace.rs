use gpui::{
    div, prelude::*, px, relative, size, Animation, AnimationExt, AnyElement, AnyWindowHandle, App,
    Bounds, Context, CursorStyle, DragMoveEvent, Entity, FocusHandle, Focusable, KeyDownEvent,
    MouseButton, Pixels, Point, SharedString, Subscription, TitlebarOptions, Window, WindowBounds,
    WindowHandle, WindowOptions,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::runtime::Runtime;
use tokio::sync::mpsc;

use crate::client::{
    self, CatalogResponse, CreateGrantReq, CreateSessionReq, GrantView, NodeClient, NodeEvent,
    OnboardOutput, PatchGrantReq, SessionInfo, SystemStats,
};
use crate::config::{self, Config, Server};
use crate::icons;
use crate::notifications::{self, NotificationKind, SessionNotification, SessionNotifier};
use crate::settings::{self, DesktopSettings};
use crate::terminal::{
    clipboard,
    emulator::{normalize_hotkey, TerminalLinkKind},
};
use crate::theme;
use crate::transfer::engine::{
    self as transfer_engine, TransferDir, TransferItem, TransferState, TransferUpdate,
};
use crate::updater::{self, UpdateSourcePref, UpdateStatus};
use crate::views::access::{
    self, AccessAction, AccessModalAction, AccessModalState,
};
use crate::views::arcade_view::ArcadeView;
use crate::views::context_menu::{self, ContextEntry, ContextMenuState};
use crate::views::drag::{
    DragBlock, DragGhost, DragSidebar, DragSplitter, DragTab, EmptyDrag,
};
use crate::views::editor_pane::{self, EditorPane};
use crate::views::file_tree::{self, FileTreeState, VisibleTreeRow};
use crate::views::notification_overlay::{self, NotificationOverlay, ToastCardData, ToastTone};
use crate::views::onboard::{self, OnboardState, OnboardTab};
use crate::views::palette::{self, PaletteAction, PaletteItem, PaletteState};
use crate::views::settings_view::{self, SettingsAction, SettingsTab};
use crate::views::sidebar::{self, SidebarAction, SidebarProps, SidebarSection};
use crate::views::terminal_pane::TerminalPane;
use crate::views::text_input::TextInput;
use crate::views::tooltip;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Terminal,
    Access,
    Settings,
    Arcade,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GroupRole {
    Code,
    Agent,
}

impl GroupRole {
    fn label(self) -> &'static str {
        match self {
            Self::Code => "CODE",
            Self::Agent => "AGENT",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Code => icons::FILE_CODE,
            Self::Agent => icons::TERMINAL,
        }
    }
}

struct PaneGroup {
    role: GroupRole,
    tabs: Vec<OpenTab>,
    active_idx: Option<usize>,
}

impl PaneGroup {
    fn new(role: GroupRole) -> Self {
        Self {
            role,
            tabs: Vec::new(),
            active_idx: None,
        }
    }

    fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    fn active_tab(&self) -> Option<&OpenTab> {
        self.active_idx.and_then(|i| self.tabs.get(i))
    }
}

fn adjust_active_on_close(active: &mut Option<usize>, closed_idx: usize, new_len: usize) {
    if let Some(cur) = *active {
        if cur == closed_idx {
            *active = if new_len == 0 {
                None
            } else {
                Some(closed_idx.min(new_len - 1))
            };
        } else if cur > closed_idx {
            *active = Some(cur - 1);
        }
    }
}

fn visible_tab_slots(lengths: [usize; 2], split_open: bool, single_slot: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let slots: &[usize] = if split_open {
        &[0, 1]
    } else if single_slot < 2 {
        &[single_slot]
    } else {
        &[0]
    };
    for &slot in slots {
        for idx in 0..lengths[slot] {
            out.push((slot, idx));
        }
    }
    out
}

fn step_tab_slot(
    lengths: [usize; 2],
    split_open: bool,
    single_slot: usize,
    cur_group: usize,
    cur_idx: Option<usize>,
    delta: isize,
) -> Option<(usize, usize)> {
    let all = visible_tab_slots(lengths, split_open, single_slot);
    if all.is_empty() {
        return None;
    }
    let pos = cur_idx
        .and_then(|ci| all.iter().position(|&(s, i)| s == cur_group && i == ci))
        .unwrap_or(0);
    let next = (pos as isize + delta).rem_euclid(all.len() as isize) as usize;
    Some(all[next])
}

fn nth_tab_slot(
    lengths: [usize; 2],
    split_open: bool,
    single_slot: usize,
    target_idx: usize,
) -> Option<(usize, usize)> {
    let all = visible_tab_slots(lengths, split_open, single_slot);
    if all.is_empty() {
        return None;
    }
    if target_idx == 8 {
        Some(all[8.min(all.len() - 1)])
    } else {
        all.get(target_idx).copied()
    }
}

fn move_tab_generic<T>(
    groups: &mut [(Vec<T>, Option<usize>); 2],
    from_g: usize,
    from_idx: usize,
    to_g: usize,
    to_idx: Option<usize>,
) -> bool {
    if from_g >= 2 || to_g >= 2 || from_idx >= groups[from_g].0.len() {
        return false;
    }
    if from_g == to_g {
        let len = groups[from_g].0.len();
        let mut target = to_idx.unwrap_or(len.saturating_sub(1)).min(len.saturating_sub(1));
        if target == from_idx {
            return false;
        }
        let item = groups[from_g].0.remove(from_idx);
        if target > groups[from_g].0.len() {
            target = groups[from_g].0.len();
        }
        groups[from_g].0.insert(target, item);
        groups[from_g].1 = Some(target);
        true
    } else {
        let item = groups[from_g].0.remove(from_idx);
        let from_len = groups[from_g].0.len();
        adjust_active_on_close(&mut groups[from_g].1, from_idx, from_len);
        let insert_at = to_idx
            .map(|i| i.min(groups[to_g].0.len()))
            .unwrap_or(groups[to_g].0.len());
        groups[to_g].0.insert(insert_at, item);
        groups[to_g].1 = Some(insert_at);
        true
    }
}

fn reorder_keys(order: &mut Vec<String>, from_key: &str, to_key: &str) -> bool {
    if from_key == to_key {
        return false;
    }
    let Some(from_i) = order.iter().position(|k| k == from_key) else {
        return false;
    };
    let Some(to_i) = order.iter().position(|k| k == to_key) else {
        return false;
    };
    let item = order.remove(from_i);
    order.insert(to_i, item);
    true
}

enum TabKind {
    Terminal {
        session_id: String,
        pane: Entity<TerminalPane>,
        visible: Arc<AtomicBool>,
        fallback_title: String,
    },
    Editor {
        path: String,
        pane: Entity<EditorPane>,
        tab_flags: Arc<AtomicU8>,
    },
}

struct OpenTab {
    server_host: String,
    kind: TabKind,
}

impl OpenTab {
    fn session_id(&self) -> Option<&str> {
        match &self.kind {
            TabKind::Terminal { session_id, .. } => Some(session_id.as_str()),
            TabKind::Editor { .. } => None,
        }
    }

    fn editor_path(&self) -> Option<&str> {
        match &self.kind {
            TabKind::Editor { path, .. } => Some(path.as_str()),
            TabKind::Terminal { .. } => None,
        }
    }

    fn terminal_pane(&self) -> Option<Entity<TerminalPane>> {
        match &self.kind {
            TabKind::Terminal { pane, .. } => Some(pane.clone()),
            TabKind::Editor { .. } => None,
        }
    }

    fn editor_pane(&self) -> Option<Entity<EditorPane>> {
        match &self.kind {
            TabKind::Editor { pane, .. } => Some(pane.clone()),
            TabKind::Terminal { .. } => None,
        }
    }

    fn focus(&self, window: &mut Window, cx: &App) {
        match &self.kind {
            TabKind::Terminal { pane, .. } => pane.read(cx).focus_handle.focus(window),
            TabKind::Editor { pane, .. } => pane.read(cx).focus_handle.focus(window),
        }
    }

    fn is_focused(&self, window: &Window, cx: &App) -> bool {
        match &self.kind {
            TabKind::Terminal { pane, .. } => pane.read(cx).focus_handle.contains_focused(window, cx),
            TabKind::Editor { pane, .. } => pane.read(cx).focus_handle.contains_focused(window, cx),
        }
    }

    fn apply_settings(&self, s: &DesktopSettings, theme_changed: bool, cx: &mut App) {
        match &self.kind {
            TabKind::Terminal { pane, .. } => pane.update(cx, |p, cx| {
                p.apply_settings(s, theme_changed, cx);
            }),
            TabKind::Editor { pane, .. } => pane.update(cx, |p, cx| {
                p.apply_settings(s, theme_changed, cx);
            }),
        }
    }

    fn into_pane_element(&self) -> AnyElement {
        match &self.kind {
            TabKind::Terminal { pane, .. } => pane.clone().into_any_element(),
            TabKind::Editor { pane, .. } => pane.clone().into_any_element(),
        }
    }
}

struct NewSessionModal {
    open: bool,
    selected_agent: String,
    dir_input: Entity<TextInput>,
    name_input: Entity<TextInput>,
    creating: bool,
    error: Option<String>,
}

struct RenameModal {
    open: bool,
    server_host: String,
    session_id: String,
    input: Entity<TextInput>,
}

#[derive(Debug, Clone)]
enum FilePromptKind {
    NewFile { dir: String },
    NewFolder { dir: String },
    Rename { old_path: String },
}

struct FilePromptModal {
    open: bool,
    server_host: String,
    kind: FilePromptKind,
    input: Entity<TextInput>,
    submitting: bool,
    error: Option<String>,
}

const SHORTCUTS_PALETTE_SENTINEL: &str = "\0shortcuts";

#[derive(Clone)]
enum ConfirmAction {
    CloseTab { group_idx: usize, tab_idx: usize },
    CloseOtherTabs { group_idx: usize, keep_idx: usize },
    CloseAllTabs { group_idx: usize },
    DeleteFile { server_host: String, path: String, is_dir: bool },
    KillSession { server_host: String, session_id: String },
    AccessKick { host: String, id: String },
    AccessRotate { host: String, id: String },
    AccessDelete { host: String, id: String },
    RemoveServer { host: String },
    ResetSettings,
    RestartForUpdate,
}

#[derive(Clone)]
struct ConfirmModal {
    title: String,
    detail: String,
    confirm_label: &'static str,
    secondary_label: Option<&'static str>,
    danger: bool,
    action: ConfirmAction,
}

pub struct Workspace {
    config: Config,
    config_path: PathBuf,
    rt: Arc<Runtime>,
    clients: HashMap<String, NodeClient>,
    event_stops: HashMap<String, mpsc::UnboundedSender<()>>,
    active_server: String,
    online_map: HashMap<String, bool>,
    catalog_by_server: HashMap<String, CatalogResponse>,
    sessions_by_server: HashMap<String, Vec<SessionInfo>>,
    grants_by_server: HashMap<String, Vec<GrantView>>,
    stats_by_server: HashMap<String, SystemStats>,
    session_notifier: SessionNotifier,

    view_mode: ViewMode,
    sidebar_open: bool,
    servers_expanded: bool,
    personal_expanded: bool,
    team_expanded: bool,
    files_expanded: bool,
    groups: [PaneGroup; 2],
    active_group: usize,
    split_open: bool,
    settings: DesktopSettings,
    settings_path: PathBuf,
    settings_tab: SettingsTab,
    settings_tab_anim_seq: u64,
    settings_tab_dir: i8,
    settings_download_input: Entity<TextInput>,
    settings_mirror_input: Entity<TextInput>,
    transfers: Vec<TransferItem>,
    next_transfer_id: u64,
    transfer_tx: mpsc::UnboundedSender<TransferUpdate>,
    transfers_open: bool,
    transfers_anim_seq: u64,
    pending_open_transfers: HashSet<u64>,
    update_status: UpdateStatus,
    update_cancel: Option<Arc<AtomicBool>>,
    update_auto_restart: bool,
    update_restart_countdown: Option<u8>,
    update_restart_seq: u64,

    composer_open: bool,
    composer_input: Entity<TextInput>,

    file_tree: FileTreeState,
    path_editing: bool,
    path_input: Entity<TextInput>,
    file_prompt_modal: FilePromptModal,
    context_menu: ContextMenuState,
    context_menu_window: Option<AnyWindowHandle>,
    palette: PaletteState,
    onboard: OnboardState,

    view_anim_seq: u64,
    sidebar_anim_seq: u64,
    composer_anim_seq: u64,
    tab_anim_seqs: [u64; 2],
    closing_sessions: HashMap<(String, String), std::time::Instant>,
    auto_opened_servers: HashSet<String>,
    probed_agents: HashMap<String, HashSet<String>>,
    probing_servers: HashSet<String>,
    dir_watch_stop: Option<mpsc::UnboundedSender<()>>,
    dir_watch_key: Option<(String, String)>,
    agent_follow_tab: Option<(String, String)>,

    access_server: String,
    access_modal: AccessModalState,
    invite_modal: Option<GrantView>,
    qr_copied_key: Option<String>,
    access_toast: Option<String>,
    main_window: AnyWindowHandle,
    code_window: Option<WindowHandle<CodeWindow>>,
    code_window_opening: bool,
    overlay_window: Option<WindowHandle<NotificationOverlay>>,
    toasts: Vec<ToastCardData>,
    toast_seq: u64,
    external_update_prompted: Option<String>,
    server_hover: theme::HoverCrossfade<String>,
    session_hover: theme::HoverCrossfade<String>,
    file_hover: theme::HoverCrossfade<String>,
    tab_hover: theme::HoverCrossfade<(usize, usize)>,
    settings_tab_hover: theme::HoverCrossfade<SettingsTab>,

    new_session_modal: NewSessionModal,
    rename_modal: RenameModal,
    confirm_modal: Option<ConfirmModal>,
    confirm_modal_window: Option<AnyWindowHandle>,
    shortcuts_modal: bool,
    arcade_view: Option<Entity<ArcadeView>>,
    root_focus: FocusHandle,
}

impl Workspace {
    pub fn new(rt: Arc<Runtime>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let config_path = config::default_path();
        let cfg = config::load_or_empty(&config_path).unwrap_or_default();
        let active_server = cfg
            .node_servers()
            .first()
            .map(|s| s.host.clone())
            .or_else(|| cfg.servers.first().map(|s| s.host.clone()))
            .unwrap_or_default();
        let access_server = active_server.clone();

        let ws_comp = cx.entity().clone();
        let ws_comp_esc = cx.entity().clone();
        let ws_comp_img = cx.entity().clone();
        let composer_input = cx.new(|cx| {
            TextInput::new(
                "Multi-line prompt (Enter to send, Shift+Enter for newline, Esc to close)...",
                cx,
            )
            .with_multiline(true)
            .on_submit(move |_, w, cx| {
                ws_comp.update(cx, |ws, cx| ws.send_composer(w, cx));
            })
            .on_escape(move |w, cx| {
                ws_comp_esc.update(cx, |ws, cx| {
                    ws.composer_open = false;
                    ws.restore_focus(w, cx);
                    cx.notify();
                });
            })
            .on_paste_image(move |w, cx| {
                let ws_i = ws_comp_img.clone();
                w.defer(cx, move |_, cx| {
                    ws_i.update(cx, |ws, cx| {
                        if let Some(pane) = ws.active_pane() {
                            pane.update(cx, |p, cx| p.paste_from_clipboard(cx));
                        } else {
                            ws.show_toast("Open a terminal session to paste screenshots", true, cx);
                        }
                    });
                });
            })
        });

        let ws_ns_dir_sub = cx.entity().clone();
        let ws_ns_dir_esc = cx.entity().clone();
        let ws_ns_name_sub = cx.entity().clone();
        let ws_ns_name_esc = cx.entity().clone();
        let new_session_modal = NewSessionModal {
            open: false,
            selected_agent: "claude".into(),
            dir_input: cx.new(|cx| {
                TextInput::new("~ or /path/to/project", cx)
                    .with_monospace(true)
                    .on_submit(move |_, w, cx| {
                        ws_ns_dir_sub.update(cx, |ws, cx| ws.submit_new_session(w, cx));
                    })
                    .on_escape(move |w, cx| {
                        ws_ns_dir_esc.update(cx, |ws, cx| {
                            ws.new_session_modal.open = false;
                            ws.restore_focus(w, cx);
                            cx.notify();
                        });
                    })
            }),
            name_input: cx.new(|cx| {
                TextInput::new("Custom session name (optional)", cx)
                    .on_submit(move |_, w, cx| {
                        ws_ns_name_sub.update(cx, |ws, cx| ws.submit_new_session(w, cx));
                    })
                    .on_escape(move |w, cx| {
                        ws_ns_name_esc.update(cx, |ws, cx| {
                            ws.new_session_modal.open = false;
                            ws.restore_focus(w, cx);
                            cx.notify();
                        });
                    })
            }),
            creating: false,
            error: None,
        };

        let ws_ren = cx.entity().clone();
        let ws_ren_esc = cx.entity().clone();
        let rename_modal = RenameModal {
            open: false,
            server_host: String::new(),
            session_id: String::new(),
            input: cx.new(|cx| {
                TextInput::new("Session name...", cx)
                    .on_submit(move |_, _, cx| {
                        ws_ren.update(cx, |ws, cx| ws.submit_rename(cx));
                    })
                    .on_escape(move |w, cx| {
                        ws_ren_esc.update(cx, |ws, cx| {
                            ws.rename_modal.open = false;
                            ws.restore_focus(w, cx);
                            cx.notify();
                        });
                    })
            }),
        };

        let ws_path_sub = cx.entity().clone();
        let ws_path_esc = cx.entity().clone();
        let path_input = cx.new(|cx| {
            TextInput::new("/path/on/server", cx)
                .with_monospace(true)
                .on_submit(move |_, w, cx| {
                    ws_path_sub.update(cx, |ws, cx| {
                        ws.handle_sidebar_action(SidebarAction::SubmitPathEdit, w, cx);
                    });
                })
                .on_escape(move |w, cx| {
                    ws_path_esc.update(cx, |ws, cx| {
                        ws.handle_sidebar_action(SidebarAction::CancelPathEdit, w, cx);
                    });
                })
        });

        let ws_fp_sub = cx.entity().clone();
        let ws_fp_esc = cx.entity().clone();
        let file_prompt_modal = FilePromptModal {
            open: false,
            server_host: String::new(),
            kind: FilePromptKind::NewFile { dir: "~".into() },
            input: cx.new(|cx| {
                TextInput::new("Name...", cx)
                    .with_monospace(true)
                    .on_submit(move |_, w, cx| {
                        ws_fp_sub.update(cx, |ws, cx| ws.submit_file_prompt(w, cx));
                    })
                    .on_escape(move |w, cx| {
                        ws_fp_esc.update(cx, |ws, cx| {
                            ws.file_prompt_modal.open = false;
                            ws.restore_focus(w, cx);
                            cx.notify();
                        });
                    })
            }),
            submitting: false,
            error: None,
        };

        let mut palette = PaletteState::new(cx);
        {
            let ws_pal_chg = cx.entity().clone();
            let ws_pal_sub = cx.entity().clone();
            let ws_pal_esc = cx.entity().clone();
            palette.input = cx.new(|cx| {
                TextInput::new("Search servers, sessions, and commands...", cx)
                    .on_change(move |_, _, cx| {
                        ws_pal_chg.update(cx, |w, cx| {
                            w.palette_query_changed(cx);
                        });
                    })
                    .on_submit(move |_, w, cx| {
                        ws_pal_sub.update(cx, |ws, cx| {
                            ws.submit_palette(w, cx);
                        });
                    })
                    .on_escape(move |w, cx| {
                        ws_pal_esc.update(cx, |ws, cx| {
                            ws.palette.open = false;
                            ws.restore_focus(w, cx);
                            cx.notify();
                        });
                    })
            });
        }
        let onboard = OnboardState::new(cx);
        let access_modal = AccessModalState::new(cx);
        let root_focus = cx.focus_handle();
        let settings_path = settings::default_path();
        let desktop_settings = settings::load_or_default(&settings_path);
        theme::apply_settings(&desktop_settings);

        let ws_dl_sub = cx.entity().clone();
        let ws_dl_esc = cx.entity().clone();
        let initial_dl = desktop_settings.download_dir.clone();
        let settings_download_input = cx.new(|cx| {
            let mut ti = TextInput::new("~/Downloads", cx)
                .with_monospace(true)
                .on_submit(move |_, w, cx| {
                    ws_dl_sub.update(cx, |ws, cx| {
                        ws.handle_settings_action(SettingsAction::ApplyDownloadDir, w, cx);
                    });
                })
                .on_escape(move |w, cx| {
                    ws_dl_esc.update(cx, |ws, cx| {
                        ws.root_focus.focus(w);
                        cx.notify();
                    });
                });
            ti.set_value(initial_dl, cx);
            ti
        });

        let ws_mir_sub = cx.entity().clone();
        let ws_mir_esc = cx.entity().clone();
        let initial_mir = desktop_settings.custom_release_url.clone();
        let settings_mirror_input = cx.new(|cx| {
            let mut ti = TextInput::new("https://mirror.example.com", cx)
                .with_monospace(true)
                .on_submit(move |_, w, cx| {
                    ws_mir_sub.update(cx, |ws, cx| {
                        ws.handle_settings_action(SettingsAction::ApplyCustomReleaseUrl, w, cx);
                    });
                })
                .on_escape(move |w, cx| {
                    ws_mir_esc.update(cx, |ws, cx| {
                        ws.root_focus.focus(w);
                        cx.notify();
                    });
                });
            ti.set_value(initial_mir, cx);
            ti
        });
        let (transfer_tx, mut transfer_rx) = mpsc::unbounded_channel::<TransferUpdate>();
        let groups = if desktop_settings.swap_blocks {
            [PaneGroup::new(GroupRole::Agent), PaneGroup::new(GroupRole::Code)]
        } else {
            [PaneGroup::new(GroupRole::Code), PaneGroup::new(GroupRole::Agent)]
        };
        let initial_agent_slot = if desktop_settings.swap_blocks { 0 } else { 1 };

        let mut ws = Self {
            config: cfg,
            config_path,
            rt,
            clients: HashMap::new(),
            event_stops: HashMap::new(),
            active_server,
            online_map: HashMap::new(),
            catalog_by_server: HashMap::new(),
            sessions_by_server: HashMap::new(),
            grants_by_server: HashMap::new(),
            stats_by_server: HashMap::new(),
            session_notifier: SessionNotifier::new(),
            view_mode: ViewMode::Terminal,
            sidebar_open: true,
            servers_expanded: true,
            personal_expanded: true,
            team_expanded: true,
            files_expanded: true,
            groups,
            active_group: initial_agent_slot,
            split_open: false,
            settings: desktop_settings,
            settings_path,
            settings_tab: SettingsTab::All,
            settings_tab_anim_seq: 0,
            settings_tab_dir: 1,
            settings_download_input,
            settings_mirror_input,
            transfers: Vec::new(),
            next_transfer_id: 1,
            transfer_tx,
            transfers_open: false,
            transfers_anim_seq: 0,
            pending_open_transfers: HashSet::new(),
            update_status: UpdateStatus::Idle,
            update_cancel: None,
            update_auto_restart: false,
            update_restart_countdown: None,
            update_restart_seq: 0,
            composer_open: false,
            composer_input,
            file_tree: FileTreeState::default(),
            path_editing: false,
            path_input,
            file_prompt_modal,
            context_menu: ContextMenuState::default(),
            context_menu_window: None,
            palette,
            onboard,
            view_anim_seq: 0,
            sidebar_anim_seq: 0,
            composer_anim_seq: 0,
            tab_anim_seqs: [0, 0],
            closing_sessions: HashMap::new(),
            auto_opened_servers: HashSet::new(),
            probed_agents: HashMap::new(),
            probing_servers: HashSet::new(),
            dir_watch_stop: None,
            dir_watch_key: None,
            agent_follow_tab: None,
            access_server,
            access_modal,
            invite_modal: None,
            qr_copied_key: None,
            access_toast: None,
            main_window: window.window_handle(),
            code_window: None,
            code_window_opening: false,
            overlay_window: None,
            toasts: Vec::new(),
            toast_seq: 0,
            external_update_prompted: None,
            server_hover: theme::HoverCrossfade::default(),
            session_hover: theme::HoverCrossfade::default(),
            file_hover: theme::HoverCrossfade::default(),
            tab_hover: theme::HoverCrossfade::default(),
            settings_tab_hover: theme::HoverCrossfade::default(),
            new_session_modal,
            rename_modal,
            confirm_modal: None,
            confirm_modal_window: None,
            shortcuts_modal: false,
            arcade_view: None,
            root_focus,
        };

        cx.spawn(async move |this, cx| {
            while let Some(upd) = transfer_rx.recv().await {
                let alive = this.update(cx, |ws, cx| {
                    let mut finished_upload_dir: Option<String> = None;
                    let mut open_when_ready: Option<(String, PathBuf)> = None;
                    let mut open_failed: Option<(String, String)> = None;
                    if let Some(item) = ws.transfers.iter_mut().find(|t| t.id == upd.id) {
                        if matches!(
                            item.state,
                            TransferState::Done | TransferState::Failed | TransferState::Cancelled
                        ) && upd.state == TransferState::Running
                        {
                            return;
                        }
                        if let Some(tr) = upd.transport {
                            item.transport = tr;
                        }
                        item.bytes_done = upd.bytes_done;
                        item.bytes_total = upd.bytes_total;
                        item.speed_bps = upd.speed_bps;
                        if item.state != TransferState::Done && upd.state == TransferState::Done {
                            if item.direction == TransferDir::Upload {
                                let parent = item
                                    .remote_path
                                    .rsplit_once('/')
                                    .map(|(p, _)| if p.is_empty() { "/" } else { p })
                                    .unwrap_or("~")
                                    .to_string();
                                finished_upload_dir = Some(parent);
                            } else if ws.pending_open_transfers.remove(&upd.id) {
                                open_when_ready = Some((item.name.clone(), item.local_path.clone()));
                            }
                        } else if matches!(
                            upd.state,
                            TransferState::Failed | TransferState::Cancelled
                        ) && ws.pending_open_transfers.remove(&upd.id)
                        {
                            open_failed = Some((
                                item.name.clone(),
                                upd.error.clone().unwrap_or_else(|| "cancelled".into()),
                            ));
                        }
                        item.state = upd.state;
                        item.error = upd.error;
                    }
                    if let Some(up_dir) = finished_upload_dir {
                        let host = ws
                            .active_session_info(cx)
                            .map(|(h, _, _)| h)
                            .unwrap_or_else(|| ws.active_server.clone());
                        if up_dir == ws.file_tree.root_path {
                            ws.load_tree_root(&host, &up_dir, cx);
                        } else {
                            ws.load_tree_dir(&host, &up_dir, cx);
                        }
                    }
                    if let Some((fname, local_path)) = open_when_ready {
                        match updater::open_local_path(&local_path) {
                            Ok(()) => ws.show_toast(format!("Opened {fname} on PC"), false, cx),
                            Err(e) => ws.show_toast(format!("Failed to open {fname}: {e}"), true, cx),
                        }
                    } else if let Some((fname, err)) = open_failed {
                        ws.show_toast(format!("Cannot open {fname}: {err}"), true, cx);
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();

        ws.connect_all_nodes(cx);
        ws.start_stats_loop(cx);
        ws.start_notification_loop(cx);
        ws.start_auto_update_loop(cx);
        if ws.settings.show_files_in_explorer && !ws.active_server.is_empty() {
            let host = ws.active_server.clone();
            let dir = ws
                .config
                .server_by_host(&host)
                .map(|s| s.default_dir())
                .unwrap_or_else(|| "~".into());
            ws.load_tree_root(&host, &dir, cx);
        }
        let ws_close = cx.entity().downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            let code_win = ws_close.upgrade().and_then(|ent| {
                ent.update(cx, |ws, _| ws.code_window.take())
            });
            if let Some(handle) = code_win {
                let _ = handle.update(cx, |_, w, _| w.remove_window());
            }
            true
        });
        ws.root_focus.focus(window);
        ws
    }

    fn connect_all_nodes(&mut self, cx: &mut Context<Self>) {
        for (_, stop_tx) in self.event_stops.drain() {
            let _ = stop_tx.send(());
        }
        self.clients.clear();

        let servers = self.config.servers.clone();
        for srv in servers {
            if !srv.is_node() {
                continue;
            }
            let Ok(client) = NodeClient::new(&srv) else {
                continue;
            };
            let host = srv.host.clone();
            self.clients.insert(host.clone(), client.clone());

            // Fetch initial catalog & system stats.
            let cat_client = client.clone();
            let cat_host = host.clone();
            let (cat_tx, cat_rx) = tokio::sync::oneshot::channel();
            self.rt.spawn(async move {
                let cat = cat_client.catalog().await.ok();
                let stats = cat_client.system_stats().await.ok();
                let _ = cat_tx.send((cat, stats));
            });
            cx.spawn(async move |this, cx| {
                if let Ok((cat, stats)) = cat_rx.await {
                    let _ = this.update(cx, |ws, cx| {
                        if let Some(c) = cat {
                            ws.catalog_by_server.insert(cat_host.clone(), c);
                            ws.probe_agents_if_needed(&cat_host, cx);
                        }
                        if let Some(st) = stats {
                            ws.stats_by_server.insert(cat_host.clone(), st);
                        }
                        cx.notify();
                    });
                }
            })
            .detach();

            // Subscribe to live `/api/events` WebSocket stream.
            let (stop_tx, mut ev_rx) = client.spawn_events_stream(self.rt.handle());
            self.event_stops.insert(host.clone(), stop_tx);
            let ev_host = host.clone();
            cx.spawn(async move |this, cx| {
                while let Some(ev) = ev_rx.recv().await {
                    let alive = this.update(cx, |ws, cx| {
                        match ev {
                            NodeEvent::Connected => {
                                ws.online_map.insert(ev_host.clone(), true);
                            }
                            NodeEvent::Disconnected(_) => {
                                ws.online_map.insert(ev_host.clone(), false);
                            }
                            NodeEvent::Sessions(list) => {
                                let was_online = ws.online_map.insert(ev_host.clone(), true);

                                // Retire closing markers once the server confirms the session is gone
                                // (or after 10s so a failed close never hides a live remote session forever).
                                let live_ids: HashSet<String> =
                                    list.iter().map(|s| s.id.clone()).collect();
                                let now_close = std::time::Instant::now();
                                ws.closing_sessions.retain(|(h, sid), ts| {
                                    h != &ev_host
                                        || (live_ids.contains(sid)
                                            && now_close.duration_since(*ts)
                                                < Duration::from_secs(10))
                                });

                                let list: Vec<SessionInfo> = list
                                    .into_iter()
                                    .filter(|s| {
                                        !ws.closing_sessions
                                            .contains_key(&(ev_host.clone(), s.id.clone()))
                                    })
                                    .collect();

                                // Detect question/approval, exit, and work activity across all sessions.
                                let notif_events = ws.session_notifier.update(
                                    &ev_host,
                                    &list,
                                    std::time::Instant::now(),
                                );
                                for nev in notif_events {
                                    ws.emit_session_notification(&nev, cx);
                                }

                                // Update metadata in open panes and remove tabs whose session closed on server.
                                let mut vanished: Vec<String> = Vec::new();
                                for group in &ws.groups {
                                    for tab in &group.tabs {
                                        if tab.server_host == ev_host {
                                            if let (Some(sid), Some(pane)) =
                                                (tab.session_id(), tab.terminal_pane())
                                            {
                                                if let Some(updated) =
                                                    list.iter().find(|s| s.id == sid)
                                                {
                                                    let u = updated.clone();
                                                    pane.update(cx, |p, cx| {
                                                        p.seen_in_server_list = true;
                                                        p.update_session_meta(u, cx);
                                                    });
                                                } else {
                                                    let (seen, keep_open, age) = {
                                                        let p = pane.read(cx);
                                                        (
                                                            p.seen_in_server_list,
                                                            p.keep_open_on_exit,
                                                            p.opened_at.elapsed(),
                                                        )
                                                    };
                                                    if should_close_vanished_tab(
                                                        was_online == Some(true),
                                                        seen,
                                                        keep_open,
                                                        age,
                                                    ) {
                                                        vanished.push(sid.to_string());
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                                for sid in vanished {
                                    ws.close_tabs_for_remote_exit(&ev_host, &sid, cx);
                                }

                                // Skip full Workspace re-render if nothing visible in sidebar/tabs changed
                                // (ignores rapidly changing `updated` timestamps and `preview` lines).
                                let visible_changed = was_online != Some(true)
                                    || ws
                                        .sessions_by_server
                                        .get(&ev_host)
                                        .map(|prev| {
                                            prev.len() != list.len()
                                                || prev.iter().zip(list.iter()).any(|(a, b)| {
                                                    a.id != b.id
                                                        || a.name != b.name
                                                        || a.dir != b.dir
                                                        || a.agent != b.agent
                                                        || a.worker != b.worker
                                                        || a.exited != b.exited
                                                        || a.waiting != b.waiting
                                                        || a.read_only != b.read_only
                                                })
                                        })
                                        .unwrap_or(true);

                                // Auto-open the first live session ONCE per server connection (never reopen closed last tab).
                                let can_auto_open = ws.settings.auto_open_session
                                    && ev_host == ws.active_server
                                    && !ws.auto_opened_servers.contains(&ev_host)
                                    && ws.total_tabs() == 0;
                                let first_live = list
                                    .iter()
                                    .find(|s| !s.exited)
                                    .or_else(|| list.first())
                                    .cloned();
                                ws.sessions_by_server.insert(ev_host.clone(), list);
                                let mut did_auto_open = false;
                                if can_auto_open {
                                    if let Some(sess) = first_live {
                                        ws.auto_opened_servers.insert(ev_host.clone());
                                        ws.open_session_tab(&ev_host, sess, false, cx);
                                        did_auto_open = true;
                                    }
                                }
                                if !visible_changed && !did_auto_open {
                                    return;
                                }
                            }
                            NodeEvent::Grants(grants) => {
                                ws.grants_by_server.insert(ev_host.clone(), grants);
                            }
                        }
                        cx.notify();
                    });
                    if alive.is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
    }

    fn start_stats_loop(&mut self, cx: &mut Context<Self>) {
        let (tx, mut rx) = mpsc::unbounded_channel::<(String, SystemStats)>();
        let clients_snapshot: Vec<(String, NodeClient)> = self
            .clients
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        self.rt.spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(12));
            interval.tick().await;
            loop {
                interval.tick().await;
                for (host, client) in &clients_snapshot {
                    if let Ok(st) = client.system_stats().await {
                        if tx.send((host.clone(), st)).is_err() {
                            return;
                        }
                    }
                }
            }
        });
        cx.spawn(async move |this, cx| {
            while let Some((host, st)) = rx.recv().await {
                let alive = this.update(cx, |ws, cx| {
                    let is_active = ws.active_server == host;
                    ws.stats_by_server.insert(host, st);
                    if is_active {
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn start_notification_loop(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut ticks: u32 = 0;
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(1500))
                    .await;
                ticks = ticks.wrapping_add(1);
                let check_ext_update = ticks % 3 == 0;
                let alive = this.update(cx, |ws, cx| {
                    let done = ws.session_notifier.poll_completed(std::time::Instant::now());
                    for nev in done {
                        ws.emit_session_notification(&nev, cx);
                    }
                    if check_ext_update
                        && !matches!(ws.update_status, UpdateStatus::Applied { .. })
                    {
                        if let Some((newer_ver, target_exe)) =
                            updater::detect_newer_installed_version()
                        {
                            let asset_name = target_exe
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("srv-desktop")
                                .to_string();
                            ws.update_status = UpdateStatus::Applied {
                                version: Some(newer_ver.clone()),
                                asset: asset_name,
                                cli_updated: true,
                                target_exe,
                            };
                            if ws.external_update_prompted.as_deref() != Some(newer_ver.as_str()) {
                                ws.external_update_prompted = Some(newer_ver.clone());
                                if ws.settings.notify_sound {
                                    notifications::play_notification_sound_with(
                                        NotificationKind::Completed,
                                        ws.settings.sound_preset(),
                                        ws.settings.notify_sound_volume,
                                        false,
                                    );
                                }
                                ws.push_toast_inner(
                                    ToastTone::Success,
                                    format!("UPDATE READY · v{newer_ver}"),
                                    format!("SRV v{newer_ver} уже установлена на диск"),
                                    Some("Нажми, чтобы закрыть старую и перезапустить SRV".into()),
                                    None,
                                    true,
                                    12000,
                                    cx,
                                );
                            }
                            cx.notify();
                        }
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn emit_session_notification(&mut self, ev: &SessionNotification, cx: &mut Context<Self>) {
        if !self.settings.allows_notification_kind(ev.kind) {
            return;
        }
        let active_win = cx.active_window();
        let app_focused = active_win == Some(self.main_window)
            || self.code_window.map(Into::into) == active_win;
        if app_focused && self.settings.notify_background_only {
            return;
        }
        let visual = self.settings.notify_on_waiting;
        let sound = self.settings.notify_sound && self.settings.notify_sound_volume > 0.01;
        if !visual && !sound {
            return;
        }
        let important = ev.kind.should_play_sound();

        // Only important events (Question, Completed, Stalled/Exited) play audible chimes;
        // intermediate checkpoints (`Bell`) stay visual-only.
        if sound && important {
            notifications::play_notification_sound_with(
                ev.kind,
                self.settings.sound_preset(),
                self.settings.notify_sound_volume,
                false,
            );
        }
        if !visual {
            return;
        }

        let (tone, tag, ttl) = match ev.kind {
            NotificationKind::Question => (ToastTone::Attention, "QUESTION", 6200),
            NotificationKind::Completed => (ToastTone::Success, "DONE", 4600),
            NotificationKind::Stalled => (ToastTone::Error, "STOPPED", 6200),
            NotificationKind::Exited => (ToastTone::Error, "STOPPED", 5000),
            NotificationKind::Bell => (ToastTone::Info, "CHECKPOINT", 3600),
        };
        let label = if ev.title.is_empty() {
            ev.agent.clone()
        } else if ev.agent.is_empty() || ev.title.eq_ignore_ascii_case(&ev.agent) {
            ev.title.clone()
        } else {
            format!("{} · {}", ev.title, ev.agent)
        };
        let target = if matches!(ev.kind, NotificationKind::Exited) {
            None
        } else {
            Some((ev.server_host.clone(), ev.session_id.clone()))
        };
        let eyebrow = format!("{tag} · {}", ev.server_host.to_uppercase());

        if app_focused {
            // Inside focused SRV: ALWAYS show our clean architectural in-app card for every
            // sound-worthy event (never play a phantom chime with no visible card!), and show
            // silent checkpoints only for background tabs.
            let is_active_tab = self
                .active_tab()
                .and_then(|t| {
                    t.session_id()
                        .map(|sid| t.server_host == ev.server_host && sid == ev.session_id)
                })
                .unwrap_or(false);
            if important || !is_active_tab {
                self.push_toast(tone, eyebrow, label, ev.detail.clone(), target, ttl, cx);
            }
        } else if !self.settings.notify_system_overlay {
            // User disabled floating desktop overlay / OS push — keep quiet when unfocused.
        } else if notification_overlay::supports_system_overlay() {
            // Background on X11/Windows: render our own gorgeous floating system-wide GPUI overlay card
            // directly on the desktop instead of the plain OS notification daemon (with automatic
            // OS fallback if the WM/GPU refuses to open a popup window).
            self.toast_seq = self.toast_seq.wrapping_add(1);
            let card = ToastCardData {
                id: self.toast_seq,
                tone,
                eyebrow,
                title: label,
                detail: ev.detail.clone(),
                ttl_ms: ttl,
                exiting: false,
                target_session: target,
                restart_on_click: false,
            };
            self.push_system_overlay_card(
                card,
                if important { Some(ev.clone()) } else { None },
                sound,
                cx,
            );
        } else if important {
            // Wayland background fallback: only for important events (never checkpoints, never while focused).
            notifications::dispatch_os_fallback(ev, sound);
        }
    }

    fn push_system_overlay_card(
        &mut self,
        card: ToastCardData,
        os_fallback: Option<SessionNotification>,
        suppress_os_sound: bool,
        cx: &mut Context<Self>,
    ) {
        let main_win = self.main_window;
        cx.spawn(async move |this, cx| {
            let _ = cx.update(|cx| {
                let existing = this.upgrade().and_then(|e| e.read(cx).overlay_window);
                if let Some(handle) = existing {
                    if handle
                        .update(cx, |ov, window, cx| {
                            ov.push_card(card.clone(), window, cx);
                        })
                        .is_ok()
                    {
                        return;
                    }
                }
                let ws_click = this.clone();
                let ws_closed = this.clone();
                let on_click = std::rc::Rc::new(move |clicked: ToastCardData, cx: &mut App| {
                    let ws_c = ws_click.clone();
                    cx.defer(move |cx| {
                        cx.activate(true);
                        let _ = main_win.update(cx, |_, window, cx| {
                            window.activate_window();
                            if let Some(ws_ent) = ws_c.upgrade() {
                                ws_ent.update(cx, |ws, cx| {
                                    if clicked.restart_on_click {
                                        ws.restart_for_update(cx);
                                        return;
                                    }
                                    if let Some((ref h, ref sid)) = clicked.target_session {
                                        ws.jump_to_notification_session(h, sid, window, cx);
                                    }
                                });
                            }
                        });
                    });
                });
                let on_closed = std::rc::Rc::new(move |cx: &mut App| {
                    if let Some(ws_ent) = ws_closed.upgrade() {
                        ws_ent.update(cx, |ws, _| {
                            ws.overlay_window = None;
                        });
                    }
                });
                let opened = notification_overlay::open_overlay_window(
                    card.clone(),
                    on_click,
                    on_closed,
                    cx,
                );
                if opened.is_some() {
                    if let Some(ws_ent) = this.upgrade() {
                        ws_ent.update(cx, |ws, _| {
                            ws.overlay_window = opened;
                        });
                    }
                } else if let Some(ev) = os_fallback {
                    // Never lose a sound-worthy notification if the compositor rejects PopUp.
                    notifications::dispatch_os_fallback(&ev, suppress_os_sound);
                } else if let Some(ws_ent) = this.upgrade() {
                    ws_ent.update(cx, |ws, cx| {
                        ws.push_toast(
                            card.tone,
                            card.eyebrow,
                            card.title,
                            card.detail,
                            card.target_session,
                            card.ttl_ms,
                            cx,
                        );
                    });
                }
            });
        })
        .detach();
    }

    pub fn palette_query_changed(&mut self, cx: &mut Context<Self>) {
        self.palette.selected = 0;
        cx.notify();
    }

    fn reload_config(&mut self, cx: &mut Context<Self>) {
        if let Ok(cfg) = config::load_or_empty(&self.config_path) {
            self.config = cfg;
            if self.config.server_by_host(&self.active_server).is_none() {
                self.active_server = self
                    .config
                    .node_servers()
                    .first()
                    .map(|s| s.host.clone())
                    .or_else(|| self.config.servers.first().map(|s| s.host.clone()))
                    .unwrap_or_default();
            }
            if self.access_server.is_empty() {
                self.access_server = self.active_server.clone();
            }
            self.connect_all_nodes(cx);
            cx.notify();
        }
    }

    fn group_slot(&self, role: GroupRole) -> usize {
        if self.groups[0].role == role {
            0
        } else {
            1
        }
    }

    fn total_tabs(&self) -> usize {
        self.groups[0].tabs.len() + self.groups[1].tabs.len()
    }

    fn visible_single_slot(&self) -> usize {
        if self.code_window.is_some() {
            return self.group_slot(GroupRole::Agent);
        }
        if !self.groups[self.active_group].is_empty() {
            self.active_group
        } else if !self.groups[1 - self.active_group].is_empty() {
            1 - self.active_group
        } else {
            self.active_group
        }
    }

    fn active_tab(&self) -> Option<&OpenTab> {
        self.groups[self.active_group]
            .active_tab()
            .or_else(|| self.groups[1 - self.active_group].active_tab())
    }

    fn active_pane(&self) -> Option<Entity<TerminalPane>> {
        if let Some(pane) = self.groups[self.active_group]
            .active_tab()
            .and_then(|t| t.terminal_pane())
        {
            return Some(pane);
        }
        if let Some(pane) = self.groups[1 - self.active_group]
            .active_tab()
            .and_then(|t| t.terminal_pane())
        {
            return Some(pane);
        }
        for group in &self.groups {
            if let Some(pane) = group.tabs.iter().find_map(|t| t.terminal_pane()) {
                return Some(pane);
            }
        }
        None
    }

    fn active_editor(&self) -> Option<Entity<EditorPane>> {
        self.groups[self.active_group]
            .active_tab()
            .and_then(|t| t.editor_pane())
    }

    fn persist_layout(&mut self) {
        self.settings.clamp();
        let _ = settings::save_atomic(&self.settings_path, &self.settings);
    }

    fn record_recent_dir(&mut self, server_host: &str, dir: &str) {
        if self.settings.record_recent_dir(server_host, dir) {
            self.persist_layout();
        }
    }

    fn preferred_dir_for_server(&self, host: &str) -> String {
        if self.file_tree.server_host == host && !self.file_tree.root_path.trim().is_empty() {
            return self.file_tree.root_path.clone();
        }
        if let Some(recent) = self.settings.recent_dirs.get(host).and_then(|v| v.first()) {
            if !recent.trim().is_empty() {
                return recent.clone();
            }
        }
        self.config
            .server_by_host(host)
            .map(|s| s.default_dir())
            .unwrap_or_else(|| "~".into())
    }

    fn swap_blocks(&mut self, cx: &mut Context<Self>) {
        self.groups.swap(0, 1);
        self.active_group = 1 - self.active_group;
        self.settings.swap_blocks = self.groups[0].role == GroupRole::Agent;
        self.view_anim_seq = self.view_anim_seq.wrapping_add(1);
        self.persist_layout();
        cx.notify();
    }

    fn dock_sidebar(&mut self, right: bool, cx: &mut Context<Self>) {
        if self.settings.sidebar_right == right {
            return;
        }
        self.settings.sidebar_right = right;
        self.sidebar_anim_seq = self.sidebar_anim_seq.wrapping_add(1);
        self.persist_layout();
        cx.notify();
    }

    fn reorder_explorer_section(
        &mut self,
        from: SidebarSection,
        to: SidebarSection,
        cx: &mut Context<Self>,
    ) {
        if reorder_keys(&mut self.settings.explorer_order, from.key(), to.key()) {
            self.persist_layout();
            cx.notify();
        }
    }

    fn move_tab(
        &mut self,
        from_group: usize,
        from_idx: usize,
        to_group: usize,
        to_idx: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut pairs = [
            (
                std::mem::take(&mut self.groups[0].tabs),
                self.groups[0].active_idx,
            ),
            (
                std::mem::take(&mut self.groups[1].tabs),
                self.groups[1].active_idx,
            ),
        ];
        let moved = move_tab_generic(&mut pairs, from_group, from_idx, to_group, to_idx);
        let [(t0, a0), (t1, a1)] = pairs;
        self.groups[0].tabs = t0;
        self.groups[0].active_idx = a0;
        self.groups[1].tabs = t1;
        self.groups[1].active_idx = a1;
        if !moved {
            return;
        }
        self.active_group = to_group;
        if from_group != to_group {
            if !self.groups[0].is_empty() && !self.groups[1].is_empty() {
                self.split_open = true;
            } else if self.groups[from_group].is_empty() {
                self.split_open = false;
            }
        }
        self.tab_anim_seqs[to_group] = self.tab_anim_seqs[to_group].wrapping_add(1);
        if let Some(tab) = self.groups[to_group].active_tab() {
            tab.focus(window, cx);
        }
        self.sync_dir_activity_watch(cx);
        cx.notify();
    }

    fn ensure_arcade_view(&mut self, cx: &mut Context<Self>) -> Entity<ArcadeView> {
        if let Some(ref view) = self.arcade_view {
            return view.clone();
        }
        let lang = self.settings.arcade_lang.clone();
        let theme_key = self.settings.arcade_theme.clone();
        let font_family = self.settings.terminal_font_family.clone();
        let ws_ent = cx.entity().clone();
        let view = cx.new(|cx| {
            let mut av = ArcadeView::new(&lang, &theme_key, font_family, cx);
            av.set_on_prefs_changed(move |new_lang, new_theme, cx| {
                ws_ent.update(cx, |ws, _| {
                    ws.settings.arcade_lang = new_lang.code().to_string();
                    ws.settings.arcade_theme = new_theme.to_string();
                    ws.persist_layout();
                });
            });
            av
        });
        self.arcade_view = Some(view.clone());
        view
    }

    fn transition_view_mode(&mut self, mode: ViewMode, cx: &mut Context<Self>) {
        let was_arcade = self.view_mode == ViewMode::Arcade;
        if self.view_mode != mode {
            self.view_mode = mode;
            self.view_anim_seq = self.view_anim_seq.wrapping_add(1);
        }
        if was_arcade && mode != ViewMode::Arcade {
            if let Some(ref arcade) = self.arcade_view {
                arcade.update(cx, |v, cx| v.set_active(false, cx));
            }
            crate::trim_process_memory();
        } else if mode == ViewMode::Arcade {
            let arcade = self.ensure_arcade_view(cx);
            arcade.update(cx, |v, cx| v.set_active(true, cx));
        }
    }

    fn set_view_mode(
        &mut self,
        mode: ViewMode,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.transition_view_mode(mode, cx);
        if let Some(w) = window {
            if mode == ViewMode::Terminal {
                self.restore_focus(w, cx);
            } else if mode == ViewMode::Arcade {
                if let Some(ref arcade) = self.arcade_view {
                    arcade.read(cx).focus_handle(cx).focus(w);
                }
            } else {
                self.root_focus.focus(w);
            }
        }
        cx.notify();
    }

    fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_open = !self.sidebar_open;
        if self.sidebar_open {
            self.sidebar_anim_seq = self.sidebar_anim_seq.wrapping_add(1);
        }
        cx.notify();
    }

    fn probe_agents_if_needed(&mut self, server_host: &str, cx: &mut Context<Self>) {
        let needs_probe = self
            .catalog_by_server
            .get(server_host)
            .map(|c| c.agents.iter().any(|a| a.id != "shell" && a.installed.is_none()))
            .unwrap_or(false);
        if !needs_probe
            || self.probed_agents.contains_key(server_host)
            || self.probing_servers.contains(server_host)
        {
            return;
        }
        let Some(client) = self.clients.get(server_host).cloned() else {
            return;
        };
        let host = server_host.to_string();
        self.probing_servers.insert(host.clone());
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.rt.spawn(async move {
            let mut found = HashSet::new();
            let mut any_ok = false;
            for dir in [
                "~/.local/bin",
                "~/.cargo/bin",
                "~/.grok/bin",
                "~/.opencode/bin",
                "~/.npm-global/bin",
                "/usr/local/lib/srv-web/agents",
                "/usr/local/bin",
                "/usr/bin",
            ] {
                if let Ok(listing) = client.list_files(dir, true).await {
                    any_ok = true;
                    for e in listing.entries {
                        if !e.is_dir {
                            found.insert(e.name);
                        }
                    }
                }
            }
            let _ = tx.send((any_ok, found));
        });
        cx.spawn(async move |this, cx| {
            if let Ok((any_ok, found)) = rx.await {
                let _ = this.update(cx, |ws, cx| {
                    ws.probing_servers.remove(&host);
                    if any_ok {
                        ws.probed_agents.insert(host.clone(), found);
                        if let Some(found_set) = ws.probed_agents.get(&host) {
                            let _ = found_set;
                        }
                        if ws.new_session_modal.open && ws.active_server == host {
                            let cur_valid = ws
                                .available_agents(&host)
                                .iter()
                                .any(|(id, _)| id == &ws.new_session_modal.selected_agent);
                            if !cur_valid {
                                ws.new_session_modal.selected_agent =
                                    ws.default_selected_agent(&host);
                            }
                        }
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn available_agents(&self, server_host: &str) -> Vec<(String, String)> {
        let raw = self
            .catalog_by_server
            .get(server_host)
            .map(|c| c.agents.clone())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| {
                vec![
                    client::AgentInfo { id: "claude".into(), name: "Claude Code".into(), installed: None },
                    client::AgentInfo { id: "opencode".into(), name: "OpenCode".into(), installed: None },
                    client::AgentInfo { id: "jcode".into(), name: "JCode".into(), installed: None },
                    client::AgentInfo { id: "agy".into(), name: "Agy".into(), installed: None },
                    client::AgentInfo { id: "codex".into(), name: "Codex".into(), installed: None },
                    client::AgentInfo { id: "shell".into(), name: "Shell".into(), installed: Some(true) },
                ]
            });
        let probed = self.probed_agents.get(server_host);
        rank_and_filter_agents(&raw, probed, &self.settings.agent_usage)
    }

    fn default_selected_agent(&self, server_host: &str) -> String {
        let avail = self.available_agents(server_host);
        if self.settings.default_agent != "auto"
            && avail.iter().any(|(id, _)| id == &self.settings.default_agent)
        {
            return self.settings.default_agent.clone();
        }
        avail
            .into_iter()
            .next()
            .map(|(id, _)| id)
            .unwrap_or_else(|| "shell".into())
    }

    fn sync_dir_activity_watch(&mut self, cx: &mut Context<Self>) {
        if !self.settings.follow_agent_code {
            if let Some(stop) = self.dir_watch_stop.take() {
                let _ = stop.send(());
            }
            self.dir_watch_key = None;
            return;
        }
        let target = self
            .active_pane()
            .map(|p| {
                let pr = p.read(cx);
                (pr.server_host.clone(), pr.session.dir.clone())
            })
            .filter(|(h, d)| !h.is_empty() && !d.is_empty());
        let Some((host, dir)) = target else {
            if let Some(stop) = self.dir_watch_stop.take() {
                let _ = stop.send(());
            }
            self.dir_watch_key = None;
            return;
        };
        if self.dir_watch_key.as_ref() == Some(&(host.clone(), dir.clone())) {
            return;
        }
        if let Some(stop) = self.dir_watch_stop.take() {
            let _ = stop.send(());
        }
        let Some(client) = self.clients.get(&host).cloned() else {
            self.dir_watch_key = None;
            return;
        };
        let (stop_tx, mut ev_rx) = client.spawn_dir_activity_watch(self.rt.handle(), dir.clone());
        self.dir_watch_stop = Some(stop_tx);
        self.dir_watch_key = Some((host.clone(), dir));
        cx.spawn(async move |this, cx| {
            while let Some(path) = ev_rx.recv().await {
                let alive = this.update(cx, |ws, cx| {
                    ws.open_agent_file_in_code_view(&host, path, None, Some("Live edit"), cx);
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn open_agent_file_in_code_view(
        &mut self,
        server_host: &str,
        path: String,
        line_1based: Option<usize>,
        note: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.follow_agent_code {
            return;
        }
        let code_slot = self.group_slot(GroupRole::Code);
        if !self.split_open && self.code_window.is_none() && self.groups[code_slot].is_empty() {
            return;
        }
        if let Some((g, idx)) = self.find_editor_tab(server_host, &path) {
            self.groups[g].active_idx = Some(idx);
            if let (Some(ln), Some(ed)) = (line_1based, self.groups[g].tabs[idx].editor_pane()) {
                ed.update(cx, |pane, cx| pane.reveal_agent_line(ln, note, cx));
            }
            cx.notify();
            return;
        }
        let Some(client) = self.clients.get(server_host).cloned() else {
            return;
        };
        let rt_handle = self.rt.handle().clone();
        let host = server_host.to_string();
        let settings_snap = self.settings.clone();
        let pane = cx.new(|cx| {
            let mut ep = EditorPane::new(
                host.clone(),
                path.clone(),
                client,
                rt_handle,
                &settings_snap,
                cx,
            );
            if let Some(ln) = line_1based {
                ep.agent_line = Some(ln.saturating_sub(1));
                ep.last_agent_note = note.map(str::to_string);
            }
            ep
        });
        let ws_ctx = cx.entity().clone();
        let ws_toast = cx.entity().clone();
        let ws_pc = cx.entity().clone();
        let host_pc = host.clone();
        let path_pc = path.clone();
        let ed_for_ctx = pane.clone();
        pane.update(cx, |e, _| {
            e.set_on_context_menu(move |pos, w, cx| {
                let e_c = ed_for_ctx.clone();
                let ws_c = ws_ctx.clone();
                w.defer(cx, move |w, cx| {
                    ws_c.update(cx, |ws, cx| ws.show_editor_menu(e_c, pos, w, cx));
                });
            });
            e.set_on_toast(move |msg, is_err, cx| {
                let ws_t = ws_toast.clone();
                cx.spawn(async move |cx| {
                    let _ = ws_t.update(cx, |ws, cx| ws.show_toast(msg, is_err, cx));
                })
                .detach();
            });
            e.set_on_open_on_pc(move |w, cx| {
                let ws_o = ws_pc.clone();
                let h = host_pc.clone();
                let p = path_pc.clone();
                w.defer(cx, move |_, cx| {
                    ws_o.update(cx, |ws, cx| ws.open_file_on_pc(&h, p, cx));
                });
            });
        });
        let replace_idx = find_reusable_follow_slot(
            self.groups[code_slot].tabs.iter().map(|t| {
                let dirty = t.editor_pane().map(|e| e.read(cx).dirty).unwrap_or(true);
                (t.server_host.as_str(), t.editor_path(), dirty)
            }),
            self.agent_follow_tab.as_ref().map(|(h, p)| (h.as_str(), p.as_str())),
        );
        let tab_flags = pane.read(cx).tab_flags();
        let tab = OpenTab {
            server_host: host.clone(),
            kind: TabKind::Editor {
                path: path.clone(),
                pane,
                tab_flags,
            },
        };
        let idx = if let Some(slot) = replace_idx {
            self.groups[code_slot].tabs[slot] = tab;
            slot
        } else {
            let i = self.groups[code_slot].tabs.len();
            self.groups[code_slot].tabs.push(tab);
            i
        };
        self.agent_follow_tab = Some((host, path));
        self.groups[code_slot].active_idx = Some(idx);
        self.tab_anim_seqs[code_slot] = self.tab_anim_seqs[code_slot].wrapping_add(1);
        cx.notify();
    }

    fn handle_agent_file_hint(
        &mut self,
        server_host: String,
        session_id: String,
        workdir: String,
        raw_path: String,
        line_1based: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.follow_agent_code {
            return;
        }
        // Only the active terminal session may drive Follow Agent.
        let is_active_session = self.active_pane().is_some_and(|p| {
            let pr = p.read(cx);
            pr.server_host == server_host && pr.session.id == session_id
        });
        if !is_active_session {
            return;
        }
        let code_slot = self.group_slot(GroupRole::Code);
        if !self.split_open && self.code_window.is_none() && self.groups[code_slot].is_empty() {
            return;
        }
        let resolved = resolve_hint_path(&workdir, &raw_path, self.file_tree.root_path.as_str());
        if let Some((g, idx)) = self.find_editor_tab(&server_host, &resolved) {
            self.groups[g].active_idx = Some(idx);
            if let (Some(ln), Some(ed)) = (line_1based, self.groups[g].tabs[idx].editor_pane()) {
                ed.update(cx, |pane, cx| pane.reveal_agent_line(ln, None, cx));
            }
            cx.notify();
            return;
        }
        let Some(client) = self.clients.get(&server_host).cloned() else {
            return;
        };
        let (tx, rx) = tokio::sync::oneshot::channel();
        let check_path = resolved.clone();
        self.rt.spawn(async move {
            let ok = matches!(client.preview_file(&check_path).await, Ok(p) if !p.binary);
            let _ = tx.send(ok);
        });
        cx.spawn(async move |this, cx| {
            if let Ok(true) = rx.await {
                let _ = this.update(cx, |ws, cx| {
                    ws.open_agent_file_in_code_view(
                        &server_host,
                        resolved,
                        line_1based,
                        Some("Agent inspecting"),
                        cx,
                    );
                });
            }
        })
        .detach();
    }

    fn toggle_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.composer_open = !self.composer_open;
        self.composer_anim_seq = self.composer_anim_seq.wrapping_add(1);
        if self.composer_open {
            self.composer_input.read(cx).focus_handle.focus(window);
        }
        cx.notify();
    }

    fn save_and_apply_settings(&mut self, cx: &mut Context<Self>) {
        let prev_theme = theme::current_theme();
        self.settings.clamp();
        theme::apply_settings(&self.settings);
        let theme_changed = theme::current_theme() != prev_theme;
        if theme_changed {
            self.view_anim_seq = self.view_anim_seq.wrapping_add(1);
        }
        let _ = settings::save_atomic(&self.settings_path, &self.settings);
        for group in &self.groups {
            for tab in &group.tabs {
                tab.apply_settings(&self.settings, theme_changed, cx);
            }
        }
        if let Some(ref arcade) = self.arcade_view {
            let font_family = self.settings.terminal_font_family.clone();
            arcade.update(cx, |v, cx| v.apply_font_family(font_family, cx));
        }
        cx.notify();
    }

    fn adjust_font_size(&mut self, delta: Option<f32>, ui_only: bool, cx: &mut Context<Self>) {
        // When viewing Settings, Access, or Welcome (no terminal/editor visible), plain Ctrl+=/-/0 scales the UI directly.
        let no_open_pane =
            self.view_mode == ViewMode::Terminal && self.active_pane().is_none() && self.active_editor().is_none();
        let scale_ui =
            ui_only || matches!(self.view_mode, ViewMode::Settings | ViewMode::Access) || no_open_pane;
        if scale_ui {
            self.settings.ui_scale = match delta {
                Some(d) => {
                    let step = if d.abs() >= 0.25 {
                        d.signum() * 0.05
                    } else {
                        d
                    };
                    self.settings.ui_scale + step
                }
                None => theme::DEFAULT_UI_SCALE,
            };
        } else if self.active_editor().is_some() {
            self.settings.editor_font_size = match delta {
                Some(d) => self.settings.editor_font_size + d,
                None => theme::DEFAULT_FONT_SIZE,
            };
        } else {
            self.settings.terminal_font_size = match delta {
                Some(d) => self.settings.terminal_font_size + d,
                None => theme::DEFAULT_FONT_SIZE,
            };
        }
        self.save_and_apply_settings(cx);
    }

    fn adjust_editor_font_size(&mut self, delta: Option<f32>, ui_only: bool, cx: &mut Context<Self>) {
        if ui_only {
            self.settings.ui_scale = match delta {
                Some(d) => self.settings.ui_scale + d,
                None => theme::DEFAULT_UI_SCALE,
            };
        } else {
            self.settings.editor_font_size = match delta {
                Some(d) => self.settings.editor_font_size + d,
                None => theme::DEFAULT_FONT_SIZE,
            };
        }
        self.save_and_apply_settings(cx);
    }

    fn handle_settings_action(
        &mut self,
        act: SettingsAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match act {
            SettingsAction::SelectTab(tab) => {
                if self.settings_tab != tab {
                    self.settings_tab_dir = if tab.index() >= self.settings_tab.index() {
                        1
                    } else {
                        -1
                    };
                    self.settings_tab = tab;
                    self.settings_tab_anim_seq = self.settings_tab_anim_seq.wrapping_add(1);
                    cx.notify();
                }
                return;
            }
            SettingsAction::HoverTab(tab, entered) => {
                if self.settings_tab_hover.set(tab, entered) {
                    cx.notify();
                }
                return;
            }
            SettingsAction::SetTheme(t) => {
                if self.settings.theme != t {
                    self.settings.theme = t;
                    self.settings_tab_anim_seq = self.settings_tab_anim_seq.wrapping_add(1);
                    self.view_anim_seq = self.view_anim_seq.wrapping_add(1);
                }
            }
            SettingsAction::UiScaleDelta(d) => self.settings.ui_scale += d,
            SettingsAction::UiScaleReset => self.settings.ui_scale = theme::DEFAULT_UI_SCALE,
            SettingsAction::TerminalSizeDelta(d) => self.settings.terminal_font_size += d,
            SettingsAction::EditorSizeDelta(d) => self.settings.editor_font_size += d,
            SettingsAction::TerminalLineHeightDelta(d) => self.settings.terminal_line_height += d,
            SettingsAction::TerminalLineHeightReset => self.settings.terminal_line_height = 1.30,
            SettingsAction::EditorLineHeightDelta(d) => self.settings.editor_line_height += d,
            SettingsAction::EditorLineHeightReset => self.settings.editor_line_height = 1.42,
            SettingsAction::SetTerminalFont(f) => self.settings.terminal_font_family = f,
            SettingsAction::SetEditorFont(f) => self.settings.editor_font_family = f,
            SettingsAction::SetUiFont(f) => self.settings.ui_font_family = f,
            SettingsAction::SetTerminalCursorShape(shape) => {
                self.settings.terminal_cursor_shape = shape;
            }
            SettingsAction::SetTerminalScrollback(lines) => {
                self.settings.terminal_scrollback = lines;
                self.show_toast(
                    format!("Scrollback set to {lines} lines (applies to new tabs)"),
                    false,
                    cx,
                );
            }
            SettingsAction::ToggleShowFilesInExplorer => {
                self.settings.show_files_in_explorer = !self.settings.show_files_in_explorer;
                if self.settings.show_files_in_explorer && self.file_tree.root_path.is_empty() {
                    let host = self.active_server.clone();
                    self.load_tree_root(&host, "~", cx);
                }
            }
            SettingsAction::ToggleAutoOpenSession => {
                self.settings.auto_open_session = !self.settings.auto_open_session;
            }
            SettingsAction::ToggleSidebarRight => {
                self.settings.sidebar_right = !self.settings.sidebar_right;
            }
            SettingsAction::ToggleSwapBlocks => {
                self.swap_blocks(cx);
                return;
            }
            SettingsAction::ToggleOpenFilesInWindow => {
                self.settings.open_files_in_window = !self.settings.open_files_in_window;
            }
            SettingsAction::ToggleFollowAgentCode => {
                self.settings.follow_agent_code = !self.settings.follow_agent_code;
                if !self.settings.follow_agent_code {
                    self.agent_follow_tab = None;
                }
                self.sync_dir_activity_watch(cx);
            }
            SettingsAction::SetDefaultAgent(a) => self.settings.default_agent = a,
            SettingsAction::TogglePredictiveEcho => {
                self.settings.predictive_echo = !self.settings.predictive_echo;
            }
            SettingsAction::ToggleCopyOnSelect => {
                self.settings.copy_on_select = !self.settings.copy_on_select;
            }
            SettingsAction::ToggleReducedMotion => {
                self.settings.reduced_motion = !self.settings.reduced_motion;
            }
            SettingsAction::ToggleNotifyOnWaiting => {
                self.settings.notify_on_waiting = !self.settings.notify_on_waiting;
            }
            SettingsAction::ToggleNotifySound => {
                self.settings.notify_sound = !self.settings.notify_sound;
            }
            SettingsAction::ToggleNotifyBackgroundOnly => {
                self.settings.notify_background_only = !self.settings.notify_background_only;
            }
            SettingsAction::ToggleNotifySystemOverlay => {
                self.settings.notify_system_overlay = !self.settings.notify_system_overlay;
            }
            SettingsAction::ToggleNotifyOnQuestion => {
                self.settings.notify_on_question = !self.settings.notify_on_question;
            }
            SettingsAction::ToggleNotifyOnCompleted => {
                self.settings.notify_on_completed = !self.settings.notify_on_completed;
            }
            SettingsAction::ToggleNotifyOnError => {
                self.settings.notify_on_error = !self.settings.notify_on_error;
            }
            SettingsAction::ToggleNotifyOnBell => {
                self.settings.notify_on_bell = !self.settings.notify_on_bell;
            }
            SettingsAction::NotifyVolumeDelta(d) => {
                self.settings.notify_sound_volume =
                    ((self.settings.notify_sound_volume + d) * 10.0).round() / 10.0;
                self.settings.clamp();
                if self.settings.notify_sound && self.settings.notify_sound_volume > 0.01 {
                    notifications::play_notification_sound_with(
                        NotificationKind::Question,
                        self.settings.sound_preset(),
                        self.settings.notify_sound_volume,
                        true,
                    );
                }
            }
            SettingsAction::NotifyVolumeReset => {
                self.settings.notify_sound_volume = 0.75;
                if self.settings.notify_sound {
                    notifications::play_notification_sound_with(
                        NotificationKind::Question,
                        self.settings.sound_preset(),
                        self.settings.notify_sound_volume,
                        true,
                    );
                }
            }
            SettingsAction::SetNotifySoundPreset(preset) => {
                self.settings.notify_sound_preset = preset;
                self.settings.clamp();
                notifications::play_notification_sound_with(
                    NotificationKind::Completed,
                    self.settings.sound_preset(),
                    self.settings.notify_sound_volume.max(0.25),
                    true,
                );
            }
            SettingsAction::TestNotificationSound(kind) => {
                notifications::play_notification_sound_with(
                    kind,
                    self.settings.sound_preset(),
                    self.settings.notify_sound_volume.max(0.25),
                    true,
                );
                return;
            }
            SettingsAction::TestNotification => {
                if self.settings.notify_sound && self.settings.notify_sound_volume > 0.01 {
                    notifications::play_notification_sound_with(
                        NotificationKind::Question,
                        self.settings.sound_preset(),
                        self.settings.notify_sound_volume,
                        true,
                    );
                }
                if self.settings.notify_system_overlay && notification_overlay::supports_system_overlay() {
                    self.toast_seq = self.toast_seq.wrapping_add(1);
                    let card = ToastCardData {
                        id: self.toast_seq,
                        tone: ToastTone::Attention,
                        eyebrow: "SRV OVERLAY · TEST".into(),
                        title: "Sound & system overlay ready".into(),
                        detail: Some(
                            "Floats over all apps when SRV is in background (no OS double push)"
                                .into(),
                        ),
                        ttl_ms: 4800,
                        exiting: false,
                        target_session: None,
                        restart_on_click: false,
                    };
                    self.push_system_overlay_card(card, None, self.settings.notify_sound, cx);
                } else {
                    self.push_toast(
                        ToastTone::Attention,
                        "TEST ALERT · SRV".into(),
                        "Sound & architectural alerts ready".into(),
                        Some("Only important events play chimes; checkpoints stay silent".into()),
                        None,
                        4500,
                        cx,
                    );
                }
                return;
            }
            SettingsAction::SetEditorTabSize(n) => self.settings.editor_tab_size = n,
            SettingsAction::TerminalScrollDelta(d) => self.settings.terminal_scroll_speed += d,
            SettingsAction::TerminalScrollReset => self.settings.terminal_scroll_speed = 1.0,
            SettingsAction::TuiWheelDelta(d) => self.settings.tui_wheel_sensitivity += d,
            SettingsAction::TuiWheelReset => self.settings.tui_wheel_sensitivity = 1.0,
            SettingsAction::EditorScrollDelta(d) => self.settings.editor_scroll_speed += d,
            SettingsAction::EditorScrollReset => self.settings.editor_scroll_speed = 1.0,
            SettingsAction::SetTransferStreams(n) => self.settings.transfer_streams = n,
            SettingsAction::SetTransferChunkMb(n) => self.settings.transfer_chunk_mb = n,
            SettingsAction::ToggleQuicP2P => {
                self.settings.transfer_quic_p2p = !self.settings.transfer_quic_p2p;
            }
            SettingsAction::ApplyDownloadDir => {
                let val = self.settings_download_input.read(cx).value.trim().to_string();
                if !val.is_empty() {
                    self.settings.download_dir = val;
                    self.root_focus.focus(window);
                    self.show_toast("Saved download folder", false, cx);
                }
            }
            SettingsAction::SetDownloadDirPreset(dir) => {
                self.settings.download_dir = dir.clone();
                self.settings_download_input
                    .update(cx, |i, cx| i.set_value(dir, cx));
                self.root_focus.focus(window);
            }
            SettingsAction::SetUpdateSource(src) => self.settings.update_source = src,
            SettingsAction::ApplyCustomReleaseUrl => {
                let val = self.settings_mirror_input.read(cx).value.trim().to_string();
                self.settings.custom_release_url = val;
                self.root_focus.focus(window);
                self.show_toast("Saved custom update URL", false, cx);
            }
            SettingsAction::ToggleAutoUpdate => {
                self.settings.auto_update = !self.settings.auto_update;
            }
            SettingsAction::CheckForUpdates => {
                self.check_for_updates(true, cx);
                return;
            }
            SettingsAction::CancelUpdate => {
                self.cancel_update(cx);
                return;
            }
            SettingsAction::RestartForUpdate => {
                self.restart_for_update(cx);
                return;
            }
            SettingsAction::CopyManualUpdateCmd => {
                self.copy_to_clipboard("update command", updater::manual_update_command(), cx);
                return;
            }
            SettingsAction::OpenReleasesPage => {
                cx.open_url(updater::RELEASE_PAGE_URL);
                return;
            }
            SettingsAction::CopyConfigPath => {
                let p = self.settings_path.display().to_string();
                self.copy_to_clipboard("settings path", &p, cx);
                return;
            }
            SettingsAction::ResetDefaults => {
                self.show_confirm_modal(
                    ConfirmModal {
                        title: "Reset settings to defaults?".into(),
                        detail: "Resets theme, fonts, layout, notifications, and transfer preferences back to SRV defaults. Your servers and recent directories are preserved.".into(),
                        confirm_label: "Reset Defaults",
                        secondary_label: None,
                        danger: true,
                        action: ConfirmAction::ResetSettings,
                    },
                    Some(window),
                    cx,
                );
                return;
            }
            SettingsAction::Close => {
                self.set_view_mode(ViewMode::Terminal, Some(window), cx);
                return;
            }
        }
        self.save_and_apply_settings(cx);
    }

    fn reset_settings_to_defaults(&mut self, cx: &mut Context<Self>) {
        let usage = std::mem::take(&mut self.settings.agent_usage);
        let recent_dirs = std::mem::take(&mut self.settings.recent_dirs);
        self.settings = DesktopSettings::default();
        self.settings.agent_usage = usage;
        self.settings.recent_dirs = recent_dirs;
        let dl = self.settings.download_dir.clone();
        let mir = self.settings.custom_release_url.clone();
        self.settings_download_input
            .update(cx, |i, cx| i.set_value(dl, cx));
        self.settings_mirror_input
            .update(cx, |i, cx| i.set_value(mir, cx));
        self.save_and_apply_settings(cx);
        self.show_toast("Settings reset to defaults", false, cx);
    }

    fn has_dirty_editors(&self, cx: &App) -> bool {
        self.groups.iter().any(|g| {
            g.tabs
                .iter()
                .any(|t| t.editor_pane().is_some_and(|e| e.read(cx).dirty))
        })
    }

    fn start_auto_update_loop(&mut self, cx: &mut Context<Self>) {
        if !self.settings.auto_update {
            return;
        }
        cx.spawn(async move |this, cx| {
            // Delay initial check slightly so UI & terminal startup stay 0-contention.
            cx.background_executor()
                .timer(std::time::Duration::from_secs(4))
                .await;
            loop {
                let should_check = this
                    .update(cx, |ws, cx| {
                        if ws.settings.auto_update
                            && !ws.update_status.is_busy()
                            && !matches!(ws.update_status, UpdateStatus::Applied { .. })
                        {
                            ws.check_for_updates(false, cx);
                        }
                        true
                    })
                    .unwrap_or(false);
                if !should_check {
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(4 * 3600))
                    .await;
            }
        })
        .detach();
    }

    fn cancel_update(&mut self, cx: &mut Context<Self>) {
        if let Some(flag) = self.update_cancel.take() {
            flag.store(true, Ordering::Relaxed);
        }
        if self.update_restart_countdown.take().is_some() {
            self.update_restart_seq = self.update_restart_seq.wrapping_add(1);
            self.update_auto_restart = false;
            self.show_toast("Auto-restart cancelled — click Update when ready", false, cx);
            cx.notify();
            return;
        }
        if self.update_status.is_busy() {
            self.update_status = UpdateStatus::Idle;
            self.update_auto_restart = false;
            cx.notify();
        }
    }

    fn restart_for_update(&mut self, cx: &mut Context<Self>) {
        if self.has_dirty_editors(cx) {
            self.update_restart_countdown = None;
            self.update_restart_seq = self.update_restart_seq.wrapping_add(1);
            self.show_confirm_modal(
                ConfirmModal {
                    title: "Unsaved changes in open files".into(),
                    detail: "Restarting SRV to finish updating will discard unsaved edits in your open editor tabs. Save your files first or restart anyway.".into(),
                    confirm_label: "Restart Anyway",
                    secondary_label: None,
                    danger: true,
                    action: ConfirmAction::RestartForUpdate,
                },
                None,
                cx,
            );
            return;
        }
        self.restart_for_update_force(cx);
    }

    fn restart_for_update_force(&mut self, cx: &mut Context<Self>) {
        self.update_restart_countdown = None;
        self.update_restart_seq = self.update_restart_seq.wrapping_add(1);
        let target = match &self.update_status {
            UpdateStatus::Applied { target_exe, .. } => Some(target_exe.as_path()),
            _ => None,
        };
        if let Err(e) = updater::restart_self(target) {
            let msg = format!("Restart failed: {e}");
            self.update_status = UpdateStatus::Error(msg.clone());
            self.show_toast(msg, true, cx);
            cx.notify();
        }
    }

    fn schedule_auto_restart(&mut self, version: Option<String>, cx: &mut Context<Self>) {
        let ver_label = version
            .as_deref()
            .map(|v| format!(" {v}"))
            .unwrap_or_default();
        if self.has_dirty_editors(cx) {
            self.update_restart_countdown = None;
            self.update_auto_restart = false;
            self.update_restart_seq = self.update_restart_seq.wrapping_add(1);
            self.push_toast(
                ToastTone::Attention,
                "UPDATE READY".into(),
                format!("SRV{ver_label} ready — save open files to restart"),
                Some("Auto-restart paused to protect unsaved edits. Click 'Update Ready — Restart' when ready.".into()),
                None,
                6500,
                cx,
            );
            cx.notify();
            return;
        }

        self.update_restart_seq = self.update_restart_seq.wrapping_add(1);
        let seq = self.update_restart_seq;
        self.update_restart_countdown = Some(2);
        self.show_toast(
            format!("SRV{ver_label} installed — restarting in 2s..."),
            false,
            cx,
        );
        cx.notify();

        let ver_for_dirty = ver_label;
        cx.spawn(async move |this, cx| {
            for next in [Some(1u8), Some(0u8)] {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                let keep_going = this
                    .update(cx, |ws, cx| {
                        if ws.update_restart_seq != seq
                            || !matches!(ws.update_status, UpdateStatus::Applied { .. })
                        {
                            return false;
                        }
                        if ws.has_dirty_editors(cx) {
                            ws.update_restart_countdown = None;
                            ws.update_auto_restart = false;
                            ws.push_toast(
                                ToastTone::Attention,
                                "UPDATE READY".into(),
                                format!("SRV{ver_for_dirty} ready — save open files to restart"),
                                Some("Auto-restart paused to protect unsaved edits.".into()),
                                None,
                                6500,
                                cx,
                            );
                            cx.notify();
                            return false;
                        }
                        match next {
                            Some(0) => {
                                ws.restart_for_update_force(cx);
                                false
                            }
                            other => {
                                ws.update_restart_countdown = other;
                                cx.notify();
                                true
                            }
                        }
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    fn check_for_updates(&mut self, auto_restart: bool, cx: &mut Context<Self>) {
        if matches!(self.update_status, UpdateStatus::Applied { .. }) {
            self.restart_for_update(cx);
            return;
        }
        if self.update_status.is_busy() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.update_cancel = Some(cancel.clone());
        self.update_auto_restart = auto_restart;
        self.update_restart_countdown = None;
        self.update_restart_seq = self.update_restart_seq.wrapping_add(1);
        self.update_status = UpdateStatus::Checking;
        cx.notify();

        let pref = UpdateSourcePref::from_str(&self.settings.update_source);
        let custom_url = self.settings.custom_release_url.clone();
        let (tx, mut rx) = mpsc::unbounded_channel::<UpdateStatus>();
        let tx_task = tx.clone();
        self.rt.spawn(async move {
            let final_status =
                updater::check_and_apply_self_update_stream(pref, custom_url, cancel, tx_task.clone())
                    .await;
            let _ = tx_task.send(final_status);
        });
        cx.spawn(async move |this, cx| {
            while let Some(st) = rx.recv().await {
                let alive = this.update(cx, |ws, cx| {
                    let interactive = ws.update_auto_restart;
                    match &st {
                        UpdateStatus::Applied { version, .. } => {
                            let ver = version.clone();
                            ws.update_status = st;
                            if interactive {
                                ws.schedule_auto_restart(ver, cx);
                            } else {
                                let label = ver
                                    .as_deref()
                                    .map(|v| format!("SRV {v} ready — click Update to restart"))
                                    .unwrap_or_else(|| {
                                        "SRV update ready — click Update to restart".into()
                                    });
                                ws.show_toast(label, false, cx);
                            }
                        }
                        UpdateStatus::UpToDate { latest } => {
                            let ver = latest
                                .clone()
                                .unwrap_or_else(|| format!("v{}", updater::app_version()));
                            ws.update_status = st;
                            if interactive {
                                ws.show_toast(format!("SRV is up to date ({ver})"), false, cx);
                            }
                        }
                        UpdateStatus::Error(err) => {
                            let msg = format!("Update failed: {err}");
                            ws.update_status = st;
                            if interactive {
                                ws.show_toast(msg, true, cx);
                            }
                        }
                        UpdateStatus::ManualAction { message, .. } => {
                            let msg = message.clone();
                            ws.update_status = st;
                            if interactive {
                                ws.show_toast(msg, true, cx);
                            }
                        }
                        _ => {
                            ws.update_status = st;
                        }
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    return;
                }
            }
            // Guarantee Checking/Downloading never gets orphaned if worker task drops tx.
            let _ = this.update(cx, |ws, cx| {
                ws.update_cancel = None;
                if ws.update_status.is_busy() {
                    ws.update_status =
                        UpdateStatus::Error("Update check interrupted unexpectedly".into());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn start_file_download(&mut self, server_host: &str, remote_path: String, cx: &mut Context<Self>) {
        let fname = remote_path
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("download.bin");
        let local_target = self.settings.resolved_download_dir().join(fname);
        self.start_file_download_to(server_host, remote_path, local_target, false, cx);
    }

    fn open_file_on_pc(&mut self, server_host: &str, remote_path: String, cx: &mut Context<Self>) {
        if let Some(local) = local_existing_path(&remote_path) {
            if let Err(e) = updater::open_local_path(&local) {
                self.show_toast(format!("Failed to open file: {e}"), true, cx);
            }
            return;
        }
        let fname = remote_path
            .rsplit(['/', '\\'])
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("file.bin");
        let safe_host: String = server_host
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .collect();
        let dir = std::env::temp_dir().join("srv-open").join(safe_host);
        let _ = std::fs::create_dir_all(&dir);
        let local_target = dir.join(fname);
        let _ = std::fs::remove_file(&local_target);
        self.show_toast(format!("Opening {fname} on PC..."), false, cx);
        self.start_file_download_to(server_host, remote_path, local_target, true, cx);
    }

    fn start_file_download_to(
        &mut self,
        server_host: &str,
        remote_path: String,
        local_target: PathBuf,
        open_on_done: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.clients.get(server_host).cloned() else {
            if open_on_done {
                self.show_toast("Server offline — cannot download file", true, cx);
            }
            return;
        };
        let fname = local_target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("download.bin")
            .to_string();
        let id = self.next_transfer_id;
        self.next_transfer_id += 1;
        if open_on_done {
            self.pending_open_transfers.insert(id);
        }
        let cancel_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.transfers.insert(
            0,
            TransferItem {
                id,
                name: fname,
                direction: TransferDir::Download,
                transport: "starting...".into(),
                bytes_done: 0,
                bytes_total: 0,
                speed_bps: 0.0,
                state: TransferState::Running,
                error: None,
                local_path: local_target.clone(),
                remote_path: remote_path.clone(),
                cancel_flag: cancel_flag.clone(),
            },
        );
        self.transfers.truncate(16);
        transfer_engine::spawn_download(
            self.rt.handle(),
            id,
            client,
            remote_path,
            local_target,
            self.settings.clone(),
            cancel_flag,
            self.transfer_tx.clone(),
        );
        cx.notify();
    }

    fn handle_terminal_link(
        &mut self,
        server_host: &str,
        session_dir: &str,
        kind: TerminalLinkKind,
        prefer_pc: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_terminal_link_with_target(
            server_host,
            session_dir,
            kind,
            prefer_pc,
            FileOpenTarget::Default,
            window,
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_terminal_link_with_target(
        &mut self,
        server_host: &str,
        session_dir: &str,
        kind: TerminalLinkKind,
        prefer_pc: bool,
        target: FileOpenTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match kind {
            TerminalLinkKind::Url(uri) => {
                cx.open_url(&uri);
            }
            TerminalLinkKind::File { path, line } => {
                let open_on_pc = prefer_pc || should_open_on_pc_by_ext(&path);
                if open_on_pc {
                    if let Some(local) = local_existing_path(&path) {
                        if let Err(e) = updater::open_local_path(&local) {
                            self.show_toast(format!("Failed to open file: {e}"), true, cx);
                        }
                        return;
                    }
                }
                if let Some(client) = self.clients.get(server_host).cloned() {
                    let home = self
                        .config
                        .server_by_host(server_host)
                        .map(|s| s.default_dir())
                        .unwrap_or_else(|| "~".into());
                    let tree_root = if self.file_tree.server_host == server_host {
                        self.file_tree.root_path.as_str()
                    } else {
                        ""
                    };
                    let candidates =
                        collect_link_path_candidates(session_dir, tree_root, &home, &path);
                    if candidates.len() <= 1 {
                        let resolved = candidates
                            .into_iter()
                            .next()
                            .unwrap_or_else(|| resolve_hint_path(session_dir, &path, &home));
                        self.open_resolved_terminal_file(
                            server_host,
                            resolved,
                            line,
                            open_on_pc,
                            target,
                            Some(window),
                            cx,
                        );
                        return;
                    }
                    // Probe candidate bases (session dir, Explorer root, default dir) so relative
                    // paths still resolve cleanly even after `cd` or inside a different workspace.
                    let host = server_host.to_string();
                    let (tx, rx) = tokio::sync::oneshot::channel::<String>();
                    self.rt.spawn(async move {
                        let fallback = candidates[0].clone();
                        for cand in candidates {
                            if client.head_download(&cand).await.is_ok() {
                                let _ = tx.send(cand);
                                return;
                            }
                        }
                        let _ = tx.send(fallback);
                    });
                    cx.spawn(async move |this, cx| {
                        if let Ok(resolved) = rx.await {
                            let _ = this.update(cx, |ws, cx| {
                                ws.open_resolved_terminal_file(
                                    &host, resolved, line, open_on_pc, target, None, cx,
                                );
                            });
                        }
                    })
                    .detach();
                } else if let Some(local) = local_existing_path(&path) {
                    if let Err(e) = updater::open_local_path(&local) {
                        self.show_toast(format!("Failed to open file: {e}"), true, cx);
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn open_resolved_terminal_file(
        &mut self,
        server_host: &str,
        resolved: String,
        line: Option<usize>,
        open_on_pc: bool,
        target: FileOpenTarget,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if open_on_pc {
            self.open_file_on_pc(server_host, resolved, cx);
            return;
        }
        self.open_editor_tab_with_target(server_host, resolved.clone(), target, window, cx);
        if let Some(ln) = line {
            if let Some((g, idx)) = self.find_editor_tab(server_host, &resolved) {
                if let Some(ed) = self.groups[g].tabs[idx].editor_pane() {
                    ed.update(cx, |pane, cx| pane.reveal_agent_line(ln, None, cx));
                }
            }
        }
    }

    fn start_files_upload(
        &mut self,
        server_host: &str,
        paths: Vec<PathBuf>,
        remote_dir: String,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.clients.get(server_host).cloned() else {
            self.show_toast("Connect to a server first to upload files", true, cx);
            return;
        };
        let target_dir = if remote_dir.trim().is_empty() {
            "~".to_string()
        } else {
            remote_dir
        };
        let mut upload_files: Vec<PathBuf> = Vec::new();
        for p in paths {
            if p.is_file() {
                upload_files.push(p);
            } else if p.is_dir() {
                if let Ok(rd) = std::fs::read_dir(&p) {
                    for entry in rd.flatten() {
                        let ep = entry.path();
                        if ep.is_file() && upload_files.len() < 64 {
                            upload_files.push(ep);
                        }
                    }
                }
            }
        }
        if upload_files.is_empty() {
            self.show_toast("No readable files to upload", true, cx);
            return;
        }
        self.show_toast(
            format!("Uploading {} file(s) to {}...", upload_files.len(), target_dir),
            false,
            cx,
        );
        for local_path in upload_files {
            let fname = local_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("upload.bin")
                .to_string();
            let id = self.next_transfer_id;
            self.next_transfer_id += 1;
            let cancel_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let rpath = if target_dir.ends_with('/') {
                format!("{target_dir}{fname}")
            } else {
                format!("{target_dir}/{fname}")
            };
            self.transfers.insert(
                0,
                TransferItem {
                    id,
                    name: fname,
                    direction: TransferDir::Upload,
                    transport: "starting...".into(),
                    bytes_done: 0,
                    bytes_total: std::fs::metadata(&local_path).map(|m| m.len()).unwrap_or(0),
                    speed_bps: 0.0,
                    state: TransferState::Running,
                    error: None,
                    local_path: local_path.clone(),
                    remote_path: rpath,
                    cancel_flag: cancel_flag.clone(),
                },
            );
            self.transfers.truncate(16);
            transfer_engine::spawn_upload(
                self.rt.handle(),
                id,
                client.clone(),
                local_path,
                target_dir.clone(),
                self.settings.clone(),
                cancel_flag,
                self.transfer_tx.clone(),
                None,
            );
        }
        cx.notify();
    }

    fn restore_focus(&self, window: &mut Window, cx: &App) {
        if self.view_mode == ViewMode::Terminal {
            if let Some(tab) = self.active_tab() {
                tab.focus(window, cx);
                return;
            }
        }
        self.root_focus.focus(window);
    }

    fn active_session_info(&self, cx: &App) -> Option<(String, SessionInfo, Option<u32>)> {
        let pane = self.active_pane()?;
        let p = pane.read(cx);
        Some((p.server_host.clone(), p.session.clone(), p.latency_ms))
    }

    fn find_session_tab(&self, server_host: &str, session_id: &str) -> Option<(usize, usize)> {
        for (g, group) in self.groups.iter().enumerate() {
            if let Some(idx) = group
                .tabs
                .iter()
                .position(|t| t.server_host == server_host && t.session_id() == Some(session_id))
            {
                return Some((g, idx));
            }
        }
        None
    }

    fn find_editor_tab(&self, server_host: &str, path: &str) -> Option<(usize, usize)> {
        for (g, group) in self.groups.iter().enumerate() {
            if let Some(idx) = group
                .tabs
                .iter()
                .position(|t| t.server_host == server_host && t.editor_path() == Some(path))
            {
                return Some((g, idx));
            }
        }
        None
    }

    fn open_session_tab(
        &mut self,
        server_host: &str,
        session: SessionInfo,
        into_other_block: bool,
        cx: &mut Context<Self>,
    ) {
        self.transition_view_mode(ViewMode::Terminal, cx);
        if let Some((g, idx)) = self.find_session_tab(server_host, &session.id) {
            if self.code_window.is_none() && !self.groups[1 - g].is_empty() {
                self.split_open = true;
            }
            self.activate_tab_in_group(g, idx, None, cx);
            return;
        }
        let Some(client) = self.clients.get(server_host).cloned() else {
            return;
        };
        let rt_handle = self.rt.handle().clone();
        let host = server_host.to_string();
        let sid = session.id.clone();
        let dir_for_files = session.dir.clone();
        self.record_recent_dir(server_host, &dir_for_files);
        let fallback_title = session.display_title();
        let settings_snap = self.settings.clone();
        let pane = cx.new(|cx| {
            TerminalPane::new(
                host.clone(),
                session,
                client,
                rt_handle,
                &settings_snap,
                cx,
            )
        });
        let visible_flag = pane.read(cx).visible_flag();
        let dir_for_hint = dir_for_files;
        let host_for_cbs = host.clone();
        let ws_ctx = cx.entity().clone();
        let ws_link = cx.entity().clone();
        let ws_exit = cx.entity().clone();
        let ws_hint = cx.entity().clone();
        let ws_alert = cx.entity().clone();
        let ws_input = cx.entity().clone();
        let ws_close_tab = cx.entity().clone();
        let pane_for_ctx = pane.clone();
        let pane_for_link = pane.clone();
        let pane_for_alert = pane.clone();
        pane.update(cx, |p, _| {
            p.set_on_context_menu(move |pos, link_hit, w, cx| {
                let p_c = pane_for_ctx.clone();
                let ws_c = ws_ctx.clone();
                w.defer(cx, move |w, cx| {
                    ws_c.update(cx, |ws, cx| ws.show_terminal_menu(p_c, pos, link_hit, w, cx));
                });
            });
            let h_close = host_for_cbs.clone();
            let sid_close = sid.clone();
            p.set_on_close_tab(move |w, cx| {
                let ws_c = ws_close_tab.clone();
                let h = h_close.clone();
                let s = sid_close.clone();
                w.defer(cx, move |w, cx| {
                    ws_c.update(cx, |ws, cx| {
                        if let Some((g, idx)) = ws.find_session_tab(&h, &s) {
                            ws.close_tab(g, idx, Some(w), cx);
                        }
                    });
                });
            });
            let h_link = host_for_cbs.clone();
            p.set_on_open_link(move |kind, prefer_pc, w, cx| {
                let h = h_link.clone();
                let p_l = pane_for_link.clone();
                let ws_l = ws_link.clone();
                w.defer(cx, move |w, cx| {
                    let live_dir = p_l.read(cx).session.dir.clone();
                    ws_l.update(cx, |ws, cx| {
                        ws.handle_terminal_link(&h, &live_dir, kind, prefer_pc, w, cx);
                    });
                });
            });
            let h_exit = host_for_cbs.clone();
            p.set_on_exit(move |exited_sid, cx| {
                ws_exit.update(cx, |ws, cx| {
                    ws.close_tabs_for_remote_exit(&h_exit, &exited_sid, cx);
                });
            });
            let h_alert = host_for_cbs.clone();
            p.set_on_alert(move |alert_sid, custom_body, cx| {
                let sess = pane_for_alert.read(cx).session.clone();
                let title = sess.display_title();
                let agent = sess.agent.clone();
                ws_alert.update(cx, |ws, cx| {
                    if let Some(nev) = ws.session_notifier.record_terminal_alert(
                        &h_alert,
                        &alert_sid,
                        &title,
                        &agent,
                        custom_body,
                        std::time::Instant::now(),
                    ) {
                        ws.emit_session_notification(&nev, cx);
                    }
                });
            });
            let h_input = host_for_cbs.clone();
            p.set_on_user_input(move |input_sid, submitted, cx| {
                ws_input.update(cx, |ws, _| {
                    ws.session_notifier.record_user_input(
                        &h_input,
                        &input_sid,
                        submitted,
                        std::time::Instant::now(),
                    );
                });
            });
            let h_hint = host_for_cbs;
            let sid_for_hint = sid.clone();
            p.set_on_file_hint(move |path, line, cx| {
                ws_hint.update(cx, |ws, cx| {
                    ws.handle_agent_file_hint(
                        h_hint.clone(),
                        sid_for_hint.clone(),
                        dir_for_hint.clone(),
                        path,
                        line,
                        cx,
                    );
                });
            });
        });
        let target = if into_other_block {
            1 - self.active_group
        } else {
            self.group_slot(GroupRole::Agent)
        };
        let idx = self.groups[target].tabs.len();
        self.groups[target].tabs.push(OpenTab {
            server_host: host,
            kind: TabKind::Terminal {
                session_id: sid,
                pane,
                visible: visible_flag,
                fallback_title,
            },
        });
        self.groups[target].active_idx = Some(idx);
        self.active_group = target;
        self.active_server = server_host.to_string();
        if self.code_window.is_none() && (into_other_block || !self.groups[1 - target].is_empty()) {
            self.split_open = true;
        }
        self.sync_explorer_to_session_tab(target, idx, cx);
        self.tab_anim_seqs[target] = self.tab_anim_seqs[target].wrapping_add(1);
        self.sync_dir_activity_watch(cx);
        cx.notify();
    }

    fn open_editor_tab(
        &mut self,
        server_host: &str,
        path: String,
        into_other_block: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = if into_other_block {
            FileOpenTarget::InlineSplit
        } else {
            FileOpenTarget::Default
        };
        self.open_editor_tab_with_target(server_host, path, target, Some(window), cx);
    }

    fn open_editor_tab_with_target(
        &mut self,
        server_host: &str,
        path: String,
        open_target: FileOpenTarget,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let want_window = resolve_file_open_in_window(
            open_target,
            self.settings.open_files_in_window,
            self.code_window.is_some(),
            self.code_window_opening,
        );
        if !want_window {
            self.transition_view_mode(ViewMode::Terminal, cx);
        }
        if self.agent_follow_tab.as_ref().is_some_and(|(h, p)| h == server_host && p == &path) {
            self.agent_follow_tab = None;
        }
        let code_slot = self.group_slot(GroupRole::Code);
        if let Some((g, idx)) = self.find_editor_tab(server_host, &path) {
            if want_window {
                let target_idx = if g == code_slot {
                    idx
                } else {
                    let tab = self.groups[g].tabs.remove(idx);
                    let len = self.groups[g].tabs.len();
                    adjust_active_on_close(&mut self.groups[g].active_idx, idx, len);
                    let new_idx = self.groups[code_slot].tabs.len();
                    self.groups[code_slot].tabs.push(tab);
                    new_idx
                };
                self.groups[code_slot].active_idx = Some(target_idx);
                self.tab_anim_seqs[code_slot] = self.tab_anim_seqs[code_slot].wrapping_add(1);
                if self.code_window.is_some() {
                    self.focus_code_window(cx);
                } else {
                    self.pop_out_code_window(cx);
                }
                cx.notify();
                return;
            }
            if open_target == FileOpenTarget::InlineSplit && self.code_window.is_some() && g == code_slot {
                self.dock_code_window(cx);
            }
            self.groups[g].active_idx = Some(idx);
            self.active_group = g;
            if open_target == FileOpenTarget::InlineSplit || !self.groups[1 - g].is_empty() {
                self.split_open = true;
            }
            if let Some(w) = window {
                self.groups[g].tabs[idx].focus(w, cx);
            }
            cx.notify();
            return;
        }
        let Some(client) = self.clients.get(server_host).cloned() else {
            return;
        };
        let rt_handle = self.rt.handle().clone();
        let host = server_host.to_string();
        let settings_snap = self.settings.clone();
        let pane = cx.new(|cx| {
            EditorPane::new(
                host.clone(),
                path.clone(),
                client,
                rt_handle,
                &settings_snap,
                cx,
            )
        });
        let ws_ctx = cx.entity().clone();
        let ws_toast = cx.entity().clone();
        let ws_pc = cx.entity().clone();
        let host_pc = host.clone();
        let path_pc = path.clone();
        let ed_for_ctx = pane.clone();
        pane.update(cx, |e, _| {
            e.set_on_context_menu(move |pos, w, cx| {
                let e_c = ed_for_ctx.clone();
                let ws_c = ws_ctx.clone();
                w.defer(cx, move |w, cx| {
                    ws_c.update(cx, |ws, cx| ws.show_editor_menu(e_c, pos, w, cx));
                });
            });
            e.set_on_toast(move |msg, is_err, cx| {
                let ws_t = ws_toast.clone();
                cx.spawn(async move |cx| {
                    let _ = ws_t.update(cx, |ws, cx| ws.show_toast(msg, is_err, cx));
                })
                .detach();
            });
            e.set_on_open_on_pc(move |w, cx| {
                let ws_o = ws_pc.clone();
                let h = host_pc.clone();
                let p = path_pc.clone();
                w.defer(cx, move |_, cx| {
                    ws_o.update(cx, |ws, cx| ws.open_file_on_pc(&h, p, cx));
                });
            });
        });
        if open_target == FileOpenTarget::InlineSplit && self.code_window.is_some() {
            self.dock_code_window(cx);
        }
        let target = if want_window {
            code_slot
        } else if open_target == FileOpenTarget::InlineSplit {
            1 - self.active_group
        } else {
            code_slot
        };
        let tab_flags = pane.read(cx).tab_flags();
        let idx = self.groups[target].tabs.len();
        self.groups[target].tabs.push(OpenTab {
            server_host: host,
            kind: TabKind::Editor {
                path,
                pane,
                tab_flags,
            },
        });
        self.groups[target].active_idx = Some(idx);
        self.tab_anim_seqs[target] = self.tab_anim_seqs[target].wrapping_add(1);
        if want_window {
            if self.code_window.is_some() {
                self.focus_code_window(cx);
            } else {
                self.pop_out_code_window(cx);
            }
            cx.notify();
            return;
        }
        self.active_group = target;
        if open_target == FileOpenTarget::InlineSplit || !self.groups[1 - target].is_empty() {
            self.split_open = true;
        }
        if let Some(w) = window {
            self.groups[target].tabs[idx].focus(w, cx);
        }
        cx.notify();
    }

    fn open_session_by_id(
        &mut self,
        server_host: &str,
        session_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sess = self
            .sessions_by_server
            .get(server_host)
            .and_then(|list| list.iter().find(|s| s.id == session_id))
            .cloned();
        if let Some(s) = sess {
            self.open_session_tab(server_host, s, false, cx);
            if let Some(tab) = self.active_tab() {
                tab.focus(window, cx);
            }
        }
    }

    fn send_close_session(&mut self, host: String, sid: String, cx: &mut Context<Self>) {
        let key = (host.clone(), sid.clone());
        self.closing_sessions
            .insert(key.clone(), std::time::Instant::now());
        if let Some(list) = self.sessions_by_server.get_mut(&host) {
            list.retain(|s| s.id != sid);
        }
        let Some(client) = self.clients.get(&host).cloned() else {
            self.closing_sessions.remove(&key);
            return;
        };
        let sid_req = sid.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.rt.spawn(async move {
            let mut res = client.close_session(&sid_req).await;
            if let Err(ref err) = res {
                let msg = err.to_string();
                if msg.contains("404") || msg.to_lowercase().contains("not found") {
                    res = Ok(());
                } else {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    res = client.close_session(&sid_req).await;
                    if let Err(ref err2) = res {
                        let msg2 = err2.to_string();
                        if msg2.contains("404") || msg2.to_lowercase().contains("not found") {
                            res = Ok(());
                        }
                    }
                }
            }
            let _ = tx.send(res.map_err(|e| e.to_string()));
        });
        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.await {
                let _ = this.update(cx, |ws, cx| match res {
                    Ok(()) => {
                        ws.show_toast("Terminated remote session", false, cx);
                    }
                    Err(err) => {
                        ws.closing_sessions.remove(&key);
                        ws.show_toast(format!("Failed to terminate session: {err}"), true, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn close_tabs_for_remote_exit(
        &mut self,
        server_host: &str,
        session_id: &str,
        cx: &mut Context<Self>,
    ) {
        let mut changed = false;
        for g_idx in 0..2 {
            while let Some(idx) = self.groups[g_idx]
                .tabs
                .iter()
                .position(|t| t.server_host == server_host && t.session_id() == Some(session_id))
            {
                self.groups[g_idx].tabs.remove(idx);
                let new_len = self.groups[g_idx].tabs.len();
                adjust_active_on_close(&mut self.groups[g_idx].active_idx, idx, new_len);
                changed = true;
            }
        }
        if let Some(list) = self.sessions_by_server.get_mut(server_host) {
            list.retain(|s| s.id != session_id);
        }
        if !changed {
            return;
        }
        for g_idx in 0..2 {
            if self.groups[g_idx].is_empty() && !self.groups[1 - g_idx].is_empty() {
                self.split_open = false;
                self.active_group = 1 - g_idx;
                break;
            }
        }
        self.sync_explorer_to_active_session(cx);
        self.sync_dir_activity_watch(cx);
        crate::trim_process_memory();
        cx.notify();
    }

    fn show_confirm_modal(
        &mut self,
        modal: ConfirmModal,
        window: Option<&Window>,
        cx: &mut Context<Self>,
    ) {
        self.context_menu.close();
        self.context_menu_window = None;
        self.confirm_modal = Some(modal);
        self.confirm_modal_window = window.map(|w| w.window_handle());
        cx.notify();
    }

    fn dismiss_confirm_modal(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        self.confirm_modal = None;
        self.confirm_modal_window = None;
        if let Some(w) = window {
            self.restore_focus(w, cx);
        }
        cx.notify();
    }

    fn save_and_close_dirty_tabs(
        &mut self,
        action: ConfirmAction,
        window: Option<&Window>,
        cx: &mut Context<Self>,
    ) {
        let mut dirty_panes: Vec<Entity<EditorPane>> = Vec::new();
        let target_tab_identity: Option<(usize, String, String)> = match &action {
            ConfirmAction::CloseTab { group_idx, tab_idx } => {
                if let Some(tab) = self.groups.get(*group_idx).and_then(|g| g.tabs.get(*tab_idx)) {
                    if let Some(ed) = tab.editor_pane() {
                        if ed.read(cx).dirty {
                            dirty_panes.push(ed);
                        }
                    }
                    tab.editor_path()
                        .map(|p| (*group_idx, tab.server_host.clone(), p.to_string()))
                } else {
                    None
                }
            }
            ConfirmAction::CloseOtherTabs { group_idx, keep_idx } => {
                if let Some(group) = self.groups.get(*group_idx) {
                    for (i, tab) in group.tabs.iter().enumerate() {
                        if i == *keep_idx {
                            continue;
                        }
                        if let Some(ed) = tab.editor_pane() {
                            if ed.read(cx).dirty {
                                dirty_panes.push(ed);
                            }
                        }
                    }
                    group
                        .tabs
                        .get(*keep_idx)
                        .and_then(|t| t.editor_path().or(t.session_id()).map(|k| (*group_idx, t.server_host.clone(), k.to_string())))
                } else {
                    None
                }
            }
            ConfirmAction::CloseAllTabs { group_idx } => {
                if let Some(group) = self.groups.get(*group_idx) {
                    for tab in &group.tabs {
                        if let Some(ed) = tab.editor_pane() {
                            if ed.read(cx).dirty {
                                dirty_panes.push(ed);
                            }
                        }
                    }
                }
                None
            }
            _ => return,
        };

        for ed in &dirty_panes {
            ed.update(cx, |e, cx| e.save(false, cx));
        }
        let win_handle = window.map(|w| w.window_handle());
        cx.spawn(async move |this, cx| {
            // Wait until every initiated save finishes (up to 15s) before closing saved tabs.
            for _ in 0..375 {
                cx.background_executor()
                    .timer(Duration::from_millis(40))
                    .await;
                let still_saving = cx
                    .update(|cx| dirty_panes.iter().any(|ed| ed.read(cx).saving))
                    .unwrap_or(false);
                if !still_saving {
                    break;
                }
            }
            let _ = this.update(cx, |ws, cx| {
                let any_failed = dirty_panes.iter().any(|ed| ed.read(cx).dirty);
                match action {
                    ConfirmAction::CloseTab { group_idx, tab_idx } => {
                        if any_failed {
                            return;
                        }
                        let resolved = target_tab_identity
                            .as_ref()
                            .and_then(|(_, h, p)| ws.find_editor_tab(h, p))
                            .unwrap_or((group_idx, tab_idx));
                        ws.close_tab_force(resolved.0, resolved.1, None, cx);
                    }
                    ConfirmAction::CloseOtherTabs { group_idx, keep_idx } => {
                        if !any_failed {
                            let resolved_keep = target_tab_identity
                                .as_ref()
                                .and_then(|(g, h, key)| {
                                    ws.groups.get(*g).and_then(|grp| {
                                        grp.tabs.iter().position(|t| {
                                            t.server_host == *h
                                                && (t.editor_path() == Some(key.as_str())
                                                    || t.session_id() == Some(key.as_str()))
                                        })
                                    })
                                })
                                .unwrap_or(keep_idx);
                            ws.close_other_tabs_force(group_idx, resolved_keep, None, cx);
                        }
                    }
                    ConfirmAction::CloseAllTabs { group_idx } => {
                        if !any_failed {
                            ws.close_all_tabs_force(group_idx, None, cx);
                        }
                    }
                    _ => {}
                }
            });
            if let Some(wh) = win_handle {
                let _ = wh.update(cx, |_, w, app_cx| {
                    if let Some(ent) = this.upgrade() {
                        ent.read(app_cx).restore_focus(w, app_cx);
                    }
                });
            }
        })
        .detach();
    }

    fn confirm_modal_primary(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let Some(modal) = self.confirm_modal.take() else {
            return;
        };
        self.confirm_modal_window = None;
        match modal.action {
            ConfirmAction::CloseTab { .. }
            | ConfirmAction::CloseOtherTabs { .. }
            | ConfirmAction::CloseAllTabs { .. } => {
                // Primary action for dirty tabs is safe "Save & Close".
                self.save_and_close_dirty_tabs(modal.action, window.as_deref(), cx);
            }
            ConfirmAction::DeleteFile {
                server_host,
                path,
                is_dir,
            } => {
                self.delete_file_confirmed(&server_host, path, is_dir, cx);
            }
            ConfirmAction::KillSession {
                server_host,
                session_id,
            } => {
                self.close_remote_session_force(server_host, session_id, cx);
            }
            ConfirmAction::AccessKick { host, id } => {
                self.execute_access_kick(host, id, cx);
            }
            ConfirmAction::AccessRotate { host, id } => {
                self.execute_access_rotate(host, id, cx);
            }
            ConfirmAction::AccessDelete { host, id } => {
                self.execute_access_delete(host, id, cx);
            }
            ConfirmAction::RemoveServer { host } => {
                self.remove_server(host, cx);
            }
            ConfirmAction::ResetSettings => {
                self.reset_settings_to_defaults(cx);
            }
            ConfirmAction::RestartForUpdate => {
                self.restart_for_update_force(cx);
            }
        }
        if let Some(w) = window {
            self.restore_focus(w, cx);
        }
        cx.notify();
    }

    fn confirm_modal_secondary(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let Some(modal) = self.confirm_modal.take() else {
            return;
        };
        self.confirm_modal_window = None;
        match modal.action {
            ConfirmAction::CloseTab { group_idx, tab_idx } => {
                self.close_tab_force(group_idx, tab_idx, window, cx);
            }
            ConfirmAction::CloseOtherTabs { group_idx, keep_idx } => {
                self.close_other_tabs_force(group_idx, keep_idx, window, cx);
            }
            ConfirmAction::CloseAllTabs { group_idx } => {
                self.close_all_tabs_force(group_idx, window, cx);
            }
            _ => {
                if let Some(w) = window {
                    self.restore_focus(w, cx);
                }
                cx.notify();
            }
        }
    }

    fn close_tab(
        &mut self,
        group_idx: usize,
        tab_idx: usize,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if group_idx >= 2 || tab_idx >= self.groups[group_idx].tabs.len() {
            return;
        }
        if let Some(ed) = self.groups[group_idx].tabs[tab_idx].editor_pane() {
            let er = ed.read(cx);
            if er.dirty {
                let fname = er.file_name();
                self.show_confirm_modal(
                    ConfirmModal {
                        title: format!("Unsaved changes in {fname}"),
                        detail: "Save your changes before closing this tab, or discard them.".into(),
                        confirm_label: "Save & Close",
                        secondary_label: Some("Discard Changes"),
                        danger: false,
                        action: ConfirmAction::CloseTab { group_idx, tab_idx },
                    },
                    window.as_deref(),
                    cx,
                );
                return;
            }
        }
        self.close_tab_force(group_idx, tab_idx, window, cx);
    }

    fn close_tab_force(
        &mut self,
        group_idx: usize,
        tab_idx: usize,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if group_idx >= 2 || tab_idx >= self.groups[group_idx].tabs.len() {
            return;
        }
        let removed = self.groups[group_idx].tabs.remove(tab_idx);
        // Closing a tab only detaches the tab; keep the remote session alive in the sidebar
        // and prevent the next session poll from auto-reopening it.
        self.auto_opened_servers.insert(removed.server_host);
        let new_len = self.groups[group_idx].tabs.len();
        adjust_active_on_close(&mut self.groups[group_idx].active_idx, tab_idx, new_len);
        let code_slot = self.group_slot(GroupRole::Code);
        if self.code_window.is_some() && group_idx == code_slot {
            if self.groups[code_slot].is_empty() {
                self.dock_code_window(cx);
                let main_win = self.main_window;
                cx.spawn(async move |_, cx| {
                    let _ = cx.update(|cx| {
                        let _ = main_win.update(cx, |_, w, _| w.activate_window());
                    });
                })
                .detach();
            } else if let Some(w) = window {
                if let Some(tab) = self.groups[code_slot].active_tab() {
                    tab.focus(w, cx);
                }
            }
            cx.notify();
            return;
        }
        if self.groups[group_idx].is_empty() && !self.groups[1 - group_idx].is_empty() {
            self.split_open = false;
            self.active_group = 1 - group_idx;
        }
        self.sync_explorer_to_active_session(cx);
        self.sync_dir_activity_watch(cx);
        if let Some(w) = window {
            self.restore_focus(w, cx);
        }
        crate::trim_process_memory();
        cx.notify();
    }

    fn close_other_tabs(
        &mut self,
        group_idx: usize,
        keep_idx: usize,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if group_idx >= 2 || keep_idx >= self.groups[group_idx].tabs.len() {
            return;
        }
        let dirty_count = self.groups[group_idx]
            .tabs
            .iter()
            .enumerate()
            .filter(|(i, t)| *i != keep_idx && t.editor_pane().is_some_and(|e| e.read(cx).dirty))
            .count();
        if dirty_count > 0 {
            let noun = if dirty_count == 1 { "tab" } else { "tabs" };
            self.show_confirm_modal(
                ConfirmModal {
                    title: format!("Unsaved changes in {dirty_count} other {noun}"),
                    detail: "Save changes in those tabs before closing them, or discard all unsaved edits.".into(),
                    confirm_label: "Save & Close",
                    secondary_label: Some("Discard Changes"),
                    danger: false,
                    action: ConfirmAction::CloseOtherTabs { group_idx, keep_idx },
                },
                window.as_deref(),
                cx,
            );
            return;
        }
        self.close_other_tabs_force(group_idx, keep_idx, window, cx);
    }

    fn close_other_tabs_force(
        &mut self,
        group_idx: usize,
        keep_idx: usize,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if group_idx >= 2 || keep_idx >= self.groups[group_idx].tabs.len() {
            return;
        }
        let kept = self.groups[group_idx].tabs.remove(keep_idx);
        let removed: Vec<OpenTab> = self.groups[group_idx].tabs.drain(..).collect();
        for tab in removed {
            self.auto_opened_servers.insert(tab.server_host);
        }
        self.groups[group_idx].tabs.push(kept);
        self.groups[group_idx].active_idx = Some(0);
        self.sync_explorer_to_active_session(cx);
        self.sync_dir_activity_watch(cx);
        if let Some(w) = window {
            self.restore_focus(w, cx);
        }
        crate::trim_process_memory();
        cx.notify();
    }

    fn close_all_tabs(
        &mut self,
        group_idx: usize,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if group_idx >= 2 {
            return;
        }
        let dirty_count = self.groups[group_idx]
            .tabs
            .iter()
            .filter(|t| t.editor_pane().is_some_and(|e| e.read(cx).dirty))
            .count();
        if dirty_count > 0 {
            let noun = if dirty_count == 1 { "tab" } else { "tabs" };
            self.show_confirm_modal(
                ConfirmModal {
                    title: format!("Unsaved changes in {dirty_count} {noun}"),
                    detail: "Save all modified files before closing these tabs, or discard all unsaved edits.".into(),
                    confirm_label: "Save & Close",
                    secondary_label: Some("Discard Changes"),
                    danger: false,
                    action: ConfirmAction::CloseAllTabs { group_idx },
                },
                window.as_deref(),
                cx,
            );
            return;
        }
        self.close_all_tabs_force(group_idx, window, cx);
    }

    fn close_all_tabs_force(
        &mut self,
        group_idx: usize,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if group_idx >= 2 {
            return;
        }
        let removed: Vec<OpenTab> = self.groups[group_idx].tabs.drain(..).collect();
        for tab in removed {
            self.auto_opened_servers.insert(tab.server_host);
        }
        self.groups[group_idx].active_idx = None;
        let code_slot = self.group_slot(GroupRole::Code);
        if self.code_window.is_some() && group_idx == code_slot {
            self.dock_code_window(cx);
            let main_win = self.main_window;
            cx.spawn(async move |_, cx| {
                let _ = cx.update(|cx| {
                    let _ = main_win.update(cx, |_, w, _| w.activate_window());
                });
            })
            .detach();
            cx.notify();
            return;
        }
        if !self.groups[1 - group_idx].is_empty() {
            self.split_open = false;
            self.active_group = 1 - group_idx;
        }
        self.sync_explorer_to_active_session(cx);
        self.sync_dir_activity_watch(cx);
        if let Some(w) = window {
            self.restore_focus(w, cx);
        }
        crate::trim_process_memory();
        cx.notify();
    }

    fn focused_group_slot(&self, window: &Window, cx: &App) -> usize {
        for slot in [self.active_group, 1 - self.active_group] {
            if let Some(tab) = self.groups[slot].active_tab() {
                if tab.is_focused(window, cx) {
                    return slot;
                }
            }
        }
        self.active_group
    }

    /// Keeps Explorer's File Tree aligned with the active session tab's `(server_host, dir)`.
    fn sync_explorer_to_session_tab(&mut self, slot: usize, idx: usize, cx: &mut Context<Self>) {
        let Some(tab) = self.groups.get(slot).and_then(|g| g.tabs.get(idx)) else {
            return;
        };
        let Some(pane) = tab.terminal_pane() else {
            return;
        };
        let (host, dir) = {
            let p = pane.read(cx);
            (p.server_host.clone(), p.session.dir.clone())
        };
        if host.is_empty() {
            return;
        }
        self.active_server = host.clone();
        if !self.settings.show_files_in_explorer || dir.is_empty() {
            return;
        }
        let norm_cur = self.file_tree.root_path.trim_end_matches('/');
        let norm_new = dir.trim_end_matches('/');
        if self.file_tree.server_host != host || norm_cur != norm_new {
            self.open_tree_root(&host, &dir, cx);
        }
    }

    fn sync_explorer_to_active_session(&mut self, cx: &mut Context<Self>) {
        for slot in [self.active_group, 1 - self.active_group] {
            if let Some(idx) = self.groups[slot].active_idx {
                if self.groups[slot]
                    .tabs
                    .get(idx)
                    .and_then(|t| t.terminal_pane())
                    .is_some()
                {
                    self.sync_explorer_to_session_tab(slot, idx, cx);
                    return;
                }
            }
        }
    }

    fn activate_tab_in_group(
        &mut self,
        slot: usize,
        idx: usize,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if self.groups.get(slot).and_then(|g| g.tabs.get(idx)).is_none() {
            return;
        }
        self.context_menu.close();
        self.transition_view_mode(ViewMode::Terminal, cx);
        self.active_group = slot;
        self.groups[slot].active_idx = Some(idx);
        self.tab_anim_seqs[slot] = self.tab_anim_seqs[slot].wrapping_add(1);
        if let Some(w) = window {
            self.groups[slot].tabs[idx].focus(w, cx);
        }
        self.sync_explorer_to_session_tab(slot, idx, cx);
        self.sync_dir_activity_watch(cx);
        cx.notify();
    }

    fn switch_tab_relative(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let cur_group = self.focused_group_slot(window, cx);
        let cur_idx = self.groups[cur_group].active_idx;
        let lengths = [self.groups[0].tabs.len(), self.groups[1].tabs.len()];
        let single_slot = self.visible_single_slot();
        if let Some((slot, idx)) = step_tab_slot(
            lengths,
            self.split_open,
            single_slot,
            cur_group,
            cur_idx,
            delta,
        ) {
            self.activate_tab_in_group(slot, idx, Some(window), cx);
        }
    }

    fn switch_tab_index(&mut self, target_idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        let lengths = [self.groups[0].tabs.len(), self.groups[1].tabs.len()];
        let single_slot = self.visible_single_slot();
        if let Some((slot, idx)) = nth_tab_slot(lengths, self.split_open, single_slot, target_idx) {
            self.activate_tab_in_group(slot, idx, Some(window), cx);
        }
    }

    fn close_focused_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let slot = self.focused_group_slot(window, cx);
        if let Some(idx) = self.groups[slot].active_idx {
            self.active_group = slot;
            self.close_tab(slot, idx, Some(window), cx);
        }
    }

    fn show_toast(&mut self, msg: impl Into<String>, is_err: bool, cx: &mut Context<Self>) {
        let tone = if is_err {
            ToastTone::Error
        } else {
            ToastTone::Success
        };
        let eyebrow = if is_err { "ERROR" } else { "SRV" };
        let ttl = if is_err { 4400 } else { 2900 };
        self.push_toast(tone, eyebrow.into(), msg.into(), None, None, ttl, cx);
    }

    #[allow(clippy::too_many_arguments)]
    fn push_toast(
        &mut self,
        tone: ToastTone,
        eyebrow: String,
        title: String,
        detail: Option<String>,
        target_session: Option<(String, String)>,
        ttl_ms: u64,
        cx: &mut Context<Self>,
    ) {
        self.push_toast_inner(tone, eyebrow, title, detail, target_session, false, ttl_ms, cx);
    }

    #[allow(clippy::too_many_arguments)]
    fn push_toast_inner(
        &mut self,
        tone: ToastTone,
        eyebrow: String,
        title: String,
        detail: Option<String>,
        target_session: Option<(String, String)>,
        restart_on_click: bool,
        ttl_ms: u64,
        cx: &mut Context<Self>,
    ) {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let id = self.toast_seq;
        self.toasts.push(ToastCardData {
            id,
            tone,
            eyebrow,
            title,
            detail,
            ttl_ms,
            exiting: false,
            target_session,
            restart_on_click,
        });
        while self.toasts.len() > 3 {
            self.toasts.remove(0);
        }
        cx.notify();

        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(ttl_ms))
                .await;
            while notification_overlay::is_toast_hovered(id) {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
            }
            let _ = this.update(cx, |ws, cx| {
                ws.dismiss_toast(id, cx);
            });
        })
        .detach();
    }

    fn dismiss_toast(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(item) = self.toasts.iter_mut().find(|t| t.id == id) else {
            return;
        };
        if item.exiting {
            return;
        }
        item.exiting = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(180))
                .await;
            let _ = this.update(cx, |ws, cx| {
                let before = ws.toasts.len();
                ws.toasts.retain(|t| t.id != id);
                if ws.toasts.len() != before {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn jump_to_notification_session(
        &mut self,
        host: &str,
        session_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.transition_view_mode(ViewMode::Terminal, cx);
        for slot in 0..2 {
            if let Some(idx) = self.groups[slot]
                .tabs
                .iter()
                .position(|t| t.server_host == host && t.session_id() == Some(session_id))
            {
                self.activate_tab_in_group(slot, idx, Some(window), cx);
                return;
            }
        }
        if let Some(sess) = self
            .sessions_by_server
            .get(host)
            .and_then(|list| list.iter().find(|s| s.id == session_id))
            .cloned()
        {
            self.active_server = host.to_string();
            self.open_session_tab(host, sess, false, cx);
            if let Some(tab) = self.active_tab() {
                tab.focus(window, cx);
            }
            cx.notify();
        }
    }

    fn set_qr_copied(&mut self, key: String, cx: &mut Context<Self>) {
        self.qr_copied_key = Some(key.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1800))
                .await;
            let _ = this.update(cx, |ws, cx| {
                if ws.qr_copied_key.as_deref() == Some(key.as_str()) {
                    ws.qr_copied_key = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn copy_to_clipboard(&mut self, label: &str, text: &str, cx: &mut Context<Self>) {
        clipboard::copy_text_to_system(text.to_string(), cx);
        self.show_toast(format!("Copied {label}"), false, cx);
    }

    fn refresh_tree_parent(&mut self, host: &str, dir: &str, cx: &mut Context<Self>) {
        if dir == self.file_tree.root_path || self.file_tree.root_path.is_empty() {
            self.load_tree_root(host, dir, cx);
        } else {
            self.file_tree.expanded.insert(dir.to_string());
            self.load_tree_dir(host, dir, cx);
        }
    }

    fn reveal_in_explorer(&mut self, host: &str, path: &str, cx: &mut Context<Self>) {
        let parent = path
            .rsplit_once('/')
            .map(|(p, _)| if p.is_empty() { "/" } else { p })
            .unwrap_or("~");
        self.sidebar_open = true;
        self.files_expanded = true;
        self.settings.show_files_in_explorer = true;
        self.file_tree.selected = Some(path.to_string());
        self.open_tree_root(host, parent, cx);
        cx.notify();
    }

    fn open_file_prompt(
        &mut self,
        server_host: String,
        kind: FilePromptKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let initial = match &kind {
            FilePromptKind::NewFile { .. } | FilePromptKind::NewFolder { .. } => String::new(),
            FilePromptKind::Rename { old_path } => old_path
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or("")
                .to_string(),
        };
        let placeholder = match &kind {
            FilePromptKind::NewFile { .. } => "filename.rs",
            FilePromptKind::NewFolder { .. } => "folder-name",
            FilePromptKind::Rename { .. } => "new-name",
        };
        self.file_prompt_modal.open = true;
        self.file_prompt_modal.server_host = server_host;
        self.file_prompt_modal.kind = kind;
        self.file_prompt_modal.submitting = false;
        self.file_prompt_modal.error = None;
        self.file_prompt_modal.input.update(cx, |i, cx| {
            i.placeholder = placeholder.into();
            i.set_value(initial, cx);
        });
        self.file_prompt_modal
            .input
            .read(cx)
            .focus_handle
            .focus(window);
        cx.notify();
    }

    fn submit_file_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_prompt_modal.submitting {
            return;
        }
        let raw_name = self.file_prompt_modal.input.read(cx).value.trim().to_string();
        if raw_name.is_empty() || raw_name == "." || raw_name == ".." || raw_name.contains('/') {
            self.file_prompt_modal.error =
                Some("Enter a valid name without path separators".into());
            cx.notify();
            return;
        }
        let host = self.file_prompt_modal.server_host.clone();
        let Some(client) = self.clients.get(&host).cloned() else {
            self.file_prompt_modal.error = Some("Server client unavailable".into());
            cx.notify();
            return;
        };
        self.file_prompt_modal.submitting = true;
        self.file_prompt_modal.error = None;
        cx.notify();

        let kind = self.file_prompt_modal.kind.clone();
        let win_handle = window.window_handle();

        match kind {
            FilePromptKind::NewFile { dir } => {
                let full = file_tree::join_remote_path(&dir, &raw_name);
                let full_req = full.clone();
                let (tx, rx) = tokio::sync::oneshot::channel();
                self.rt.spawn(async move {
                    let _ = tx.send(
                        client
                            .write_file(&full_req, "", 0)
                            .await
                            .map(|_| ())
                            .map_err(|e| e.to_string()),
                    );
                });
                let ws_entity = cx.entity().clone();
                cx.spawn(async move |this, cx| {
                    if let Ok(res) = rx.await {
                        let mut should_open = false;
                        let _ = this.update(cx, |ws, cx| {
                            ws.file_prompt_modal.submitting = false;
                            match res {
                                Ok(()) => {
                                    ws.file_prompt_modal.open = false;
                                    ws.file_tree.selected = Some(full.clone());
                                    ws.refresh_tree_parent(&host, &dir, cx);
                                    ws.show_toast(format!("Created {raw_name}"), false, cx);
                                    should_open = true;
                                }
                                Err(e) => ws.file_prompt_modal.error = Some(e),
                            }
                            cx.notify();
                        });
                        if should_open {
                            let _ = win_handle.update(cx, |_, window, app_cx| {
                                ws_entity.update(app_cx, |ws, cx| {
                                    ws.open_editor_tab(&host, full.clone(), false, window, cx);
                                });
                            });
                        }
                    }
                })
                .detach();
            }
            FilePromptKind::NewFolder { dir } => {
                let full = file_tree::join_remote_path(&dir, &raw_name);
                let full_req = full.clone();
                let (tx, rx) = tokio::sync::oneshot::channel();
                self.rt.spawn(async move {
                    let _ = tx.send(
                        client
                            .create_dir("local", &full_req)
                            .await
                            .map(|_| ())
                            .map_err(|e| e.to_string()),
                    );
                });
                cx.spawn(async move |this, cx| {
                    if let Ok(res) = rx.await {
                        let _ = this.update(cx, |ws, cx| {
                            ws.file_prompt_modal.submitting = false;
                            match res {
                                Ok(()) => {
                                    ws.file_prompt_modal.open = false;
                                    ws.file_tree.selected = Some(full.clone());
                                    ws.refresh_tree_parent(&host, &dir, cx);
                                    ws.show_toast(format!("Created folder {raw_name}"), false, cx);
                                }
                                Err(e) => ws.file_prompt_modal.error = Some(e),
                            }
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
            FilePromptKind::Rename { old_path } => {
                let parent = old_path
                    .trim_end_matches('/')
                    .rsplit_once('/')
                    .map(|(p, _)| if p.is_empty() { "/" } else { p })
                    .unwrap_or("~")
                    .to_string();
                let new_path = file_tree::join_remote_path(&parent, &raw_name);
                if new_path == old_path {
                    self.file_prompt_modal.submitting = false;
                    self.file_prompt_modal.open = false;
                    cx.notify();
                    return;
                }
                let old_req = old_path.clone();
                let new_req = new_path.clone();
                let (tx, rx) = tokio::sync::oneshot::channel();
                self.rt.spawn(async move {
                    let _ = tx.send(
                        client
                            .rename_file(&old_req, &new_req)
                            .await
                            .map_err(|e| e.to_string()),
                    );
                });
                cx.spawn(async move |this, cx| {
                    if let Ok(res) = rx.await {
                        let _ = this.update(cx, |ws, cx| {
                            ws.file_prompt_modal.submitting = false;
                            match res {
                                Ok(()) => {
                                    ws.file_prompt_modal.open = false;
                                    // Update any open editor tab referencing this file.
                                    for group in &mut ws.groups {
                                        for tab in &mut group.tabs {
                                            if tab.server_host == host {
                                                if let TabKind::Editor { path, pane, .. } = &mut tab.kind
                                                {
                                                    if *path == old_path {
                                                        *path = new_path.clone();
                                                        pane.update(cx, |ed, cx| {
                                                            ed.rename_path(new_path.clone(), cx);
                                                        });
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    ws.file_tree.selected = Some(new_path.clone());
                                    ws.refresh_tree_parent(&host, &parent, cx);
                                    ws.show_toast(format!("Renamed to {raw_name}"), false, cx);
                                }
                                Err(e) => ws.file_prompt_modal.error = Some(e),
                            }
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
        }
    }

    fn duplicate_file(&mut self, server_host: &str, src_path: String, cx: &mut Context<Self>) {
        let Some(client) = self.clients.get(server_host).cloned() else {
            return;
        };
        let host = server_host.to_string();
        let (parent, name) = match src_path.rsplit_once('/') {
            Some((p, n)) => (if p.is_empty() { "/" } else { p }.to_string(), n.to_string()),
            None => ("~".to_string(), src_path.clone()),
        };
        let copy_name = match name.rsplit_once('.') {
            Some((stem, ext)) if !stem.is_empty() => format!("{stem}.copy.{ext}"),
            _ => format!("{name}.copy"),
        };
        let dst_path = file_tree::join_remote_path(&parent, &copy_name);
        let dst_req = dst_path.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.rt.spawn(async move {
            let res = match client.preview_file(&src_path).await {
                Ok(prev) if prev.binary => Err("Cannot duplicate binary file in place".into()),
                Ok(prev) => client
                    .write_file(&dst_req, &prev.content, 0)
                    .await
                    .map(|_| ())
                    .map_err(|e| e.to_string()),
                Err(e) => Err(e.to_string()),
            };
            let _ = tx.send(res);
        });
        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.await {
                let _ = this.update(cx, |ws, cx| match res {
                    Ok(()) => {
                        ws.file_tree.selected = Some(dst_path.clone());
                        ws.refresh_tree_parent(&host, &parent, cx);
                        ws.show_toast(format!("Duplicated to {copy_name}"), false, cx);
                    }
                    Err(e) => ws.show_toast(format!("Duplicate failed: {e}"), true, cx),
                });
            }
        })
        .detach();
    }

    fn toggle_split(&mut self, cx: &mut Context<Self>) {
        if self.code_window.is_some() {
            self.dock_code_window(cx);
            return;
        }
        self.split_open = !self.split_open;
        self.view_anim_seq = self.view_anim_seq.wrapping_add(1);
        cx.notify();
    }

    fn code_window_title(&self, cx: &App) -> String {
        let code_slot = self.group_slot(GroupRole::Code);
        let name = self.groups[code_slot]
            .active_tab()
            .and_then(|t| t.editor_pane())
            .map(|e| e.read(cx).file_name());
        format_code_window_title(name.as_deref())
    }

    fn focus_code_window(&self, cx: &mut Context<Self>) {
        let Some(handle) = self.code_window else {
            return;
        };
        let ws = cx.entity().clone();
        cx.spawn(async move |_, cx| {
            let _ = cx.update(|cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    window.activate_window();
                    let active_tab = {
                        let r = ws.read(cx);
                        let slot = r.group_slot(GroupRole::Code);
                        r.groups[slot].active_tab().and_then(|t| t.editor_pane())
                    };
                    if let Some(ed) = active_tab {
                        ed.read(cx).focus_handle.focus(window);
                    }
                });
            });
        })
        .detach();
    }

    fn pop_out_code_window(&mut self, cx: &mut Context<Self>) {
        if self.code_window.is_some() {
            self.focus_code_window(cx);
            return;
        }
        if self.code_window_opening {
            return;
        }
        let code_slot = self.group_slot(GroupRole::Code);
        if self.groups[code_slot].is_empty() {
            self.show_toast("Open a file first to pop out File View", false, cx);
            return;
        }
        self.code_window_opening = true;
        let agent_slot = self.group_slot(GroupRole::Agent);
        self.split_open = false;
        self.active_group = agent_slot;
        self.context_menu.close();
        self.context_menu_window = None;
        let title = self.code_window_title(cx);
        let ws_entity = cx.entity().clone();
        cx.spawn(async move |this, cx| {
            let _ = cx.update(|cx| {
                if this.upgrade().is_some_and(|e| e.read(cx).code_window.is_some()) {
                    if let Some(ent) = this.upgrade() {
                        ent.update(cx, |ws, _| ws.code_window_opening = false);
                    }
                    return;
                }
                let bounds = Bounds::centered(None, size(px(1400.0), px(880.0)), cx);
                let ws_for_view = ws_entity.clone();
                let ws_for_close = ws_entity.downgrade();
                let title_for_view = title.clone();
                let opened = cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Maximized(bounds)),
                        titlebar: Some(TitlebarOptions {
                            title: Some(title.into()),
                            appears_transparent: false,
                            traffic_light_position: None,
                        }),
                        app_id: Some("srv-desktop".into()),
                        focus: true,
                        show: true,
                        ..Default::default()
                    },
                    move |window, cx| {
                        window.on_window_should_close(cx, move |_, cx| {
                            if let Some(ent) = ws_for_close.upgrade() {
                                ent.update(cx, |ws, cx| {
                                    let dock_tabs = !ws.settings.open_files_in_window;
                                    ws.on_code_window_closed(dock_tabs, cx);
                                });
                            }
                            true
                        });
                        let view = cx.new(|cx| CodeWindow::new(ws_for_view.clone(), title_for_view, cx));
                        let active_ed = {
                            let r = ws_for_view.read(cx);
                            let slot = r.group_slot(GroupRole::Code);
                            r.groups[slot].active_tab().and_then(|t| t.editor_pane())
                        };
                        if let Some(ed) = active_ed {
                            ed.read(cx).focus_handle.focus(window);
                        }
                        view
                    },
                );
                if let Ok(handle) = opened {
                    crate::window_icon::apply();
                    if let Some(ent) = this.upgrade() {
                        ent.update(cx, |ws, cx| {
                            ws.code_window_opening = false;
                            ws.code_window = Some(handle);
                            ws.split_open = false;
                            ws.active_group = ws.group_slot(GroupRole::Agent);
                            cx.notify();
                        });
                    }
                } else if let Some(ent) = this.upgrade() {
                    ent.update(cx, |ws, _| ws.code_window_opening = false);
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn dock_code_window(&mut self, cx: &mut Context<Self>) {
        let handle = self.code_window.take();
        self.on_code_window_closed(true, cx);
        if let Some(h) = handle {
            cx.spawn(async move |_, cx| {
                let _ = cx.update(|cx| {
                    let _ = h.update(cx, |_, window, _| window.remove_window());
                });
            })
            .detach();
        }
    }

    fn on_code_window_closed(&mut self, dock_tabs: bool, cx: &mut Context<Self>) {
        self.code_window = None;
        self.code_window_opening = false;
        if self.context_menu_window != Some(self.main_window) {
            self.context_menu.close();
            self.context_menu_window = None;
        }
        let code_slot = self.group_slot(GroupRole::Code);
        let agent_slot = self.group_slot(GroupRole::Agent);
        let has_dirty = self.groups[code_slot]
            .tabs
            .iter()
            .any(|t| t.editor_pane().is_some_and(|e| e.read(cx).dirty));
        if !dock_tabs && !has_dirty {
            self.groups[code_slot].tabs.clear();
            self.groups[code_slot].active_idx = None;
            self.active_group = agent_slot;
            self.split_open = false;
            crate::trim_process_memory();
            cx.notify();
            return;
        }
        if !self.groups[code_slot].is_empty() {
            self.active_group = code_slot;
            self.split_open = !self.groups[agent_slot].is_empty();
        } else {
            self.active_group = agent_slot;
            self.split_open = false;
        }
        crate::trim_process_memory();
        cx.notify();
    }

    fn toggle_code_window(&mut self, cx: &mut Context<Self>) {
        if self.code_window.is_some() {
            self.dock_code_window(cx);
        } else {
            self.pop_out_code_window(cx);
        }
    }

    fn load_tree_root(&mut self, server_host: &str, path: &str, cx: &mut Context<Self>) {
        self.load_tree_root_inner(server_host, path, false, false, cx);
    }

    fn open_tree_root(&mut self, server_host: &str, path: &str, cx: &mut Context<Self>) {
        self.load_tree_root_inner(server_host, path, true, false, cx);
    }

    fn load_tree_root_inner(
        &mut self,
        server_host: &str,
        path: &str,
        record_recent: bool,
        notify_toast: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.clients.get(server_host).cloned() else {
            let msg = "Select an HTTPS node to browse files";
            self.file_tree.error = Some(msg.into());
            if notify_toast {
                self.show_toast(msg, true, cx);
            }
            cx.notify();
            return;
        };
        let host = server_host.to_string();
        let req_path = path.to_string();
        let req_path_toast = req_path.clone();
        let hidden = self.file_tree.show_hidden;
        self.file_tree.loading.insert(req_path.clone());
        self.file_tree.error = None;
        cx.notify();

        let (tx, rx) = tokio::sync::oneshot::channel();
        self.rt.spawn(async move {
            let _ = tx.send(client.list_files(&req_path, hidden).await.map_err(|e| e.to_string()));
        });
        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.await {
                let _ = this.update(cx, |ws, cx| {
                    match res {
                        Ok(listing) => {
                            let canonical = listing.path.clone();
                            ws.file_tree.apply_root_listing(&host, listing);
                            if record_recent {
                                ws.record_recent_dir(&host, &canonical);
                            }
                            if notify_toast {
                                ws.show_toast(format!("Opened {canonical}"), false, cx);
                            }
                        }
                        Err(e) => {
                            ws.file_tree.loading.clear();
                            ws.file_tree.error = Some(e.clone());
                            if notify_toast {
                                ws.show_toast(format!("Cannot open {req_path_toast}: {e}"), true, cx);
                            }
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn load_tree_dir(&mut self, server_host: &str, dir_path: &str, cx: &mut Context<Self>) {
        let Some(client) = self.clients.get(server_host).cloned() else {
            return;
        };
        let req_path = dir_path.to_string();
        let hidden = self.file_tree.show_hidden;
        self.file_tree.loading.insert(req_path.clone());
        cx.notify();

        let (tx, rx) = tokio::sync::oneshot::channel();
        let req_clone = req_path.clone();
        self.rt.spawn(async move {
            let _ = tx.send(
                client
                    .list_files(&req_clone, hidden)
                    .await
                    .map_err(|e| e.to_string()),
            );
        });
        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.await {
                let _ = this.update(cx, |ws, cx| {
                    ws.file_tree.loading.remove(&req_path);
                    match res {
                        Ok(listing) => ws.file_tree.apply_child_listing(listing),
                        Err(e) => ws.file_tree.error = Some(e),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn refresh_file_tree(&mut self, cx: &mut Context<Self>) {
        let host = if !self.file_tree.server_host.is_empty() {
            self.file_tree.server_host.clone()
        } else {
            self.active_session_info(cx)
                .map(|(h, _, _)| h)
                .unwrap_or_else(|| self.active_server.clone())
        };
        let root = if self.file_tree.root_path.is_empty() {
            "~".to_string()
        } else {
            self.file_tree.root_path.clone()
        };
        let expanded_dirs: Vec<String> = self.file_tree.expanded.iter().cloned().collect();
        self.load_tree_root(&host, &root, cx);
        for d in expanded_dirs {
            self.load_tree_dir(&host, &d, cx);
        }
    }

    fn handle_sidebar_action(
        &mut self,
        action: SidebarAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let resolved_file_host = if !self.file_tree.server_host.is_empty()
            && self.file_tree.server_host == self.active_server
        {
            self.file_tree.server_host.clone()
        } else {
            self.active_session_info(cx)
                .map(|(h, _, _)| h)
                .unwrap_or_else(|| self.active_server.clone())
        };
        match action {
            SidebarAction::SelectServer(host) => {
                self.active_server = host.clone();
                self.set_view_mode(ViewMode::Terminal, Some(window), cx);
                if self.settings.show_files_in_explorer {
                    self.file_tree.reset_for_server(&host);
                    let dir = self
                        .config
                        .server_by_host(&host)
                        .map(|s| s.default_dir())
                        .unwrap_or_else(|| "~".into());
                    self.load_tree_root(&host, &dir, cx);
                }
            }
            SidebarAction::OpenOnboard => {
                self.open_onboard_modal(OnboardTab::Join, window, cx);
            }
            SidebarAction::OpenSession(sid) => {
                let host = self.active_server.clone();
                self.open_session_by_id(&host, &sid, window, cx);
            }
            SidebarAction::RenameSession(sid, cur) => {
                let host = self.active_server.clone();
                self.open_rename_modal(host, sid, cur, window, cx);
            }
            SidebarAction::CloseSession(sid) => {
                let host = self.active_server.clone();
                self.close_remote_session(host, sid, cx);
            }
            SidebarAction::NewSession => self.open_new_session_modal(window, cx),
            SidebarAction::ToggleSection(sec) => {
                match sec {
                    SidebarSection::Servers => self.servers_expanded = !self.servers_expanded,
                    SidebarSection::Personal => self.personal_expanded = !self.personal_expanded,
                    SidebarSection::Team => self.team_expanded = !self.team_expanded,
                    SidebarSection::Files => {
                        self.files_expanded = !self.files_expanded;
                        if self.files_expanded && self.file_tree.root_path.is_empty() {
                            let host = self.active_server.clone();
                            self.load_tree_root(&host, "~", cx);
                        }
                    }
                }
                cx.notify();
            }
            SidebarAction::ReorderSection { from, to } => {
                self.reorder_explorer_section(from, to, cx);
            }
            SidebarAction::ToggleTreeDir(path) => {
                if self.file_tree.toggle_dir(&path) {
                    self.load_tree_dir(&resolved_file_host, &path, cx);
                } else {
                    cx.notify();
                }
            }
            SidebarAction::SetTreeRoot(path) => {
                self.open_tree_root(&resolved_file_host, &path, cx);
            }
            SidebarAction::StartPathEdit => {
                let cur = if self.file_tree.root_path.is_empty() {
                    "~".to_string()
                } else {
                    self.file_tree.root_path.clone()
                };
                self.path_editing = true;
                self.path_input.update(cx, |i, cx| i.set_value(cur, cx));
                self.path_input.read(cx).focus_handle.focus(window);
                cx.notify();
            }
            SidebarAction::SubmitPathEdit => {
                let target = self.path_input.read(cx).value.trim().to_string();
                self.path_editing = false;
                if !target.is_empty() {
                    self.load_tree_root_inner(&resolved_file_host, &target, true, true, cx);
                }
                self.restore_focus(window, cx);
                cx.notify();
            }
            SidebarAction::CancelPathEdit => {
                self.path_editing = false;
                self.restore_focus(window, cx);
                cx.notify();
            }
            SidebarAction::PromptNewFile(dir) => {
                self.open_file_prompt(
                    resolved_file_host,
                    FilePromptKind::NewFile { dir },
                    window,
                    cx,
                );
            }
            SidebarAction::PromptNewFolder(dir) => {
                self.open_file_prompt(
                    resolved_file_host,
                    FilePromptKind::NewFolder { dir },
                    window,
                    cx,
                );
            }
            SidebarAction::RefreshTree => self.refresh_file_tree(cx),
            SidebarAction::ToggleTreeHidden => {
                self.file_tree.show_hidden = !self.file_tree.show_hidden;
                self.file_tree.children.clear();
                self.refresh_file_tree(cx);
            }
            SidebarAction::OpenFile(path, to_side) => {
                self.file_tree.selected = Some(path.clone());
                self.open_editor_tab(&resolved_file_host, path, to_side, window, cx);
            }
            SidebarAction::OpenFileInWindow(path) => {
                self.file_tree.selected = Some(path.clone());
                self.open_editor_tab_with_target(
                    &resolved_file_host,
                    path,
                    FileOpenTarget::SeparateWindow,
                    Some(window),
                    cx,
                );
            }
            SidebarAction::DeleteFile(path, is_dir) => {
                self.file_tree.selected = Some(path.clone());
                self.prompt_delete_file(&resolved_file_host, path, is_dir, cx);
            }
            SidebarAction::InsertPath(path) => {
                if let Some(pane) = self.active_pane() {
                    pane.update(cx, |p, cx| p.insert_path(&path, cx));
                }
            }
            SidebarAction::DropFiles(paths, dir) => {
                self.start_files_upload(&resolved_file_host, paths, dir, cx);
            }
            SidebarAction::ContextServer(host, pos) => {
                self.show_server_menu(host, pos, cx);
            }
            SidebarAction::ContextSession(sess, pos) => {
                self.show_session_menu(sess, pos, cx);
            }
            SidebarAction::ContextTreeRow(row, pos) => {
                self.file_tree.selected = Some(row.path.clone());
                self.show_tree_row_menu(resolved_file_host, row, pos, cx);
            }
            SidebarAction::ContextTreeEmpty(pos) => {
                self.show_tree_empty_menu(resolved_file_host, pos, cx);
            }
            SidebarAction::HoverServer(host, entered) => {
                if self.server_hover.set(host, entered) {
                    cx.notify();
                }
            }
            SidebarAction::HoverSession(sid, entered) => {
                if self.session_hover.set(sid, entered) {
                    cx.notify();
                }
            }
            SidebarAction::HoverFile(path, entered) => {
                if self.file_hover.set(path, entered) {
                    cx.notify();
                }
            }
        }
    }

    fn prompt_delete_file(
        &mut self,
        server_host: &str,
        path: String,
        is_dir: bool,
        cx: &mut Context<Self>,
    ) {
        let name = path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(&path);
        let (title, detail, confirm_label) = if is_dir {
            (
                format!("Delete folder '{name}'?"),
                format!("Permanently delete folder {path} and its contents on {server_host}. This cannot be undone."),
                "Delete Folder",
            )
        } else {
            (
                format!("Delete file '{name}'?"),
                format!("Permanently delete {path} on {server_host}. This cannot be undone."),
                "Delete File",
            )
        };
        self.show_confirm_modal(
            ConfirmModal {
                title,
                detail,
                confirm_label,
                secondary_label: None,
                danger: true,
                action: ConfirmAction::DeleteFile {
                    server_host: server_host.to_string(),
                    path,
                    is_dir,
                },
            },
            None,
            cx,
        );
    }

    fn delete_file_confirmed(
        &mut self,
        server_host: &str,
        path: String,
        is_dir: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.clients.get(server_host).cloned() else {
            return;
        };
        let host = server_host.to_string();
        let name = path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(&path)
            .to_string();
        let parent_dir = path
            .rsplit_once('/')
            .map(|(p, _)| if p.is_empty() { "/" } else { p })
            .unwrap_or("~")
            .to_string();
        let (tx, rx) = tokio::sync::oneshot::channel();
        let del_path = path.clone();
        self.rt.spawn(async move {
            let _ = tx.send(
                client
                    .delete_file(&del_path, is_dir)
                    .await
                    .map_err(|e| e.to_string()),
            );
        });
        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.await {
                let _ = this.update(cx, |ws, cx| match res {
                    Ok(()) => {
                        ws.file_tree.prune_deleted_path(&path);
                        if parent_dir == ws.file_tree.root_path {
                            ws.load_tree_root(&host, &parent_dir, cx);
                        } else {
                            ws.load_tree_dir(&host, &parent_dir, cx);
                        }
                        let kind = if is_dir { "folder" } else { "file" };
                        ws.show_toast(format!("Deleted {kind} {name}"), false, cx);
                    }
                    Err(e) => {
                        ws.file_tree.error = Some(e.clone());
                        ws.show_toast(format!("Delete failed: {e}"), true, cx);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn open_new_session_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let default_dir = self.preferred_dir_for_server(&self.active_server);
        self.open_new_session_modal_in_dir(default_dir, window, cx);
    }

    fn open_new_session_modal_in_dir(
        &mut self,
        dir: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.new_session_modal.open = true;
        self.new_session_modal.creating = false;
        self.new_session_modal.error = None;
        self.new_session_modal.selected_agent = self.default_selected_agent(&self.active_server);
        let host = self.active_server.clone();
        self.probe_agents_if_needed(&host, cx);
        self.new_session_modal
            .dir_input
            .update(cx, |i, cx| i.set_value(dir, cx));
        self.new_session_modal
            .name_input
            .update(cx, |i, cx| i.clear(cx));
        self.new_session_modal
            .name_input
            .read(cx)
            .focus_handle
            .focus(window);
        cx.notify();
    }

    fn show_tree_row_menu(
        &mut self,
        host: String,
        row: VisibleTreeRow,
        pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let ws = cx.entity().clone();
        let root_prefix = self.file_tree.root_path.trim_end_matches('/').to_string();
        let rel_path = row
            .path
            .strip_prefix(&format!("{root_prefix}/"))
            .unwrap_or(&row.path)
            .to_string();

        let items = if !row.is_dir {
            let h1 = host.clone();
            let p1 = row.path.clone();
            let w1 = ws.clone();
            let h2 = host.clone();
            let p2 = row.path.clone();
            let w2 = ws.clone();
            let h3 = host.clone();
            let p3 = row.path.clone();
            let w3 = ws.clone();
            let h4 = host.clone();
            let p4 = row.path.clone();
            let w4 = ws.clone();
            let p5 = row.path.clone();
            let w5 = ws.clone();
            let p6 = rel_path;
            let w6 = ws.clone();
            let p7 = row.path.clone();
            let w7 = ws.clone();
            let h8 = host.clone();
            let p8 = row.path.clone();
            let w8 = ws.clone();
            let h_pc = host.clone();
            let p_pc = row.path.clone();
            let w_pc = ws.clone();
            let h9 = host;
            let p9 = row.path;
            let w9 = ws;

            vec![
                ContextEntry::item(
                    icons::OPEN_EXTERNAL,
                    "Open in Separate Window",
                    None,
                    move |w, cx| {
                        w1.update(cx, |ws, cx| {
                            ws.open_editor_tab_with_target(
                                &h1,
                                p1.clone(),
                                FileOpenTarget::SeparateWindow,
                                Some(w),
                                cx,
                            )
                        });
                    },
                ),
                ContextEntry::item(
                    icons::SPLIT_HORIZONTAL,
                    "Open in Split File View",
                    None,
                    move |w, cx| {
                        w2.update(cx, |ws, cx| {
                            ws.open_editor_tab_with_target(
                                &h2,
                                p2.clone(),
                                FileOpenTarget::InlineSplit,
                                Some(w),
                                cx,
                            )
                        });
                    },
                ),
                ContextEntry::item(
                    icons::CLOUD_DOWNLOAD,
                    "Open on PC",
                    None,
                    move |_, cx| {
                        w_pc.update(cx, |ws, cx| ws.open_file_on_pc(&h_pc, p_pc.clone(), cx));
                    },
                ),
                ContextEntry::Divider,
                ContextEntry::item(icons::EDIT, "Rename...", None, move |w, cx| {
                    w3.update(cx, |ws, cx| {
                        ws.open_file_prompt(
                            h3.clone(),
                            FilePromptKind::Rename {
                                old_path: p3.clone(),
                            },
                            w,
                            cx,
                        );
                    });
                }),
                ContextEntry::item(icons::COPY, "Duplicate", None, move |_, cx| {
                    w4.update(cx, |ws, cx| ws.duplicate_file(&h4, p4.clone(), cx));
                }),
                ContextEntry::Divider,
                ContextEntry::item(icons::COPY, "Copy Path", None, move |_, cx| {
                    w5.update(cx, |ws, cx| ws.copy_to_clipboard("path", &p5, cx));
                }),
                ContextEntry::item(icons::COPY, "Copy Relative Path", None, move |_, cx| {
                    w6.update(cx, |ws, cx| ws.copy_to_clipboard("relative path", &p6, cx));
                }),
                ContextEntry::item(
                    icons::TERMINAL,
                    "Insert Path in Terminal",
                    None,
                    move |_, cx| {
                        w7.update(cx, |ws, cx| {
                            if let Some(pane) = ws.active_pane() {
                                pane.update(cx, |p, cx| p.insert_path(&p7, cx));
                            }
                        });
                    },
                ),
                ContextEntry::Divider,
                ContextEntry::item(icons::CLOUD_DOWNLOAD, "Download", None, move |_, cx| {
                    w8.update(cx, |ws, cx| ws.start_file_download(&h8, p8.clone(), cx));
                }),
                ContextEntry::danger(icons::TRASH, "Delete", None, move |_, cx| {
                    w9.update(cx, |ws, cx| {
                        ws.prompt_delete_file(&h9, p9.clone(), false, cx);
                    });
                }),
            ]
        } else {
            let exp_label = if row.is_expanded { "Collapse" } else { "Expand" };
            let exp_icon = if row.is_expanded {
                icons::CHEVRON_DOWN
            } else {
                icons::CHEVRON_RIGHT
            };
            let h1 = host.clone();
            let p1 = row.path.clone();
            let w1 = ws.clone();
            let h2 = host.clone();
            let p2 = row.path.clone();
            let w2 = ws.clone();
            let h3 = host.clone();
            let p3 = row.path.clone();
            let w3 = ws.clone();
            let h4 = host.clone();
            let p4 = row.path.clone();
            let w4 = ws.clone();
            let h5 = host.clone();
            let p5 = row.path.clone();
            let w5 = ws.clone();
            let h6 = host.clone();
            let p6 = row.path.clone();
            let w6 = ws.clone();
            let p7 = row.path.clone();
            let w7 = ws.clone();
            let p8 = row.path.clone();
            let w8 = ws.clone();
            let h9 = host;
            let p9 = row.path;
            let w9 = ws;

            vec![
                ContextEntry::item(exp_icon, exp_label, None, move |_, cx| {
                    w1.update(cx, |ws, cx| {
                        if ws.file_tree.toggle_dir(&p1) {
                            ws.load_tree_dir(&h1, &p1, cx);
                        } else {
                            cx.notify();
                        }
                    });
                }),
                ContextEntry::item(icons::FOLDER_OPENED, "Open as Root", None, move |_, cx| {
                    w2.update(cx, |ws, cx| ws.open_tree_root(&h2, &p2, cx));
                }),
                ContextEntry::Divider,
                ContextEntry::item(icons::NEW_FILE, "New File...", None, move |w, cx| {
                    w3.update(cx, |ws, cx| {
                        ws.open_file_prompt(
                            h3.clone(),
                            FilePromptKind::NewFile { dir: p3.clone() },
                            w,
                            cx,
                        );
                    });
                }),
                ContextEntry::item(icons::NEW_FOLDER, "New Folder...", None, move |w, cx| {
                    w4.update(cx, |ws, cx| {
                        ws.open_file_prompt(
                            h4.clone(),
                            FilePromptKind::NewFolder { dir: p4.clone() },
                            w,
                            cx,
                        );
                    });
                }),
                ContextEntry::item(icons::TERMINAL, "New Session Here", None, move |w, cx| {
                    w5.update(cx, |ws, cx| {
                        ws.active_server = h5.clone();
                        ws.open_new_session_modal_in_dir(p5.clone(), w, cx);
                    });
                }),
                ContextEntry::Divider,
                ContextEntry::item(icons::EDIT, "Rename...", None, move |w, cx| {
                    w6.update(cx, |ws, cx| {
                        ws.open_file_prompt(
                            h6.clone(),
                            FilePromptKind::Rename {
                                old_path: p6.clone(),
                            },
                            w,
                            cx,
                        );
                    });
                }),
                ContextEntry::item(icons::COPY, "Copy Path", None, move |_, cx| {
                    w7.update(cx, |ws, cx| ws.copy_to_clipboard("path", &p7, cx));
                }),
                ContextEntry::item(
                    icons::TERMINAL,
                    "Insert Path in Terminal",
                    None,
                    move |_, cx| {
                        w8.update(cx, |ws, cx| {
                            if let Some(pane) = ws.active_pane() {
                                pane.update(cx, |p, cx| p.insert_path(&p8, cx));
                            }
                        });
                    },
                ),
                ContextEntry::Divider,
                ContextEntry::danger(icons::TRASH, "Delete", None, move |_, cx| {
                    w9.update(cx, |ws, cx| {
                        ws.prompt_delete_file(&h9, p9.clone(), true, cx);
                    });
                }),
            ]
        };

        self.context_menu_window = Some(self.main_window);
        self.context_menu.show(pos, items);
        cx.notify();
    }

    fn show_tree_empty_menu(
        &mut self,
        host: String,
        pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let ws = cx.entity().clone();
        let root = if self.file_tree.root_path.is_empty() {
            "~".to_string()
        } else {
            self.file_tree.root_path.clone()
        };
        let hidden_label = if self.file_tree.show_hidden {
            "Hide Dotfiles"
        } else {
            "Show Hidden Files"
        };
        let h1 = host.clone();
        let d1 = root.clone();
        let w1 = ws.clone();
        let h2 = host;
        let d2 = root;
        let w2 = ws.clone();
        let w3 = ws.clone();
        let w4 = ws.clone();
        let w5 = ws.clone();
        let w6 = ws;

        let items = vec![
            ContextEntry::item(icons::NEW_FILE, "New File...", None, move |w, cx| {
                w1.update(cx, |ws, cx| {
                    ws.open_file_prompt(
                        h1.clone(),
                        FilePromptKind::NewFile { dir: d1.clone() },
                        w,
                        cx,
                    );
                });
            }),
            ContextEntry::item(icons::NEW_FOLDER, "New Folder...", None, move |w, cx| {
                w2.update(cx, |ws, cx| {
                    ws.open_file_prompt(
                        h2.clone(),
                        FilePromptKind::NewFolder { dir: d2.clone() },
                        w,
                        cx,
                    );
                });
            }),
            ContextEntry::item(icons::EDIT, "Go to Path...", None, move |w, cx| {
                w3.update(cx, |ws, cx| {
                    ws.handle_sidebar_action(SidebarAction::StartPathEdit, w, cx);
                });
            }),
            ContextEntry::Divider,
            ContextEntry::item(icons::REFRESH, "Refresh Explorer", None, move |_, cx| {
                w4.update(cx, |ws, cx| ws.refresh_file_tree(cx));
            }),
            ContextEntry::item(icons::EYE, hidden_label, None, move |w, cx| {
                w5.update(cx, |ws, cx| {
                    ws.handle_sidebar_action(SidebarAction::ToggleTreeHidden, w, cx);
                });
            }),
            ContextEntry::item(icons::COLLAPSE_ALL, "Collapse All", None, move |_, cx| {
                w6.update(cx, |ws, cx| {
                    ws.file_tree.collapse_all();
                    cx.notify();
                });
            }),
        ];
        self.context_menu_window = Some(self.main_window);
        self.context_menu.show(pos, items);
        cx.notify();
    }

    fn prompt_remove_server(&mut self, host: String, cx: &mut Context<Self>) {
        self.show_confirm_modal(
            ConfirmModal {
                title: format!("Remove server '{host}'?"),
                detail: format!("Removes '{host}' from your local config.yaml and closes its open tabs. Running sessions on the remote host are not terminated."),
                confirm_label: "Remove Server",
                secondary_label: None,
                danger: true,
                action: ConfirmAction::RemoveServer { host },
            },
            None,
            cx,
        );
    }

    fn remove_server(&mut self, host: String, cx: &mut Context<Self>) {
        match config::remove_server(&self.config_path, &host) {
            Ok(cfg) => self.config = cfg,
            Err(e) => {
                self.show_toast(format!("Failed to remove {host}: {e}"), true, cx);
                return;
            }
        }

        if let Some(stop_tx) = self.event_stops.remove(&host) {
            let _ = stop_tx.send(());
        }
        self.clients.remove(&host);
        self.online_map.remove(&host);
        self.catalog_by_server.remove(&host);
        self.sessions_by_server.remove(&host);
        self.grants_by_server.remove(&host);
        self.stats_by_server.remove(&host);
        self.auto_opened_servers.remove(&host);
        self.probed_agents.remove(&host);
        self.probing_servers.remove(&host);

        if self
            .dir_watch_key
            .as_ref()
            .is_some_and(|(h, _)| h == &host)
        {
            if let Some(tx) = self.dir_watch_stop.take() {
                let _ = tx.send(());
            }
            self.dir_watch_key = None;
        }

        for g_idx in 0..2 {
            while let Some(idx) = self.groups[g_idx]
                .tabs
                .iter()
                .position(|t| t.server_host == host)
            {
                self.groups[g_idx].tabs.remove(idx);
                let new_len = self.groups[g_idx].tabs.len();
                adjust_active_on_close(&mut self.groups[g_idx].active_idx, idx, new_len);
            }
        }
        for g_idx in 0..2 {
            if self.groups[g_idx].is_empty() && !self.groups[1 - g_idx].is_empty() {
                self.split_open = false;
                self.active_group = 1 - g_idx;
                break;
            }
        }
        if self.groups[0].is_empty() && self.groups[1].is_empty() {
            self.split_open = false;
        }

        if self.active_server == host {
            self.active_server = self
                .config
                .node_servers()
                .first()
                .map(|s| s.host.clone())
                .or_else(|| self.config.servers.first().map(|s| s.host.clone()))
                .unwrap_or_default();
            if self.settings.show_files_in_explorer {
                let next_host = self.active_server.clone();
                self.file_tree.reset_for_server(&next_host);
                if !next_host.is_empty() {
                    let dir = self
                        .config
                        .server_by_host(&next_host)
                        .map(|s| s.default_dir())
                        .unwrap_or_else(|| "~".into());
                    self.load_tree_root(&next_host, &dir, cx);
                }
            }
        }
        if self.access_server == host {
            self.access_server = self.active_server.clone();
        }
        self.sync_explorer_to_active_session(cx);
        self.sync_dir_activity_watch(cx);
        self.show_toast(format!("Removed server {host}"), false, cx);
        cx.notify();
    }

    fn show_server_menu(&mut self, host: String, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let ws = cx.entity().clone();
        let h1 = host.clone();
        let w1 = ws.clone();
        let h2 = host.clone();
        let w2 = ws.clone();
        let h3 = host.clone();
        let w3 = ws.clone();
        let h4 = host.clone();
        let w4 = ws.clone();
        let h5 = host;
        let w5 = ws;

        let items = vec![
            ContextEntry::item(icons::SERVER, "Switch Server", None, move |w, cx| {
                w1.update(cx, |ws, cx| {
                    ws.handle_sidebar_action(SidebarAction::SelectServer(h1.clone()), w, cx);
                });
            }),
            ContextEntry::item(icons::ADD, "New Session Here", Some("Ctrl+Shift+N"), move |w, cx| {
                w2.update(cx, |ws, cx| {
                    ws.active_server = h2.clone();
                    ws.open_new_session_modal(w, cx);
                });
            }),
            ContextEntry::item(icons::SHIELD, "Access & Invites", None, move |w, cx| {
                w3.update(cx, |ws, cx| {
                    ws.access_server = h3.clone();
                    ws.refresh_grants(h3.clone(), cx);
                    ws.set_view_mode(ViewMode::Access, Some(w), cx);
                });
            }),
            ContextEntry::item(icons::REFRESH, "Refresh Explorer", None, move |_, cx| {
                w4.update(cx, |ws, cx| {
                    let dir = ws
                        .config
                        .server_by_host(&h4)
                        .map(|s| s.default_dir())
                        .unwrap_or_else(|| "~".into());
                    ws.load_tree_root(&h4, &dir, cx);
                });
            }),
            ContextEntry::Divider,
            ContextEntry::danger(icons::TRASH, "Remove Server", None, move |_, cx| {
                w5.update(cx, |ws, cx| {
                    ws.prompt_remove_server(h5.clone(), cx);
                });
            }),
        ];
        self.context_menu_window = Some(self.main_window);
        self.context_menu.show(pos, items);
        cx.notify();
    }

    fn show_session_menu(&mut self, sess: SessionInfo, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let ws = cx.entity().clone();
        let host = self.active_server.clone();
        let h1 = host.clone();
        let s1 = sess.id.clone();
        let w1 = ws.clone();
        let h2 = host.clone();
        let s2 = sess.clone();
        let w2 = ws.clone();
        let h3 = host.clone();
        let s3 = sess.id.clone();
        let n3 = sess.name.clone();
        let w3 = ws.clone();
        let d4 = sess.dir.clone();
        let w4 = ws.clone();
        let s5 = sess.id.clone();
        let w5 = ws.clone();
        let h6 = host;
        let s6 = sess.id;
        let w6 = ws;

        let items = vec![
            ContextEntry::item(icons::TERMINAL, "Open / Focus", None, move |w, cx| {
                w1.update(cx, |ws, cx| ws.open_session_by_id(&h1, &s1, w, cx));
            }),
            ContextEntry::item(icons::SPLIT_HORIZONTAL, "Open in Split", None, move |w, cx| {
                w2.update(cx, |ws, cx| {
                    ws.open_session_tab(&h2, s2.clone(), true, cx);
                    if let Some(tab) = ws.active_tab() {
                        tab.focus(w, cx);
                    }
                });
            }),
            ContextEntry::item(icons::EDIT, "Rename...", Some("Alt+R"), move |w, cx| {
                w3.update(cx, |ws, cx| {
                    ws.open_rename_modal(h3.clone(), s3.clone(), n3.clone(), w, cx);
                });
            }),
            ContextEntry::item(
                icons::ADD,
                "New Session in Same Folder",
                None,
                move |w, cx| {
                    w4.update(cx, |ws, cx| {
                        ws.open_new_session_modal_in_dir(d4.clone(), w, cx);
                    });
                },
            ),
            ContextEntry::item(icons::COPY, "Copy Session ID", None, move |_, cx| {
                w5.update(cx, |ws, cx| ws.copy_to_clipboard("session ID", &s5, cx));
            }),
            ContextEntry::Divider,
            ContextEntry::danger(icons::TRASH, "Terminate Session", None, move |_, cx| {
                w6.update(cx, |ws, cx| {
                    ws.close_remote_session(h6.clone(), s6.clone(), cx);
                });
            }),
        ];
        self.context_menu_window = Some(self.main_window);
        self.context_menu.show(pos, items);
        cx.notify();
    }

    fn show_tab_menu(
        &mut self,
        slot: usize,
        idx: usize,
        pos: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.groups.get(slot).and_then(|g| g.tabs.get(idx)) else {
            return;
        };
        let ws = cx.entity().clone();
        let other = 1 - slot;
        let host = tab.server_host.clone();
        let popped = self.code_window.is_some() && slot == self.group_slot(GroupRole::Code);

        let mut items = Vec::new();
        if !popped {
            let w_mv = ws.clone();
            items.push(ContextEntry::item(
                icons::SPLIT_HORIZONTAL,
                "Move to Other Group",
                Some("Ctrl+\\"),
                move |w, cx| {
                    w_mv.update(cx, |ws, cx| {
                        ws.split_open = true;
                        ws.move_tab(slot, idx, other, None, w, cx);
                    });
                },
            ));
        }

        match &tab.kind {
            TabKind::Terminal { session_id, pane, .. } => {
                let sid = session_id.clone();
                let cur_name = pane.read(cx).session.name.clone();
                let h_ren = host.clone();
                let w_ren = ws.clone();
                let w_new = ws.clone();
                items.push(ContextEntry::item(
                    icons::EDIT,
                    "Rename Session...",
                    Some("Alt+R"),
                    move |w, cx| {
                        w_ren.update(cx, |ws, cx| {
                            ws.open_rename_modal(h_ren.clone(), sid.clone(), cur_name.clone(), w, cx);
                        });
                    },
                ));
                items.push(ContextEntry::item(
                    icons::ADD,
                    "New Session",
                    Some("Ctrl+Shift+N"),
                    move |w, cx| {
                        w_new.update(cx, |ws, cx| ws.open_new_session_modal(w, cx));
                    },
                ));
            }
            TabKind::Editor { path, .. } => {
                let p_win = path.clone();
                let h_win = host.clone();
                let w_win = ws.clone();
                let p_pc = path.clone();
                let h_pc = host.clone();
                let w_pc = ws.clone();
                let p_copy = path.clone();
                let w_copy = ws.clone();
                let p_rev = path.clone();
                let h_rev = host;
                let w_rev = ws.clone();
                if popped {
                    items.push(ContextEntry::item(
                        icons::SPLIT_HORIZONTAL,
                        "Dock File View to Main Window",
                        Some("Ctrl+Shift+O"),
                        move |_, cx| {
                            w_win.update(cx, |ws, cx| ws.dock_code_window(cx));
                        },
                    ));
                } else {
                    items.push(ContextEntry::item(
                        icons::OPEN_EXTERNAL,
                        "Open in Separate Window",
                        Some("Ctrl+Shift+O"),
                        move |w, cx| {
                            w_win.update(cx, |ws, cx| {
                                ws.open_editor_tab_with_target(
                                    &h_win,
                                    p_win.clone(),
                                    FileOpenTarget::SeparateWindow,
                                    Some(w),
                                    cx,
                                );
                            });
                        },
                    ));
                }
                items.push(ContextEntry::item(
                    icons::CLOUD_DOWNLOAD,
                    "Open on PC",
                    None,
                    move |_, cx| {
                        w_pc.update(cx, |ws, cx| ws.open_file_on_pc(&h_pc, p_pc.clone(), cx));
                    },
                ));
                items.push(ContextEntry::item(
                    icons::COPY,
                    "Copy Path",
                    None,
                    move |_, cx| {
                        w_copy.update(cx, |ws, cx| ws.copy_to_clipboard("path", &p_copy, cx));
                    },
                ));
                items.push(ContextEntry::item(
                    icons::FOLDER_OPENED,
                    "Reveal in Explorer",
                    None,
                    move |_, cx| {
                        w_rev.update(cx, |ws, cx| ws.reveal_in_explorer(&h_rev, &p_rev, cx));
                    },
                ));
            }
        }

        items.push(ContextEntry::Divider);
        {
            let w1 = ws.clone();
            let w2 = ws.clone();
            let w3 = ws;
            items.push(ContextEntry::item(
                icons::CLOSE,
                "Close",
                Some(if popped { "Ctrl+W" } else { "Ctrl+Shift+W" }),
                move |w, cx| {
                    w1.update(cx, |ws, cx| ws.close_tab(slot, idx, Some(w), cx));
                },
            ));
            items.push(ContextEntry::item(
                icons::CLOSE,
                "Close Others",
                None,
                move |w, cx| {
                    w2.update(cx, |ws, cx| ws.close_other_tabs(slot, idx, Some(w), cx));
                },
            ));
            items.push(ContextEntry::item(
                icons::CLOSE,
                "Close All",
                None,
                move |w, cx| {
                    w3.update(cx, |ws, cx| ws.close_all_tabs(slot, Some(w), cx));
                },
            ));
        }

        self.context_menu_window = Some(window.window_handle());
        self.context_menu.show(pos, items);
        cx.notify();
    }

    fn show_terminal_menu(
        &mut self,
        pane: Entity<TerminalPane>,
        pos: Point<Pixels>,
        link_hit: Option<TerminalLinkKind>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ws = cx.entity().clone();
        let (host, dir, has_sel) = {
            let p = pane.read(cx);
            (p.server_host.clone(), p.session.dir.clone(), p.has_selection())
        };
        let p_copy = pane.clone();
        let p1 = pane.clone();
        let p2 = pane.clone();
        let p3 = pane.clone();
        let p4 = pane;
        let w5 = ws.clone();
        let w6 = ws.clone();
        let d6 = dir.clone();
        let h6 = host.clone();
        let w7 = ws.clone();
        let d7 = dir.clone();
        let h7 = host.clone();

        let mut items = Vec::new();
        if let Some(lk) = link_hit {
            match lk {
                TerminalLinkKind::Url(uri) => {
                    let u_open = uri.clone();
                    let u_copy = uri;
                    let w_copy = ws.clone();
                    items.push(ContextEntry::item(
                        icons::FILE_CODE,
                        "Open Link in Browser",
                        None,
                        move |_, cx| {
                            cx.open_url(&u_open);
                        },
                    ));
                    items.push(ContextEntry::item(
                        icons::COPY,
                        "Copy Link",
                        None,
                        move |_, cx| {
                            w_copy.update(cx, |ws, cx| ws.copy_to_clipboard("link", &u_copy, cx));
                        },
                    ));
                    items.push(ContextEntry::Divider);
                }
                TerminalLinkKind::File { path, line } => {
                    let h_win = host.clone();
                    let d_win = dir.clone();
                    let p_win = path.clone();
                    let w_win = ws.clone();
                    let h_pc = host.clone();
                    let d_pc = dir.clone();
                    let p_pc = path.clone();
                    let w_pc = ws.clone();
                    let h_cv = host.clone();
                    let d_cv = dir;
                    let p_cv = path.clone();
                    let w_cv = ws.clone();
                    let p_cp = path;
                    let w_cp = ws.clone();
                    items.push(ContextEntry::item(
                        icons::OPEN_EXTERNAL,
                        "Open in Separate Window",
                        None,
                        move |w, cx| {
                            w_win.update(cx, |ws, cx| {
                                ws.handle_terminal_link_with_target(
                                    &h_win,
                                    &d_win,
                                    TerminalLinkKind::File {
                                        path: p_win.clone(),
                                        line,
                                    },
                                    false,
                                    FileOpenTarget::SeparateWindow,
                                    w,
                                    cx,
                                );
                            });
                        },
                    ));
                    items.push(ContextEntry::item(
                        icons::SPLIT_HORIZONTAL,
                        "Open in Split File View",
                        None,
                        move |w, cx| {
                            w_cv.update(cx, |ws, cx| {
                                ws.handle_terminal_link_with_target(
                                    &h_cv,
                                    &d_cv,
                                    TerminalLinkKind::File {
                                        path: p_cv.clone(),
                                        line,
                                    },
                                    false,
                                    FileOpenTarget::InlineSplit,
                                    w,
                                    cx,
                                );
                            });
                        },
                    ));
                    items.push(ContextEntry::item(
                        icons::CLOUD_DOWNLOAD,
                        "Open on PC",
                        Some("Shift+Click"),
                        move |w, cx| {
                            w_pc.update(cx, |ws, cx| {
                                ws.handle_terminal_link(
                                    &h_pc,
                                    &d_pc,
                                    TerminalLinkKind::File {
                                        path: p_pc.clone(),
                                        line,
                                    },
                                    true,
                                    w,
                                    cx,
                                );
                            });
                        },
                    ));
                    items.push(ContextEntry::item(
                        icons::COPY,
                        "Copy File Path",
                        None,
                        move |_, cx| {
                            w_cp.update(cx, |ws, cx| ws.copy_to_clipboard("path", &p_cp, cx));
                        },
                    ));
                    items.push(ContextEntry::Divider);
                }
            }
        }

        items.extend(vec![
            ContextEntry::item(
                icons::COPY,
                if has_sel { "Copy" } else { "Copy Selection / View" },
                Some(if cfg!(target_os = "macos") { "Cmd+C" } else { "Ctrl+Shift+C" }),
                move |_, cx| {
                    p_copy.update(cx, |p, cx| {
                        if !p.copy_selection(cx) {
                            p.copy_screen(cx);
                        }
                    });
                },
            ),
            ContextEntry::item(icons::CLIPPY, "Paste", Some("Ctrl+V"), move |_, cx| {
                p1.update(cx, |p, cx| p.paste_from_clipboard(cx));
            }),
            ContextEntry::item(
                icons::COPY,
                "Copy Screen",
                Some("Ctrl+Shift+C"),
                move |_, cx| {
                    p2.update(cx, |p, cx| p.copy_screen(cx));
                },
            ),
            ContextEntry::Divider,
            ContextEntry::item(
                icons::TERMINAL,
                "Send Ctrl+C",
                Some("Ctrl+C"),
                move |_, cx| {
                    p3.update(cx, |p, cx| p.send_ctrl_c(cx));
                },
            ),
            ContextEntry::item(
                icons::REFRESH,
                "Redraw Terminal",
                Some("Ctrl+L"),
                move |_, cx| {
                    p4.update(cx, |p, cx| p.clear_redraw(cx));
                },
            ),
            ContextEntry::Divider,
            ContextEntry::item(
                icons::SPLIT_HORIZONTAL,
                "Toggle Split",
                Some("Ctrl+\\"),
                move |_, cx| {
                    w5.update(cx, |ws, cx| ws.toggle_split(cx));
                },
            ),
            ContextEntry::item(icons::ADD, "New Session Here", None, move |w, cx| {
                w6.update(cx, |ws, cx| {
                    ws.active_server = h6.clone();
                    ws.open_new_session_modal_in_dir(d6.clone(), w, cx);
                });
            }),
            ContextEntry::item(
                icons::FOLDER_OPENED,
                "Open Folder in Explorer",
                None,
                move |_, cx| {
                    w7.update(cx, |ws, cx| {
                        ws.sidebar_open = true;
                        ws.files_expanded = true;
                        ws.settings.show_files_in_explorer = true;
                        ws.open_tree_root(&h7, &d7, cx);
                    });
                },
            ),
        ]);
        self.context_menu_window = Some(self.main_window);
        self.context_menu.show(pos, items);
        cx.notify();
    }

    fn show_editor_menu(
        &mut self,
        pane: Entity<EditorPane>,
        pos: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ws = cx.entity().clone();
        let (host, path) = {
            let e = pane.read(cx);
            (e.server_host.clone(), e.path.clone())
        };
        let e_copy = pane.clone();
        let e1 = pane.clone();
        let e2 = pane.clone();
        let e3 = pane.clone();
        let e4 = pane;
        let p_cp = path.clone();
        let p_pc = path;
        let w_cp = ws.clone();
        let w_pc = ws.clone();
        let w5 = ws.clone();
        let w6 = ws;
        let popped = self.code_window.is_some();

        let items = vec![
            ContextEntry::item(icons::CHECK, "Save", Some("Ctrl+S"), move |_, cx| {
                e1.update(cx, |e, cx| e.save(false, cx));
            }),
            ContextEntry::item(icons::SEARCH, "Find", Some("Ctrl+F"), move |_, cx| {
                e2.update(cx, |e, cx| e.open_search(cx));
            }),
            ContextEntry::Divider,
            ContextEntry::item(icons::COPY, "Copy", Some("Ctrl+C"), move |_, cx| {
                e_copy.update(cx, |e, cx| e.copy_selection_or_line(cx));
            }),
            ContextEntry::item(icons::COPY, "Copy All", None, move |_, cx| {
                e3.update(cx, |e, cx| e.copy_all(cx));
            }),
            ContextEntry::item(icons::COPY, "Copy Path", None, move |_, cx| {
                w_cp.update(cx, |ws, cx| ws.copy_to_clipboard("path", &p_cp, cx));
            }),
            ContextEntry::Divider,
            ContextEntry::item(icons::CLOUD_DOWNLOAD, "Open on PC", None, move |_, cx| {
                w_pc.update(cx, |ws, cx| ws.open_file_on_pc(&host, p_pc.clone(), cx));
            }),
            ContextEntry::item(icons::REFRESH, "Reload from Server", None, move |_, cx| {
                e4.update(cx, |e, cx| e.reload_from_remote(cx));
            }),
            ContextEntry::item(
                icons::OPEN_EXTERNAL,
                if popped {
                    "Dock File View to Main Window"
                } else {
                    "Pop Out File View to Fullscreen Window"
                },
                Some("Ctrl+Shift+O"),
                move |_, cx| {
                    w6.update(cx, |ws, cx| ws.toggle_code_window(cx));
                },
            ),
            ContextEntry::item(
                icons::SPLIT_HORIZONTAL,
                "Toggle Split",
                Some("Ctrl+\\"),
                move |_, cx| {
                    w5.update(cx, |ws, cx| ws.toggle_split(cx));
                },
            ),
        ];
        self.context_menu_window = Some(window.window_handle());
        self.context_menu.show(pos, items);
        cx.notify();
    }

    fn submit_new_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.new_session_modal.creating {
            return;
        }
        let host = self.active_server.clone();
        let Some(client) = self.clients.get(&host).cloned() else {
            self.new_session_modal.error = Some("Active server is not an HTTPS node".into());
            cx.notify();
            return;
        };
        let dir = {
            let v = self.new_session_modal.dir_input.read(cx).value.trim().to_string();
            if v.is_empty() { "~".into() } else { v }
        };
        let name = self.new_session_modal.name_input.read(cx).value.trim().to_string();
        let agent = self.new_session_modal.selected_agent.clone();
        // Record usage frequency and persist atomically so the most-used harness floats to top & preselects.
        *self.settings.agent_usage.entry(agent.clone()).or_insert(0) += 1;
        self.persist_layout();
        self.new_session_modal.creating = true;
        self.new_session_modal.error = None;
        cx.notify();

        // Older daemons without catalog `installed` field only enable `desktop=yes` (exit-on-finish)
        // when `args` is non-empty for non-shell built-in agents; newer daemons use `X-Srv-No-Fallback-Shell`.
        let legacy_server = self
            .catalog_by_server
            .get(&host)
            .map(|c| c.agents.iter().all(|a| a.installed.is_none()))
            .unwrap_or(false);
        let compat_args = if legacy_server && agent != "shell" {
            vec![agent_binary_name(&agent).to_string()]
        } else {
            Vec::new()
        };

        let req_dir_for_recent = dir.clone();
        let req = CreateSessionReq {
            host: "local".into(),
            dir,
            agent,
            name,
            cols: 120,
            rows: 36,
            args: compat_args,
            create_dir: false,
        };
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.rt.spawn(async move {
            let _ = tx.send(client.create_session(&req).await.map_err(|e| e.to_string()));
        });
        let win_handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.await {
                let _ = this.update(cx, |ws, cx| {
                    ws.new_session_modal.creating = false;
                    match res {
                        Ok(sess) => {
                            let recorded_dir = if !sess.dir.trim().is_empty() {
                                sess.dir.clone()
                            } else {
                                req_dir_for_recent
                            };
                            ws.record_recent_dir(&host, &recorded_dir);
                            let entry = ws.sessions_by_server.entry(host.clone()).or_default();
                            if !entry.iter().any(|s| s.id == sess.id) {
                                entry.push(sess.clone());
                            }
                            ws.new_session_modal.open = false;
                            ws.open_session_tab(&host, sess, false, cx);
                            if let Some(pane) = ws.active_pane() {
                                let fh = pane.read(cx).focus_handle.clone();
                                let _ = win_handle.update(cx, |_, window, _| {
                                    fh.focus(window);
                                });
                            }
                        }
                        Err(e) => {
                            ws.new_session_modal.error = Some(e);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn open_rename_modal(
        &mut self,
        server_host: String,
        session_id: String,
        current_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.rename_modal.open = true;
        self.rename_modal.server_host = server_host;
        self.rename_modal.session_id = session_id;
        self.rename_modal
            .input
            .update(cx, |i, cx| i.set_value(current_name, cx));
        self.rename_modal.input.read(cx).focus_handle.focus(window);
        cx.notify();
    }

    fn submit_rename(&mut self, cx: &mut Context<Self>) {
        let host = self.rename_modal.server_host.clone();
        let sid = self.rename_modal.session_id.clone();
        let new_name = self.rename_modal.input.read(cx).value.trim().to_string();
        self.rename_modal.open = false;
        cx.notify();

        let Some(client) = self.clients.get(&host).cloned() else {
            return;
        };
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.rt.spawn(async move {
            let _ = tx.send(client.rename_session(&sid, &new_name).await.ok());
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Some(updated)) = rx.await {
                let _ = this.update(cx, |ws, cx| {
                    if let Some(list) = ws.sessions_by_server.get_mut(&host) {
                        if let Some(s) = list.iter_mut().find(|s| s.id == updated.id) {
                            *s = updated.clone();
                        }
                    }
                    for group in &ws.groups {
                        for tab in &group.tabs {
                            if tab.server_host == host
                                && tab.session_id() == Some(updated.id.as_str())
                            {
                                if let Some(pane) = tab.terminal_pane() {
                                    let u = updated.clone();
                                    pane.update(cx, |p, cx| p.update_session_meta(u, cx));
                                }
                            }
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn close_remote_session(&mut self, server_host: String, session_id: String, cx: &mut Context<Self>) {
        let sess_meta = self
            .sessions_by_server
            .get(&server_host)
            .and_then(|list| list.iter().find(|s| s.id == session_id));
        let is_exited = sess_meta
            .map(|s| s.exited)
            .or_else(|| {
                self.find_session_tab(&server_host, &session_id)
                    .and_then(|(g, idx)| self.groups[g].tabs[idx].terminal_pane())
                    .map(|p| p.read(cx).exited)
            })
            .unwrap_or(false);
        if is_exited {
            self.close_remote_session_force(server_host, session_id, cx);
            return;
        }
        let label = sess_meta
            .map(|s| s.display_title())
            .unwrap_or_else(|| session_id.clone());
        self.show_confirm_modal(
            ConfirmModal {
                title: format!("Terminate session '{label}'?"),
                detail: format!(
                    "This terminates the remote process tree on {server_host} (closing a tab only detaches)."
                ),
                confirm_label: "Terminate Session",
                secondary_label: None,
                danger: true,
                action: ConfirmAction::KillSession {
                    server_host,
                    session_id,
                },
            },
            None,
            cx,
        );
    }

    fn close_remote_session_force(
        &mut self,
        server_host: String,
        session_id: String,
        cx: &mut Context<Self>,
    ) {
        // Close every open tab referencing this session across both split groups, then
        // unconditionally terminate the remote session + agent process tree on the server.
        let mut closed_any_tab = false;
        for g_idx in 0..2 {
            while let Some(idx) = self.groups[g_idx].tabs.iter().position(|t| {
                t.server_host == server_host && t.session_id() == Some(session_id.as_str())
            }) {
                self.groups[g_idx].tabs.remove(idx);
                let new_len = self.groups[g_idx].tabs.len();
                adjust_active_on_close(&mut self.groups[g_idx].active_idx, idx, new_len);
                closed_any_tab = true;
            }
        }
        if closed_any_tab {
            for g_idx in 0..2 {
                if self.groups[g_idx].is_empty() && !self.groups[1 - g_idx].is_empty() {
                    self.split_open = false;
                    self.active_group = 1 - g_idx;
                    break;
                }
            }
            self.sync_explorer_to_active_session(cx);
            self.sync_dir_activity_watch(cx);
        }
        self.send_close_session(server_host, session_id, cx);
        cx.notify();
    }

    fn open_onboard_modal(
        &mut self,
        tab: OnboardTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.onboard.reset(cx);
        self.onboard.tab = tab;
        self.onboard.open = true;
        self.onboard.focus_primary_input(window, cx);
        cx.notify();
    }

    pub(crate) fn start_onboard(&mut self, cx: &mut Context<Self>) {
        if self.onboard.running {
            return;
        }
        let alias_input = self.onboard.alias_input.read(cx).value.trim().to_string();
        let prev_hosts: std::collections::HashSet<String> =
            self.config.servers.iter().map(|s| s.host.clone()).collect();

        let (mut rx, is_join, alias_hint) = match self.onboard.tab {
            OnboardTab::Join => {
                let raw = self.onboard.invite_input.read(cx).value.trim().to_string();
                let Some(url) = onboard::extract_invite_url(&raw) else {
                    self.onboard.error = Some(
                        "Paste a valid https://.../?key=... invite link or `srv join` command"
                            .into(),
                    );
                    cx.notify();
                    return;
                };
                let eff_alias = if alias_input.is_empty() {
                    onboard::extract_join_alias(&raw).unwrap_or_default()
                } else {
                    alias_input
                };
                let rx = client::spawn_join_server(self.rt.handle(), url, eff_alias.clone());
                (rx, true, eff_alias)
            }
            OnboardTab::Ssh => {
                let target = self.onboard.target_input.read(cx).value.trim().to_string();
                if target.is_empty() {
                    self.onboard.error =
                        Some("Enter user@host[:port], SSH alias, or paste an invite link".into());
                    cx.notify();
                    return;
                }
                // Smart Auto-Detect: if an invite URL or `srv join` command was pasted on the SSH tab, route to join cleanly.
                if let Some(url) = onboard::extract_invite_url(&target) {
                    self.onboard.tab = OnboardTab::Join;
                    let eff_alias = if alias_input.is_empty() {
                        onboard::extract_join_alias(&target).unwrap_or_default()
                    } else {
                        alias_input
                    };
                    let rx = client::spawn_join_server(self.rt.handle(), url, eff_alias.clone());
                    (rx, true, eff_alias)
                } else {
                    let domain = self.onboard.domain_input.read(cx).value.trim().to_string();
                    let mode = self.onboard.mode.clone();
                    let rx = client::spawn_add_server(
                        self.rt.handle(),
                        target,
                        alias_input.clone(),
                        domain,
                        mode,
                    );
                    (rx, false, alias_input)
                }
            }
        };

        self.onboard.running = true;
        self.onboard.logs.clear();
        self.onboard.error = None;
        self.onboard.done = false;
        self.onboard.done_message = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            while let Some(ev) = rx.recv().await {
                let alive = this.update(cx, |ws, cx| {
                    match ev {
                        OnboardOutput::Line(line) => {
                            ws.onboard.logs.push(line);
                        }
                        OnboardOutput::Finished(Ok(())) => {
                            ws.onboard.running = false;
                            ws.onboard.done = true;
                            ws.reload_config(cx);
                            let picked = ws
                                .config
                                .servers
                                .iter()
                                .find(|s| !prev_hosts.contains(&s.host))
                                .or_else(|| {
                                    if alias_hint.is_empty() {
                                        None
                                    } else {
                                        ws.config.server_by_host(&alias_hint)
                                    }
                                })
                                .or_else(|| ws.config.servers.last())
                                .cloned();
                            if let Some(srv) = picked {
                                let host = srv.host.clone();
                                let default_dir = srv.default_dir();
                                ws.active_server = host.clone();
                                ws.access_server = host.clone();
                                if ws.settings.show_files_in_explorer {
                                    ws.load_tree_root(&host, &default_dir, cx);
                                }
                                let verb = if is_join { "Joined" } else { "Added" };
                                ws.onboard.done_message = Some(format!("Connected to {host}!"));
                                ws.show_toast(format!("{verb} server {host}"), false, cx);
                            } else {
                                ws.onboard.done_message = Some("Connected!".into());
                                ws.show_toast("Server added and config reloaded", false, cx);
                            }
                        }
                        OnboardOutput::Finished(Err(e)) => {
                            ws.onboard.running = false;
                            ws.onboard.error = Some(e);
                        }
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn refresh_grants(&mut self, host: String, cx: &mut Context<Self>) {
        let Some(client) = self.clients.get(&host).cloned() else {
            return;
        };
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.rt.spawn(async move {
            let _ = tx.send(client.list_grants().await.ok());
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Some(list)) = rx.await {
                let _ = this.update(cx, |ws, cx| {
                    ws.grants_by_server.insert(host, list);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn set_access_toast(&mut self, msg: String, cx: &mut Context<Self>) {
        self.access_toast = Some(msg.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(3))
                .await;
            let _ = this.update(cx, |ws, cx| {
                if ws.access_toast.as_deref() == Some(msg.as_str()) {
                    ws.access_toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn handle_access_action(
        &mut self,
        action: AccessAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let host = if self.access_server.is_empty() {
            self.active_server.clone()
        } else {
            self.access_server.clone()
        };

        match action {
            AccessAction::SelectServer(h) => {
                self.access_server = h.clone();
                self.refresh_grants(h, cx);
                cx.notify();
            }
            AccessAction::Refresh => {
                self.refresh_grants(host, cx);
            }
            AccessAction::OpenCreate => {
                self.access_modal.open = true;
                self.access_modal.editing_id = None;
                self.access_modal.id_input.update(cx, |i, cx| i.clear(cx));
                self.access_modal.label_input.update(cx, |i, cx| i.clear(cx));
                self.access_modal.allowed_dirs.clear();
                self.access_modal.target_servers.clear();
                self.access_modal.target_servers.insert(host.clone());
                self.access_modal.error = None;
                self.access_modal.saving = false;
                self.access_modal.folder_picker_open = false;
                self.access_modal.apply_preset("agent", cx);
                self.access_modal.id_input.read(cx).focus_handle.focus(window);
                cx.notify();
            }
            AccessAction::OpenEdit(gr) => {
                self.access_modal.load_from_grant(&gr, false, &host, cx);
                cx.notify();
            }
            AccessAction::OpenClone(gr) => {
                self.access_modal.load_from_grant(&gr, true, &host, cx);
                cx.notify();
            }
            AccessAction::OpenInvite(gr) => {
                self.invite_modal = Some(gr);
                cx.notify();
            }
            AccessAction::TogglePause(gr) => {
                let Some(client) = self.clients.get(&host).cloned() else {
                    return;
                };
                let next_status = if gr.status == "paused" {
                    "active"
                } else {
                    "paused"
                };
                let patch = PatchGrantReq {
                    status: Some(next_status.into()),
                    ..Default::default()
                };
                let id = gr.id.clone();
                let (tx, rx) = tokio::sync::oneshot::channel();
                self.rt.spawn(async move {
                    let _ = tx.send(client.update_grant(&id, &patch).await.map_err(|e| e.to_string()));
                });
                let h = host.clone();
                cx.spawn(async move |this, cx| {
                    if let Ok(res) = rx.await {
                        let _ = this.update(cx, |ws, cx| match res {
                            Ok(_) => {
                                ws.set_access_toast(format!("Worker set to {next_status}"), cx);
                                ws.refresh_grants(h, cx);
                            }
                            Err(e) => ws.set_access_toast(format!("Error: {e}"), cx),
                        });
                    }
                })
                .detach();
            }
            AccessAction::Kick(id) => {
                self.show_confirm_modal(
                    ConfirmModal {
                        title: format!("Kick worker '{id}'?"),
                        detail: format!(
                            "Immediately disconnects active sessions for '{id}' on {host}."
                        ),
                        confirm_label: "Kick Worker",
                        secondary_label: None,
                        danger: true,
                        action: ConfirmAction::AccessKick { host, id },
                    },
                    Some(window),
                    cx,
                );
            }
            AccessAction::Rotate(id) => {
                self.show_confirm_modal(
                    ConfirmModal {
                        title: format!("Rotate token for '{id}'?"),
                        detail: format!(
                            "Invalidates the current access token for '{id}' on {host} immediately. Existing devices will need the new invite link."
                        ),
                        confirm_label: "Rotate Token",
                        secondary_label: None,
                        danger: true,
                        action: ConfirmAction::AccessRotate { host, id },
                    },
                    Some(window),
                    cx,
                );
            }
            AccessAction::Delete(id) => {
                self.show_confirm_modal(
                    ConfirmModal {
                        title: format!("Delete worker '{id}'?"),
                        detail: format!(
                            "Revokes access and permanently deletes worker '{id}' from {host}. This cannot be undone."
                        ),
                        confirm_label: "Delete Worker",
                        secondary_label: None,
                        danger: true,
                        action: ConfirmAction::AccessDelete { host, id },
                    },
                    Some(window),
                    cx,
                );
            }
            AccessAction::OpenSession(sid) => {
                self.active_server = host.clone();
                self.open_session_by_id(&host, &sid, window, cx);
            }
            AccessAction::RenameSession(sid, cur) => {
                self.open_rename_modal(host, sid, cur, window, cx);
            }
            AccessAction::CloseSession(sid) => {
                self.close_remote_session(host, sid, cx);
            }
        }
    }

    fn execute_access_kick(&mut self, host: String, id: String, cx: &mut Context<Self>) {
        let Some(client) = self.clients.get(&host).cloned() else {
            return;
        };
        let (tx, rx) = tokio::sync::oneshot::channel();
        let id_c = id.clone();
        self.rt.spawn(async move {
            let _ = tx.send(client.kick_grant(&id_c).await.map_err(|e| e.to_string()));
        });
        let h = host;
        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.await {
                let _ = this.update(cx, |ws, cx| match res {
                    Ok(()) => {
                        ws.set_access_toast(format!("Kicked {id}"), cx);
                        ws.refresh_grants(h, cx);
                    }
                    Err(e) => ws.set_access_toast(format!("Kick failed: {e}"), cx),
                });
            }
        })
        .detach();
    }

    fn execute_access_rotate(&mut self, host: String, id: String, cx: &mut Context<Self>) {
        let Some(client) = self.clients.get(&host).cloned() else {
            return;
        };
        let (tx, rx) = tokio::sync::oneshot::channel();
        let id_c = id.clone();
        self.rt.spawn(async move {
            let _ = tx.send(client.rotate_grant(&id_c).await.map_err(|e| e.to_string()));
        });
        let h = host;
        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.await {
                let _ = this.update(cx, |ws, cx| match res {
                    Ok(gr) => {
                        ws.invite_modal = Some(gr);
                        ws.set_access_toast(format!("Rotated token for {id}"), cx);
                        ws.refresh_grants(h, cx);
                    }
                    Err(e) => ws.set_access_toast(format!("Rotate failed: {e}"), cx),
                });
            }
        })
        .detach();
    }

    fn execute_access_delete(&mut self, host: String, id: String, cx: &mut Context<Self>) {
        let Some(client) = self.clients.get(&host).cloned() else {
            return;
        };
        let (tx, rx) = tokio::sync::oneshot::channel();
        let id_c = id.clone();
        self.rt.spawn(async move {
            let _ = tx.send(client.delete_grant(&id_c).await.map_err(|e| e.to_string()));
        });
        let h = host;
        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.await {
                let _ = this.update(cx, |ws, cx| match res {
                    Ok(()) => {
                        ws.set_access_toast(format!("Deleted {id}"), cx);
                        ws.refresh_grants(h, cx);
                    }
                    Err(e) => ws.set_access_toast(format!("Delete failed: {e}"), cx),
                });
            }
        })
        .detach();
    }

    fn handle_access_modal_action(&mut self, action: AccessModalAction, cx: &mut Context<Self>) {
        let host = if self.access_server.is_empty() {
            self.active_server.clone()
        } else {
            self.access_server.clone()
        };

        match action {
            AccessModalAction::Preset(p) => {
                self.access_modal.apply_preset(p, cx);
            }
            AccessModalAction::ToggleReadOnly => {
                self.access_modal.read_only = !self.access_modal.read_only;
            }
            AccessModalAction::ToggleShell => {
                self.access_modal.allow_shell = !self.access_modal.allow_shell;
            }
            AccessModalAction::ToggleDesktop => {
                self.access_modal.allow_desktop = !self.access_modal.allow_desktop;
            }
            AccessModalAction::ToggleWeb => {
                self.access_modal.allow_web = !self.access_modal.allow_web;
            }
            AccessModalAction::ToggleAllAgents => {
                self.access_modal.all_agents = !self.access_modal.all_agents;
            }
            AccessModalAction::ToggleAgent(ag) => {
                self.access_modal.all_agents = false;
                if !self.access_modal.selected_agents.remove(&ag) {
                    self.access_modal.selected_agents.insert(ag);
                }
            }
            AccessModalAction::AddDirFromInput => {
                let d = self.access_modal.dir_input.read(cx).value.trim().to_string();
                if !d.is_empty() && !self.access_modal.allowed_dirs.contains(&d) {
                    self.access_modal.allowed_dirs.push(d);
                    self.access_modal.dir_input.update(cx, |i, cx| i.clear(cx));
                }
            }
            AccessModalAction::RemoveDir(idx) => {
                if idx < self.access_modal.allowed_dirs.len() {
                    self.access_modal.allowed_dirs.remove(idx);
                }
            }
            AccessModalAction::ToggleFolderPicker => {
                self.access_modal.folder_picker_open = !self.access_modal.folder_picker_open;
                if self.access_modal.folder_picker_open {
                    self.browse_access_folder(host, "~".into(), cx);
                }
            }
            AccessModalAction::BrowseFolder(path) => {
                self.browse_access_folder(host, path, cx);
            }
            AccessModalAction::PickFolder(path) => {
                if !self.access_modal.allowed_dirs.contains(&path) {
                    self.access_modal.allowed_dirs.push(path);
                }
            }
            AccessModalAction::ToggleTargetServer(srv) => {
                if self.access_modal.target_servers.contains(&srv) {
                    if self.access_modal.target_servers.len() > 1 {
                        self.access_modal.target_servers.remove(&srv);
                    }
                } else {
                    self.access_modal.target_servers.insert(srv);
                }
            }
            AccessModalAction::Close => {
                if !self.access_modal.saving {
                    self.access_modal.open = false;
                }
            }
            AccessModalAction::Submit => {
                self.submit_access_modal(host, cx);
            }
        }
        cx.notify();
    }

    fn browse_access_folder(&mut self, host: String, path: String, cx: &mut Context<Self>) {
        let Some(client) = self.clients.get(&host).cloned() else {
            return;
        };
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.rt.spawn(async move {
            let _ = tx.send(client.list_dirs("local", &path).await.ok());
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Some(listing)) = rx.await {
                let _ = this.update(cx, |ws, cx| {
                    ws.access_modal.folder_listing = Some(listing);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn submit_access_modal(&mut self, host: String, cx: &mut Context<Self>) {
        if self.access_modal.saving {
            return;
        }
        let id = self.access_modal.id_input.read(cx).value.trim().to_string();
        let label = self.access_modal.label_input.read(cx).value.trim().to_string();
        if self.access_modal.editing_id.is_none() {
            if let Err(msg) = validate_worker_id(&id) {
                self.access_modal.error = Some(msg.into());
                cx.notify();
                return;
            }
        } else if id.is_empty() {
            self.access_modal.error = Some("Worker ID is required".into());
            cx.notify();
            return;
        }
        let raw_max_sessions = self.access_modal.max_sessions_input.read(cx).value.clone();
        let max_sessions = match parse_positive_quota(&raw_max_sessions, "Max sessions") {
            Ok(v) => v,
            Err(msg) => {
                self.access_modal.error = Some(msg);
                cx.notify();
                return;
            }
        };
        let raw_memory_mb = self.access_modal.memory_mb_input.read(cx).value.clone();
        let memory_mb = match parse_positive_quota(&raw_memory_mb, "Memory (MB)") {
            Ok(v) => v,
            Err(msg) => {
                self.access_modal.error = Some(msg);
                cx.notify();
                return;
            }
        };
        let raw_cpu_percent = self.access_modal.cpu_percent_input.read(cx).value.clone();
        let cpu_percent = match parse_positive_quota(&raw_cpu_percent, "CPU (%)") {
            Ok(v) => v,
            Err(msg) => {
                self.access_modal.error = Some(msg);
                cx.notify();
                return;
            }
        };
        let allowed_agents = if self.access_modal.all_agents {
            None
        } else {
            Some(self.access_modal.selected_agents.iter().cloned().collect())
        };
        let allowed_dirs = self.access_modal.allowed_dirs.clone();
        let read_only = self.access_modal.read_only;
        let allow_shell = self.access_modal.allow_shell;
        let allow_desktop = self.access_modal.allow_desktop;
        let allow_web = self.access_modal.allow_web;

        self.access_modal.saving = true;
        self.access_modal.error = None;

        if let Some(edit_id) = self.access_modal.editing_id.clone() {
            let Some(client) = self.clients.get(&host).cloned() else {
                self.access_modal.saving = false;
                self.access_modal.error = Some("Server client unavailable".into());
                return;
            };
            let patch = PatchGrantReq {
                label: Some(label),
                read_only: Some(read_only),
                allow_shell: Some(allow_shell),
                allow_desktop: Some(allow_desktop),
                allow_web: Some(allow_web),
                allowed_agents: Some(allowed_agents),
                allowed_dirs: Some(allowed_dirs),
                max_sessions: Some(max_sessions),
                memory_mb: Some(memory_mb),
                cpu_percent: Some(cpu_percent),
                ..Default::default()
            };
            let (tx, rx) = tokio::sync::oneshot::channel();
            self.rt.spawn(async move {
                let _ = tx.send(
                    client
                        .update_grant(&edit_id, &patch)
                        .await
                        .map_err(|e| e.to_string()),
                );
            });
            cx.spawn(async move |this, cx| {
                if let Ok(res) = rx.await {
                    let _ = this.update(cx, |ws, cx| {
                        ws.access_modal.saving = false;
                        match res {
                            Ok(_) => {
                                ws.access_modal.open = false;
                                ws.set_access_toast("Worker updated".into(), cx);
                                ws.refresh_grants(host, cx);
                            }
                            Err(e) => ws.access_modal.error = Some(e),
                        }
                        cx.notify();
                    });
                }
            })
            .detach();
        } else {
            let targets: Vec<String> = if self.access_modal.target_servers.is_empty() {
                vec![host.clone()]
            } else {
                self.access_modal.target_servers.iter().cloned().collect()
            };
            let target_clients: Vec<(String, NodeClient)> = targets
                .into_iter()
                .filter_map(|h| self.clients.get(&h).cloned().map(|c| (h, c)))
                .collect();
            let req = CreateGrantReq {
                id,
                label,
                read_only,
                allow_desktop,
                allow_web,
                allow_shell,
                allowed_agents,
                isolated_agents: Vec::new(),
                allowed_dirs,
                max_sessions,
                memory_mb,
                cpu_percent,
                expires_at: 0,
            };
            let (tx, rx) = tokio::sync::oneshot::channel();
            self.rt.spawn(async move {
                let mut first_created: Option<GrantView> = None;
                for (srv_name, client) in target_clients {
                    match client.create_grant(&req).await {
                        Ok(gr) => {
                            if first_created.is_none() {
                                first_created = Some(gr);
                            }
                        }
                        Err(e) => {
                            let _ = tx.send(Err(format!("{srv_name}: {e}")));
                            return;
                        }
                    }
                }
                let _ = tx.send(Ok(first_created));
            });
            cx.spawn(async move |this, cx| {
                if let Ok(res) = rx.await {
                    let _ = this.update(cx, |ws, cx| {
                        ws.access_modal.saving = false;
                        match res {
                            Ok(created) => {
                                ws.access_modal.open = false;
                                ws.invite_modal = created;
                                ws.set_access_toast("Worker created".into(), cx);
                                ws.refresh_grants(host, cx);
                            }
                            Err(e) => ws.access_modal.error = Some(e),
                        }
                        cx.notify();
                    });
                }
            })
            .detach();
        }
    }

    fn build_palette_items(&self) -> Vec<PaletteItem> {
        let mut items = Vec::new();

        for srv in &self.config.servers {
            items.push(PaletteItem {
                title: format!("Server: {}", srv.host),
                subtitle: if srv.is_node() {
                    srv.base_url()
                } else {
                    "SSH host".into()
                },
                badge: srv.display_group().to_string(),
                action: PaletteAction::SwitchServer(srv.host.clone()),
            });
        }

        for (host, list) in &self.sessions_by_server {
            for s in list {
                items.push(PaletteItem {
                    title: format!("{} · {}", host, s.display_title()),
                    subtitle: format!("{} · {}", s.agent, s.dir),
                    badge: if s.waiting {
                        "WAITING".into()
                    } else if s.exited {
                        "EXITED".into()
                    } else {
                        "SESSION".into()
                    },
                    action: PaletteAction::OpenSession {
                        server: host.clone(),
                        session_id: s.id.clone(),
                    },
                });
            }
        }

        items.extend([
            PaletteItem {
                title: "New Session".into(),
                subtitle: "Launch an AI agent or shell".into(),
                badge: "Ctrl+Shift+N".into(),
                action: PaletteAction::NewSession,
            },
            PaletteItem {
                title: "Next Open Tab".into(),
                subtitle: "Switch to the next open session or file tab".into(),
                badge: "Ctrl+Tab".into(),
                action: PaletteAction::NextTab,
            },
            PaletteItem {
                title: "Previous Open Tab".into(),
                subtitle: "Switch to the previous open session or file tab".into(),
                badge: "Ctrl+Shift+Tab".into(),
                action: PaletteAction::PrevTab,
            },
            PaletteItem {
                title: "Rename Active Session".into(),
                subtitle: "Set custom session label".into(),
                badge: "Alt+R".into(),
                action: PaletteAction::RenameActiveSession,
            },
            PaletteItem {
                title: "Toggle Code | Agent Split".into(),
                subtitle: "Show Code and Agent blocks side-by-side".into(),
                badge: "Ctrl+\\".into(),
                action: PaletteAction::ToggleSplit,
            },
            PaletteItem {
                title: if self.code_window.is_some() {
                    "Dock File View to Main Window".into()
                } else {
                    "Pop Out File View to Fullscreen Window".into()
                },
                subtitle: "Open editor in its own OS window for Alt+Tab switching".into(),
                badge: "Ctrl+Shift+O".into(),
                action: PaletteAction::ToggleCodeWindow,
            },
            PaletteItem {
                title: if self.settings.open_files_in_window {
                    "Open Files in Separate Window: ON (switch to inline split)".into()
                } else {
                    "Open Files in Separate Window: OFF (switch to full window)".into()
                },
                subtitle: "Choose whether clicked files & terminal links open in a full OS window".into(),
                badge: "FILES".into(),
                action: PaletteAction::ToggleOpenFilesInWindow,
            },
            PaletteItem {
                title: "Swap Code & Agent Blocks".into(),
                subtitle: "Flip Left and Right workbench blocks".into(),
                badge: "LAYOUT".into(),
                action: PaletteAction::SwapBlocks,
            },
            PaletteItem {
                title: "Toggle Explorer Side Bar".into(),
                subtitle: "Show or hide Explorer sidebar".into(),
                badge: "Ctrl+Shift+B".into(),
                action: PaletteAction::ToggleSidebar,
            },
            PaletteItem {
                title: "Dock Explorer Left / Right".into(),
                subtitle: "Move Explorer sidebar to the opposite edge".into(),
                badge: "LAYOUT".into(),
                action: PaletteAction::ToggleSidebarSide,
            },
            PaletteItem {
                title: "Access Control".into(),
                subtitle: "Workers, limits, sessions & QR".into(),
                badge: "ACCESS".into(),
                action: PaletteAction::ToggleAccess,
            },
            PaletteItem {
                title: "SRV Arcade 3D".into(),
                subtitle: "37 GPU 3D ASCII games & live Ronin courtyard".into(),
                badge: "ARCADE".into(),
                action: PaletteAction::ToggleArcade,
            },
            PaletteItem {
                title: "Toggle Prompt Composer".into(),
                subtitle: "Bottom multi-line prompt panel".into(),
                badge: "Ctrl+Shift+M".into(),
                action: PaletteAction::ToggleComposer,
            },
            PaletteItem {
                title: "Paste Clipboard Image / Text".into(),
                subtitle: "Upload screenshot or paste text".into(),
                badge: "Ctrl+V".into(),
                action: PaletteAction::PasteClipboard,
            },
            PaletteItem {
                title: "Remote-SSH: Add Server".into(),
                subtitle: "Onboard a new Linux node".into(),
                badge: "ONBOARD".into(),
                action: PaletteAction::OpenOnboard,
            },
            PaletteItem {
                title: "Check & Install Updates".into(),
                subtitle: "1-click check, download, verify SHA-256 and relaunch".into(),
                badge: "UPDATE".into(),
                action: PaletteAction::CheckUpdates,
            },
            PaletteItem {
                title: "Keyboard Shortcuts".into(),
                subtitle: "Quick reference for all workbench, tab & terminal shortcuts".into(),
                badge: "Ctrl+Shift+?".into(),
                action: PaletteAction::SwitchServer(SHORTCUTS_PALETTE_SENTINEL.into()),
            },
        ]);

        items
    }

    fn submit_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.palette.open {
            return;
        }
        let all = self.build_palette_items();
        let filtered = self.palette.filtered_items(all, cx);
        if filtered.is_empty() {
            return;
        }
        let idx = self.palette.selected.min(filtered.len().saturating_sub(1));
        let action = filtered[idx].action.clone();
        self.execute_palette_action(action, window, cx);
    }

    fn execute_palette_action(
        &mut self,
        action: PaletteAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.palette.open = false;
        self.palette.input.update(cx, |i, cx| i.clear(cx));
        match action {
            PaletteAction::SwitchServer(host) if host == SHORTCUTS_PALETTE_SENTINEL => {
                self.shortcuts_modal = true;
            }
            PaletteAction::SwitchServer(host) => {
                self.active_server = host;
                self.transition_view_mode(ViewMode::Terminal, cx);
                self.restore_focus(window, cx);
            }
            PaletteAction::OpenSession { server, session_id } => {
                self.active_server = server.clone();
                self.open_session_by_id(&server, &session_id, window, cx);
            }
            PaletteAction::NewSession => self.open_new_session_modal(window, cx),
            PaletteAction::NextTab => self.switch_tab_relative(1, window, cx),
            PaletteAction::PrevTab => self.switch_tab_relative(-1, window, cx),
            PaletteAction::RenameActiveSession => {
                if let Some((host, s, _)) = self.active_session_info(cx) {
                    self.open_rename_modal(host, s.id, s.name, window, cx);
                }
            }
            PaletteAction::ToggleSplit => {
                self.toggle_split(cx);
                self.restore_focus(window, cx);
            }
            PaletteAction::ToggleCodeWindow => self.toggle_code_window(cx),
            PaletteAction::ToggleOpenFilesInWindow => {
                self.settings.open_files_in_window = !self.settings.open_files_in_window;
                self.persist_layout();
                self.show_toast(
                    if self.settings.open_files_in_window {
                        "Files will now open in a full-size separate window"
                    } else {
                        "Files will now open inline in split File View"
                    },
                    false,
                    cx,
                );
                self.restore_focus(window, cx);
                cx.notify();
            }
            PaletteAction::SwapBlocks => {
                self.swap_blocks(cx);
                self.restore_focus(window, cx);
            }
            PaletteAction::ToggleSidebar => {
                self.toggle_sidebar(cx);
                self.restore_focus(window, cx);
            }
            PaletteAction::ToggleSidebarSide => {
                let next_right = !self.settings.sidebar_right;
                self.dock_sidebar(next_right, cx);
                self.restore_focus(window, cx);
            }
            PaletteAction::ToggleAccess => {
                if self.view_mode == ViewMode::Access {
                    self.set_view_mode(ViewMode::Terminal, Some(window), cx);
                } else {
                    self.access_server = self.active_server.clone();
                    self.refresh_grants(self.access_server.clone(), cx);
                    self.set_view_mode(ViewMode::Access, Some(window), cx);
                }
            }
            PaletteAction::ToggleArcade => {
                let next = if self.view_mode == ViewMode::Arcade {
                    ViewMode::Terminal
                } else {
                    ViewMode::Arcade
                };
                self.set_view_mode(next, Some(window), cx);
            }
            PaletteAction::ToggleComposer => self.toggle_composer(window, cx),
            PaletteAction::PasteClipboard => {
                if let Some(pane) = self.active_pane() {
                    pane.update(cx, |p, cx| p.paste_from_clipboard(cx));
                }
                self.restore_focus(window, cx);
            }
            PaletteAction::OpenOnboard => {
                self.open_onboard_modal(OnboardTab::Join, window, cx);
            }
            PaletteAction::CheckUpdates => {
                self.check_for_updates(true, cx);
                self.restore_focus(window, cx);
            }
        }
        cx.notify();
    }

    fn send_quick_action(&mut self, cmd: &str, cx: &mut Context<Self>) {
        if let Some(pane) = self.active_pane() {
            let (host, sid) = {
                let p = pane.read(cx);
                (p.server_host.clone(), p.session.id.clone())
            };
            self.session_notifier.record_user_input(
                &host,
                &sid,
                cmd != "^C",
                std::time::Instant::now(),
            );
            pane.update(cx, |p, _| {
                if cmd == "^C" {
                    p.send_raw_bytes(vec![0x03]);
                } else {
                    p.send_text_and_enter(cmd);
                }
            });
        }
    }

    fn send_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let txt = self.composer_input.read(cx).value.trim().to_string();
        if txt.is_empty() {
            return;
        }
        if let Some(pane) = self.active_pane() {
            let (host, sid) = {
                let p = pane.read(cx);
                (p.server_host.clone(), p.session.id.clone())
            };
            self.session_notifier.record_user_input(
                &host,
                &sid,
                true,
                std::time::Instant::now(),
            );
            pane.update(cx, |p, _| p.send_text_and_enter(&txt));
            pane.read(cx).focus_handle.focus(window);
        }
        self.composer_input.update(cx, |i, cx| i.clear(cx));
        self.composer_open = false;
        cx.notify();
    }

    fn has_blocking_overlay(&self) -> bool {
        should_block_background_hotkeys(
            self.confirm_modal.is_some(),
            self.shortcuts_modal,
            self.palette.open,
            self.new_session_modal.open,
            self.rename_modal.open,
            self.file_prompt_modal.open,
            self.onboard.open,
            self.invite_modal.is_some(),
            self.access_modal.open,
            self.context_menu.open,
            self.transfers_open,
        )
    }

    fn dismiss_top_overlay(&mut self, cx: &mut Context<Self>) -> bool {
        if self.context_menu.open {
            self.context_menu.close();
            self.context_menu_window = None;
            true
        } else if self.confirm_modal.is_some() {
            self.confirm_modal = None;
            self.confirm_modal_window = None;
            true
        } else if self.shortcuts_modal {
            self.shortcuts_modal = false;
            true
        } else if self.file_prompt_modal.open {
            if !self.file_prompt_modal.submitting {
                self.file_prompt_modal.open = false;
            }
            true
        } else if self.path_editing {
            self.path_editing = false;
            true
        } else if self.palette.open {
            self.palette.open = false;
            true
        } else if self.rename_modal.open {
            self.rename_modal.open = false;
            true
        } else if self.new_session_modal.open {
            if !self.new_session_modal.creating {
                self.new_session_modal.open = false;
            }
            true
        } else if self.onboard.open {
            if !self.onboard.running {
                self.onboard.open = false;
            }
            true
        } else if self.invite_modal.is_some() {
            self.invite_modal = None;
            self.qr_copied_key = None;
            true
        } else if self.access_modal.open {
            if !self.access_modal.saving {
                self.access_modal.open = false;
            }
            true
        } else if self.transfers_open {
            self.transfers_open = false;
            true
        } else if self.composer_open {
            self.composer_open = false;
            true
        } else if self.view_mode == ViewMode::Arcade
            && self.arcade_view.as_ref().is_some_and(|a| {
                let r = a.read(cx);
                r.is_playing() || r.has_open_overlay()
            })
        {
            false
        } else if self.view_mode != ViewMode::Terminal {
            self.transition_view_mode(ViewMode::Terminal, cx);
            true
        } else {
            false
        }
    }

    fn handle_capture_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        let mods = ks.modifiers;
        if !mods.control
            && !mods.alt
            && !mods.platform
            && ks.key.eq_ignore_ascii_case("escape")
            && self.dismiss_top_overlay(cx)
        {
            cx.stop_propagation();
            self.restore_focus(window, cx);
            cx.notify();
            return;
        }
        if self.confirm_modal.is_some()
            && !mods.control
            && !mods.alt
            && !mods.platform
            && (ks.key.eq_ignore_ascii_case("enter") || ks.key.eq_ignore_ascii_case("return"))
        {
            cx.stop_propagation();
            self.confirm_modal_primary(Some(window), cx);
            return;
        }
        let modal_open = self.has_blocking_overlay();
        if !modal_open {
            if let Some(tab_cmd) = crate::terminal::emulator::match_tab_hotkey(
                &ks.key,
                ks.key_char.as_deref(),
                mods.control,
                mods.alt,
                mods.shift,
                mods.platform,
            ) {
                cx.stop_propagation();
                match tab_cmd {
                    crate::terminal::emulator::TabHotkey::Next => {
                        self.switch_tab_relative(1, window, cx);
                    }
                    crate::terminal::emulator::TabHotkey::Prev => {
                        self.switch_tab_relative(-1, window, cx);
                    }
                    crate::terminal::emulator::TabHotkey::Index(idx) => {
                        self.switch_tab_index(idx, window, cx);
                    }
                }
            }
        }
    }

    fn handle_global_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        let key = ks.key.to_ascii_lowercase();
        let mods = ks.modifiers;

        if self.new_session_modal.open
            && !mods.control
            && !mods.alt
            && !mods.platform
            && (key == "enter" || key == "return")
        {
            cx.stop_propagation();
            self.submit_new_session(window, cx);
            return;
        }

        if key == "escape" && self.dismiss_top_overlay(cx) {
            cx.stop_propagation();
            self.restore_focus(window, cx);
            cx.notify();
            return;
        }

        let Some(cmd) = match_workbench_hotkey(
            &key,
            ks.key_char.as_deref(),
            mods.control,
            mods.alt,
            mods.shift,
            mods.platform,
        ) else {
            return;
        };

        // Block background workbench shortcuts whenever a modal/popover is active
        // (except toggling Command Palette itself or Shortcuts modal itself).
        let blocking = self.has_blocking_overlay();
        if blocking {
            let allow_self_toggle = (cmd == WorkbenchHotkey::TogglePalette && self.palette.open && self.confirm_modal.is_none())
                || (cmd == WorkbenchHotkey::ToggleShortcuts && self.shortcuts_modal && self.confirm_modal.is_none());
            if !allow_self_toggle {
                return;
            }
        }

        cx.stop_propagation();
        match cmd {
            WorkbenchHotkey::CloseTab => self.close_focused_tab(window, cx),
            WorkbenchHotkey::TogglePalette => self.open_palette(window, cx),
            WorkbenchHotkey::ToggleComposer => self.toggle_composer(window, cx),
            WorkbenchHotkey::ToggleSidebar => self.toggle_sidebar(cx),
            WorkbenchHotkey::ToggleSplit => self.toggle_split(cx),
            WorkbenchHotkey::ToggleCodeWindow => self.toggle_code_window(cx),
            WorkbenchHotkey::NewSession => self.open_new_session_modal(window, cx),
            WorkbenchHotkey::ToggleSettings => {
                let next = if self.view_mode == ViewMode::Settings {
                    ViewMode::Terminal
                } else {
                    ViewMode::Settings
                };
                self.set_view_mode(next, Some(window), cx);
            }
            WorkbenchHotkey::ZoomIn { ui_only } => {
                self.adjust_font_size(Some(if ui_only { 0.05 } else { 0.5 }), ui_only, cx);
            }
            WorkbenchHotkey::ZoomOut { ui_only } => {
                self.adjust_font_size(Some(if ui_only { -0.05 } else { -0.5 }), ui_only, cx);
            }
            WorkbenchHotkey::ZoomReset { ui_only } => {
                self.adjust_font_size(None, ui_only, cx);
            }
            WorkbenchHotkey::RenameSession => {
                if let Some((host, s, _)) = self.active_session_info(cx) {
                    self.open_rename_modal(host, s.id, s.name, window, cx);
                }
            }
            WorkbenchHotkey::ToggleShortcuts => {
                self.shortcuts_modal = !self.shortcuts_modal;
                if !self.shortcuts_modal {
                    self.restore_focus(window, cx);
                }
                cx.notify();
            }
        }
    }

    fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette.open = !self.palette.open;
        self.palette.selected = 0;
        if self.palette.open {
            self.palette.input.update(cx, |i, cx| i.clear(cx));
            self.palette.input.read(cx).focus_handle.focus(window);
        } else {
            self.restore_focus(window, cx);
        }
        cx.notify();
    }

    fn waiting_sessions_count(&self) -> usize {
        self.sessions_by_server
            .values()
            .flat_map(|v| v.iter())
            .filter(|s| s.waiting && !s.exited)
            .count()
    }

    /// Scaled, rounded VS Code Title Bar with SRV logo, menubar, Command Center pill, and Layout Controls.
    fn render_titlebar_update_pill(&self, cx: &mut Context<Self>) -> AnyElement {
        let cur_ver = updater::app_version();
        let countdown = self.update_restart_countdown;

        match &self.update_status {
            UpdateStatus::Checking => {
                let pill = div()
                    .id("tb-update-pill")
                    .h(theme::s(24.0))
                    .pl(theme::s(9.0))
                    .pr(theme::s(4.0))
                    .rounded(theme::s(7.0))
                    .bg(theme::bg_surface())
                    .border_1()
                    .border_color(theme::accent())
                    .hover(|s| s.bg(theme::bg_elevated()))
                    .active(|s| s.opacity(0.75))
                    .tooltip(tooltip::tip(
                        "Checking Mirror & GitHub — Click to view Updates settings",
                        None,
                    ))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(theme::s(5.0))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|ws, _, window, cx| {
                            cx.stop_propagation();
                            ws.settings_tab = SettingsTab::Updates;
                            ws.set_view_mode(ViewMode::Settings, Some(window), cx);
                        }),
                    )
                    .child(icons::icon(icons::REFRESH, 12.0, theme::accent_link()))
                    .child(
                        div()
                            .whitespace_nowrap()
                            .font_family(theme::mono_font_family())
                            .text_size(theme::st(10.5))
                            .text_color(theme::accent_link())
                            .child("Checking…"),
                    )
                    .child(
                        div()
                            .id("tb-update-cancel-check")
                            .w(theme::s(18.0))
                            .h(theme::s(18.0))
                            .rounded(theme::s(4.0))
                            .hover(|s| s.bg(theme::bg_canvas()))
                            .tooltip(tooltip::tip("Cancel update check", None))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|ws, _, _, cx| {
                                    cx.stop_propagation();
                                    ws.cancel_update(cx);
                                }),
                            )
                            .child(icons::icon(icons::CLOSE, 10.5, theme::ink_secondary())),
                    );
                if self.settings.reduced_motion {
                    pill.into_any_element()
                } else {
                    pill.with_animation(
                        "tb-upd-check-pulse",
                        Animation::new(Duration::from_millis(900))
                            .repeat()
                            .with_easing(gpui::pulsating_between(0.65, 1.0)),
                        |el, v| el.opacity(v),
                    )
                    .into_any_element()
                }
            }

            UpdateStatus::Downloading {
                version,
                bytes_done,
                bytes_total,
                speed_bps,
                source,
                ..
            } => {
                let tot = (*bytes_total).max(*bytes_done).max(1);
                let frac = ((*bytes_done as f64) / (tot as f64)).clamp(0.0, 1.0) as f32;
                let pct = (frac * 100.0).round().clamp(0.0, 100.0) as u32;
                let spd = format_update_speed(*speed_bps);
                let ver_s = version.as_deref().unwrap_or("update");
                let tip_text = format!(
                    "Downloading {ver_s} via {source} ({spd}) — Click to view Updates settings"
                );
                div()
                    .id("tb-update-pill")
                    .relative()
                    .h(theme::s(24.0))
                    .pl(theme::s(9.0))
                    .pr(theme::s(4.0))
                    .rounded(theme::s(7.0))
                    .bg(theme::bg_surface())
                    .border_1()
                    .border_color(theme::accent())
                    .overflow_hidden()
                    .hover(|s| s.border_color(theme::accent_link()))
                    .active(|s| s.opacity(0.8))
                    .tooltip(tooltip::tip(tip_text, None))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(theme::s(5.0))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|ws, _, window, cx| {
                            cx.stop_propagation();
                            ws.settings_tab = SettingsTab::Updates;
                            ws.set_view_mode(ViewMode::Settings, Some(window), cx);
                        }),
                    )
                    // Smooth inline progress fill behind text
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left_0()
                            .w(relative(frac))
                            .bg(theme::selection_tint()),
                    )
                    .child(icons::icon(icons::CLOUD_DOWNLOAD, 12.0, theme::accent_link()))
                    .child(
                        div()
                            .whitespace_nowrap()
                            .font_family(theme::mono_font_family())
                            .text_size(theme::st(10.5))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(theme::ink_bright())
                            .child(SharedString::from(format!("{pct}% · {spd}"))),
                    )
                    .child(
                        div()
                            .id("tb-update-cancel-dl")
                            .w(theme::s(18.0))
                            .h(theme::s(18.0))
                            .rounded(theme::s(4.0))
                            .hover(|s| s.bg(theme::bg_elevated()))
                            .tooltip(tooltip::tip("Cancel download", None))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|ws, _, _, cx| {
                                    cx.stop_propagation();
                                    ws.cancel_update(cx);
                                }),
                            )
                            .child(icons::icon(icons::CLOSE, 10.5, theme::ink_secondary())),
                    )
                    .into_any_element()
            }

            UpdateStatus::Verifying { version, .. } => {
                let ver_s = version.as_deref().unwrap_or("update");
                div()
                    .id("tb-update-pill")
                    .h(theme::s(24.0))
                    .px(theme::s(9.0))
                    .rounded(theme::s(7.0))
                    .bg(theme::selection_tint())
                    .border_1()
                    .border_color(theme::accent())
                    .hover(|s| s.border_color(theme::accent_link()))
                    .tooltip(tooltip::tip(
                        format!("Verifying SHA-256 for {ver_s} — Click to view Updates settings"),
                        None,
                    ))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(theme::s(5.0))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|ws, _, window, cx| {
                            cx.stop_propagation();
                            ws.settings_tab = SettingsTab::Updates;
                            ws.set_view_mode(ViewMode::Settings, Some(window), cx);
                        }),
                    )
                    .child(icons::icon(icons::CHECK, 12.0, theme::accent_link()))
                    .child(
                        div()
                            .whitespace_nowrap()
                            .font_family(theme::mono_font_family())
                            .text_size(theme::st(10.5))
                            .text_color(theme::ink_bright())
                            .child("Verifying…"),
                    )
                    .into_any_element()
            }

            UpdateStatus::Applied { version, .. } => {
                let ver_tag = version.as_deref().unwrap_or("new build");
                let label = if let Some(secs) = countdown {
                    format!("{ver_tag} · Restart {secs}s")
                } else {
                    "Update Ready — Restart".to_string()
                };
                div()
                    .flex()
                    .items_center()
                    .gap(theme::s(3.0))
                    .child(
                        div()
                            .id("tb-update-pill")
                            .h(theme::s(24.0))
                            .px(theme::s(9.0))
                            .rounded(theme::s(7.0))
                            .bg(theme::ready_tint())
                            .border_1()
                            .border_color(theme::ready())
                            .hover(|s| s.bg(theme::bg_elevated()))
                            .active(|s| s.opacity(0.75))
                            .tooltip(tooltip::tip(
                                format!("SRV {ver_tag} installed — Click to restart now"),
                                None,
                            ))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(theme::s(5.0))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|ws, _, _, cx| {
                                    cx.stop_propagation();
                                    ws.restart_for_update(cx);
                                }),
                            )
                            .child(icons::icon(icons::ARROW_UP, 12.0, theme::ready()))
                            .child(
                                div()
                                    .whitespace_nowrap()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.5))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme::ready())
                                    .child(SharedString::from(label)),
                            ),
                    )
                    .when(countdown.is_some(), |row| {
                        row.child(
                            div()
                                .id("tb-update-cancel-restart")
                                .w(theme::s(20.0))
                                .h(theme::s(24.0))
                                .rounded(theme::s(6.0))
                                .hover(|s| s.bg(theme::bg_elevated()))
                                .tooltip(tooltip::tip("Cancel auto-restart", None))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|ws, _, _, cx| {
                                        cx.stop_propagation();
                                        ws.cancel_update(cx);
                                    }),
                                )
                                .child(icons::icon(icons::CLOSE, 11.0, theme::ink_secondary())),
                        )
                    })
                    .into_any_element()
            }

            UpdateStatus::UpToDate { latest } => {
                let ver_label = latest
                    .as_deref()
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| format!("v{cur_ver}"));
                div()
                    .id("tb-update-pill")
                    .h(theme::s(24.0))
                    .px(theme::s(8.0))
                    .rounded(theme::s(7.0))
                    .bg(theme::bg_surface())
                    .border_1()
                    .border_color(theme::border_subtle())
                    .hover(|s| s.bg(theme::bg_elevated()).border_color(theme::border_strong()))
                    .active(|s| s.opacity(0.75))
                    .tooltip(tooltip::tip(
                        format!("Up to date ({ver_label}) — Click to check again"),
                        None,
                    ))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(theme::s(4.0))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|ws, _, _, cx| {
                            cx.stop_propagation();
                            ws.check_for_updates(true, cx);
                        }),
                    )
                    .child(icons::icon(icons::CHECK, 11.5, theme::ready()))
                    .child(
                        div()
                            .whitespace_nowrap()
                            .font_family(theme::mono_font_family())
                            .text_size(theme::st(10.5))
                            .text_color(theme::ink_secondary())
                            .child(SharedString::from(ver_label)),
                    )
                    .into_any_element()
            }

            UpdateStatus::ManualAction { message, .. } => div()
                .id("tb-update-pill")
                .h(theme::s(24.0))
                .px(theme::s(8.0))
                .rounded(theme::s(7.0))
                .bg(theme::waiting_tint())
                .border_1()
                .border_color(theme::waiting())
                .hover(|s| s.bg(theme::bg_elevated()))
                .active(|s| s.opacity(0.75))
                .tooltip(tooltip::tip(message.clone(), None))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap(theme::s(5.0))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|ws, _, window, cx| {
                        cx.stop_propagation();
                        ws.settings_tab = SettingsTab::Updates;
                        ws.set_view_mode(ViewMode::Settings, Some(window), cx);
                    }),
                )
                .child(icons::icon(icons::CLOUD_DOWNLOAD, 12.0, theme::waiting()))
                .child(
                    div()
                        .whitespace_nowrap()
                        .font_family(theme::mono_font_family())
                        .text_size(theme::st(10.5))
                        .text_color(theme::waiting())
                        .child("Update"),
                )
                .into_any_element(),

            UpdateStatus::Error(err) => div()
                .id("tb-update-pill")
                .h(theme::s(24.0))
                .px(theme::s(8.0))
                .rounded(theme::s(7.0))
                .bg(theme::danger_tint())
                .border_1()
                .border_color(theme::danger())
                .hover(|s| s.bg(theme::bg_elevated()))
                .active(|s| s.opacity(0.75))
                .tooltip(tooltip::tip(
                    format!("Update failed: {err} — Click to retry"),
                    None,
                ))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap(theme::s(5.0))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|ws, _, _, cx| {
                        cx.stop_propagation();
                        ws.check_for_updates(true, cx);
                    }),
                )
                .child(icons::icon(icons::REFRESH, 11.5, theme::danger()))
                .child(
                    div()
                        .whitespace_nowrap()
                        .font_family(theme::mono_font_family())
                        .text_size(theme::st(10.5))
                        .text_color(theme::danger())
                        .child("Retry Update"),
                )
                .into_any_element(),

            UpdateStatus::Idle => div()
                .id("tb-update-pill")
                .h(theme::s(24.0))
                .px(theme::s(8.0))
                .rounded(theme::s(7.0))
                .bg(theme::bg_surface())
                .border_1()
                .border_color(theme::border_subtle())
                .hover(|s| {
                    s.bg(theme::bg_elevated())
                        .border_color(theme::border_strong())
                        .text_color(theme::ink_bright())
                })
                .active(|s| s.opacity(0.75))
                .tooltip(tooltip::tip(
                    format!("SRV v{cur_ver} — Click to check & install updates in 1 click"),
                    None,
                ))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap(theme::s(5.0))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|ws, _, _, cx| {
                        cx.stop_propagation();
                        ws.check_for_updates(true, cx);
                    }),
                )
                .child(icons::icon(icons::REFRESH, 11.5, theme::ink_secondary()))
                .child(
                    div()
                        .whitespace_nowrap()
                        .font_family(theme::mono_font_family())
                        .text_size(theme::st(10.5))
                        .text_color(theme::ink_primary())
                        .child("Update"),
                )
                .into_any_element(),
        }
    }

    fn render_title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let active_meta = self.active_session_info(cx);
        let cmd_center_label = match &active_meta {
            Some((host, sess, _)) => format!("{} — {}", host, sess.display_title()),
            None => {
                if self.active_server.is_empty() {
                    "SRV — Search servers, sessions, commands".to_string()
                } else {
                    format!("{} — Search sessions, commands", self.active_server)
                }
            }
        };
        let in_access = self.view_mode == ViewMode::Access;

        div()
            .h(theme::s(36.0))
            .px(theme::s(10.0))
            .bg(theme::bg_rail())
            .border_b_1()
            .border_color(theme::border_subtle())
            .flex()
            .items_center()
            .justify_between()
            .gap(theme::s(10.0))
            .overflow_hidden()
            // Left: Calm Brand mark + wordmark
            .child(
                div()
                    .flex_1()
                    .min_w(theme::s(120.0))
                    .flex()
                    .items_center()
                    .gap(theme::s(6.0))
                    .overflow_hidden()
                    .child(
                        div()
                            .w(theme::s(26.0))
                            .h(theme::s(24.0))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(sidebar::render_srv_mark(17.0, theme::accent())),
                    )
                    .child(
                        div()
                            .whitespace_nowrap()
                            .text_size(theme::st(12.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme::ink_secondary())
                            .child("SRV"),
                    ),
            )
            // Center: Rounded Command Center pill
            .child(
                div()
                    .id("vscode-command-center")
                    .flex_1()
                    .min_w(theme::s(150.0))
                    .max_w(theme::s(460.0))
                    .h(theme::s(24.0))
                    .px(theme::s(11.0))
                    .rounded(theme::s(8.0))
                    .bg(theme::bg_surface())
                    .border_1()
                    .border_color(if self.palette.open {
                        theme::accent()
                    } else {
                        theme::border_strong()
                    })
                    .hover(|s| s.bg(theme::bg_elevated()).border_color(theme::border_widget()))
                    .active(|s| s.opacity(0.75))
                    .tooltip(tooltip::tip(
                        "Search servers, sessions & commands",
                        Some("Ctrl+Shift+P"),
                    ))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(theme::s(6.0))
                    .overflow_hidden()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|ws, _, window, cx| {
                            cx.stop_propagation();
                            ws.open_palette(window, cx);
                        }),
                    )
                    .child(icons::icon(icons::SEARCH, 13.0, theme::ink_secondary()))
                    .child(
                        div()
                            .min_w_0()
                            .whitespace_nowrap()
                            .text_size(theme::st(12.0))
                            .text_color(theme::ink_primary())
                            .overflow_hidden()
                            .child(SharedString::from(cmd_center_label)),
                    )
                    .child(
                        div()
                            .ml(theme::s(4.0))
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .font_family(theme::mono_font_family())
                            .text_size(theme::st(10.0))
                            .text_color(theme::ink_muted())
                            .child("Ctrl+Shift+P"),
                    ),
            )
            // Right: Update Pill + Focused Layout Controls (Sidebar, Files Window, Split)
            .child(
                div()
                    .flex_1()
                    .min_w(theme::s(180.0))
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(theme::s(2.0))
                    .child(self.render_titlebar_update_pill(cx))
                    .child(
                        div()
                            .w(px(1.0))
                            .h(theme::s(14.0))
                            .mx(theme::s(4.0))
                            .flex_shrink_0()
                            .bg(theme::border_subtle()),
                    )
                    .child(titlebar_icon_btn(
                        "tb-toggle-sidebar",
                        "Toggle Primary Side Bar",
                        Some("Ctrl+Shift+B"),
                        if self.settings.sidebar_right {
                            if self.sidebar_open {
                                icons::LAYOUT_SIDEBAR_RIGHT
                            } else {
                                icons::LAYOUT_SIDEBAR_RIGHT_OFF
                            }
                        } else if self.sidebar_open {
                            icons::LAYOUT_SIDEBAR_LEFT
                        } else {
                            icons::LAYOUT_SIDEBAR_LEFT_OFF
                        },
                        self.sidebar_open,
                        cx.listener(|ws, _, _, cx| ws.toggle_sidebar(cx)),
                    ))
                    .child(if self.code_window.is_some() {
                        div()
                            .id("tb-code-win-pill")
                            .h(theme::s(22.0))
                            .px(theme::s(8.0))
                            .mx(theme::s(2.0))
                            .rounded(theme::s(6.0))
                            .bg(theme::bg_list_active())
                            .border_1()
                            .border_color(theme::accent())
                            .hover(|s| s.bg(theme::bg_elevated()))
                            .active(|s| s.opacity(0.75))
                            .tooltip(tooltip::tip(
                                "Focus Pop-Out File View Window (Ctrl+Shift+O to dock)",
                                Some("Ctrl+Shift+O"),
                            ))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(theme::s(4.0))
                            .text_size(theme::st(10.5))
                            .text_color(theme::accent_link())
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|ws, _, _, cx| {
                                    cx.stop_propagation();
                                    ws.focus_code_window(cx);
                                }),
                            )
                            .child(icons::icon(icons::OPEN_EXTERNAL, 11.5, theme::accent_link()))
                            .child("Files")
                            .into_any_element()
                    } else {
                        titlebar_icon_btn(
                            "tb-code-win",
                            "Pop Out Files Window",
                            Some("Ctrl+Shift+O"),
                            icons::OPEN_EXTERNAL,
                            false,
                            cx.listener(|ws, _, _, cx| ws.toggle_code_window(cx)),
                        )
                        .into_any_element()
                    })
                    .child(titlebar_icon_btn(
                        "tb-toggle-split",
                        "Toggle Code | Agent Split",
                        Some("Ctrl+\\"),
                        icons::SPLIT_HORIZONTAL,
                        self.split_open && !in_access,
                        cx.listener(|ws, _, window, cx| {
                            ws.set_view_mode(ViewMode::Terminal, Some(window), cx);
                            ws.toggle_split(cx);
                        }),
                    )),
            )
    }

    /// Scaled VS Code Activity Bar with rounded active pill & left accent indicator.
    fn render_activity_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let in_access = self.view_mode == ViewMode::Access;
        let in_settings = self.view_mode == ViewMode::Settings;
        let in_arcade = self.view_mode == ViewMode::Arcade;
        let waiting_cnt = self.waiting_sessions_count();
        let grants_cnt = self
            .grants_by_server
            .get(&self.active_server)
            .map(|g| g.len())
            .unwrap_or(0);

        div()
            .id("activity-bar")
            .w(theme::s(48.0))
            .h_full()
            .bg(theme::bg_rail())
            .border_r_1()
            .border_color(theme::border_subtle())
            .drag_over::<DragSidebar>(|s, _, _, _| {
                s.border_r_2().border_color(theme::accent())
            })
            .on_drop(cx.listener(|ws, _: &DragSidebar, _, cx| {
                ws.dock_sidebar(false, cx);
            }))
            .py(theme::s(4.0))
            .flex()
            .flex_col()
            .justify_between()
            .items_center()
            // Top core views: Explorer, Access, Arcade
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(theme::s(2.0))
                    .child(activity_bar_item(
                        "act-explorer",
                        "Explorer",
                        Some("Ctrl+Shift+B"),
                        icons::FILES,
                        !in_access && !in_settings && !in_arcade && self.sidebar_open,
                        true,
                        if waiting_cnt > 0 {
                            Some(waiting_cnt)
                        } else {
                            None
                        },
                        cx.listener(|ws, _, window, cx| {
                            if ws.view_mode != ViewMode::Terminal {
                                ws.set_view_mode(ViewMode::Terminal, Some(window), cx);
                                if !ws.sidebar_open {
                                    ws.toggle_sidebar(cx);
                                }
                            } else {
                                ws.toggle_sidebar(cx);
                            }
                        }),
                    ))
                    .child(activity_bar_item(
                        "act-access",
                        "Access Control & Team Invites",
                        None,
                        icons::SHIELD,
                        in_access,
                        true,
                        if grants_cnt > 0 {
                            Some(grants_cnt)
                        } else {
                            None
                        },
                        cx.listener(|ws, _, window, cx| {
                            if ws.view_mode == ViewMode::Access {
                                ws.set_view_mode(ViewMode::Terminal, Some(window), cx);
                            } else {
                                ws.access_server = ws.active_server.clone();
                                ws.refresh_grants(ws.access_server.clone(), cx);
                                ws.set_view_mode(ViewMode::Access, Some(window), cx);
                            }
                        }),
                    ))
                    .child(activity_bar_item(
                        "act-arcade",
                        "SRV Arcade 3D",
                        None,
                        icons::GAMEPAD,
                        in_arcade,
                        true,
                        None,
                        cx.listener(|ws, _, window, cx| {
                            let next = if ws.view_mode == ViewMode::Arcade {
                                ViewMode::Terminal
                            } else {
                                ViewMode::Arcade
                            };
                            ws.set_view_mode(next, Some(window), cx);
                        }),
                    )),
            )
            // Bottom settings icon
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(theme::s(2.0))
                    .child(activity_bar_item(
                        "act-settings",
                        "Settings & Themes",
                        Some("Ctrl+,"),
                        icons::SETTINGS_GEAR,
                        in_settings,
                        true,
                        None,
                        cx.listener(|ws, _, window, cx| {
                            let next = if ws.view_mode == ViewMode::Settings {
                                ViewMode::Terminal
                            } else {
                                ViewMode::Settings
                            };
                            ws.set_view_mode(next, Some(window), cx);
                        }),
                    )),
            )
    }

    /// Renders one independent dockable VS Code Block Group (Code or Agent) with:
    /// - Draggable block role handle (drag onto other block to swap Left <-> Right)
    /// - Draggable tabs (reorder within block, move across blocks, or drag to edge to auto-split)
    /// - Scoped breadcrumbs directly above the block's active Editor or Agent Terminal
    fn render_block_group(
        &self,
        slot: usize,
        show_both: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let group = &self.groups[slot];
        let role = group.role;
        let is_focused_group = self.active_group == slot;
        let active_idx = group.active_idx;
        let tab_seq = self.tab_anim_seqs[slot];
        let other_slot = 1 - slot;

        let role_label = role.label();
        let role_icon = role.icon();
        let active_tab_el = group.active_tab().map(|t| t.into_pane_element());
        let breadcrumbs = group
            .active_tab()
            .and_then(|t| self.render_tab_breadcrumbs(t, cx));

        // Block Header / Tab Strip (clean 1:1 VS Code — no block label pill)
        let tab_strip = div()
            .h(theme::s(35.0))
            .bg(theme::bg_rail())
            .flex()
            .items_center()
            .justify_between()
            .overflow_hidden()
            .child(
                div()
                    .id(SharedString::from(format!("main-tabs-scroll-{slot}")))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .overflow_x_scroll()
                    // Draggable Tabs belonging to this group
                    .children(group.tabs.iter().enumerate().map(|(idx, tab)| {
                        let is_active = active_idx == Some(idx);
                        let (tab_icon, dot, title) = match &tab.kind {
                            TabKind::Terminal {
                                session_id,
                                pane,
                                fallback_title,
                                ..
                            } => {
                                // Avoid calling `pane.read(cx)` on inactive tabs so background WS frames
                                // never register hidden panes in GPUI's window invalidator set.
                                let live_sess = self
                                    .sessions_by_server
                                    .get(&tab.server_host)
                                    .and_then(|list| list.iter().find(|s| s.id == *session_id));
                                let (exited, waiting, title) = if let Some(s) = live_sess {
                                    (s.exited, s.waiting, s.display_title())
                                } else if is_active {
                                    let p = pane.read(cx);
                                    (p.exited, p.session.waiting, p.session.display_title())
                                } else {
                                    (false, false, fallback_title.clone())
                                };
                                let dot = if exited {
                                    theme::ink_muted()
                                } else if waiting {
                                    theme::waiting()
                                } else {
                                    theme::ready()
                                };
                                (icons::TERMINAL, Some(dot), title)
                            }
                            TabKind::Editor {
                                path,
                                pane,
                                tab_flags,
                            } => {
                                let (dirty, has_diff, fname) = if is_active {
                                    let ed = pane.read(cx);
                                    (
                                        ed.dirty,
                                        ed.added_count + ed.modified_count + ed.deleted_count > 0,
                                        ed.file_name(),
                                    )
                                } else {
                                    let f = tab_flags.load(Ordering::Relaxed);
                                    (
                                        (f & editor_pane::TAB_FLAG_DIRTY) != 0,
                                        (f & editor_pane::TAB_FLAG_HAS_DIFF) != 0,
                                        path.rsplit('/').next().unwrap_or(path).to_string(),
                                    )
                                };
                                let dot = if dirty {
                                    Some(theme::waiting())
                                } else if has_diff {
                                    Some(theme::diff_added_bar())
                                } else {
                                    None
                                };
                                (icons::FILE_CODE, dot, fname)
                            }
                        };
                        let drag_title = title.clone();
                        let tab_key = (slot, idx);
                        let tab_hov_in = self.tab_hover.entering(&tab_key);
                        let tab_hov_out = self.tab_hover.leaving(&tab_key);
                        let tab_is_hovered = self.tab_hover.is_hovered(&tab_key);
                        let tab_hov_bg = if is_active {
                            None
                        } else {
                            theme::hover_backdrop(
                                &format!("tab-hov-{slot}-{idx}"),
                                tab_hov_in,
                                tab_hov_out,
                                theme::bg_canvas(),
                                px(0.0),
                            )
                        };
                        div()
                            .id(SharedString::from(format!("tab-{slot}-{idx}")))
                            .relative()
                            .h_full()
                            .flex_shrink_0()
                            .px(theme::s(11.0))
                            .bg(if is_active {
                                theme::bg_canvas()
                            } else {
                                theme::bg_rail()
                            })
                            .border_r_1()
                            .when(!is_active, |el| el.border_b_1())
                            .border_color(theme::border_subtle())
                            .on_hover(cx.listener(move |ws, &entered, _, cx| {
                                if ws.tab_hover.set((slot, idx), entered) {
                                    cx.notify();
                                }
                            }))
                            .when_some(tab_hov_bg, |el, b| el.child(b))
                            .when(!is_active, |el| {
                                el.when_some(tab_hov_in, |el, hseq| {
                                    el.child(
                                        div()
                                            .absolute()
                                            .top_0()
                                            .left_0()
                                            .h(px(1.5))
                                            .bg(theme::border_strong())
                                            .with_animation(
                                                SharedString::from(format!(
                                                    "tab-htop-{slot}-{idx}-{hseq}"
                                                )),
                                                Animation::new(Duration::from_millis(160))
                                                    .with_easing(theme::ease_out_cubic),
                                                |bar, d| {
                                                    bar.w(relative(0.2 + 0.8 * d))
                                                        .opacity(0.65 * d)
                                                },
                                            ),
                                    )
                                })
                            })
                            .drag_over::<DragTab>(|s, _, _, _| {
                                s.border_l_2().border_color(theme::accent())
                            })
                            .on_drag(
                                DragTab {
                                    from_group: slot,
                                    tab_idx: idx,
                                    title: drag_title,
                                    icon: tab_icon,
                                },
                                move |d, _, _, cx| {
                                    let lbl = d.title.clone();
                                    let ic = d.icon;
                                    cx.new(|_| DragGhost {
                                        icon: ic,
                                        label: lbl,
                                    })
                                },
                            )
                            .on_drop(cx.listener(move |ws, dragged: &DragTab, w, cx| {
                                cx.stop_propagation();
                                ws.move_tab(dragged.from_group, dragged.tab_idx, slot, Some(idx), w, cx);
                            }))
                            .drag_over::<DragBlock>(|s, _, _, _| s.bg(theme::bg_list_active()))
                            .on_drop(cx.listener(move |ws, dragged: &DragBlock, _, cx| {
                                cx.stop_propagation();
                                if dragged.from_slot != slot {
                                    ws.swap_blocks(cx);
                                }
                            }))
                            .flex()
                            .items_center()
                            .gap(theme::s(6.0))
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |ws, _, window, cx| {
                                    cx.stop_propagation();
                                    ws.activate_tab_in_group(slot, idx, Some(window), cx);
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Middle,
                                cx.listener(move |ws, _, window, cx| {
                                    cx.stop_propagation();
                                    ws.close_tab(slot, idx, Some(window), cx);
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |ws, ev: &gpui::MouseDownEvent, w, cx| {
                                    cx.stop_propagation();
                                    ws.show_tab_menu(slot, idx, ev.position, w, cx);
                                }),
                            )
                            .when(is_active, |el| {
                                el.child(
                                    div()
                                        .absolute()
                                        .top_0()
                                        .left_0()
                                        .h(px(2.0))
                                        .bg(if is_focused_group {
                                            theme::accent()
                                        } else {
                                            theme::border_widget()
                                        })
                                        .with_animation(
                                            SharedString::from(format!(
                                                "tab-bar-{slot}-{idx}-{tab_seq}"
                                            )),
                                            Animation::new(Duration::from_millis(185))
                                                .with_easing(theme::ease_out_cubic),
                                            |bar, d| {
                                                bar.w(relative(0.25 + 0.75 * d))
                                                    .opacity(0.2 + 0.8 * d)
                                            },
                                        ),
                                )
                            })
                            .child(icons::icon(
                                tab_icon,
                                13.0,
                                if is_active && is_focused_group {
                                    theme::accent_link()
                                } else if is_active {
                                    theme::ink_primary()
                                } else {
                                    theme::ink_muted()
                                },
                            ))
                            .when_some(dot, |el, dot_color| {
                                el.child(
                                    div()
                                        .w(theme::s(6.0))
                                        .h(theme::s(6.0))
                                        .rounded(theme::s(3.0))
                                        .flex_shrink_0()
                                        .bg(dot_color),
                                )
                            })
                            .child(
                                div()
                                    .whitespace_nowrap()
                                    .text_size(theme::st(12.0))
                                    .text_color(if is_active || tab_is_hovered {
                                        theme::ink_bright()
                                    } else {
                                        theme::ink_secondary()
                                    })
                                    .child(SharedString::from(title)),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("tab-close-{slot}-{idx}")))
                                    .ml(theme::s(3.0))
                                    .w(theme::s(19.0))
                                    .h(theme::s(19.0))
                                    .rounded(theme::s(5.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(|s| s.bg(theme::bg_elevated()))
                                    .active(|s| s.opacity(0.75))
                                    .tooltip(tooltip::tip("Close Tab", Some("Ctrl+Shift+W")))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |ws, _, window, cx| {
                                            cx.stop_propagation();
                                            ws.close_tab(slot, idx, Some(window), cx);
                                        }),
                                    )
                                    .child(icons::icon(
                                        icons::CLOSE,
                                        12.0,
                                        if is_active {
                                            theme::ink_primary()
                                        } else {
                                            theme::ink_muted()
                                        },
                                    )),
                            )
                    }))
                    // Inline `+` right next to the last tab to start a new session without crossing the screen
                    .when(role == GroupRole::Agent || !show_both, |row| {
                        row.child(
                            div()
                                .h_full()
                                .px(theme::s(4.0))
                                .border_b_1()
                                .border_color(theme::border_subtle())
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_shrink_0()
                                .child(
                                    div()
                                        .id(SharedString::from(format!("tab-add-{slot}")))
                                        .w(theme::s(24.0))
                                        .h(theme::s(24.0))
                                        .rounded(theme::s(5.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(theme::bg_elevated()))
                                        .active(|s| s.opacity(0.75))
                                        .tooltip(tooltip::tip("New Session", Some("Ctrl+Shift+N")))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|ws, _, window, cx| {
                                                cx.stop_propagation();
                                                ws.open_new_session_modal(window, cx);
                                            }),
                                        )
                                        .child(icons::icon(icons::ADD, 13.5, theme::ink_primary())),
                                ),
                        )
                    })
                    // Trailing Tab Bar Zone: drag empty bar to swap groups, or drop a tab to append
                    .child(
                        div()
                            .id(SharedString::from(format!("tab-trail-{slot}")))
                            .flex_1()
                            .min_w(theme::s(24.0))
                            .h_full()
                            .border_b_1()
                            .border_color(theme::border_subtle())
                            .when(show_both, |el| el.cursor(CursorStyle::OpenHand))
                            .on_drag(
                                DragBlock {
                                    from_slot: slot,
                                    title: format!("{role_label} Group"),
                                    icon: role_icon,
                                },
                                move |d, _, _, cx| {
                                    let lbl = d.title.clone();
                                    let ic = d.icon;
                                    cx.new(|_| DragGhost {
                                        icon: ic,
                                        label: lbl,
                                    })
                                },
                            )
                            .drag_over::<DragTab>(|s, _, _, _| {
                                s.bg(theme::bg_elevated()).border_color(theme::accent())
                            })
                            .on_drop(cx.listener(move |ws, dragged: &DragTab, w, cx| {
                                cx.stop_propagation();
                                ws.move_tab(dragged.from_group, dragged.tab_idx, slot, None, w, cx);
                            }))
                            .drag_over::<DragBlock>(|s, _, _, _| {
                                s.bg(theme::bg_list_active()).border_color(theme::accent())
                            })
                            .on_drop(cx.listener(move |ws, dragged: &DragBlock, _, cx| {
                                cx.stop_propagation();
                                if dragged.from_slot != slot {
                                    ws.swap_blocks(cx);
                                }
                            })),
                    ),
            )
            // Right: Block Group Actions
            .child(
                div()
                    .h_full()
                    .px(theme::s(6.0))
                    .border_b_1()
                    .border_color(theme::border_subtle())
                    .flex()
                    .items_center()
                    .gap(theme::s(2.0))
                    .when(role == GroupRole::Agent, |row| {
                        row.child(titlebar_icon_btn(
                            SharedString::from(format!("blk-add-{slot}")),
                            "New Session",
                            Some("Ctrl+Shift+N"),
                            icons::ADD,
                            false,
                            cx.listener(|ws, _, window, cx| ws.open_new_session_modal(window, cx)),
                        ))
                        .child(titlebar_icon_btn(
                            SharedString::from(format!("blk-paste-{slot}")),
                            "Paste Clipboard (Image or Text)",
                            Some("Ctrl+V"),
                            icons::CLIPPY,
                            false,
                            cx.listener(|ws, _, _, cx| {
                                if let Some(pane) = ws.active_pane() {
                                    pane.update(cx, |p, cx| p.paste_from_clipboard(cx));
                                }
                            }),
                        ))
                        .child(titlebar_icon_btn(
                            SharedString::from(format!("blk-rename-{slot}")),
                            "Rename Active Session",
                            Some("Alt+R"),
                            icons::EDIT,
                            false,
                            cx.listener(|ws, _, window, cx| {
                                if let Some((host, s, _)) = ws.active_session_info(cx) {
                                    ws.open_rename_modal(host, s.id, s.name, window, cx);
                                }
                            }),
                        ))
                    })
                    .when(role == GroupRole::Code && !group.is_empty(), |row| {
                        row.child(titlebar_icon_btn(
                            SharedString::from(format!("blk-popout-{slot}")),
                            "Pop Out File View to Fullscreen Window (Alt+Tab)",
                            Some("Ctrl+Shift+O"),
                            icons::OPEN_EXTERNAL,
                            false,
                            cx.listener(|ws, _, _, cx| ws.pop_out_code_window(cx)),
                        ))
                    })
                    // Split button also works as a Drop-to-Split target for any dragged tab!
                    .child(
                        div()
                            .id(SharedString::from(format!("blk-split-btn-{slot}")))
                            .w(theme::s(25.0))
                            .h(theme::s(25.0))
                            .flex_shrink_0()
                            .rounded(theme::s(6.0))
                            .bg(if show_both {
                                theme::bg_elevated()
                            } else {
                                theme::bg_rail()
                            })
                            .hover(|s| s.bg(theme::bg_elevated()))
                            .active(|s| s.opacity(0.75))
                            .tooltip(tooltip::tip(
                                if show_both {
                                    "Close Split View"
                                } else {
                                    "Split Code | Agent"
                                },
                                Some("Ctrl+\\"),
                            ))
                            .drag_over::<DragTab>(|s, _, _, _| {
                                s.bg(theme::bg_list_active())
                                    .border_1()
                                    .border_color(theme::accent())
                            })
                            .on_drop(cx.listener(move |ws, dragged: &DragTab, w, cx| {
                                cx.stop_propagation();
                                ws.split_open = true;
                                ws.move_tab(
                                    dragged.from_group,
                                    dragged.tab_idx,
                                    other_slot,
                                    None,
                                    w,
                                    cx,
                                );
                            }))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |ws, _, _, cx| {
                                    cx.stop_propagation();
                                    ws.toggle_split(cx);
                                }),
                            )
                            .child(icons::icon(
                                icons::SPLIT_HORIZONTAL,
                                14.5,
                                if show_both {
                                    theme::accent_link()
                                } else {
                                    theme::ink_primary()
                                },
                            )),
                    )
                    .when(show_both && group.is_empty(), |row| {
                        row.child(titlebar_icon_btn(
                            SharedString::from(format!("blk-close-empty-{slot}")),
                            "Close Empty Group",
                            None,
                            icons::CLOSE,
                            false,
                            cx.listener(move |ws, _, _, cx| {
                                ws.split_open = false;
                                ws.active_group = other_slot;
                                cx.notify();
                            }),
                        ))
                    }),
            );

        // Block Body (active pane OR empty drop-zone placeholder + edge-split drop target)
        let body = div()
            .id(SharedString::from(format!("blk-body-{slot}")))
            .relative()
            .flex_1()
            .w_full()
            .min_h_0()
            .bg(theme::bg_canvas())
            .flex()
            .flex_col()
            .overflow_hidden()
            .drag_over::<DragTab>(|s, _, _, _| s.border_2().border_color(theme::accent()))
            .on_drop(cx.listener(move |ws, dragged: &DragTab, w, cx| {
                cx.stop_propagation();
                if dragged.from_group != slot {
                    ws.move_tab(dragged.from_group, dragged.tab_idx, slot, None, w, cx);
                }
            }))
            .drag_over::<DragBlock>(|s, _, _, _| s.border_2().border_color(theme::accent()))
            .on_drop(cx.listener(move |ws, dragged: &DragBlock, _, cx| {
                cx.stop_propagation();
                if dragged.from_slot != slot {
                    ws.swap_blocks(cx);
                }
            }))
            .when_some(active_tab_el, |el, pane| {
                el.child(div().flex_1().w_full().min_h_0().overflow_hidden().child(pane))
            })
            .when(group.is_empty(), |el| {
                let hint = match role {
                    GroupRole::Code => "Click any file in Explorer or drag a tab here",
                    GroupRole::Agent => "Click a session in Explorer, drag a tab, or launch a new agent",
                };
                el.child(
                    div()
                        .flex_1()
                        .w_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(theme::s(10.0))
                        .p(theme::s(20.0))
                        .child(icons::icon(role_icon, 36.0, theme::bg_watermark()))
                        .child(
                            div()
                                .text_size(theme::st(13.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme::ink_secondary())
                                .child(SharedString::from(format!("{role_label} BLOCK"))),
                        )
                        .child(
                            div()
                                .text_size(theme::st(11.5))
                                .text_color(theme::ink_muted())
                                .child(hint),
                        )
                        .when(role == GroupRole::Agent, |c| {
                            c.child(
                                div()
                                    .mt(theme::s(4.0))
                                    .px(theme::s(12.0))
                                    .py(theme::s(5.0))
                                    .rounded(theme::s(6.0))
                                    .bg(theme::btn_primary_bg())
                                    .hover(|s| s.bg(theme::btn_primary_hover()))
                                    .text_size(theme::st(11.5))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(theme::btn_primary_fg())
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|ws, _, w, cx| {
                                            cx.stop_propagation();
                                            ws.open_new_session_modal(w, cx);
                                        }),
                                    )
                                    .child("New Agent Session"),
                            )
                        }),
                )
            })
            // Right-edge drop strip in single-block mode: drag any tab to the right edge to auto-split!
            .when(!show_both, |el| {
                el.child(
                    div()
                        .id(SharedString::from(format!("edge-split-{slot}")))
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right_0()
                        .w(px(14.0))
                        .drag_over::<DragTab>(|s, _, _, _| {
                            s.w(theme::s(64.0))
                                .bg(theme::bg_list_active())
                                .border_l_2()
                                .border_color(theme::accent())
                        })
                        .on_drop(cx.listener(move |ws, dragged: &DragTab, w, cx| {
                            cx.stop_propagation();
                            ws.split_open = true;
                            ws.move_tab(
                                dragged.from_group,
                                dragged.tab_idx,
                                other_slot,
                                None,
                                w,
                                cx,
                            );
                        })),
                )
            });

        div()
            .h_full()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .capture_any_mouse_down(cx.listener(move |ws, _, _, cx| {
                if ws.active_group != slot {
                    ws.active_group = slot;
                    ws.sync_dir_activity_watch(cx);
                    cx.notify();
                }
            }))
            .child(tab_strip)
            .when_some(breadcrumbs, |col, bc| col.child(bc))
            .child(body)
            .into_any_element()
    }

    /// Scoped VS Code Breadcrumbs Bar for a specific Editor or Terminal tab inside its block.
    fn render_tab_breadcrumbs(&self, tab: &OpenTab, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some(editor) = tab.editor_pane() {
            let ed = editor.read(cx);
            let host = ed.server_host.clone();
            let path = ed.path.clone();
            let live_badge = if ed.live_ws { "live" } else { "poll" };
            let added = ed.added_count;
            let modified = ed.modified_count;
            let deleted = ed.deleted_count;
            let follow = ed.follow_edits;
            let follow_agent = self.settings.follow_agent_code;
            let agent_note = ed.last_agent_note.clone();
            let dirty = ed.dirty;
            let saving = ed.saving;
            let conflict = ed.external_conflict;
            let host_pc = host.clone();
            let path_pc = path.clone();
            let ed_follow = editor.clone();
            let ed_reload = editor.clone();
            let ed_save = editor.clone();

            return Some(
                div()
                    .h(theme::s(24.0))
                    .px(theme::s(12.0))
                    .bg(theme::bg_canvas())
                    .border_b_1()
                    .border_color(theme::border_subtle())
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(theme::s(8.0))
                    .overflow_hidden()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(theme::s(5.0))
                            .overflow_hidden()
                            .child(icons::icon(icons::SERVER, 12.0, theme::ink_muted()))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .whitespace_nowrap()
                                    .text_size(theme::st(11.0))
                                    .text_color(theme::ink_secondary())
                                    .child(SharedString::from(host)),
                            )
                            .child(icons::icon(icons::CHEVRON_RIGHT, 12.0, theme::ink_muted()))
                            .child(
                                div()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.5))
                                    .text_color(theme::ink_primary())
                                    .child(SharedString::from(path)),
                            )
                            .child(
                                div()
                                    .ml(theme::s(4.0))
                                    .flex_shrink_0()
                                    .px(theme::s(6.0))
                                    .rounded(theme::s(4.0))
                                    .bg(theme::ready_tint())
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(9.5))
                                    .text_color(theme::ready())
                                    .child(SharedString::from(format!("● {live_badge}"))),
                            )
                            .when_some(agent_note, |el, note| {
                                el.child(
                                    div()
                                        .flex_shrink_0()
                                        .px(theme::s(6.0))
                                        .rounded(theme::s(4.0))
                                        .bg(theme::accent())
                                        .font_family(theme::mono_font_family())
                                        .text_size(theme::st(9.5))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(theme::accent_fg())
                                        .child(SharedString::from(note)),
                                )
                            })
                            .when(added > 0, |el| {
                                el.child(
                                    div()
                                        .flex_shrink_0()
                                        .font_family(theme::mono_font_family())
                                        .text_size(theme::st(10.0))
                                        .text_color(theme::diff_added_bar())
                                        .child(SharedString::from(format!("+{added}"))),
                                )
                            })
                            .when(modified > 0, |el| {
                                el.child(
                                    div()
                                        .flex_shrink_0()
                                        .font_family(theme::mono_font_family())
                                        .text_size(theme::st(10.0))
                                        .text_color(theme::diff_modified_bar())
                                        .child(SharedString::from(format!("~{modified}"))),
                                )
                            })
                            .when(deleted > 0, |el| {
                                el.child(
                                    div()
                                        .flex_shrink_0()
                                        .font_family(theme::mono_font_family())
                                        .text_size(theme::st(10.0))
                                        .text_color(theme::diff_deleted_bar())
                                        .child(SharedString::from(format!("-{deleted}"))),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(theme::s(4.0))
                            .child(
                                div()
                                    .id("ed-follow-agent")
                                    .h(theme::s(19.0))
                                    .px(theme::s(7.0))
                                    .rounded(theme::s(5.0))
                                    .bg(if follow_agent {
                                        theme::bg_list_active()
                                    } else {
                                        theme::bg_rail()
                                    })
                                    .hover(|s| s.bg(theme::bg_elevated()))
                                    .active(|s| s.opacity(0.75))
                                    .tooltip(tooltip::tip(
                                        "Automatically open files modified or inspected by the active agent",
                                        None,
                                    ))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.0))
                                    .text_color(if follow_agent {
                                        theme::accent_link()
                                    } else {
                                        theme::ink_muted()
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|ws, _, _, cx| {
                                            cx.stop_propagation();
                                            ws.settings.follow_agent_code =
                                                !ws.settings.follow_agent_code;
                                            if !ws.settings.follow_agent_code {
                                                ws.agent_follow_tab = None;
                                            }
                                            ws.persist_layout();
                                            ws.sync_dir_activity_watch(cx);
                                            cx.notify();
                                        }),
                                    )
                                    .child(if follow_agent {
                                        "Auto-Open Files: ON"
                                    } else {
                                        "Auto-Open Files: OFF"
                                    }),
                            )
                            .child(
                                div()
                                    .id("ed-follow-edits")
                                    .h(theme::s(19.0))
                                    .px(theme::s(7.0))
                                    .rounded(theme::s(5.0))
                                    .bg(if follow {
                                        theme::bg_list_active()
                                    } else {
                                        theme::bg_rail()
                                    })
                                    .hover(|s| s.bg(theme::bg_elevated()))
                                    .active(|s| s.opacity(0.75))
                                    .tooltip(tooltip::tip(
                                        "Auto-scroll to live remote edits",
                                        None,
                                    ))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.0))
                                    .text_color(if follow {
                                        theme::ink_bright()
                                    } else {
                                        theme::ink_muted()
                                    })
                                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                        cx.stop_propagation();
                                        ed_follow.update(cx, |e, cx| e.toggle_follow_edits(cx));
                                    })
                                    .child(if follow {
                                        "Auto-Scroll: ON"
                                    } else {
                                        "Auto-Scroll: OFF"
                                    }),
                            )
                            .when(conflict || dirty, |el| {
                                el.child(breadcrumb_action(
                                    "bc-ed-reload",
                                    "Reload",
                                    "Reload file from server",
                                    None,
                                    move |_, _, cx| {
                                        ed_reload.update(cx, |e, cx| e.reload_from_remote(cx));
                                    },
                                ))
                            })
                            .child(breadcrumb_action(
                                "bc-ed-open-pc",
                                "Open on PC",
                                "Download and open this file in your OS default app",
                                None,
                                cx.listener(move |ws, _, _, cx| {
                                    ws.open_file_on_pc(&host_pc, path_pc.clone(), cx);
                                }),
                            ))
                            .child(
                                div()
                                    .id("ed-save-btn")
                                    .h(theme::s(19.0))
                                    .px(theme::s(8.0))
                                    .rounded(theme::s(5.0))
                                    .bg(if saving {
                                        theme::bg_rail()
                                    } else if dirty {
                                        theme::btn_primary_bg()
                                    } else {
                                        theme::bg_rail()
                                    })
                                    .when(!saving, |el| {
                                        el.hover(|s| {
                                            s.bg(if dirty {
                                                theme::btn_primary_hover()
                                            } else {
                                                theme::bg_elevated()
                                            })
                                        })
                                        .active(|s| s.opacity(0.75))
                                        .cursor_pointer()
                                    })
                                    .when(saving, |el| el.opacity(0.65))
                                    .tooltip(tooltip::tip(
                                        if saving { "Saving file…" } else { "Save file" },
                                        Some("Ctrl+S"),
                                    ))
                                    .flex()
                                    .items_center()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.0))
                                    .text_color(if saving {
                                        theme::ink_muted()
                                    } else if dirty {
                                        theme::btn_primary_fg()
                                    } else {
                                        theme::ink_muted()
                                    })
                                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                        cx.stop_propagation();
                                        if !saving {
                                            ed_save.update(cx, |e, cx| e.save(false, cx));
                                        }
                                    })
                                    .child(if saving { "Saving…" } else { "Save" }),
                            )
                            .child(
                                div()
                                    .id("ed-popout-window")
                                    .h(theme::s(19.0))
                                    .px(theme::s(7.0))
                                    .rounded(theme::s(5.0))
                                    .bg(theme::bg_surface())
                                    .border_1()
                                    .border_color(theme::border_subtle())
                                    .hover(|s| s.bg(theme::bg_elevated()).border_color(theme::accent()))
                                    .active(|s| s.opacity(0.75))
                                    .tooltip(tooltip::tip(
                                        "Open in Separate Full-Size Window (Alt+Tab)",
                                        Some("Ctrl+Shift+O"),
                                    ))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap(theme::s(4.0))
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.0))
                                    .text_color(theme::ink_primary())
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|ws, _, _, cx| {
                                            cx.stop_propagation();
                                            ws.pop_out_code_window(cx);
                                        }),
                                    )
                                    .child(icons::icon(
                                        icons::OPEN_EXTERNAL,
                                        11.0,
                                        theme::accent_link(),
                                    ))
                                    .child("Window"),
                            ),
                    )
                    .into_any_element(),
            );
        }

        let pane = tab.terminal_pane()?;
        let pr = pane.read(cx);
        let host = pr.server_host.clone();
        let title = pr.session.display_title();
        let short_dir = pr.session.short_dir();
        let agent = pr.session.agent.clone();
        let lat_str = pr.latency_ms.map(|ms| format!("{ms}ms")).unwrap_or_default();

        let show_dir = !short_dir.is_empty() && short_dir != title;
        let show_agent_cmds = is_ai_coding_agent(&agent);
        Some(
            div()
                .h(theme::s(24.0))
                .px(theme::s(12.0))
                .bg(theme::bg_canvas())
                .border_b_1()
                .border_color(theme::border_subtle())
                .flex()
                .items_center()
                .justify_between()
                .gap(theme::s(8.0))
                .overflow_hidden()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(theme::s(4.0))
                        .overflow_hidden()
                        .child(icons::icon(icons::SERVER, 12.0, theme::ink_muted()))
                        .child(
                            div()
                                .flex_shrink_0()
                                .whitespace_nowrap()
                                .text_size(theme::st(11.0))
                                .text_color(theme::ink_secondary())
                                .child(SharedString::from(host)),
                        )
                        .when(show_dir, |el| {
                            el.child(icons::icon(icons::CHEVRON_RIGHT, 12.0, theme::ink_muted()))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .whitespace_nowrap()
                                        .font_family(theme::mono_font_family())
                                        .text_size(theme::st(10.5))
                                        .text_color(theme::ink_secondary())
                                        .child(SharedString::from(short_dir)),
                                )
                        })
                        .child(icons::icon(icons::CHEVRON_RIGHT, 12.0, theme::ink_muted()))
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_size(theme::st(11.0))
                                .text_color(theme::ink_primary())
                                .child(SharedString::from(title)),
                        )
                        .child(
                            div()
                                .ml(theme::s(6.0))
                                .flex_shrink_0()
                                .whitespace_nowrap()
                                .px(theme::s(6.0))
                                .rounded(theme::s(4.0))
                                .bg(theme::bg_rail())
                                .border_1()
                                .border_color(theme::border_subtle())
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(9.5))
                                .text_color(theme::ink_muted())
                                .child(SharedString::from(agent)),
                        )
                        .when(!lat_str.is_empty(), |el| {
                            el.child(
                                div()
                                    .flex_shrink_0()
                                    .whitespace_nowrap()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.0))
                                    .text_color(theme::ink_muted())
                                    .child(SharedString::from(lat_str)),
                            )
                        }),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(theme::s(2.0))
                        .when(show_agent_cmds, |row| {
                            row.child(breadcrumb_action(
                                "bc-compact",
                                "/compact",
                                "Send /compact to active agent",
                                None,
                                cx.listener(|ws, _, _, cx| ws.send_quick_action("/compact", cx)),
                            ))
                            .child(breadcrumb_action(
                                "bc-clear",
                                "/clear",
                                "Send /clear to active agent",
                                None,
                                cx.listener(|ws, _, _, cx| ws.send_quick_action("/clear", cx)),
                            ))
                            .child(breadcrumb_action(
                                "bc-model",
                                "/model",
                                "Send /model to active agent",
                                None,
                                cx.listener(|ws, _, _, cx| ws.send_quick_action("/model", cx)),
                            ))
                        })
                        .child(breadcrumb_action(
                            "bc-ctrlc",
                            "^C",
                            "Send interrupt signal",
                            Some("Ctrl+C"),
                            cx.listener(|ws, _, _, cx| ws.send_quick_action("^C", cx)),
                        )),
                )
                .into_any_element(),
        )
    }

    /// Collapsible Bottom Panel (Prompt Composer) with draggable top resize handle.
    fn render_bottom_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let panel = div()
            .h(px(self.settings.composer_height))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(theme::bg_rail())
            .child(
                div()
                    .id("composer-resize-handle")
                    .w_full()
                    .h(px(5.0))
                    .flex_shrink_0()
                    .bg(theme::border_subtle())
                    .hover(|s| s.bg(theme::accent()))
                    .cursor(CursorStyle::ResizeUpDown)
                    .on_drag(DragSplitter::Composer, |_, _, _, cx| cx.new(|_| EmptyDrag)),
            )
            .child(
                div()
                    .h(theme::s(32.0))
                    .px(theme::s(12.0))
                    .border_b_1()
                    .border_color(theme::border_subtle())
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .h_full()
                            .flex()
                            .items_center()
                            .gap(theme::s(16.0))
                            .child(
                                div()
                                    .relative()
                                    .h_full()
                                    .flex()
                                    .items_center()
                                    .text_size(theme::st(11.0))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(theme::ink_bright())
                                    .child("PROMPT COMPOSER")
                                    .child(
                                        div()
                                            .absolute()
                                            .bottom_0()
                                            .left_0()
                                            .right_0()
                                            .h(px(2.0))
                                            .rounded_t(px(2.0))
                                            .bg(theme::accent()),
                                    ),
                            )
                            .child(
                                div()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.0))
                                    .text_color(theme::ink_muted())
                                    .child("Enter to send · Shift+Enter newline · Ctrl+V image"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme::s(2.0))
                            .child(titlebar_icon_btn(
                                "comp-paste",
                                "Paste Clipboard Image or Text",
                                Some("Ctrl+V"),
                                icons::CLIPPY,
                                false,
                                cx.listener(|ws, _, _, cx| {
                                    if let Some(pane) = ws.active_pane() {
                                        pane.update(cx, |p, cx| p.paste_from_clipboard(cx));
                                    }
                                }),
                            ))
                            .child(titlebar_icon_btn(
                                "comp-close",
                                "Close Prompt Composer",
                                Some("Esc"),
                                icons::CLOSE,
                                false,
                                cx.listener(|ws, _, window, cx| ws.toggle_composer(window, cx)),
                            )),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .p(theme::s(10.0))
                    .flex()
                    .items_end()
                    .gap(theme::s(8.0))
                    .child(div().flex_1().child(self.composer_input.clone()))
                    .child(
                        div()
                            .id("comp-send-btn")
                            .h(theme::s(29.0))
                            .px(theme::s(14.0))
                            .rounded(theme::s(6.0))
                            .bg(theme::btn_primary_bg())
                            .hover(|s| s.bg(theme::btn_primary_hover()))
                            .active(|s| s.opacity(0.75))
                            .tooltip(tooltip::tip("Send prompt to terminal", Some("Enter")))
                            .flex()
                            .items_center()
                            .text_size(theme::st(12.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(theme::btn_primary_fg())
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|ws, _, window, cx| {
                                    ws.send_composer(window, cx);
                                }),
                            )
                            .child("Send"),
                    ),
            );
        if self.settings.reduced_motion {
            panel.into_any_element()
        } else {
            panel
                .with_animation(
                    SharedString::from(format!("comp-anim-{}", self.composer_anim_seq)),
                    Animation::new(Duration::from_millis(180)).with_easing(theme::ease_out_cubic),
                    |el, d| el.opacity(0.18 + 0.82 * d),
                )
                .into_any_element()
        }
    }

    /// Scaled Bottom Status Bar with high-contrast Remote corner & live transfer HUD.
    fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let active_srv = self.config.server_by_host(&self.active_server);
        let online_state = self.online_map.get(&self.active_server).copied();
        let (remote_label, conn_label, conn_state) =
            status_bar_server_badge(&self.active_server, active_srv, online_state);
        let active_meta = self.active_session_info(cx);
        let (session_status, latency_label) = match &active_meta {
            Some((_, sess, lat)) => (
                format!("{} · {}", sess.agent, sess.display_title()),
                lat.map(|ms| format!("{ms} ms")).unwrap_or_default(),
            ),
            None => (String::new(), String::new()),
        };
        let telemetry_text = match self.stats_by_server.get(&self.active_server) {
            Some(st) => {
                let mem_used_g = st.mem_used_mb as f64 / 1024.0;
                let mem_tot_g = (st.mem_total_mb as f64 / 1024.0).max(0.1);
                format!(
                    "CPU {:.2}/{}  RAM {:.1}/{:.0}G  Disk {:.0}/{:.0}G",
                    st.load1, st.cpu_cores, mem_used_g, mem_tot_g, st.disk_used_gb, st.disk_total_gb
                )
            }
            None => String::new(),
        };
        let waiting_cnt = self.waiting_sessions_count();
        let editor_pos = self.active_editor().map(|ed| {
            let e = ed.read(cx);
            format!("Ln {}, Col {}", e.cursor_line + 1, e.cursor_col + 1)
        });
        let theme_name = theme::current_theme().meta().name;
        let font_label = if editor_pos.is_some() {
            format!(
                "{} {:.1}px · {}",
                self.settings.editor_font_family, self.settings.editor_font_size, theme_name
            )
        } else {
            format!(
                "{} {:.1}px · UI {}% · {}",
                self.settings.terminal_font_family,
                self.settings.terminal_font_size,
                (self.settings.ui_scale * 100.0).round() as i32,
                theme_name
            )
        };
        let any_running_xfer = self.transfers.iter().any(|t| t.state == TransferState::Running);
        let active_transfer_label = self
            .transfers
            .iter()
            .find(|t| t.state == TransferState::Running)
            .map(|t| {
                let arrow = if t.direction == TransferDir::Download {
                    "↓"
                } else {
                    "↑"
                };
                format!(
                    "{arrow} {} {:.0}% · {} ({})",
                    t.name,
                    t.progress() * 100.0,
                    transfer_engine::format_speed(t.speed_bps),
                    t.transport
                )
            })
            .or_else(|| {
                self.transfers.first().map(|t| {
                    let arrow = if t.direction == TransferDir::Download {
                        "↓"
                    } else {
                        "↑"
                    };
                    match t.state {
                        TransferState::Done => format!(
                            "{arrow} {} done ({})",
                            t.name,
                            transfer_engine::format_speed(t.speed_bps)
                        ),
                        TransferState::Failed => format!("{arrow} {} failed", t.name),
                        TransferState::Cancelled => format!("{arrow} {} cancelled", t.name),
                        TransferState::Running => String::new(),
                    }
                })
            });

        div()
            .h(theme::s(24.0))
            .w_full()
            .bg(theme::bg_rail())
            .border_t_1()
            .border_color(theme::border_subtle())
            .flex()
            .items_center()
            .justify_between()
            .overflow_hidden()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .child(
                        div()
                            .id("sb-remote-btn")
                            .h_full()
                            .flex_shrink_0()
                            .px(theme::s(10.0))
                            .rounded_r(theme::s(5.0))
                            .bg(theme::accent())
                            .hover(|s| s.bg(theme::accent_hover()))
                            .active(|s| s.opacity(0.75))
                            .tooltip(tooltip::tip(
                                "Switch server or open command palette",
                                Some("Ctrl+Shift+P"),
                            ))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(theme::s(5.0))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|ws, _, window, cx| {
                                    cx.stop_propagation();
                                    ws.open_palette(window, cx);
                                }),
                            )
                            .child(icons::icon(icons::REMOTE, 13.0, theme::accent_fg()))
                            .child(
                                div()
                                    .whitespace_nowrap()
                                    .text_size(theme::st(11.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme::accent_fg())
                                    .child(SharedString::from(remote_label)),
                            ),
                    )
                    .when(conn_state != ServerConnState::None, |row| {
                        let dot_color = match conn_state {
                            ServerConnState::Connected => theme::ready(),
                            ServerConnState::SshReady => theme::accent_link(),
                            ServerConnState::Offline => theme::danger(),
                            ServerConnState::Connecting | ServerConnState::None => theme::waiting(),
                        };
                        row.child(
                            div()
                                .h_full()
                                .flex_shrink_0()
                                .px(theme::s(8.0))
                                .hover(|s| s.bg(theme::bg_elevated()))
                                .flex()
                                .items_center()
                                .gap(theme::s(5.0))
                                .child(
                                    div()
                                        .w(theme::s(6.5))
                                        .h(theme::s(6.5))
                                        .rounded(theme::s(4.0))
                                        .flex_shrink_0()
                                        .bg(dot_color),
                                )
                                .child(
                                    div()
                                        .whitespace_nowrap()
                                        .text_size(theme::st(11.0))
                                        .text_color(if conn_state == ServerConnState::Offline {
                                            theme::danger()
                                        } else {
                                            theme::ink_primary()
                                        })
                                        .child(conn_label),
                                ),
                        )
                    })
                    .when(!session_status.is_empty(), |el| {
                        el.child(
                            div()
                                .h_full()
                                .min_w_0()
                                .px(theme::s(8.0))
                                .hover(|s| s.bg(theme::bg_elevated()))
                                .flex()
                                .items_center()
                                .gap(theme::s(5.0))
                                .overflow_hidden()
                                .child(icons::icon(icons::TERMINAL, 12.0, theme::ink_secondary()))
                                .child(
                                    div()
                                        .whitespace_nowrap()
                                        .text_size(theme::st(11.0))
                                        .text_color(theme::ink_primary())
                                        .child(SharedString::from(session_status)),
                                ),
                        )
                    })
                    .when(!latency_label.is_empty(), |el| {
                        el.child(
                            div()
                                .h_full()
                                .flex_shrink_0()
                                .px(theme::s(6.0))
                                .flex()
                                .items_center()
                                .whitespace_nowrap()
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(10.5))
                                .text_color(theme::ink_secondary())
                                .child(SharedString::from(latency_label)),
                        )
                    }),
            )
            // Right status items
            .child(
                div()
                    .flex_shrink_0()
                    .h_full()
                    .pr(theme::s(8.0))
                    .flex()
                    .items_center()
                    .gap(theme::s(2.0))
                    .when_some(
                        match &self.update_status {
                            UpdateStatus::Applied { version, .. } => Some((
                                version
                                    .as_deref()
                                    .map(|v| format!("Update {v} ready — Restart"))
                                    .unwrap_or_else(|| "Update ready — Restart".to_string()),
                                true,
                            )),
                            UpdateStatus::Downloading {
                                bytes_done,
                                bytes_total,
                                ..
                            } => {
                                let tot = (*bytes_total).max(*bytes_done).max(1);
                                let pct = (((*bytes_done as f64) / (tot as f64)) * 100.0)
                                    .round()
                                    .clamp(0.0, 100.0) as u32;
                                Some((format!("Updating {pct}%"), false))
                            }
                            UpdateStatus::Verifying { .. } => Some(("Verifying update...".into(), false)),
                            _ => None,
                        },
                        |el, (upd_txt, can_restart)| {
                            el.child(
                                div()
                                    .id("sb-update-btn")
                                    .h_full()
                                    .px(theme::s(8.0))
                                    .bg(if can_restart {
                                        theme::ready_tint()
                                    } else {
                                        theme::bg_elevated()
                                    })
                                    .hover(|s| s.bg(theme::bg_elevated()))
                                    .active(|s| s.opacity(0.75))
                                    .tooltip(tooltip::tip(
                                        if can_restart {
                                            "Restart SRV Desktop to apply update"
                                        } else {
                                            "View update progress"
                                        },
                                        None,
                                    ))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .whitespace_nowrap()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(if can_restart {
                                        theme::ready()
                                    } else {
                                        theme::accent_link()
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |ws, _, window, cx| {
                                            cx.stop_propagation();
                                            if can_restart {
                                                ws.restart_for_update(cx);
                                            } else {
                                                ws.settings_tab = SettingsTab::Updates;
                                                ws.set_view_mode(ViewMode::Settings, Some(window), cx);
                                            }
                                        }),
                                    )
                                    .child(SharedString::from(upd_txt)),
                            )
                        },
                    )
                    .when_some(active_transfer_label, |el, xfer_txt| {
                        let pill = div()
                            .id("sb-xfer-btn")
                            .h_full()
                            .px(theme::s(8.0))
                            .bg(if self.transfers_open {
                                theme::bg_list_active()
                            } else {
                                theme::bg_rail()
                            })
                            .hover(|s| s.bg(theme::bg_elevated()))
                            .active(|s| s.opacity(0.75))
                            .tooltip(tooltip::tip("Toggle File Transfers HUD", None))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .whitespace_nowrap()
                            .font_family(theme::mono_font_family())
                            .text_size(theme::st(10.0))
                            .text_color(theme::ready())
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|ws, _, _, cx| {
                                    cx.stop_propagation();
                                    ws.transfers_open = !ws.transfers_open;
                                    if ws.transfers_open {
                                        ws.transfers_anim_seq = ws.transfers_anim_seq.wrapping_add(1);
                                    }
                                    cx.notify();
                                }),
                            )
                            .child(SharedString::from(xfer_txt));
                        if any_running_xfer && !self.settings.reduced_motion {
                            el.child(pill.with_animation(
                                "xfer-live-pulse",
                                Animation::new(Duration::from_millis(950))
                                    .repeat()
                                    .with_easing(gpui::pulsating_between(0.65, 1.0)),
                                |p, d| p.opacity(d),
                            ))
                        } else {
                            el.child(pill)
                        }
                    })
                    .when_some(editor_pos, |el, pos| {
                        el.child(
                            div()
                                .h_full()
                                .px(theme::s(7.0))
                                .flex()
                                .items_center()
                                .whitespace_nowrap()
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(10.5))
                                .text_color(theme::ink_primary())
                                .child(SharedString::from(pos)),
                        )
                    })
                    .child(
                        div()
                            .id("sb-font-settings-btn")
                            .h_full()
                            .px(theme::s(7.0))
                            .hover(|s| s.bg(theme::bg_elevated()))
                            .active(|s| s.opacity(0.75))
                            .tooltip(tooltip::tip("Open Settings & Themes", Some("Ctrl+,")))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .whitespace_nowrap()
                            .font_family(theme::mono_font_family())
                            .text_size(theme::st(10.0))
                            .text_color(theme::ink_secondary())
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|ws, _, window, cx| {
                                    cx.stop_propagation();
                                    let next = if ws.view_mode == ViewMode::Settings {
                                        ViewMode::Terminal
                                    } else {
                                        ViewMode::Settings
                                    };
                                    ws.set_view_mode(next, Some(window), cx);
                                }),
                            )
                            .child(SharedString::from(font_label)),
                    )
                    .child(
                        div()
                            .id("sb-version-btn")
                            .h_full()
                            .px(theme::s(6.0))
                            .hover(|s| s.bg(theme::bg_elevated()).text_color(theme::ink_bright()))
                            .active(|s| s.opacity(0.75))
                            .tooltip(tooltip::tip("Click to check & install SRV updates (1-click)", None))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .whitespace_nowrap()
                            .font_family(theme::mono_font_family())
                            .text_size(theme::st(10.0))
                            .text_color(theme::ink_muted())
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|ws, _, window, cx| {
                                    cx.stop_propagation();
                                    if matches!(ws.update_status, UpdateStatus::ManualAction { .. }) {
                                        ws.settings_tab = SettingsTab::Updates;
                                        ws.set_view_mode(ViewMode::Settings, Some(window), cx);
                                    } else {
                                        ws.check_for_updates(true, cx);
                                    }
                                }),
                            )
                            .child(SharedString::from(format!("v{}", updater::app_version()))),
                    )
                    .when(!telemetry_text.is_empty(), |el| {
                        el.child(
                            div()
                                .h_full()
                                .px(theme::s(8.0))
                                .flex()
                                .items_center()
                                .whitespace_nowrap()
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(10.0))
                                .text_color(theme::ink_secondary())
                                .child(SharedString::from(telemetry_text)),
                        )
                    })
                    .child(
                        div()
                            .id("sb-composer-btn")
                            .h_full()
                            .px(theme::s(7.0))
                            .hover(|s| s.bg(theme::bg_elevated()))
                            .active(|s| s.opacity(0.75))
                            .tooltip(tooltip::tip(
                                "Toggle Multi-line Prompt Composer",
                                Some("Ctrl+Shift+M"),
                            ))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .whitespace_nowrap()
                            .text_size(theme::st(11.0))
                            .text_color(if self.composer_open {
                                theme::ink_bright()
                            } else {
                                theme::ink_primary()
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|ws, _, window, cx| {
                                    cx.stop_propagation();
                                    ws.toggle_composer(window, cx);
                                }),
                            )
                            .child("Composer"),
                    )
                    .child(
                        div()
                            .id("sb-shortcuts-btn")
                            .h_full()
                            .px(theme::s(7.0))
                            .bg(if self.shortcuts_modal {
                                theme::bg_list_active()
                            } else {
                                theme::bg_rail()
                            })
                            .hover(|s| s.bg(theme::bg_elevated()).text_color(theme::ink_bright()))
                            .active(|s| s.opacity(0.75))
                            .tooltip(tooltip::tip("Keyboard Shortcuts", Some("Ctrl+Shift+?")))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .font_family(theme::mono_font_family())
                            .text_size(theme::st(11.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(if self.shortcuts_modal {
                                theme::ink_bright()
                            } else {
                                theme::ink_secondary()
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|ws, _, _, cx| {
                                    cx.stop_propagation();
                                    ws.shortcuts_modal = !ws.shortcuts_modal;
                                    cx.notify();
                                }),
                            )
                            .child("?"),
                    )
                    .child(
                        div()
                            .id("sb-bell-btn")
                            .h_full()
                            .px(theme::s(7.0))
                            .hover(|s| s.bg(theme::bg_elevated()))
                            .active(|s| s.opacity(0.75))
                            .tooltip(tooltip::tip(
                                if !self.settings.notify_on_waiting && !self.settings.notify_sound {
                                    "Notifications & Sounds Muted · Click for Settings · Right-click to toggle sound"
                                } else if !self.settings.notify_sound {
                                    "Sounds Muted · Click for Notification Settings · Right-click to unmute"
                                } else {
                                    "Notifications & Sounds Settings · Right-click to mute sound"
                                },
                                None,
                            ))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(theme::s(4.0))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|ws, _, window, cx| {
                                    cx.stop_propagation();
                                    ws.settings_tab = SettingsTab::Notifications;
                                    ws.set_view_mode(ViewMode::Settings, Some(window), cx);
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(|ws, _, _, cx| {
                                    cx.stop_propagation();
                                    ws.settings.notify_sound = !ws.settings.notify_sound;
                                    let _ = settings::save_atomic(&ws.settings_path, &ws.settings);
                                    let msg = if ws.settings.notify_sound {
                                        "Alert sounds enabled"
                                    } else {
                                        "Alert sounds muted"
                                    };
                                    ws.show_toast(msg, false, cx);
                                    cx.notify();
                                }),
                            )
                            .child(icons::icon(
                                icons::BELL,
                                13.0,
                                if waiting_cnt > 0 {
                                    theme::waiting()
                                } else if !self.settings.notify_sound || !self.settings.notify_on_waiting {
                                    theme::ink_muted()
                                } else {
                                    theme::ink_primary()
                                },
                            ))
                            .when(!self.settings.notify_on_waiting && !self.settings.notify_sound, |el| {
                                el.child(
                                    div()
                                        .text_size(theme::st(9.5))
                                        .text_color(theme::ink_muted())
                                        .child("OFF"),
                                )
                            })
                            .when(self.settings.notify_on_waiting && !self.settings.notify_sound, |el| {
                                el.child(
                                    div()
                                        .text_size(theme::st(9.5))
                                        .text_color(theme::ink_muted())
                                        .child("MUTE"),
                                )
                            })
                            .when(waiting_cnt > 0, |el| {
                                el.child(
                                    div()
                                        .text_size(theme::st(10.5))
                                        .text_color(theme::waiting())
                                        .child(SharedString::from(waiting_cnt.to_string())),
                                )
                            }),
                    ),
            )
    }

    fn render_new_session_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let agents = self.available_agents(&self.active_server);

        let current_root = (self.file_tree.server_host == self.active_server
            && !self.file_tree.root_path.trim().is_empty())
        .then_some(self.file_tree.root_path.as_str());
        let recent_dirs = self
            .settings
            .recent_dirs
            .get(&self.active_server)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let live_sessions = self
            .sessions_by_server
            .get(&self.active_server)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let pinned_dirs = self
            .config
            .server_by_host(&self.active_server)
            .map(|s| s.pinned_dirs.as_slice())
            .unwrap_or(&[]);
        let quick_dirs = collect_quick_dirs(current_root, recent_dirs, live_sessions, pinned_dirs);

        div()
            .id("new-sess-backdrop")
            .absolute()
            .inset_0()
            .bg(theme::bg_overlay())
            .flex()
            .justify_center()
            .items_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|ws, _, _, cx| {
                    cx.stop_propagation();
                    if ws.new_session_modal.creating {
                        return;
                    }
                    ws.new_session_modal.open = false;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .w(theme::s(500.0))
                    .bg(theme::bg_canvas())
                    .border_1()
                    .border_color(theme::border_widget())
                    .rounded(theme::s(12.0))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .h(theme::s(40.0))
                            .px(theme::s(16.0))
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
                                    .child(icons::icon(icons::TERMINAL, 15.0, theme::accent_link()))
                                    .child(
                                        div()
                                            .text_size(theme::st(13.0))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(theme::ink_bright())
                                            .child(SharedString::from(format!(
                                                "New Terminal Session — {}",
                                                self.active_server
                                            ))),
                                    ),
                            )
                            .child(titlebar_icon_btn(
                                "ns-close",
                                "Close",
                                Some("Esc"),
                                icons::CLOSE,
                                false,
                                cx.listener(|ws, _, _, cx| {
                                    ws.new_session_modal.open = false;
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(
                        div()
                            .p(theme::s(16.0))
                            .flex()
                            .flex_col()
                            .gap(theme::s(12.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(theme::s(5.0))
                                    .child(
                                        div()
                                            .text_size(theme::st(11.5))
                                            .text_color(theme::ink_secondary())
                                            .child("Agent / Shell Profile"),
                                    )
                                    .child(div().flex().flex_wrap().gap(theme::s(6.0)).children(
                                        agents.into_iter().map(|(id, name)| {
                                            let active = self.new_session_modal.selected_agent == id;
                                            let id_c = id.clone();
                                            div()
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
                                                .text_size(theme::st(12.0))
                                                .text_color(if active {
                                                    theme::ink_bright()
                                                } else {
                                                    theme::ink_primary()
                                                })
                                                .cursor_pointer()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |ws, _, _, cx| {
                                                        ws.new_session_modal.selected_agent =
                                                            id_c.clone();
                                                        cx.notify();
                                                    }),
                                                )
                                                .child(SharedString::from(name))
                                        }),
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(theme::s(5.0))
                                    .child(
                                        div()
                                            .text_size(theme::st(11.5))
                                            .text_color(theme::ink_secondary())
                                            .child("Working Directory"),
                                    )
                                    .child(self.new_session_modal.dir_input.clone())
                                    .child(div().flex().flex_wrap().gap(theme::s(4.0)).children(
                                        quick_dirs.into_iter().map(|d| {
                                            let d_c = d.clone();
                                            div()
                                                .px(theme::s(7.0))
                                                .py(theme::s(2.5))
                                                .rounded(theme::s(5.0))
                                                .bg(theme::bg_input())
                                                .border_1()
                                                .border_color(theme::border_strong())
                                                .hover(|s| s.bg(theme::bg_input_hover()))
                                                .font_family(theme::mono_font_family())
                                                .text_size(theme::st(11.0))
                                                .text_color(theme::ink_primary())
                                                .cursor_pointer()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |ws, _, _, cx| {
                                                        ws.new_session_modal.dir_input.update(
                                                            cx,
                                                            |i, cx| i.set_value(d_c.clone(), cx),
                                                        );
                                                    }),
                                                )
                                                .child(SharedString::from(d))
                                        }),
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(theme::s(5.0))
                                    .child(
                                        div()
                                            .text_size(theme::st(11.5))
                                            .text_color(theme::ink_secondary())
                                            .child("Session Name (optional)"),
                                    )
                                    .child(self.new_session_modal.name_input.clone()),
                            )
                            .when_some(self.new_session_modal.error.clone(), |el, err| {
                                el.child(
                                    div()
                                        .px(theme::s(8.0))
                                        .py(theme::s(5.0))
                                        .rounded(theme::s(6.0))
                                        .bg(theme::danger_tint())
                                        .border_1()
                                        .border_color(theme::danger())
                                        .text_size(theme::st(11.5))
                                        .text_color(theme::danger())
                                        .child(SharedString::from(err)),
                                )
                            }),
                    )
                    .child(
                        div()
                            .px(theme::s(16.0))
                            .py(theme::s(10.0))
                            .border_t_1()
                            .border_color(theme::border_subtle())
                            .bg(theme::bg_rail())
                            .flex()
                            .justify_end()
                            .gap(theme::s(8.0))
                            .child(secondary_btn(
                                "Cancel",
                                cx.listener(|ws, _, _, cx| {
                                    ws.new_session_modal.open = false;
                                    cx.notify();
                                }),
                            ))
                            .child(
                                div()
                                    .px(theme::s(14.0))
                                    .py(theme::s(5.0))
                                    .rounded(theme::s(6.0))
                                    .bg(theme::btn_primary_bg())
                                    .hover(|s| s.bg(theme::btn_primary_hover()))
                                    .text_size(theme::st(12.0))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(theme::btn_primary_fg())
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|ws, _, window, cx| {
                                            ws.submit_new_session(window, cx);
                                        }),
                                    )
                                    .child(if self.new_session_modal.creating {
                                        "Launching..."
                                    } else {
                                        "Launch Session"
                                    }),
                            ),
                    )
                    .with_animation(
                        "new-sess-enter",
                        Animation::new(Duration::from_millis(120)).with_easing(theme::ease_out_cubic),
                        |el, d| el.opacity(0.25 + 0.75 * d),
                    ),
            )
            .into_any_element()
    }

    fn render_rename_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("rename-backdrop")
            .absolute()
            .inset_0()
            .bg(theme::bg_overlay())
            .flex()
            .justify_center()
            .items_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|ws, _, _, cx| {
                    ws.rename_modal.open = false;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .w(theme::s(420.0))
                    .bg(theme::bg_canvas())
                    .border_1()
                    .border_color(theme::border_widget())
                    .rounded(theme::s(12.0))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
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
                            .child(
                                div()
                                    .text_size(theme::st(13.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme::ink_bright())
                                    .child("Rename Session"),
                            )
                            .child(titlebar_icon_btn(
                                "ren-close",
                                "Close",
                                Some("Esc"),
                                icons::CLOSE,
                                false,
                                cx.listener(|ws, _, _, cx| {
                                    ws.rename_modal.open = false;
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(div().p(theme::s(14.0)).child(self.rename_modal.input.clone()))
                    .child(
                        div()
                            .px(theme::s(16.0))
                            .py(theme::s(10.0))
                            .bg(theme::bg_rail())
                            .border_t_1()
                            .border_color(theme::border_subtle())
                            .flex()
                            .justify_end()
                            .gap(theme::s(8.0))
                            .child(secondary_btn(
                                "Cancel",
                                cx.listener(|ws, _, _, cx| {
                                    ws.rename_modal.open = false;
                                    cx.notify();
                                }),
                            ))
                            .child(
                                div()
                                    .id("rename-modal-save-btn")
                                    .px(theme::s(14.0))
                                    .py(theme::s(5.0))
                                    .rounded(theme::s(6.0))
                                    .bg(theme::btn_primary_bg())
                                    .hover(|s| s.bg(theme::btn_primary_hover()))
                                    .active(|s| s.opacity(0.75))
                                    .text_size(theme::st(12.0))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(theme::btn_primary_fg())
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|ws, _, _, cx| ws.submit_rename(cx)),
                                    )
                                    .child("Save"),
                            ),
                    )
                    .with_animation(
                        "rename-enter",
                        Animation::new(Duration::from_millis(120)).with_easing(theme::ease_out_cubic),
                        |el, d| el.opacity(0.25 + 0.75 * d),
                    ),
            )
            .into_any_element()
    }

    fn render_file_prompt_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let (title, icon, context_line, submit_lbl) = match &self.file_prompt_modal.kind {
            FilePromptKind::NewFile { dir } => (
                "New File",
                icons::NEW_FILE,
                format!("Create in {dir}"),
                "Create File",
            ),
            FilePromptKind::NewFolder { dir } => (
                "New Folder",
                icons::NEW_FOLDER,
                format!("Create in {dir}"),
                "Create Folder",
            ),
            FilePromptKind::Rename { old_path } => (
                "Rename",
                icons::EDIT,
                format!("Current: {old_path}"),
                "Rename",
            ),
        };

        div()
            .id("file-prompt-backdrop")
            .absolute()
            .inset_0()
            .bg(theme::bg_overlay())
            .flex()
            .justify_center()
            .items_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|ws, _, w, cx| {
                    cx.stop_propagation();
                    let cur = ws.file_prompt_modal.input.read(cx).value.trim().to_string();
                    let dirty = match &ws.file_prompt_modal.kind {
                        FilePromptKind::NewFile { .. } | FilePromptKind::NewFolder { .. } => {
                            !cur.is_empty()
                        }
                        FilePromptKind::Rename { old_path } => {
                            let initial = old_path
                                .trim_end_matches('/')
                                .rsplit('/')
                                .next()
                                .unwrap_or("");
                            cur != initial
                        }
                    };
                    if ws.file_prompt_modal.submitting || dirty {
                        return;
                    }
                    ws.file_prompt_modal.open = false;
                    ws.restore_focus(w, cx);
                    cx.notify();
                }),
            )
            .child(
                div()
                    .w(theme::s(440.0))
                    .bg(theme::bg_canvas())
                    .border_1()
                    .border_color(theme::border_widget())
                    .rounded(theme::s(12.0))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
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
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(theme::s(8.0))
                                    .child(icons::icon(icon, 15.0, theme::accent_link()))
                                    .child(
                                        div()
                                            .text_size(theme::st(13.0))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(theme::ink_bright())
                                            .child(title),
                                    ),
                            )
                            .child(titlebar_icon_btn(
                                "fp-close",
                                "Close",
                                Some("Esc"),
                                icons::CLOSE,
                                false,
                                cx.listener(|ws, _, w, cx| {
                                    ws.file_prompt_modal.open = false;
                                    ws.restore_focus(w, cx);
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(
                        div()
                            .p(theme::s(14.0))
                            .flex()
                            .flex_col()
                            .gap(theme::s(8.0))
                            .child(
                                div()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.5))
                                    .text_color(theme::ink_muted())
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .child(SharedString::from(context_line)),
                            )
                            .child(self.file_prompt_modal.input.clone())
                            .when_some(self.file_prompt_modal.error.clone(), |el, err| {
                                el.child(
                                    div()
                                        .px(theme::s(8.0))
                                        .py(theme::s(5.0))
                                        .rounded(theme::s(6.0))
                                        .bg(theme::danger_tint())
                                        .border_1()
                                        .border_color(theme::danger())
                                        .text_size(theme::st(11.0))
                                        .text_color(theme::danger())
                                        .child(SharedString::from(err)),
                                )
                            }),
                    )
                    .child(
                        div()
                            .px(theme::s(16.0))
                            .py(theme::s(10.0))
                            .bg(theme::bg_rail())
                            .border_t_1()
                            .border_color(theme::border_subtle())
                            .flex()
                            .justify_end()
                            .gap(theme::s(8.0))
                            .child(secondary_btn(
                                "Cancel",
                                cx.listener(|ws, _, w, cx| {
                                    ws.file_prompt_modal.open = false;
                                    ws.restore_focus(w, cx);
                                    cx.notify();
                                }),
                            ))
                            .child(
                                div()
                                    .id("file-prompt-submit-btn")
                                    .px(theme::s(14.0))
                                    .py(theme::s(5.0))
                                    .rounded(theme::s(6.0))
                                    .bg(theme::btn_primary_bg())
                                    .hover(|s| s.bg(theme::btn_primary_hover()))
                                    .active(|s| s.opacity(0.75))
                                    .text_size(theme::st(12.0))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(theme::btn_primary_fg())
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|ws, _, w, cx| ws.submit_file_prompt(w, cx)),
                                    )
                                    .child(if self.file_prompt_modal.submitting {
                                        "Working..."
                                    } else {
                                        submit_lbl
                                    }),
                            ),
                    )
                    .with_animation(
                        "fp-enter",
                        Animation::new(Duration::from_millis(120)).with_easing(theme::ease_out_cubic),
                        |el, d| el.opacity(0.25 + 0.75 * d),
                    ),
            )
            .into_any_element()
    }

    fn render_confirm_modal(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let modal = self.confirm_modal.as_ref()?;
        if self.confirm_modal_window == self.code_window.map(Into::into) && self.code_window.is_some() {
            return None;
        }
        Some(render_confirm_modal_view(
            modal,
            self.settings.reduced_motion,
            cx.entity().clone(),
        ))
    }

    fn render_shortcuts_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let card = div()
            .w(theme::s(620.0))
            .max_h(theme::s(560.0))
            .bg(theme::bg_canvas())
            .border_1()
            .border_color(theme::border_widget())
            .rounded(theme::s(12.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .h(theme::s(40.0))
                    .px(theme::s(16.0))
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
                            .child(icons::icon(icons::TERMINAL, 14.5, theme::accent_link()))
                            .child(
                                div()
                                    .text_size(theme::st(13.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme::ink_bright())
                                    .child("Keyboard Shortcuts"),
                            ),
                    )
                    .child(titlebar_icon_btn(
                        "sc-close",
                        "Close",
                        Some("Esc"),
                        icons::CLOSE,
                        false,
                        cx.listener(|ws, _, w, cx| {
                            ws.shortcuts_modal = false;
                            ws.restore_focus(w, cx);
                            cx.notify();
                        }),
                    )),
            )
            .child(
                div()
                    .id("shortcuts-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(theme::s(16.0))
                    .flex()
                    .flex_col()
                    .gap(theme::s(14.0))
                    .child(
                        div()
                            .flex()
                            .gap(theme::s(20.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(theme::s(14.0))
                                    .child(shortcut_group(
                                        "Workbench",
                                        &[
                                            ("Command Palette", "Ctrl+Shift+P"),
                                            ("Command Palette (alt)", "F1"),
                                            ("New Session", "Ctrl+Shift+N"),
                                            ("Toggle Explorer", "Ctrl+Shift+B"),
                                            ("Split Code | Agent", "Ctrl+\\"),
                                            ("Split Code | Agent (alt)", "Ctrl+Shift+D"),
                                            ("Pop Out / Dock Files", "Ctrl+Shift+O"),
                                            ("Prompt Composer", "Ctrl+Shift+M"),
                                            ("Settings & Themes", "Ctrl+,"),
                                            ("Keyboard Shortcuts", "Ctrl+Shift+?"),
                                        ],
                                    )),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(theme::s(14.0))
                                    .child(shortcut_group(
                                        "Tabs & Navigation",
                                        &[
                                            ("Next Tab", "Ctrl+Tab"),
                                            ("Previous Tab", "Ctrl+Shift+Tab"),
                                            ("Jump to Tab 1–9", "Alt+1"),
                                            ("Close Tab (Main)", "Ctrl+Shift+W"),
                                            ("Close Tab (Files Window)", "Ctrl+W"),
                                            ("Rename Session", "Alt+R"),
                                        ],
                                    ))
                                    .child(shortcut_group(
                                        "Editor & Terminal",
                                        &[
                                            ("Save File", "Ctrl+S"),
                                            ("Find in File", "Ctrl+F"),
                                            ("Copy Selection", "Ctrl+Shift+C"),
                                            ("Paste Text / Screenshot", "Ctrl+V"),
                                            ("Zoom Font", "Ctrl+="),
                                            ("Zoom UI Scale", "Ctrl+Shift+="),
                                        ],
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .px(theme::s(10.0))
                            .py(theme::s(7.0))
                            .rounded(theme::s(7.0))
                            .bg(theme::bg_rail())
                            .border_1()
                            .border_color(theme::border_subtle())
                            .text_size(theme::st(11.0))
                            .text_color(theme::ink_secondary())
                            .child("Raw terminal keys (Ctrl+C, Ctrl+D, Ctrl+W, Ctrl+B, Ctrl+K, Ctrl+N) pass directly to bash, vim, and tmux."),
                    ),
            )
            .child(
                div()
                    .px(theme::s(16.0))
                    .py(theme::s(10.0))
                    .bg(theme::bg_rail())
                    .border_t_1()
                    .border_color(theme::border_subtle())
                    .flex()
                    .justify_end()
                    .child(secondary_btn(
                        "Close",
                        cx.listener(|ws, _, w, cx| {
                            ws.shortcuts_modal = false;
                            ws.restore_focus(w, cx);
                            cx.notify();
                        }),
                    )),
            );

        let card_el = if self.settings.reduced_motion {
            card.into_any_element()
        } else {
            card.with_animation(
                "shortcuts-enter",
                Animation::new(Duration::from_millis(120)).with_easing(theme::ease_out_cubic),
                |el, d| el.opacity(0.25 + 0.75 * d),
            )
            .into_any_element()
        };

        div()
            .id("shortcuts-backdrop")
            .absolute()
            .inset_0()
            .bg(theme::bg_overlay())
            .flex()
            .justify_center()
            .items_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|ws, _, w, cx| {
                    cx.stop_propagation();
                    ws.shortcuts_modal = false;
                    ws.restore_focus(w, cx);
                    cx.notify();
                }),
            )
            .child(card_el)
            .into_any_element()
    }

    fn render_global_toast(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.toasts.is_empty() {
            return None;
        }
        let toast_bottom = if self.transfers_open && !self.transfers.is_empty() {
            let popover_h = (52.0 + self.transfers.len() as f32 * 74.0).min(324.0);
            30.0 + popover_h + 12.0
        } else {
            36.0
        };
        let ws_ent = cx.entity().downgrade();
        Some(
            div()
                .id("global-toast-stack")
                .absolute()
                .bottom(theme::s(toast_bottom))
                .right(theme::s(16.0))
                .flex()
                .flex_col()
                .items_end()
                .gap(theme::s(8.0))
                .children(self.toasts.iter().map(|t| {
                    let id = t.id;
                    let target = t.target_session.clone();
                    let restart_on_click = t.restart_on_click;
                    let ws_c = ws_ent.clone();
                    let ws_d = ws_ent.clone();
                    notification_overlay::render_toast_card(
                        t,
                        "toast",
                        move |window, cx| {
                            if let Some(ent) = ws_c.upgrade() {
                                ent.update(cx, |ws, cx| {
                                    if restart_on_click {
                                        ws.restart_for_update(cx);
                                        return;
                                    }
                                    if let Some((ref h, ref sid)) = target {
                                        ws.jump_to_notification_session(h, sid, window, cx);
                                    }
                                    ws.dismiss_toast(id, cx);
                                });
                            }
                        },
                        move |_, cx| {
                            if let Some(ent) = ws_d.upgrade() {
                                ent.update(cx, |ws, cx| ws.dismiss_toast(id, cx));
                            }
                        },
                    )
                }))
                .into_any_element(),
        )
    }
}

impl Focusable for Workspace {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.root_focus.clone()
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Sync terminal visibility atomics before rendering so background tabs skip snapshot & repaint work.
        let code_slot_vis = self.group_slot(GroupRole::Code);
        let main_show_both = self.view_mode == ViewMode::Terminal
            && self.split_open
            && self.code_window.is_none();
        let main_single_slot = self.visible_single_slot();
        for (slot, group) in self.groups.iter().enumerate() {
            let group_visible = (self.view_mode == ViewMode::Terminal
                && (main_show_both || slot == main_single_slot))
                || (self.code_window.is_some() && slot == code_slot_vis);
            for (idx, tab) in group.tabs.iter().enumerate() {
                if let TabKind::Terminal { visible, .. } = &tab.kind {
                    let is_vis = group_visible && group.active_idx == Some(idx);
                    visible.store(is_vis, Ordering::Relaxed);
                }
            }
        }

        let active_session_id = self
            .active_tab()
            .and_then(|t| t.session_id().map(|s| s.to_string()))
            .or_else(|| {
                self.active_pane()
                    .map(|p| p.read(cx).session.id.clone())
            });
        let active_latency_ms = self.active_pane().and_then(|p| p.read(cx).latency_ms);
        let sidebar_right = self.settings.sidebar_right;
        let sidebar_w = theme::sf(self.settings.sidebar_width)
            .clamp(110.0, 520.0)
            .round();

        let ws_entity = cx.entity().clone();

        // Sidebar with zero-reflow opacity transition (closed or Arcade hides Explorer for full-bleed stage).
        let sb_ent = ws_entity.clone();
        let show_sidebar = self.sidebar_open && self.view_mode != ViewMode::Arcade;
        let sidebar_el = if show_sidebar {
            let inner = sidebar::render_sidebar(
                SidebarProps {
                    servers: &self.config.servers,
                    active_server: &self.active_server,
                    online_map: &self.online_map,
                    sessions_by_server: &self.sessions_by_server,
                    active_session_id: active_session_id.as_deref(),
                    active_latency_ms,
                    servers_expanded: self.servers_expanded,
                    personal_expanded: self.personal_expanded,
                    team_expanded: self.team_expanded,
                    show_files: self.settings.show_files_in_explorer,
                    files_expanded: self.files_expanded,
                    file_tree: &self.file_tree,
                    path_editing: self.path_editing,
                    path_input: &self.path_input,
                    width_px: sidebar_w,
                    docked_right: sidebar_right,
                    section_order: &self.settings.explorer_order,
                    server_hover: &self.server_hover,
                    session_hover: &self.session_hover,
                    file_hover: &self.file_hover,
                },
                move |act, w, cx| {
                    sb_ent.update(cx, |ws, cx| ws.handle_sidebar_action(act, w, cx));
                },
            );
            let seq = self.sidebar_anim_seq;
            if seq == 0 {
                Some(inner)
            } else {
                Some(
                    div()
                        .h_full()
                        .w(px(sidebar_w))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .child(inner)
                        .with_animation(
                            SharedString::from(format!("sb-fade-{seq}")),
                            Animation::new(Duration::from_millis(175))
                                .with_easing(theme::ease_out_cubic),
                            move |el, d| el.opacity(0.20 + 0.80 * d),
                        )
                        .into_any_element(),
                )
            }
        } else {
            None
        };

        let sidebar_splitter = if show_sidebar {
            Some(
                div()
                    .id("sidebar-resize-handle")
                    .w(px(5.0))
                    .h_full()
                    .flex_shrink_0()
                    .bg(theme::bg_rail())
                    .hover(|s| s.bg(theme::accent()))
                    .cursor(CursorStyle::ResizeLeftRight)
                    .on_drag(DragSplitter::Sidebar, |_, _, _, cx| cx.new(|_| EmptyDrag)),
            )
        } else {
            None
        };

        // Main center content: Settings OR Access Control OR Draggable Code + Agent Workbench Stage
        let main_area: AnyElement = if self.view_mode == ViewMode::Settings {
            let es = ws_entity.clone();
            let agent_choices = self.available_agents(&self.active_server);
            settings_view::render_settings_view(
                &self.settings,
                self.settings_tab,
                self.settings_tab_anim_seq,
                self.settings_tab_dir,
                &self.settings_tab_hover,
                &self.update_status,
                &agent_choices,
                &self.settings_download_input,
                &self.settings_mirror_input,
                move |act, w, cx| {
                    es.update(cx, |ws, cx| ws.handle_settings_action(act, w, cx));
                },
            )
        } else if self.view_mode == ViewMode::Access {
            let node_servers: Vec<Server> = self
                .config
                .servers
                .iter()
                .filter(|s| s.is_node())
                .cloned()
                .collect();
            let sel = if self.access_server.is_empty() {
                self.active_server.clone()
            } else {
                self.access_server.clone()
            };
            let grants = self.grants_by_server.get(&sel).cloned().unwrap_or_default();
            let sessions = self.sessions_by_server.get(&sel).cloned().unwrap_or_default();
            let ea = ws_entity.clone();
            access::render_access_view(
                &node_servers,
                &sel,
                &grants,
                &sessions,
                self.access_toast.as_deref(),
                move |act, w, cx| {
                    ea.update(cx, |ws, cx| ws.handle_access_action(act, w, cx));
                },
            )
        } else if self.view_mode == ViewMode::Arcade {
            let arcade = self.ensure_arcade_view(cx);
            arcade.into_any_element()
        } else {
            let agent_slot = self.group_slot(GroupRole::Agent);
            let show_watermark = if self.code_window.is_some() {
                self.groups[agent_slot].is_empty()
            } else {
                !self.split_open && self.total_tabs() == 0
            };
            let blocks_area: AnyElement = if show_watermark {
                // Iconic Empty Editor Watermark / Calm First-Run Welcome
                let no_servers = self.config.servers.is_empty();
                div()
                    .flex_1()
                    .h_full()
                    .bg(theme::bg_canvas())
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(theme::s(if no_servers { 18.0 } else { 24.0 }))
                    .child(sidebar::render_srv_mark(
                        if no_servers { 96.0 } else { 132.0 },
                        if no_servers { theme::accent() } else { theme::bg_watermark() },
                    ))
                    .when(!no_servers, |col| {
                        col.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(theme::s(10.0))
                                .child(watermark_row("Show All Commands", "Ctrl+Shift+P"))
                                .child(watermark_row("New Session", "Ctrl+Shift+N"))
                                .child(watermark_row("Split Code | Agent", "Ctrl+\\"))
                                .child(watermark_row("Toggle Explorer", "Ctrl+Shift+B"))
                                .child(watermark_row("Toggle Prompt Panel", "Ctrl+Shift+M")),
                        )
                    })
                    .when(no_servers, |col| {
                        col.child(
                            div()
                                .text_size(theme::st(18.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme::ink_bright())
                                .child("Welcome to SRV"),
                        )
                        .child(
                            div()
                                .max_w(theme::s(420.0))
                                .text_size(theme::st(12.5))
                                .text_color(theme::ink_secondary())
                                .child("Connect a Linux server over SSH or join a team node with an invite link."),
                        )
                        .child(
                            div()
                                .mt(theme::s(6.0))
                                .flex()
                                .items_center()
                                .gap(theme::s(10.0))
                                .child(
                                    div()
                                        .id("wm-add-ssh-btn")
                                        .px(theme::s(16.0))
                                        .py(theme::s(7.5))
                                        .rounded(theme::s(8.0))
                                        .bg(theme::btn_primary_bg())
                                        .hover(|s| s.bg(theme::btn_primary_hover()))
                                        .active(|s| s.opacity(0.75))
                                        .tooltip(tooltip::tip("Deploy SRV to a Linux host via SSH", None))
                                        .flex()
                                        .items_center()
                                        .gap(theme::s(7.0))
                                        .text_size(theme::st(12.5))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(theme::btn_primary_fg())
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|ws, _, window, cx| {
                                                cx.stop_propagation();
                                                ws.open_onboard_modal(OnboardTab::Ssh, window, cx);
                                            }),
                                        )
                                        .child(icons::icon(icons::SERVER, 14.0, theme::btn_primary_fg()))
                                        .child("Add Server"),
                                )
                                .child(
                                    div()
                                        .id("wm-join-invite-btn")
                                        .px(theme::s(16.0))
                                        .py(theme::s(7.5))
                                        .rounded(theme::s(8.0))
                                        .bg(theme::bg_input())
                                        .border_1()
                                        .border_color(theme::border_strong())
                                        .hover(|s| {
                                            s.bg(theme::bg_input_hover())
                                                .text_color(theme::ink_bright())
                                        })
                                        .active(|s| s.opacity(0.75))
                                        .tooltip(tooltip::tip("Paste an invite link or `srv join` command", None))
                                        .flex()
                                        .items_center()
                                        .gap(theme::s(7.0))
                                        .text_size(theme::st(12.5))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(theme::ink_primary())
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|ws, _, window, cx| {
                                                cx.stop_propagation();
                                                ws.open_onboard_modal(OnboardTab::Join, window, cx);
                                            }),
                                        )
                                        .child(icons::icon(icons::PLUG, 14.0, theme::ink_primary()))
                                        .child("Join via Invite"),
                                ),
                        )
                    })
                    .when(!no_servers, |col| {
                        col.child(
                            div()
                                .id("wm-new-session-btn")
                                .mt(theme::s(4.0))
                                .px(theme::s(16.0))
                                .py(theme::s(6.5))
                                .rounded(theme::s(8.0))
                                .bg(theme::btn_primary_bg())
                                .hover(|s| s.bg(theme::btn_primary_hover()))
                                .active(|s| s.opacity(0.75))
                                .text_size(theme::st(12.5))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(theme::btn_primary_fg())
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|ws, _, window, cx| {
                                        cx.stop_propagation();
                                        ws.open_new_session_modal(window, cx);
                                    }),
                                )
                                .child("New Terminal Session"),
                        )
                    })
                    .into_any_element()
            } else if self.split_open && self.code_window.is_none() {
                let left_el = self.render_block_group(0, true, cx);
                let right_el = self.render_block_group(1, true, cx);
                let ratio = self.settings.split_ratio.clamp(0.22, 0.78);
                div()
                    .id("blocks-stage")
                    .flex_1()
                    .w_full()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    .on_drag_move::<DragSplitter>(cx.listener(
                        |ws, ev: &DragMoveEvent<DragSplitter>, _, cx| {
                            if *ev.drag(cx) != DragSplitter::CenterSplit {
                                return;
                            }
                            let total_w = f32::from(ev.bounds.size.width).max(1.0);
                            let rel = (f32::from(ev.event.position.x - ev.bounds.origin.x)
                                / total_w)
                                .clamp(0.22, 0.78);
                            if (ws.settings.split_ratio - rel).abs() >= 0.002 {
                                ws.settings.split_ratio = rel;
                                cx.notify();
                            }
                        },
                    ))
                    .on_drop(cx.listener(|ws, d: &DragSplitter, _, _| {
                        if *d == DragSplitter::CenterSplit {
                            ws.persist_layout();
                        }
                    }))
                    .child(
                        div()
                            .w(gpui::relative(ratio))
                            .min_w_0()
                            .h_full()
                            .overflow_hidden()
                            .child(left_el),
                    )
                    .child(
                        div()
                            .id("center-split-handle")
                            .w(px(5.0))
                            .h_full()
                            .flex_shrink_0()
                            .bg(theme::border_subtle())
                            .hover(|s| s.bg(theme::accent()))
                            .cursor(CursorStyle::ResizeLeftRight)
                            .on_drag(DragSplitter::CenterSplit, |_, _, _, cx| {
                                cx.new(|_| EmptyDrag)
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_hidden()
                            .child(right_el),
                    )
                    .into_any_element()
            } else {
                let slot = self.visible_single_slot();
                let single_el = self.render_block_group(slot, false, cx);
                div()
                    .flex_1()
                    .w_full()
                    .min_h_0()
                    .overflow_hidden()
                    .child(single_el)
                    .into_any_element()
            };

            div()
                .flex_1()
                .h_full()
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(blocks_area)
                .when(self.composer_open, |col| {
                    col.child(self.render_bottom_panel(cx))
                })
                .into_any_element()
        };

        // Modals
        let onboard_modal = if self.onboard.open {
            let e_tab = ws_entity.clone();
            let e_mode = ws_entity.clone();
            let e_start = ws_entity.clone();
            let e_cls = ws_entity.clone();
            Some(onboard::render_onboard_modal(
                &self.onboard,
                move |tab, w, cx| {
                    e_tab.update(cx, |ws, cx| {
                        ws.onboard.tab = tab;
                        ws.onboard.error = None;
                        ws.onboard.focus_primary_input(w, cx);
                        cx.notify();
                    });
                },
                move |m, _, cx| {
                    e_mode.update(cx, |ws, cx| {
                        ws.onboard.mode = m;
                        cx.notify();
                    });
                },
                move |_, cx| {
                    e_start.update(cx, |ws, cx| {
                        if ws.onboard.done {
                            ws.onboard.open = false;
                            cx.notify();
                        } else {
                            ws.start_onboard(cx);
                        }
                    });
                },
                move |_, cx| {
                    e_cls.update(cx, |ws, cx| {
                        ws.onboard.open = false;
                        cx.notify();
                    });
                },
            ))
        } else {
            None
        };

        let invite_modal = self.invite_modal.as_ref().map(|gr| {
            let e_copy = ws_entity.clone();
            let e_cls = ws_entity.clone();
            access::render_invite_qr_modal(
                gr,
                self.qr_copied_key.as_deref(),
                move |label, val, _, cx| {
                    let res = clipboard::write_clipboard_text(&val);
                    e_copy.update(cx, |ws, cx| match res {
                        Ok(()) => {
                            ws.set_qr_copied(label.clone(), cx);
                            ws.show_toast(format!("Copied {label}"), false, cx);
                            ws.set_access_toast(format!("Copied {label}"), cx);
                        }
                        Err(e) => {
                            ws.show_toast(format!("Copy failed: {e}"), true, cx);
                        }
                    });
                },
                move |_, cx| {
                    e_cls.update(cx, |ws, cx| {
                        ws.invite_modal = None;
                        ws.qr_copied_key = None;
                        cx.notify();
                    });
                },
            )
        });

        let access_modal = if self.access_modal.open {
            let node_servers: Vec<Server> = self
                .config
                .servers
                .iter()
                .filter(|s| s.is_node())
                .cloned()
                .collect();
            let e_act = ws_entity.clone();
            Some(access::render_access_modal(
                &self.access_modal,
                &node_servers,
                move |act, _, cx| {
                    e_act.update(cx, |ws, cx| ws.handle_access_modal_action(act, cx));
                },
            ))
        } else {
            None
        };

        let palette_modal = if self.palette.open {
            let all = self.build_palette_items();
            let filtered = self.palette.filtered_items(all, cx);
            let e_sel = ws_entity.clone();
            let e_cls = ws_entity.clone();
            let e_nav = ws_entity.clone();
            let count = filtered.len();
            Some(palette::render_palette(
                &self.palette,
                filtered,
                move |act, w, cx| {
                    e_sel.update(cx, |ws, cx| ws.execute_palette_action(act, w, cx));
                },
                move |w, cx| {
                    e_cls.update(cx, |ws, cx| {
                        ws.palette.open = false;
                        ws.restore_focus(w, cx);
                        cx.notify();
                    });
                },
                move |delta, _, cx| {
                    e_nav.update(cx, |ws, cx| {
                        if count > 0 {
                            let cur = ws.palette.selected as i32;
                            ws.palette.selected = (cur + delta).rem_euclid(count as i32) as usize;
                            cx.notify();
                        }
                    });
                },
            ))
        } else {
            None
        };

        let new_session_modal = if self.new_session_modal.open {
            Some(self.render_new_session_modal(cx))
        } else {
            None
        };

        let rename_modal = if self.rename_modal.open {
            Some(self.render_rename_modal(cx))
        } else {
            None
        };

        let file_prompt_modal = if self.file_prompt_modal.open {
            Some(self.render_file_prompt_modal(cx))
        } else {
            None
        };

        let shortcuts_modal = if self.shortcuts_modal {
            Some(self.render_shortcuts_modal(cx))
        } else {
            None
        };

        let confirm_modal = self.render_confirm_modal(cx);

        let global_toast_el = self.render_global_toast(cx);

        let context_menu_el = if self.context_menu.open
            && self.context_menu_window != self.code_window.map(Into::into)
        {
            let e_cm = ws_entity.clone();
            Some(context_menu::render_context_menu(
                &self.context_menu,
                window.viewport_size(),
                move |_, cx| {
                    e_cm.update(cx, |ws, cx| {
                        ws.context_menu.close();
                        ws.context_menu_window = None;
                        cx.notify();
                    });
                },
            ))
        } else {
            None
        };

        let transfers_popover = if self.transfers_open && !self.transfers.is_empty() {
            let items = self.transfers.clone();
            let popover = div()
                .absolute()
                .bottom(theme::s(30.0))
                .right(theme::s(12.0))
                .w(theme::s(400.0))
                .max_h(theme::s(320.0))
                .bg(theme::bg_rail())
                .border_1()
                .border_color(theme::border_widget())
                .rounded(theme::s(12.0))
                .flex()
                .flex_col()
                .overflow_hidden()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .h(theme::s(32.0))
                            .px(theme::s(12.0))
                            .border_b_1()
                            .border_color(theme::border_subtle())
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(theme::st(11.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme::ink_bright())
                                    .child("FILE TRANSFERS"),
                            )
                            .child(
                                div()
                                    .px(theme::s(6.0))
                                    .py(theme::s(2.0))
                                    .rounded(theme::s(4.0))
                                    .hover(|s| s.bg(theme::bg_elevated()).text_color(theme::ink_primary()))
                                    .text_size(theme::st(10.5))
                                    .text_color(theme::ink_muted())
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|ws, _, _, cx| {
                                            ws.transfers_open = false;
                                            cx.notify();
                                        }),
                                    )
                                    .child("Close"),
                            ),
                    )
                    .child(
                        div()
                            .id("transfers-list")
                            .overflow_y_scroll()
                            .p(theme::s(8.0))
                            .flex()
                            .flex_col()
                            .gap(theme::s(6.0))
                            .children(items.into_iter().map(|t| {
                                let frac = t.progress().clamp(0.0, 1.0);
                                let pct = (frac * 100.0).round() as i32;
                                let arrow = if t.direction == TransferDir::Download {
                                    "↓"
                                } else {
                                    "↑"
                                };
                                let cf = t.cancel_flag.clone();
                                let is_running = t.state == TransferState::Running;
                                let is_done_local = t.state == TransferState::Done;
                                let open_path = t.local_path.clone();
                                let open_ws = ws_entity.clone();
                                let bar_color = match t.state {
                                    TransferState::Done => theme::ready(),
                                    TransferState::Failed | TransferState::Cancelled => theme::danger(),
                                    TransferState::Running => theme::accent(),
                                };
                                let sub = if let Some(err) = t.error {
                                    err
                                } else {
                                    format!(
                                        "{} · {} / {} · {}",
                                        t.transport,
                                        file_tree::format_size(t.bytes_done as i64),
                                        file_tree::format_size(t.bytes_total as i64),
                                        transfer_engine::format_speed(t.speed_bps)
                                    )
                                };
                                div()
                                    .p(theme::s(8.0))
                                    .rounded(theme::s(8.0))
                                    .bg(theme::bg_canvas())
                                    .border_1()
                                    .border_color(theme::border_subtle())
                                    .flex()
                                    .flex_col()
                                    .gap(theme::s(4.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .text_size(theme::st(11.5))
                                                    .text_color(theme::ink_primary())
                                                    .child(SharedString::from(format!(
                                                        "{arrow} {} ({pct}%)",
                                                        t.name
                                                    ))),
                                            )
                                            .when(is_running, |row| {
                                                row.child(
                                                    div()
                                                        .px(theme::s(6.0))
                                                        .py(theme::s(1.5))
                                                        .rounded(theme::s(4.0))
                                                        .bg(theme::danger_tint())
                                                        .text_size(theme::st(10.0))
                                                        .text_color(theme::danger())
                                                        .cursor_pointer()
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            move |_, _, _| {
                                                                cf.store(
                                                                    true,
                                                                    std::sync::atomic::Ordering::Relaxed,
                                                                );
                                                            },
                                                        )
                                                        .child("Cancel"),
                                                )
                                            })
                                            .when(is_done_local, |row| {
                                                row.child(
                                                    div()
                                                        .px(theme::s(7.0))
                                                        .py(theme::s(1.5))
                                                        .rounded(theme::s(4.0))
                                                        .bg(theme::ready_tint())
                                                        .text_size(theme::st(10.0))
                                                        .text_color(theme::ready())
                                                        .cursor_pointer()
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            move |_, _, cx| {
                                                                if let Err(e) = updater::open_local_path(&open_path) {
                                                                    let msg = e.to_string();
                                                                    open_ws.update(cx, |ws, cx| {
                                                                        ws.show_toast(format!("Failed to open: {msg}"), true, cx);
                                                                    });
                                                                }
                                                            },
                                                        )
                                                        .child("Open"),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .h(theme::s(4.0))
                                            .rounded(theme::s(2.0))
                                            .bg(theme::bg_rail())
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .h_full()
                                                    .w(gpui::relative(frac))
                                                    .rounded(theme::s(2.0))
                                                    .bg(bar_color),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .font_family(theme::mono_font_family())
                                            .text_size(theme::st(9.5))
                                            .text_color(theme::ink_muted())
                                            .child(SharedString::from(sub)),
                                    )
                            })),
                    );
            let popover_el = if self.settings.reduced_motion {
                popover.into_any_element()
            } else {
                popover
                    .with_animation(
                        SharedString::from(format!("transfers-pop-enter-{}", self.transfers_anim_seq)),
                        Animation::new(Duration::from_millis(200))
                            .with_easing(theme::ease_out_cubic),
                        |el, d| el.opacity(d),
                    )
                    .into_any_element()
            };
            Some(
                div()
                    .id("transfers-backdrop")
                    .absolute()
                    .inset_0()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|ws, _, w, cx| {
                            cx.stop_propagation();
                            ws.transfers_open = false;
                            ws.restore_focus(w, cx);
                            cx.notify();
                        }),
                    )
                    .child(popover_el)
                    .into_any_element(),
            )
        } else {
            None
        };

        let ui_font_fam: SharedString = self.settings.ui_font_family.clone().into();
        let view_seq = self.view_anim_seq;
        let main_stage_dock = div()
            .id("main-stage-dock")
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .drag_over::<DragSidebar>(move |s, _, _, _| {
                if sidebar_right {
                    s.border_l_2().border_color(theme::accent())
                } else {
                    s.border_r_2().border_color(theme::accent())
                }
            })
            .on_drop(cx.listener(move |ws, _: &DragSidebar, _, cx| {
                cx.stop_propagation();
                ws.dock_sidebar(!sidebar_right, cx);
            }))
            .child(main_area);

        let animated_main = if view_seq == 0 || self.settings.reduced_motion {
            main_stage_dock.into_any_element()
        } else {
            main_stage_dock
                .with_animation(
                    SharedString::from(format!("main-view-{view_seq}")),
                    Animation::new(Duration::from_millis(185)).with_easing(theme::ease_out_cubic),
                    |el, d| el.opacity(0.18 + 0.82 * d),
                )
                .into_any_element()
        };

        let workbench_body = {
            let row = div()
                .flex_1()
                .w_full()
                .min_h_0()
                .flex()
                .flex_row()
                .overflow_hidden()
                .child(self.render_activity_bar(cx));
            if sidebar_right {
                row.child(animated_main)
                    .when_some(sidebar_splitter, |r, sp| r.child(sp))
                    .when_some(sidebar_el, |r, sb| r.child(sb))
            } else {
                row.when_some(sidebar_el, |r, sb| r.child(sb))
                    .when_some(sidebar_splitter, |r, sp| r.child(sp))
                    .child(animated_main)
            }
        };

        // Workbench Frame with global 60fps Sidebar & Composer resize splitters
        div()
            .id("srv-root")
            .track_focus(&self.root_focus)
            .capture_key_down(cx.listener(Self::handle_capture_key_down))
            .on_key_down(cx.listener(Self::handle_global_key_down))
            .on_drag_move::<DragSplitter>(cx.listener(
                |ws, ev: &DragMoveEvent<DragSplitter>, _, cx| match *ev.drag(cx) {
                    DragSplitter::Sidebar => {
                        let rendered_w = if ws.settings.sidebar_right {
                            f32::from(
                                ev.bounds.origin.x + ev.bounds.size.width - ev.event.position.x,
                            )
                        } else {
                            f32::from(ev.event.position.x - ev.bounds.origin.x) - theme::sf(48.0)
                        }
                        .clamp(110.0, 520.0);
                        let new_w = (rendered_w / theme::ui_scale().max(0.5))
                            .clamp(130.0, 520.0)
                            .round();
                        if (ws.settings.sidebar_width - new_w).abs() >= 1.0 {
                            ws.settings.sidebar_width = new_w;
                            cx.notify();
                        }
                    }
                    DragSplitter::Composer => {
                        let new_h = (f32::from(
                            ev.bounds.origin.y + ev.bounds.size.height - ev.event.position.y,
                        ) - theme::sf(24.0))
                        .clamp(88.0, 360.0)
                        .round();
                        if (ws.settings.composer_height - new_h).abs() >= 1.0 {
                            ws.settings.composer_height = new_h;
                            cx.notify();
                        }
                    }
                    DragSplitter::CenterSplit => {}
                },
            ))
            .on_drop(cx.listener(|ws, d: &DragSplitter, _, _| {
                if matches!(d, DragSplitter::Sidebar | DragSplitter::Composer) {
                    ws.persist_layout();
                }
            }))
            .relative()
            .size_full()
            .bg(theme::bg_rail())
            .text_color(theme::ink_primary())
            .font_family(ui_font_fam)
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(self.render_title_bar(cx))
            .child(workbench_body)
            .child(self.render_status_bar(cx))
            .when_some(transfers_popover, |root, p| root.child(p))
            .when_some(onboard_modal, |root, m| root.child(m))
            .when_some(invite_modal, |root, m| root.child(m))
            .when_some(access_modal, |root, m| root.child(m))
            .when_some(new_session_modal, |root, m| root.child(m))
            .when_some(rename_modal, |root, m| root.child(m))
            .when_some(file_prompt_modal, |root, m| root.child(m))
            .when_some(palette_modal, |root, m| root.child(m))
            .when_some(shortcuts_modal, |root, m| root.child(m))
            .when_some(confirm_modal, |root, m| root.child(m))
            .when_some(global_toast_el, |root, t| root.child(t))
            .when_some(context_menu_el, |root, cm| root.child(cm))
    }
}

fn format_code_window_title(active_file: Option<&str>) -> String {
    match active_file.map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) => format!("SRV — {name}"),
        None => "SRV — File View".to_string(),
    }
}

/// Detached OS window hosting the Workspace's Code group (`GroupRole::Code`) full-screen
/// so the user can native Alt+Tab between the terminal window and full-width files.
pub struct CodeWindow {
    ws: Entity<Workspace>,
    focus_handle: FocusHandle,
    last_title: String,
    _ws_sub: Subscription,
}

impl CodeWindow {
    fn new(ws: Entity<Workspace>, initial_title: String, cx: &mut Context<Self>) -> Self {
        let _ws_sub = cx.observe(&ws, |_, _, cx| cx.notify());
        Self {
            ws,
            focus_handle: cx.focus_handle(),
            last_title: initial_title,
            _ws_sub,
        }
    }

    fn dock_back(&self, window: &mut Window, cx: &mut Context<Self>) {
        let main_win = self.ws.read(cx).main_window;
        self.ws
            .update(cx, |ws, cx| ws.on_code_window_closed(true, cx));
        window.remove_window();
        cx.spawn(async move |_, cx| {
            let _ = cx.update(|cx| {
                let _ = main_win.update(cx, |_, w, _| w.activate_window());
            });
        })
        .detach();
    }

    fn switch_code_tab_relative(
        &self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ws.update(cx, |ws, cx| {
            let slot = ws.group_slot(GroupRole::Code);
            let len = ws.groups[slot].tabs.len();
            if len == 0 {
                return;
            }
            let cur = ws.groups[slot].active_idx.unwrap_or(0) as isize;
            let next = (cur + delta).rem_euclid(len as isize) as usize;
            ws.groups[slot].active_idx = Some(next);
            ws.tab_anim_seqs[slot] = ws.tab_anim_seqs[slot].wrapping_add(1);
            ws.groups[slot].tabs[next].focus(window, cx);
            cx.notify();
        });
    }

    fn switch_code_tab_index(
        &self,
        target_idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ws.update(cx, |ws, cx| {
            let slot = ws.group_slot(GroupRole::Code);
            let len = ws.groups[slot].tabs.len();
            if len == 0 {
                return;
            }
            let idx = if target_idx == 8 {
                len - 1
            } else if target_idx < len {
                target_idx
            } else {
                return;
            };
            ws.groups[slot].active_idx = Some(idx);
            ws.tab_anim_seqs[slot] = ws.tab_anim_seqs[slot].wrapping_add(1);
            ws.groups[slot].tabs[idx].focus(window, cx);
            cx.notify();
        });
    }

    fn handle_capture_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        let mods = ks.modifiers;
        let (has_cm, has_confirm) = {
            let ws_r = self.ws.read(cx);
            (
                ws_r.context_menu.open,
                ws_r.confirm_modal.is_some()
                    && ws_r.confirm_modal_window == Some(window.window_handle()),
            )
        };
        if !mods.control && !mods.alt && !mods.platform && ks.key.eq_ignore_ascii_case("escape") {
            if has_cm {
                cx.stop_propagation();
                self.ws.update(cx, |ws, cx| {
                    ws.context_menu.close();
                    ws.context_menu_window = None;
                    cx.notify();
                });
                return;
            }
            if has_confirm {
                cx.stop_propagation();
                self.ws.update(cx, |ws, cx| {
                    ws.dismiss_confirm_modal(Some(window), cx);
                });
                return;
            }
        }
        if has_confirm
            && !mods.control
            && !mods.alt
            && !mods.platform
            && (ks.key.eq_ignore_ascii_case("enter") || ks.key.eq_ignore_ascii_case("return"))
        {
            cx.stop_propagation();
            self.ws.update(cx, |ws, cx| {
                ws.confirm_modal_primary(Some(window), cx);
            });
            return;
        }
        if has_cm || has_confirm {
            return;
        }
        if let Some(tab_cmd) = crate::terminal::emulator::match_tab_hotkey(
            &ks.key,
            ks.key_char.as_deref(),
            mods.control,
            mods.alt,
            mods.shift,
            mods.platform,
        ) {
            cx.stop_propagation();
            match tab_cmd {
                crate::terminal::emulator::TabHotkey::Next => {
                    self.switch_code_tab_relative(1, window, cx);
                }
                crate::terminal::emulator::TabHotkey::Prev => {
                    self.switch_code_tab_relative(-1, window, cx);
                }
                crate::terminal::emulator::TabHotkey::Index(idx) => {
                    self.switch_code_tab_index(idx, window, cx);
                }
            }
        }
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let has_confirm = {
            let ws_r = self.ws.read(cx);
            ws_r.confirm_modal.is_some()
                && ws_r.confirm_modal_window == Some(window.window_handle())
        };
        if has_confirm {
            return;
        }
        let ks = &event.keystroke;
        let key = ks.key.to_ascii_lowercase();
        let mods = ks.modifiers;
        let norm = normalize_hotkey(&key, ks.key_char.as_deref());

        if !mods.control && !mods.alt && !mods.platform && key == "f11" {
            cx.stop_propagation();
            window.toggle_fullscreen();
            return;
        }
        if (mods.control || mods.platform) && mods.shift && !mods.alt && norm == Some('o') {
            cx.stop_propagation();
            self.dock_back(window, cx);
            return;
        }
        if (mods.control || mods.platform) && !mods.alt && norm == Some('w') {
            cx.stop_propagation();
            self.ws.update(cx, |ws, cx| {
                let slot = ws.group_slot(GroupRole::Code);
                if let Some(idx) = ws.groups[slot].active_idx {
                    ws.close_tab(slot, idx, Some(window), cx);
                }
            });
            return;
        }
        if (mods.control || mods.platform) && !mods.alt && (key == "=" || key == "+") {
            cx.stop_propagation();
            self.ws.update(cx, |ws, cx| {
                ws.adjust_editor_font_size(
                    Some(if mods.shift { 0.05 } else { 0.5 }),
                    mods.shift,
                    cx,
                );
            });
            return;
        }
        if (mods.control || mods.platform) && !mods.alt && (key == "-" || key == "_") {
            cx.stop_propagation();
            self.ws.update(cx, |ws, cx| {
                ws.adjust_editor_font_size(
                    Some(if mods.shift { -0.05 } else { -0.5 }),
                    mods.shift,
                    cx,
                );
            });
            return;
        }
        if (mods.control || mods.platform) && !mods.alt && (key == "0" || key == ")") {
            cx.stop_propagation();
            self.ws.update(cx, |ws, cx| {
                ws.adjust_editor_font_size(None, mods.shift, cx);
            });
        }
    }
}

impl Focusable for CodeWindow {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for CodeWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self.ws.read(cx).code_window_title(cx);
        if title != self.last_title {
            window.set_window_title(&title);
            self.last_title = title;
        }

        let ws_r = self.ws.read(cx);
        let code_slot = ws_r.group_slot(GroupRole::Code);
        let group = &ws_r.groups[code_slot];
        let active_idx = group.active_idx;
        let follow_agent = ws_r.settings.follow_agent_code;
        let ui_font_fam: SharedString = ws_r.settings.ui_font_family.clone().into();
        let editor_font_fam = ws_r.settings.editor_font_family.clone();
        let editor_font_size = ws_r.settings.editor_font_size;
        let editor_tab_size = ws_r.settings.editor_tab_size;
        let reduced_motion = ws_r.settings.reduced_motion;
        let show_cm =
            ws_r.context_menu.open && ws_r.context_menu_window == Some(window.window_handle());
        let confirm_snap = if ws_r.confirm_modal_window == Some(window.window_handle()) {
            ws_r.confirm_modal.clone()
        } else {
            None
        };
        let toasts_snap = if cx.active_window() == Some(window.window_handle()) {
            ws_r.toasts.clone()
        } else {
            Vec::new()
        };

        struct TabSnap {
            idx: usize,
            title: String,
            icon: &'static str,
            dirty: bool,
            has_diff: bool,
            active: bool,
        }
        let tabs: Vec<TabSnap> = group
            .tabs
            .iter()
            .enumerate()
            .map(|(idx, tab)| {
                let is_active = active_idx == Some(idx);
                let (title, icon, dirty, has_diff) = match &tab.kind {
                    TabKind::Editor {
                        path,
                        pane,
                        tab_flags,
                    } => {
                        let (dirty, has_diff) = if is_active {
                            let ed = pane.read(cx);
                            (
                                ed.dirty,
                                ed.added_count + ed.modified_count + ed.deleted_count > 0,
                            )
                        } else {
                            let f = tab_flags.load(Ordering::Relaxed);
                            (
                                (f & editor_pane::TAB_FLAG_DIRTY) != 0,
                                (f & editor_pane::TAB_FLAG_HAS_DIFF) != 0,
                            )
                        };
                        (
                            path.rsplit('/').next().unwrap_or(path).to_string(),
                            icons::FILE_CODE,
                            dirty,
                            has_diff,
                        )
                    }
                    TabKind::Terminal {
                        session_id,
                        pane,
                        visible,
                        fallback_title,
                    } => {
                        visible.store(is_active, Ordering::Relaxed);
                        let title = ws_r
                            .sessions_by_server
                            .get(&tab.server_host)
                            .and_then(|list| list.iter().find(|s| s.id == *session_id))
                            .map(|s| s.display_title())
                            .unwrap_or_else(|| {
                                if is_active {
                                    pane.read(cx).session.display_title()
                                } else {
                                    fallback_title.clone()
                                }
                            });
                        (title, icons::TERMINAL, false, false)
                    }
                };
                TabSnap {
                    idx,
                    title,
                    icon,
                    dirty,
                    has_diff,
                    active: is_active,
                }
            })
            .collect();

        let active_editor = group.active_tab().and_then(|t| t.editor_pane());
        let active_tab_host = group.active_tab().map(|t| t.server_host.clone());
        let active_el = group.active_tab().map(|t| t.into_pane_element());

        let context_menu_el = if show_cm {
            let ws_cm = self.ws.clone();
            Some(context_menu::render_context_menu(
                &ws_r.context_menu,
                window.viewport_size(),
                move |_, cx| {
                    ws_cm.update(cx, |ws, cx| {
                        ws.context_menu.close();
                        ws.context_menu_window = None;
                        cx.notify();
                    });
                },
            ))
        } else {
            None
        };

        let ws_entity = self.ws.clone();
        let tab_strip = div()
            .h(theme::s(36.0))
            .w_full()
            .flex_shrink_0()
            .bg(theme::bg_rail())
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .id("code-win-tabs-scroll")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .overflow_x_scroll()
                    .children(tabs.into_iter().map(|t| {
                        let idx = t.idx;
                        let is_active = t.active;
                        let ws_click = ws_entity.clone();
                        let ws_mid = ws_entity.clone();
                        let ws_rclick = ws_entity.clone();
                        let ws_close = ws_entity.clone();
                        div()
                            .id(SharedString::from(format!("cw-tab-{idx}")))
                            .relative()
                            .h_full()
                            .px(theme::s(11.0))
                            .flex_shrink_0()
                            .bg(if is_active {
                                theme::bg_canvas()
                            } else {
                                theme::bg_rail()
                            })
                            .border_r_1()
                            .border_color(theme::border_subtle())
                            .when(!is_active, |el| el.border_b_1())
                            .hover(|s| {
                                s.bg(if is_active {
                                    theme::bg_canvas()
                                } else {
                                    theme::bg_surface()
                                })
                            })
                            .flex()
                            .items_center()
                            .gap(theme::s(7.0))
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                cx.stop_propagation();
                                ws_click.update(cx, |ws, cx| {
                                    let slot = ws.group_slot(GroupRole::Code);
                                    if idx < ws.groups[slot].tabs.len() {
                                        ws.groups[slot].active_idx = Some(idx);
                                        ws.groups[slot].tabs[idx].focus(window, cx);
                                        cx.notify();
                                    }
                                });
                            })
                            .on_mouse_down(MouseButton::Middle, move |_, window, cx| {
                                cx.stop_propagation();
                                ws_mid.update(cx, |ws, cx| {
                                    let slot = ws.group_slot(GroupRole::Code);
                                    ws.close_tab(slot, idx, Some(window), cx);
                                });
                            })
                            .on_mouse_down(MouseButton::Right, move |ev, window, cx| {
                                cx.stop_propagation();
                                ws_rclick.update(cx, |ws, cx| {
                                    let slot = ws.group_slot(GroupRole::Code);
                                    ws.show_tab_menu(slot, idx, ev.position, window, cx);
                                });
                            })
                            .when(is_active, |el| {
                                el.child(
                                    div()
                                        .absolute()
                                        .top_0()
                                        .left_0()
                                        .right_0()
                                        .h(px(2.0))
                                        .bg(theme::accent()),
                                )
                            })
                            .child(icons::icon(
                                t.icon,
                                13.0,
                                if is_active {
                                    theme::accent_link()
                                } else {
                                    theme::ink_muted()
                                },
                            ))
                            .when_some(
                                if t.dirty {
                                    Some(theme::waiting())
                                } else if t.has_diff {
                                    Some(theme::diff_added_bar())
                                } else {
                                    None
                                },
                                |el, dot_color| {
                                    el.child(
                                        div()
                                            .w(theme::s(6.0))
                                            .h(theme::s(6.0))
                                            .rounded(theme::s(3.0))
                                            .flex_shrink_0()
                                            .bg(dot_color),
                                    )
                                },
                            )
                            .child(
                                div()
                                    .whitespace_nowrap()
                                    .text_size(theme::st(12.0))
                                    .text_color(if is_active {
                                        theme::ink_bright()
                                    } else {
                                        theme::ink_secondary()
                                    })
                                    .child(SharedString::from(t.title)),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("cw-tab-close-{idx}")))
                                    .ml(theme::s(3.0))
                                    .w(theme::s(19.0))
                                    .h(theme::s(19.0))
                                    .rounded(theme::s(5.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(|s| s.bg(theme::bg_elevated()))
                                    .active(|s| s.opacity(0.75))
                                    .tooltip(tooltip::tip("Close Tab", Some("Ctrl+W")))
                                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                        cx.stop_propagation();
                                        ws_close.update(cx, |ws, cx| {
                                            let slot = ws.group_slot(GroupRole::Code);
                                            ws.close_tab(slot, idx, Some(window), cx);
                                        });
                                    })
                                    .child(icons::icon(
                                        icons::CLOSE,
                                        12.0,
                                        if is_active {
                                            theme::ink_primary()
                                        } else {
                                            theme::ink_muted()
                                        },
                                    )),
                            )
                    }))
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .border_b_1()
                            .border_color(theme::border_subtle()),
                    ),
            )
            .child(
                div()
                    .h_full()
                    .px(theme::s(8.0))
                    .border_b_1()
                    .border_color(theme::border_subtle())
                    .flex()
                    .items_center()
                    .gap(theme::s(6.0))
                    .child(titlebar_icon_btn(
                        "cw-fullscreen",
                        "Toggle Fullscreen",
                        Some("F11"),
                        icons::SCREEN_FULL,
                        window.is_fullscreen(),
                        |_, window, _| window.toggle_fullscreen(),
                    ))
                    .child(
                        div()
                            .id("cw-dock-back")
                            .h(theme::s(23.0))
                            .px(theme::s(8.0))
                            .rounded(theme::s(6.0))
                            .bg(theme::bg_surface())
                            .border_1()
                            .border_color(theme::border_subtle())
                            .hover(|s| s.bg(theme::bg_elevated()).border_color(theme::accent()))
                            .active(|s| s.opacity(0.75))
                            .tooltip(tooltip::tip(
                                "Dock File View back into Main Window",
                                Some("Ctrl+Shift+O"),
                            ))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(theme::s(5.0))
                            .text_size(theme::st(11.0))
                            .text_color(theme::ink_primary())
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.dock_back(window, cx);
                                }),
                            )
                            .child(icons::icon(
                                icons::SPLIT_HORIZONTAL,
                                12.5,
                                theme::accent_link(),
                            ))
                            .child("Dock"),
                    ),
            );

        let cw_status_info = active_editor.as_ref().map(|editor| {
            let ed = editor.read(cx);
            (
                ed.server_host.clone(),
                ed.cursor_line + 1,
                ed.cursor_col + 1,
                ed.binary,
                ed.truncated,
                ed.live_ws,
            )
        });

        let breadcrumbs = active_editor.map(|editor| {
            let ed = editor.read(cx);
            let host = ed.server_host.clone();
            let path = ed.path.clone();
            let live_badge = if ed.live_ws { "live" } else { "poll" };
            let added = ed.added_count;
            let modified = ed.modified_count;
            let deleted = ed.deleted_count;
            let agent_note = ed.last_agent_note.clone();
            let follow = ed.follow_edits;
            let dirty = ed.dirty;
            let saving = ed.saving;
            let conflict = ed.external_conflict;
            let ed_follow = editor.clone();
            let ed_reload = editor.clone();
            let ed_save = editor.clone();
            let ws_fa = ws_entity.clone();
            let ws_pc = ws_entity.clone();
            let host_pc = host.clone();
            let path_pc = path.clone();

            div()
                .h(theme::s(24.0))
                .px(theme::s(12.0))
                .bg(theme::bg_canvas())
                .border_b_1()
                .border_color(theme::border_subtle())
                .flex()
                .items_center()
                .justify_between()
                .gap(theme::s(8.0))
                .overflow_hidden()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(theme::s(5.0))
                        .overflow_hidden()
                        .child(icons::icon(icons::SERVER, 12.0, theme::ink_muted()))
                        .child(
                            div()
                                .flex_shrink_0()
                                .whitespace_nowrap()
                                .text_size(theme::st(11.0))
                                .text_color(theme::ink_secondary())
                                .child(SharedString::from(host)),
                        )
                        .child(icons::icon(icons::CHEVRON_RIGHT, 12.0, theme::ink_muted()))
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(10.5))
                                .text_color(theme::ink_primary())
                                .child(SharedString::from(path)),
                        )
                        .child(
                            div()
                                .ml(theme::s(4.0))
                                .flex_shrink_0()
                                .px(theme::s(6.0))
                                .rounded(theme::s(4.0))
                                .bg(theme::ready_tint())
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(9.5))
                                .text_color(theme::ready())
                                .child(SharedString::from(format!("● {live_badge}"))),
                        )
                        .when_some(agent_note, |el, note| {
                            el.child(
                                div()
                                    .flex_shrink_0()
                                    .px(theme::s(6.0))
                                    .rounded(theme::s(4.0))
                                    .bg(theme::accent())
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(9.5))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme::accent_fg())
                                    .child(SharedString::from(note)),
                            )
                        })
                        .when(added > 0, |el| {
                            el.child(
                                div()
                                    .flex_shrink_0()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.0))
                                    .text_color(theme::diff_added_bar())
                                    .child(SharedString::from(format!("+{added}"))),
                            )
                        })
                        .when(modified > 0, |el| {
                            el.child(
                                div()
                                    .flex_shrink_0()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.0))
                                    .text_color(theme::diff_modified_bar())
                                    .child(SharedString::from(format!("~{modified}"))),
                            )
                        })
                        .when(deleted > 0, |el| {
                            el.child(
                                div()
                                    .flex_shrink_0()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.0))
                                    .text_color(theme::diff_deleted_bar())
                                    .child(SharedString::from(format!("-{deleted}"))),
                            )
                        }),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(theme::s(4.0))
                        .child(
                            div()
                                .id("cw-follow-agent")
                                .h(theme::s(19.0))
                                .px(theme::s(7.0))
                                .rounded(theme::s(5.0))
                                .bg(if follow_agent {
                                    theme::bg_list_active()
                                } else {
                                    theme::bg_rail()
                                })
                                .hover(|s| s.bg(theme::bg_elevated()))
                                .active(|s| s.opacity(0.75))
                                .tooltip(tooltip::tip(
                                    "Automatically open files modified or inspected by the active agent",
                                    None,
                                ))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(10.0))
                                .text_color(if follow_agent {
                                    theme::accent_link()
                                } else {
                                    theme::ink_muted()
                                })
                                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                    cx.stop_propagation();
                                    ws_fa.update(cx, |ws, cx| {
                                        ws.settings.follow_agent_code =
                                            !ws.settings.follow_agent_code;
                                        if !ws.settings.follow_agent_code {
                                            ws.agent_follow_tab = None;
                                        }
                                        ws.persist_layout();
                                        ws.sync_dir_activity_watch(cx);
                                        cx.notify();
                                    });
                                })
                                .child(if follow_agent {
                                    "Auto-Open Files: ON"
                                } else {
                                    "Auto-Open Files: OFF"
                                }),
                        )
                        .child(
                            div()
                                .id("cw-follow-edits")
                                .h(theme::s(19.0))
                                .px(theme::s(7.0))
                                .rounded(theme::s(5.0))
                                .bg(if follow {
                                    theme::bg_list_active()
                                } else {
                                    theme::bg_rail()
                                })
                                .hover(|s| s.bg(theme::bg_elevated()))
                                .active(|s| s.opacity(0.75))
                                .tooltip(tooltip::tip(
                                    "Auto-scroll to live remote edits",
                                    None,
                                ))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(10.0))
                                .text_color(if follow {
                                    theme::ink_bright()
                                } else {
                                    theme::ink_muted()
                                })
                                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                    cx.stop_propagation();
                                    ed_follow.update(cx, |e, cx| e.toggle_follow_edits(cx));
                                })
                                .child(if follow {
                                    "Auto-Scroll: ON"
                                } else {
                                    "Auto-Scroll: OFF"
                                }),
                        )
                        .when(conflict || dirty, |el| {
                            el.child(breadcrumb_action(
                                "cw-ed-reload",
                                "Reload",
                                "Reload file from server",
                                None,
                                move |_, _, cx| {
                                    ed_reload.update(cx, |e, cx| e.reload_from_remote(cx));
                                },
                            ))
                        })
                        .child(breadcrumb_action(
                            "cw-ed-open-pc",
                            "Open on PC",
                            "Download and open this file in your OS default app",
                            None,
                            move |_, _, cx| {
                                ws_pc.update(cx, |ws, cx| {
                                    ws.open_file_on_pc(&host_pc, path_pc.clone(), cx);
                                });
                            },
                        ))
                        .child(
                            div()
                                .id("cw-ed-save")
                                .h(theme::s(19.0))
                                .px(theme::s(8.0))
                                .rounded(theme::s(5.0))
                                .bg(if saving {
                                    theme::bg_rail()
                                } else if dirty {
                                    theme::btn_primary_bg()
                                } else {
                                    theme::bg_rail()
                                })
                                .when(!saving, |el| {
                                    el.hover(|s| {
                                        s.bg(if dirty {
                                            theme::btn_primary_hover()
                                        } else {
                                            theme::bg_elevated()
                                        })
                                    })
                                    .active(|s| s.opacity(0.75))
                                    .cursor_pointer()
                                })
                                .when(saving, |el| el.opacity(0.65))
                                .tooltip(tooltip::tip(
                                    if saving {
                                        "Saving file…"
                                    } else {
                                        "Save file to server"
                                    },
                                    Some("Ctrl+S"),
                                ))
                                .flex()
                                .items_center()
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(10.0))
                                .text_color(if saving {
                                    theme::ink_muted()
                                } else if dirty {
                                    theme::btn_primary_fg()
                                } else {
                                    theme::ink_muted()
                                })
                                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                    cx.stop_propagation();
                                    if !saving {
                                        ed_save.update(cx, |e, cx| e.save(false, cx));
                                    }
                                })
                                .child(if saving { "Saving…" } else { "Save" }),
                        ),
                )
        });

        let cw_status_bar = {
            let (srv_host, ln_col, encoding, extra_note) = match cw_status_info {
                Some((host, ln, col, binary, truncated, _)) => (
                    host,
                    if binary {
                        None
                    } else {
                        Some(format!("Ln {ln}, Col {col}"))
                    },
                    if binary { "Binary" } else { "UTF-8" },
                    if truncated { Some("Preview truncated") } else { None },
                ),
                None => (
                    active_tab_host.unwrap_or_default(),
                    None,
                    "UTF-8",
                    None,
                ),
            };
            div()
                .h(theme::s(22.0))
                .w_full()
                .flex_shrink_0()
                .px(theme::s(10.0))
                .bg(theme::bg_rail())
                .border_t_1()
                .border_color(theme::border_subtle())
                .flex()
                .items_center()
                .justify_between()
                .gap(theme::s(12.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::s(8.0))
                        .when(!srv_host.is_empty(), |row| {
                            row.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(theme::s(4.0))
                                    .child(icons::icon(icons::SERVER, 11.5, theme::accent_link()))
                                    .child(
                                        div()
                                            .font_family(theme::mono_font_family())
                                            .text_size(theme::st(10.0))
                                            .text_color(theme::ink_primary())
                                            .child(SharedString::from(format!("Node: {srv_host}"))),
                                    ),
                            )
                        })
                        .when_some(extra_note, |row, note| {
                            row.child(
                                div()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.0))
                                    .text_color(theme::waiting())
                                    .child(note),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::s(12.0))
                        .font_family(theme::mono_font_family())
                        .text_size(theme::st(10.0))
                        .text_color(theme::ink_secondary())
                        .when_some(ln_col, |row, pos| {
                            row.child(
                                div()
                                    .text_color(theme::ink_primary())
                                    .child(SharedString::from(pos)),
                            )
                        })
                        .child(SharedString::from(format!("Spaces: {editor_tab_size}")))
                        .child(encoding)
                        .child(SharedString::from(format!(
                            "{editor_font_fam} {editor_font_size:.1}px"
                        ))),
                )
        };

        let confirm_modal_el = confirm_snap
            .as_ref()
            .map(|m| render_confirm_modal_view(m, reduced_motion, self.ws.clone()));

        let toast_el = if toasts_snap.is_empty() {
            None
        } else {
            let ws_weak = self.ws.downgrade();
            Some(
                div()
                    .id("cw-toast-stack")
                    .absolute()
                    .bottom(theme::s(32.0))
                    .right(theme::s(16.0))
                    .flex()
                    .flex_col()
                    .items_end()
                    .gap(theme::s(8.0))
                    .children(toasts_snap.into_iter().map(|t| {
                        let id = t.id;
                        let w1 = ws_weak.clone();
                        let w2 = ws_weak.clone();
                        notification_overlay::render_toast_card(
                            &t,
                            "cw-toast",
                            move |_, cx| {
                                if let Some(ent) = w1.upgrade() {
                                    ent.update(cx, |ws, cx| ws.dismiss_toast(id, cx));
                                }
                            },
                            move |_, cx| {
                                if let Some(ent) = w2.upgrade() {
                                    ent.update(cx, |ws, cx| ws.dismiss_toast(id, cx));
                                }
                            },
                        )
                    })),
            )
        };

        div()
            .id("code-window-root")
            .track_focus(&self.focus_handle)
            .capture_key_down(cx.listener(Self::handle_capture_key_down))
            .on_key_down(cx.listener(Self::handle_key_down))
            .relative()
            .size_full()
            .bg(theme::bg_canvas())
            .text_color(theme::ink_primary())
            .font_family(ui_font_fam)
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(tab_strip)
            .when_some(breadcrumbs, |col, bc| col.child(bc))
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .min_h_0()
                    .overflow_hidden()
                    .when_some(active_el, |el, pane| el.child(pane)),
            )
            .child(cw_status_bar)
            .when_some(confirm_modal_el, |root, m| root.child(m))
            .when_some(toast_el, |root, t| root.child(t))
            .when_some(context_menu_el, |root, cm| root.child(cm))
    }
}

fn render_confirm_modal_view(
    modal: &ConfirmModal,
    reduced_motion: bool,
    ws: Entity<Workspace>,
) -> AnyElement {
    let ws_cancel_x = ws.clone();
    let ws_cancel = ws.clone();
    let ws_secondary = ws.clone();
    let ws_primary = ws;
    let danger = modal.danger;
    let icon_path = if danger { icons::TRASH } else { icons::FILE_CODE };
    let icon_color = if danger { theme::danger() } else { theme::waiting() };

    let card = div()
        .w(theme::s(450.0))
        .bg(theme::bg_canvas())
        .border_1()
        .border_color(if danger {
            theme::danger()
        } else {
            theme::border_widget()
        })
        .rounded(theme::s(12.0))
        .overflow_hidden()
        .flex()
        .flex_col()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .h(theme::s(40.0))
                .px(theme::s(16.0))
                .bg(theme::bg_rail())
                .border_b_1()
                .border_color(theme::border_subtle())
                .flex()
                .items_center()
                .justify_between()
                .gap(theme::s(8.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(theme::s(8.0))
                        .child(icons::icon(icon_path, 15.0, icon_color))
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_size(theme::st(13.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme::ink_bright())
                                .child(SharedString::from(modal.title.clone())),
                        ),
                )
                .child(titlebar_icon_btn(
                    "confirm-close",
                    "Cancel",
                    Some("Esc"),
                    icons::CLOSE,
                    false,
                    move |_, w, cx| {
                        ws_cancel_x.update(cx, |ws, cx| ws.dismiss_confirm_modal(Some(w), cx));
                    },
                )),
        )
        .child(
            div()
                .p(theme::s(16.0))
                .text_size(theme::st(12.0))
                .text_color(theme::ink_primary())
                .child(SharedString::from(modal.detail.clone())),
        )
        .child(
            div()
                .px(theme::s(16.0))
                .py(theme::s(10.0))
                .bg(theme::bg_rail())
                .border_t_1()
                .border_color(theme::border_subtle())
                .flex()
                .items_center()
                .justify_end()
                .gap(theme::s(8.0))
                .child(secondary_btn("Cancel", move |_, w, cx| {
                    cx.stop_propagation();
                    ws_cancel.update(cx, |ws, cx| ws.dismiss_confirm_modal(Some(w), cx));
                }))
                .when_some(modal.secondary_label, |row, sec_lbl| {
                    row.child(
                        div()
                            .id("confirm-secondary-btn")
                            .px(theme::s(12.0))
                            .py(theme::s(5.0))
                            .rounded(theme::s(6.0))
                            .bg(theme::danger_tint())
                            .border_1()
                            .border_color(theme::danger())
                            .hover(|s| s.bg(theme::bg_elevated()))
                            .active(|s| s.opacity(0.75))
                            .text_size(theme::st(12.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(theme::danger())
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                cx.stop_propagation();
                                ws_secondary
                                    .update(cx, |ws, cx| ws.confirm_modal_secondary(Some(w), cx));
                            })
                            .child(sec_lbl),
                    )
                })
                .child(
                    div()
                        .id("confirm-primary-btn")
                        .px(theme::s(14.0))
                        .py(theme::s(5.0))
                        .rounded(theme::s(6.0))
                        .bg(if danger {
                            theme::danger()
                        } else {
                            theme::btn_primary_bg()
                        })
                        .hover(|s| {
                            if danger {
                                s.opacity(0.88)
                            } else {
                                s.bg(theme::btn_primary_hover())
                            }
                        })
                        .active(|s| s.opacity(0.75))
                        .tooltip(tooltip::tip("Confirm", Some("Enter")))
                        .text_size(theme::st(12.0))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(if danger {
                            theme::ink_bright()
                        } else {
                            theme::btn_primary_fg()
                        })
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            cx.stop_propagation();
                            ws_primary.update(cx, |ws, cx| ws.confirm_modal_primary(Some(w), cx));
                        })
                        .child(modal.confirm_label),
                ),
        );

    let card_el = if reduced_motion {
        card.into_any_element()
    } else {
        card.with_animation(
            "confirm-modal-enter",
            Animation::new(Duration::from_millis(120)).with_easing(theme::ease_out_cubic),
            |el, d| el.opacity(0.25 + 0.75 * d),
        )
        .into_any_element()
    };

    // Blocking backdrop: absorbs outside clicks without dismissing destructive confirmation.
    div()
        .id("confirm-modal-backdrop")
        .absolute()
        .inset_0()
        .bg(theme::bg_overlay())
        .flex()
        .justify_center()
        .items_center()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(card_el)
        .into_any_element()
}

fn shortcut_group(title: &'static str, rows: &[(&'static str, &'static str)]) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(theme::s(6.0))
        .child(
            div()
                .text_size(theme::st(11.0))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(theme::ink_muted())
                .child(title),
        )
        .children(rows.iter().map(|&(label, keys)| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(theme::s(10.0))
                .child(
                    div()
                        .text_size(theme::st(12.0))
                        .text_color(theme::ink_primary())
                        .child(label),
                )
                .child(palette::render_keybinding_caps(keys, false))
        }))
}

fn titlebar_icon_btn(
    id: impl Into<gpui::ElementId>,
    tip_label: &'static str,
    shortcut: Option<&'static str>,
    icon_path: &'static str,
    active: bool,
    on_click: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .w(theme::s(25.0))
        .h(theme::s(25.0))
        .flex_shrink_0()
        .rounded(theme::s(6.0))
        .bg(if active {
            theme::bg_elevated()
        } else {
            theme::bg_rail()
        })
        .hover(|s| s.bg(theme::bg_elevated()))
        .active(|s| s.opacity(0.75))
        .tooltip(tooltip::tip(tip_label, shortcut))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |ev, w, cx| {
            cx.stop_propagation();
            on_click(ev, w, cx);
        })
        .child(icons::icon(
            icon_path,
            15.0,
            if active {
                theme::ink_bright()
            } else {
                theme::ink_primary()
            },
        ))
}

#[allow(clippy::too_many_arguments)]
fn activity_bar_item(
    id: &'static str,
    tip_label: &'static str,
    shortcut: Option<&'static str>,
    icon_path: &'static str,
    active: bool,
    show_indicator: bool,
    badge: Option<usize>,
    on_click: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .relative()
        .w(theme::s(48.0))
        .h(theme::s(42.0))
        .flex()
        .items_center()
        .justify_center()
        .active(|s| s.opacity(0.75))
        .tooltip(tooltip::tip(tip_label, shortcut))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |ev, w, cx| {
            cx.stop_propagation();
            on_click(ev, w, cx);
        })
        .when(active && show_indicator, |el| {
            el.child(
                div()
                    .absolute()
                    .left_0()
                    .top(theme::s(8.0))
                    .bottom(theme::s(8.0))
                    .w(px(3.0))
                    .rounded_r(px(3.0))
                    .bg(theme::accent()),
            )
        })
        .child(
            div()
                .w(theme::s(34.0))
                .h(theme::s(34.0))
                .rounded(theme::s(8.0))
                .bg(if active {
                    theme::bg_elevated()
                } else {
                    theme::bg_rail()
                })
                .hover(|s| s.bg(theme::bg_elevated()))
                .flex()
                .items_center()
                .justify_center()
                .child(icons::icon(
                    icon_path,
                    21.0,
                    if active {
                        theme::ink_activity()
                    } else {
                        theme::ink_muted()
                    },
                )),
        )
        .when_some(badge, |el, n| {
            el.child(
                div()
                    .absolute()
                    .right(theme::s(6.0))
                    .bottom(theme::s(5.0))
                    .min_w(theme::s(16.0))
                    .h(theme::s(16.0))
                    .px(theme::s(4.0))
                    .rounded(theme::s(8.0))
                    .bg(theme::accent())
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(theme::st(9.0))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(theme::accent_fg())
                    .child(SharedString::from(n.to_string())),
            )
        })
}

fn breadcrumb_action(
    id: &'static str,
    label: &'static str,
    tip_label: &'static str,
    shortcut: Option<&'static str>,
    on_click: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .h(theme::s(19.0))
        .px(theme::s(7.0))
        .rounded(theme::s(5.0))
        .flex_shrink_0()
        .whitespace_nowrap()
        .flex()
        .items_center()
        .font_family(theme::mono_font_family())
        .text_size(theme::st(10.0))
        .text_color(theme::ink_muted())
        .hover(|s| s.bg(theme::bg_elevated()).text_color(theme::ink_primary()))
        .active(|s| s.opacity(0.75))
        .tooltip(tooltip::tip(tip_label, shortcut))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |ev, w, cx| {
            cx.stop_propagation();
            on_click(ev, w, cx);
        })
        .child(label)
}

fn secondary_btn(
    label: &'static str,
    on_click: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(SharedString::from(format!("sec-btn-{label}")))
        .px(theme::s(12.0))
        .py(theme::s(5.0))
        .rounded(theme::s(6.0))
        .bg(theme::bg_input())
        .border_1()
        .border_color(theme::border_strong())
        .hover(|s| s.bg(theme::bg_input_hover()).text_color(theme::ink_bright()))
        .active(|s| s.opacity(0.75))
        .text_size(theme::st(12.0))
        .text_color(theme::ink_primary())
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, on_click)
        .child(label)
}

fn watermark_row(label: &'static str, keys: &'static str) -> impl IntoElement {
    div()
        .w(theme::s(360.0))
        .flex()
        .items_center()
        .gap(theme::s(14.0))
        .child(
            div()
                .flex_1()
                .flex()
                .justify_end()
                .whitespace_nowrap()
                .text_size(theme::st(12.5))
                .text_color(theme::ink_secondary())
                .child(label),
        )
        .child(
            div()
                .w(theme::s(150.0))
                .flex()
                .items_center()
                .child(palette::render_keybinding_caps(keys, false)),
        )
}

fn agent_binary_name(agent_id: &str) -> &str {
    match agent_id.to_ascii_lowercase().as_str() {
        "cursor" => "agent",
        other => match other {
            "" => "shell",
            _ => agent_id,
        },
    }
}

fn rank_and_filter_agents(
    raw: &[client::AgentInfo],
    probed_bins: Option<&HashSet<String>>,
    usage: &HashMap<String, u32>,
) -> Vec<(String, String)> {
    let mut kept: Vec<(usize, u32, bool, String, String)> = raw
        .iter()
        .enumerate()
        .filter_map(|(idx, a)| {
            let is_shell = a.id == "shell";
            let is_installed = if is_shell {
                true
            } else if let Some(flag) = a.installed {
                flag
            } else if let Some(bins) = probed_bins {
                let bin = agent_binary_name(&a.id);
                bins.contains(bin)
            } else {
                true
            };
            if !is_installed {
                return None;
            }
            let freq = usage.get(&a.id).copied().unwrap_or(0);
            Some((idx, freq, is_shell, a.id.clone(), a.name.clone()))
        })
        .collect();

    kept.sort_by(|a, b| {
        // Most frequently used first; tie-break non-shell before shell, then catalog order.
        b.1.cmp(&a.1)
            .then_with(|| a.2.cmp(&b.2))
            .then_with(|| a.0.cmp(&b.0))
    });

    kept.into_iter().map(|(_, _, _, id, name)| (id, name)).collect()
}

fn find_reusable_follow_slot<'a>(
    tabs: impl IntoIterator<Item = (&'a str, Option<&'a str>, bool)>,
    follow_key: Option<(&str, &str)>,
) -> Option<usize> {
    let (target_host, target_path) = follow_key?;
    tabs.into_iter().enumerate().find_map(|(idx, (host, path, dirty))| {
        if !dirty && host == target_host && path == Some(target_path) {
            Some(idx)
        } else {
            None
        }
    })
}

fn resolve_hint_path(workdir: &str, raw: &str, tree_root: &str) -> String {
    let raw = raw.trim();
    if raw.starts_with('/') || raw.starts_with("~/") {
        return raw.to_string();
    }
    let base = if !workdir.trim().is_empty() && workdir.trim() != "~" {
        workdir.trim()
    } else if !tree_root.trim().is_empty() {
        tree_root.trim()
    } else {
        "~"
    };
    let clean_raw = raw.strip_prefix("./").unwrap_or(raw);
    format!("{}/{}", base.trim_end_matches('/'), clean_raw)
}

fn collect_link_path_candidates(
    session_dir: &str,
    tree_root: &str,
    default_dir: &str,
    raw: &str,
) -> Vec<String> {
    let raw = raw.trim();
    if raw.starts_with('/') || raw.starts_with("~/") {
        return vec![raw.to_string()];
    }
    let mut out = Vec::new();
    for base in [session_dir, tree_root, default_dir] {
        let b = base.trim();
        if b.is_empty() {
            continue;
        }
        let cand = resolve_hint_path(b, raw, default_dir);
        if !out.iter().any(|x| x == &cand) {
            out.push(cand);
        }
    }
    if out.is_empty() {
        out.push(resolve_hint_path(session_dir, raw, default_dir));
    }
    out
}

fn local_existing_path(raw: &str) -> Option<PathBuf> {
    let clean = raw.trim();
    if clean.is_empty() {
        return None;
    }
    let candidate = if let Some(rest) = clean
        .strip_prefix("~/")
        .or_else(|| clean.strip_prefix("~\\"))
    {
        let home = std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .ok()?;
        PathBuf::from(home).join(rest)
    } else {
        PathBuf::from(clean)
    };
    candidate.exists().then_some(candidate)
}

fn format_update_speed(bps: f64) -> String {
    if bps >= 1024.0 * 1024.0 {
        format!("{:.1} MB/s", bps / (1024.0 * 1024.0))
    } else if bps >= 1024.0 {
        format!("{:.0} KB/s", bps / 1024.0)
    } else {
        format!("{:.0} B/s", bps.max(0.0))
    }
}

/// Avoids closing a newly created tab when an in-flight `/api/events` snapshot arrives
/// from before `POST /api/sessions` completed, or when a crashed startup tab is kept open.
fn should_close_vanished_tab(
    was_online: bool,
    seen_in_server_list: bool,
    keep_open_on_exit: bool,
    age: Duration,
) -> bool {
    if !was_online || keep_open_on_exit {
        return false;
    }
    seen_in_server_list || age >= Duration::from_secs(12)
}

fn collect_quick_dirs(
    current_root: Option<&str>,
    recent: &[String],
    sessions: &[SessionInfo],
    pinned: &[String],
) -> Vec<String> {
    const MAX_CHIPS: usize = 10;
    let mut out: Vec<String> = Vec::new();
    let push_dir = |out: &mut Vec<String>, raw: &str| {
        if out.len() >= MAX_CHIPS - 1 {
            return;
        }
        if let Some(norm) = settings::normalize_recent_dir(raw) {
            if !out.contains(&norm) {
                out.push(norm);
            }
        }
    };
    if let Some(root) = current_root {
        push_dir(&mut out, root);
    }
    for d in recent {
        push_dir(&mut out, d);
    }
    let mut sorted_sessions: Vec<&SessionInfo> = sessions.iter().collect();
    sorted_sessions.sort_by_key(|s| std::cmp::Reverse(s.updated.max(s.started)));
    for s in sorted_sessions {
        push_dir(&mut out, &s.dir);
    }
    for d in pinned {
        push_dir(&mut out, d);
    }
    if !out.iter().any(|d| d == "~") {
        out.push("~".into());
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FileOpenTarget {
    Default,
    SeparateWindow,
    InlineSplit,
}

fn resolve_file_open_in_window(
    target: FileOpenTarget,
    open_files_in_window: bool,
    code_window_open: bool,
    code_window_opening: bool,
) -> bool {
    match target {
        FileOpenTarget::SeparateWindow => true,
        FileOpenTarget::InlineSplit => false,
        FileOpenTarget::Default => open_files_in_window || code_window_open || code_window_opening,
    }
}

fn should_open_on_pc_by_ext(path: &str) -> bool {
    let Some((_, ext)) = path.rsplit_once('.') else {
        return false;
    };
    // Images (png/jpg/webp/gif/bmp/tiff/svg) and text/code/html/csv open directly inside SRV File View.
    // Only non-viewable binary/office/archive/media containers download to open on the user's PC.
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "zip" | "tar" | "gz" | "7z"
            | "rar" | "exe" | "dmg" | "deb" | "mp4" | "mov" | "mkv" | "mp3" | "wav" | "flac"
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WorkbenchHotkey {
    CloseTab,
    TogglePalette,
    ToggleComposer,
    ToggleSidebar,
    ToggleSplit,
    ToggleCodeWindow,
    NewSession,
    ToggleSettings,
    ZoomIn { ui_only: bool },
    ZoomOut { ui_only: bool },
    ZoomReset { ui_only: bool },
    RenameSession,
    ToggleShortcuts,
}

fn match_workbench_hotkey(
    key: &str,
    key_char: Option<&str>,
    ctrl: bool,
    alt: bool,
    shift: bool,
    platform: bool,
) -> Option<WorkbenchHotkey> {
    let cmd = ctrl || platform;
    let norm = normalize_hotkey(key, key_char);

    if !ctrl && !alt && !shift && !platform && key == "f1" {
        return Some(WorkbenchHotkey::TogglePalette);
    }
    if cmd && shift && !alt {
        match norm {
            Some('p') => return Some(WorkbenchHotkey::TogglePalette),
            Some('m') => return Some(WorkbenchHotkey::ToggleComposer),
            Some('b') => return Some(WorkbenchHotkey::ToggleSidebar),
            Some('d') => return Some(WorkbenchHotkey::ToggleSplit),
            Some('w') => return Some(WorkbenchHotkey::CloseTab),
            Some('n') => return Some(WorkbenchHotkey::NewSession),
            Some('o') => return Some(WorkbenchHotkey::ToggleCodeWindow),
            _ => {}
        }
        if key == "?" || key == "/" {
            return Some(WorkbenchHotkey::ToggleShortcuts);
        }
    }
    if cmd && !alt && key == "\\" {
        return Some(WorkbenchHotkey::ToggleSplit);
    }
    if cmd && !alt && !shift && key == "," {
        return Some(WorkbenchHotkey::ToggleSettings);
    }
    if cmd && !alt && (key == "=" || key == "+") {
        return Some(WorkbenchHotkey::ZoomIn { ui_only: shift });
    }
    if cmd && !alt && (key == "-" || key == "_") {
        return Some(WorkbenchHotkey::ZoomOut { ui_only: shift });
    }
    if cmd && !alt && (key == "0" || key == ")") {
        return Some(WorkbenchHotkey::ZoomReset { ui_only: shift });
    }
    if alt && !ctrl && !platform && !shift && norm == Some('r') {
        return Some(WorkbenchHotkey::RenameSession);
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn should_block_background_hotkeys(
    confirm_open: bool,
    shortcuts_open: bool,
    palette_open: bool,
    new_session_open: bool,
    rename_open: bool,
    file_prompt_open: bool,
    onboard_open: bool,
    invite_open: bool,
    access_modal_open: bool,
    context_menu_open: bool,
    transfers_open: bool,
) -> bool {
    confirm_open
        || shortcuts_open
        || palette_open
        || new_session_open
        || rename_open
        || file_prompt_open
        || onboard_open
        || invite_open
        || access_modal_open
        || context_menu_open
        || transfers_open
}

fn validate_worker_id(id: &str) -> Result<(), &'static str> {
    let bytes = id.as_bytes();
    if bytes.is_empty() {
        return Err("Worker ID is required");
    }
    if !(2..=21).contains(&bytes.len()) {
        return Err("Worker ID must be 2-21 chars starting with a-z (allowed: a-z, 0-9, _, -)");
    }
    if !bytes[0].is_ascii_lowercase() {
        return Err("Worker ID must start with a lowercase letter (a-z)");
    }
    if !bytes[1..]
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_' || *b == b'-')
    {
        return Err("Worker ID may only contain lowercase letters, digits, '_' or '-'");
    }
    Ok(())
}

fn parse_positive_quota(raw: &str, field: &str) -> Result<i32, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("{field} is required"));
    }
    let val = trimmed
        .parse::<i32>()
        .map_err(|_| format!("{field} must be a valid whole number"))?;
    if val <= 0 {
        return Err(format!("{field} must be greater than 0"));
    }
    Ok(val)
}

fn is_ai_coding_agent(agent: &str) -> bool {
    matches!(
        agent.trim().to_ascii_lowercase().as_str(),
        "claude" | "codex" | "opencode" | "gemini" | "agy"
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ServerConnState {
    Connected,
    Offline,
    Connecting,
    SshReady,
    None,
}

fn status_bar_server_badge(
    active_server: &str,
    server: Option<&Server>,
    online_state: Option<bool>,
) -> (String, &'static str, ServerConnState) {
    if active_server.is_empty() {
        return ("Connect".to_string(), "", ServerConnState::None);
    }
    if server.is_some_and(|s| s.is_node()) {
        let (label, state) = match online_state {
            Some(true) => ("Connected", ServerConnState::Connected),
            Some(false) => ("Offline", ServerConnState::Offline),
            None => ("Connecting", ServerConnState::Connecting),
        };
        (format!("Node: {active_server}"), label, state)
    } else {
        (
            format!("SSH: {active_server}"),
            "SSH Ready",
            ServerConnState::SshReady,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_move_and_reorder_tabs_across_blocks() {
        let mut groups = [
            (vec!["main.go", "schema.sql"], Some(1)),
            (vec!["app"], Some(0)),
        ];

        // Reorder within group 0: move index 1 -> 0
        assert!(move_tab_generic(&mut groups, 0, 1, 0, Some(0)));
        assert_eq!(groups[0].0, vec!["schema.sql", "main.go"]);
        assert_eq!(groups[0].1, Some(0));

        // Move tab across blocks: group 0[0] -> group 1 append
        assert!(move_tab_generic(&mut groups, 0, 0, 1, None));
        assert_eq!(groups[0].0, vec!["main.go"]);
        assert_eq!(groups[0].1, Some(0));
        assert_eq!(groups[1].0, vec!["app", "schema.sql"]);
        assert_eq!(groups[1].1, Some(1));

        // Move last remaining tab from group 0 -> group 1 at index 0
        assert!(move_tab_generic(&mut groups, 0, 0, 1, Some(0)));
        assert!(groups[0].0.is_empty());
        assert_eq!(groups[0].1, None);
        assert_eq!(groups[1].0, vec!["main.go", "app", "schema.sql"]);
        assert_eq!(groups[1].1, Some(0));
    }

    #[test]
    fn reorder_explorer_sections_roundtrip() {
        let mut order: Vec<String> = vec!["servers".into(), "sessions".into(), "files".into()];
        assert!(reorder_keys(&mut order, "files", "servers"));
        assert_eq!(order, vec!["files", "servers", "sessions"]);
        assert!(!reorder_keys(&mut order, "files", "files"));
    }

    #[test]
    fn adjust_active_index_on_tab_close() {
        let mut active = Some(2);
        adjust_active_on_close(&mut active, 0, 2);
        assert_eq!(active, Some(1));
        adjust_active_on_close(&mut active, 1, 1);
        assert_eq!(active, Some(0));
        adjust_active_on_close(&mut active, 0, 0);
        assert_eq!(active, None);
    }

    #[test]
    fn filters_installed_agents_and_sorts_by_usage_frequency() {
        let raw = vec![
            client::AgentInfo { id: "claude".into(), name: "Claude Code".into(), installed: Some(true) },
            client::AgentInfo { id: "cursor".into(), name: "Cursor".into(), installed: Some(false) },
            client::AgentInfo { id: "agy".into(), name: "Agy".into(), installed: Some(true) },
            client::AgentInfo { id: "codex".into(), name: "Codex".into(), installed: Some(true) },
            client::AgentInfo { id: "shell".into(), name: "Shell".into(), installed: Some(true) },
        ];
        let mut usage = HashMap::new();
        usage.insert("agy".to_string(), 7);
        usage.insert("codex".to_string(), 2);

        let ranked = rank_and_filter_agents(&raw, None, &usage);
        let ids: Vec<&str> = ranked.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, vec!["agy", "codex", "claude", "shell"]);

        // Legacy server (`installed == None`) uses fallback binary probe set and keeps Cursor when `"agent"` exists.
        let legacy = vec![
            client::AgentInfo { id: "claude".into(), name: "Claude Code".into(), installed: None },
            client::AgentInfo { id: "cursor".into(), name: "Cursor".into(), installed: None },
            client::AgentInfo { id: "aider".into(), name: "Aider".into(), installed: None },
            client::AgentInfo { id: "shell".into(), name: "Shell".into(), installed: None },
        ];
        let mut bins = HashSet::new();
        bins.insert("agent".to_string());
        let ranked_legacy = rank_and_filter_agents(&legacy, Some(&bins), &HashMap::new());
        let legacy_ids: Vec<&str> = ranked_legacy.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(legacy_ids, vec!["cursor", "shell"]);
    }

    #[test]
    fn resolves_relative_agent_file_hints() {
        assert_eq!(
            resolve_hint_path("/root/srv", "./src/main.rs", "/root/srv"),
            "/root/srv/src/main.rs"
        );
        assert_eq!(
            resolve_hint_path("~", "workspace.rs", "/root/srv"),
            "/root/srv/workspace.rs"
        );
        assert_eq!(
            resolve_hint_path("/root/srv", "/etc/hosts", "/root/srv"),
            "/etc/hosts"
        );
        assert!(!should_open_on_pc_by_ext("/tmp/clip.png"));
        assert!(!should_open_on_pc_by_ext("diagram.svg"));
        assert!(!should_open_on_pc_by_ext("page.html"));
        assert!(should_open_on_pc_by_ext("report.PDF"));
        assert!(!should_open_on_pc_by_ext("src/main.rs"));
        assert_eq!(
            collect_link_path_candidates(
                "~",
                "/root/parserx-work",
                "~",
                "docs/superpowers/plans/p.md"
            ),
            vec![
                "~/docs/superpowers/plans/p.md".to_string(),
                "/root/parserx-work/docs/superpowers/plans/p.md".to_string(),
            ]
        );
        assert_eq!(
            collect_link_path_candidates("~", "/root/parserx-work", "~", "/tmp/a.md"),
            vec!["/tmp/a.md".to_string()]
        );
    }

    #[test]
    fn cycles_and_jumps_visible_tabs_across_single_and_split_groups() {
        // Single-group mode: only the visible slot cycles and wraps cleanly.
        assert_eq!(step_tab_slot([2, 3], false, 1, 1, Some(0), 1), Some((1, 1)));
        assert_eq!(step_tab_slot([2, 3], false, 1, 1, Some(2), 1), Some((1, 0)));
        assert_eq!(step_tab_slot([2, 3], false, 1, 1, Some(0), -1), Some((1, 2)));
        assert_eq!(nth_tab_slot([2, 3], false, 1, 1), Some((1, 1)));
        assert_eq!(nth_tab_slot([2, 3], false, 1, 8), Some((1, 2))); // Ctrl+9 -> last tab
        assert_eq!(nth_tab_slot([2, 3], false, 1, 5), None);

        // Split mode: cycles continuously across left (0) and right (1) groups.
        assert_eq!(step_tab_slot([2, 2], true, 0, 0, Some(1), 1), Some((1, 0)));
        assert_eq!(step_tab_slot([2, 2], true, 0, 1, Some(1), 1), Some((0, 0)));
        assert_eq!(step_tab_slot([2, 2], true, 0, 0, Some(0), -1), Some((1, 1)));
        assert_eq!(nth_tab_slot([2, 2], true, 0, 2), Some((1, 0)));
        assert_eq!(nth_tab_slot([0, 0], true, 0, 0), None);
    }

    #[test]
    fn quick_dirs_prioritizes_current_recent_and_live_sessions_before_pinned() {
        let sessions = vec![
            SessionInfo {
                dir: "/root/old-proj".into(),
                updated: 100,
                ..Default::default()
            },
            SessionInfo {
                dir: "/root/srv/".into(),
                updated: 500,
                ..Default::default()
            },
        ];
        let recent = vec!["/root/parserx-work".to_string(), "/var/www".to_string()];
        let pinned = vec![
            "/money/qyzdar".to_string(),
            "/root/parserx-work/".to_string(),
            "/".to_string(),
        ];
        let chips = collect_quick_dirs(Some("/root/srv"), &recent, &sessions, &pinned);
        assert_eq!(
            chips,
            vec![
                "/root/srv",
                "/root/parserx-work",
                "/var/www",
                "/root/old-proj",
                "/money/qyzdar",
                "/",
                "~",
            ]
        );
    }

    #[test]
    fn vanished_tab_guard_protects_fresh_and_early_exit_tabs() {
        // Freshly created tab before server `/api/events` includes it must stay open.
        assert!(!should_close_vanished_tab(true, false, false, Duration::from_millis(400)));
        // Once seen in server list, vanishing means it genuinely closed remotely.
        assert!(should_close_vanished_tab(true, true, false, Duration::from_millis(400)));
        // After 12s grace without ever appearing, clean up.
        assert!(should_close_vanished_tab(true, false, false, Duration::from_secs(12)));
        // Early-exit startup error tab kept open for inspection must not auto-close.
        assert!(!should_close_vanished_tab(true, true, true, Duration::from_secs(30)));
        // Reconnecting from offline never drops tabs.
        assert!(!should_close_vanished_tab(false, true, false, Duration::from_secs(30)));
    }

    #[test]
    fn reusable_follow_slot_replaces_only_clean_follow_tab() {
        let tabs = [
            ("srv1", Some("/root/PLAN.md"), false),
            ("srv1", Some("/root/a.py"), false),
        ];
        assert_eq!(
            find_reusable_follow_slot(tabs, Some(("srv1", "/root/a.py"))),
            Some(1)
        );
        // Dirty tab edited by user must not be replaced.
        let dirty_tabs = [
            ("srv1", Some("/root/PLAN.md"), false),
            ("srv1", Some("/root/a.py"), true),
        ];
        assert_eq!(
            find_reusable_follow_slot(dirty_tabs, Some(("srv1", "/root/a.py"))),
            None
        );
        // Unrelated user tabs or missing follow slot return None.
        assert_eq!(find_reusable_follow_slot(tabs, None), None);
        assert_eq!(
            find_reusable_follow_slot(tabs, Some(("srv1", "/root/closed.py"))),
            None
        );
    }

    #[test]
    fn code_window_title_formats_active_filename_and_fallback() {
        assert_eq!(
            format_code_window_title(Some("lead_copilot.py")),
            "SRV — lead_copilot.py"
        );
        assert_eq!(format_code_window_title(Some("  ")), "SRV — File View");
        assert_eq!(format_code_window_title(None), "SRV — File View");
    }

    #[test]
    fn file_open_target_resolves_separate_window_and_inline_overrides() {
        // Default follows user preference and active detached CodeWindow.
        assert!(resolve_file_open_in_window(FileOpenTarget::Default, true, false, false));
        assert!(!resolve_file_open_in_window(FileOpenTarget::Default, false, false, false));
        assert!(resolve_file_open_in_window(FileOpenTarget::Default, false, true, false));
        assert!(resolve_file_open_in_window(FileOpenTarget::Default, false, false, true));
        // Explicit targets override preference and current window state.
        assert!(resolve_file_open_in_window(FileOpenTarget::SeparateWindow, false, false, false));
        assert!(!resolve_file_open_in_window(FileOpenTarget::InlineSplit, true, true, false));
    }

    #[test]
    fn validates_access_worker_id_regex_and_positive_quotas() {
        assert!(validate_worker_id("ab").is_ok());
        assert!(validate_worker_id("alex_dev-01").is_ok());
        assert!(validate_worker_id("a12345678901234567890").is_ok()); // 21 chars max
        assert!(validate_worker_id("").is_err());
        assert!(validate_worker_id("a").is_err()); // too short (< 2)
        assert!(validate_worker_id("a123456789012345678901").is_err()); // 22 chars (> 21)
        assert!(validate_worker_id("1worker").is_err()); // starts with digit
        assert!(validate_worker_id("Alex").is_err()); // uppercase
        assert!(validate_worker_id("alex.dev").is_err()); // dot not allowed
        assert!(validate_worker_id("alex dev").is_err()); // space not allowed

        assert_eq!(parse_positive_quota("4", "Max sessions").unwrap(), 4);
        assert_eq!(parse_positive_quota(" 4096 ", "Memory (MB)").unwrap(), 4096);
        assert!(parse_positive_quota("", "Max sessions").is_err());
        assert!(parse_positive_quota("abc", "Max sessions").is_err());
        assert!(parse_positive_quota("0", "Max sessions").is_err());
        assert!(parse_positive_quota("-5", "Memory (MB)").is_err());
        assert!(parse_positive_quota("12.5", "CPU (%)").is_err());
    }

    #[test]
    fn workbench_hotkeys_preserve_terminal_keys_and_map_safe_chords() {
        // Safe workbench chords
        assert_eq!(
            match_workbench_hotkey("p", None, true, false, true, false),
            Some(WorkbenchHotkey::TogglePalette)
        );
        assert_eq!(
            match_workbench_hotkey("f1", None, false, false, false, false),
            Some(WorkbenchHotkey::TogglePalette)
        );
        assert_eq!(
            match_workbench_hotkey("m", None, true, false, true, false),
            Some(WorkbenchHotkey::ToggleComposer)
        );
        assert_eq!(
            match_workbench_hotkey("b", None, true, false, true, false),
            Some(WorkbenchHotkey::ToggleSidebar)
        );
        assert_eq!(
            match_workbench_hotkey("\\", None, true, false, false, false),
            Some(WorkbenchHotkey::ToggleSplit)
        );
        assert_eq!(
            match_workbench_hotkey("d", None, true, false, true, false),
            Some(WorkbenchHotkey::ToggleSplit)
        );
        assert_eq!(
            match_workbench_hotkey("w", None, true, false, true, false),
            Some(WorkbenchHotkey::CloseTab)
        );
        assert_eq!(
            match_workbench_hotkey("n", None, true, false, true, false),
            Some(WorkbenchHotkey::NewSession)
        );
        assert_eq!(
            match_workbench_hotkey("o", None, true, false, true, false),
            Some(WorkbenchHotkey::ToggleCodeWindow)
        );
        assert_eq!(
            match_workbench_hotkey("?", None, true, false, true, false),
            Some(WorkbenchHotkey::ToggleShortcuts)
        );
        // Shifted UI zoom keys produce "_" and ")" on X11/macOS/Windows.
        assert_eq!(
            match_workbench_hotkey("_", Some("_"), true, false, true, false),
            Some(WorkbenchHotkey::ZoomOut { ui_only: true })
        );
        assert_eq!(
            match_workbench_hotkey("+", Some("+"), true, false, true, false),
            Some(WorkbenchHotkey::ZoomIn { ui_only: true })
        );
        assert_eq!(
            match_workbench_hotkey(")", Some(")"), true, false, true, false),
            Some(WorkbenchHotkey::ZoomReset { ui_only: true })
        );

        // Raw terminal control keys MUST NOT be hijacked in Main Window
        for key in ["k", "b", "d", "w", "n", "p", "m", "o", "c", "l", "r"] {
            assert_eq!(
                match_workbench_hotkey(key, None, true, false, false, false),
                None,
                "Ctrl+{key} must pass through to terminal"
            );
        }
    }

    #[test]
    fn modal_overlay_guard_blocks_all_overlays_including_popovers() {
        assert!(!should_block_background_hotkeys(
            false, false, false, false, false, false, false, false, false, false, false
        ));
        for i in 0..11 {
            let mut flags = [false; 11];
            flags[i] = true;
            assert!(should_block_background_hotkeys(
                flags[0], flags[1], flags[2], flags[3], flags[4], flags[5], flags[6], flags[7],
                flags[8], flags[9], flags[10]
            ));
        }
    }

    #[test]
    fn scopes_slash_commands_to_ai_coding_agents_and_formats_status_badges() {
        for agent in ["claude", "Claude", "codex", "opencode", "gemini", "agy"] {
            assert!(is_ai_coding_agent(agent));
        }
        for shell in ["shell", "bash", "zsh", "fish", ""] {
            assert!(!is_ai_coding_agent(shell));
        }

        let node = Server {
            host: "prod1".into(),
            url: "https://prod1.example.com".into(),
            token: "tok".into(),
            ..Default::default()
        };
        let ssh = Server {
            host: "bastion".into(),
            ..Default::default()
        };
        assert_eq!(
            status_bar_server_badge("", None, None),
            ("Connect".into(), "", ServerConnState::None)
        );
        assert_eq!(
            status_bar_server_badge("prod1", Some(&node), Some(true)),
            ("Node: prod1".into(), "Connected", ServerConnState::Connected)
        );
        assert_eq!(
            status_bar_server_badge("prod1", Some(&node), Some(false)),
            ("Node: prod1".into(), "Offline", ServerConnState::Offline)
        );
        assert_eq!(
            status_bar_server_badge("prod1", Some(&node), None),
            ("Node: prod1".into(), "Connecting", ServerConnState::Connecting)
        );
        assert_eq!(
            status_bar_server_badge("bastion", Some(&ssh), None),
            ("SSH: bastion".into(), "SSH Ready", ServerConnState::SshReady)
        );
    }
}
