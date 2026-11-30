use gpui::{
    div, prelude::*, px, Animation, AnimationExt, AnyElement, CursorStyle, ExternalPaths,
    MouseButton, SharedString, Window,
};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::time::Duration;

use crate::client::SessionInfo;
use crate::config::Server;
use crate::icons;
use crate::theme;
use crate::views::drag::{DragExplorerSection, DragGhost, DragSidebar};
use crate::views::file_tree::{self, FileTreeState};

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
    RenameSession(String, String),
    CloseSession(String),
    NewSession,
    ToggleSection(SidebarSection),
    ReorderSection {
        from: SidebarSection,
        to: SidebarSection,
    },
    // VS Code File Explorer actions
    ToggleTreeDir(String),
    SetTreeRoot(String),
    RefreshTree,
    CollapseAllTree,
    ToggleTreeHidden,
    OpenFile(String, bool),
    DownloadFile(String),
    DeleteFile(String),
    InsertPath(String),
    DropFiles(Vec<PathBuf>, String),
}

pub struct SidebarProps<'a> {
    pub servers: &'a [Server],
    pub active_server: &'a str,
    pub online_map: &'a HashMap<String, bool>,
    pub sessions_by_server: &'a HashMap<String, Vec<SessionInfo>>,
    pub active_session_id: Option<&'a str>,
    pub active_latency_ms: Option<u32>,
    pub servers_expanded: bool,
    pub personal_expanded: bool,
    pub team_expanded: bool,
    pub show_files: bool,
    pub files_expanded: bool,
    pub file_tree: &'a FileTreeState,
    pub width_px: f32,
    pub docked_right: bool,
    pub section_order: &'a [String],
}

pub fn render_srv_mark(size_px: f32, color: gpui::Rgba) -> impl IntoElement {
    icons::icon(icons::SRV_MARK, size_px, color)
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

    let personal: Vec<SessionInfo> = active_sessions
        .iter()
        .filter(|s| s.worker.is_empty())
        .cloned()
        .collect();

    let mut team_groups: BTreeMap<String, Vec<SessionInfo>> = BTreeMap::new();
    for s in active_sessions.iter().filter(|s| !s.worker.is_empty()) {
        team_groups
            .entry(s.worker.clone())
            .or_default()
            .push(s.clone());
    }
    let team_total: usize = team_groups.values().map(|v| v.len()).sum();

    let tree = props.file_tree;
    let visible_tree = tree.visible_rows();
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

    let act_new = on_action.clone();
    let act_add = on_action.clone();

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
                    .flex()
                    .flex_col()
                    .child(section_header(
                        SidebarSection::Servers,
                        "SERVERS".into(),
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
                        vec![sidebar_mini_btn(icons::ADD, false, move |w, cx| {
                            act_add_s(SidebarAction::OpenOnboard, w, cx);
                        })
                        .into_any_element()],
                    ))
                    .when(props.servers_expanded, |col| {
                        col.child(
                            div()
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
                                    let dot_color = if !is_node {
                                        theme::ink_muted()
                                    } else if online {
                                        theme::ready()
                                    } else {
                                        theme::waiting()
                                    };
                                    let badge = if !is_node {
                                        "SSH".to_string()
                                    } else if is_active {
                                        props
                                            .active_latency_ms
                                            .map(|ms| format!("{ms}ms"))
                                            .unwrap_or_else(|| format!("{count}"))
                                    } else {
                                        format!("{count}")
                                    };
                                    let host = srv.host.clone();
                                    let act = on_action.clone();

                                    div()
                                        .id(SharedString::from(format!("srv-row-{idx}")))
                                        .h(theme::s(25.0))
                                        .mx(theme::s(6.0))
                                        .px(theme::s(8.0))
                                        .rounded(theme::s(6.0))
                                        .bg(if is_active {
                                            theme::bg_list_active()
                                        } else {
                                            theme::bg_rail()
                                        })
                                        .hover(|s| {
                                            if is_active {
                                                s.bg(theme::bg_list_active())
                                            } else {
                                                s.bg(theme::bg_elevated())
                                            }
                                        })
                                        .active(|s| s.opacity(0.82))
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(theme::s(6.0))
                                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                            act(SidebarAction::SelectServer(host.clone()), w, cx);
                                        })
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(theme::s(6.0))
                                                .overflow_hidden()
                                                .child(icons::icon(
                                                    icons::SERVER,
                                                    13.5,
                                                    if is_active {
                                                        theme::ink_bright()
                                                    } else {
                                                        theme::ink_secondary()
                                                    },
                                                ))
                                                .child(
                                                    div()
                                                        .w(theme::s(6.0))
                                                        .h(theme::s(6.0))
                                                        .rounded(theme::s(3.0))
                                                        .flex_shrink_0()
                                                        .bg(dot_color),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .whitespace_nowrap()
                                                        .text_size(theme::st(12.5))
                                                        .text_color(if is_active {
                                                            theme::ink_bright()
                                                        } else {
                                                            theme::ink_primary()
                                                        })
                                                        .overflow_hidden()
                                                        .child(SharedString::from(
                                                            srv.host.clone(),
                                                        )),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .whitespace_nowrap()
                                                .font_family(theme::mono_font_family())
                                                .text_size(theme::st(10.0))
                                                .text_color(if is_active {
                                                    theme::ink_primary()
                                                } else {
                                                    theme::ink_muted()
                                                })
                                                .child(SharedString::from(badge)),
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
                let block = div()
                    .flex()
                    .flex_col()
                    .child(section_header(
                        SidebarSection::Personal,
                        "SESSIONS".into(),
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
                        vec![sidebar_mini_btn(icons::ADD, false, move |w, cx| {
                            act_add_s(SidebarAction::NewSession, w, cx);
                        })
                        .into_any_element()],
                    ))
                    .when(props.personal_expanded, |col| {
                        col.child(
                            div()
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
                                            .child("No active sessions"),
                                    )
                                })
                                .children(personal.iter().map(|s| {
                                    render_session_row(
                                        s,
                                        props.active_session_id == Some(s.id.as_str()),
                                        8.0,
                                        on_action.clone(),
                                    )
                                })),
                        )
                    })
                    .when(!team_groups.is_empty(), |col| {
                        col.child(section_header(
                            SidebarSection::Team,
                            "TEAM SESSIONS".into(),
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
                                    .py(theme::s(3.0))
                                    .flex()
                                    .flex_col()
                                    .gap(theme::s(1.0))
                                    .children(team_groups.iter().map(|(worker, list)| {
                                        div()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .h(theme::s(22.0))
                                                    .pl(theme::s(14.0))
                                                    .pr(theme::s(10.0))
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
                                                render_session_row(
                                                    s,
                                                    props.active_session_id == Some(s.id.as_str()),
                                                    16.0,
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
                let act_tog = on_action.clone();
                let act_reord = on_action.clone();
                let act_up = on_action.clone();
                let act_hid = on_action.clone();
                let act_ref = on_action.clone();
                let act_col = on_action.clone();
                let act_drop_root = on_action.clone();
                let up_target = parent_path.clone();
                let drop_root_dir = root_path.clone();

                let block = div()
                    .flex()
                    .flex_col()
                    .child(section_header(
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
                        vec![
                            sidebar_mini_btn(icons::ARROW_UP, false, move |w, cx| {
                                act_up(SidebarAction::SetTreeRoot(up_target.clone()), w, cx);
                            })
                            .into_any_element(),
                            sidebar_mini_btn(icons::EYE, tree.show_hidden, move |w, cx| {
                                act_hid(SidebarAction::ToggleTreeHidden, w, cx);
                            })
                            .into_any_element(),
                            sidebar_mini_btn(icons::REFRESH, false, move |w, cx| {
                                act_ref(SidebarAction::RefreshTree, w, cx);
                            })
                            .into_any_element(),
                            sidebar_mini_btn(icons::COLLAPSE_ALL, false, move |w, cx| {
                                act_col(SidebarAction::CollapseAllTree, w, cx);
                            })
                            .into_any_element(),
                        ],
                    ))
                    .when(props.files_expanded, |c| {
                        let crumbs_c = crumbs.clone();
                        let vis_c = visible_tree.clone();
                        let anim_id = tree_anim_id.clone();
                        c.child(
                            div()
                                .flex_1()
                                .pb(theme::s(10.0))
                                .flex()
                                .flex_col()
                                .on_drop(move |paths: &ExternalPaths, w, cx| {
                                    act_drop_root(
                                        SidebarAction::DropFiles(
                                            paths.paths().to_vec(),
                                            drop_root_dir.clone(),
                                        ),
                                        w,
                                        cx,
                                    );
                                })
                                .child(
                                    div()
                                        .h(theme::s(20.0))
                                        .px(theme::s(12.0))
                                        .mb(theme::s(2.0))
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
                                                            .text_size(theme::st(9.5))
                                                            .text_color(theme::ink_muted())
                                                            .child("/")
                                                            .into_any_element(),
                                                    );
                                                }
                                                items.push(
                                                    div()
                                                        .px(theme::s(3.0))
                                                        .rounded(theme::s(3.0))
                                                        .hover(|s| {
                                                            s.bg(theme::bg_elevated())
                                                                .text_color(theme::ink_primary())
                                                        })
                                                        .cursor_pointer()
                                                        .font_family(theme::mono_font_family())
                                                        .text_size(theme::st(10.0))
                                                        .text_color(theme::ink_muted())
                                                        .whitespace_nowrap()
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            move |_, w, cx| {
                                                                cx.stop_propagation();
                                                                cb(
                                                                    SidebarAction::SetTreeRoot(
                                                                        full_p.clone(),
                                                                    ),
                                                                    w,
                                                                    cx,
                                                                );
                                                            },
                                                        )
                                                        .child(SharedString::from(seg))
                                                        .into_any_element(),
                                                );
                                                items
                                            },
                                        )),
                                )
                                .when_some(tree.error.clone(), |el, err| {
                                    el.child(
                                        div()
                                            .mx(theme::s(8.0))
                                            .my(theme::s(3.0))
                                            .px(theme::s(8.0))
                                            .py(theme::s(4.0))
                                            .rounded(theme::s(5.0))
                                            .bg(theme::danger_tint())
                                            .text_size(theme::st(10.5))
                                            .text_color(theme::danger())
                                            .child(SharedString::from(err)),
                                    )
                                })
                                .when(tree.is_root_loading() && vis_c.is_empty(), |el| {
                                    el.child(
                                        div()
                                            .pl(theme::s(18.0))
                                            .py(theme::s(6.0))
                                            .text_size(theme::st(11.5))
                                            .text_color(theme::ink_muted())
                                            .child("Loading workspace..."),
                                    )
                                })
                                .when(
                                    !tree.is_root_loading()
                                        && vis_c.is_empty()
                                        && tree.error.is_none(),
                                    |el| {
                                        el.child(
                                            div()
                                                .pl(theme::s(18.0))
                                                .py(theme::s(6.0))
                                                .text_size(theme::st(11.5))
                                                .text_color(theme::ink_muted())
                                                .child("Empty folder · drop files to upload"),
                                        )
                                    },
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .children(vis_c.into_iter().enumerate().map(
                                            |(ridx, row)| {
                                                let is_sel = tree.selected.as_deref()
                                                    == Some(row.path.as_str());
                                                render_tree_row(
                                                    ridx,
                                                    row,
                                                    is_sel,
                                                    on_action.clone(),
                                                )
                                            },
                                        ))
                                        .with_animation(
                                            anim_id,
                                            Animation::new(Duration::from_millis(130))
                                                .with_easing(theme::ease_out_cubic),
                                            |el, delta| el.opacity(0.65 + 0.35 * delta),
                                        ),
                                ),
                        )
                    });
                rendered_sections.push(block.into_any_element());
            }
            SidebarSection::Team => {}
        }
    }

    div()
        .w(px(props.width_px))
        .h_full()
        .bg(theme::bg_rail())
        .when(!props.docked_right, |el| el.border_r_1())
        .when(props.docked_right, |el| el.border_l_1())
        .border_color(theme::border_subtle())
        .flex()
        .flex_col()
        .overflow_hidden()
        // Draggable Explorer Header — drag to opposite window edge to dock Left <-> Right!
        .child(
            div()
                .id("explorer-drag-hdr")
                .h(theme::s(36.0))
                .pl(theme::s(14.0))
                .pr(theme::s(8.0))
                .cursor(CursorStyle::OpenHand)
                .on_drag(DragSidebar, |_, _, _, cx| {
                    cx.new(|_| DragGhost {
                        icon: icons::FILES,
                        label: "Explorer Sidebar".into(),
                    })
                })
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::s(5.0))
                        .child(
                            div()
                                .text_size(theme::st(11.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme::ink_secondary())
                                .child("EXPLORER"),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::s(2.0))
                        .child(sidebar_icon_btn(icons::ADD, false, move |w, cx| {
                            act_new(SidebarAction::NewSession, w, cx);
                        }))
                        .child(sidebar_icon_btn(icons::PLUG, false, move |w, cx| {
                            act_add(SidebarAction::OpenOnboard, w, cx);
                        })),
                ),
        )
        // Scrollable Explorer Body with draggable sections
        .child(
            div()
                .id("sidebar-scroll")
                .flex_1()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .children(rendered_sections),
        )
        .into_any_element()
}

fn render_tree_row(
    idx: usize,
    row: file_tree::VisibleTreeRow,
    is_selected: bool,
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
    let grp = SharedString::from(format!("ft-grp-{idx}"));
    let hover_bg = if is_selected {
        theme::bg_list_active()
    } else {
        theme::bg_elevated()
    };

    let act_click = on_action.clone();
    let act_drop = on_action.clone();
    let act_dl = on_action.clone();
    let act_del = on_action.clone();
    let act_ins = on_action.clone();
    let act_root = on_action;

    let path_click = row.path.clone();
    let path_drop = if row.is_dir {
        row.path.clone()
    } else {
        row.parent_dir.clone()
    };
    let path_dl = row.path.clone();
    let path_del = row.path.clone();
    let path_ins = row.path.clone();
    let path_root = row.path.clone();
    let is_dir = row.is_dir;

    div()
        .id(SharedString::from(format!("ft-row-{idx}")))
        .group(grp.clone())
        .relative()
        .h(theme::s(23.0))
        .mx(theme::s(6.0))
        .pl(theme::s(4.0))
        .pr(theme::s(6.0))
        .rounded(theme::s(5.0))
        .bg(if is_selected {
            theme::bg_list_active()
        } else {
            theme::bg_rail()
        })
        .hover(|s| {
            if is_selected {
                s.bg(theme::bg_list_active())
            } else {
                s.bg(theme::bg_elevated())
            }
        })
        .active(|s| s.opacity(0.84))
        .cursor_pointer()
        .flex()
        .items_center()
        .on_drop(move |paths: &ExternalPaths, w, cx| {
            cx.stop_propagation();
            act_drop(
                SidebarAction::DropFiles(paths.paths().to_vec(), path_drop.clone()),
                w,
                cx,
            );
        })
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            if is_dir {
                act_click(SidebarAction::ToggleTreeDir(path_click.clone()), w, cx);
            } else {
                act_click(SidebarAction::OpenFile(path_click.clone(), false), w, cx);
            }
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
                    div()
                        .w(theme::s(5.0))
                        .h(theme::s(5.0))
                        .rounded(theme::s(3.0))
                        .bg(theme::accent())
                        .with_animation(
                            SharedString::from(format!("ft-load-{idx}")),
                            Animation::new(Duration::from_millis(850))
                                .repeat()
                                .with_easing(gpui::pulsating_between(0.3, 1.0)),
                            |el, d| el.opacity(d),
                        )
                        .into_any_element()
                } else {
                    icons::icon(
                        if row.is_expanded {
                            icons::CHEVRON_DOWN
                        } else {
                            icons::CHEVRON_RIGHT
                        },
                        12.5,
                        if is_selected {
                            theme::ink_bright()
                        } else {
                            theme::ink_muted()
                        },
                    )
                    .into_any_element()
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
                .overflow_hidden()
                .whitespace_nowrap()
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
                .child(SharedString::from(row.name)),
        )
        // Hover-revealed inline row actions (Download, Insert Path, Delete / Open as Root)
        .child(
            div()
                .absolute()
                .right(theme::s(3.0))
                .top_0()
                .bottom_0()
                .pl(theme::s(6.0))
                .rounded_r(theme::s(5.0))
                .bg(hover_bg)
                .invisible()
                .group_hover(grp, |s| s.visible())
                .flex()
                .items_center()
                .gap(theme::s(1.0))
                .when(!row.is_dir, |actions| {
                    actions.child(row_action_btn(
                        icons::CLOUD_DOWNLOAD,
                        theme::accent_link(),
                        move |w, cx| {
                            act_dl(SidebarAction::DownloadFile(path_dl.clone()), w, cx);
                        },
                    ))
                })
                .when(row.is_dir, |actions| {
                    actions.child(row_action_btn(
                        icons::FOLDER_OPENED,
                        theme::folder_tint(),
                        move |w, cx| {
                            act_root(SidebarAction::SetTreeRoot(path_root.clone()), w, cx);
                        },
                    ))
                })
                .child(row_action_btn(
                    icons::ADD,
                    theme::ink_secondary(),
                    move |w, cx| {
                        act_ins(SidebarAction::InsertPath(path_ins.clone()), w, cx);
                    },
                ))
                .when(!row.is_dir, |actions| {
                    actions.child(
                        div()
                            .w(theme::s(19.0))
                            .h(theme::s(19.0))
                            .rounded(theme::s(4.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(|s| s.bg(theme::danger_tint()))
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                cx.stop_propagation();
                                act_del(SidebarAction::DeleteFile(path_del.clone()), w, cx);
                            })
                            .child(icons::icon(icons::TRASH, 11.5, theme::ink_muted())),
                    )
                }),
        )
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
    icon_path: &'static str,
    color: gpui::Rgba,
    on_click: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .w(theme::s(19.0))
        .h(theme::s(19.0))
        .rounded(theme::s(4.0))
        .flex()
        .items_center()
        .justify_center()
        .hover(|s| s.bg(theme::bg_input()))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
        })
        .child(icons::icon(icon_path, 12.0, color))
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
) -> impl IntoElement {
    let drag_title = title.clone();
    let drag_icon = match section {
        SidebarSection::Servers => icons::SERVER,
        SidebarSection::Personal | SidebarSection::Team => icons::TERMINAL,
        SidebarSection::Files => icons::FOLDER_OPENED,
    };

    div()
        .id(SharedString::from(format!("sec-hdr-{}", section.key())))
        .h(theme::s(24.0))
        .pl(theme::s(6.0))
        .pr(theme::s(6.0))
        .when(top_border, |el| {
            el.border_t_1().border_color(theme::border_subtle())
        })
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
                .child(icons::icon(
                    if expanded {
                        icons::CHEVRON_DOWN
                    } else {
                        icons::CHEVRON_RIGHT
                    },
                    13.5,
                    theme::ink_primary(),
                ))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_size(theme::st(11.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(theme::ink_primary())
                        .child(SharedString::from(title)),
                )
                .when_some(count, |el, n| {
                    el.child(
                        div()
                            .ml(theme::s(2.0))
                            .px(theme::s(5.0))
                            .h(theme::s(15.0))
                            .rounded(theme::s(8.0))
                            .bg(theme::bg_badge())
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .text_size(theme::st(9.5))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(theme::ink_bright())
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
                    .children(actions),
            )
        })
}

fn sidebar_mini_btn(
    icon_path: &'static str,
    active: bool,
    on_click: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .w(theme::s(20.0))
        .h(theme::s(20.0))
        .rounded(theme::s(4.0))
        .bg(if active {
            theme::bg_input()
        } else {
            theme::bg_rail()
        })
        .flex()
        .items_center()
        .justify_center()
        .hover(|s| s.bg(theme::bg_input()))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
        })
        .child(icons::icon(
            icon_path,
            13.0,
            if active {
                theme::accent_link()
            } else {
                theme::ink_secondary()
            },
        ))
}

fn sidebar_icon_btn(
    icon_path: &'static str,
    active: bool,
    on_click: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .w(theme::s(23.0))
        .h(theme::s(23.0))
        .rounded(theme::s(5.0))
        .bg(if active {
            theme::bg_elevated()
        } else {
            theme::bg_rail()
        })
        .flex()
        .items_center()
        .justify_center()
        .hover(|s| s.bg(theme::bg_elevated()))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
        })
        .child(icons::icon(icon_path, 14.5, theme::ink_primary()))
}

fn render_session_row(
    s: &SessionInfo,
    is_active: bool,
    pad_left: f32,
    on_action: impl Fn(SidebarAction, &mut Window, &mut gpui::App) + 'static + Clone,
) -> impl IntoElement {
    let dot = if s.exited {
        theme::ink_muted()
    } else if s.waiting {
        theme::waiting()
    } else {
        theme::ready()
    };
    let id_open = s.id.clone();
    let id_ren = s.id.clone();
    let cur_name = s.name.clone();
    let id_close = s.id.clone();
    let title = s.display_title();
    let sub = format!("{} · {}", s.agent, s.short_dir());
    let group_id = SharedString::from(format!("srow-grp-{}", s.id));
    let hover_bg = if is_active {
        theme::bg_list_active()
    } else {
        theme::bg_elevated()
    };
    let act_open = on_action.clone();
    let act_ren = on_action.clone();
    let act_cls = on_action;

    div()
        .id(SharedString::from(format!("srow-{}", s.id)))
        .group(group_id.clone())
        .relative()
        .mx(theme::s(6.0))
        .pl(theme::s(pad_left))
        .pr(theme::s(8.0))
        .py(theme::s(4.0))
        .rounded(theme::s(6.0))
        .bg(if is_active {
            theme::bg_list_active()
        } else {
            theme::bg_rail()
        })
        .hover(|el| {
            if is_active {
                el.bg(theme::bg_list_active())
            } else {
                el.bg(theme::bg_elevated())
            }
        })
        .active(|el| el.opacity(0.84))
        .cursor_pointer()
        .flex()
        .items_center()
        .gap(theme::s(6.0))
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            act_open(SidebarAction::OpenSession(id_open.clone()), w, cx);
        })
        .child(icons::icon(
            icons::TERMINAL,
            13.5,
            if is_active {
                theme::ink_bright()
            } else {
                theme::ink_secondary()
            },
        ))
        .child(
            div()
                .w(theme::s(6.0))
                .h(theme::s(6.0))
                .rounded(theme::s(3.0))
                .flex_shrink_0()
                .bg(dot),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(
                    div()
                        .whitespace_nowrap()
                        .text_size(theme::st(12.5))
                        .text_color(if is_active {
                            theme::ink_bright()
                        } else {
                            theme::ink_primary()
                        })
                        .overflow_hidden()
                        .child(SharedString::from(title)),
                )
                .child(
                    div()
                        .whitespace_nowrap()
                        .font_family(theme::mono_font_family())
                        .text_size(theme::st(10.0))
                        .text_color(if is_active {
                            theme::ink_primary()
                        } else {
                            theme::ink_muted()
                        })
                        .overflow_hidden()
                        .child(SharedString::from(sub)),
                ),
        )
        .child(
            div()
                .absolute()
                .right(theme::s(4.0))
                .top_0()
                .bottom_0()
                .pl(theme::s(6.0))
                .rounded_r(theme::s(6.0))
                .bg(hover_bg)
                .invisible()
                .group_hover(group_id, |s| s.visible())
                .flex()
                .items_center()
                .gap(theme::s(2.0))
                .child(
                    div()
                        .w(theme::s(20.0))
                        .h(theme::s(20.0))
                        .rounded(theme::s(4.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover(|el| el.bg(theme::bg_input()))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            cx.stop_propagation();
                            act_ren(
                                SidebarAction::RenameSession(id_ren.clone(), cur_name.clone()),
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
                .child(
                    div()
                        .w(theme::s(20.0))
                        .h(theme::s(20.0))
                        .rounded(theme::s(4.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover(|el| el.bg(theme::danger_tint()))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            cx.stop_propagation();
                            act_cls(SidebarAction::CloseSession(id_close.clone()), w, cx);
                        })
                        .child(icons::icon(
                            icons::CLOSE,
                            12.5,
                            if is_active {
                                theme::ink_bright()
                            } else {
                                theme::ink_primary()
                            },
                        )),
                ),
        )
}
