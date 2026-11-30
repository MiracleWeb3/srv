use gpui::{
    div, prelude::*, px, Animation, AnimationExt, AnyElement, Context, Entity, MouseButton,
    SharedString, Window,
};
use std::time::Duration;

use crate::icons;
use crate::theme;
use crate::views::text_input::TextInput;

pub struct OnboardState {
    pub open: bool,
    pub target_input: Entity<TextInput>,
    pub alias_input: Entity<TextInput>,
    pub domain_input: Entity<TextInput>,
    pub mode: String,
    pub running: bool,
    pub logs: Vec<String>,
    pub error: Option<String>,
    pub done: bool,
}

impl OnboardState {
    pub fn new(cx: &mut Context<crate::views::workspace::Workspace>) -> Self {
        Self {
            open: false,
            target_input: cx
                .new(|cx| TextInput::new("root@203.0.113.10 or ssh-alias", cx).with_monospace(true)),
            alias_input: cx.new(|cx| TextInput::new("srv3 (optional)", cx).with_monospace(true)),
            domain_input: cx
                .new(|cx| TextInput::new("srv.example.com (optional)", cx).with_monospace(true)),
            mode: "auto".to_string(),
            running: false,
            logs: Vec::new(),
            error: None,
            done: false,
        }
    }

    pub fn reset(&mut self, cx: &mut gpui::App) {
        self.logs.clear();
        self.error = None;
        self.done = false;
        self.running = false;
        self.target_input.update(cx, |i, cx| i.clear(cx));
        self.alias_input.update(cx, |i, cx| i.clear(cx));
        self.domain_input.update(cx, |i, cx| i.clear(cx));
    }
}

pub fn render_onboard_modal(
    state: &OnboardState,
    on_set_mode: impl Fn(String, &mut Window, &mut gpui::App) + 'static + Clone,
    on_start: impl Fn(&mut Window, &mut gpui::App) + 'static + Clone,
    on_close: impl Fn(&mut Window, &mut gpui::App) + 'static + Clone,
) -> AnyElement {
    let close_bg = on_close.clone();
    let close_btn = on_close.clone();
    let modes = ["auto", "full-node", "user-node", "ssh-only"];

    div()
        .id("onboard-backdrop")
        .absolute()
        .inset_0()
        .bg(theme::bg_overlay())
        .flex()
        .justify_center()
        .items_center()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            close_bg(window, cx);
        })
        .child(
            div()
                .w(theme::s(560.0))
                .max_h(theme::s(580.0))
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
                                .child(icons::icon(icons::PLUG, 15.0, theme::accent_link()))
                                .child(
                                    div()
                                        .text_size(theme::st(13.0))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(theme::ink_bright())
                                        .child("Remote-SSH: Add Server"),
                                ),
                        )
                        .child(
                            div()
                                .w(theme::s(24.0))
                                .h(theme::s(24.0))
                                .rounded(theme::s(6.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .hover(|s| s.bg(theme::bg_elevated()))
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, w, cx| close_btn(w, cx))
                                .child(icons::icon(icons::CLOSE, 14.0, theme::ink_primary())),
                        ),
                )
                .child(
                    div()
                        .p(theme::s(16.0))
                        .flex()
                        .flex_col()
                        .gap(theme::s(12.0))
                        .child(field_group(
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
                                        .child(field_group("Alias", state.alias_input.clone())),
                                )
                                .child(div().flex_1().child(field_group(
                                    "Custom Domain",
                                    state.domain_input.clone(),
                                ))),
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
                                        .child("Deployment Mode"),
                                )
                                .child(div().flex().gap(theme::s(6.0)).children(modes.into_iter().map(
                                    |m| {
                                        let active = state.mode == m;
                                        let cb = on_set_mode.clone();
                                        let m_str = m.to_string();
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
                                            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                                cb(m_str.clone(), w, cx);
                                            })
                                            .child(m)
                                    },
                                ))),
                        )
                        .when(!state.logs.is_empty() || state.error.is_some(), |el| {
                            el.child(
                                div()
                                    .id("onboard-logs")
                                    .h(theme::s(160.0))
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
                                    .child("Server added and config.yaml reloaded."),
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
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(theme::st(11.5))
                                .text_color(theme::ink_muted())
                                .child("Delegates to local `srv add-server` CLI"),
                        )
                        .child(
                            div()
                                .px(theme::s(14.0))
                                .py(theme::s(5.0))
                                .rounded(theme::s(6.0))
                                .bg(if state.running {
                                    theme::bg_input()
                                } else {
                                    theme::btn_primary_bg()
                                })
                                .hover(|s| {
                                    if state.running {
                                        s.bg(theme::bg_input())
                                    } else {
                                        s.bg(theme::btn_primary_hover())
                                    }
                                })
                                .text_size(theme::st(12.0))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(if state.running {
                                    theme::ink_muted()
                                } else {
                                    theme::btn_primary_fg()
                                })
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                    on_start(w, cx);
                                })
                                .child(if state.running {
                                    "Deploying..."
                                } else {
                                    "Connect & Install"
                                }),
                        ),
                )
                .with_animation(
                    "onboard-enter",
                    Animation::new(Duration::from_millis(160)).with_easing(theme::ease_out_cubic),
                    |el, delta| el.mt(px((1.0 - delta) * 14.0)).opacity(0.4 + 0.6 * delta),
                ),
        )
        .into_any_element()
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
