use gpui::{
    div, prelude::*, px, rgb, Animation, AnimationExt, AnyElement, App, MouseButton, Pixels,
    Point, SharedString, Size, Window,
};
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::icons;
use crate::theme;
use crate::views::tooltip;

const CLOSING_DURATION_MS: u64 = 125;
const CLOSING_TTL_MS: u64 = 130;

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
        shortcut: Option<SharedString>,
        badge_accent: bool,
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
            shortcut: shortcut.map(SharedString::from),
            badge_accent: false,
            danger: false,
            on_select: Rc::new(on_select),
        }
    }

    pub fn item_badge(
        icon: &'static str,
        label: impl Into<String>,
        badge: Option<String>,
        badge_accent: bool,
        on_select: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self::Item {
            icon,
            label: label.into(),
            shortcut: badge.map(SharedString::from),
            badge_accent,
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
            shortcut: shortcut.map(SharedString::from),
            badge_accent: false,
            danger: true,
            on_select: Rc::new(on_select),
        }
    }
}

pub struct ClosingContextMenu {
    pub position: Point<Pixels>,
    pub items: Vec<ContextEntry>,
    pub anim_seq: u64,
    pub started_at: Instant,
}

#[derive(Default)]
pub struct ContextMenuState {
    pub open: bool,
    pub position: Point<Pixels>,
    pub items: Vec<ContextEntry>,
    pub anim_seq: u64,
    pub closing_card: Option<ClosingContextMenu>,
}

impl ContextMenuState {
    pub fn show(&mut self, position: Point<Pixels>, items: Vec<ContextEntry>) {
        if items.is_empty() {
            return;
        }
        self.closing_card = None;
        self.open = true;
        self.position = position;
        self.items = items;
        self.anim_seq = self.anim_seq.wrapping_add(1);
    }

    pub fn close(&mut self) {
        if !self.open {
            return;
        }
        self.open = false;
        if !self.items.is_empty() && !theme::reduced_motion() {
            let items = std::mem::take(&mut self.items);
            self.anim_seq = self.anim_seq.wrapping_add(1);
            self.closing_card = Some(ClosingContextMenu {
                position: self.position,
                items,
                anim_seq: self.anim_seq,
                started_at: Instant::now(),
            });
        } else {
            self.items.clear();
            self.closing_card = None;
        }
    }

    #[allow(dead_code)]
    pub fn is_closing(&self) -> bool {
        self.closing_card
            .as_ref()
            .is_some_and(|c| c.started_at.elapsed() < Duration::from_millis(CLOSING_TTL_MS))
    }

    #[allow(dead_code)]
    pub fn prune_closing(&mut self) {
        if self
            .closing_card
            .as_ref()
            .is_some_and(|c| c.started_at.elapsed() >= Duration::from_millis(CLOSING_TTL_MS))
        {
            self.closing_card = None;
        }
    }
}

fn estimate_menu_height(items: &[ContextEntry]) -> f32 {
    items
        .iter()
        .map(|it| match it {
            ContextEntry::Item { .. } => theme::sf(31.0),
            ContextEntry::SwatchRow { .. } => theme::sf(50.0),
            ContextEntry::Divider => theme::sf(10.0),
        })
        .sum::<f32>()
        + theme::sf(14.0)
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
    let menu_w = theme::sf(260.0);
    let est_h = estimate_menu_height(&state.items);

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
        .p(theme::s(6.0))
        .rounded(theme::s(14.0))
        .bg(theme::glass_surface())
        .border_1()
        .border_color(theme::glass_rim())
        .shadow(crate::views::ui::elevation_popover())
        .flex()
        .flex_col()
        .gap(px(1.5))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .children(state.items.iter().enumerate().map(|(idx, entry)| match entry {
            ContextEntry::Divider => div()
                .my(theme::s(4.0))
                .mx(theme::s(8.0))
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
                badge_accent,
                danger,
                on_select,
            } => {
                let cb = on_select.clone();
                let cls = on_close.clone();
                let is_danger = *danger;
                let is_accent_badge = *badge_accent;
                let ic = *icon;
                let lbl = label.clone();
                let sc = shortcut.clone();
                div()
                    .id(SharedString::from(format!("ctx-item-{seq}-{idx}")))
                    .h(theme::s(30.0))
                    .px(theme::s(10.0))
                    .rounded(theme::s(8.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(theme::s(10.0))
                    .cursor_pointer()
                    .hover(move |s| {
                        if is_danger {
                            s.bg(theme::danger_tint()).text_color(theme::danger())
                        } else {
                            s.bg(theme::bg_elevated()).text_color(theme::ink_bright())
                        }
                    })
                    .active(|s| s.opacity(0.76))
                    .on_click(move |_, w, cx| {
                        cx.stop_propagation();
                        cls(w, cx);
                        cb(w, cx);
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme::s(9.0))
                            .min_w_0()
                            .overflow_hidden()
                            .child(icons::icon(
                                ic,
                                13.5,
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
                                    .text_size(theme::st(12.5))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(if is_danger {
                                        theme::danger()
                                    } else {
                                        theme::ink_primary()
                                    })
                                    .child(SharedString::from(lbl)),
                            ),
                    )
                    .when_some(sc, |el, keys| {
                        if is_accent_badge {
                            el.child(
                                div()
                                    .flex_shrink_0()
                                    .whitespace_nowrap()
                                    .px(theme::s(6.0))
                                    .py(px(1.5))
                                    .rounded(theme::s(5.0))
                                    .bg(theme::accent_tint())
                                    .border_1()
                                    .border_color(theme::accent())
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme::accent_link())
                                    .child(keys),
                            )
                        } else {
                            el.child(
                                div()
                                    .flex_shrink_0()
                                    .whitespace_nowrap()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(11.0))
                                    .text_color(theme::ink_muted())
                                    .child(SharedString::from(tooltip::format_shortcut(keys.as_ref()))),
                            )
                        }
                    })
                    .into_any_element()
            }
        }));

    // Anchor motion to pointer origin: emerge upward when flipped above cursor, downward otherwise.
    let opened_above = y < f32::from(state.position.y) - 4.0;
    let slide_from = if opened_above { 6.0 } else { -6.0 };

    let animated_card: AnyElement = if theme::reduced_motion() {
        card.into_any_element()
    } else {
        card.with_animation(
            SharedString::from(format!("ctx-pop-{seq}")),
            Animation::new(Duration::from_millis(145)).with_easing(theme::ease_apple_spring),
            move |el, d| {
                el.opacity(0.15 + 0.85 * d)
                    .top(px(y + theme::sf((1.0 - d) * slide_from)))
            },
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

/// Renders a lightweight, 100% non-blocking exit ghost of the just-closed context menu.
/// Contains ZERO backdrop and ZERO mouse/scroll handlers so clicks immediately reach the workspace behind it.
#[allow(dead_code)]
pub fn render_closing_context_menu(
    state: &ContextMenuState,
    viewport: Size<Pixels>,
) -> Option<AnyElement> {
    if state.open || theme::reduced_motion() {
        return None;
    }
    let closing = state.closing_card.as_ref()?;
    if closing.started_at.elapsed() >= Duration::from_millis(CLOSING_TTL_MS) {
        return None;
    }

    let menu_w = theme::sf(260.0);
    let est_h = estimate_menu_height(&closing.items);
    let vh = f32::from(viewport.height).max(240.0);
    let max_h = (vh - 16.0).max(160.0);
    let clamped_h = est_h.min(max_h);
    let (x, y) = clamp_menu_origin(closing.position, menu_w, clamped_h, viewport);
    let seq = closing.anim_seq;

    let card = div()
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(menu_w))
        .max_h(px(max_h))
        .overflow_hidden()
        .p(theme::s(6.0))
        .rounded(theme::s(14.0))
        .bg(theme::glass_surface())
        .border_1()
        .border_color(theme::glass_rim())
        .shadow(crate::views::ui::elevation_popover())
        .flex()
        .flex_col()
        .gap(px(1.5))
        .children(closing.items.iter().map(render_closing_entry));

    Some(
        card.with_animation(
            SharedString::from(format!("ctx-close-{seq}")),
            Animation::new(Duration::from_millis(CLOSING_DURATION_MS))
                .with_easing(theme::ease_out_cubic),
            move |el, d| el.opacity(1.0 - d).top(px(y + theme::sf(d * 5.0))),
        )
        .into_any_element(),
    )
}

#[allow(dead_code)]
fn render_closing_entry(entry: &ContextEntry) -> AnyElement {
    match entry {
        ContextEntry::Divider => div()
            .my(theme::s(4.0))
            .mx(theme::s(8.0))
            .h(px(1.0))
            .bg(theme::border_subtle())
            .into_any_element(),
        ContextEntry::SwatchRow { label, swatches } => div()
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
                    .child(SharedString::from(label.clone())),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme::s(6.0))
                    .children(swatches.iter().map(|sw| {
                        let active = sw.active;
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
                            .w(theme::s(20.0))
                            .h(theme::s(20.0))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(active, |el| {
                                el.bg(theme::bg_list_active())
                                    .border_1()
                                    .border_color(theme::accent())
                            })
                            .child(dot)
                    })),
            )
            .into_any_element(),
        ContextEntry::Item {
            icon,
            label,
            shortcut,
            badge_accent,
            danger,
            ..
        } => {
            let is_danger = *danger;
            let is_accent_badge = *badge_accent;
            let sc = shortcut.clone();
            div()
                .h(theme::s(30.0))
                .px(theme::s(10.0))
                .rounded(theme::s(8.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(theme::s(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::s(9.0))
                        .min_w_0()
                        .overflow_hidden()
                        .child(icons::icon(
                            *icon,
                            13.5,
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
                                .text_size(theme::st(12.5))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(if is_danger {
                                    theme::danger()
                                } else {
                                    theme::ink_primary()
                                })
                                .child(SharedString::from(label.clone())),
                        ),
                )
                .when_some(sc, |el, keys| {
                    if is_accent_badge {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .whitespace_nowrap()
                                .px(theme::s(6.0))
                                .py(px(1.5))
                                .rounded(theme::s(5.0))
                                .bg(theme::accent_tint())
                                .border_1()
                                .border_color(theme::accent())
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(10.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme::accent_link())
                                .child(keys),
                        )
                    } else {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .whitespace_nowrap()
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(11.0))
                                .text_color(theme::ink_muted())
                                .child(SharedString::from(tooltip::format_shortcut(keys.as_ref()))),
                        )
                    }
                })
                .into_any_element()
        }
    }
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

    #[test]
    fn context_menu_closing_lifecycle_is_non_blocking_and_prunes_cleanly() {
        let mut st = ContextMenuState::default();
        assert!(!st.is_closing());

        st.show(
            point(px(40.0), px(60.0)),
            vec![ContextEntry::item(icons::COPY, "Copy", Some("Ctrl+C"), |_, _| {})],
        );
        assert!(st.open);
        assert!(!st.is_closing());

        st.close();
        assert!(!st.open);
        assert!(st.items.is_empty());
        if !theme::reduced_motion() {
            assert!(st.is_closing());
            assert!(st.closing_card.is_some());
            // Duplicate close() while already closed must not clobber the active exit animation.
            st.close();
            assert!(st.closing_card.is_some());
            // Re-opening interrupts and clears any in-flight closing ghost.
            st.show(
                point(px(80.0), px(90.0)),
                vec![ContextEntry::item(icons::COPY, "Copy", None, |_, _| {})],
            );
            assert!(!st.is_closing());
            assert!(st.closing_card.is_none());
            // Expired closing card prunes cleanly.
            st.close();
            if let Some(ref mut c) = st.closing_card {
                c.started_at = Instant::now() - Duration::from_millis(CLOSING_TTL_MS + 10);
            }
            assert!(!st.is_closing());
            st.prune_closing();
            assert!(st.closing_card.is_none());
        }
    }
}
