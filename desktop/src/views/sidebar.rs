use gpui::{
    div, prelude::*, px, rgb, rgba, Animation, AnyElement, Entity, ExternalPaths, MouseButton,
    Pixels, Point, SharedString, Stateful, Window,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

use crate::client::SessionInfo;
use crate::config::Server;
use crate::icons;
use crate::notifications::{format_idle_age, SessionLiveStatus};
use crate::theme;
use crate::views::drag::{DragExplorerSection, DragFile, DragGhost, DragSession};
use crate::views::file_tree::{self, FileTreeState, VisibleTreeRow};
use crate::views::text_input::TextInput;
use crate::views::tooltip;
use crate::views::ui;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarSection {
    Servers,
    Personal,
    Team,
    Files,
}

impl SidebarSection {
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "servers" => Some(Self::Servers),
            "sessions" => Some(Self::Personal),
            "files" => Some(Self::Files),
            _ => None,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Servers => "servers",
            Self::Personal => "sessions",
            Self::Team => "team",
            Self::Files => "files",
        }
    }
}

#[derive(Debug, Clone)]
pub enum SidebarAction {
    SelectServer(String),
    OpenOnboard,
    OpenSession(String),
    SelectSession {
        id: String,
        toggle: bool,
        range: bool,
    },
    ClearSelectedSessions,
    KillSelectedSessions,
    CloseSelectedTabs,
    RenameSession(String, String),
    CloseSession(String),
    CloseSessionImmediate(String),
    ArmSidebarSweep {
        id: String,
        y: f32,
    },
    SweepKillSession {
        id: String,
        y: f32,
        middle: bool,
    },
    EndSidebarSweep,
    ToggleGroupByPrefix,
    ToggleSharedFilter,
    TogglePrefixFolder(String),
    KillPrefixGroup(Vec<String>),
    ClosePrefixGroupTabs(Vec<String>),
    OpenSessionShare(SessionInfo, Point<Pixels>),
    NewSession,
    ToggleSection(SidebarSection),
    ReorderSection {
        from: SidebarSection,
        to: SidebarSection,
    },
    ReorderSession {
        from_id: String,
        to_id: Option<String>,
    },
    SessionDragStarted,
    // VS Code File Explorer actions
    ToggleTreeDir(String),
    SetTreeRoot(String),
    StartPathEdit,
    SubmitPathEdit,
    CancelPathEdit,
    PromptNewFile(String),
    PromptNewFolder(String),
    RefreshTree,
    ToggleTreeHidden,
    OpenFile(String, bool),
    OpenFileInWindow(String),
    DeleteFile(String, bool),
    InsertPath(String),
    DropFiles(Vec<PathBuf>, String),
    // Right-click (context menu) triggers
    ContextServer(String, Point<Pixels>),
    ContextSession(SessionInfo, Point<Pixels>),
    ContextTreeRow(VisibleTreeRow, Point<Pixels>),
    ContextTreeEmpty(Point<Pixels>),
    // Smooth GPU hover crossfade tracking
    HoverServer(String, bool),
    HoverSession(String, bool),
    HoverFile(String, bool),
}

pub struct SidebarProps<'a> {
    pub servers: &'a [Server],
    pub active_server: &'a str,
    pub online_map: &'a HashMap<String, bool>,
    pub sessions_by_server: &'a HashMap<String, Vec<SessionInfo>>,
    pub session_order: Option<&'a [String]>,
    pub active_session_id: Option<&'a str>,
    pub split_session_ids: &'a [String],
    pub split_file_paths: &'a [String],
    pub active_latency_ms: Option<u32>,
    pub servers_expanded: bool,
    pub personal_expanded: bool,
    pub team_expanded: bool,
    pub show_files: bool,
    pub files_expanded: bool,
    pub file_tree: &'a FileTreeState,
    pub path_editing: bool,
    pub path_input: &'a Entity<TextInput>,
    #[allow(dead_code)]
    pub width_px: f32,
    #[allow(dead_code)]
    pub docked_right: bool,
    pub section_order: &'a [String],
    pub server_hover: &'a theme::HoverCrossfade<String>,
    pub session_hover: &'a theme::HoverCrossfade<String>,
    pub file_hover: &'a theme::HoverCrossfade<String>,
    pub server_accents: &'a HashMap<String, String>,
    pub session_statuses: &'a HashMap<String, SessionLiveStatus>,
    pub pending_kill_ids: &'a HashSet<String>,
    pub armed_kill_id: Option<&'a str>,
    pub selected_sessions: &'a BTreeSet<String>,
    pub group_by_prefix: bool,
    pub shared_only_filter: bool,
    pub collapsed_prefix_groups: &'a HashSet<String>,
}

/// Extract a shared grouping prefix from a session display title (e.g. `rr_mem` -> `"rr_"`,
/// `api-auth` -> `"api-"`, `feat/login` -> `"feat/"`). Requires a 2..=16 ASCII alphanumeric
/// prefix before the first `_`, `-`, `/`, `:`, or `.` separator and a non-empty suffix.
pub fn session_prefix_key(title: &str) -> Option<String> {
    let t = title.trim();
    let (sep_idx, sep_ch) = t
        .char_indices()
        .find(|&(_, ch)| matches!(ch, '_' | '-' | '/' | ':' | '.'))?;
    let prefix = &t[..sep_idx];
    let suffix = &t[sep_idx + sep_ch.len_utf8()..];
    if !(2..=16).contains(&prefix.len())
        || suffix.trim().is_empty()
        || !prefix.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return None;
    }
    Some(format!("{}{}", prefix.to_ascii_lowercase(), sep_ch))
}

#[derive(Debug)]
pub enum SessionListEntry<'a> {
    Single(&'a SessionInfo),
    TreeBranch {
        parent: &'a SessionInfo,
        children: Vec<(&'a SessionInfo, usize)>,
    },
    PrefixGroup {
        key: String,
        label: String,
        sessions: Vec<&'a SessionInfo>,
    },
}

/// Group personal sessions into live parent→child trees first (nesting spawned children directly
/// under their active parent), then group remaining top-level sessions sharing a prefix (e.g.
/// `rr_mem`, `rr_view` -> `rr_* (2)`) whenever `enable_groups` is true.
pub fn group_personal_sessions<'a>(
    sessions: &'a [SessionInfo],
    enable_groups: bool,
) -> Vec<SessionListEntry<'a>> {
    if sessions.is_empty() {
        return Vec::new();
    }

    let id_set: HashSet<&str> = sessions.iter().map(|s| s.id.as_str()).collect();
    let mut children_by_parent: HashMap<&str, Vec<&'a SessionInfo>> = HashMap::new();
    let mut is_child: HashSet<&str> = HashSet::new();
    for s in sessions {
        let p = s.parent_session.trim();
        if !p.is_empty() && p != s.id && id_set.contains(p) {
            children_by_parent.entry(p).or_default().push(s);
            is_child.insert(s.id.as_str());
        }
    }

    fn collect_descendants<'a>(
        pid: &str,
        depth: usize,
        map: &HashMap<&str, Vec<&'a SessionInfo>>,
        visited: &mut HashSet<String>,
        out: &mut Vec<(&'a SessionInfo, usize)>,
    ) {
        if depth > 2 {
            return;
        }
        if let Some(kids) = map.get(pid) {
            for &k in kids {
                if visited.insert(k.id.clone()) {
                    out.push((k, depth));
                    collect_descendants(&k.id, depth + 1, map, visited, out);
                }
            }
        }
    }

    // Collect top-level sessions (roots with no live parent in this list)
    let roots: Vec<&'a SessionInfo> = sessions
        .iter()
        .filter(|s| !is_child.contains(s.id.as_str()))
        .collect();

    let mut counts: HashMap<String, usize> = HashMap::new();
    let root_keys: Vec<Option<String>> = roots
        .iter()
        .map(|s| {
            // Parents with active children render as TreeBranch rather than collapsing into a prefix folder
            if children_by_parent.contains_key(s.id.as_str()) {
                return None;
            }
            let k = if enable_groups {
                session_prefix_key(&s.display_title())
            } else {
                None
            };
            if let Some(ref key) = k {
                *counts.entry(key.clone()).or_insert(0) += 1;
            }
            k
        })
        .collect();

    let mut emitted_prefix: HashSet<String> = HashSet::new();
    let mut visited: HashSet<String> = HashSet::new();
    let mut out = Vec::with_capacity(roots.len());

    for (idx, &s) in roots.iter().enumerate() {
        if children_by_parent.contains_key(s.id.as_str()) {
            visited.insert(s.id.clone());
            let mut kids = Vec::new();
            collect_descendants(&s.id, 1, &children_by_parent, &mut visited, &mut kids);
            out.push(SessionListEntry::TreeBranch {
                parent: s,
                children: kids,
            });
            continue;
        }
        if enable_groups {
            if let Some(ref key) = root_keys[idx] {
                if counts.get(key).copied().unwrap_or(0) >= 2 {
                    if emitted_prefix.insert(key.clone()) {
                        let members: Vec<&SessionInfo> = roots
                            .iter()
                            .enumerate()
                            .filter_map(|(j, &m)| {
                                (root_keys[j].as_deref() == Some(key.as_str())).then_some(m)
                            })
                            .collect();
                        out.push(SessionListEntry::PrefixGroup {
                            label: format!("{key}*"),
                            key: key.clone(),
                            sessions: members,
                        });
                    }
                    continue;
                }
            }
        }
        out.push(SessionListEntry::Single(s));
    }
    out
}

/// Visible top-to-bottom order of personal session IDs (respecting parent→child trees, prefix
/// grouping & collapsed folders) so `Shift+Click` range selection always matches screen order.
pub fn visible_personal_session_ids(
    sessions: &[SessionInfo],
    enable_groups: bool,
    collapsed_groups: &HashSet<String>,
) -> Vec<String> {
    let mut ids = Vec::with_capacity(sessions.len());
    for entry in group_personal_sessions(sessions, enable_groups) {
        match entry {
            SessionListEntry::Single(s) => ids.push(s.id.clone()),
            SessionListEntry::TreeBranch { parent, children } => {
                ids.push(parent.id.clone());
                for (c, _) in children {
                    ids.push(c.id.clone());
                }
            }
            SessionListEntry::PrefixGroup { key, sessions, .. } => {
                if !collapsed_groups.contains(&key) {
                    for s in sessions {
                        ids.push(s.id.clone());
                    }
                }
            }
        }
    }
    ids
}

/// If `session_id` belongs to a prefix group of >= 2 sessions, return `(label, session_ids)`.
pub fn sessions_in_prefix_group(
    sessions: &[SessionInfo],
    session_id: &str,
) -> Option<(String, Vec<String>)> {
    let target = sessions.iter().find(|s| s.id == session_id)?;
    let key = session_prefix_key(&target.display_title())?;
    let ids: Vec<String> = sessions
        .iter()
        .filter(|s| session_prefix_key(&s.display_title()).as_deref() == Some(key.as_str()))
        .map(|s| s.id.clone())
        .collect();
    if ids.len() >= 2 {
        Some((format!("{key}*"), ids))
    } else {
        None
    }
}

/// All prefix groups (`>= 2` sessions) in first-appearance order for Command Palette & sweeps.
pub fn all_prefix_groups(sessions: &[SessionInfo]) -> Vec<(String, Vec<String>)> {
    group_personal_sessions(sessions, true)
        .into_iter()
        .filter_map(|entry| match entry {
            SessionListEntry::PrefixGroup {
                label, sessions, ..
            } => Some((label, sessions.into_iter().map(|s| s.id.clone()).collect())),
            SessionListEntry::Single(_) | SessionListEntry::TreeBranch { .. } => None,
        })
        .collect()
}

pub fn sort_sessions_by_order(list: &mut [SessionInfo], order: &[String]) {
    if order.is_empty() || list.len() < 2 {
        return;
    }
    list.sort_by_key(|s| {
        order
            .iter()
            .position(|id| id == &s.id)
            .unwrap_or(usize::MAX)
    });
}

#[allow(dead_code)]
pub fn render_srv_mark(size_px: f32, color: gpui::Rgba) -> impl IntoElement {
    icons::icon(icons::SRV_MARK, size_px, color)
}

/// Framed two-tone Apple Tahoe SRV emblem (satin chevron + glowing accent block cursor).
/// Automatically harmonizes with whichever desktop theme is active.
pub fn render_srv_brand_badge(size_px: f32) -> impl IntoElement {
    let radius = (size_px * 0.24).clamp(5.0, 18.0);
    let inner = size_px * 0.68;
    div()
        .relative()
        .w(theme::s(size_px))
        .h(theme::s(size_px))
        .rounded(theme::s(radius))
        .bg(theme::bg_surface())
        .border_1()
        .border_color(theme::glass_rim())
        .shadow_sm()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .relative()
                .w(theme::s(inner))
                .h(theme::s(inner))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icons::icon(icons::SRV_MARK_UPPER, inner, theme::accent_link())),
                )
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icons::icon(icons::SRV_MARK_LOWER, inner, theme::ink_bright())),
                ),
        )
}

pub fn render_sidebar(
    props: SidebarProps<'_>,
    on_action: impl Fn(SidebarAction, &mut Window, &mut gpui::App) + 'static + Clone,
) -> AnyElement {
    let active_sessions = props
        .sessions_by_server
        .get(props.active_server)
        .cloned()
        .unwrap_or_default();

    let mut personal: Vec<SessionInfo> = active_sessions
        .iter()
        .filter(|s| s.worker.is_empty() && !props.pending_kill_ids.contains(&s.id))
        .cloned()
        .collect();
    if let Some(order) = props.session_order {
        sort_sessions_by_order(&mut personal, order);
    }

    let mut team_groups: BTreeMap<String, Vec<SessionInfo>> = BTreeMap::new();
    for s in active_sessions
        .iter()
        .filter(|s| !s.worker.is_empty() && !props.pending_kill_ids.contains(&s.id))
    {
        team_groups
            .entry(s.worker.clone())
            .or_default()
            .push(s.clone());
    }
    if let Some(order) = props.session_order {
        for list in team_groups.values_mut() {
            sort_sessions_by_order(list, order);
        }
    }
    let team_total: usize = team_groups.values().map(|v| v.len()).sum();

    let tree = props.file_tree;
    let visible_tree = tree.visible_rows_arc();
    let root_name = tree.root_display_name();
    let root_path = if tree.root_path.is_empty() {
        "~".to_string()
    } else {
        tree.root_path.clone()
    };
    let parent_path = if tree.parent_path.is_empty() {
        "/".to_string()
    } else {
        tree.parent_path.clone()
    };
    let crumbs = tree.root_crumbs();
    let tree_anim_id = SharedString::from(format!("tree-anim-{}", tree.anim_seq));

    let active_server_offline = props
        .servers
        .iter()
        .find(|s| s.host == props.active_server)
        .is_some_and(|s| s.is_node() && !props.online_map.get(&s.host).copied().unwrap_or(false));

    // Build ordered draggable Explorer sections according to persisted `section_order`.
    let mut rendered_sections: Vec<AnyElement> = Vec::new();
    for (order_idx, key) in props.section_order.iter().enumerate() {
        let Some(sec) = SidebarSection::from_key(key) else {
            continue;
        };
        let top_border = order_idx > 0;
        match sec {
            SidebarSection::Servers => {
                let act_tog = on_action.clone();
                let act_add_s = on_action.clone();
                let act_reord = on_action.clone();
                let block = div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(section_header(
                        SidebarSection::Servers,
                        "Servers".into(),
                        Some(props.servers.len()),
                        props.servers_expanded,
                        top_border,
                        move |w, cx| {
                            act_tog(SidebarAction::ToggleSection(SidebarSection::Servers), w, cx)
                        },
                        move |from, w, cx| {
                            act_reord(
                                SidebarAction::ReorderSection {
                                    from,
                                    to: SidebarSection::Servers,
                                },
                                w,
                                cx,
                            )
                        },
                        vec![sidebar_mini_btn(
                            "sb-add-server",
                            "Add Server",
                            None,
                            icons::ADD,
                            false,
                            move |w, cx| {
                                act_add_s(SidebarAction::OpenOnboard, w, cx);
                            },
                        )
                        .into_any_element()],
                    ))
                    .when(props.servers_expanded, |col| {
                        col.child(
                            div()
                                .w_full()
                                .min_w_0()
                                .py(theme::s(3.0))
                                .flex()
                                .flex_col()
                                .gap(theme::s(1.0))
                                .children(props.servers.iter().enumerate().map(|(idx, srv)| {
                                    let is_active = srv.host == props.active_server;
                                    let is_node = srv.is_node();
                                    let online = props
                                        .online_map
                                        .get(&srv.host)
                                        .copied()
                                        .unwrap_or(false);
                                    let count = props
                                        .sessions_by_server
                                        .get(&srv.host)
                                        .map(|v| v.iter().filter(|s| !s.exited).count())
                                        .unwrap_or(0);
                                    let is_offline = is_node && !online;
                                    let status_text = if !is_node {
                                        "SSH"
                                    } else if is_offline {
                                        "Offline"
                                    } else {
                                        "Live"
                                    };
                                    let status_tip = if !is_node {
                                        format!("{} (SSH) — right-click for menu", srv.host)
                                    } else if is_offline {
                                        format!("{} (Offline) — right-click for menu", srv.host)
                                    } else if is_active {
                                        match props.active_latency_ms {
                                            Some(ms) => format!(
                                                "{} (Live · {ms}ms · {count} active) — right-click for menu",
                                                srv.host
                                            ),
                                            None => format!(
                                                "{} (Live · {count} active) — right-click for menu",
                                                srv.host
                                            ),
                                        }
                                    } else {
                                        format!(
                                            "{} (Live · {count} active) — right-click for menu",
                                            srv.host
                                        )
                                    };
                                    let dot_color = if !is_node {
                                        theme::accent_link()
                                    } else if is_offline {
                                        theme::danger()
                                    } else {
                                        theme::ready()
                                    };
                                    let server_accent_hex = props
                                        .server_accents
                                        .get(&srv.host)
                                        .and_then(|s| theme::parse_accent_color(s))
                                        .or_else(|| theme::parse_accent_color(&srv.color));
                                    let host = srv.host.clone();
                                    let host_ctx = srv.host.clone();
                                    let host_hov = srv.host.clone();
                                    let act = on_action.clone();
                                    let act_ctx = on_action.clone();
                                    let act_hov = on_action.clone();
                                    let srv_hov_bg = if is_active {
                                        None
                                    } else {
                                        theme::hover_backdrop(
                                            &format!("srv-hov-{idx}"),
                                            props.server_hover.entering(&srv.host),
                                            props.server_hover.leaving(&srv.host),
                                            theme::bg_elevated(),
                                            theme::s(6.0),
                                        )
                                    };

                                    div()
                                        .id(SharedString::from(format!("srv-row-{idx}")))
                                        .relative()
                                        .h(theme::s(27.0))
                                        .mx(theme::s(6.0))
                                        .px(theme::s(8.0))
                                        .rounded(theme::s(6.0))
                                        .overflow_hidden()
                                        .bg(if is_active {
                                            theme::bg_list_active()
                                        } else {
                                            theme::bg_rail()
                                        })
                                        .on_hover(move |&entered, w, cx| {
                                            act_hov(
                                                SidebarAction::HoverServer(
                                                    host_hov.clone(),
                                                    entered,
                                                ),
                                                w,
                                                cx,
                                            );
                                        })
                                        .active(|s| s.opacity(0.78))
                                        .tooltip(tooltip::tip(status_tip, None))
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(theme::s(6.0))
                                        .when_some(srv_hov_bg, |el, b| el.child(b))
                                        .when_some(server_accent_hex, |el, hex| {
                                            el.child(ui::left_accent_pill(rgb(hex), theme::s(5.0)))
                                        })
                                        .on_click(move |_, w, cx| {
                                            cx.stop_propagation();
                                            act(SidebarAction::SelectServer(host.clone()), w, cx);
                                        })
                                        .on_mouse_down(MouseButton::Right, move |ev, w, cx| {
                                            cx.stop_propagation();
                                            act_ctx(
                                                SidebarAction::ContextServer(
                                                    host_ctx.clone(),
                                                    ev.position,
                                                ),
                                                w,
                                                cx,
                                            );
                                        })
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(theme::s(7.0))
                                                .min_w_0()
                                                .overflow_hidden()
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
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_size(theme::st(12.5))
                                                        .font_weight(if is_active {
                                                            gpui::FontWeight::MEDIUM
                                                        } else {
                                                            gpui::FontWeight::NORMAL
                                                        })
                                                        .text_color(if is_active {
                                                            theme::ink_bright()
                                                        } else if is_offline {
                                                            theme::ink_secondary()
                                                        } else {
                                                            theme::ink_primary()
                                                        })
                                                        .child(SharedString::from(
                                                            srv.host.clone(),
                                                        )),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .whitespace_nowrap()
                                                .text_size(theme::st(11.0))
                                                .text_color(theme::ink_muted())
                                                .child(status_text),
                                        )
                                })),
                        )
                    });
                rendered_sections.push(block.into_any_element());
            }
            SidebarSection::Personal => {
                let act_tog = on_action.clone();
                let act_add_s = on_action.clone();
                let act_reord = on_action.clone();
                let act_team_tog = on_action.clone();
                let act_team_reord = on_action.clone();
                let shared_count = personal
                    .iter()
                    .filter(|s| !s.shared_with.is_empty())
                    .count();
                let filter_shared = props.shared_only_filter && shared_count > 0;
                let displayed_personal: Vec<SessionInfo> = if filter_shared {
                    personal
                        .iter()
                        .filter(|s| !s.shared_with.is_empty())
                        .cloned()
                        .collect()
                } else {
                    personal.clone()
                };
                let has_prefix_groups = !all_prefix_groups(&displayed_personal).is_empty();
                let personal_entries =
                    group_personal_sessions(&displayed_personal, props.group_by_prefix);
                let selected_visible_count = displayed_personal
                    .iter()
                    .filter(|s| props.selected_sessions.contains(&s.id))
                    .count();
                let mut sess_hdr_actions: Vec<AnyElement> = Vec::new();
                if shared_count > 0 {
                    let act_sh_flt = on_action.clone();
                    let tip_text = if filter_shared {
                        format!("Showing {shared_count} shared — click to show all sessions")
                    } else {
                        format!("Filter {shared_count} shared session(s)")
                    };
                    sess_hdr_actions.push(
                        div()
                            .id("sb-filter-shared")
                            .h(theme::s(18.0))
                            .px(theme::s(5.0))
                            .rounded(theme::s(4.5))
                            .bg(if filter_shared {
                                theme::accent_tint()
                            } else {
                                theme::bg_elevated()
                            })
                            .border_1()
                            .border_color(if filter_shared {
                                theme::accent()
                            } else {
                                theme::border_subtle()
                            })
                            .hover(|s| s.border_color(theme::accent_link()))
                            .active(|s| s.opacity(0.76))
                            .tooltip(tooltip::tip(tip_text, None))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(theme::s(3.0))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(move |_, w, cx| {
                                cx.stop_propagation();
                                act_sh_flt(SidebarAction::ToggleSharedFilter, w, cx);
                            })
                            .child(icons::icon(
                                icons::PERSON,
                                10.5,
                                if filter_shared {
                                    theme::accent_link()
                                } else {
                                    theme::ink_secondary()
                                },
                            ))
                            .child(
                                div()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(9.5))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(if filter_shared {
                                        theme::accent_link()
                                    } else {
                                        theme::ink_secondary()
                                    })
                                    .child(SharedString::from(shared_count.to_string())),
                            )
                            .into_any_element(),
                    );
                }
                if has_prefix_groups {
                    let act_grp_tog = on_action.clone();
                    sess_hdr_actions.push(
                        sidebar_mini_btn(
                            "sb-toggle-prefix-grp",
                            if props.group_by_prefix {
                                "Flat Session List"
                            } else {
                                "Group by Prefix (rr_*)"
                            },
                            None,
                            if props.group_by_prefix {
                                icons::FOLDER_OPENED
                            } else {
                                icons::FOLDER
                            },
                            props.group_by_prefix,
                            move |w, cx| {
                                act_grp_tog(SidebarAction::ToggleGroupByPrefix, w, cx);
                            },
                        )
                        .into_any_element(),
                    );
                }
                if !active_server_offline {
                    sess_hdr_actions.push(
                        sidebar_mini_btn(
                            "sb-new-sess",
                            "New Session",
                            Some("Ctrl+Shift+N"),
                            icons::ADD,
                            false,
                            move |w, cx| {
                                act_add_s(SidebarAction::NewSession, w, cx);
                            },
                        )
                        .into_any_element(),
                    );
                }
                let block = div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(section_header(
                        SidebarSection::Personal,
                        "Sessions".into(),
                        Some(personal.len()),
                        props.personal_expanded,
                        top_border,
                        move |w, cx| {
                            act_tog(SidebarAction::ToggleSection(SidebarSection::Personal), w, cx)
                        },
                        move |from, w, cx| {
                            act_reord(
                                SidebarAction::ReorderSection {
                                    from,
                                    to: SidebarSection::Personal,
                                },
                                w,
                                cx,
                            )
                        },
                        sess_hdr_actions,
                    ))
                    .when(props.personal_expanded, |col| {
                        col.child(
                            div()
                                .w_full()
                                .min_w_0()
                                .py(theme::s(3.0))
                                .flex()
                                .flex_col()
                                .gap(theme::s(1.0))
                                .when(personal.is_empty(), |el| {
                                    el.child(
                                        div()
                                            .pl(theme::s(20.0))
                                            .py(theme::s(5.0))
                                            .text_size(theme::st(11.5))
                                            .text_color(theme::ink_muted())
                                            .child(if active_server_offline {
                                                "Server offline"
                                            } else {
                                                "No active sessions"
                                            }),
                                    )
                                })
                                .children(personal_entries.into_iter().map(|entry| match entry {
                                    SessionListEntry::Single(s) => {
                                        let is_act =
                                            props.active_session_id == Some(s.id.as_str());
                                        let is_split = !is_act
                                            && props.split_session_ids.iter().any(|id| id == &s.id);
                                        let is_sel = props.selected_sessions.contains(&s.id);
                                        let is_armed =
                                            props.armed_kill_id == Some(s.id.as_str());
                                        let live_status = props
                                            .session_statuses
                                            .get(&s.id)
                                            .copied()
                                            .unwrap_or_else(|| fallback_session_status(s));
                                        render_session_row(
                                            props.active_server,
                                            s,
                                            is_act,
                                            is_split,
                                            is_sel,
                                            is_armed,
                                            8.0,
                                            props.session_hover,
                                            live_status,
                                            on_action.clone(),
                                        )
                                        .into_any_element()
                                    }
                                    SessionListEntry::TreeBranch { parent, children } => {
                                        let p_act =
                                            props.active_session_id == Some(parent.id.as_str());
                                        let p_split = !p_act
                                            && props
                                                .split_session_ids
                                                .iter()
                                                .any(|id| id == &parent.id);
                                        let p_sel = props.selected_sessions.contains(&parent.id);
                                        let p_armed =
                                            props.armed_kill_id == Some(parent.id.as_str());
                                        let p_status = props
                                            .session_statuses
                                            .get(&parent.id)
                                            .copied()
                                            .unwrap_or_else(|| fallback_session_status(parent));
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap(theme::s(1.0))
                                            .child(render_session_row(
                                                props.active_server,
                                                parent,
                                                p_act,
                                                p_split,
                                                p_sel,
                                                p_armed,
                                                8.0,
                                                props.session_hover,
                                                p_status,
                                                on_action.clone(),
                                            ))
                                            .children(children.into_iter().map(|(c, depth)| {
                                                let c_act = props.active_session_id
                                                    == Some(c.id.as_str());
                                                let c_split = !c_act
                                                    && props
                                                        .split_session_ids
                                                        .iter()
                                                        .any(|id| id == &c.id);
                                                let c_sel = props.selected_sessions.contains(&c.id);
                                                let c_armed =
                                                    props.armed_kill_id == Some(c.id.as_str());
                                                let c_status = props
                                                    .session_statuses
                                                    .get(&c.id)
                                                    .copied()
                                                    .unwrap_or_else(|| fallback_session_status(c));
                                                let indent = 8.0 + (depth.min(2) as f32) * 14.0;
                                                render_session_row(
                                                    props.active_server,
                                                    c,
                                                    c_act,
                                                    c_split,
                                                    c_sel,
                                                    c_armed,
                                                    indent,
                                                    props.session_hover,
                                                    c_status,
                                                    on_action.clone(),
                                                )
                                            }))
                                            .into_any_element()
                                    }
                                    SessionListEntry::PrefixGroup {
                                        key,
                                        label,
                                        sessions,
                                    } => {
                                        let collapsed =
                                            props.collapsed_prefix_groups.contains(&key);
                                        let count = sessions.len();
                                        let any_active = sessions.iter().any(|s| {
                                            props.active_session_id == Some(s.id.as_str())
                                                || props
                                                    .split_session_ids
                                                    .iter()
                                                    .any(|id| id == &s.id)
                                        });
                                        let mut working_cnt = 0usize;
                                        let mut waiting_cnt = 0usize;
                                        let mut stalled_cnt = 0usize;
                                        let mut idle_cnt = 0usize;
                                        for s in &sessions {
                                            match props
                                                .session_statuses
                                                .get(&s.id)
                                                .copied()
                                                .unwrap_or_else(|| fallback_session_status(s))
                                            {
                                                SessionLiveStatus::Working => working_cnt += 1,
                                                SessionLiveStatus::Waiting => waiting_cnt += 1,
                                                SessionLiveStatus::Stalled => stalled_cnt += 1,
                                                SessionLiveStatus::Idle { .. } => idle_cnt += 1,
                                                SessionLiveStatus::Exited => {}
                                            }
                                        }
                                        let group_dot = if waiting_cnt > 0 {
                                            theme::waiting()
                                        } else if stalled_cnt > 0 {
                                            theme::danger()
                                        } else if working_cnt > 0 {
                                            theme::ready()
                                        } else {
                                            theme::ink_muted()
                                        };
                                        let count_label = if working_cnt > 0 {
                                            format!("{working_cnt}/{count}")
                                        } else {
                                            count.to_string()
                                        };
                                        let group_tip = format!(
                                            "{working_cnt} running · {waiting_cnt} waiting · {stalled_cnt} err · {idle_cnt} idle"
                                        );
                                        let group_ids: Vec<String> =
                                            sessions.iter().map(|s| s.id.clone()).collect();
                                        let ids_tabs = group_ids.clone();
                                        let ids_kill = group_ids;
                                        let key_tog = key.clone();
                                        let lbl_tip_tabs = format!("Close Open Tabs in {label}");
                                        let lbl_tip_kill =
                                            format!("Terminate all {label} ({count}) · 5s Undo");
                                        let act_fold = on_action.clone();
                                        let act_gtabs = on_action.clone();
                                        let act_gkill = on_action.clone();

                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap(theme::s(1.0))
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "spgrp-{key}"
                                                    )))
                                                    .mx(theme::s(6.0))
                                                    .pl(theme::s(6.0))
                                                    .pr(theme::s(4.0))
                                                    .h(theme::s(26.0))
                                                    .rounded(theme::s(6.0))
                                                    .bg(if any_active && collapsed {
                                                        theme::bg_elevated()
                                                    } else {
                                                        theme::bg_rail()
                                                    })
                                                    .hover(|el| el.bg(theme::bg_elevated()))
                                                    .active(|el| el.opacity(0.8))
                                                    .tooltip(tooltip::tip(group_tip, None))
                                                    .cursor_pointer()
                                                    .flex()
                                                    .items_center()
                                                    .gap(theme::s(5.0))
                                                    .on_click(move |_, w, cx| {
                                                        cx.stop_propagation();
                                                        act_fold(
                                                            SidebarAction::TogglePrefixFolder(
                                                                key_tog.clone(),
                                                            ),
                                                            w,
                                                            cx,
                                                        );
                                                    })
                                                    .child(icons::icon(
                                                        if collapsed {
                                                            icons::CHEVRON_RIGHT
                                                        } else {
                                                            icons::CHEVRON_DOWN
                                                        },
                                                        11.0,
                                                        theme::ink_muted(),
                                                    ))
                                                    .child(icons::icon(
                                                        if collapsed {
                                                            icons::FOLDER
                                                        } else {
                                                            icons::FOLDER_OPENED
                                                        },
                                                        12.5,
                                                        if any_active {
                                                            theme::accent_link()
                                                        } else {
                                                            theme::ink_secondary()
                                                        },
                                                    ))
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .truncate()
                                                            .font_family(theme::mono_font_family())
                                                            .text_size(theme::st(11.5))
                                                            .font_weight(gpui::FontWeight::MEDIUM)
                                                            .text_color(if any_active {
                                                                theme::ink_bright()
                                                            } else {
                                                                theme::ink_primary()
                                                            })
                                                            .child(SharedString::from(
                                                                label.clone(),
                                                            )),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_shrink_0()
                                                            .w(theme::s(5.5))
                                                            .h(theme::s(5.5))
                                                            .rounded_full()
                                                            .bg(group_dot),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_shrink_0()
                                                            .px(theme::s(4.5))
                                                            .py(px(1.0))
                                                            .rounded(theme::s(4.0))
                                                            .bg(if working_cnt > 0 {
                                                                gpui::Rgba {
                                                                    a: 0.14,
                                                                    ..theme::ready()
                                                                }
                                                            } else {
                                                                theme::bg_surface()
                                                            })
                                                            .font_family(theme::mono_font_family())
                                                            .text_size(theme::st(9.5))
                                                            .text_color(if working_cnt > 0 {
                                                                theme::ready()
                                                            } else {
                                                                theme::ink_secondary()
                                                            })
                                                            .child(SharedString::from(
                                                                count_label,
                                                            )),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_shrink_0()
                                                            .flex()
                                                            .items_center()
                                                            .gap(theme::s(1.0))
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                |_, _, cx| cx.stop_propagation(),
                                                            )
                                                            .child(
                                                                div()
                                                                    .id(SharedString::from(
                                                                        format!("spgrp-tabs-{key}"),
                                                                    ))
                                                                    .w(theme::s(20.0))
                                                                    .h(theme::s(20.0))
                                                                    .rounded(theme::s(4.0))
                                                                    .flex()
                                                                    .items_center()
                                                                    .justify_center()
                                                                    .hover(|el| {
                                                                        el.bg(theme::bg_input())
                                                                    })
                                                                    .active(|el| el.opacity(0.75))
                                                                    .tooltip(tooltip::tip(
                                                                        lbl_tip_tabs,
                                                                        None,
                                                                    ))
                                                                    .cursor_pointer()
                                                                    .on_click(move |_, w, cx| {
                                                                        cx.stop_propagation();
                                                                        act_gtabs(
                                                                            SidebarAction::ClosePrefixGroupTabs(
                                                                                ids_tabs.clone(),
                                                                            ),
                                                                            w,
                                                                            cx,
                                                                        );
                                                                    })
                                                                    .child(icons::icon(
                                                                        icons::CLOSE,
                                                                        11.0,
                                                                        theme::ink_secondary(),
                                                                    )),
                                                            )
                                                            .child(
                                                                div()
                                                                    .id(SharedString::from(
                                                                        format!("spgrp-kill-{key}"),
                                                                    ))
                                                                    .w(theme::s(20.0))
                                                                    .h(theme::s(20.0))
                                                                    .rounded(theme::s(4.0))
                                                                    .flex()
                                                                    .items_center()
                                                                    .justify_center()
                                                                    .hover(|el| {
                                                                        el.bg(theme::danger_tint())
                                                                    })
                                                                    .active(|el| el.opacity(0.75))
                                                                    .tooltip(tooltip::tip(
                                                                        lbl_tip_kill,
                                                                        None,
                                                                    ))
                                                                    .cursor_pointer()
                                                                    .on_click(move |_, w, cx| {
                                                                        cx.stop_propagation();
                                                                        act_gkill(
                                                                            SidebarAction::KillPrefixGroup(
                                                                                ids_kill.clone(),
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
                                                            ),
                                                    ),
                                            )
                                            .when(!collapsed, |grp| {
                                                grp.children(sessions.into_iter().map(|s| {
                                                    let is_act = props.active_session_id
                                                        == Some(s.id.as_str());
                                                    let is_split = !is_act
                                                        && props
                                                            .split_session_ids
                                                            .iter()
                                                            .any(|id| id == &s.id);
                                                    let is_sel =
                                                        props.selected_sessions.contains(&s.id);
                                                    let is_armed = props.armed_kill_id
                                                        == Some(s.id.as_str());
                                                    let live_status = props
                                                        .session_statuses
                                                        .get(&s.id)
                                                        .copied()
                                                        .unwrap_or_else(|| {
                                                            fallback_session_status(s)
                                                        });
                                                    render_session_row(
                                                        props.active_server,
                                                        s,
                                                        is_act,
                                                        is_split,
                                                        is_sel,
                                                        is_armed,
                                                        18.0,
                                                        props.session_hover,
                                                        live_status,
                                                        on_action.clone(),
                                                    )
                                                }))
                                            })
                                            .into_any_element()
                                    }
                                }))
                                .when(selected_visible_count > 0, |el| {
                                    let act_kill_sel = on_action.clone();
                                    let act_tabs_sel = on_action.clone();
                                    let act_clr_sel = on_action.clone();
                                    el.child(
                                        div()
                                            .mx(theme::s(6.0))
                                            .mt(theme::s(4.0))
                                            .px(theme::s(8.0))
                                            .py(theme::s(5.0))
                                            .rounded(theme::s(7.0))
                                            .bg(theme::bg_elevated())
                                            .border_1()
                                            .border_color(theme::border_strong())
                                            .flex()
                                            .items_center()
                                            .gap(theme::s(5.0))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .font_family(theme::mono_font_family())
                                                    .text_size(theme::st(10.5))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(theme::accent_link())
                                                    .child(SharedString::from(format!(
                                                        "{selected_visible_count} sel"
                                                    ))),
                                            )
                                            .child(
                                                div()
                                                    .id("sb-sel-kill")
                                                    .px(theme::s(7.0))
                                                    .h(theme::s(22.0))
                                                    .rounded(theme::s(5.0))
                                                    .bg(theme::danger())
                                                    .hover(|b| b.opacity(0.88))
                                                    .active(|b| b.opacity(0.75))
                                                    .cursor_pointer()
                                                    .flex()
                                                    .items_center()
                                                    .gap(theme::s(4.0))
                                                    .tooltip(tooltip::tip(
                                                        "Terminate Selected Sessions (5s Undo)",
                                                        Some("Del"),
                                                    ))
                                                    .on_click(move |_, w, cx| {
                                                        cx.stop_propagation();
                                                        act_kill_sel(
                                                            SidebarAction::KillSelectedSessions,
                                                            w,
                                                            cx,
                                                        );
                                                    })
                                                    .child(icons::icon(
                                                        icons::TRASH,
                                                        11.0,
                                                        rgb(0xffffff).into(),
                                                    ))
                                                    .child(
                                                        div()
                                                            .text_size(theme::st(10.5))
                                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                                            .text_color(rgb(0xffffff))
                                                            .child(SharedString::from(format!(
                                                                "Kill {selected_visible_count}"
                                                            ))),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("sb-sel-tabs")
                                                    .w(theme::s(22.0))
                                                    .h(theme::s(22.0))
                                                    .rounded(theme::s(5.0))
                                                    .bg(theme::bg_surface())
                                                    .border_1()
                                                    .border_color(theme::border_subtle())
                                                    .hover(|b| b.bg(theme::bg_input()))
                                                    .active(|b| b.opacity(0.75))
                                                    .cursor_pointer()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .tooltip(tooltip::tip(
                                                        "Close Tabs for Selected",
                                                        None,
                                                    ))
                                                    .on_click(move |_, w, cx| {
                                                        cx.stop_propagation();
                                                        act_tabs_sel(
                                                            SidebarAction::CloseSelectedTabs,
                                                            w,
                                                            cx,
                                                        );
                                                    })
                                                    .child(icons::icon(
                                                        icons::CLOSE,
                                                        11.5,
                                                        theme::ink_primary(),
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .id("sb-sel-clear")
                                                    .w(theme::s(20.0))
                                                    .h(theme::s(22.0))
                                                    .rounded(theme::s(5.0))
                                                    .hover(|b| b.bg(theme::bg_input()))
                                                    .active(|b| b.opacity(0.75))
                                                    .cursor_pointer()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .tooltip(tooltip::tip(
                                                        "Clear Selection",
                                                        Some("Esc"),
                                                    ))
                                                    .on_click(move |_, w, cx| {
                                                        cx.stop_propagation();
                                                        act_clr_sel(
                                                            SidebarAction::ClearSelectedSessions,
                                                            w,
                                                            cx,
                                                        );
                                                    })
                                                    .child(
                                                        div()
                                                            .text_size(theme::st(11.0))
                                                            .text_color(theme::ink_muted())
                                                            .child("×"),
                                                    ),
                                            ),
                                    )
                                })
                                .when(!personal.is_empty(), |el| {
                                    let act_end = on_action.clone();
                                    let host_end = props.active_server.to_string();
                                    el.child(
                                        div()
                                            .id("srow-drop-end")
                                            .mx(theme::s(6.0))
                                            .h(theme::s(10.0))
                                            .rounded(theme::s(4.0))
                                            .drag_over::<DragSession>(|s, _, _, _| {
                                                s.h(theme::s(14.0))
                                                    .border_t_2()
                                                    .border_color(theme::accent())
                                                    .bg(theme::bg_elevated())
                                            })
                                            .on_drop(move |dragged: &DragSession, w, cx| {
                                                cx.stop_propagation();
                                                if dragged.server_host == host_end {
                                                    act_end(
                                                        SidebarAction::ReorderSession {
                                                            from_id: dragged.session_id.clone(),
                                                            to_id: None,
                                                        },
                                                        w,
                                                        cx,
                                                    );
                                                }
                                            }),
                                    )
                                }),
                        )
                    })
                    .when(!team_groups.is_empty(), |col| {
                        col.child(section_header(
                            SidebarSection::Team,
                            "Team Sessions".into(),
                            Some(team_total),
                            props.team_expanded,
                            true,
                            move |w, cx| {
                                act_team_tog(
                                    SidebarAction::ToggleSection(SidebarSection::Team),
                                    w,
                                    cx,
                                )
                            },
                            move |from, w, cx| {
                                act_team_reord(
                                    SidebarAction::ReorderSection {
                                        from,
                                        to: SidebarSection::Personal,
                                    },
                                    w,
                                    cx,
                                )
                            },
                            Vec::new(),
                        ))
                        .when(props.team_expanded, |c| {
                            c.child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .py(theme::s(3.0))
                                    .flex()
                                    .flex_col()
                                    .gap(theme::s(1.0))
                                    .children(team_groups.iter().map(|(worker, list)| {
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .h(theme::s(22.0))
                                                    .pl(theme::s(14.0))
                                                    .pr(theme::s(10.0))
                                                    .overflow_hidden()
                                                    .flex()
                                                    .items_center()
                                                    .gap(theme::s(5.0))
                                                    .child(icons::icon(
                                                        icons::PERSON,
                                                        12.5,
                                                        theme::ink_muted(),
                                                    ))
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .truncate()
                                                            .text_size(theme::st(11.0))
                                                            .font_weight(gpui::FontWeight::MEDIUM)
                                                            .text_color(theme::ink_secondary())
                                                            .child(SharedString::from(format!(
                                                                "{worker} ({})",
                                                                list.len()
                                                            ))),
                                                    ),
                                            )
                                            .children(list.iter().map(|s| {
                                                let is_act = props.active_session_id == Some(s.id.as_str());
                                                let is_split = !is_act
                                                    && props.split_session_ids.iter().any(|id| id == &s.id);
                                                let is_sel = props.selected_sessions.contains(&s.id);
                                                let is_armed =
                                                    props.armed_kill_id == Some(s.id.as_str());
                                                let live_status = props
                                                    .session_statuses
                                                    .get(&s.id)
                                                    .copied()
                                                    .unwrap_or_else(|| fallback_session_status(s));
                                                render_session_row(
                                                    props.active_server,
                                                    s,
                                                    is_act,
                                                    is_split,
                                                    is_sel,
                                                    is_armed,
                                                    16.0,
                                                    props.session_hover,
                                                    live_status,
                                                    on_action.clone(),
                                                )
                                            }))
                                    })),
                            )
                        })
                    });
                rendered_sections.push(block.into_any_element());
            }
            SidebarSection::Files => {
                if !props.show_files {
                    continue;
                }
                const FILES_HDR_HOVER_KEY: &str = "__files_header__";
                let active_is_online = props
                    .online_map
                    .get(props.active_server)
                    .copied()
                    .unwrap_or(false);
                let tree_conn_err = tree.error.as_deref().is_some_and(|e| {
                    let l = e.to_ascii_lowercase();
                    l.contains("error sending request")
                        || l.contains("connection refused")
                        || l.contains("connect")
                        || l.contains("timed out")
                });
                let files_connected = active_is_online && !tree_conn_err;
                let files_hdr_hovered =
                    files_connected && props.file_hover.is_hovered(&FILES_HDR_HOVER_KEY.to_string());

                let act_tog = on_action.clone();
                let act_reord = on_action.clone();
                let act_hdr_hov = on_action.clone();
                let act_drop_root = on_action.clone();
                let act_empty_ctx = on_action.clone();
                let drop_root_dir = root_path.clone();

                // Hover-only utility icons when connected (zero cramped micro-icons at rest or offline)
                let hdr_actions: Vec<AnyElement> = if files_hdr_hovered {
                    let act_go = on_action.clone();
                    let act_nf = on_action.clone();
                    let act_nd = on_action.clone();
                    let act_up = on_action.clone();
                    let act_ref = on_action.clone();
                    let up_target = parent_path.clone();
                    let nf_dir = tree.selected_target_dir(&root_path);
                    let nd_dir = nf_dir.clone();
                    vec![
                        sidebar_mini_btn(
                            "ft-path-edit-hdr",
                            "Go to Folder...",
                            None,
                            icons::EDIT,
                            props.path_editing,
                            move |w, cx| {
                                act_go(SidebarAction::StartPathEdit, w, cx);
                            },
                        )
                        .into_any_element(),
                        sidebar_mini_btn(
                            "ft-new-file",
                            "New File...",
                            None,
                            icons::NEW_FILE,
                            false,
                            move |w, cx| {
                                act_nf(SidebarAction::PromptNewFile(nf_dir.clone()), w, cx);
                            },
                        )
                        .into_any_element(),
                        sidebar_mini_btn(
                            "ft-new-folder",
                            "New Folder...",
                            None,
                            icons::NEW_FOLDER,
                            false,
                            move |w, cx| {
                                act_nd(SidebarAction::PromptNewFolder(nd_dir.clone()), w, cx);
                            },
                        )
                        .into_any_element(),
                        sidebar_mini_btn(
                            "ft-up",
                            "Open Parent Folder",
                            None,
                            icons::ARROW_UP,
                            false,
                            move |w, cx| {
                                act_up(SidebarAction::SetTreeRoot(up_target.clone()), w, cx);
                            },
                        )
                        .into_any_element(),
                        sidebar_mini_btn(
                            "ft-refresh",
                            "Refresh Explorer",
                            None,
                            icons::REFRESH,
                            false,
                            move |w, cx| {
                                act_ref(SidebarAction::RefreshTree, w, cx);
                            },
                        )
                        .into_any_element(),
                    ]
                } else {
                    Vec::new()
                };

                let block = div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        section_header(
                            SidebarSection::Files,
                            root_name.clone(),
                            None,
                            props.files_expanded,
                            top_border,
                            move |w, cx| {
                                act_tog(SidebarAction::ToggleSection(SidebarSection::Files), w, cx)
                            },
                            move |from, w, cx| {
                                act_reord(
                                    SidebarAction::ReorderSection {
                                        from,
                                        to: SidebarSection::Files,
                                    },
                                    w,
                                    cx,
                                )
                            },
                            hdr_actions,
                        )
                        .when(files_connected, |el| {
                            el.on_hover(move |&entered, w, cx| {
                                act_hdr_hov(
                                    SidebarAction::HoverFile(
                                        FILES_HDR_HOVER_KEY.to_string(),
                                        entered,
                                    ),
                                    w,
                                    cx,
                                );
                            })
                        }),
                    )
                    .when(props.files_expanded && !files_connected, |c| {
                        c.child(
                            div()
                                .px(theme::s(14.0))
                                .py(theme::s(6.0))
                                .text_size(theme::st(11.5))
                                .text_color(theme::ink_muted())
                                .child("Connect server to browse files"),
                        )
                    })
                    .when(props.files_expanded && files_connected, |c| {
                        let crumbs_c = crumbs.clone();
                        let vis_c = visible_tree.clone();
                        let anim_id = tree_anim_id.clone();
                        let path_editing = props.path_editing;
                        let path_input_el = props.path_input.clone();
                        let act_start_edit = on_action.clone();
                        let act_submit_edit = on_action.clone();
                        let act_cancel_edit = on_action.clone();

                        // Clean macOS Finder behavior: zero boxed path input at rest;
                        // show inline input only while editing, or quiet borderless breadcrumbs inside subfolders.
                        let path_bar: Option<AnyElement> = if path_editing {
                            Some(
                                div()
                                    .mx(theme::s(6.0))
                                    .mb(theme::s(4.0))
                                    .flex()
                                    .items_center()
                                    .gap(theme::s(3.0))
                                    .child(div().flex_1().min_w_0().child(path_input_el))
                                    .child(
                                        div()
                                            .id("ft-path-go")
                                            .w(theme::s(24.0))
                                            .h(theme::s(26.0))
                                            .flex_shrink_0()
                                            .rounded(theme::s(5.0))
                                            .bg(theme::btn_primary_bg())
                                            .hover(|s| s.bg(theme::btn_primary_hover()))
                                            .active(|s| s.opacity(0.78))
                                            .tooltip(tooltip::tip("Go to folder", Some("Enter")))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .tab_index(0)
                                            .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                            .cursor_pointer()
                                            .on_click(move |_, w, cx| {
                                                cx.stop_propagation();
                                                act_submit_edit(
                                                    SidebarAction::SubmitPathEdit,
                                                    w,
                                                    cx,
                                                );
                                            })
                                            .child(icons::icon(
                                                icons::CHECK,
                                                13.0,
                                                theme::btn_primary_fg(),
                                            )),
                                    )
                                    .child(
                                        div()
                                            .id("ft-path-cancel")
                                            .w(theme::s(24.0))
                                            .h(theme::s(26.0))
                                            .flex_shrink_0()
                                            .rounded(theme::s(5.0))
                                            .bg(theme::bg_input())
                                            .hover(|s| s.bg(theme::bg_input_hover()))
                                            .active(|s| s.opacity(0.78))
                                            .tooltip(tooltip::tip("Cancel", Some("Esc")))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .tab_index(0)
                                            .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                            .cursor_pointer()
                                            .on_click(move |_, w, cx| {
                                                cx.stop_propagation();
                                                act_cancel_edit(
                                                    SidebarAction::CancelPathEdit,
                                                    w,
                                                    cx,
                                                );
                                            })
                                            .child(icons::icon(
                                                icons::CLOSE,
                                                12.0,
                                                theme::ink_secondary(),
                                            )),
                                    )
                                    .into_any_element(),
                            )
                        } else if crumbs_c.len() > 1 {
                            Some(
                                div()
                                    .id("ft-path-bar")
                                    .h(theme::s(22.0))
                                    .mx(theme::s(8.0))
                                    .mb(theme::s(2.0))
                                    .px(theme::s(4.0))
                                    .rounded(theme::s(5.0))
                                    .hover(|s| s.bg(theme::bg_elevated()))
                                    .active(|s| s.opacity(0.84))
                                    .tooltip(tooltip::tip(
                                        "Click a folder or empty space to type a path",
                                        None,
                                    ))
                                    .cursor_pointer()
                                    .on_click(move |_, w, cx| {
                                        cx.stop_propagation();
                                        act_start_edit(SidebarAction::StartPathEdit, w, cx);
                                    })
                                    .flex()
                                    .items_center()
                                    .gap(theme::s(2.0))
                                    .overflow_hidden()
                                    .children(crumbs_c.into_iter().enumerate().flat_map(
                                        |(cidx, (seg, full_p))| {
                                            let cb = on_action.clone();
                                            let mut items: Vec<AnyElement> = Vec::new();
                                            if cidx > 0 {
                                                items.push(
                                                    div()
                                                        .flex_shrink_0()
                                                        .text_size(theme::st(10.5))
                                                        .text_color(theme::ink_muted())
                                                        .child("/")
                                                        .into_any_element(),
                                                );
                                            }
                                            items.push(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "ft-crumb-{cidx}"
                                                    )))
                                                    .px(theme::s(3.0))
                                                    .rounded(theme::s(3.0))
                                                    .hover(|s| {
                                                        s.bg(theme::bg_input())
                                                            .text_color(theme::ink_bright())
                                                    })
                                                    .active(|s| s.opacity(0.75))
                                                    .tooltip(tooltip::tip(
                                                        format!("Open {}", full_p),
                                                        None,
                                                    ))
                                                    .cursor_pointer()
                                                    .text_size(theme::st(11.0))
                                                    .text_color(theme::ink_muted())
                                                    .whitespace_nowrap()
                                                    .on_click(move |_, w, cx| {
                                                        cx.stop_propagation();
                                                        cb(
                                                            SidebarAction::SetTreeRoot(
                                                                full_p.clone(),
                                                            ),
                                                            w,
                                                            cx,
                                                        );
                                                    })
                                                    .child(SharedString::from(seg))
                                                    .into_any_element(),
                                            );
                                            items
                                        },
                                    ))
                                    .into_any_element(),
                            )
                        } else {
                            None
                        };

                        c.child(
                            div()
                                .flex_1()
                                .pb(theme::s(16.0))
                                .min_h(theme::s(80.0))
                                .flex()
                                .flex_col()
                                .on_mouse_down(MouseButton::Right, move |ev, w, cx| {
                                    cx.stop_propagation();
                                    act_empty_ctx(
                                        SidebarAction::ContextTreeEmpty(ev.position),
                                        w,
                                        cx,
                                    );
                                })
                                .drag_over::<ExternalPaths>(|s, _, _, _| s.bg(theme::accent_tint()))
                                .on_drop(move |paths: &ExternalPaths, w, cx| {
                                    cx.stop_propagation();
                                    act_drop_root(
                                        SidebarAction::DropFiles(
                                            paths.paths().to_vec(),
                                            drop_root_dir.clone(),
                                        ),
                                        w,
                                        cx,
                                    );
                                })
                                .when_some(path_bar, |el, bar| el.child(bar))
                                .when_some(tree.error.clone(), |el, err| {
                                    el.child(
                                        div()
                                            .px(theme::s(14.0))
                                            .py(theme::s(6.0))
                                            .text_size(theme::st(11.5))
                                            .text_color(theme::ink_muted())
                                            .child(SharedString::from(err)),
                                    )
                                })
                                .when(tree.is_root_loading() && vis_c.is_empty(), |el| {
                                    el.child(
                                        div()
                                            .pl(theme::s(14.0))
                                            .py(theme::s(6.0))
                                            .text_size(theme::st(11.5))
                                            .text_color(theme::ink_muted())
                                            .child("Loading files…"),
                                    )
                                })
                                .when(
                                    !tree.is_root_loading()
                                        && vis_c.is_empty()
                                        && tree.error.is_none(),
                                    |el| {
                                        let act_empty_ref = on_action.clone();
                                        el.child(
                                            div()
                                                .px(theme::s(14.0))
                                                .py(theme::s(6.0))
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap(theme::s(6.0))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .text_size(theme::st(11.5))
                                                        .text_color(theme::ink_muted())
                                                        .child("Empty folder · drop files to upload"),
                                                )
                                                .child(
                                                    div()
                                                        .id("ft-empty-refresh")
                                                        .w(theme::s(20.0))
                                                        .h(theme::s(20.0))
                                                        .flex_shrink_0()
                                                        .rounded(theme::s(4.0))
                                                        .hover(|s| s.bg(theme::bg_elevated()))
                                                        .active(|s| s.opacity(0.72))
                                                        .tooltip(tooltip::tip(
                                                            "Refresh Explorer",
                                                            None,
                                                        ))
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .cursor_pointer()
                                                        .on_click(move |_, w, cx| {
                                                            cx.stop_propagation();
                                                            act_empty_ref(
                                                                SidebarAction::RefreshTree,
                                                                w,
                                                                cx,
                                                            );
                                                        })
                                                        .child(icons::icon(
                                                            icons::REFRESH,
                                                            12.0,
                                                            theme::ink_muted(),
                                                        )),
                                                ),
                                        )
                                    },
                                )
                                .child(ui::maybe_animate(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .children(vis_c.iter().enumerate().map(
                                            |(ridx, row)| {
                                                let file_host = if !tree.server_host.is_empty() {
                                                    tree.server_host.as_str()
                                                } else {
                                                    props.active_server
                                                };
                                                let is_sel = tree.selected.as_deref()
                                                    == Some(row.path.as_str());
                                                let is_split = !row.is_dir
                                                    && props
                                                        .split_file_paths
                                                        .iter()
                                                        .any(|p| p == &row.path);
                                                render_tree_row(
                                                    ridx,
                                                    file_host,
                                                    row,
                                                    is_sel,
                                                    is_split,
                                                    props.file_hover,
                                                    on_action.clone(),
                                                )
                                            },
                                        )),
                                    anim_id,
                                    Animation::new(Duration::from_millis(130))
                                        .with_easing(theme::ease_out_cubic),
                                    |el, delta| el.opacity(0.65 + 0.35 * delta),
                                )),
                        )
                    });
                rendered_sections.push(block.into_any_element());
            }
            SidebarSection::Team => {}
        }
    }

    let act_sidebar_drop = on_action.clone();
    let sidebar_drop_dir = if props.file_tree.root_path.is_empty() {
        "~".to_string()
    } else {
        props.file_tree.root_path.clone()
    };

    div()
        .flex_1()
        .w_full()
        .min_h_0()
        .bg(theme::bg_rail())
        .drag_over::<ExternalPaths>(|s, _, _, _| s.border_1().border_color(theme::accent()))
        .on_drop(move |paths: &ExternalPaths, w, cx| {
            cx.stop_propagation();
            act_sidebar_drop(
                SidebarAction::DropFiles(paths.paths().to_vec(), sidebar_drop_dir.clone()),
                w,
                cx,
            );
        })
        .flex()
        .flex_col()
        .overflow_hidden()
        // Scrollable macOS Source List body with Liquid Glass scroll-edge fades
        .child(
            div()
                .relative()
                .flex_1()
                .w_full()
                .min_h_0()
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(
                    div()
                        .id("sidebar-scroll")
                        .flex_1()
                        .w_full()
                        .min_w_0()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px(theme::s(6.0))
                        .pt(theme::s(2.0))
                        .pb(theme::s(14.0))
                        .flex()
                        .flex_col()
                        .children(rendered_sections),
                )
                .child(crate::motion::render_scroll_edge_fade(
                    true,
                    theme::bg_rail(),
                    theme::s(8.0),
                ))
                .child(crate::motion::render_scroll_edge_fade(
                    false,
                    theme::bg_rail(),
                    theme::s(14.0),
                )),
        )
        .into_any_element()
}

fn render_tree_row(
    idx: usize,
    file_host: &str,
    row: &file_tree::VisibleTreeRow,
    is_selected: bool,
    is_split_file: bool,
    file_hover: &theme::HoverCrossfade<String>,
    on_action: impl Fn(SidebarAction, &mut Window, &mut gpui::App) + 'static + Clone,
) -> AnyElement {
    let indent_step = theme::s(12.0);

    if row.is_empty_placeholder {
        return div()
            .id(SharedString::from(format!("ft-empty-{idx}")))
            .h(theme::s(20.0))
            .mx(theme::s(6.0))
            .pl(theme::s(4.0))
            .flex()
            .items_center()
            .children((0..row.depth).map(|_| indent_guide(indent_step)))
            .child(
                div()
                    .pl(theme::s(18.0))
                    .text_size(theme::st(11.0))
                    .text_color(theme::ink_muted())
                    .child("(empty)"),
            )
            .into_any_element();
    }

    let (icon_svg, icon_color) =
        file_tree::file_icon_and_color(&row.name, row.is_dir, row.is_expanded);
    let hover_entering = file_hover.entering(&row.path);
    let hover_leaving = file_hover.leaving(&row.path);
    let row_hov_backdrop = if is_selected {
        None
    } else {
        theme::hover_backdrop(
            &format!("ft-hov-{idx}"),
            hover_entering,
            hover_leaving,
            theme::bg_elevated(),
            theme::s(5.0),
        )
    };

    let act_click = on_action.clone();
    let act_rclick = on_action.clone();
    let act_drop = on_action.clone();
    let act_drag = on_action.clone();
    let act_hov = on_action.clone();
    let act_split = on_action.clone();
    let act_win = on_action.clone();
    let act_ins = on_action.clone();
    let act_del = on_action.clone();
    let act_root = on_action;

    let row_ctx = row.clone();
    let drag_host = file_host.to_string();
    let drag_path = row.path.clone();
    let drag_name = row.name.clone();
    let path_click = row.path.clone();
    let path_hov = row.path.clone();
    let path_drop = if row.is_dir {
        row.path.clone()
    } else {
        row.parent_dir.clone()
    };
    let path_split = row.path.clone();
    let path_win = row.path.clone();
    let path_ins = row.path.clone();
    let path_del = row.path.clone();
    let path_root = row.path.clone();
    let is_dir = row.is_dir;

    div()
        .id(SharedString::from(format!("ft-row-{idx}")))
        .relative()
        .h(theme::s(24.0))
        .mx(theme::s(6.0))
        .pl(theme::s(4.0))
        .pr(theme::s(6.0))
        .rounded(theme::s(5.0))
        .overflow_hidden()
        .bg(if is_selected {
            theme::bg_list_active()
        } else if is_split_file {
            theme::bg_elevated()
        } else {
            theme::bg_rail()
        })
        .on_hover(move |&entered, w, cx| {
            act_hov(SidebarAction::HoverFile(path_hov.clone(), entered), w, cx);
        })
        .active(|s| s.opacity(0.78))
        .cursor_pointer()
        .flex()
        .items_center()
        .when_some(row_hov_backdrop, |el, b| el.child(b))
        .when(is_split_file && !is_selected, |el| {
            el.child(ui::left_accent_pill(theme::accent(), theme::s(4.0)))
        })
        .when(!is_dir, |el| {
            el.on_drag(
                DragFile {
                    server_host: drag_host,
                    path: drag_path,
                    title: drag_name,
                    icon: icon_svg,
                },
                move |d, _, w, cx| {
                    act_drag(SidebarAction::SessionDragStarted, w, cx);
                    let lbl = d.title.clone();
                    let ic = d.icon;
                    cx.new(|_| DragGhost {
                        icon: ic,
                        label: lbl,
                    })
                },
            )
        })
        .drag_over::<ExternalPaths>(|s, _, _, _| s.bg(theme::accent_tint()))
        .on_drop(move |paths: &ExternalPaths, w, cx| {
            cx.stop_propagation();
            act_drop(
                SidebarAction::DropFiles(paths.paths().to_vec(), path_drop.clone()),
                w,
                cx,
            );
        })
        .on_click(move |_, w, cx| {
            cx.stop_propagation();
            if is_dir {
                act_click(SidebarAction::ToggleTreeDir(path_click.clone()), w, cx);
            } else {
                act_click(SidebarAction::OpenFile(path_click.clone(), false), w, cx);
            }
        })
        .on_mouse_down(MouseButton::Right, move |ev, w, cx| {
            cx.stop_propagation();
            act_rclick(SidebarAction::ContextTreeRow(row_ctx.clone(), ev.position), w, cx);
        })
        .children((0..row.depth).map(|_| indent_guide(indent_step)))
        .child(if row.is_dir {
            div()
                .w(theme::s(15.0))
                .h_full()
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .child(if row.is_loading {
                    ui::maybe_animate(
                        div()
                            .w(theme::s(5.0))
                            .h(theme::s(5.0))
                            .rounded(theme::s(3.0))
                            .bg(theme::accent()),
                        SharedString::from(format!("ft-load-{idx}")),
                        Animation::new(Duration::from_millis(3400))
                            .with_easing(crate::motion::finite_pulse(4.0, 0.30, 1.0, 0.78)),
                        |el, d| el.opacity(d),
                    )
                } else {
                    rotated_chevron(
                        SharedString::from(format!("ft-chev-{idx}-{}", row.is_expanded)),
                        row.is_expanded,
                        12.5,
                        if is_selected {
                            theme::ink_bright()
                        } else {
                            theme::ink_muted()
                        },
                    )
                })
        } else {
            div().w(theme::s(15.0)).flex_shrink_0()
        })
        .child(
            div()
                .mr(theme::s(5.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .child(icons::icon(icon_svg, 14.0, icon_color)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(theme::st(12.0))
                .font_weight(if row.is_dir && row.is_expanded {
                    gpui::FontWeight::MEDIUM
                } else {
                    gpui::FontWeight::NORMAL
                })
                .text_color(if is_selected {
                    theme::ink_bright()
                } else if row.is_dir {
                    theme::ink_primary()
                } else {
                    theme::ink_secondary()
                })
                .child(SharedString::from(row.name.clone())),
        )
        // Inline flex hover actions so the filename cleanly truncates with ellipsis instead of colliding
        .when_some(hover_entering, |row_el, seq| {
            let del_tip = if row.is_dir {
                "Delete Folder"
            } else {
                "Delete File"
            };
            row_el.child(ui::maybe_animate(
                div()
                    .flex_shrink_0()
                    .pl(theme::s(4.0))
                    .flex()
                    .items_center()
                    .gap(theme::s(1.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .when(!row.is_dir, |actions| {
                        actions
                            .child(row_action_btn(
                                SharedString::from(format!("ft-split-{idx}")),
                                "Open in Split View",
                                icons::SPLIT_HORIZONTAL,
                                theme::accent_link(),
                                move |w, cx| {
                                    act_split(
                                        SidebarAction::OpenFile(path_split.clone(), true),
                                        w,
                                        cx,
                                    );
                                },
                            ))
                            .child(row_action_btn(
                                SharedString::from(format!("ft-win-{idx}")),
                                "Open in Separate Window",
                                icons::OPEN_EXTERNAL,
                                theme::ink_secondary(),
                                move |w, cx| {
                                    act_win(
                                        SidebarAction::OpenFileInWindow(path_win.clone()),
                                        w,
                                        cx,
                                    );
                                },
                            ))
                    })
                    .when(row.is_dir, |actions| {
                        actions.child(row_action_btn(
                            SharedString::from(format!("ft-root-{idx}")),
                            "Open Folder as Root",
                            icons::FOLDER_OPENED,
                            theme::folder_tint(),
                            move |w, cx| {
                                act_root(SidebarAction::SetTreeRoot(path_root.clone()), w, cx);
                            },
                        ))
                    })
                    .child(row_action_btn(
                        SharedString::from(format!("ft-ins-{idx}")),
                        "Insert Path into Terminal",
                        icons::ADD,
                        theme::ink_secondary(),
                        move |w, cx| {
                            act_ins(SidebarAction::InsertPath(path_ins.clone()), w, cx);
                        },
                    ))
                    .child(
                        div()
                            .id(SharedString::from(format!("ft-del-{idx}")))
                            .w(theme::s(22.0))
                            .h(theme::s(22.0))
                            .rounded(theme::s(4.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(|s| s.bg(theme::danger_tint()))
                            .active(|s| s.opacity(0.75))
                            .tooltip(tooltip::tip(del_tip, None))
                            .cursor_pointer()
                            .on_click(move |_, w, cx| {
                                cx.stop_propagation();
                                act_del(SidebarAction::DeleteFile(path_del.clone(), is_dir), w, cx);
                            })
                            .child(icons::icon(icons::TRASH, 12.5, theme::danger())),
                    ),
                SharedString::from(format!("ft-act-in-{idx}-{seq}")),
                Animation::new(Duration::from_millis(120)).with_easing(theme::ease_out_cubic),
                |el, d| el.opacity(d),
            ))
        })
        .into_any_element()
}

fn indent_guide(step: gpui::Pixels) -> impl IntoElement {
    div()
        .w(step)
        .h_full()
        .flex_shrink_0()
        .pl(px((f32::from(step) * 0.45).round()))
        .child(div().w(px(1.0)).h_full().bg(theme::tree_indent_guide()))
}

fn row_action_btn(
    id: SharedString,
    hint: &'static str,
    icon_path: &'static str,
    color: gpui::Rgba,
    on_click: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .w(theme::s(22.0))
        .h(theme::s(22.0))
        .rounded(theme::s(4.0))
        .flex()
        .items_center()
        .justify_center()
        .hover(|s| s.bg(theme::bg_input()))
        .active(|s| s.opacity(0.75))
        .tooltip(tooltip::tip(hint, None))
        .cursor_pointer()
        .on_click(move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
        })
        .child(icons::icon(icon_path, 12.5, color))
}

#[allow(clippy::too_many_arguments)]
fn section_header(
    section: SidebarSection,
    title: String,
    count: Option<usize>,
    expanded: bool,
    top_border: bool,
    on_toggle: impl Fn(&mut Window, &mut gpui::App) + 'static,
    on_reorder: impl Fn(SidebarSection, &mut Window, &mut gpui::App) + 'static,
    actions: Vec<AnyElement>,
) -> Stateful<gpui::Div> {
    let drag_title = title.clone();
    let drag_icon = match section {
        SidebarSection::Servers => icons::SERVER,
        SidebarSection::Personal | SidebarSection::Team => icons::TERMINAL,
        SidebarSection::Files => icons::FOLDER_OPENED,
    };

    div()
        .id(SharedString::from(format!("sec-hdr-{}", section.key())))
        .h(theme::s(26.0))
        .px(theme::s(8.0))
        .when(top_border, |el| el.mt(theme::s(12.0)))
        .rounded(theme::s(6.0))
        .bg(theme::bg_rail())
        .hover(|s| s.bg(theme::bg_elevated()))
        .drag_over::<DragExplorerSection>(|s, _, _, _| {
            s.border_t_2().border_color(theme::accent()).bg(theme::bg_elevated())
        })
        .on_drag(
            DragExplorerSection {
                section,
                title: drag_title,
            },
            move |d, _, _, cx| {
                let lbl = d.title.clone();
                cx.new(|_| DragGhost {
                    icon: drag_icon,
                    label: lbl,
                })
            },
        )
        .on_drop(move |dragged: &DragExplorerSection, w, cx| {
            cx.stop_propagation();
            if dragged.section != section {
                on_reorder(dragged.section, w, cx);
            }
        })
        .cursor_pointer()
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_between()
        .gap(theme::s(4.0))
        .on_click(move |_, w, cx| on_toggle(w, cx))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(theme::s(4.0))
                .overflow_hidden()
                .child(rotated_chevron(
                    SharedString::from(format!("sec-chev-{}-{expanded}", section.key())),
                    expanded,
                    11.5,
                    theme::ink_muted(),
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(theme::st(11.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme::ink_muted())
                        .child(SharedString::from(title)),
                )
                .when_some(count.filter(|&n| n > 0), |el, n| {
                    el.child(
                        div()
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .ml(theme::s(3.0))
                            .text_size(theme::st(10.5))
                            .text_color(theme::ink_muted())
                            .child(SharedString::from(n.to_string())),
                    )
                }),
        )
        .when(!actions.is_empty(), |el| {
            el.child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(theme::s(1.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .children(actions),
            )
        })
}

fn sidebar_mini_btn(
    id: &'static str,
    hint: &'static str,
    shortcut: Option<&'static str>,
    icon_path: &'static str,
    active: bool,
    on_click: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .w(theme::s(20.0))
        .h(theme::s(20.0))
        .rounded(theme::s(5.0))
        .bg(if active {
            theme::bg_input()
        } else {
            theme::bg_rail()
        })
        .flex()
        .items_center()
        .justify_center()
        .hover(|s| s.bg(theme::bg_input()))
        .active(|s| s.opacity(0.74))
        .tooltip(tooltip::tip(hint, shortcut))
        .cursor_pointer()
        .on_click(move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
        })
        .child(icons::icon(
            icon_path,
            12.0,
            if active {
                theme::accent_link()
            } else {
                theme::ink_secondary()
            },
        ))
}

fn rotated_chevron(
    id: SharedString,
    expanded: bool,
    size_px: f32,
    color: gpui::Rgba,
) -> AnyElement {
    let (from, to) = if expanded {
        (0.0, std::f32::consts::FRAC_PI_2)
    } else {
        (std::f32::consts::FRAC_PI_2, 0.0)
    };
    ui::maybe_animate(
        icons::icon_rotated(icons::CHEVRON_RIGHT, size_px, color, to),
        id,
        Animation::new(Duration::from_millis(140)).with_easing(theme::ease_apple_spring),
        move |el, delta| {
            el.with_transformation(gpui::Transformation::rotate(gpui::radians(
                from + (to - from) * delta,
            )))
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn fallback_session_status(s: &SessionInfo) -> SessionLiveStatus {
    if s.exited {
        SessionLiveStatus::Exited
    } else if s.waiting || matches!(s.last_event_kind.as_str(), "question" | "approval_needed") {
        SessionLiveStatus::Waiting
    } else if matches!(s.last_event_kind.as_str(), "error" | "stalled") {
        SessionLiveStatus::Stalled
    } else {
        SessionLiveStatus::Idle { idle_mins: 0 }
    }
}

fn render_session_row(
    server_host: &str,
    s: &SessionInfo,
    is_active: bool,
    is_split_partner: bool,
    is_selected: bool,
    is_armed: bool,
    pad_left: f32,
    session_hover: &theme::HoverCrossfade<String>,
    live_status: SessionLiveStatus,
    on_action: impl Fn(SidebarAction, &mut Window, &mut gpui::App) + 'static + Clone,
) -> impl IntoElement {
    let dot = match live_status {
        SessionLiveStatus::Working => theme::ready(),
        SessionLiveStatus::Waiting => theme::waiting(),
        SessionLiveStatus::Stalled => theme::danger(),
        SessionLiveStatus::Idle { .. } | SessionLiveStatus::Exited => theme::ink_muted(),
    };
    let id_open = s.id.clone();
    let id_hov = s.id.clone();
    let id_ren = s.id.clone();
    let id_drop = s.id.clone();
    let id_sweep_mid = s.id.clone();
    let id_sweep_move = s.id.clone();
    let id_arm_sweep = s.id.clone();
    let cur_name = s.name.clone();
    let id_close = s.id.clone();
    let sess_ctx = s.clone();
    let sess_share = s.clone();
    let title = s.display_title();
    let drag_title = title.clone();
    let drag_host = server_host.to_string();
    let drop_host = server_host.to_string();
    // Keep subtitle crisp (`agent · folder`) — share status lives in its own non-truncating badge pill.
    let sub = format!("{} · {}", s.agent, s.short_dir());
    let share_badge = format_session_share_badge(s);
    let hover_entering = session_hover.entering(&s.id);
    let hover_leaving = session_hover.leaving(&s.id);
    let show_actions = hover_entering.is_some() || is_armed;
    let highlighted = is_active || is_split_partner || is_selected;
    let row_hov_backdrop = if is_active || is_selected {
        None
    } else {
        theme::hover_backdrop(
            &format!("srow-hov-{}", s.id),
            hover_entering,
            hover_leaving,
            theme::bg_elevated(),
            theme::s(6.0),
        )
    };
    let act_open = on_action.clone();
    let act_hov = on_action.clone();
    let act_rclick = on_action.clone();
    let act_ren = on_action.clone();
    let act_drag = on_action.clone();
    let act_drop = on_action.clone();
    let act_mid = on_action.clone();
    let act_move = on_action.clone();
    let act_arm_sw = on_action.clone();
    let act_share = on_action.clone();
    let act_cls = on_action;
    let sid_ren_btn = SharedString::from(format!("srow-ren-{}", s.id));
    let sid_cls_btn = SharedString::from(format!("srow-cls-{}", s.id));
    let sid_share_btn = SharedString::from(format!("srow-share-{}", s.id));
    let sid_act_anim = s.id.clone();

    div()
        .id(SharedString::from(format!("srow-{}", s.id)))
        .relative()
        .mx(theme::s(6.0))
        .pl(theme::s(pad_left))
        .pr(theme::s(8.0))
        .py(theme::s(4.0))
        .rounded(theme::s(6.0))
        .border_1()
        .border_color(if is_selected {
            theme::accent_link()
        } else {
            rgba(0x0000_0000)
        })
        .overflow_hidden()
        .bg(if is_selected {
            theme::accent_tint()
        } else if is_active {
            theme::bg_list_active()
        } else if is_split_partner {
            theme::bg_elevated()
        } else {
            theme::bg_rail()
        })
        .on_hover(move |&entered, w, cx| {
            act_hov(SidebarAction::HoverSession(id_hov.clone(), entered), w, cx);
        })
        .active(|el| el.opacity(0.78))
        .cursor_pointer()
        .flex()
        .items_center()
        .gap(theme::s(6.0))
        .when_some(row_hov_backdrop, |el, b| el.child(b))
        .when(is_selected, |el| {
            el.child(ui::left_accent_pill(theme::accent_link(), theme::s(6.0)))
        })
        .when(!is_selected && is_split_partner, |el| {
            el.child(ui::left_accent_pill(theme::accent(), theme::s(6.0)))
        })
        .when(pad_left > 14.0 && !s.parent_session.is_empty(), |el| {
            el.child(
                div()
                    .absolute()
                    .left(theme::s((pad_left - 10.0).max(6.0)))
                    .top(theme::s(4.0))
                    .bottom(theme::s(4.0))
                    .w(px(1.5))
                    .rounded_full()
                    .bg(theme::border_subtle()),
            )
        })
        .drag_over::<DragSession>(|s, _, _, _| {
            s.border_t_2()
                .border_color(theme::accent())
                .bg(theme::bg_elevated())
        })
        .on_drag(
            DragSession {
                server_host: drag_host,
                session_id: s.id.clone(),
                title: drag_title,
            },
            move |d, _, w, cx| {
                act_drag(SidebarAction::SessionDragStarted, w, cx);
                let lbl = d.title.clone();
                cx.new(|_| DragGhost {
                    icon: icons::TERMINAL,
                    label: lbl,
                })
            },
        )
        .on_drop(move |dragged: &DragSession, w, cx| {
            cx.stop_propagation();
            if dragged.server_host == drop_host && dragged.session_id != id_drop {
                act_drop(
                    SidebarAction::ReorderSession {
                        from_id: dragged.session_id.clone(),
                        to_id: Some(id_drop.clone()),
                    },
                    w,
                    cx,
                );
            }
        })
        .on_click(move |ev, w, cx| {
            cx.stop_propagation();
            let mods = ev.modifiers();
            if mods.shift {
                act_open(
                    SidebarAction::SelectSession {
                        id: id_open.clone(),
                        toggle: false,
                        range: true,
                    },
                    w,
                    cx,
                );
            } else if mods.platform || mods.control {
                act_open(
                    SidebarAction::SelectSession {
                        id: id_open.clone(),
                        toggle: true,
                        range: false,
                    },
                    w,
                    cx,
                );
            } else {
                act_open(SidebarAction::OpenSession(id_open.clone()), w, cx);
            }
        })
        .on_mouse_down(MouseButton::Middle, move |ev, w, cx| {
            cx.stop_propagation();
            act_mid(
                SidebarAction::SweepKillSession {
                    id: id_sweep_mid.clone(),
                    y: f32::from(ev.position.y),
                    middle: true,
                },
                w,
                cx,
            );
        })
        .on_mouse_move(move |ev: &gpui::MouseMoveEvent, w, cx| {
            if ev.pressed_button == Some(MouseButton::Middle) {
                act_move(
                    SidebarAction::SweepKillSession {
                        id: id_sweep_move.clone(),
                        y: f32::from(ev.position.y),
                        middle: true,
                    },
                    w,
                    cx,
                );
            } else if ev.pressed_button == Some(MouseButton::Left) {
                act_move(
                    SidebarAction::SweepKillSession {
                        id: id_sweep_move.clone(),
                        y: f32::from(ev.position.y),
                        middle: false,
                    },
                    w,
                    cx,
                );
            } else {
                act_move(SidebarAction::EndSidebarSweep, w, cx);
            }
        })
        .on_mouse_down(MouseButton::Right, move |ev, w, cx| {
            cx.stop_propagation();
            act_rclick(SidebarAction::ContextSession(sess_ctx.clone(), ev.position), w, cx);
        })
        .child({
            let (badge_bg, badge_fg) = if is_split_partner {
                (theme::accent_tint(), theme::accent_link())
            } else {
                theme::agent_semantic_colors(&s.agent)
            };
            let pip_ring = if is_active {
                theme::bg_list_active()
            } else if is_split_partner || hover_entering.is_some() {
                theme::bg_elevated()
            } else {
                theme::bg_rail()
            };
            ui::squircle_with_corner_badge(
                theme::s(24.0),
                div()
                    .size_full()
                    .rounded(theme::s(6.5))
                    .bg(badge_bg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icons::icon(
                        if is_split_partner {
                            icons::SPLIT_HORIZONTAL
                        } else {
                            icons::agent_icon(&s.agent)
                        },
                        13.5,
                        badge_fg,
                    ))
                    .into_any_element(),
                theme::s(10.0),
                px(theme::sf(-2.0)),
                pip_ring,
                div()
                    .w(theme::s(6.0))
                    .h(theme::s(6.0))
                    .rounded_full()
                    .bg(dot)
                    .into_any_element(),
            )
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .truncate()
                        .text_size(theme::st(12.5))
                        .text_color(if highlighted {
                            theme::ink_bright()
                        } else {
                            theme::ink_primary()
                        })
                        .child(SharedString::from(title)),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .truncate()
                        .font_family(theme::mono_font_family())
                        .text_size(theme::st(10.0))
                        .text_color(if highlighted {
                            theme::ink_primary()
                        } else {
                            theme::ink_muted()
                        })
                        .child(SharedString::from(sub)),
                ),
        )
        .when_some(share_badge.filter(|_| !show_actions), |row_el, sb| {
            let (bg, border, fg) = if sb.all_read_only {
                (theme::waiting_tint(), theme::waiting(), theme::waiting())
            } else {
                (theme::accent_tint(), theme::accent(), theme::accent_link())
            };
            let clickable = sb.owner_manageable;
            let badge_el = div()
                .id(sid_share_btn)
                .flex_shrink_0()
                .px(theme::s(4.5))
                .py(px(1.5))
                .rounded(theme::s(4.5))
                .bg(bg)
                .border_1()
                .border_color(border)
                .tooltip(tooltip::tip(sb.tooltip, None))
                .flex()
                .items_center()
                .gap(theme::s(3.0))
                .when(clickable, |el| {
                    let s_click = sess_share.clone();
                    let a_click = act_share.clone();
                    el.cursor_pointer()
                        .hover(|s| s.opacity(0.88))
                        .active(|s| s.opacity(0.72))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |ev, w, cx| {
                            cx.stop_propagation();
                            a_click(
                                SidebarAction::OpenSessionShare(s_click.clone(), ev.position()),
                                w,
                                cx,
                            );
                        })
                })
                .child(icons::icon(
                    if sb.all_read_only {
                        icons::EYE
                    } else {
                        icons::PERSON
                    },
                    10.0,
                    fg,
                ))
                .child(
                    div()
                        .font_family(theme::mono_font_family())
                        .text_size(theme::st(9.5))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(fg)
                        .child(SharedString::from(sb.label)),
                );
            row_el.child(badge_el)
        })
        .when(!show_actions && s.unread_child_events > 0, |row_el| {
            row_el.child(
                div()
                    .flex_shrink_0()
                    .px(theme::s(4.5))
                    .py(px(1.0))
                    .rounded(theme::s(4.0))
                    .bg(theme::accent_tint())
                    .border_1()
                    .border_color(theme::accent_link())
                    .font_family(theme::mono_font_family())
                    .text_size(theme::st(9.5))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme::accent_link())
                    .child(SharedString::from(format!("+{}", s.unread_child_events))),
            )
        })
        .when(!show_actions && !s.last_event_kind.is_empty(), |row_el| {
            let badge: Option<(&'static str, gpui::Rgba, gpui::Rgba)> =
                match s.last_event_kind.as_str() {
                    "question" => Some(("?", theme::waiting_tint(), theme::waiting())),
                    "approval_needed" => Some(("!", theme::waiting_tint(), theme::waiting())),
                    "error" => Some(("×", theme::danger_tint(), theme::danger())),
                    "stalled" => Some(("⏳", theme::danger_tint(), theme::danger())),
                    "turn_done" if !matches!(live_status, SessionLiveStatus::Working) => Some((
                        "✓",
                        gpui::Rgba {
                            a: 0.14,
                            ..theme::ready()
                        },
                        theme::ready(),
                    )),
                    _ => None,
                };
            if let Some((glyph, bg_col, fg_col)) = badge {
                row_el.child(
                    div()
                        .flex_shrink_0()
                        .px(theme::s(4.5))
                        .py(px(1.0))
                        .rounded(theme::s(4.0))
                        .bg(bg_col)
                        .border_1()
                        .border_color(fg_col)
                        .font_family(theme::mono_font_family())
                        .text_size(theme::st(9.5))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(fg_col)
                        .child(glyph),
                )
            } else {
                row_el
            }
        })
        .when(!show_actions, |row_el| match live_status {
            SessionLiveStatus::Working => row_el.child(
                div()
                    .flex_shrink_0()
                    .px(theme::s(5.0))
                    .py(px(1.0))
                    .rounded(theme::s(4.0))
                    .bg(gpui::Rgba {
                        a: 0.14,
                        ..theme::ready()
                    })
                    .border_1()
                    .border_color(gpui::Rgba {
                        a: 0.55,
                        ..theme::ready()
                    })
                    .font_family(theme::mono_font_family())
                    .text_size(theme::st(9.5))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme::ready())
                    .child("RUN"),
            ),
            SessionLiveStatus::Waiting => row_el.child(ui::maybe_animate(
                div()
                    .flex_shrink_0()
                    .px(theme::s(5.0))
                    .py(px(1.0))
                    .rounded(theme::s(4.0))
                    .bg(theme::waiting_tint())
                    .border_1()
                    .border_color(theme::waiting())
                    .font_family(theme::mono_font_family())
                    .text_size(theme::st(9.5))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme::waiting())
                    .child("WAIT"),
                SharedString::from(format!("srow-wait-{}", s.id)),
                Animation::new(Duration::from_millis(1600))
                    .with_easing(crate::motion::finite_pulse(2.0, 0.72, 1.0, 1.0)),
                |el, d| el.opacity(d),
            )),
            SessionLiveStatus::Stalled => row_el.child(
                div()
                    .flex_shrink_0()
                    .px(theme::s(5.0))
                    .py(px(1.0))
                    .rounded(theme::s(4.0))
                    .bg(theme::danger_tint())
                    .border_1()
                    .border_color(theme::danger())
                    .font_family(theme::mono_font_family())
                    .text_size(theme::st(9.5))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme::danger())
                    .child("ERR"),
            ),
            SessionLiveStatus::Idle { idle_mins } => row_el.child(
                div()
                    .flex_shrink_0()
                    .font_family(theme::mono_font_family())
                    .text_size(theme::st(9.5))
                    .text_color(theme::ink_muted())
                    .child(SharedString::from(format_idle_age(idle_mins))),
            ),
            SessionLiveStatus::Exited => row_el.child(
                div()
                    .flex_shrink_0()
                    .font_family(theme::mono_font_family())
                    .text_size(theme::st(9.5))
                    .text_color(theme::ink_muted())
                    .child("exit"),
            ),
        })
        .when(show_actions, |row_el| {
            let seq = hover_entering.unwrap_or(0);
            let cls_tip = if is_armed {
                "Click again to terminate active session (5s Undo)"
            } else {
                "Terminate Session (5s Undo · Hold & drag down or Middle-Drag to sweep)"
            };
            row_el.child(ui::maybe_animate(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(theme::s(2.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .when(!is_armed, |btns| {
                        btns.child(
                            div()
                                .id(sid_ren_btn)
                                .w(theme::s(22.0))
                                .h(theme::s(22.0))
                                .rounded(theme::s(4.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .hover(|el| el.bg(theme::bg_input()))
                                .active(|el| el.opacity(0.75))
                                .tooltip(tooltip::tip("Rename Session", None))
                                .cursor_pointer()
                                .on_click(move |_, w, cx| {
                                    cx.stop_propagation();
                                    act_ren(
                                        SidebarAction::RenameSession(
                                            id_ren.clone(),
                                            cur_name.clone(),
                                        ),
                                        w,
                                        cx,
                                    );
                                })
                                .child(icons::icon(
                                    icons::EDIT,
                                    12.5,
                                    if is_active {
                                        theme::ink_bright()
                                    } else {
                                        theme::ink_primary()
                                    },
                                )),
                        )
                    })
                    .child(
                        div()
                            .id(sid_cls_btn)
                            .when(is_armed, |b| {
                                b.px(theme::s(6.0))
                                    .h(theme::s(22.0))
                                    .bg(theme::danger())
                                    .hover(|el| el.opacity(0.9))
                                    .gap(theme::s(3.0))
                            })
                            .when(!is_armed, |b| {
                                b.w(theme::s(22.0))
                                    .h(theme::s(22.0))
                                    .hover(|el| el.bg(theme::danger_tint()))
                            })
                            .rounded(theme::s(4.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .active(|el| el.opacity(0.75))
                            .tooltip(tooltip::tip(cls_tip, None))
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |ev, w, cx| {
                                cx.stop_propagation();
                                act_arm_sw(
                                    SidebarAction::ArmSidebarSweep {
                                        id: id_arm_sweep.clone(),
                                        y: f32::from(ev.position.y),
                                    },
                                    w,
                                    cx,
                                );
                            })
                            .on_click(move |ev, w, cx| {
                                cx.stop_propagation();
                                if ev.modifiers().alt {
                                    act_cls(
                                        SidebarAction::CloseSessionImmediate(id_close.clone()),
                                        w,
                                        cx,
                                    );
                                } else {
                                    act_cls(SidebarAction::CloseSession(id_close.clone()), w, cx);
                                }
                            })
                            .child(icons::icon(
                                if is_armed { icons::CHECK } else { icons::TRASH },
                                12.0,
                                if is_armed {
                                    rgb(0xffffff).into()
                                } else {
                                    theme::danger()
                                },
                            ))
                            .when(is_armed, |b| {
                                b.child(
                                    div()
                                        .text_size(theme::st(10.0))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(rgb(0xffffff))
                                        .child("Kill?"),
                                )
                            }),
                    ),
                SharedString::from(format!("srow-act-in-{sid_act_anim}-{seq}-{is_armed}")),
                Animation::new(Duration::from_millis(120)).with_easing(theme::ease_out_cubic),
                |el, d| el.opacity(d),
            ))
        })
}

pub(crate) struct SessionShareBadge {
    pub label: String,
    pub tooltip: String,
    pub all_read_only: bool,
    pub owner_manageable: bool,
}

/// Formats a compact, non-truncating share pill for sidebar rows so owners immediately see
/// which sessions are shared (and can click the pill to open the Share Popover).
pub(crate) fn format_session_share_badge(s: &SessionInfo) -> Option<SessionShareBadge> {
    if !s.shared_with.is_empty() {
        let all_ro = s.shared_with.iter().all(|e| e.read_only);
        let label = if s.shared_with.len() == 1 {
            let gid = s.shared_with[0].grant_id.trim();
            if !gid.is_empty() && gid.chars().count() <= 7 {
                gid.to_string()
            } else {
                "1".to_string()
            }
        } else {
            s.shared_with.len().to_string()
        };
        let details = s
            .shared_with
            .iter()
            .map(|e| {
                let mode = if e.read_only { "View Only" } else { "Full" };
                format!("@{} ({mode})", e.grant_id)
            })
            .collect::<Vec<_>>()
            .join(", ");
        return Some(SessionShareBadge {
            label,
            tooltip: format!("Shared with {details} — click to manage"),
            all_read_only: all_ro,
            owner_manageable: true,
        });
    }
    if s.shared {
        return Some(SessionShareBadge {
            label: if s.read_only { "RO" } else { "Shared" }.into(),
            tooltip: if s.read_only {
                "Shared with you (View Only)".into()
            } else {
                "Shared with you (Full Control)".into()
            },
            all_read_only: s.read_only,
            owner_manageable: false,
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use gpui::{px, TextLayout};

    #[test]
    fn text_layout_guards_prevent_sidebar_zero_width_ellipsis_collapse() {
        // 1. Late Taffy Definite(0px) probe after a real 144px measure pass MUST NOT
        //    clobber the already-shaped positive-width layout.
        assert!(TextLayout::should_preserve_existing_on_zero_probe(
            Some(px(0.0)),
            Some(px(144.0)),
            true,
        ));
        assert!(TextLayout::should_preserve_existing_on_zero_probe(
            Some(px(-1.0)),
            None,
            true,
        ));
        // Initial 0px probe (no existing layout yet) or genuine positive widths are not skipped.
        assert!(!TextLayout::should_preserve_existing_on_zero_probe(
            Some(px(0.0)),
            None,
            false,
        ));
        assert!(!TextLayout::should_preserve_existing_on_zero_probe(
            Some(px(144.0)),
            Some(px(0.0)),
            true,
        ));

        // 2. If only a 0px probe ran before prepaint(144px) (or a narrower cached width ran),
        //    prepaint MUST trigger re-truncation from pristine source text to 144px.
        assert!(TextLayout::needs_prepaint_retruncate(
            Some(px(0.0)),
            Some(px(9.0)),
            px(144.0),
        ));
        assert!(TextLayout::needs_prepaint_retruncate(
            Some(px(96.0)),
            Some(px(96.0)),
            px(144.0),
        ));

        // 3. Hovering a row shrinks its text box from 144px to 96px: overflowing 112px title
        //    MUST re-truncate cleanly to 96px, while a 52px title that already fits is a no-op.
        assert!(TextLayout::needs_prepaint_retruncate(
            Some(px(144.0)),
            Some(px(112.0)),
            px(96.0),
        ));
        assert!(!TextLayout::needs_prepaint_retruncate(
            Some(px(144.0)),
            Some(px(52.0)),
            px(96.0),
        ));

        // 4. Exact-width fast path (including fractional HiDPI rounding within 0.5px) does zero work.
        assert!(!TextLayout::needs_prepaint_retruncate(
            Some(px(144.0)),
            Some(px(120.0)),
            px(144.25),
        ));

        // 5. Unconstrained MinContent/MaxContent shape that overflows final bounds MUST truncate.
        assert!(TextLayout::needs_prepaint_retruncate(
            None,
            Some(px(160.0)),
            px(144.0),
        ));
        assert!(!TextLayout::needs_prepaint_retruncate(
            None,
            Some(px(80.0)),
            px(144.0),
        ));
    }

    #[test]
    fn sidebar_scroll_and_session_containers_enforce_full_width_and_min_w_0() {
        let src = include_str!("sidebar.rs").replace("\r\n", "\n");
        let prod = src.split("\n#[cfg(test)]").next().unwrap_or(&src);

        // #sidebar-scroll must carry .w_full() and .min_w_0() so flex_col never collapses children.
        let scroll_idx = prod
            .find(".id(\"sidebar-scroll\")")
            .expect("sidebar-scroll id present");
        let scroll_chunk = &prod[scroll_idx..scroll_idx + 240];
        assert!(
            scroll_chunk.contains(".w_full()") && scroll_chunk.contains(".min_w_0()"),
            "sidebar-scroll missing .w_full().min_w_0(): {scroll_chunk}"
        );

        // render_session_row title & subtitle labels must keep .w_full().min_w_0().truncate().
        let row_idx = prod
            .find("fn render_session_row(")
            .expect("render_session_row present");
        let row_src = &prod[row_idx..];
        assert!(
            row_src.matches(".w_full()\n                        .min_w_0()\n                        .truncate()").count() >= 2,
            "render_session_row title and subtitle must both declare .w_full().min_w_0().truncate()"
        );
    }

    #[test]
    fn prefix_grouping_collapses_fleet_prefixes_and_preserves_singles() {
        use super::*;
        use crate::client::SessionInfo;
        let mk = |id: &str, name: &str| SessionInfo {
            id: id.into(),
            name: name.into(),
            agent: "codex".into(),
            dir: "/root".into(),
            ..Default::default()
        };
        let sessions = vec![
            mk("1", "memes"),
            mk("2", "socialengineer"),
            mk("3", "rr_mem"),
            mk("4", "rr_model"),
            mk("5", "rr_assist"),
            mk("6", "rr_view"),
            mk("7", "solo_one"),
            mk("8", "api-auth"),
            mk("9", "api-jobs"),
        ];

        assert_eq!(session_prefix_key("rr_mem").as_deref(), Some("rr_"));
        assert_eq!(session_prefix_key("memes"), None);
        assert_eq!(session_prefix_key("a_b"), None); // prefix too short (< 2)
        assert_eq!(session_prefix_key("rr_"), None); // empty suffix

        let grouped = group_personal_sessions(&sessions, true);
        assert_eq!(grouped.len(), 5);
        assert!(matches!(grouped[0], SessionListEntry::Single(s) if s.id == "1"));
        assert!(matches!(grouped[1], SessionListEntry::Single(s) if s.id == "2"));
        match &grouped[2] {
            SessionListEntry::PrefixGroup {
                key,
                label,
                sessions: members,
            } => {
                assert_eq!(key, "rr_");
                assert_eq!(label, "rr_*");
                assert_eq!(
                    members.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
                    vec!["3", "4", "5", "6"]
                );
            }
            _ => panic!("expected rr_* prefix group"),
        }
        assert!(matches!(grouped[3], SessionListEntry::Single(s) if s.id == "7"));
        assert!(matches!(
            &grouped[4],
            SessionListEntry::PrefixGroup { label, sessions: m, .. }
                if label == "api-*" && m.len() == 2
        ));

        let (lbl, ids) = sessions_in_prefix_group(&sessions, "4").expect("rr_* group");
        assert_eq!(lbl, "rr_*");
        assert_eq!(ids, vec!["3", "4", "5", "6"]);
        assert!(sessions_in_prefix_group(&sessions, "7").is_none());

        let mut collapsed = HashSet::new();
        collapsed.insert("rr_".to_string());
        let visible = visible_personal_session_ids(&sessions, true, &collapsed);
        assert_eq!(visible, vec!["1", "2", "7", "8", "9"]);
    }

    #[test]
    fn parent_child_tree_nests_children_under_live_parent_and_preserves_order() {
        use super::*;
        use crate::client::SessionInfo;
        let p = SessionInfo {
            id: "parent-1".into(),
            name: "lead-claude".into(),
            agent: "claude".into(),
            dir: "/root/srv".into(),
            unread_child_events: 1,
            ..Default::default()
        };
        let c1 = SessionInfo {
            id: "child-1".into(),
            name: "agy-audit".into(),
            agent: "agy".into(),
            dir: "/root/srv".into(),
            parent_session: "parent-1".into(),
            last_event_kind: "question".into(),
            ..Default::default()
        };
        let gc1 = SessionInfo {
            id: "grand-1".into(),
            name: "sub-shell".into(),
            agent: "shell".into(),
            dir: "/root/srv".into(),
            parent_session: "child-1".into(),
            ..Default::default()
        };
        let orphan = SessionInfo {
            id: "solo-1".into(),
            name: "standalone".into(),
            agent: "agy".into(),
            dir: "/root/srv".into(),
            parent_session: "missing-parent".into(),
            ..Default::default()
        };
        let list = vec![p, orphan, c1, gc1];
        let entries = group_personal_sessions(&list, true);
        assert_eq!(entries.len(), 2);
        match &entries[0] {
            SessionListEntry::TreeBranch { parent, children } => {
                assert_eq!(parent.id, "parent-1");
                assert_eq!(children.len(), 2);
                assert_eq!(children[0].0.id, "child-1");
                assert_eq!(children[0].1, 1);
                assert_eq!(children[1].0.id, "grand-1");
                assert_eq!(children[1].1, 2);
            }
            other => panic!("expected TreeBranch, got {other:?}"),
        }
        assert!(matches!(entries[1], SessionListEntry::Single(s) if s.id == "solo-1"));
        let vis = visible_personal_session_ids(&list, true, &HashSet::new());
        assert_eq!(vis, vec!["parent-1", "child-1", "grand-1", "solo-1"]);
    }

    #[test]
    fn share_badge_formats_owner_and_incoming_states_without_truncation() {
        use super::*;
        use crate::client::{SessionInfo, SessionShareEntry};
        let base = SessionInfo {
            id: "s1".into(),
            name: "rr_win".into(),
            agent: "agy".into(),
            dir: "/tmp/rr_win".into(),
            ..Default::default()
        };
        assert!(format_session_share_badge(&base).is_none());

        let mut one_full = base.clone();
        one_full.shared = true;
        one_full.shared_with = vec![SessionShareEntry {
            grant_id: "hydro".into(),
            read_only: false,
        }];
        let b1 = format_session_share_badge(&one_full).expect("one_full badge");
        assert_eq!(b1.label, "hydro");
        assert!(!b1.all_read_only);
        assert!(b1.owner_manageable);
        assert!(b1.tooltip.contains("@hydro (Full)"));

        let mut two_ro = base.clone();
        two_ro.shared = true;
        two_ro.shared_with = vec![
            SessionShareEntry {
                grant_id: "hydro".into(),
                read_only: true,
            },
            SessionShareEntry {
                grant_id: "pornaldo".into(),
                read_only: true,
            },
        ];
        let b2 = format_session_share_badge(&two_ro).expect("two_ro badge");
        assert_eq!(b2.label, "2");
        assert!(b2.all_read_only);
        assert!(b2.owner_manageable);

        let mut incoming = base;
        incoming.shared = true;
        incoming.read_only = true;
        let b3 = format_session_share_badge(&incoming).expect("incoming badge");
        assert_eq!(b3.label, "RO");
        assert!(b3.all_read_only);
        assert!(!b3.owner_manageable);
    }
}
