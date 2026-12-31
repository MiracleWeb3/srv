use gpui::{
    canvas, div, fill, point, prelude::*, px, size, Animation, AnyElement, Bounds, Context, Entity,
    MouseButton, SharedString, Window,
};
use qrcode::{Color as QrColor, QrCode};
use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

use crate::client::{AccessRequest, FolderListing, GrantView, SessionInfo};
use crate::config::Server;
use crate::icons;
use crate::theme;
use crate::views::text_input::TextInput;
use crate::views::tooltip;
use crate::views::ui;

pub struct AccessModalState {
    pub open: bool,
    pub editing_id: Option<String>,
    pub id_input: Entity<TextInput>,
    pub label_input: Entity<TextInput>,
    pub max_sessions_input: Entity<TextInput>,
    pub memory_mb_input: Entity<TextInput>,
    pub cpu_percent_input: Entity<TextInput>,
    pub dir_input: Entity<TextInput>,
    pub full_access: bool,
    pub read_only: bool,
    pub allow_shell: bool,
    pub allow_desktop: bool,
    pub allow_web: bool,
    pub all_agents: bool,
    pub selected_agents: BTreeSet<String>,
    pub allowed_dirs: Vec<String>,
    pub target_servers: BTreeSet<String>,
    pub folder_picker_open: bool,
    pub folder_listing: Option<FolderListing>,
    pub show_advanced: bool,
    pub error: Option<String>,
    pub saving: bool,
}

impl AccessModalState {
    pub fn new(cx: &mut Context<crate::views::workspace::Workspace>) -> Self {
        Self {
            open: false,
            editing_id: None,
            id_input: cx.new(|cx| TextInput::new("worker-id (lowercase, a-z0-9_-)", cx).with_monospace(true)),
            label_input: cx.new(|cx| TextInput::new("Display Name (e.g. Alex Backend)", cx)),
            max_sessions_input: cx.new(|cx| TextInput::new("4", cx).with_value("4").with_monospace(true)),
            memory_mb_input: cx.new(|cx| TextInput::new("4096", cx).with_value("4096").with_monospace(true)),
            cpu_percent_input: cx.new(|cx| TextInput::new("200", cx).with_value("200").with_monospace(true)),
            dir_input: cx.new(|cx| TextInput::new("/path/to/project", cx).with_monospace(true)),
            full_access: false,
            read_only: false,
            allow_shell: false,
            allow_desktop: true,
            allow_web: true,
            all_agents: true,
            selected_agents: BTreeSet::new(),
            allowed_dirs: Vec::new(),
            target_servers: BTreeSet::new(),
            folder_picker_open: false,
            folder_listing: None,
            show_advanced: false,
            error: None,
            saving: false,
        }
    }

    pub fn load_from_grant(
        &mut self,
        grant: &GrantView,
        is_clone: bool,
        server_host: &str,
        cx: &mut gpui::App,
    ) {
        self.open = true;
        self.editing_id = if is_clone { None } else { Some(grant.id.clone()) };
        let id_val = if is_clone {
            format!("{}-2", grant.id)
        } else {
            grant.id.clone()
        };
        self.id_input.update(cx, |i, cx| i.set_value(id_val, cx));
        self.label_input
            .update(cx, |i, cx| i.set_value(grant.label.clone(), cx));
        self.max_sessions_input.update(cx, |i, cx| {
            i.set_value(
                if grant.max_sessions > 0 {
                    grant.max_sessions.to_string()
                } else {
                    "4".into()
                },
                cx,
            )
        });
        self.memory_mb_input.update(cx, |i, cx| {
            i.set_value(
                if grant.memory_mb > 0 {
                    grant.memory_mb.to_string()
                } else {
                    "4096".into()
                },
                cx,
            )
        });
        self.cpu_percent_input.update(cx, |i, cx| {
            i.set_value(
                if grant.cpu_percent > 0 {
                    grant.cpu_percent.to_string()
                } else {
                    "200".into()
                },
                cx,
            )
        });
        self.full_access = grant.full_access;
        self.read_only = grant.read_only;
        self.allow_shell = grant.allow_shell;
        self.allow_desktop = grant.allow_desktop;
        self.allow_web = grant.allow_web;
        match &grant.allowed_agents {
            None => {
                self.all_agents = true;
                self.selected_agents.clear();
            }
            Some(list) => {
                self.all_agents = false;
                self.selected_agents = list.iter().cloned().collect();
            }
        }
        self.allowed_dirs = grant.allowed_dirs.clone();
        self.target_servers.clear();
        self.target_servers.insert(server_host.to_string());
        self.folder_picker_open = false;
        self.show_advanced = false;
        self.error = None;
        self.saving = false;
    }

    pub fn apply_preset(&mut self, preset: &str, cx: &mut gpui::App) {
        match preset {
            "root" => {
                self.full_access = true;
                self.read_only = false;
                self.allow_shell = true;
                self.allow_desktop = true;
                self.allow_web = true;
                self.all_agents = true;
                self.selected_agents.clear();
                self.allowed_dirs.clear();
                self.folder_picker_open = false;
            }
            "full" => {
                self.full_access = false;
                self.read_only = false;
                self.allow_shell = true;
                self.allow_desktop = true;
                self.allow_web = true;
                self.all_agents = true;
                self.selected_agents.clear();
                self.memory_mb_input.update(cx, |i, cx| i.set_value("4096", cx));
                self.cpu_percent_input.update(cx, |i, cx| i.set_value("200", cx));
                self.max_sessions_input.update(cx, |i, cx| i.set_value("6", cx));
            }
            "agent" => {
                self.full_access = false;
                self.read_only = false;
                self.allow_shell = false;
                self.allow_desktop = true;
                self.allow_web = true;
                self.all_agents = false;
                self.selected_agents = ["claude", "codex", "jcode"]
                    .into_iter()
                    .map(String::from)
                    .collect();
                self.memory_mb_input.update(cx, |i, cx| i.set_value("2048", cx));
                self.cpu_percent_input.update(cx, |i, cx| i.set_value("150", cx));
                self.max_sessions_input.update(cx, |i, cx| i.set_value("3", cx));
            }
            "readonly" => {
                self.full_access = false;
                self.read_only = true;
                self.allow_shell = false;
                self.allow_desktop = true;
                self.allow_web = true;
                self.all_agents = true;
                self.selected_agents.clear();
                self.memory_mb_input.update(cx, |i, cx| i.set_value("1024", cx));
                self.cpu_percent_input.update(cx, |i, cx| i.set_value("100", cx));
                self.max_sessions_input.update(cx, |i, cx| i.set_value("2", cx));
            }
            _ => {}
        }
    }
}

#[derive(Clone)]
pub enum AccessAction {
    SelectServer(String),
    Refresh,
    OpenCreate,
    OpenEdit(GrantView),
    OpenClone(GrantView),
    OpenInvite(GrantView),
    IssueInvite(String),
    RevokeDevice(String, String),
    DecideAccessRequest(String, String),
    RevokeGrantPath(String, String),
    RemoveProtectedPath(String),
    TogglePause(GrantView),
    Kick(String),
    Rotate(String),
    Delete(String),
    OpenSession(String),
    RenameSession(String, String),
    CloseSession(String),
    ToggleSessionShare(String, String, bool, bool),
}

pub fn render_access_view(
    node_servers: &[Server],
    selected_server: &str,
    grants: &[GrantView],
    sessions: &[SessionInfo],
    access_requests: &[AccessRequest],
    protected_paths: &[String],
    toast: Option<&str>,
    on_action: impl Fn(AccessAction, &mut Window, &mut gpui::App) + 'static + Clone,
) -> AnyElement {
    let pending_reqs: Vec<AccessRequest> = access_requests
        .iter()
        .filter(|r| r.status == "pending")
        .cloned()
        .collect();
    let mut sessions_by_worker: HashMap<String, Vec<SessionInfo>> = HashMap::new();
    for s in sessions {
        if !s.worker.is_empty() {
            sessions_by_worker
                .entry(s.worker.clone())
                .or_default()
                .push(s.clone());
        }
    }

    let act_create = on_action.clone();
    let act_empty_create = on_action.clone();
    let act_refresh = on_action.clone();

    div()
        .flex_1()
        .h_full()
        .bg(theme::bg_canvas())
        .flex()
        .flex_col()
        .overflow_hidden()
        // 35px VS Code Editor Header aligned with Explorer / Tab Strip
        .child(
            div()
                .h(theme::s(38.0))
                .px(theme::s(16.0))
                .border_b_1()
                .border_color(theme::border_subtle())
                .bg(theme::bg_rail())
                .flex()
                .items_center()
                .justify_between()
                .gap(theme::s(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::s(10.0))
                        .child(icons::icon(icons::SHIELD, 15.0, theme::accent_link()))
                        .child(
                            div()
                                .whitespace_nowrap()
                                .text_size(theme::st(12.5))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme::ink_bright())
                                .child("Access Control"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(theme::s(5.0))
                                .children(node_servers.iter().enumerate().map(|(sidx, srv)| {
                                    let active = srv.host == selected_server;
                                    let host = srv.host.clone();
                                    let act = on_action.clone();
                                    div()
                                        .id(SharedString::from(format!("access-srv-{sidx}")))
                                        .px(theme::s(9.0))
                                        .py(theme::s(3.0))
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
                                        .tab_index(0)
                                        .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                        .hover(|s| {
                                            if active {
                                                s.bg(theme::bg_list_active())
                                            } else {
                                                s.bg(theme::bg_input_hover())
                                            }
                                        })
                                        .active(|s| s.opacity(0.75))
                                        .whitespace_nowrap()
                                        .text_size(theme::st(11.5))
                                        .text_color(if active {
                                            theme::ink_bright()
                                        } else {
                                            theme::ink_primary()
                                        })
                                        .cursor_pointer()
                                        .on_click(move |_, w, cx| {
                                            cx.stop_propagation();
                                            act(AccessAction::SelectServer(host.clone()), w, cx);
                                        })
                                        .child(SharedString::from(srv.host.clone()))
                                })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::s(6.0))
                        .when_some(toast.map(String::from), |el, msg| {
                            let is_err = msg.to_lowercase().contains("fail")
                                || msg.to_lowercase().contains("error");
                            el.child(
                                div()
                                    .px(theme::s(9.0))
                                    .py(theme::s(3.0))
                                    .rounded(theme::s(8.0))
                                    .bg(if theme::is_light_theme() {
                                        theme::bg_surface()
                                    } else {
                                        theme::bg_elevated()
                                    })
                                    .border_1()
                                    .border_color(theme::border_strong())
                                    .flex()
                                    .items_center()
                                    .gap(theme::s(6.0))
                                    .child(
                                        div()
                                            .w(theme::s(6.0))
                                            .h(theme::s(6.0))
                                            .rounded_full()
                                            .flex_shrink_0()
                                            .bg(if is_err {
                                                theme::danger()
                                            } else {
                                                theme::ready()
                                            }),
                                    )
                                    .child(
                                        div()
                                            .whitespace_nowrap()
                                            .text_size(theme::st(11.0))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(theme::ink_bright())
                                            .child(SharedString::from(msg)),
                                    ),
                            )
                        })
                        .child(
                            div()
                                .id("access-refresh-btn")
                                .w(theme::s(26.0))
                                .h(theme::s(26.0))
                                .rounded(theme::s(6.0))
                                .tab_index(0)
                                .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                .hover(|s| s.bg(theme::bg_elevated()))
                                .active(|s| s.opacity(0.75))
                                .tooltip(tooltip::tip("Refresh workers and usage stats", None))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .on_click(move |_, w, cx| {
                                    cx.stop_propagation();
                                    act_refresh(AccessAction::Refresh, w, cx);
                                })
                                .child(icons::icon(icons::REFRESH, 14.0, theme::ink_primary())),
                        )
                        .child(
                            div()
                                .id("access-create-worker-btn")
                                .h(theme::s(25.0))
                                .px(theme::s(10.0))
                                .rounded(theme::s(6.0))
                                .bg(theme::btn_primary_bg())
                                .tab_index(0)
                                .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                .hover(|s| s.bg(theme::btn_primary_hover()))
                                .active(|s| s.opacity(0.75))
                                .flex()
                                .items_center()
                                .gap(theme::s(5.0))
                                .whitespace_nowrap()
                                .text_size(theme::st(12.0))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(theme::btn_primary_fg())
                                .cursor_pointer()
                                .on_click(move |_, w, cx| {
                                    cx.stop_propagation();
                                    act_create(AccessAction::OpenCreate, w, cx);
                                })
                                .child(icons::icon(icons::ADD, 13.0, theme::btn_primary_fg()))
                                .child("Create Worker"),
                        ),
                ),
        )
        // Worker cards body
        .child(
            div()
                .id("access-cards-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p(theme::s(16.0))
                .flex()
                .flex_col()
                .gap(theme::s(12.0))
                .when(!pending_reqs.is_empty(), |el| {
                    el.child(
                        div()
                            .p(theme::s(14.0))
                            .rounded(theme::s(10.0))
                            .bg(theme::bg_surface())
                            .border_1()
                            .border_color(theme::waiting())
                            .flex()
                            .flex_col()
                            .gap(theme::s(8.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(theme::s(8.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(theme::s(7.0))
                                            .child(icons::icon(icons::SHIELD, 14.0, theme::waiting()))
                                            .child(
                                                div()
                                                    .text_size(theme::st(12.5))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(theme::ink_bright())
                                                    .child(SharedString::from(format!(
                                                        "Pending Super Root Requests ({})",
                                                        pending_reqs.len()
                                                    ))),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_size(theme::st(11.0))
                                            .text_color(theme::ink_muted())
                                            .child("Approve View Only, Full Access, or Deny"),
                                    ),
                            )
                            .children(pending_reqs.iter().map(|req| {
                                let rid_deny = req.id.clone();
                                let rid_ro = req.id.clone();
                                let rid_full = req.id.clone();
                                let cb_deny = on_action.clone();
                                let cb_ro = on_action.clone();
                                let cb_full = on_action.clone();
                                let who = if req.grant_label.is_empty() {
                                    format!("@{}", req.grant_id)
                                } else {
                                    format!("{} (@{})", req.grant_label, req.grant_id)
                                };
                                let target_path = if req.path.is_empty() {
                                    req.protected_root.clone()
                                } else {
                                    req.path.clone()
                                };
                                div()
                                    .px(theme::s(10.0))
                                    .py(theme::s(8.0))
                                    .rounded(theme::s(8.0))
                                    .bg(theme::bg_canvas())
                                    .border_1()
                                    .border_color(theme::border_subtle())
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(theme::s(10.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(theme::s(2.0))
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .text_size(theme::st(12.0))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(theme::ink_bright())
                                                    .child(SharedString::from(who)),
                                            )
                                            .child(
                                                div()
                                                    .font_family(theme::mono_font_family())
                                                    .text_size(theme::st(11.5))
                                                    .text_color(theme::waiting())
                                                    .child(SharedString::from(target_path)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(theme::st(11.0))
                                                    .text_color(theme::ink_muted())
                                                    .child(SharedString::from(
                                                        describe_access_action(&req.action, &req.detail),
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(theme::s(6.0))
                                            .flex_shrink_0()
                                            .child(danger_btn_id(
                                                format!("sr-req-{}-deny", req.id),
                                                "Deny",
                                                Some("Block access to this protected folder"),
                                                move |w, cx| {
                                                    cb_deny(
                                                        AccessAction::DecideAccessRequest(
                                                            rid_deny.clone(),
                                                            "deny".into(),
                                                        ),
                                                        w,
                                                        cx,
                                                    );
                                                },
                                            ))
                                            .child(card_btn_id(
                                                format!("sr-req-{}-ro", req.id),
                                                "View Only",
                                                false,
                                                Some("Allow reading and browsing only"),
                                                move |w, cx| {
                                                    cb_ro(
                                                        AccessAction::DecideAccessRequest(
                                                            rid_ro.clone(),
                                                            "read_only".into(),
                                                        ),
                                                        w,
                                                        cx,
                                                    );
                                                },
                                            ))
                                            .child(card_btn_id(
                                                format!("sr-req-{}-full", req.id),
                                                "Allow Full",
                                                true,
                                                Some("Allow full read/write/session access to this folder"),
                                                move |w, cx| {
                                                    cb_full(
                                                        AccessAction::DecideAccessRequest(
                                                            rid_full.clone(),
                                                            "full".into(),
                                                        ),
                                                        w,
                                                        cx,
                                                    );
                                                },
                                            )),
                                    )
                            })),
                    )
                })
                .when(!protected_paths.is_empty(), |el| {
                    el.child(
                        div()
                            .p(theme::s(12.0))
                            .rounded(theme::s(10.0))
                            .bg(theme::bg_surface())
                            .border_1()
                            .border_color(theme::border_subtle())
                            .flex()
                            .flex_col()
                            .gap(theme::s(8.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(theme::s(8.0))
                                    .child(
                                        div()
                                            .text_size(theme::st(12.0))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(theme::ink_bright())
                                            .child("Super Root Protected Folders"),
                                    )
                                    .child(
                                        div()
                                            .text_size(theme::st(11.0))
                                            .text_color(theme::ink_muted())
                                            .child("Even Full Server teammates must request your approval here."),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(theme::s(6.0))
                                    .children(protected_paths.iter().enumerate().map(|(pi, p)| {
                                        let p_rem = p.clone();
                                        let cb_rem = on_action.clone();
                                        div()
                                            .px(theme::s(8.0))
                                            .py(theme::s(4.0))
                                            .rounded(theme::s(6.0))
                                            .bg(theme::bg_canvas())
                                            .border_1()
                                            .border_color(theme::border_strong())
                                            .flex()
                                            .items_center()
                                            .gap(theme::s(6.0))
                                            .child(
                                                div()
                                                    .font_family(theme::mono_font_family())
                                                    .text_size(theme::st(11.0))
                                                    .text_color(theme::ink_primary())
                                                    .child(SharedString::from(p.clone())),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!("sr-prot-rem-{pi}")))
                                                    .px(theme::s(4.0))
                                                    .rounded(theme::s(4.0))
                                                    .text_size(theme::st(11.0))
                                                    .text_color(theme::ink_muted())
                                                    .hover(|s| s.text_color(theme::danger()))
                                                    .cursor_pointer()
                                                    .on_click(move |_, w, cx| {
                                                        cx.stop_propagation();
                                                        cb_rem(
                                                            AccessAction::RemoveProtectedPath(
                                                                p_rem.clone(),
                                                            ),
                                                            w,
                                                            cx,
                                                        );
                                                    })
                                                    .child("×"),
                                            )
                                    })),
                            ),
                    )
                })
                .when(grants.is_empty(), |el| {
                    el.child(
                        div()
                            .p(theme::s(22.0))
                            .rounded(theme::s(10.0))
                            .bg(theme::bg_surface())
                            .border_1()
                            .border_color(theme::border_subtle())
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(theme::s(16.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(theme::s(12.0))
                                    .min_w_0()
                                    .child(icons::icon(icons::SHIELD, 20.0, theme::accent_link()))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(theme::s(3.0))
                                            .child(
                                                div()
                                                    .text_size(theme::st(13.0))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(theme::ink_bright())
                                                    .child("No worker grants on this node yet"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(theme::st(12.0))
                                                    .text_color(theme::ink_secondary())
                                                    .child("Create a worker to issue isolated team access with folder, agent, and resource limits."),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .id("access-empty-create-btn")
                                    .flex_shrink_0()
                                    .h(theme::s(28.0))
                                    .px(theme::s(12.0))
                                    .rounded(theme::s(6.0))
                                    .bg(theme::btn_primary_bg())
                                    .tab_index(0)
                                    .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                    .hover(|s| s.bg(theme::btn_primary_hover()))
                                    .active(|s| s.opacity(0.78))
                                    .flex()
                                    .items_center()
                                    .gap(theme::s(5.0))
                                    .whitespace_nowrap()
                                    .text_size(theme::st(12.0))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(theme::btn_primary_fg())
                                    .cursor_pointer()
                                    .on_click(move |_, w, cx| {
                                        cx.stop_propagation();
                                        act_empty_create(AccessAction::OpenCreate, w, cx);
                                    })
                                    .child(icons::icon(icons::ADD, 13.0, theme::btn_primary_fg()))
                                    .child("Create Worker"),
                            ),
                    )
                })
                .children(grants.iter().map(|gr| {
                    let worker_sessions = sessions_by_worker
                        .get(&gr.id)
                        .cloned()
                        .unwrap_or_default();
                    let shareable_sessions: Vec<SessionInfo> = sessions
                        .iter()
                        .filter(|s| !s.exited && s.worker != gr.id)
                        .cloned()
                        .collect();
                    render_worker_card(gr, &worker_sessions, &shareable_sessions, on_action.clone())
                })),
        )
        .into_any_element()
}

fn render_worker_card(
    gr: &GrantView,
    worker_sessions: &[SessionInfo],
    shareable_sessions: &[SessionInfo],
    on_action: impl Fn(AccessAction, &mut Window, &mut gpui::App) + 'static + Clone,
) -> impl IntoElement {
    let status_color = match gr.status.as_str() {
        "active" => theme::ready(),
        "paused" => theme::waiting(),
        _ => theme::danger(),
    };

    let mem_used_mb = gr
        .stats
        .as_ref()
        .map(|s| s.memory_bytes / (1024 * 1024))
        .unwrap_or(0);
    let mem_limit_mb = if gr.memory_mb > 0 {
        gr.memory_mb as u64
    } else {
        4096
    };
    let mem_pct = ((mem_used_mb as f32 / mem_limit_mb.max(1) as f32) * 100.0).clamp(0.0, 100.0);

    let cpu_sec = gr
        .stats
        .as_ref()
        .map(|s| s.cpu_usec as f64 / 1_000_000.0)
        .unwrap_or(0.0);
    let cpu_active = gr.stats.as_ref().map(|s| s.active).unwrap_or(false);
    let cpu_cap = if gr.cpu_percent > 0 {
        format!("{}%", gr.cpu_percent)
    } else {
        "unlimited".into()
    };

    let g_invite = gr.clone();
    let g_edit = gr.clone();
    let g_clone = gr.clone();
    let g_pause = gr.clone();
    let id_kick = gr.id.clone();
    let id_rot = gr.id.clone();
    let id_del = gr.id.clone();
    let card_id = gr.id.clone();
    let is_paused = gr.status == "paused";

    let a1 = on_action.clone();
    let a2 = on_action.clone();
    let a3 = on_action.clone();
    let a4 = on_action.clone();
    let a5 = on_action.clone();
    let a6 = on_action.clone();
    let a7 = on_action.clone();

    div()
        .p(theme::s(14.0))
        .rounded(theme::s(10.0))
        .bg(theme::bg_surface())
        .border_1()
        .border_color(theme::border_subtle())
        .flex()
        .flex_col()
        .gap(theme::s(10.0))
        // Card Header (3 primary actions only)
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(theme::s(8.0))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(theme::s(7.0))
                        .child(div().w(theme::s(7.0)).h(theme::s(7.0)).rounded(theme::s(4.0)).bg(status_color))
                        .child(
                            div()
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(13.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme::ink_bright())
                                .child(SharedString::from(gr.id.clone())),
                        )
                        .when(!gr.label.is_empty(), |el| {
                            el.child(
                                div()
                                    .text_size(theme::st(12.0))
                                    .text_color(theme::ink_secondary())
                                    .child(SharedString::from(gr.label.clone())),
                            )
                        })
                        .child(chip(gr.status.clone(), status_color))
                        .when(gr.full_access, |el| el.child(chip("Full Access (Root)".into(), theme::waiting())))
                        .when(gr.read_only, |el| el.child(chip("RO".into(), theme::waiting())))
                        .when(gr.allow_shell, |el| el.child(chip("Shell".into(), theme::ink_secondary())))
                        .when(gr.allow_desktop, |el| el.child(chip("Desktop".into(), theme::ink_secondary())))
                        .when(gr.allow_web, |el| el.child(chip("Web".into(), theme::ink_secondary()))),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("grant-acts-{card_id}")))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(theme::s(6.0))
                        .child(card_btn_id(
                            format!("grant-{card_id}-invite"),
                            if gr.invite_code.is_empty() { "New Invite" } else { "Invite" },
                            true,
                            Some("Share a one-time invite link, code, or QR"),
                            move |w, cx| {
                                if g_invite.invite_code.is_empty() {
                                    a1(AccessAction::IssueInvite(g_invite.id.clone()), w, cx);
                                } else {
                                    a1(AccessAction::OpenInvite(g_invite.clone()), w, cx);
                                }
                            },
                        ))
                        .child(card_btn_id(
                            format!("grant-{card_id}-edit"),
                            "Edit",
                            false,
                            Some("Edit permissions, folders, and resource limits"),
                            move |w, cx| {
                                a2(AccessAction::OpenEdit(g_edit.clone()), w, cx);
                            },
                        ))
                        .child(card_btn_id(
                            format!("grant-{card_id}-pause"),
                            if is_paused { "Resume" } else { "Pause" },
                            false,
                            Some(if is_paused {
                                "Re-enable access for this worker"
                            } else {
                                "Temporarily pause access for this worker"
                            }),
                            move |w, cx| {
                                a4(AccessAction::TogglePause(g_pause.clone()), w, cx);
                            },
                        )),
                ),
        )
        // Resource summary (honest RAM bar + honest CPU time/cap readout + Sessions)
        .when(gr.full_access, |el| {
            el.child(
                div()
                    .px(theme::s(10.0))
                    .py(theme::s(6.0))
                    .rounded(theme::s(6.0))
                    .bg(theme::bg_canvas())
                    .border_1()
                    .border_color(theme::border_subtle())
                    .font_family(theme::mono_font_family())
                    .text_size(theme::st(10.5))
                    .text_color(theme::ink_secondary())
                    .child("Root server access · Unlimited RAM / CPU / Sessions · Own revocable key"),
            )
        })
        .when(!gr.full_access, |el| el.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(theme::s(14.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(theme::s(180.0))
                        .flex()
                        .flex_col()
                        .gap(theme::s(4.0))
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(10.5))
                                .text_color(theme::ink_secondary())
                                .child("RAM")
                                .child(SharedString::from(format!(
                                    "{mem_used_mb} / {mem_limit_mb} MB"
                                ))),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(theme::s(5.0))
                                .rounded(theme::s(3.0))
                                .bg(theme::bg_canvas())
                                .overflow_hidden()
                                .child(
                                    div()
                                        .h_full()
                                        .w(gpui::relative(mem_pct / 100.0))
                                        .bg(if mem_pct > 85.0 {
                                            theme::danger()
                                        } else {
                                            theme::focus()
                                        }),
                                ),
                        ),
                )
                .child(
                    div()
                        .px(theme::s(10.0))
                        .py(theme::s(5.0))
                        .rounded(theme::s(6.0))
                        .bg(theme::bg_canvas())
                        .border_1()
                        .border_color(theme::border_subtle())
                        .flex()
                        .items_center()
                        .gap(theme::s(8.0))
                        .font_family(theme::mono_font_family())
                        .text_size(theme::st(10.5))
                        .child(
                            div()
                                .text_color(theme::ink_muted())
                                .child("CPU"),
                        )
                        .child(
                            div()
                                .text_color(theme::ink_primary())
                                .child(SharedString::from(format!(
                                    "{cpu_sec:.1}s · cap {cpu_cap}"
                                ))),
                        )
                        .child(
                            div()
                                .text_color(if cpu_active {
                                    theme::ready()
                                } else {
                                    theme::ink_muted()
                                })
                                .child(if cpu_active { "active" } else { "idle" }),
                        ),
                )
                .child(
                    div()
                        .px(theme::s(10.0))
                        .py(theme::s(5.0))
                        .rounded(theme::s(6.0))
                        .bg(theme::bg_canvas())
                        .border_1()
                        .border_color(theme::border_subtle())
                        .font_family(theme::mono_font_family())
                        .whitespace_nowrap()
                        .text_size(theme::st(10.5))
                        .text_color(theme::ink_secondary())
                        .child(SharedString::from(format!(
                            "Sessions: {}/{}",
                            gr.sessions,
                            if gr.max_sessions > 0 {
                                gr.max_sessions.to_string()
                            } else {
                                "∞".into()
                            }
                        ))),
                ),
        ))
        // Allowed dirs & agents summary
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(theme::s(6.0))
                .text_size(theme::st(11.0))
                .child(
                    div()
                        .text_color(theme::ink_muted())
                        .child("Dirs:"),
                )
                .children(if gr.full_access {
                    vec![chip("Full Server (/)".into(), theme::waiting())]
                } else if gr.allowed_dirs.is_empty() {
                    vec![chip("Home (~)".into(), theme::ink_secondary())]
                } else {
                    gr.allowed_dirs
                        .iter()
                        .map(|d| chip(d.clone(), theme::ink_secondary()))
                        .collect()
                })
                .child(
                    div()
                        .ml(theme::s(8.0))
                        .text_color(theme::ink_muted())
                        .child("Agents:"),
                )
                .children(match &gr.allowed_agents {
                    None => vec![chip("All".into(), theme::ink_secondary())],
                    Some(list) if list.is_empty() => vec![chip("None".into(), theme::ink_muted())],
                    Some(list) => list
                        .iter()
                        .map(|a| chip(a.clone(), theme::ink_secondary()))
                        .collect(),
                }),
        )
        // Secondary & destructive management row (separated from primary card actions)
        .child(
            div()
                .pt(theme::s(8.0))
                .border_t_1()
                .border_color(theme::border_subtle())
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(theme::s(8.0))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(theme::s(5.0))
                        .child(subtle_btn(
                            format!("grant-{card_id}-clone"),
                            "Clone",
                            "Create a new worker from this configuration",
                            move |w, cx| {
                                a3(AccessAction::OpenClone(g_clone.clone()), w, cx);
                            },
                        ))
                        .child(subtle_btn(
                            format!("grant-{card_id}-disconnect"),
                            "Disconnect",
                            "Disconnect all active sessions for this worker",
                            move |w, cx| {
                                a5(AccessAction::Kick(id_kick.clone()), w, cx);
                            },
                        ))
                        .child(subtle_btn(
                            format!("grant-{card_id}-rotate"),
                            "Revoke All Keys",
                            "Revoke all connected devices and issue a fresh one-time invite",
                            move |w, cx| {
                                a6(AccessAction::Rotate(id_rot.clone()), w, cx);
                            },
                        )),
                )
                .child(danger_btn_id(
                    format!("grant-{card_id}-delete"),
                    "Delete",
                    Some("Revoke and permanently remove this member"),
                    move |w, cx| {
                        a7(AccessAction::Delete(id_del.clone()), w, cx);
                    },
                )),
        )
        // Approved Super Root folder overrides (1-click revoke)
        .when(!gr.path_grants.is_empty(), |card| {
            let grant_id_pg = gr.id.clone();
            card.child(
                div()
                    .pt(theme::s(8.0))
                    .border_t_1()
                    .border_color(theme::border_subtle())
                    .flex()
                    .flex_col()
                    .gap(theme::s(4.0))
                    .child(
                        div()
                            .text_size(theme::st(10.5))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme::ink_muted())
                            .child(SharedString::from(format!(
                                "Super Root Folder Overrides ({})",
                                gr.path_grants.len()
                            ))),
                    )
                    .children(gr.path_grants.iter().enumerate().map(|(pi, pg)| {
                        let gid = grant_id_pg.clone();
                        let p = pg.path.clone();
                        let cb_rev = on_action.clone();
                        let mode_label = if pg.mode == "full" {
                            "Full"
                        } else {
                            "View Only"
                        };
                        let mode_color = if pg.mode == "full" {
                            theme::waiting()
                        } else {
                            theme::accent_link()
                        };
                        div()
                            .px(theme::s(10.0))
                            .py(theme::s(5.0))
                            .rounded(theme::s(7.0))
                            .bg(theme::bg_canvas())
                            .border_1()
                            .border_color(theme::border_subtle())
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(theme::s(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .items_center()
                                    .gap(theme::s(8.0))
                                    .min_w_0()
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .font_family(theme::mono_font_family())
                                            .text_size(theme::st(11.5))
                                            .text_color(theme::ink_primary())
                                            .child(SharedString::from(pg.path.clone())),
                                    )
                                    .child(chip(mode_label.into(), mode_color)),
                            )
                            .child(
                                div().flex_shrink_0().child(danger_btn_id(
                                    format!("grant-{gid}-pg-{pi}-revoke"),
                                    "Revoke",
                                    Some("Revoke this Super Root folder override"),
                                    move |w, cx| {
                                        cb_rev(
                                            AccessAction::RevokeGrantPath(gid.clone(), p.clone()),
                                            w,
                                            cx,
                                        );
                                    },
                                )),
                            )
                    })),
            )
        })
        // Connected devices (with 1-click per-device revoke)
        .when(!gr.devices.is_empty(), |card| {
            let grant_id_dev = gr.id.clone();
            let now_ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            card.child(
                div()
                    .pt(theme::s(8.0))
                    .border_t_1()
                    .border_color(theme::border_subtle())
                    .flex()
                    .flex_col()
                    .gap(theme::s(4.0))
                    .child(
                        div()
                            .text_size(theme::st(10.5))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme::ink_muted())
                            .child(SharedString::from(format!(
                                "Connected Devices ({})",
                                gr.devices.len()
                            ))),
                    )
                    .children(gr.devices.iter().map(|dev| {
                        let gid = grant_id_dev.clone();
                        let did = dev.id.clone();
                        let cb_rev = on_action.clone();
                        let seen_ts = if dev.last_seen > 0 {
                            dev.last_seen
                        } else {
                            dev.created_at
                        };
                        let age = format_relative_age(now_ts, seen_ts);
                        let dev_title = if dev.name.is_empty() {
                            dev.id.clone()
                        } else {
                            dev.name.clone()
                        };
                        div()
                            .px(theme::s(10.0))
                            .py(theme::s(5.0))
                            .rounded(theme::s(7.0))
                            .bg(theme::bg_canvas())
                            .border_1()
                            .border_color(theme::border_subtle())
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(theme::s(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .items_center()
                                    .gap(theme::s(8.0))
                                    .min_w_0()
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(theme::st(11.5))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(theme::ink_primary())
                                            .child(SharedString::from(dev_title)),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .whitespace_nowrap()
                                            .font_family(theme::mono_font_family())
                                            .text_size(theme::st(10.5))
                                            .text_color(theme::ink_muted())
                                            .child(SharedString::from(format!(
                                                "{} · {}",
                                                dev.channel, age
                                            ))),
                                    ),
                            )
                            .child(
                                div().flex_shrink_0().child(danger_btn_id(
                                    format!("grant-{gid}-dev-{did}-revoke"),
                                    "Revoke",
                                    Some("Sign out this device without affecting others"),
                                    move |w, cx| {
                                        cb_rev(
                                            AccessAction::RevokeDevice(gid.clone(), did.clone()),
                                            w,
                                            cx,
                                        );
                                    },
                                )),
                            )
                    })),
            )
        })
        // Live named sessions inside this worker card
        .when(!worker_sessions.is_empty(), |card| {
            card.child(
                div()
                    .pt(theme::s(8.0))
                    .border_t_1()
                    .border_color(theme::border_subtle())
                    .flex()
                    .flex_col()
                    .gap(theme::s(4.0))
                    .child(
                        div()
                            .text_size(theme::st(10.5))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme::ink_muted())
                            .child("Live Sessions"),
                    )
                    .children(worker_sessions.iter().map(|sess| {
                        let s_open = sess.id.clone();
                        let s_ren = sess.id.clone();
                        let s_name = sess.name.clone();
                        let s_close = sess.id.clone();
                        let cb1 = on_action.clone();
                        let cb2 = on_action.clone();
                        let cb3 = on_action.clone();
                        div()
                            .px(theme::s(10.0))
                            .py(theme::s(6.0))
                            .rounded(theme::s(7.0))
                            .bg(theme::bg_canvas())
                            .border_1()
                            .border_color(theme::border_subtle())
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .items_center()
                                    .gap(theme::s(8.0))
                                    .min_w_0()
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .w(theme::s(6.0))
                                            .h(theme::s(6.0))
                                            .rounded(theme::s(3.0))
                                            .bg(if sess.exited {
                                                theme::ink_muted()
                                            } else if sess.waiting {
                                                theme::waiting()
                                            } else {
                                                theme::ready()
                                            }),
                                    )
                                    .child(
                                        div()
                                            .whitespace_nowrap()
                                            .text_size(theme::st(12.0))
                                            .text_color(theme::ink_primary())
                                            .child(SharedString::from(sess.display_title())),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .font_family(theme::mono_font_family())
                                            .text_size(theme::st(10.5))
                                            .text_color(theme::ink_muted())
                                            .child(SharedString::from(format!(
                                                "{} · {}",
                                                sess.agent, sess.dir
                                            ))),
                                    ),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("grant-sess-acts-{}", sess.id)))
                                    .flex_shrink_0()
                                    .flex()
                                    .gap(theme::s(5.0))
                                    .child(card_btn_id(
                                        format!("grant-sess-{}-open", sess.id),
                                        "Open",
                                        true,
                                        None,
                                        move |w, cx| {
                                            cb1(AccessAction::OpenSession(s_open.clone()), w, cx);
                                        },
                                    ))
                                    .child(card_btn_id(
                                        format!("grant-sess-{}-rename", sess.id),
                                        "Rename",
                                        false,
                                        None,
                                        move |w, cx| {
                                            cb2(
                                                AccessAction::RenameSession(
                                                    s_ren.clone(),
                                                    s_name.clone(),
                                                ),
                                                w,
                                                cx,
                                            );
                                        },
                                    ))
                                    .child(danger_btn_id(
                                        format!("grant-sess-{}-close", sess.id),
                                        "Close",
                                        Some("Terminate this remote session"),
                                        move |w, cx| {
                                            cb3(AccessAction::CloseSession(s_close.clone()), w, cx);
                                        },
                                    )),
                            )
                    })),
            )
        })
        // Per-session visibility sharing matrix: choose exactly which sessions this worker can see
        .when(!shareable_sessions.is_empty(), |card| {
            let gid_share = gr.id.clone();
            let shared_count = shareable_sessions
                .iter()
                .filter(|s| s.shared_with.iter().any(|e| e.grant_id == gid_share))
                .count();
            let hd_label = if shared_count > 0 {
                format!("Session Visibility · {} shared with @{}", shared_count, gid_share)
            } else {
                format!("Session Visibility · Share with @{}", gid_share)
            };
            card.child(
                div()
                    .pt(theme::s(8.0))
                    .border_t_1()
                    .border_color(theme::border_subtle())
                    .flex()
                    .flex_col()
                    .gap(theme::s(4.0))
                    .child(
                        div()
                            .text_size(theme::st(10.5))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme::ink_muted())
                            .child(SharedString::from(hd_label)),
                    )
                    .children(shareable_sessions.iter().map(|sess| {
                        let share_entry = sess
                            .shared_with
                            .iter()
                            .find(|e| e.grant_id == gid_share)
                            .cloned();
                        let is_shared = share_entry.is_some();
                        let is_ro = share_entry.as_ref().map(|e| e.read_only).unwrap_or(false);
                        let sid_a = sess.id.clone();
                        let gid_a = gid_share.clone();
                        let cb_a = on_action.clone();
                        let sid_b = sess.id.clone();
                        let gid_b = gid_share.clone();
                        let cb_b = on_action.clone();
                        div()
                            .px(theme::s(10.0))
                            .py(theme::s(6.0))
                            .rounded(theme::s(7.0))
                            .bg(theme::bg_canvas())
                            .border_1()
                            .border_color(if is_shared {
                                theme::accent_link()
                            } else {
                                theme::border_subtle()
                            })
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(theme::s(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .items_center()
                                    .gap(theme::s(8.0))
                                    .min_w_0()
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .w(theme::s(6.0))
                                            .h(theme::s(6.0))
                                            .rounded(theme::s(3.0))
                                            .bg(if is_shared {
                                                theme::ready()
                                            } else {
                                                theme::ink_muted()
                                            }),
                                    )
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(theme::st(12.0))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(theme::ink_primary())
                                            .child(SharedString::from(sess.display_title())),
                                    )
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .font_family(theme::mono_font_family())
                                            .text_size(theme::st(10.5))
                                            .text_color(theme::ink_muted())
                                            .child(SharedString::from(format!(
                                                "{} · {}",
                                                sess.agent,
                                                sess.short_dir()
                                            ))),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap(theme::s(5.0))
                                    .when(is_shared, |el| {
                                        let sid_mode = sid_a.clone();
                                        let gid_mode = gid_a.clone();
                                        let cb_mode = cb_a.clone();
                                        let sid_un = sid_b.clone();
                                        let gid_un = gid_b.clone();
                                        let cb_un = cb_b.clone();
                                        el.child(card_btn_id(
                                            format!("grant-{gid_mode}-sh-{sid_mode}-mode"),
                                            if is_ro { "View Only" } else { "Full Control" },
                                            !is_ro,
                                            Some("Click to toggle Full Control / View Only"),
                                            move |w, cx| {
                                                cb_mode(
                                                    AccessAction::ToggleSessionShare(
                                                        sid_mode.clone(),
                                                        gid_mode.clone(),
                                                        true,
                                                        !is_ro,
                                                    ),
                                                    w,
                                                    cx,
                                                );
                                            },
                                        ))
                                        .child(danger_btn_id(
                                            format!("grant-{gid_un}-sh-{sid_un}-off"),
                                            "Unshare",
                                            Some("Hide this session from this worker"),
                                            move |w, cx| {
                                                cb_un(
                                                    AccessAction::ToggleSessionShare(
                                                        sid_un.clone(),
                                                        gid_un.clone(),
                                                        false,
                                                        false,
                                                    ),
                                                    w,
                                                    cx,
                                                );
                                            },
                                        ))
                                    })
                                    .when(!is_shared, |el| {
                                        let sid_full = sid_a.clone();
                                        let gid_full = gid_a.clone();
                                        let cb_full = cb_a.clone();
                                        let sid_ro = sid_b.clone();
                                        let gid_ro = gid_b.clone();
                                        let cb_ro = cb_b.clone();
                                        el.child(card_btn_id(
                                            format!("grant-{gid_full}-sh-{sid_full}-on"),
                                            "Share",
                                            true,
                                            Some("Share interactively — worker sees it like their own"),
                                            move |w, cx| {
                                                cb_full(
                                                    AccessAction::ToggleSessionShare(
                                                        sid_full.clone(),
                                                        gid_full.clone(),
                                                        true,
                                                        false,
                                                    ),
                                                    w,
                                                    cx,
                                                );
                                            },
                                        ))
                                        .child(subtle_btn(
                                            format!("grant-{gid_ro}-sh-{sid_ro}-ro"),
                                            "View Only",
                                            "Share read-only (worker can watch without typing)",
                                            move |w, cx| {
                                                cb_ro(
                                                    AccessAction::ToggleSessionShare(
                                                        sid_ro.clone(),
                                                        gid_ro.clone(),
                                                        true,
                                                        true,
                                                    ),
                                                    w,
                                                    cx,
                                                );
                                            },
                                        ))
                                    }),
                            )
                    })),
            )
        })
}

fn describe_access_action(action: &str, detail: &str) -> String {
    let base = match action {
        "session_create" => "Create a new session in this folder",
        "session_command" => "Access or modify this folder from another session",
        "file_read" => "Browse or view files",
        "file_write" => "Edit, upload, rename, or delete files",
        "exec" => "Run a command targeting this folder",
        _ => "Access protected Super Root folder",
    };
    if detail.trim().is_empty() {
        base.to_string()
    } else {
        format!("{base} · {}", detail.trim())
    }
}

fn format_relative_age(now_ts: i64, ts: i64) -> String {
    if ts <= 0 {
        return "never".into();
    }
    let diff = (now_ts - ts).max(0);
    if diff < 60 {
        "just now".into()
    } else if diff < 3600 {
        format!("{}m ago", diff / 60)
    } else if diff < 86400 {
        format!("{}h ago", diff / 3600)
    } else {
        format!("{}d ago", diff / 86400)
    }
}

fn format_invite_ttl(now_ts: i64, expires_at: i64) -> Option<String> {
    if expires_at <= 0 {
        return None;
    }
    let diff = expires_at - now_ts;
    if diff <= 0 {
        return Some("Expired".into());
    }
    if diff < 3600 {
        Some(format!("Expires in {}m", (diff / 60).max(1)))
    } else if diff < 86400 {
        Some(format!("Expires in {}h", (diff / 3600).max(1)))
    } else {
        Some(format!("Expires in {}d", (diff / 86400).max(1)))
    }
}

/// Renders clean human Invite modal with scaled rounded QR card, inline copy rows for the
/// 1-time invite link, prominent scannable 8-char pairing code, unclipped CLI command,
/// and dedicated modal footer with "New Invite" regeneration & "Done".
pub fn render_invite_qr_modal(
    grant: &GrantView,
    copied_key: Option<&str>,
    on_copy: impl Fn(String, String, &mut Window, &mut gpui::App) + 'static + Clone,
    on_issue_invite: impl Fn(String, &mut Window, &mut gpui::App) + 'static + Clone,
    on_close: impl Fn(&mut Window, &mut gpui::App) + 'static + Clone,
) -> AnyElement {
    let close_bg = on_close.clone();
    let close_btn = on_close.clone();
    let close_done = on_close;
    let grant_id_issue = grant.id.clone();

    let has_one_time = !grant.invite_url.is_empty() && !grant.invite_code.is_empty();
    let primary_url = if has_one_time {
        grant.invite_url.clone()
    } else {
        grant.web_url.clone()
    };
    let qr_el = build_native_qr_element(&primary_url);

    let role_badge = if grant.full_access {
        "Full Server (Root)"
    } else if grant.read_only {
        "Viewer (Read-only)"
    } else {
        "Developer"
    };
    let role_color = if grant.full_access || grant.read_only {
        theme::waiting()
    } else {
        theme::accent_link()
    };

    let now_ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let ttl_text = if has_one_time {
        format_invite_ttl(now_ts, grant.invite_expires_at)
    } else {
        None
    };

    let display_label = (!grant.label.trim().is_empty() && grant.label.trim() != grant.id.trim())
        .then(|| grant.label.trim().to_string());

    let cli_cmd = if has_one_time {
        format!("srv join '{}'", grant.invite_url)
    } else {
        grant.join_cmd.clone()
    };

    let render_copy_btn = |id: String,
                           label_for_tip: &'static str,
                           btn_text: &'static str,
                           primary: bool,
                           is_copied: bool,
                           height: f32,
                           val: String,
                           cb: std::rc::Rc<dyn Fn(String, String, &mut Window, &mut gpui::App)>| {
        let lbl = label_for_tip.to_string();
        div()
            .id(SharedString::from(id))
            .w(theme::s(98.0))
            .h(theme::s(height))
            .px(theme::s(10.0))
            .rounded(theme::s(7.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .gap(theme::s(5.0))
            .bg(if is_copied {
                theme::ready_tint()
            } else if primary {
                theme::btn_primary_bg()
            } else {
                theme::bg_elevated()
            })
            .border_1()
            .border_color(if is_copied {
                theme::ready()
            } else if primary {
                theme::btn_primary_bg()
            } else {
                theme::border_strong()
            })
            .hover(move |s| {
                if is_copied {
                    s.bg(theme::ready_tint())
                } else if primary {
                    s.bg(theme::btn_primary_hover())
                } else {
                    s.bg(theme::bg_input_hover()).text_color(theme::ink_bright())
                }
            })
            .tab_index(0)
            .focus(|s| s.shadow(ui::focus_ring_shadow()))
            .active(|s| s.opacity(0.78))
            .tooltip(tooltip::tip(format!("Copy {label_for_tip}"), None))
            .cursor_pointer()
            .whitespace_nowrap()
            .text_size(theme::st(11.5))
            .font_weight(if primary {
                gpui::FontWeight::SEMIBOLD
            } else {
                gpui::FontWeight::MEDIUM
            })
            .text_color(if is_copied {
                theme::ready()
            } else if primary {
                theme::btn_primary_fg()
            } else {
                theme::ink_primary()
            })
            .on_click(move |_, w, cx| {
                cx.stop_propagation();
                cb(lbl.clone(), val.clone(), w, cx);
            })
            .child(icons::icon(
                if is_copied { icons::CHECK } else { icons::COPY },
                12.0,
                if is_copied {
                    theme::ready()
                } else if primary {
                    theme::btn_primary_fg()
                } else {
                    theme::ink_primary()
                },
            ))
            .child(if is_copied { "Copied" } else { btn_text })
    };

    let on_copy_rc: std::rc::Rc<dyn Fn(String, String, &mut Window, &mut gpui::App)> =
        std::rc::Rc::new(on_copy);

    let link_label = if has_one_time {
        "One-Time Invite Link"
    } else {
        "Direct Web URL"
    };
    let link_copied = copied_key == Some(link_label);
    let code_copied = copied_key == Some("Invite Code");
    let cli_copied = copied_key == Some("SRV CLI");

    let footer_note = if has_one_time {
        match &ttl_text {
            Some(ttl) => format!("One-time link · burns after first sign-in · {ttl}"),
            None => "One-time link · burns after first sign-in".to_string(),
        }
    } else {
        "Previous invite already used · connected devices stay signed in".to_string()
    };

    div()
        .id("qr-backdrop")
        .absolute()
        .inset_0()
        .bg(theme::bg_overlay())
        .flex()
        .justify_center()
        .items_center()
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            close_bg(w, cx);
        })
        .child(ui::maybe_animate(
            div()
                .w(theme::s(780.0))
                .max_w(gpui::relative(0.94))
                .bg(theme::bg_canvas())
                .border_1()
                .border_color(theme::border_widget())
                .rounded(theme::s(12.0))
                .shadow(crate::views::ui::elevation_modal())
                .flex()
                .flex_col()
                .overflow_hidden()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                // Header: Identity + Role pill + Close
                .child(
                    div()
                        .h(theme::s(44.0))
                        .px(theme::s(18.0))
                        .bg(theme::bg_rail())
                        .border_b_1()
                        .border_color(theme::border_subtle())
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
                                .gap(theme::s(8.0))
                                .overflow_hidden()
                                .child(icons::icon(icons::PERSON, 15.0, theme::accent_link()))
                                .child(
                                    div()
                                        .whitespace_nowrap()
                                        .text_size(theme::st(13.5))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(theme::ink_bright())
                                        .child(SharedString::from(format!("Invite — {}", grant.id))),
                                )
                                .when_some(display_label, |row, lbl| {
                                    row.child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(theme::st(12.0))
                                            .text_color(theme::ink_muted())
                                            .child(SharedString::from(lbl)),
                                    )
                                })
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .child(chip(role_badge.into(), role_color)),
                                ),
                        )
                        .child(
                            div()
                                .id("qr-close-btn")
                                .flex_shrink_0()
                                .w(theme::s(26.0))
                                .h(theme::s(26.0))
                                .rounded(theme::s(6.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .tab_index(0)
                                .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                .hover(|s| s.bg(theme::bg_elevated()))
                                .active(|s| s.opacity(0.75))
                                .tooltip(tooltip::tip("Close", Some("Esc")))
                                .cursor_pointer()
                                .on_click(move |_, w, cx| {
                                    cx.stop_propagation();
                                    close_btn(w, cx);
                                })
                                .child(icons::icon(icons::CLOSE, 14.0, theme::ink_primary())),
                        ),
                )
                .when(grant.status != "active", |el| {
                    let status_lbl = grant.status.clone();
                    el.child(
                        div()
                            .px(theme::s(18.0))
                            .py(theme::s(8.0))
                            .bg(theme::waiting_tint())
                            .border_b_1()
                            .border_color(theme::waiting())
                            .text_size(theme::st(11.5))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(theme::waiting())
                            .child(SharedString::from(format!(
                                "Worker is currently {status_lbl} — invite links will not work until access is resumed."
                            ))),
                    )
                })
                // Body: Framed QR stage + Credentials stack
                .child(
                    div()
                        .p(theme::s(20.0))
                        .w_full()
                        .min_w_0()
                        .flex()
                        .gap(theme::s(20.0))
                        .items_center()
                        .overflow_hidden()
                        // Left: Machined QR Card
                        .child(
                            div()
                                .flex_shrink_0()
                                .px(theme::s(13.0))
                                .py(theme::s(14.0))
                                .rounded(theme::s(12.0))
                                .bg(theme::bg_surface())
                                .border_1()
                                .border_color(theme::border_subtle())
                                .flex()
                                .flex_col()
                                .items_center()
                                .justify_center()
                                .gap(theme::s(9.0))
                                .child(qr_el)
                                .child(
                                    div()
                                        .whitespace_nowrap()
                                        .text_size(theme::st(11.0))
                                        .text_color(theme::ink_muted())
                                        .child(if has_one_time {
                                            "Scan with phone"
                                        } else {
                                            "Direct web URL"
                                        }),
                                ),
                        )
                        // Right: Share Credentials Stack
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .flex()
                                .flex_col()
                                .justify_between()
                                .gap(theme::s(14.0))
                                // Used-invite notice when no active one-time invite exists
                                .when(!has_one_time, |col| {
                                    col.child(
                                        div()
                                            .px(theme::s(12.0))
                                            .py(theme::s(9.0))
                                            .rounded(theme::s(8.0))
                                            .bg(theme::bg_surface())
                                            .border_1()
                                            .border_color(theme::border_subtle())
                                            .flex()
                                            .flex_col()
                                            .gap(theme::s(3.0))
                                            .child(
                                                div()
                                                    .text_size(theme::st(12.0))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(theme::ink_bright())
                                                    .child("Previous one-time invite was used or expired"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(theme::st(11.0))
                                                    .text_color(theme::ink_muted())
                                                    .child("Click New Invite below to generate a fresh link without signing out existing devices."),
                                            ),
                                    )
                                })
                                // 1. Primary Invite Link (or Direct Web URL)
                                .when(!primary_url.trim().is_empty(), |col| {
                                    let url_for_box = primary_url.clone();
                                    let url_for_tip = primary_url.clone();
                                    let url_for_btn = primary_url.clone();
                                    let cb_box = on_copy_rc.clone();
                                    let lbl_box = link_label.to_string();
                                    col.child(
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap(theme::s(5.0))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(theme::s(6.0))
                                                    .child(
                                                        div()
                                                            .text_size(theme::st(11.5))
                                                            .font_weight(gpui::FontWeight::MEDIUM)
                                                            .text_color(theme::ink_secondary())
                                                            .child(link_label),
                                                    )
                                                    .when(has_one_time, |row| {
                                                        row.child(
                                                            div()
                                                                .px(theme::s(6.0))
                                                                .py(theme::s(1.0))
                                                                .rounded(theme::s(4.0))
                                                                .bg(theme::accent_tint())
                                                                .text_size(theme::st(10.0))
                                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                                .text_color(theme::accent_link())
                                                                .child("Recommended"),
                                                        )
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .w_full()
                                                    .min_w_0()
                                                    .flex()
                                                    .items_center()
                                                    .gap(theme::s(8.0))
                                                    .child(
                                                        div()
                                                            .id("qr-copy-box-0")
                                                            .flex_1()
                                                            .min_w_0()
                                                            .h(theme::s(34.0))
                                                            .px(theme::s(10.0))
                                                            .rounded(theme::s(7.0))
                                                            .bg(theme::bg_rail())
                                                            .border_1()
                                                            .border_color(if link_copied {
                                                                theme::ready()
                                                            } else {
                                                                theme::border_strong()
                                                            })
                                                            .hover(|s| {
                                                                s.bg(theme::bg_elevated())
                                                                    .border_color(theme::accent())
                                                            })
                                                            .tab_index(0)
                                                            .focus(|s| {
                                                                s.shadow(ui::focus_ring_shadow())
                                                            })
                                                            .active(|s| s.opacity(0.8))
                                                            .tooltip(tooltip::tip(
                                                                format!("Click to copy:\n{url_for_tip}"),
                                                                None,
                                                            ))
                                                            .cursor_pointer()
                                                            .overflow_hidden()
                                                            .flex()
                                                            .items_center()
                                                            .on_click(move |_, w, cx| {
                                                                cx.stop_propagation();
                                                                cb_box(
                                                                    lbl_box.clone(),
                                                                    url_for_box.clone(),
                                                                    w,
                                                                    cx,
                                                                );
                                                            })
                                                            .child(
                                                                div()
                                                                    .w_full()
                                                                    .min_w_0()
                                                                    .truncate()
                                                                    .font_family(
                                                                        theme::mono_font_family(),
                                                                    )
                                                                    .text_size(theme::st(11.5))
                                                                    .text_color(
                                                                        theme::ink_primary(),
                                                                    )
                                                                    .child(SharedString::from(
                                                                        primary_url.clone(),
                                                                    )),
                                                            ),
                                                    )
                                                    .child(render_copy_btn(
                                                        "qr-copy-btn-0".into(),
                                                        link_label,
                                                        if has_one_time { "Copy Link" } else { "Copy" },
                                                        has_one_time,
                                                        link_copied,
                                                        34.0,
                                                        url_for_btn,
                                                        on_copy_rc.clone(),
                                                    )),
                                            ),
                                    )
                                })
                                // 2. Prominent Scannable Invite Code Card
                                .when(has_one_time, |col| {
                                    let code_for_box = grant.invite_code.clone();
                                    let code_for_btn = grant.invite_code.clone();
                                    let cb_box = on_copy_rc.clone();
                                    let code_meta = match &ttl_text {
                                        Some(ttl) => format!("Single-use · {ttl}"),
                                        None => "Single-use pairing code".to_string(),
                                    };
                                    col.child(
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap(theme::s(5.0))
                                            .child(
                                                div()
                                                    .text_size(theme::st(11.5))
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(theme::ink_secondary())
                                                    .child("Invite Code"),
                                            )
                                            .child(
                                                div()
                                                    .w_full()
                                                    .min_w_0()
                                                    .flex()
                                                    .items_center()
                                                    .gap(theme::s(8.0))
                                                    .child(
                                                        div()
                                                            .id("qr-copy-box-1")
                                                            .flex_1()
                                                            .min_w_0()
                                                            .h(theme::s(38.0))
                                                            .px(theme::s(12.0))
                                                            .rounded(theme::s(7.0))
                                                            .bg(theme::bg_surface())
                                                            .border_1()
                                                            .border_color(if code_copied {
                                                                theme::ready()
                                                            } else {
                                                                theme::border_strong()
                                                            })
                                                            .hover(|s| {
                                                                s.bg(theme::bg_elevated())
                                                                    .border_color(theme::accent())
                                                            })
                                                            .tab_index(0)
                                                            .focus(|s| {
                                                                s.shadow(ui::focus_ring_shadow())
                                                            })
                                                            .active(|s| s.opacity(0.84))
                                                            .tooltip(tooltip::tip(
                                                                "Click to copy pairing code",
                                                                None,
                                                            ))
                                                            .cursor_pointer()
                                                            .flex()
                                                            .items_center()
                                                            .justify_between()
                                                            .gap(theme::s(10.0))
                                                            .overflow_hidden()
                                                            .on_click(move |_, w, cx| {
                                                                cx.stop_propagation();
                                                                cb_box(
                                                                    "Invite Code".into(),
                                                                    code_for_box.clone(),
                                                                    w,
                                                                    cx,
                                                                );
                                                            })
                                                            .child(
                                                                div()
                                                                    .flex_shrink_0()
                                                                    .whitespace_nowrap()
                                                                    .font_family(
                                                                        theme::mono_font_family(),
                                                                    )
                                                                    .text_size(theme::st(15.5))
                                                                    .font_weight(
                                                                        gpui::FontWeight::SEMIBOLD,
                                                                    )
                                                                    .text_color(theme::ink_bright())
                                                                    .child(SharedString::from(
                                                                        grant.invite_code.clone(),
                                                                    )),
                                                            )
                                                            .child(
                                                                div()
                                                                    .min_w_0()
                                                                    .truncate()
                                                                    .text_size(theme::st(11.0))
                                                                    .text_color(theme::ink_muted())
                                                                    .child(SharedString::from(
                                                                        code_meta,
                                                                    )),
                                                            ),
                                                    )
                                                    .child(render_copy_btn(
                                                        "qr-copy-btn-1".into(),
                                                        "Invite Code",
                                                        "Copy",
                                                        false,
                                                        code_copied,
                                                        38.0,
                                                        code_for_btn,
                                                        on_copy_rc.clone(),
                                                    )),
                                            ),
                                    )
                                })
                                // 3. SRV CLI Command Row (full width, clean truncation, zero edge clipping)
                                .when(!cli_cmd.trim().is_empty(), |col| {
                                    let cli_for_box = cli_cmd.clone();
                                    let cli_for_tip = cli_cmd.clone();
                                    let cli_for_btn = cli_cmd.clone();
                                    let cb_box = on_copy_rc.clone();
                                    col.child(
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap(theme::s(5.0))
                                            .child(
                                                div()
                                                    .text_size(theme::st(11.5))
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(theme::ink_secondary())
                                                    .child("SRV CLI"),
                                            )
                                            .child(
                                                div()
                                                    .w_full()
                                                    .min_w_0()
                                                    .flex()
                                                    .items_center()
                                                    .gap(theme::s(8.0))
                                                    .child(
                                                        div()
                                                            .id("qr-copy-box-2")
                                                            .flex_1()
                                                            .min_w_0()
                                                            .h(theme::s(32.0))
                                                            .px(theme::s(10.0))
                                                            .rounded(theme::s(7.0))
                                                            .bg(theme::bg_rail())
                                                            .border_1()
                                                            .border_color(if cli_copied {
                                                                theme::ready()
                                                            } else {
                                                                theme::border_strong()
                                                            })
                                                            .hover(|s| {
                                                                s.bg(theme::bg_elevated())
                                                                    .border_color(theme::accent())
                                                            })
                                                            .tab_index(0)
                                                            .focus(|s| {
                                                                s.shadow(ui::focus_ring_shadow())
                                                            })
                                                            .active(|s| s.opacity(0.8))
                                                            .tooltip(tooltip::tip(
                                                                format!("Click to copy:\n{cli_for_tip}"),
                                                                None,
                                                            ))
                                                            .cursor_pointer()
                                                            .overflow_hidden()
                                                            .flex()
                                                            .items_center()
                                                            .on_click(move |_, w, cx| {
                                                                cx.stop_propagation();
                                                                cb_box(
                                                                    "SRV CLI".into(),
                                                                    cli_for_box.clone(),
                                                                    w,
                                                                    cx,
                                                                );
                                                            })
                                                            .child(
                                                                div()
                                                                    .w_full()
                                                                    .min_w_0()
                                                                    .truncate()
                                                                    .font_family(
                                                                        theme::mono_font_family(),
                                                                    )
                                                                    .text_size(theme::st(10.5))
                                                                    .text_color(
                                                                        theme::ink_secondary(),
                                                                    )
                                                                    .child(SharedString::from(
                                                                        cli_cmd.clone(),
                                                                    )),
                                                            ),
                                                    )
                                                    .child(render_copy_btn(
                                                        "qr-copy-btn-2".into(),
                                                        "SRV CLI",
                                                        "Copy",
                                                        false,
                                                        cli_copied,
                                                        32.0,
                                                        cli_for_btn,
                                                        on_copy_rc.clone(),
                                                    )),
                                            ),
                                    )
                                }),
                        ),
                )
                // Dedicated Footer: Security hint on left + New Invite & Done on right
                .child(
                    div()
                        .px(theme::s(18.0))
                        .py(theme::s(11.0))
                        .bg(theme::bg_rail())
                        .border_t_1()
                        .border_color(theme::border_subtle())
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
                                .gap(theme::s(6.0))
                                .overflow_hidden()
                                .child(icons::icon(icons::SHIELD, 12.5, theme::ink_muted()))
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(theme::st(11.0))
                                        .text_color(theme::ink_muted())
                                        .child(SharedString::from(footer_note)),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap(theme::s(8.0))
                                .child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "qr-new-invite-{}",
                                            grant.id
                                        )))
                                        .h(theme::s(28.0))
                                        .px(theme::s(11.0))
                                        .rounded(theme::s(6.0))
                                        .bg(if !has_one_time {
                                            theme::btn_primary_bg()
                                        } else {
                                            theme::bg_input()
                                        })
                                        .border_1()
                                        .border_color(if !has_one_time {
                                            theme::btn_primary_bg()
                                        } else {
                                            theme::border_strong()
                                        })
                                        .hover(move |s| {
                                            if !has_one_time {
                                                s.bg(theme::btn_primary_hover())
                                            } else {
                                                s.bg(theme::bg_input_hover())
                                                    .text_color(theme::ink_bright())
                                            }
                                        })
                                        .tab_index(0)
                                        .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                        .active(|s| s.opacity(0.78))
                                        .tooltip(tooltip::tip(
                                            "Generate a fresh one-time invite link without signing out existing devices",
                                            None,
                                        ))
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .gap(theme::s(5.0))
                                        .whitespace_nowrap()
                                        .text_size(theme::st(11.5))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(if !has_one_time {
                                            theme::btn_primary_fg()
                                        } else {
                                            theme::ink_primary()
                                        })
                                        .on_click(move |_, w, cx| {
                                            cx.stop_propagation();
                                            on_issue_invite(grant_id_issue.clone(), w, cx);
                                        })
                                        .child(icons::icon(
                                            icons::REFRESH,
                                            12.0,
                                            if !has_one_time {
                                                theme::btn_primary_fg()
                                            } else {
                                                theme::ink_primary()
                                            },
                                        ))
                                        .child("New Invite"),
                                )
                                .child(
                                    div()
                                        .id("qr-done-btn")
                                        .h(theme::s(28.0))
                                        .px(theme::s(12.0))
                                        .rounded(theme::s(6.0))
                                        .bg(theme::bg_canvas())
                                        .border_1()
                                        .border_color(theme::border_strong())
                                        .hover(|s| {
                                            s.bg(theme::bg_elevated())
                                                .text_color(theme::ink_bright())
                                        })
                                        .tab_index(0)
                                        .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                        .active(|s| s.opacity(0.78))
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .whitespace_nowrap()
                                        .text_size(theme::st(11.5))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(theme::ink_primary())
                                        .on_click(move |_, w, cx| {
                                            cx.stop_propagation();
                                            close_done(w, cx);
                                        })
                                        .child("Done"),
                                ),
                        ),
                ),
            "qr-modal-enter",
            Animation::new(Duration::from_millis(130)).with_easing(theme::ease_out_cubic),
            |el, delta| el.opacity(0.25 + 0.75 * delta),
        ))
        .into_any_element()
}

pub fn qr_layout_metrics_scaled(module_count: usize, ui_scale: f32) -> (f32, f32, f32) {
    let scale = if ui_scale.is_finite() {
        ui_scale.clamp(theme::MIN_UI_SCALE, theme::MAX_UI_SCALE)
    } else {
        theme::DEFAULT_UI_SCALE
    };
    let target_matrix = 148.0 * scale;
    let min_cell = if scale >= 0.95 { 3.0 } else { (3.0 * scale).max(2.0) };
    let max_cell = (6.0 * scale).max(min_cell);
    let raw_cell = target_matrix / (module_count.max(1) as f32);
    // Exact integer cell sizes at >= 1.0x scale and crisp 0.5px steps at compact UI scales.
    let cell_px = if scale >= 0.95 {
        raw_cell.floor().clamp(min_cell, max_cell)
    } else {
        ((raw_cell * 2.0).floor() / 2.0).clamp(min_cell, max_cell)
    };
    // ISO/IEC 18004 requires a 4-module white quiet zone around the QR matrix.
    let quiet_px = cell_px * 4.0;
    let total_px = ((module_count as f32) * cell_px + quiet_px * 2.0).round();
    (cell_px, quiet_px, total_px)
}

#[allow(dead_code)]
pub fn qr_layout_metrics(module_count: usize) -> (f32, f32, f32) {
    qr_layout_metrics_scaled(module_count, 1.0)
}

fn build_native_qr_element(data: &str) -> AnyElement {
    let scale = theme::ui_scale();
    let fallback_sz = theme::s(164.0);
    if data.trim().is_empty() {
        return div()
            .w(fallback_sz)
            .h(fallback_sz)
            .flex_shrink_0()
            .bg(theme::bg_rail())
            .border_1()
            .border_color(theme::border_subtle())
            .rounded(theme::s(8.0))
            .flex()
            .items_center()
            .justify_center()
            .text_size(theme::st(11.0))
            .text_color(theme::ink_muted())
            .child("Invite URL empty")
            .into_any_element();
    }
    let Ok(code) = QrCode::new(data.as_bytes()) else {
        return div()
            .w(fallback_sz)
            .h(fallback_sz)
            .flex_shrink_0()
            .bg(theme::bg_rail())
            .border_1()
            .border_color(theme::border_subtle())
            .rounded(theme::s(8.0))
            .flex()
            .items_center()
            .justify_center()
            .text_size(theme::st(11.0))
            .text_color(theme::ink_muted())
            .child("QR unavailable")
            .into_any_element();
    };
    let width = code.width();
    let dark_cells: Vec<bool> = code
        .to_colors()
        .into_iter()
        .map(|c| c == QrColor::Dark)
        .collect();
    let (cell_px, quiet_px, total_px) = qr_layout_metrics_scaled(width, scale);
    // Keep corner radius strictly inside half of the ISO quiet zone so finder squares stay untouched.
    let corner_r = (quiet_px * 0.5).clamp(4.0, 9.0);
    let matrix_px = (width as f32) * cell_px;

    div()
        .w(px(total_px))
        .h(px(total_px))
        .flex_shrink_0()
        .rounded(px(corner_r))
        .bg(gpui::rgb(0xFFFFFF))
        .when(theme::is_light_theme(), |el| {
            el.border_1().border_color(gpui::rgba(0x00000018))
        })
        .child(
            // Paint ONLY dark QR modules inside the rounded white parent so GPUI's G2 squircle
            // corners are preserved cleanly instead of overwritten by an unrounded canvas quad.
            canvas(
                move |_, _, _| (),
                move |bounds, _, window, _cx| {
                    let pad_x = ((f32::from(bounds.size.width) - matrix_px) * 0.5).max(quiet_px);
                    let pad_y = ((f32::from(bounds.size.height) - matrix_px) * 0.5).max(quiet_px);
                    let ox = f32::from(bounds.origin.x) + pad_x;
                    let oy = f32::from(bounds.origin.y) + pad_y;
                    let dark = gpui::rgb(0x000000);
                    for y in 0..width {
                        let y0 = (oy + (y as f32) * cell_px).round();
                        let y1 = (oy + ((y + 1) as f32) * cell_px).round();
                        let row_h = (y1 - y0).max(1.0);
                        let mut x = 0;
                        while x < width {
                            if !dark_cells[y * width + x] {
                                x += 1;
                                continue;
                            }
                            let start = x;
                            while x < width && dark_cells[y * width + x] {
                                x += 1;
                            }
                            let x0 = (ox + (start as f32) * cell_px).round();
                            let x1 = (ox + (x as f32) * cell_px).round();
                            let rect = Bounds::new(
                                point(px(x0), px(y0)),
                                size(px((x1 - x0).max(1.0)), px(row_h)),
                            );
                            window.paint_quad(fill(rect, dark));
                        }
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

#[derive(Clone)]
pub enum AccessModalAction {
    Preset(&'static str),
    ToggleFullAccess,
    ToggleReadOnly,
    ToggleShell,
    ToggleDesktop,
    ToggleWeb,
    ToggleAllAgents,
    ToggleAgent(String),
    ToggleAdvanced,
    AddDirFromInput,
    RemoveDir(usize),
    ToggleFolderPicker,
    BrowseFolder(String),
    PickFolder(String),
    ToggleTargetServer(String),
    Submit,
    Close,
}

pub fn render_access_modal(
    state: &AccessModalState,
    node_servers: &[Server],
    on_action: impl Fn(AccessModalAction, &mut Window, &mut gpui::App) + 'static + Clone,
) -> AnyElement {
    let is_edit = state.editing_id.is_some();
    let is_saving = state.saving;
    let edit_id_badge = state.editing_id.clone();
    let a_close_bg = on_action.clone();
    let a_close_btn = on_action.clone();
    let a_cancel_btn = on_action.clone();
    let a_submit = on_action.clone();
    let a_add_dir = on_action.clone();
    let a_picker = on_action.clone();

    let agents = ["claude", "opencode", "jcode", "agy", "codex", "gemini"];

    div()
        .id("access-modal-backdrop")
        .absolute()
        .inset_0()
        .bg(theme::bg_overlay())
        .flex()
        .justify_center()
        .items_center()
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            if !is_saving {
                a_close_bg(AccessModalAction::Close, w, cx);
            }
        })
        .child(ui::maybe_animate(
            div()
                .w(theme::s(640.0))
                .max_w(gpui::relative(0.94))
                .max_h(theme::s(660.0))
                .bg(theme::bg_canvas())
                .border_1()
                .border_color(theme::border_widget())
                .rounded(theme::s(12.0))
                .shadow(crate::views::ui::elevation_modal())
                .flex()
                .flex_col()
                .overflow_hidden()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                // Modal Header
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
                                .child(icons::icon(icons::SHIELD, 15.0, theme::accent_link()))
                                .child(
                                    div()
                                        .text_size(theme::st(13.0))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(theme::ink_bright())
                                        .child(if is_edit {
                                            "Edit Worker Access"
                                        } else {
                                            "Create Worker Access"
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .id("access-modal-close-btn")
                                .w(theme::s(24.0))
                                .h(theme::s(24.0))
                                .rounded(theme::s(6.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .tab_index(0)
                                .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                .hover(|s| s.bg(theme::bg_elevated()))
                                .active(|s| s.opacity(0.75))
                                .tooltip(tooltip::tip("Close", Some("Esc")))
                                .cursor_pointer()
                                .on_click(move |_, w, cx| {
                                    cx.stop_propagation();
                                    a_close_btn(AccessModalAction::Close, w, cx);
                                })
                                .child(icons::icon(icons::CLOSE, 14.0, theme::ink_primary())),
                        ),
                )
                // Scrollable body
                .child(
                    div()
                        .id("access-modal-body")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .p(theme::s(16.0))
                        .flex()
                        .flex_col()
                        .gap(theme::s(12.0))
                        // Role Cards (Viewer / Developer / Full Server)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(theme::s(5.0))
                                .child(field_label("Access Role"))
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .flex()
                                        .gap(theme::s(8.0))
                                        .children(
                                            [
                                                (
                                                    "Viewer",
                                                    "Read-only folders & shared sessions",
                                                    "readonly",
                                                    !state.full_access && state.read_only,
                                                ),
                                                (
                                                    "Developer",
                                                    "Isolated workspace, folders & agents",
                                                    "full",
                                                    !state.full_access && !state.read_only,
                                                ),
                                                (
                                                    "Full Server",
                                                    "Root access & own revocable devices",
                                                    "root",
                                                    state.full_access,
                                                ),
                                            ]
                                            .into_iter()
                                            .map(|(title, desc, key, active)| {
                                                let cb = on_action.clone();
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "access-role-card-{key}"
                                                    )))
                                                    .flex_1()
                                                    .min_w_0()
                                                    .p(theme::s(9.0))
                                                    .rounded(theme::s(8.0))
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
                                                    .tab_index(0)
                                                    .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                                    .hover(|s| {
                                                        if active {
                                                            s.bg(theme::bg_list_active())
                                                        } else {
                                                            s.bg(theme::bg_input_hover())
                                                        }
                                                    })
                                                    .cursor_pointer()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(theme::s(2.5))
                                                    .on_click(move |_, w, cx| {
                                                        cx.stop_propagation();
                                                        cb(AccessModalAction::Preset(key), w, cx);
                                                    })
                                                    .child(
                                                        div()
                                                            .text_size(theme::st(12.0))
                                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                                            .text_color(if active {
                                                                theme::ink_bright()
                                                            } else {
                                                                theme::ink_primary()
                                                            })
                                                            .child(title),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(theme::st(10.5))
                                                            .text_color(theme::ink_muted())
                                                            .child(desc),
                                                    )
                                            }),
                                        ),
                                ),
                        )
                        // ID + Label
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .gap(theme::s(10.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(theme::s(4.0))
                                        .child(field_label("Worker ID"))
                                        .child(if let Some(id_text) = edit_id_badge {
                                            div()
                                                .id("access-edit-id-readonly")
                                                .h(theme::s(28.0))
                                                .px(theme::s(9.0))
                                                .rounded(theme::s(6.0))
                                                .bg(theme::bg_rail())
                                                .border_1()
                                                .border_color(theme::border_subtle())
                                                .tooltip(tooltip::tip(
                                                    "Worker ID cannot be renamed after creation",
                                                    None,
                                                ))
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap(theme::s(6.0))
                                                .child(
                                                    div()
                                                        .font_family(theme::mono_font_family())
                                                        .text_size(theme::st(12.0))
                                                        .text_color(theme::ink_secondary())
                                                        .child(SharedString::from(id_text)),
                                                )
                                                .child(
                                                    div()
                                                        .px(theme::s(5.0))
                                                        .py(px(0.5))
                                                        .rounded(theme::s(4.0))
                                                        .bg(theme::bg_canvas())
                                                        .text_size(theme::st(10.0))
                                                        .text_color(theme::ink_muted())
                                                        .child("read-only"),
                                                )
                                                .into_any_element()
                                        } else {
                                            state.id_input.clone().into_any_element()
                                        }),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(theme::s(4.0))
                                        .child(field_label("Label"))
                                        .child(state.label_input.clone()),
                                ),
                        )
                        .when(state.full_access, |el| {
                            el.child(
                                div()
                                    .px(theme::s(10.0))
                                    .py(theme::s(8.0))
                                    .rounded(theme::s(6.0))
                                    .bg(theme::waiting_tint())
                                    .border_1()
                                    .border_color(theme::waiting())
                                    .text_size(theme::st(11.5))
                                    .text_color(theme::waiting())
                                    .child("Full root access to the server (/root, /, all agents & shell, unlimited quotas) with its own one-time invite & per-device revocation. Your own sessions and Access Control remain private."),
                            )
                        })
                        // Allowed directories + visual folder picker (sandboxed workers only)
                        .when(!state.full_access, |el| el.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(theme::s(6.0))
                                .child(field_label("Project Folders (personal home ~ is always included)"))
                                .child(
                                    div()
                                        .flex()
                                        .gap(theme::s(6.0))
                                        .child(div().flex_1().child(state.dir_input.clone()))
                                        .child(card_btn("Add", false, move |w, cx| {
                                            a_add_dir(AccessModalAction::AddDirFromInput, w, cx);
                                        }))
                                        .child(card_btn("Browse Server", false, move |w, cx| {
                                            a_picker(AccessModalAction::ToggleFolderPicker, w, cx);
                                        })),
                                )
                                .when(!state.allowed_dirs.is_empty(), |el| {
                                    el.child(div().flex().flex_wrap().gap(theme::s(5.0)).children(
                                        state.allowed_dirs.iter().enumerate().map(|(i, d)| {
                                            let cb = on_action.clone();
                                            div()
                                                .pl(theme::s(8.0))
                                                .pr(theme::s(2.0))
                                                .py(theme::s(2.0))
                                                .rounded(theme::s(5.0))
                                                .bg(theme::bg_input())
                                                .border_1()
                                                .border_color(theme::border_strong())
                                                .flex()
                                                .items_center()
                                                .gap(theme::s(4.0))
                                                .font_family(theme::mono_font_family())
                                                .text_size(theme::st(11.0))
                                                .text_color(theme::ink_primary())
                                                .child(SharedString::from(d.clone()))
                                                .child(
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "access-rm-dir-{i}"
                                                        )))
                                                        .w(theme::s(24.0))
                                                        .h(theme::s(24.0))
                                                        .rounded(theme::s(4.0))
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .tab_index(0)
                                                        .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                                        .hover(|s| s.bg(theme::bg_input_hover()))
                                                        .active(|s| s.opacity(0.75))
                                                        .tooltip(tooltip::tip("Remove folder", None))
                                                        .cursor_pointer()
                                                        .on_click(move |_, w, cx| {
                                                            cx.stop_propagation();
                                                            cb(
                                                                AccessModalAction::RemoveDir(i),
                                                                w,
                                                                cx,
                                                            );
                                                        })
                                                        .child(icons::icon(
                                                            icons::CLOSE,
                                                            12.0,
                                                            theme::ink_muted(),
                                                        )),
                                                )
                                        }),
                                    ))
                                })
                                .when(state.folder_picker_open, |el| {
                                    el.child(render_folder_picker_box(
                                        state.folder_listing.as_ref(),
                                        on_action.clone(),
                                    ))
                                }),
                        ))
                        // Collapsible Advanced settings (Channels, Shell/RO, Quotas, Agents)
                        .child(
                            div()
                                .id("access-modal-advanced-toggle")
                                .px(theme::s(10.0))
                                .py(theme::s(6.0))
                                .rounded(theme::s(6.0))
                                .bg(theme::bg_rail())
                                .border_1()
                                .border_color(theme::border_subtle())
                                .hover(|s| s.bg(theme::bg_elevated()))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_size(theme::st(11.5))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(theme::ink_secondary())
                                .on_click({
                                    let cb = on_action.clone();
                                    move |_, w, cx| {
                                        cx.stop_propagation();
                                        cb(AccessModalAction::ToggleAdvanced, w, cx);
                                    }
                                })
                                .child("Advanced (Channels, Agents & Resource Limits)")
                                .child(if state.show_advanced { "Hide" } else { "Show" }),
                        )
                        .when(state.show_advanced, |el| {
                            el.child(
                                div()
                                    .p(theme::s(10.0))
                                    .rounded(theme::s(8.0))
                                    .bg(theme::bg_rail())
                                    .border_1()
                                    .border_color(theme::border_subtle())
                                    .flex()
                                    .flex_col()
                                    .gap(theme::s(10.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .gap(theme::s(6.0))
                                            .child(toggle_pill("Full Server (Root)", state.full_access, {
                                                let cb = on_action.clone();
                                                move |w, cx| cb(AccessModalAction::ToggleFullAccess, w, cx)
                                            }))
                                            .when(!state.full_access, |p| {
                                                p.child(toggle_pill("Read-Only", state.read_only, {
                                                    let cb = on_action.clone();
                                                    move |w, cx| cb(AccessModalAction::ToggleReadOnly, w, cx)
                                                }))
                                                .child(toggle_pill("Allow Shell", state.allow_shell, {
                                                    let cb = on_action.clone();
                                                    move |w, cx| cb(AccessModalAction::ToggleShell, w, cx)
                                                }))
                                            })
                                            .child(toggle_pill("Desktop App", state.allow_desktop, {
                                                let cb = on_action.clone();
                                                move |w, cx| cb(AccessModalAction::ToggleDesktop, w, cx)
                                            }))
                                            .child(toggle_pill("Web Access", state.allow_web, {
                                                let cb = on_action.clone();
                                                move |w, cx| cb(AccessModalAction::ToggleWeb, w, cx)
                                            })),
                                    )
                                    .when(!state.full_access, |p| {
                                        p.child(
                                            div()
                                                .w_full()
                                                .min_w_0()
                                                .flex()
                                                .gap(theme::s(10.0))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .flex()
                                                        .flex_col()
                                                        .gap(theme::s(4.0))
                                                        .child(field_label("Max Sessions"))
                                                        .child(state.max_sessions_input.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .flex()
                                                        .flex_col()
                                                        .gap(theme::s(4.0))
                                                        .child(field_label("Memory Limit (MB)"))
                                                        .child(state.memory_mb_input.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .flex()
                                                        .flex_col()
                                                        .gap(theme::s(4.0))
                                                        .child(field_label("CPU Cap (%)"))
                                                        .child(state.cpu_percent_input.clone()),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(theme::s(5.0))
                                                .child(field_label("Allowed Agents"))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_wrap()
                                                        .gap(theme::s(6.0))
                                                        .child(toggle_pill("All Agents", state.all_agents, {
                                                            let cb = on_action.clone();
                                                            move |w, cx| cb(AccessModalAction::ToggleAllAgents, w, cx)
                                                        }))
                                                        .children(agents.into_iter().map(|ag| {
                                                            let active = !state.all_agents
                                                                && state.selected_agents.contains(ag);
                                                            let cb = on_action.clone();
                                                            let ag_s = ag.to_string();
                                                            toggle_pill(ag, active, move |w, cx| {
                                                                cb(AccessModalAction::ToggleAgent(ag_s.clone()), w, cx);
                                                            })
                                                        })),
                                                ),
                                        )
                                    }),
                            )
                        })
                        // Multi-server provisioning checkboxes (only on create)
                        .when(!is_edit && node_servers.len() > 1, |el| {
                            el.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(theme::s(5.0))
                                    .child(field_label("Provision Across Servers"))
                                    .child(div().flex().flex_wrap().gap(theme::s(6.0)).children(
                                        node_servers.iter().enumerate().map(|(sidx, srv)| {
                                            let checked = state.target_servers.contains(&srv.host);
                                            let host = srv.host.clone();
                                            let cb = on_action.clone();
                                            let label = srv.host.clone();
                                            div()
                                                .id(SharedString::from(format!(
                                                    "access-target-srv-{sidx}"
                                                )))
                                                .px(theme::s(9.0))
                                                .py(theme::s(4.0))
                                                .rounded(theme::s(6.0))
                                                .bg(if checked {
                                                    theme::bg_list_active()
                                                } else {
                                                    theme::bg_input()
                                                })
                                                .border_1()
                                                .border_color(if checked {
                                                    theme::accent()
                                                } else {
                                                    theme::border_strong()
                                                })
                                                .tab_index(0)
                                                .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                                .active(|s| s.opacity(0.78))
                                                .flex()
                                                .items_center()
                                                .gap(theme::s(6.0))
                                                .text_size(theme::st(11.5))
                                                .text_color(if checked {
                                                    theme::ink_bright()
                                                } else {
                                                    theme::ink_primary()
                                                })
                                                .cursor_pointer()
                                                .on_click(move |_, w, cx| {
                                                    cx.stop_propagation();
                                                    cb(
                                                        AccessModalAction::ToggleTargetServer(
                                                            host.clone(),
                                                        ),
                                                        w,
                                                        cx,
                                                    );
                                                })
                                                .child(
                                                    div()
                                                        .w(theme::s(14.0))
                                                        .h(theme::s(14.0))
                                                        .rounded(theme::s(3.5))
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .bg(if checked {
                                                            theme::accent()
                                                        } else {
                                                            theme::bg_canvas()
                                                        })
                                                        .border_1()
                                                        .border_color(if checked {
                                                            theme::accent_link()
                                                        } else {
                                                            theme::border_widget()
                                                        })
                                                        .when(checked, |bx| {
                                                            bx.child(icons::icon(
                                                                icons::CHECK,
                                                                10.0,
                                                                theme::accent_fg(),
                                                            ))
                                                        }),
                                                )
                                                .child(SharedString::from(label))
                                        }),
                                    )),
                            )
                        })
                        .when_some(state.error.clone(), |el, err| {
                            el.child(
                                div()
                                    .px(theme::s(10.0))
                                    .py(theme::s(6.0))
                                    .rounded(theme::s(6.0))
                                    .bg(theme::danger_tint())
                                    .text_size(theme::st(11.5))
                                    .text_color(theme::danger())
                                    .child(SharedString::from(err)),
                            )
                        }),
                )
                // Footer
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
                        .child(card_btn("Cancel", false, move |w, cx| {
                            a_cancel_btn(AccessModalAction::Close, w, cx);
                        }))
                        .child(
                            div()
                                .id("access-modal-submit-btn")
                                .px(theme::s(14.0))
                                .py(theme::s(5.0))
                                .rounded(theme::s(6.0))
                                .bg(if is_saving {
                                    theme::bg_input()
                                } else {
                                    theme::btn_primary_bg()
                                })
                                .when(is_saving, |el| el.opacity(0.65))
                                .when(!is_saving, |el| {
                                    el.tab_index(0)
                                        .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                        .hover(|s| s.bg(theme::btn_primary_hover()))
                                        .active(|s| s.opacity(0.78))
                                        .cursor_pointer()
                                        .on_click(move |_, w, cx| {
                                            cx.stop_propagation();
                                            a_submit(AccessModalAction::Submit, w, cx);
                                        })
                                })
                                .text_size(theme::st(12.0))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(if is_saving {
                                    theme::ink_muted()
                                } else {
                                    theme::btn_primary_fg()
                                })
                                .child(if is_saving {
                                    "Saving..."
                                } else if is_edit {
                                    "Save Changes"
                                } else {
                                    "Create Worker"
                                }),
                        ),
                ),
            "access-modal-enter",
            Animation::new(Duration::from_millis(130)).with_easing(theme::ease_out_cubic),
            |el, delta| el.opacity(0.25 + 0.75 * delta),
        ))
        .into_any_element()
}

fn render_folder_picker_box(
    listing: Option<&FolderListing>,
    on_action: impl Fn(AccessModalAction, &mut Window, &mut gpui::App) + 'static + Clone,
) -> impl IntoElement {
    let cur = listing
        .map(|l| l.path.clone())
        .unwrap_or_else(|| "~".into());
    let parent = listing
        .map(|l| l.parent.clone())
        .unwrap_or_else(|| "/".into());
    let dirs = listing.map(|l| l.dirs.clone()).unwrap_or_default();

    let cb_up = on_action.clone();
    let cb_use = on_action.clone();
    let cur_use = cur.clone();

    div()
        .p(theme::s(8.0))
        .rounded(theme::s(8.0))
        .bg(theme::bg_rail())
        .border_1()
        .border_color(theme::border_strong())
        .flex()
        .flex_col()
        .gap(theme::s(6.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(theme::s(6.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .font_family(theme::mono_font_family())
                        .text_size(theme::st(11.0))
                        .text_color(theme::ink_primary())
                        .child(SharedString::from(cur.clone())),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::s(4.0))
                        .child(
                            div()
                                .id("access-fp-up-btn")
                                .w(theme::s(24.0))
                                .h(theme::s(24.0))
                                .rounded(theme::s(5.0))
                                .bg(theme::bg_input())
                                .border_1()
                                .border_color(theme::border_strong())
                                .tab_index(0)
                                .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                .hover(|s| s.bg(theme::bg_input_hover()))
                                .active(|s| s.opacity(0.75))
                                .tooltip(tooltip::tip("Open parent folder", None))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .on_click(move |_, w, cx| {
                                    cx.stop_propagation();
                                    cb_up(AccessModalAction::BrowseFolder(parent.clone()), w, cx);
                                })
                                .child(icons::icon(icons::ARROW_UP, 13.0, theme::ink_primary())),
                        )
                        .child(card_btn("Select Current", true, move |w, cx| {
                            cb_use(AccessModalAction::PickFolder(cur_use.clone()), w, cx);
                        })),
                ),
        )
        .child(
            div()
                .id("access-folder-picker-list")
                .max_h(theme::s(140.0))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(theme::s(2.0))
                .children(dirs.into_iter().enumerate().map(|(didx, name)| {
                    let next = if cur.ends_with('/') {
                        format!("{cur}{name}")
                    } else {
                        format!("{cur}/{name}")
                    };
                    let next_pick = next.clone();
                    let cb_nav = on_action.clone();
                    let cb_pick = on_action.clone();
                    div()
                        .h(theme::s(28.0))
                        .px(theme::s(6.0))
                        .rounded(theme::s(4.0))
                        .hover(|s| s.bg(theme::bg_elevated()))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(theme::s(6.0))
                        .child(
                            div()
                                .id(SharedString::from(format!("access-fp-nav-{didx}")))
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .rounded(theme::s(4.0))
                                .flex()
                                .items_center()
                                .gap(theme::s(6.0))
                                .tab_index(0)
                                .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                .active(|s| s.opacity(0.78))
                                .cursor_pointer()
                                .on_click(move |_, w, cx| {
                                    cx.stop_propagation();
                                    cb_nav(AccessModalAction::BrowseFolder(next.clone()), w, cx);
                                })
                                .child(icons::icon(icons::FOLDER, 13.0, theme::folder_tint()))
                                .child(
                                    div()
                                        .whitespace_nowrap()
                                        .font_family(theme::mono_font_family())
                                        .text_size(theme::st(11.5))
                                        .text_color(theme::ink_primary())
                                        .child(SharedString::from(name)),
                                ),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("access-fp-add-{didx}")))
                                .w(theme::s(24.0))
                                .h(theme::s(24.0))
                                .rounded(theme::s(4.0))
                                .tab_index(0)
                                .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                .hover(|s| s.bg(theme::bg_input()))
                                .active(|s| s.opacity(0.75))
                                .tooltip(tooltip::tip("Add folder to allowed list", None))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .on_click(move |_, w, cx| {
                                    cx.stop_propagation();
                                    cb_pick(AccessModalAction::PickFolder(next_pick.clone()), w, cx);
                                })
                                .child(icons::icon(icons::ADD, 13.0, theme::ink_primary())),
                        )
                })),
        )
}

fn field_label(text: &'static str) -> impl IntoElement {
    div()
        .text_size(theme::st(11.5))
        .text_color(theme::ink_secondary())
        .child(text)
}

fn chip(text: String, color: gpui::Rgba) -> impl IntoElement {
    div()
        .px(theme::s(7.0))
        .py(theme::s(2.0))
        .rounded(theme::s(5.0))
        .bg(theme::bg_canvas())
        .border_1()
        .border_color(theme::border_subtle())
        .font_family(theme::mono_font_family())
        .text_size(theme::st(10.5))
        .text_color(color)
        .child(SharedString::from(text))
}

fn toggle_pill(
    label: &'static str,
    active: bool,
    on_click: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(SharedString::from(format!("access-toggle-{label}")))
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
        .tab_index(0)
        .focus(|s| s.shadow(ui::focus_ring_shadow()))
        .hover(|s| {
            if active {
                s.bg(theme::bg_list_active())
            } else {
                s.bg(theme::bg_input_hover())
            }
        })
        .active(|s| s.opacity(0.78))
        .text_size(theme::st(11.5))
        .text_color(if active {
            theme::ink_bright()
        } else {
            theme::ink_primary()
        })
        .cursor_pointer()
        .on_click(move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
        })
        .child(label)
}

fn card_btn(
    label: &'static str,
    primary: bool,
    on_click: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    card_btn_id(format!("card-btn-{label}"), label, primary, None, on_click)
}

fn card_btn_id(
    id: String,
    label: &'static str,
    primary: bool,
    hint: Option<&'static str>,
    on_click: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(SharedString::from(id))
        .px(theme::s(10.0))
        .py(theme::s(4.0))
        .rounded(theme::s(6.0))
        .bg(if primary {
            theme::btn_primary_bg()
        } else {
            theme::bg_input()
        })
        .border_1()
        .border_color(if primary {
            theme::btn_primary_bg()
        } else {
            theme::border_strong()
        })
        .whitespace_nowrap()
        .text_size(theme::st(11.5))
        .font_weight(if primary {
            gpui::FontWeight::MEDIUM
        } else {
            gpui::FontWeight::NORMAL
        })
        .text_color(if primary {
            theme::btn_primary_fg()
        } else {
            theme::ink_primary()
        })
        .hover(|s| {
            if primary {
                s.bg(theme::btn_primary_hover())
            } else {
                s.bg(theme::bg_input_hover()).text_color(theme::ink_bright())
            }
        })
        .tab_index(0)
        .focus(|s| s.shadow(ui::focus_ring_shadow()))
        .active(|s| s.opacity(0.78))
        .when_some(hint, |el, tip| el.tooltip(tooltip::tip(tip, None)))
        .cursor_pointer()
        .on_click(move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
        })
        .child(label)
}

fn subtle_btn(
    id: String,
    label: &'static str,
    hint: &'static str,
    on_click: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(SharedString::from(id))
        .px(theme::s(9.0))
        .py(theme::s(3.5))
        .rounded(theme::s(5.0))
        .bg(theme::bg_canvas())
        .border_1()
        .border_color(theme::border_subtle())
        .whitespace_nowrap()
        .text_size(theme::st(11.0))
        .text_color(theme::ink_secondary())
        .tab_index(0)
        .focus(|s| s.shadow(ui::focus_ring_shadow()))
        .hover(|s| {
            s.bg(theme::bg_elevated())
                .border_color(theme::border_strong())
                .text_color(theme::ink_bright())
        })
        .active(|s| s.opacity(0.78))
        .tooltip(tooltip::tip(hint, None))
        .cursor_pointer()
        .on_click(move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
        })
        .child(label)
}

fn danger_btn_id(
    id: String,
    label: &'static str,
    hint: Option<&'static str>,
    on_click: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(SharedString::from(id))
        .px(theme::s(10.0))
        .py(theme::s(3.5))
        .rounded(theme::s(5.0))
        .bg(theme::danger_tint())
        .border_1()
        .border_color(theme::danger())
        .whitespace_nowrap()
        .text_size(theme::st(11.0))
        .text_color(theme::danger())
        .tab_index(0)
        .focus(|s| s.shadow(ui::focus_ring_shadow()))
        .hover(|s| s.bg(theme::danger_btn_bg()).text_color(theme::danger_btn_fg()))
        .active(|s| s.opacity(0.78))
        .when_some(hint, |el, tip| el.tooltip(tooltip::tip(tip, None)))
        .cursor_pointer()
        .on_click(move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
        })
        .child(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qr_metrics_enforce_iso_four_module_quiet_zone() {
        let code = QrCode::new(b"https://srv.example.com/?key=0123456789abcdef0123456789abcdef").unwrap();
        let (cell, quiet, total) = qr_layout_metrics(code.width());
        assert!(cell >= 3.0 && cell == cell.floor());
        assert_eq!(quiet, cell * 4.0);
        assert_eq!(total, (code.width() as f32 * cell + quiet * 2.0).round());
    }

    #[test]
    fn qr_metrics_scale_proportionally_without_crushing_invite_modal() {
        let code = QrCode::new(b"https://srv.95.133.236.222.sslip.io/join/KN8C-NH6R").unwrap();
        let w = code.width();
        let (_, q70, tot70) = qr_layout_metrics_scaled(w, 0.70);
        let (_, q100, tot100) = qr_layout_metrics_scaled(w, 1.0);
        let (_, q140, tot140) = qr_layout_metrics_scaled(w, 1.40);
        assert!(tot70 < tot100 && tot100 < tot140, "QR must scale with ui_scale: {tot70} < {tot100} < {tot140}");
        // Modal width at scale 0.70 is 780 * 0.70 = 546px; QR must stay <= 26% of modal width so
        // credentials & actions always have >= 65% of the dialog width.
        let modal_w_70 = 780.0 * 0.70;
        assert!(tot70 / modal_w_70 <= 0.26, "QR too large at 0.70x: {tot70}/{modal_w_70}");
        // Rounded corner radius must remain strictly inside half of the 4-module quiet zone.
        for q in [q70, q100, q140] {
            let corner_r = (q * 0.5).clamp(4.0, 9.0);
            assert!(corner_r <= q, "corner radius {corner_r} must stay inside quiet zone {q}");
        }
    }

    #[test]
    fn format_invite_ttl_handles_ranges() {
        assert_eq!(format_invite_ttl(1000, 0), None);
        assert_eq!(format_invite_ttl(1000, 900), Some("Expired".into()));
        assert_eq!(format_invite_ttl(1000, 1000 + 1800), Some("Expires in 30m".into()));
        assert_eq!(format_invite_ttl(1000, 1000 + 5 * 3600), Some("Expires in 5h".into()));
        assert_eq!(format_invite_ttl(1000, 1000 + 48 * 3600), Some("Expires in 2d".into()));
    }
}
