use gpui::{
    div, prelude::*, Animation, AnyElement, Context, Entity, MouseButton, SharedString, Window,
};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use crate::icons;
use crate::theme;
use crate::views::text_input::TextInput;
use crate::views::tooltip;
use crate::views::ui;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnboardTab {
    Join,
    Ssh,
}

pub struct OnboardState {
    pub open: bool,
    pub tab: OnboardTab,
    pub invite_input: Entity<TextInput>,
    pub target_input: Entity<TextInput>,
    pub alias_input: Entity<TextInput>,
    pub domain_input: Entity<TextInput>,
    pub mode: String,
    pub show_advanced_mode: bool,
    advanced_toggled: Rc<Cell<bool>>,
    ws_entity: Entity<crate::views::workspace::Workspace>,
    pub running: bool,
    pub logs: Vec<String>,
    pub error: Option<String>,
    pub done: bool,
    pub done_message: Option<String>,
}

impl OnboardState {
    pub fn new(cx: &mut Context<crate::views::workspace::Workspace>) -> Self {
        let ws_invite = cx.entity().clone();
        let ws_target = cx.entity().clone();
        let ws_alias = cx.entity().clone();
        let ws_domain = cx.entity().clone();
        let ws_entity = cx.entity().clone();
        Self {
            open: false,
            tab: OnboardTab::Join,
            invite_input: cx.new(|cx| {
                TextInput::new("Paste https://.../join/CODE or srv://join?...", cx)
                    .with_monospace(true)
                    .on_submit(move |_, w, cx| {
                        let ws = ws_invite.clone();
                        w.defer(cx, move |_, cx| {
                            ws.update(cx, |ws, cx| ws.start_onboard(cx));
                        });
                    })
            }),
            target_input: cx.new(|cx| {
                TextInput::new("root@203.0.113.10 or ssh-alias", cx)
                    .with_monospace(true)
                    .on_submit(move |_, w, cx| {
                        let ws = ws_target.clone();
                        w.defer(cx, move |_, cx| {
                            ws.update(cx, |ws, cx| ws.start_onboard(cx));
                        });
                    })
            }),
            alias_input: cx.new(|cx| {
                TextInput::new("Optional server name (e.g. prod1)", cx)
                    .with_monospace(true)
                    .on_submit(move |_, w, cx| {
                        let ws = ws_alias.clone();
                        w.defer(cx, move |_, cx| {
                            ws.update(cx, |ws, cx| ws.start_onboard(cx));
                        });
                    })
            }),
            domain_input: cx.new(|cx| {
                TextInput::new("srv.example.com (optional)", cx)
                    .with_monospace(true)
                    .on_submit(move |_, w, cx| {
                        let ws = ws_domain.clone();
                        w.defer(cx, move |_, cx| {
                            ws.update(cx, |ws, cx| ws.start_onboard(cx));
                        });
                    })
            }),
            mode: "auto".to_string(),
            show_advanced_mode: false,
            advanced_toggled: Rc::new(Cell::new(false)),
            ws_entity,
            running: false,
            logs: Vec::new(),
            error: None,
            done: false,
            done_message: None,
        }
    }

    pub fn is_advanced_mode_open(&self) -> bool {
        self.show_advanced_mode ^ self.advanced_toggled.get()
    }

    pub fn reset(&mut self, cx: &mut gpui::App) {
        self.logs.clear();
        self.error = None;
        self.done = false;
        self.done_message = None;
        self.running = false;
        self.show_advanced_mode = false;
        self.advanced_toggled.set(false);
        self.invite_input.update(cx, |i, cx| i.clear(cx));
        self.target_input.update(cx, |i, cx| i.clear(cx));
        self.alias_input.update(cx, |i, cx| i.clear(cx));
        self.domain_input.update(cx, |i, cx| i.clear(cx));
    }

    pub fn focus_primary_input(&self, window: &mut Window, cx: &gpui::App) {
        match self.tab {
            OnboardTab::Join => self.invite_input.read(cx).focus_handle.focus(window),
            OnboardTab::Ssh => self.target_input.read(cx).focus_handle.focus(window),
        }
    }
}

/// Extracts an `https://`, `http://`, or `srv://` invite URL from either a bare link or a pasted
/// `srv join '...'` command, stripping quotes and surrounding whitespace.
pub fn extract_invite_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    for token in trimmed.split_whitespace() {
        let cleaned = token.trim_matches(|c: char| {
            matches!(c, '\'' | '"' | '`' | '<' | '>' | ',' | ';')
        });
        let lower = cleaned.to_ascii_lowercase();
        let after_scheme = if lower.starts_with("https://") {
            &cleaned[8..]
        } else if lower.starts_with("http://") {
            &cleaned[7..]
        } else if lower.starts_with("srv://") {
            &cleaned[6..]
        } else {
            continue;
        };
        let host_part = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
        if !host_part.is_empty() {
            return Some(cleaned.to_string());
        }
    }
    None
}

/// Extracts an optional `--alias <name>` or `--alias=<name>` from a pasted `srv join` command.
pub fn extract_join_alias(raw: &str) -> Option<String> {
    let tokens: Vec<&str> = raw.split_whitespace().collect();
    for (idx, tok) in tokens.iter().enumerate() {
        if *tok == "--alias" || *tok == "-alias" {
            if let Some(next) = tokens.get(idx + 1) {
                let val = next.trim_matches(|c: char| matches!(c, '\'' | '"' | '`'));
                if !val.is_empty() {
                    return Some(val.to_string());
                }
            }
        } else if let Some(rest) = tok
            .strip_prefix("--alias=")
            .or_else(|| tok.strip_prefix("-alias="))
        {
            let val = rest.trim_matches(|c: char| matches!(c, '\'' | '"' | '`'));
            if !val.is_empty() {
                return Some(val.to_string());
            }
        }
    }
    None
}

pub fn render_onboard_modal(
    state: &OnboardState,
    on_set_tab: impl Fn(OnboardTab, &mut Window, &mut gpui::App) + 'static + Clone,
    on_set_mode: impl Fn(String, &mut Window, &mut gpui::App) + 'static + Clone,
    on_start: impl Fn(&mut Window, &mut gpui::App) + 'static + Clone,
    on_close: impl Fn(&mut Window, &mut gpui::App) + 'static + Clone,
) -> AnyElement {
    let close_bg = on_close.clone();
    let close_btn = on_close.clone();
    let tab_join_cb = on_set_tab.clone();
    let tab_ssh_cb = on_set_tab;
    let modes = [
        (
            "auto",
            "Automatically picks the best setup based on server permissions.",
        ),
        (
            "full-node",
            "Installs the system service with root access for multi-user and direct transfers.",
        ),
        (
            "user-node",
            "Installs the background service under your user account without requiring root.",
        ),
        (
            "ssh-only",
            "Connects over standard SSH without installing a daemon on the server.",
        ),
    ];
    let is_join = state.tab == OnboardTab::Join;
    let is_running = state.running;
    let adv_open = state.is_advanced_mode_open();
    let adv_cell = state.advanced_toggled.clone();
    let adv_ws = state.ws_entity.clone();
    let selected_mode_desc = modes
        .iter()
        .find(|(m, _)| *m == state.mode.as_str())
        .map(|(_, desc)| *desc)
        .unwrap_or(modes[0].1);

    div()
        .id("onboard-backdrop")
        .absolute()
        .inset_0()
        .bg(theme::bg_overlay())
        .flex()
        .justify_center()
        .items_center()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            if !is_running {
                close_bg(window, cx);
            }
        })
        .child(ui::maybe_animate(
            div()
                .w(theme::s(560.0))
                .max_h(theme::s(600.0))
                .bg(theme::bg_canvas())
                .border_1()
                .border_color(theme::border_widget())
                .rounded(theme::s(12.0))
                .flex()
                .flex_col()
                .overflow_hidden()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                // Header
                .child(
                    div()
                        .h(theme::s(42.0))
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
                                .child(icons::icon(
                                    if is_join { icons::PLUG } else { icons::SERVER },
                                    15.0,
                                    theme::accent_link(),
                                ))
                                .child(
                                    div()
                                        .text_size(theme::st(13.0))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(theme::ink_bright())
                                        .child("Add Server"),
                                ),
                        )
                        .child(
                            div()
                                .id("onboard-close-btn")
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
                                    close_btn(w, cx);
                                })
                                .child(icons::icon(icons::CLOSE, 14.0, theme::ink_primary())),
                        ),
                )
                // 2-tab segmented switch
                .child(
                    div()
                        .px(theme::s(16.0))
                        .pt(theme::s(14.0))
                        .child(
                            div()
                                .p(theme::s(3.0))
                                .rounded(theme::s(8.0))
                                .bg(theme::bg_rail())
                                .border_1()
                                .border_color(theme::border_subtle())
                                .flex()
                                .gap(theme::s(4.0))
                                .child(segmented_tab(
                                    "onboard-tab-join",
                                    icons::PLUG,
                                    "Join with Invite Link",
                                    is_join,
                                    move |w, cx| tab_join_cb(OnboardTab::Join, w, cx),
                                ))
                                .child(segmented_tab(
                                    "onboard-tab-ssh",
                                    icons::SERVER,
                                    "Add SSH Server",
                                    !is_join,
                                    move |w, cx| tab_ssh_cb(OnboardTab::Ssh, w, cx),
                                )),
                        ),
                )
                // Body
                .child(
                    div()
                        .p(theme::s(16.0))
                        .flex()
                        .flex_col()
                        .gap(theme::s(12.0))
                        .when(is_join, |body| {
                            body.child(
                                div()
                                    .text_size(theme::st(11.5))
                                    .text_color(theme::ink_muted())
                                    .child("Paste an invite link or srv join command from your team admin — no terminal required."),
                            )
                            .child(field_group(
                                "Invite Link or Command",
                                state.invite_input.clone(),
                            ))
                            .child(field_group(
                                "Alias (optional)",
                                state.alias_input.clone(),
                            ))
                        })
                        .when(!is_join, |body| {
                            let mode_badge = state.mode.clone();
                            body.child(field_group(
                                "SSH Target (user@host[:port])",
                                state.target_input.clone(),
                            ))
                            .child(
                                div()
                                    .flex()
                                    .gap(theme::s(10.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .child(field_group(
                                                "Alias (optional)",
                                                state.alias_input.clone(),
                                            )),
                                    )
                                    .child(div().flex_1().child(field_group(
                                        "Custom Domain (optional)",
                                        state.domain_input.clone(),
                                    ))),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(theme::s(8.0))
                                    .child(
                                        div()
                                            .id("onboard-adv-toggle")
                                            .px(theme::s(8.0))
                                            .py(theme::s(5.0))
                                            .rounded(theme::s(6.0))
                                            .bg(theme::bg_rail())
                                            .border_1()
                                            .border_color(theme::border_subtle())
                                            .tab_index(0)
                                            .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                            .hover(|s| {
                                                s.bg(theme::bg_elevated())
                                                    .border_color(theme::border_strong())
                                            })
                                            .active(|s| s.opacity(0.8))
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .on_click(move |_, _, cx| {
                                                cx.stop_propagation();
                                                adv_cell.set(!adv_cell.get());
                                                adv_ws.update(cx, |_, cx| cx.notify());
                                            })
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(theme::s(6.0))
                                                    .child(icons::icon(
                                                        if adv_open {
                                                            icons::CHEVRON_DOWN
                                                        } else {
                                                            icons::CHEVRON_RIGHT
                                                        },
                                                        12.5,
                                                        theme::ink_secondary(),
                                                    ))
                                                    .child(
                                                        div()
                                                            .text_size(theme::st(11.5))
                                                            .font_weight(gpui::FontWeight::MEDIUM)
                                                            .text_color(theme::ink_secondary())
                                                            .child("Advanced deployment options"),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .px(theme::s(6.0))
                                                    .py(theme::s(1.0))
                                                    .rounded(theme::s(4.0))
                                                    .bg(theme::bg_canvas())
                                                    .border_1()
                                                    .border_color(theme::border_subtle())
                                                    .font_family(theme::mono_font_family())
                                                    .text_size(theme::st(10.0))
                                                    .text_color(theme::ink_muted())
                                                    .child(SharedString::from(format!(
                                                        "Mode: {mode_badge}"
                                                    ))),
                                            ),
                                    )
                                    .when(adv_open, |col| {
                                        col.child(
                                            div()
                                                .p(theme::s(10.0))
                                                .rounded(theme::s(8.0))
                                                .bg(theme::bg_rail())
                                                .border_1()
                                                .border_color(theme::border_subtle())
                                                .flex()
                                                .flex_col()
                                                .gap(theme::s(6.0))
                                                .child(
                                                    div()
                                                        .text_size(theme::st(11.5))
                                                        .text_color(theme::ink_secondary())
                                                        .child("Deployment Mode"),
                                                )
                                                .child(div().flex().flex_wrap().gap(theme::s(6.0)).children(
                                                    modes.into_iter().map(|(m, desc)| {
                                                        let active = state.mode == m;
                                                        let cb = on_set_mode.clone();
                                                        let m_str = m.to_string();
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "onboard-mode-{m}"
                                                            )))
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
                                                            .focus(|s| {
                                                                s.shadow(ui::focus_ring_shadow())
                                                            })
                                                            .hover(|s| {
                                                                if active {
                                                                    s.bg(theme::bg_list_active())
                                                                } else {
                                                                    s.bg(theme::bg_input_hover())
                                                                }
                                                            })
                                                            .active(|s| s.opacity(0.75))
                                                            .tooltip(tooltip::tip(desc, None))
                                                            .text_size(theme::st(12.0))
                                                            .text_color(if active {
                                                                theme::ink_bright()
                                                            } else {
                                                                theme::ink_primary()
                                                            })
                                                            .cursor_pointer()
                                                            .on_click(move |_, w, cx| {
                                                                cx.stop_propagation();
                                                                cb(m_str.clone(), w, cx);
                                                            })
                                                            .child(m)
                                                    }),
                                                ))
                                                .child(
                                                    div()
                                                        .text_size(theme::st(11.0))
                                                        .text_color(theme::ink_muted())
                                                        .child(selected_mode_desc),
                                                ),
                                        )
                                    }),
                            )
                        })
                        .when(!state.logs.is_empty() || state.error.is_some(), |el| {
                            el.child(
                                div()
                                    .id("onboard-logs")
                                    .h(theme::s(150.0))
                                    .overflow_y_scroll()
                                    .p(theme::s(10.0))
                                    .rounded(theme::s(8.0))
                                    .bg(theme::bg_rail())
                                    .border_1()
                                    .border_color(theme::border_subtle())
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(11.5))
                                    .flex()
                                    .flex_col()
                                    .gap(theme::s(3.0))
                                    .children(state.logs.iter().map(|line| {
                                        div()
                                            .text_color(theme::ink_primary())
                                            .child(SharedString::from(line.clone()))
                                    }))
                                    .when_some(state.error.clone(), |box_el, err| {
                                        box_el.child(
                                            div()
                                                .text_color(theme::danger())
                                                .child(SharedString::from(format!("Error: {err}"))),
                                        )
                                    }),
                            )
                        })
                        .when(state.done, |el| {
                            let msg = state
                                .done_message
                                .clone()
                                .unwrap_or_else(|| "Server added and config.yaml reloaded.".into());
                            el.child(
                                div()
                                    .px(theme::s(10.0))
                                    .py(theme::s(6.0))
                                    .rounded(theme::s(6.0))
                                    .bg(theme::ready_tint())
                                    .border_1()
                                    .border_color(theme::ready())
                                    .text_size(theme::st(12.0))
                                    .text_color(theme::ready())
                                    .child(SharedString::from(msg)),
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
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(theme::st(11.5))
                                .text_color(theme::ink_muted())
                                .child(if is_join {
                                    "Connects directly via srv join"
                                } else {
                                    "Deploys and registers the host via srv add-server"
                                }),
                        )
                        .child(
                            div()
                                .id("onboard-start-btn")
                                .px(theme::s(14.0))
                                .py(theme::s(5.5))
                                .rounded(theme::s(6.0))
                                .bg(if is_running {
                                    theme::bg_input()
                                } else {
                                    theme::btn_primary_bg()
                                })
                                .when(is_running, |el| el.opacity(0.65))
                                .when(!is_running, |el| {
                                    el.tab_index(0)
                                        .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                        .hover(|s| s.bg(theme::btn_primary_hover()))
                                        .active(|s| s.opacity(0.75))
                                        .cursor_pointer()
                                        .on_click(move |_, w, cx| {
                                            cx.stop_propagation();
                                            on_start(w, cx);
                                        })
                                })
                                .text_size(theme::st(12.0))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(if is_running {
                                    theme::ink_muted()
                                } else {
                                    theme::btn_primary_fg()
                                })
                                .child(if is_running {
                                    if is_join {
                                        "Joining..."
                                    } else {
                                        "Deploying..."
                                    }
                                } else if is_join {
                                    "Join Server"
                                } else {
                                    "Connect & Install"
                                }),
                        ),
                ),
            "onboard-enter",
            Animation::new(Duration::from_millis(130)).with_easing(theme::ease_out_cubic),
            |el, delta| el.opacity(0.25 + 0.75 * delta),
        ))
        .into_any_element()
}

fn segmented_tab(
    id: &'static str,
    icon_path: &'static str,
    label: &'static str,
    active: bool,
    on_click: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex_1()
        .py(theme::s(6.0))
        .px(theme::s(10.0))
        .rounded(theme::s(6.0))
        .bg(if active {
            theme::bg_elevated()
        } else {
            gpui::rgba(0x00000000)
        })
        .border_1()
        .border_color(if active {
            theme::border_strong()
        } else {
            gpui::rgba(0x00000000)
        })
        .tab_index(0)
        .focus(|s| s.shadow(ui::focus_ring_shadow()))
        .hover(move |s| {
            if active {
                s.bg(theme::bg_elevated())
            } else {
                s.bg(theme::bg_input_hover())
            }
        })
        .active(|s| s.opacity(0.75))
        .flex()
        .items_center()
        .justify_center()
        .gap(theme::s(6.0))
        .cursor_pointer()
        .on_click(move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
        })
        .child(icons::icon(
            icon_path,
            13.0,
            if active {
                theme::accent_link()
            } else {
                theme::ink_muted()
            },
        ))
        .child(
            div()
                .text_size(theme::st(12.0))
                .font_weight(if active {
                    gpui::FontWeight::SEMIBOLD
                } else {
                    gpui::FontWeight::NORMAL
                })
                .text_color(if active {
                    theme::ink_bright()
                } else {
                    theme::ink_secondary()
                })
                .child(label),
        )
}

fn field_group(label: &'static str, input: Entity<TextInput>) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(theme::s(4.0))
        .child(
            div()
                .text_size(theme::st(11.5))
                .text_color(theme::ink_secondary())
                .child(label),
        )
        .child(input)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_invite_url_handles_bare_urls_and_srv_join_commands() {
        assert_eq!(
            extract_invite_url("https://srv.example.com/?key=abc123"),
            Some("https://srv.example.com/?key=abc123".to_string())
        );
        assert_eq!(
            extract_invite_url("  http://10.0.0.5:8443/#join=tok_99  "),
            Some("http://10.0.0.5:8443/#join=tok_99".to_string())
        );
        assert_eq!(
            extract_invite_url("srv join 'https://node.example.com/?key=xyz789'"),
            Some("https://node.example.com/?key=xyz789".to_string())
        );
        assert_eq!(
            extract_invite_url("srv join \"https://node.example.com/?key=xyz789\" --alias prod1"),
            Some("https://node.example.com/?key=xyz789".to_string())
        );
        assert_eq!(
            extract_invite_url("  'https://node.example.com/?key=quoted'  "),
            Some("https://node.example.com/?key=quoted".to_string())
        );
        assert_eq!(
            extract_join_alias("srv join 'https://node.example.com/?key=k' --alias prod1"),
            Some("prod1".to_string())
        );
        assert_eq!(
            extract_join_alias("srv join 'https://node.example.com/?key=k' --alias=staging"),
            Some("staging".to_string())
        );
        assert_eq!(extract_invite_url("root@203.0.113.10"), None);
        assert_eq!(extract_invite_url("srv1"), None);
        assert_eq!(extract_invite_url("   "), None);
    }
}
