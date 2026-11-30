use gpui::{div, prelude::*, px, AnyView, App, Context, SharedString, Window};

use crate::theme;

struct TooltipView {
    label: SharedString,
    shortcut: Option<&'static str>,
}

impl Render for TooltipView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(theme::s(8.0))
            .py(theme::s(4.0))
            .rounded(theme::s(6.0))
            .bg(theme::bg_surface())
            .border_1()
            .border_color(theme::border_widget())
            .shadow_md()
            .flex()
            .items_center()
            .gap(theme::s(8.0))
            .child(
                div()
                    .whitespace_nowrap()
                    .text_size(theme::st(11.0))
                    .text_color(theme::ink_bright())
                    .child(self.label.clone()),
            )
            .when_some(self.shortcut, |el, keys| {
                el.child(
                    div()
                        .px(theme::s(4.5))
                        .py(px(1.0))
                        .rounded(theme::s(4.0))
                        .bg(theme::bg_canvas())
                        .border_1()
                        .border_color(theme::border_strong())
                        .whitespace_nowrap()
                        .font_family(theme::mono_font_family())
                        .text_size(theme::st(9.5))
                        .text_color(theme::ink_secondary())
                        .child(keys),
                )
            })
    }
}

/// Builds a GPUI hover tooltip closure with label and optional shortcut badge.
pub fn tip(
    label: impl Into<SharedString>,
    shortcut: Option<&'static str>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let label = label.into();
    move |_window, cx| {
        let lbl = label.clone();
        cx.new(|_| TooltipView {
            label: lbl,
            shortcut,
        })
        .into()
    }
}
