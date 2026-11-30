use gpui::{div, prelude::*, px, AnyElement, ExternalPaths, MouseButton, SharedString, Window};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use crate::client::{FileListing, SessionInfo};
use crate::config::Server;
use crate::icons;
use crate::theme;

#[derive(Debug, Clone, Copy)]
pub enum SidebarSection {
    Servers,
    Personal,
    Team,
    Files,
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
    pub files_loading: bool,
    pub files_listing: Option<&'a FileListing>,
    pub ui_scale: f32,
}

pub fn render_srv_mark(size_px: f32, color: gpui::Rgba) -> impl IntoElement {
    icons::icon(icons::SRV_MARK, size_px, color)
}

#[allow(clippy::too_many_arguments)]
pub fn render_sidebar(
    props: SidebarProps<'_>,
    on_select_server: impl Fn(String, &mut Window, &mut gpui::App) + 'static + Clone,
    on_open_onboard: impl Fn(&mut Window, &mut gpui::App) + 'static + Clone,
    on_open_session: impl Fn(String, &mut Window, &mut gpui::App) + 'static + Clone,
    on_rename_session: impl Fn(String, String, &mut Window, &mut gpui::App) + 'static + Clone,
    on_close_session: impl Fn(String, &mut Window, &mut gpui::App) + 'static + Clone,
    on_new_session: impl Fn(&mut Window, &mut gpui::App) + 'static + Clone,
    on_toggle_section: impl Fn(SidebarSection, &mut Window, &mut gpui::App) + 'static + Clone,
    on_nav_dir: impl Fn(String, &mut Window, &mut gpui::App) + 'static + Clone,
    on_open_file: impl Fn(String, bool, &mut Window, &mut gpui::App) + 'static + Clone,
    on_download_file: impl Fn(String, &mut Window, &mut gpui::App) + 'static + Clone,
    on_drop_files: impl Fn(Vec<PathBuf>, String, &mut Window, &mut gpui::App) + 'static + Clone,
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

    let add_srv_hdr = on_open_onboard.clone();
    let new_sess_hdr = on_new_session.clone();
    let tog_srv = on_toggle_section.clone();
    let tog_pers = on_toggle_section.clone();
    let tog_team = on_toggle_section.clone();
    let tog_files = on_toggle_section.clone();
    let sc = props.ui_scale;
    let cur_file_dir = props
        .files_listing
        .map(|l| l.path.clone())
        .unwrap_or_else(|| "~".into());
    let parent_file_dir = props
        .files_listing
        .map(|l| l.parent.clone())
        .unwrap_or_else(|| "~".into());
    let file_entries = props
        .files_listing
        .map(|l| l.entries.clone())
        .unwrap_or_default();
    let nav_up_hdr = on_nav_dir.clone();
    let drop_root_dir = cur_file_dir.clone();
    let drop_root_cb = on_drop_files.clone();

    div()
        .w(px(240.0))
        .h_full()
        .bg(theme::bg_rail())
        .border_r_1()
        .border_color(theme::border_subtle())
        .flex()
        .flex_col()
        .overflow_hidden()
        // VS Code Primary Side Bar Header (35px)
        .child(
            div()
                .h(px(35.0))
                .pl(px(16.0))
                .pr(px(8.0))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(gpui::FontWeight::NORMAL)
                        .text_color(theme::ink_primary())
                        .child("EXPLORER"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(2.0))
                        .child(sidebar_icon_btn(
                            icons::ADD,
                            move |w, cx| new_sess_hdr(w, cx),
                        ))
                        .child(sidebar_icon_btn(
                            icons::PLUG,
                            move |w, cx| add_srv_hdr(w, cx),
                        )),
                ),
        )
        // Collapsible sections scroll body
        .child(
            div()
                .id("sidebar-scroll")
                .flex_1()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                // Section 1: SERVERS
                .child(section_header(
                    "SERVERS",
                    Some(props.servers.len()),
                    props.servers_expanded,
                    false,
                    move |w, cx| tog_srv(SidebarSection::Servers, w, cx),
                    Some((
                        icons::ADD,
                        Box::new(move |w: &mut Window, cx: &mut gpui::App| on_open_onboard(w, cx)),
                    )),
                ))
                .when(props.servers_expanded, |col| {
                    col.child(
                        div()
                            .pb(px(4.0))
                            .flex()
                            .flex_col()
                            .children(props.servers.iter().enumerate().map(|(idx, srv)| {
                                let is_active = srv.host == props.active_server;
                                let is_node = srv.is_node();
                                let online =
                                    props.online_map.get(&srv.host).copied().unwrap_or(false);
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
                                    if let Some(ms) = props.active_latency_ms {
                                        format!("{ms}ms")
                                    } else {
                                        format!("{count}")
                                    }
                                } else {
                                    format!("{count}")
                                };
                                let host = srv.host.clone();
                                let select = on_select_server.clone();

                                div()
                                    .id(SharedString::from(format!("srv-row-{idx}")))
                                    .h(px(24.0))
                                    .pl(px(20.0))
                                    .pr(px(10.0))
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
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.0))
                                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                        select(host.clone(), w, cx);
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .overflow_hidden()
                                            .child(icons::icon(
                                                icons::SERVER,
                                                14.0,
                                                if is_active {
                                                    theme::ink_bright()
                                                } else {
                                                    theme::ink_secondary()
                                                },
                                            ))
                                            .child(
                                                div()
                                                    .w(px(6.0))
                                                    .h(px(6.0))
                                                    .rounded(px(3.0))
                                                    .flex_shrink_0()
                                                    .bg(dot_color),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .whitespace_nowrap()
                                                    .text_size(px(13.0))
                                                    .text_color(if is_active {
                                                        theme::ink_bright()
                                                    } else {
                                                        theme::ink_primary()
                                                    })
                                                    .overflow_hidden()
                                                    .child(SharedString::from(srv.host.clone())),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .whitespace_nowrap()
                                            .font_family(theme::mono_font_family())
                                            .text_size(px(10.5))
                                            .text_color(if is_active {
                                                theme::ink_primary()
                                            } else {
                                                theme::ink_muted()
                                            })
                                            .child(SharedString::from(badge)),
                                    )
                            })),
                    )
                })
                // Section 2: SESSIONS (Personal)
                .child(section_header(
                    "SESSIONS",
                    Some(personal.len()),
                    props.personal_expanded,
                    true,
                    move |w, cx| tog_pers(SidebarSection::Personal, w, cx),
                    Some((
                        icons::ADD,
                        Box::new(move |w: &mut Window, cx: &mut gpui::App| on_new_session(w, cx)),
                    )),
                ))
                .when(props.personal_expanded, |col| {
                    col.child(
                        div()
                            .pb(px(4.0))
                            .flex()
                            .flex_col()
                            .when(personal.is_empty(), |el| {
                                el.child(
                                    div()
                                        .pl(px(22.0))
                                        .py(px(6.0))
                                        .text_size(px(12.0))
                                        .text_color(theme::ink_muted())
                                        .child("No active sessions"),
                                )
                            })
                            .children(personal.iter().map(|s| {
                                render_session_row(
                                    s,
                                    props.active_session_id == Some(s.id.as_str()),
                                    20.0,
                                    on_open_session.clone(),
                                    on_rename_session.clone(),
                                    on_close_session.clone(),
                                )
                            })),
                    )
                })
                // Section 3: TEAM (when team sessions exist)
                .when(!team_groups.is_empty(), |col| {
                    col.child(section_header(
                        "TEAM SESSIONS",
                        Some(team_total),
                        props.team_expanded,
                        true,
                        move |w, cx| tog_team(SidebarSection::Team, w, cx),
                        None,
                    ))
                    .when(props.team_expanded, |c| {
                        c.child(div().pb(px(6.0)).flex().flex_col().children(
                            team_groups.into_iter().map(|(worker, list)| {
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .h(px(22.0))
                                            .pl(px(18.0))
                                            .pr(px(10.0))
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .child(icons::icon(
                                                icons::PERSON,
                                                13.0,
                                                theme::ink_muted(),
                                            ))
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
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
                                            28.0,
                                            on_open_session.clone(),
                                            on_rename_session.clone(),
                                            on_close_session.clone(),
                                        )
                                    }))
                            }),
                        ))
                    })
                })
                // Section 4: FILES (always-visible Explorer filesystem + Drag & Drop!)
                .when(props.show_files, |col| {
                    let parent_up = parent_file_dir.clone();
                    col.child(section_header(
                        "FILES",
                        Some(file_entries.len()),
                        props.files_expanded,
                        true,
                        move |w, cx| tog_files(SidebarSection::Files, w, cx),
                        Some((
                            icons::ARROW_UP,
                            Box::new(move |w: &mut Window, cx: &mut gpui::App| {
                                nav_up_hdr(parent_up.clone(), w, cx)
                            }),
                        )),
                    ))
                    .when(props.files_expanded, |c| {
                        let cur_dir_label = cur_file_dir.clone();
                        c.child(
                            div()
                                .pb(px(8.0))
                                .flex()
                                .flex_col()
                                .on_drop(move |paths: &ExternalPaths, w, cx| {
                                    drop_root_cb(paths.paths().to_vec(), drop_root_dir.clone(), w, cx);
                                })
                                .child(
                                    div()
                                        .px(px(16.0))
                                        .py(px(3.0))
                                        .font_family(theme::mono_font_family())
                                        .text_size(theme::ui_px(10.0, sc))
                                        .text_color(theme::ink_muted())
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .child(SharedString::from(format!(
                                            "{cur_dir_label}  (drop files)"
                                        ))),
                                )
                                .when(props.files_loading, |el| {
                                    el.child(
                                        div()
                                            .pl(px(20.0))
                                            .py(px(4.0))
                                            .text_size(theme::ui_px(11.5, sc))
                                            .text_color(theme::ink_muted())
                                            .child("Loading files..."),
                                    )
                                })
                                .children(file_entries.into_iter().enumerate().map(|(fidx, entry)| {
                                    let full = if cur_file_dir.ends_with('/') {
                                        format!("{}{}", cur_file_dir, entry.name)
                                    } else {
                                        format!("{}/{}", cur_file_dir, entry.name)
                                    };
                                    let nav = on_nav_dir.clone();
                                    let open_ed = on_open_file.clone();
                                    let open_side = on_open_file.clone();
                                    let dl = on_download_file.clone();
                                    let drop_sub = on_drop_files.clone();
                                    let p_click = full.clone();
                                    let p_side = full.clone();
                                    let p_dl = full.clone();
                                    let p_drop = if entry.is_dir {
                                        full
                                    } else {
                                        cur_file_dir.clone()
                                    };
                                    let is_dir = entry.is_dir;
                                    let grp = SharedString::from(format!("sb-fgrp-{fidx}"));

                                    div()
                                        .id(SharedString::from(format!("sb-file-{fidx}")))
                                        .group(grp.clone())
                                        .relative()
                                        .h(px((22.0 * sc).clamp(18.0, 28.0)))
                                        .pl(px(18.0))
                                        .pr(px(6.0))
                                        .hover(|s| s.bg(theme::bg_elevated()))
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .on_drop(move |paths: &ExternalPaths, w, cx| {
                                            cx.stop_propagation();
                                            drop_sub(paths.paths().to_vec(), p_drop.clone(), w, cx);
                                        })
                                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                            cx.stop_propagation();
                                            if is_dir {
                                                nav(p_click.clone(), w, cx);
                                            } else {
                                                open_ed(p_click.clone(), false, w, cx);
                                            }
                                        })
                                        .child(icons::icon(
                                            if is_dir { icons::FOLDER } else { icons::FILE },
                                            13.0,
                                            if is_dir {
                                                theme::folder_tint()
                                            } else {
                                                theme::ink_secondary()
                                            },
                                        ))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .text_size(theme::ui_px(12.0, sc))
                                                .text_color(if is_dir {
                                                    theme::ink_primary()
                                                } else {
                                                    theme::ink_secondary()
                                                })
                                                .child(SharedString::from(entry.name)),
                                        )
                                        .when(!is_dir, |row| {
                                            row.child(
                                                div()
                                                    .absolute()
                                                    .right(px(4.0))
                                                    .top_0()
                                                    .bottom_0()
                                                    .pl(px(4.0))
                                                    .bg(theme::bg_elevated())
                                                    .invisible()
                                                    .group_hover(grp, |s| s.visible())
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(2.0))
                                                    .child(
                                                        div()
                                                            .w(px(18.0))
                                                            .h(px(18.0))
                                                            .rounded(px(3.0))
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .hover(|s| s.bg(theme::bg_input()))
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                move |_, w, cx| {
                                                                    cx.stop_propagation();
                                                                    open_side(p_side.clone(), true, w, cx);
                                                                },
                                                            )
                                                            .child(icons::icon(
                                                                icons::SPLIT_HORIZONTAL,
                                                                11.5,
                                                                theme::ink_primary(),
                                                            )),
                                                    )
                                                    .child(
                                                        div()
                                                            .w(px(18.0))
                                                            .h(px(18.0))
                                                            .rounded(px(3.0))
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .hover(|s| s.bg(theme::bg_input()))
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                move |_, w, cx| {
                                                                    cx.stop_propagation();
                                                                    dl(p_dl.clone(), w, cx);
                                                                },
                                                            )
                                                            .child(icons::icon(
                                                                icons::CLOUD_DOWNLOAD,
                                                                12.0,
                                                                theme::accent_link(),
                                                            )),
                                                    ),
                                            )
                                        })
                                })),
                        )
                    })
                }),
        )
        .into_any_element()
}

fn section_header(
    title: &'static str,
    count: Option<usize>,
    expanded: bool,
    top_border: bool,
    on_toggle: impl Fn(&mut Window, &mut gpui::App) + 'static,
    action: Option<(&'static str, Box<dyn Fn(&mut Window, &mut gpui::App)>)>,
) -> impl IntoElement {
    div()
        .h(px(22.0))
        .pl(px(4.0))
        .pr(px(6.0))
        .when(top_border, |el| {
            el.border_t_1().border_color(theme::border_subtle())
        })
        .bg(theme::bg_rail())
        .hover(|s| s.bg(theme::bg_elevated()))
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_between()
        .on_mouse_down(MouseButton::Left, move |_, w, cx| on_toggle(w, cx))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .child(icons::icon(
                    if expanded {
                        icons::CHEVRON_DOWN
                    } else {
                        icons::CHEVRON_RIGHT
                    },
                    14.0,
                    theme::ink_primary(),
                ))
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(theme::ink_primary())
                        .child(title),
                )
                .when_some(count, |el, n| {
                    el.child(
                        div()
                            .ml(px(3.0))
                            .px(px(5.0))
                            .h(px(15.0))
                            .rounded(px(8.0))
                            .bg(theme::bg_badge())
                            .flex()
                            .items_center()
                            .text_size(px(10.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(theme::ink_bright())
                            .child(SharedString::from(n.to_string())),
                    )
                }),
        )
        .when_some(action, |el, (icon_path, cb)| {
            el.child(
                div()
                    .w(px(20.0))
                    .h(px(20.0))
                    .rounded(px(4.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(theme::bg_input()))
                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                        cx.stop_propagation();
                        cb(w, cx);
                    })
                    .child(icons::icon(icon_path, 14.0, theme::ink_primary())),
            )
        })
}

fn sidebar_icon_btn(
    icon_path: &'static str,
    on_click: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .w(px(22.0))
        .h(px(22.0))
        .rounded(px(4.0))
        .flex()
        .items_center()
        .justify_center()
        .hover(|s| s.bg(theme::bg_elevated()))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
        })
        .child(icons::icon(icon_path, 15.0, theme::ink_primary()))
}

fn render_session_row(
    s: &SessionInfo,
    is_active: bool,
    indent_px: f32,
    on_open: impl Fn(String, &mut Window, &mut gpui::App) + 'static,
    on_rename: impl Fn(String, String, &mut Window, &mut gpui::App) + 'static,
    on_close: impl Fn(String, &mut Window, &mut gpui::App) + 'static,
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

    div()
        .id(SharedString::from(format!("srow-{}", s.id)))
        .group(group_id.clone())
        .relative()
        .pl(px(indent_px))
        .pr(px(10.0))
        .py(px(3.5))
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
        .cursor_pointer()
        .flex()
        .items_center()
        .gap(px(6.0))
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            on_open(id_open.clone(), w, cx);
        })
        .child(icons::icon(
            icons::TERMINAL,
            14.0,
            if is_active {
                theme::ink_bright()
            } else {
                theme::ink_secondary()
            },
        ))
        .child(
            div()
                .w(px(6.0))
                .h(px(6.0))
                .rounded(px(3.0))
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
                        .text_size(px(12.5))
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
                        .text_size(px(10.5))
                        .text_color(if is_active {
                            theme::ink_primary()
                        } else {
                            theme::ink_muted()
                        })
                        .overflow_hidden()
                        .child(SharedString::from(sub)),
                ),
        )
        // VS Code Explorer inline row actions: revealed cleanly on hover without chopping subtitles at rest
        .child(
            div()
                .absolute()
                .right(px(6.0))
                .top_0()
                .bottom_0()
                .pl(px(6.0))
                .bg(hover_bg)
                .invisible()
                .group_hover(group_id, |s| s.visible())
                .flex()
                .items_center()
                .gap(px(2.0))
                .child(
                    div()
                        .w(px(20.0))
                        .h(px(20.0))
                        .rounded(px(4.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover(|el| el.bg(theme::bg_input()))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            cx.stop_propagation();
                            on_rename(id_ren.clone(), cur_name.clone(), w, cx);
                        })
                        .child(icons::icon(
                            icons::EDIT,
                            13.0,
                            if is_active {
                                theme::ink_bright()
                            } else {
                                theme::ink_primary()
                            },
                        )),
                )
                .child(
                    div()
                        .w(px(20.0))
                        .h(px(20.0))
                        .rounded(px(4.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover(|el| el.bg(theme::danger_tint()))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            cx.stop_propagation();
                            on_close(id_close.clone(), w, cx);
                        })
                        .child(icons::icon(
                            icons::CLOSE,
                            13.0,
                            if is_active {
                                theme::ink_bright()
                            } else {
                                theme::ink_primary()
                            },
                        )),
                ),
        )
}
