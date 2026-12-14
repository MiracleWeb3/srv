use gpui::{
    div, prelude::*, px, rgb, Animation, AnimationExt, AnyElement, App, MouseButton, Pixels,
    Point, SharedString, Size, Window,
};
use std::rc::Rc;
use std::time::Duration;

use crate::icons;
use crate::theme;
use crate::views::tooltip;

#[derive(Clone)]
pub struct SwatchOption {
    pub label: String,
    pub color: Option<u32>,
    pub active: bool,
    pub on_select: Rc<dyn Fn(&mut Window, &mut App)>,
}

#[derive(Clone)]
pub enum ContextEntry {
    Item {
        icon: &'static str,
        label: String,
        shortcut: Option<&'static str>,
        danger: bool,
        on_select: Rc<dyn Fn(&mut Window, &mut App)>,
    },
    SwatchRow {
        label: String,
        swatches: Vec<SwatchOption>,
    },
    Divider,
}

impl ContextEntry {
    pub fn item(
        icon: &'static str,
        label: impl Into<String>,
        shortcut: Option<&'static str>,
        on_select: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self::Item {
            icon,
            label: label.into(),
            shortcut,
            danger: false,
            on_select: Rc::new(on_select),
        }
    }

    pub fn danger(
        icon: &'static str,
        label: impl Into<String>,
        shortcut: Option<&'static str>,
        on_select: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self::Item {
            icon,
            label: label.into(),
            shortcut,
            danger: true,
            on_select: Rc::new(on_select),
        }
    }
}

#[derive(Default)]
pub struct ContextMenuState {
    pub open: bool,
    pub position: Point<Pixels>,
    pub items: Vec<ContextEntry>,
    pub anim_seq: u64,
}

impl ContextMenuState {
    pub fn show(&mut self, position: Point<Pixels>, items: Vec<ContextEntry>) {
        if items.is_empty() {
            return;
        }
        self.open = true;
        self.position = position;
        self.items = items;
        self.anim_seq = self.anim_seq.wrapping_add(1);
    }

    pub fn close(&mut self) {
        self.open = false;
        self.items.clear();
    }
}

pub fn clamp_menu_origin(
    pos: Point<Pixels>,
    menu_w: f32,
    menu_h: f32,
    viewport: Size<Pixels>,
) -> (f32, f32) {
    let vw = f32::from(viewport.width).max(320.0);
    let vh = f32::from(viewport.height).max(240.0);
    let pad = 8.0;
    let mut x = f32::from(pos.x);
    let mut y = f32::from(pos.y);
    if x + menu_w + pad > vw {
        x = (vw - menu_w - pad).max(pad);
    }
    if y + menu_h + pad > vh {
        y = (y - menu_h).max(pad).min((vh - menu_h - pad).max(pad));
    }
    (x.max(pad), y.max(pad))
}

pub fn render_context_menu(
    state: &ContextMenuState,
    viewport: Size<Pixels>,
    on_close: impl Fn(&mut Window, &mut App) + 'static + Clone,
) -> AnyElement {
    let menu_w = theme::sf(232.0);
    let est_h: f32 = state
        .items
        .iter()
        .map(|it| match it {
            ContextEntry::Item { .. } => theme::sf(28.0),
            ContextEntry::SwatchRow { .. } => theme::sf(48.0),
            ContextEntry::Divider => theme::sf(9.0),
        })
        .sum::<f32>()
        + theme::sf(12.0);

    let vh = f32::from(viewport.height).max(240.0);
    let clamped_h = est_h.min((vh - 16.0).max(160.0));
    let (x, y) = clamp_menu_origin(state.position, menu_w, clamped_h, viewport);
    let close_l = on_close.clone();
    let close_r = on_close.clone();
    let seq = state.anim_seq;

    let card = div()
        .id("ctx-menu-card")
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(menu_w))
        .max_h(px((vh - 16.0).max(160.0)))
        .overflow_y_scroll()
        .py(theme::s(4.0))
        .px(theme::s(4.0))
        .rounded(theme::s(8.0))
        .bg(theme::bg_surface())
        .border_1()
        .border_color(theme::border_widget())
        .shadow_lg()
        .flex()
        .flex_col()
        .gap(px(1.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .children(state.items.iter().enumerate().map(|(idx, entry)| match entry {
            ContextEntry::Divider => div()
                .my(theme::s(3.0))
                .mx(theme::s(6.0))
                .h(px(1.0))
                .bg(theme::border_subtle())
                .into_any_element(),
            ContextEntry::SwatchRow { label, swatches } => {
                let lbl = label.clone();
                let cls_base = on_close.clone();
                div()
                    .px(theme::s(8.0))
                    .py(theme::s(5.0))
                    .flex()
                    .flex_col()
                    .gap(theme::s(5.0))
                    .child(
                        div()
                            .text_size(theme::st(10.5))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(theme::ink_muted())
                            .child(SharedString::from(lbl)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme::s(6.0))
                            .children(swatches.iter().enumerate().map(|(sidx, sw)| {
                                let cb = sw.on_select.clone();
                                let cls = cls_base.clone();
                                let active = sw.active;
                                let tip = sw.label.clone();
                                let dot = match sw.color {
                                    Some(hex) => div()
                                        .w(theme::s(14.0))
                                        .h(theme::s(14.0))
                                        .rounded_full()
                                        .bg(rgb(hex))
                                        .border_1()
                                        .border_color(if active {
                                            theme::ink_bright()
                                        } else {
                                            theme::glass_rim()
                                        }),
                                    None => div()
                                        .w(theme::s(14.0))
                                        .h(theme::s(14.0))
                                        .rounded_full()
                                        .bg(theme::bg_elevated())
                                        .border_1()
                                        .border_color(if active {
                                            theme::accent_link()
                                        } else {
                                            theme::border_widget()
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_size(theme::st(8.5))
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(theme::ink_secondary())
                                        .child("A"),
                                };
                                div()
                                    .id(SharedString::from(format!("ctx-sw-{seq}-{idx}-{sidx}")))
                                    .w(theme::s(20.0))
                                    .h(theme::s(20.0))
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .when(active, |el| {
                                        el.bg(theme::bg_list_active())
                                            .border_1()
                                            .border_color(theme::accent())
                                    })
                                    .when(!active, |el| el.hover(|s| s.bg(theme::bg_elevated())))
                                    .active(|s| s.opacity(0.75))
                                    .tooltip(tooltip::tip(tip, None))
                                    .on_click(move |_, w, cx| {
                                        cx.stop_propagation();
                                        cls(w, cx);
                                        cb(w, cx);
                                    })
                                    .child(dot)
                            })),
                    )
                    .into_any_element()
            }
            ContextEntry::Item {
                icon,
                label,
                shortcut,
                danger,
                on_select,
            } => {
                let cb = on_select.clone();
                let cls = on_close.clone();
                let is_danger = *danger;
                let ic = *icon;
                let lbl = label.clone();
                let sc = *shortcut;
                div()
                    .id(SharedString::from(format!("ctx-item-{seq}-{idx}")))
                    .h(theme::s(26.0))
                    .px(theme::s(8.0))
                    .rounded(theme::s(5.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(theme::s(8.0))
                    .cursor_pointer()
                    .hover(move |s| {
                        if is_danger {
                            s.bg(theme::danger_tint()).text_color(theme::danger())
                        } else {
                            s.bg(theme::bg_list_active()).text_color(theme::ink_bright())
                        }
                    })
                    .active(|s| s.opacity(0.78))
                    .on_click(move |_, w, cx| {
                        cx.stop_propagation();
                        cls(w, cx);
                        cb(w, cx);
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme::s(8.0))
                            .min_w_0()
                            .overflow_hidden()
                            .child(icons::icon(
                                ic,
                                13.0,
                                if is_danger {
                                    theme::danger()
                                } else {
                                    theme::ink_secondary()
                                },
                            ))
                            .child(
                                div()
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .text_size(theme::st(12.0))
                                    .text_color(if is_danger {
                                        theme::danger()
                                    } else {
                                        theme::ink_primary()
                                    })
                                    .child(SharedString::from(lbl)),
                            ),
                    )
                    .when_some(sc, |el, keys| {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .whitespace_nowrap()
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(11.0))
                                .text_color(theme::ink_muted())
                                .child(SharedString::from(tooltip::format_shortcut(keys))),
                        )
                    })
                    .into_any_element()
            }
        }));

    let animated_card: AnyElement = if theme::reduced_motion() {
        card.into_any_element()
    } else {
        card.with_animation(
            SharedString::from(format!("ctx-pop-{seq}")),
            Animation::new(Duration::from_millis(120)).with_easing(theme::ease_out_quart),
            |el, d| el.opacity(0.2 + 0.8 * d),
        )
        .into_any_element()
    };

    div()
        .id("ctx-menu-backdrop")
        .absolute()
        .inset_0()
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            close_l(w, cx);
        })
        .on_mouse_down(MouseButton::Right, move |_, w, cx| {
            cx.stop_propagation();
            close_r(w, cx);
        })
        .child(animated_card)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, size};

    #[test]
    fn context_menu_clamps_inside_viewport_edges() {
        let vp = size(px(1000.0), px(700.0));
        // Near bottom-right corner: flips inside viewport without clipping.
        let (x, y) = clamp_menu_origin(point(px(950.0), px(680.0)), 230.0, 220.0, vp);
        assert!(x + 230.0 <= 1000.0);
        assert!(y + 220.0 <= 700.0);
        assert!(x >= 8.0 && y >= 8.0);
    }
}
