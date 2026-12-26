use gpui::{
    div, point, prelude::*, px, radians, relative, rgb, svg, Animation, AnimationExt, AnyElement,
    App, Bounds, BoxShadow, Element, ElementId, FontWeight, GlobalElementId, InspectorElementId,
    LayoutId, MouseButton, Pixels, Point, Rgba, SharedString, Size, Transformation, Window,
};
use std::f32::consts::FRAC_PI_2;
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::icons;
use crate::theme;
use crate::views::context_menu::clamp_menu_origin;
use crate::views::tooltip;

/// Recessed fill for macOS segmented controls, steppers, and pop-up buttons.
pub fn recessed_control_bg() -> Rgba {
    if theme::is_light_theme() {
        theme::bg_input()
    } else {
        theme::bg_canvas()
    }
}

/// Elevated fill for the active pill inside a macOS segmented control.
pub fn active_segment_bg() -> Rgba {
    if theme::is_light_theme() {
        theme::bg_surface()
    } else {
        theme::bg_elevated()
    }
}

/// Visible macOS keyboard focus halo (2px outer ring with zero layout shift).
pub fn focus_ring_shadow() -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: theme::focus().into(),
        offset: point(px(0.0), px(0.0)),
        blur_radius: px(0.0),
        spread_radius: px(2.0),
    }]
}

/// Dual-layer physical Apple elevation shadow (tight contact + soft ambient) for cards & surfaces.
pub fn elevation_card() -> Vec<BoxShadow> {
    if theme::is_light_theme() {
        vec![
            BoxShadow {
                color: gpui::rgba(0x00000014).into(),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(3.0),
                spread_radius: px(0.0),
            },
            BoxShadow {
                color: gpui::rgba(0x00000012).into(),
                offset: point(px(0.0), px(6.0)),
                blur_radius: px(18.0),
                spread_radius: px(-2.0),
            },
        ]
    } else {
        vec![
            BoxShadow {
                color: gpui::rgba(0x00000048).into(),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(3.0),
                spread_radius: px(0.0),
            },
            BoxShadow {
                color: gpui::rgba(0x00000038).into(),
                offset: point(px(0.0), px(8.0)),
                blur_radius: px(22.0),
                spread_radius: px(-3.0),
            },
        ]
    }
}

/// Dual-layer physical Apple popover shadow (context menus, transfers, pane settings).
pub fn elevation_popover() -> Vec<BoxShadow> {
    if theme::is_light_theme() {
        vec![
            BoxShadow {
                color: gpui::rgba(0x0000001A).into(),
                offset: point(px(0.0), px(1.5)),
                blur_radius: px(4.0),
                spread_radius: px(0.0),
            },
            BoxShadow {
                color: gpui::rgba(0x00000024).into(),
                offset: point(px(0.0), px(12.0)),
                blur_radius: px(30.0),
                spread_radius: px(-3.0),
            },
        ]
    } else {
        vec![
            BoxShadow {
                color: gpui::rgba(0x00000066).into(),
                offset: point(px(0.0), px(2.0)),
                blur_radius: px(5.0),
                spread_radius: px(0.0),
            },
            BoxShadow {
                color: gpui::rgba(0x0000007A).into(),
                offset: point(px(0.0), px(16.0)),
                blur_radius: px(38.0),
                spread_radius: px(-4.0),
            },
        ]
    }
}

/// Deep floating Apple sheet/modal shadow (Spotlight Palette, Quick Look, New Session, Mission Control).
pub fn elevation_modal() -> Vec<BoxShadow> {
    if theme::is_light_theme() {
        vec![
            BoxShadow {
                color: gpui::rgba(0x0000001F).into(),
                offset: point(px(0.0), px(2.0)),
                blur_radius: px(6.0),
                spread_radius: px(0.0),
            },
            BoxShadow {
                color: gpui::rgba(0x00000033).into(),
                offset: point(px(0.0), px(20.0)),
                blur_radius: px(48.0),
                spread_radius: px(-4.0),
            },
        ]
    } else {
        vec![
            BoxShadow {
                color: gpui::rgba(0x00000080).into(),
                offset: point(px(0.0), px(3.0)),
                blur_radius: px(8.0),
                spread_radius: px(0.0),
            },
            BoxShadow {
                color: gpui::rgba(0x000000A6).into(),
                offset: point(px(0.0), px(24.0)),
                blur_radius: px(56.0),
                spread_radius: px(-4.0),
            },
        ]
    }
}

/// Crisp floating capsule elevation for Dynamic Island & HUD pills.
pub fn elevation_island() -> Vec<BoxShadow> {
    if theme::is_light_theme() {
        vec![
            BoxShadow {
                color: gpui::rgba(0x00000018).into(),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(4.0),
                spread_radius: px(0.0),
            },
            BoxShadow {
                color: gpui::rgba(0x00000022).into(),
                offset: point(px(0.0), px(10.0)),
                blur_radius: px(24.0),
                spread_radius: px(-2.0),
            },
        ]
    } else {
        vec![
            BoxShadow {
                color: gpui::rgba(0x00000066).into(),
                offset: point(px(0.0), px(2.0)),
                blur_radius: px(6.0),
                spread_radius: px(0.0),
            },
            BoxShadow {
                color: gpui::rgba(0x0000008A).into(),
                offset: point(px(0.0), px(12.0)),
                blur_radius: px(28.0),
                spread_radius: px(-2.0),
            },
        ]
    }
}

/// Paints a squircle icon with a bottom-right corner badge as a later sibling outside the
/// squircle's border, using an opaque cutout disc so GPUI's border-after-children pass and
/// inner dot pulse animations can never slice or bleed through the badge.
pub fn squircle_with_corner_badge(
    size: Pixels,
    squircle: AnyElement,
    badge_outer: Pixels,
    offset: Pixels,
    ring_bg: Rgba,
    badge_inner: AnyElement,
) -> AnyElement {
    div()
        .relative()
        .w(size)
        .h(size)
        .flex_shrink_0()
        .child(squircle)
        .child(
            div()
                .absolute()
                .right(offset)
                .bottom(offset)
                .w(badge_outer)
                .h(badge_outer)
                .rounded_full()
                .bg(ring_bg)
                .flex()
                .items_center()
                .justify_center()
                .child(badge_inner),
        )
        .into_any_element()
}

/// Crisp straight left accent bar for rounded list rows (avoids GPUI's curved single-edge
/// border artifact when `.border_l_2()` is combined with `.rounded(...)`).
pub fn left_accent_pill(color: Rgba, inset_y: Pixels) -> AnyElement {
    div()
        .absolute()
        .left(px(2.0))
        .top(inset_y)
        .bottom(inset_y)
        .w(px(2.5))
        .rounded_full()
        .bg(color)
        .into_any_element()
}

/// Applies a GPUI animation when Reduce Motion is off; otherwise renders the settled (`delta = 1.0`) element
/// without scheduling animation frames.
pub fn maybe_animate<E: IntoElement + 'static>(
    el: E,
    id: impl Into<ElementId>,
    animation: Animation,
    animator: impl Fn(E, f32) -> E + 'static,
) -> AnyElement {
    if theme::reduced_motion() {
        animator(el, 1.0).into_any_element()
    } else {
        el.with_animation(id, animation, animator).into_any_element()
    }
}

/// Button emphasis variants aligned with Apple HIG `buttons.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonStyle {
    Prominent,
    Secondary,
    Destructive,
    Plain,
}

/// Shared macOS push button primitive.
pub fn push_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    style: ButtonStyle,
    disabled: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let label_str: SharedString = label.into();
    let base = div()
        .id(id.into())
        .flex_shrink_0()
        .px(theme::s(match style {
            ButtonStyle::Prominent => 14.0,
            ButtonStyle::Secondary => 11.0,
            ButtonStyle::Destructive => 10.0,
            ButtonStyle::Plain => 8.0,
        }))
        .py(theme::s(match style {
            ButtonStyle::Prominent => 6.5,
            _ => 5.0,
        }))
        .rounded(theme::s(7.0))
        .text_size(theme::st(12.5))
        .font_weight(match style {
            ButtonStyle::Prominent => FontWeight::SEMIBOLD,
            _ => FontWeight::MEDIUM,
        })
        .whitespace_nowrap();

    let styled = match style {
        ButtonStyle::Prominent => base
            .bg(theme::btn_primary_bg())
            .text_color(theme::btn_primary_fg())
            .when(!disabled, |el| el.hover(|s| s.bg(theme::btn_primary_hover()))),
        ButtonStyle::Secondary => base
            .bg(theme::bg_input())
            .text_color(theme::ink_primary())
            .when(!disabled, |el| {
                el.hover(|s| s.bg(theme::bg_input_hover()).text_color(theme::ink_bright()))
            }),
        ButtonStyle::Destructive => base
            .text_color(theme::danger())
            .when(!disabled, |el| el.hover(|s| s.bg(theme::danger_tint()))),
        ButtonStyle::Plain => base
            .text_color(theme::accent_link())
            .when(!disabled, |el| el.hover(|s| s.bg(theme::bg_elevated()))),
    };

    styled
        .when(disabled, |el| el.opacity(0.42))
        .when(!disabled, |el| {
            el.tab_index(0)
                .focus(|s| s.shadow(focus_ring_shadow()))
                .active(move |s| match style {
                    ButtonStyle::Prominent => s.bg(theme::btn_primary_hover()).opacity(0.90),
                    ButtonStyle::Secondary => s.bg(theme::bg_elevated()).opacity(0.92),
                    ButtonStyle::Destructive => s.bg(theme::danger_tint()).opacity(0.88),
                    ButtonStyle::Plain => s.bg(theme::bg_input_hover()).opacity(0.88),
                })
                .cursor_pointer()
                // Apple HIG: pointer clicks trigger immediate :active press without sticking a keyboard focus ring.
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    on_click(w, cx);
                })
        })
        .child(label_str)
        .into_any_element()
}

/// Authentic borderless macOS System Settings / Tahoe Inset Grouped Card.
/// Uses surface elevation + light-mode ambient shadow instead of harsh 1px wireframe boxes,
/// with quiet hairline separators inset ONLY between sibling rows.
pub fn inset_group(
    title: Option<&str>,
    footer: Option<&str>,
    rows: Vec<AnyElement>,
) -> AnyElement {
    inset_group_with_inset(title, footer, 14.0, rows)
}

pub fn inset_group_with_inset(
    title: Option<&str>,
    footer: Option<&str>,
    divider_left_inset: f32,
    rows: Vec<AnyElement>,
) -> AnyElement {
    let mut card = div()
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .rounded(theme::s(12.0))
        .bg(theme::bg_surface())
        .when(theme::is_light_theme(), |el| el.shadow_sm())
        .overflow_hidden()
        .flex()
        .flex_col();

    for (idx, row) in rows.into_iter().enumerate() {
        if idx > 0 {
            card = card.child(
                div()
                    .w_full()
                    .pl(theme::s(divider_left_inset))
                    .pr(theme::s(14.0))
                    .child(div().w_full().h(px(1.0)).bg(theme::border_subtle())),
            );
        }
        card = card.child(div().w_full().min_w_0().child(row));
    }

    let mut wrap = div()
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(theme::s(6.0));

    if let Some(heading) = title {
        wrap = wrap.child(
            div()
                .w_full()
                .min_w_0()
                .truncate()
                .px(theme::s(12.0))
                .text_size(theme::st(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme::ink_secondary())
                .child(SharedString::from(heading.to_string())),
        );
    }

    wrap = wrap.child(card);

    if let Some(note) = footer {
        wrap = wrap.child(
            div()
                .min_w_0()
                .overflow_hidden()
                .px(theme::s(12.0))
                .text_size(theme::st(11.0))
                .text_color(theme::ink_muted())
                .child(SharedString::from(note.to_string())),
        );
    }

    wrap.into_any_element()
}

/// Shared macOS form row: leading title + optional muted subtitle, trailing native control.
pub fn form_row(
    label: impl Into<SharedString>,
    sub: Option<&str>,
    disabled: bool,
    control: AnyElement,
) -> AnyElement {
    let label_s: SharedString = label.into();
    let sub_s = sub.map(|s| SharedString::from(s.to_string()));
    div()
        .w_full()
        .px(theme::s(14.0))
        .py(theme::s(10.0))
        .min_h(theme::s(40.0))
        .overflow_hidden()
        .when(disabled, |el| el.opacity(0.42))
        .flex()
        .items_center()
        .justify_between()
        .gap(theme::s(14.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .flex_col()
                .gap(theme::s(2.0))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .truncate()
                        .text_size(theme::st(13.0))
                        .text_color(theme::ink_primary())
                        .child(label_s),
                )
                .when_some(sub_s, |el, caption| {
                    el.child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .text_size(theme::st(11.0))
                            .text_color(theme::ink_muted())
                            .child(caption),
                    )
                }),
        )
        .child(div().flex_shrink_0().child(control))
        .into_any_element()
}

fn toggle_metrics(scale: f32) -> (f32, f32, f32, f32, f32) {
    let track_w = (38.0 * scale).round().max(1.0);
    let pad_x = (2.0 * scale).round().max(1.0);
    let thumb_sz = (18.0 * scale).round().max(1.0);
    let track_h = thumb_sz + 2.0 * pad_x;
    let travel = (track_w - 2.0 * pad_x - thumb_sz).max(0.0);
    (track_w, track_h, pad_x, thumb_sz, travel)
}

/// Shared macOS Toggle Switch row with optional spring-eased knob animation.
#[allow(clippy::too_many_arguments)]
pub fn toggle_row(
    label: &'static str,
    sub: Option<&str>,
    enabled: bool,
    disabled: bool,
    anim_seq: Option<u64>,
    reduced_motion: bool,
    on_toggle: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let (track_w, track_h, pad_x, thumb_sz, travel) = toggle_metrics(theme::ui_scale());
    let thumb_base = div()
        .flex_shrink_0()
        .w(px(thumb_sz))
        .h(px(thumb_sz))
        .rounded(px(thumb_sz * 0.5))
        .bg(rgb(0xFFFFFF))
        .shadow_sm();

    let no_motion = reduced_motion || theme::reduced_motion();
    let thumb: AnyElement = if let (Some(seq), false) = (anim_seq, no_motion) {
        let from_x = if enabled { 0.0 } else { travel };
        let to_x = if enabled { travel } else { 0.0 };
        thumb_base
            .with_animation(
                SharedString::from(format!("sw-knob-{label}-{seq}")),
                Animation::new(Duration::from_millis(185)).with_easing(theme::ease_apple_spring),
                move |el, d| {
                    let x = (from_x + (to_x - from_x) * d).clamp(0.0, travel);
                    el.ml(px(x))
                },
            )
            .into_any_element()
    } else {
        thumb_base
            .ml(px(if enabled { travel } else { 0.0 }))
            .into_any_element()
    };

    let switch_el = div()
        .id(SharedString::from(format!("toggle-{label}")))
        .flex_shrink_0()
        .w(px(track_w))
        .h(px(track_h))
        .px(px(pad_x))
        .rounded(px(track_h * 0.5))
        .bg(if enabled {
            theme::switch_on_bg()
        } else {
            recessed_control_bg()
        })
        .flex()
        .items_center()
        .when(!disabled, |el| {
            el.tab_index(0)
                .focus(|s| s.shadow(focus_ring_shadow()))
                .hover(move |s| {
                    if enabled {
                        s.opacity(0.92)
                    } else {
                        s.bg(theme::bg_elevated())
                    }
                })
                .active(|s| s.opacity(0.82))
                .tooltip(tooltip::tip(
                    if enabled {
                        "On — click to turn off"
                    } else {
                        "Off — click to turn on"
                    },
                    None,
                ))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    on_toggle(w, cx);
                })
        })
        .child(thumb)
        .into_any_element();

    form_row(label, sub, disabled, switch_el)
}

/// Shared macOS Segmented Control row (borderless recessed capsule + elevated active segment).
pub fn segmented_row(
    label: &'static str,
    sub: Option<&str>,
    current: &str,
    options: &[(&'static str, &'static str)],
    on_pick: impl Fn(String, &mut Window, &mut App) + 'static + Clone,
) -> AnyElement {
    let cur = current.to_string();
    let reduced = theme::reduced_motion();
    let seg_px = if options.len() >= 4 {
        theme::s(7.5)
    } else {
        theme::s(10.0) + px(1.0)
    };
    let control = div()
        .p(px(2.0))
        .rounded(theme::s(8.0))
        .bg(recessed_control_bg())
        .overflow_hidden()
        .flex()
        .items_center()
        .gap(theme::s(2.0))
        .children(options.iter().map(|&(title, val)| {
            let active = cur == val;
            let cb = on_pick.clone();
            let val_s = val.to_string();
            let active_pill: Option<AnyElement> = active.then(|| {
                let pill = div()
                    .absolute()
                    .inset_0()
                    .rounded(theme::s(6.0))
                    .bg(active_segment_bg())
                    .border_1()
                    .border_color(theme::glass_rim())
                    .when(theme::is_light_theme(), |l| l.shadow_sm())
                    .when(!reduced, |el| {
                        let glint_color = if theme::is_light_theme() {
                            theme::accent_link()
                        } else {
                            theme::glass_rim()
                        };
                        el.child(crate::motion::render_cursor_glint(
                            0.5,
                            0.0,
                            glint_color,
                            theme::s(6.0),
                        ))
                    });
                if reduced {
                    pill.into_any_element()
                } else {
                    pill.with_animation(
                        SharedString::from(format!("seg-active-{label}-{val}")),
                        Animation::new(Duration::from_millis(160))
                            .with_easing(theme::ease_apple_spring),
                        |el, d| {
                            let inset_y = (1.0 - d) * 1.5;
                            let inset_x = (1.0 - d) * 3.0;
                            el.opacity(0.25 + 0.75 * d)
                                .top(px(inset_y))
                                .bottom(px(inset_y))
                                .left(px(inset_x))
                                .right(px(inset_x))
                        },
                    )
                    .into_any_element()
                }
            });

            div()
                .id(SharedString::from(format!("seg-{label}-{val}")))
                .relative()
                .flex_shrink_0()
                .px(seg_px)
                .py(theme::s(4.0) + px(1.0))
                .rounded(theme::s(6.0))
                .when(!active, |el| {
                    el.hover(|s| s.text_color(theme::ink_primary()))
                        .active(|s| s.bg(theme::bg_input_hover()).opacity(0.82))
                })
                .when(active, |el| el.active(|s| s.opacity(0.76)))
                .tab_index(0)
                .focus(|s| s.shadow(focus_ring_shadow()))
                .cursor_pointer()
                .whitespace_nowrap()
                .text_size(theme::st(12.0))
                // Keep constant weight across active/inactive segments so switching never reflows widths.
                .font_weight(FontWeight::MEDIUM)
                .text_color(if active {
                    theme::ink_bright()
                } else {
                    theme::ink_secondary()
                })
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    cb(val_s.clone(), w, cx);
                })
                .when_some(active_pill, |el, pill| el.child(pill))
                .child(div().relative().child(title))
        }))
        .into_any_element();

    form_row(label, sub, false, control)
}

/// Shared GPUI UI click/selection callback used by pop-up menu options.
pub type UiCallback = Rc<dyn Fn(&mut Window, &mut App)>;
type StepCallback = Box<dyn Fn(&mut Window, &mut App)>;

/// Shared macOS Stepper row (`− | value | +`) with borderless capsule + optional Reset link.
#[allow(clippy::too_many_arguments)]
pub fn stepper_row(
    label: &'static str,
    sub: Option<&str>,
    value: String,
    is_non_default: bool,
    disabled: bool,
    on_minus: impl Fn(&mut Window, &mut App) + 'static,
    on_plus: impl Fn(&mut Window, &mut App) + 'static,
    on_reset: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let step_btn = |sym: &'static str, is_left: bool, cb: StepCallback| {
        div()
            .id(SharedString::from(format!("step-{label}-{sym}")))
            .flex_shrink_0()
            .w(theme::s(26.0))
            .h_full()
            .when(is_left, |el| el.rounded_l(theme::s(7.0)))
            .when(!is_left, |el| el.rounded_r(theme::s(7.0)))
            .flex()
            .items_center()
            .justify_center()
            .when(!disabled, |el| {
                el.tab_index(0)
                    .focus(|s| s.shadow(focus_ring_shadow()))
                    .hover(|s| s.bg(theme::bg_elevated()).text_color(theme::ink_bright()))
                    .active(|s| s.bg(theme::bg_input_hover()).text_color(theme::ink_bright()))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(move |_, w, cx| {
                        cx.stop_propagation();
                        cb(w, cx);
                    })
            })
            .whitespace_nowrap()
            .text_size(theme::st(13.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme::ink_secondary())
            .child(sym)
    };

    let control = div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(theme::s(8.0))
        .when(is_non_default, |row| {
            row.child(push_button(
                format!("step-{label}-Reset"),
                "Reset",
                ButtonStyle::Plain,
                disabled,
                on_reset,
            ))
        })
        .child(
            div()
                .h(theme::s(26.0))
                .rounded(theme::s(7.0))
                .bg(recessed_control_bg())
                .overflow_hidden()
                .flex()
                .items_center()
                .child(step_btn("−", true, Box::new(on_minus)))
                .child(div().w(px(1.0)).h(theme::s(12.0)).flex_shrink_0().bg(theme::border_subtle()))
                .child(
                    div()
                        .min_w(theme::s(58.0))
                        .px(theme::s(8.0))
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .justify_center()
                        .whitespace_nowrap()
                        .text_size(theme::st(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::ink_bright())
                        .child(SharedString::from(value)),
                )
                .child(div().w(px(1.0)).h(theme::s(12.0)).flex_shrink_0().bg(theme::border_subtle()))
                .child(step_btn("+", false, Box::new(on_plus))),
        )
        .into_any_element();

    form_row(label, sub, disabled, control)
}

/// Option item displayed inside a macOS Pop-Up button menu (`pop-up-buttons.md`).
#[derive(Clone)]
pub struct PopupOption {
    pub label: String,
    pub value: String,
    pub selected: bool,
    pub on_select: UiCallback,
}

impl std::fmt::Debug for PopupOption {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PopupOption")
            .field("label", &self.label)
            .field("value", &self.value)
            .field("selected", &self.selected)
            .finish()
    }
}

/// Floating macOS Pop-Up Menu state hosted by any window (SettingsWindow or Workspace).
#[derive(Default)]
pub struct PopupMenuState {
    pub open: bool,
    pub anchor: Point<Pixels>,
    pub options: Vec<PopupOption>,
    pub highlighted: usize,
    pub anim_seq: u64,
}

impl PopupMenuState {
    pub fn show(&mut self, anchor: Point<Pixels>, options: Vec<PopupOption>) {
        if options.is_empty() {
            return;
        }
        self.highlighted = options.iter().position(|o| o.selected).unwrap_or(0);
        self.open = true;
        self.anchor = anchor;
        self.options = options;
        self.anim_seq = self.anim_seq.wrapping_add(1);
    }

    pub fn step(&mut self, delta: isize) {
        if self.options.is_empty() {
            return;
        }
        let len = self.options.len() as isize;
        self.highlighted = ((self.highlighted as isize + delta).rem_euclid(len)) as usize;
    }

    pub fn set_highlighted(&mut self, idx: usize) -> bool {
        if idx < self.options.len() && self.highlighted != idx {
            self.highlighted = idx;
            true
        } else {
            false
        }
    }

    pub fn confirm(&mut self, window: &mut Window, cx: &mut App) -> bool {
        let Some(opt) = self.options.get(self.highlighted).cloned() else {
            return false;
        };
        self.close();
        (opt.on_select)(window, cx);
        true
    }

    pub fn close(&mut self) {
        self.open = false;
        self.highlighted = 0;
        self.options.clear();
    }
}

/// Native-style macOS Pop-Up Button (`pop-up-buttons.md`): current selection + up/down chevron pair.
pub fn popup_row(
    id: &'static str,
    label: &'static str,
    sub: Option<&str>,
    selected_label: impl Into<SharedString>,
    disabled: bool,
    on_open: impl Fn(Point<Pixels>, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let sel_text: SharedString = selected_label.into();
    let control = div()
        .id(id)
        .h(theme::s(26.0))
        .min_w(theme::s(124.0))
        .max_w(theme::s(210.0))
        .px(theme::s(9.0))
        .rounded(theme::s(7.0))
        .overflow_hidden()
        .bg(recessed_control_bg())
        .when(theme::is_light_theme(), |el| el.shadow_sm())
        .when(!disabled, |el| {
            el.tab_index(0)
                .focus(|s| s.shadow(focus_ring_shadow()))
                .hover(|s| s.bg(theme::bg_elevated()))
                .active(|s| s.bg(theme::bg_input_hover()))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(move |ev, w, cx| {
                    cx.stop_propagation();
                    on_open(ev.position(), w, cx);
                })
        })
        .flex()
        .items_center()
        .justify_between()
        .gap(theme::s(8.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(theme::st(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme::ink_bright())
                .child(sel_text),
        )
        .child(icons::icon(icons::CHEVRONS_UP_DOWN, 11.5, theme::ink_secondary()))
        .into_any_element();

    form_row(label, sub, disabled, control)
}

/// Renders the anchored floating macOS Pop-Up Menu overlay with selection checkmark,
/// keyboard + hover highlight sync, opaque crisp surface, scroll-dismiss, and spring reveal.
pub fn render_popup_menu(
    state: &PopupMenuState,
    viewport: Size<Pixels>,
    reduced_motion: bool,
    on_hover: impl Fn(usize, &mut Window, &mut App) + 'static + Clone,
    on_close: impl Fn(&mut Window, &mut App) + 'static + Clone,
) -> AnyElement {
    let menu_w = theme::sf(216.0);
    let max_menu_h = (f32::from(viewport.height) - 24.0).clamp(160.0, theme::sf(360.0));
    let est_h = ((state.options.len() as f32) * theme::sf(28.0) + theme::sf(12.0)).min(max_menu_h);
    let (x, y) = clamp_menu_origin(state.anchor, menu_w, est_h, viewport);
    let close_bg = on_close.clone();
    let close_r = on_close.clone();
    let close_wheel = on_close.clone();
    let seq = state.anim_seq;
    let panel_bg = if theme::is_light_theme() {
        theme::bg_surface()
    } else {
        theme::bg_elevated()
    };

    let menu_panel = div()
        .id("popup-menu-panel")
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(menu_w))
        .max_h(px(max_menu_h))
        .overflow_y_scroll()
        .p(theme::s(4.0))
        .rounded(theme::s(10.0))
        .bg(panel_bg)
        .border_1()
        .border_color(theme::glass_rim())
        .shadow(elevation_popover())
        .flex()
        .flex_col()
        .gap(px(1.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .children(state.options.iter().enumerate().map(|(idx, opt)| {
            let pick = opt.on_select.clone();
            let close_after = on_close.clone();
            let hover_cb = on_hover.clone();
            let is_sel = opt.selected;
            let is_hl = idx == state.highlighted;
            let label = SharedString::from(opt.label.clone());
            div()
                .id(SharedString::from(format!("popup-opt-{idx}")))
                .h(theme::s(26.0))
                .px(theme::s(8.0))
                .rounded(theme::s(6.0))
                .overflow_hidden()
                .when(is_hl, |el| {
                    el.bg(theme::btn_primary_bg())
                        .text_color(theme::btn_primary_fg())
                })
                .when(!is_hl, |el| el.text_color(theme::ink_primary()))
                .on_hover(move |&entered, w, cx| {
                    if entered {
                        hover_cb(idx, w, cx);
                    }
                })
                .active(|s| s.opacity(0.82))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap(theme::s(7.0))
                .text_size(theme::st(12.5))
                .font_weight(if is_sel || is_hl {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    close_after(w, cx);
                    pick(w, cx);
                })
                .child(
                    div()
                        .w(theme::s(12.0))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(is_sel, |el| {
                            el.child(icons::icon(
                                icons::CHECK,
                                11.0,
                                if is_hl {
                                    theme::btn_primary_fg()
                                } else {
                                    theme::accent_link()
                                },
                            ))
                        }),
                )
                .child(div().flex_1().min_w_0().truncate().child(label))
        }));

    let opened_above = y < f32::from(state.anchor.y) - 4.0;
    let slide_from = if opened_above { 5.0 } else { -5.0 };

    let animated_panel: AnyElement = if reduced_motion || theme::reduced_motion() {
        menu_panel.into_any_element()
    } else {
        menu_panel
            .with_animation(
                SharedString::from(format!("popup-menu-reveal-{seq}")),
                Animation::new(Duration::from_millis(140))
                    .with_easing(theme::ease_spring_critically_damped),
                move |el, d| {
                    el.opacity(0.25 + 0.75 * d)
                        .top(px(y + theme::sf((1.0 - d) * slide_from)))
                },
            )
            .into_any_element()
    };

    div()
        .id("popup-menu-backdrop")
        .absolute()
        .inset_0()
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            close_bg(w, cx);
        })
        .on_mouse_down(MouseButton::Right, move |_, w, cx| {
            cx.stop_propagation();
            close_r(w, cx);
        })
        .on_scroll_wheel(move |_, w, cx| {
            cx.stop_propagation();
            close_wheel(w, cx);
        })
        .child(animated_panel)
        .into_any_element()
}

/// Interruptible GPU chevron rotation state (`0 <-> FRAC_PI_2`) for disclosure cards.
/// Never spins on initial mount; turns smoothly from the exact current angle on rapid clicks.
struct ChevronAnimState {
    expanded: bool,
    from: f32,
    to: f32,
    started_at: Option<Instant>,
}

impl ChevronAnimState {
    const DURATION_SECS: f32 = 0.165;

    fn settled(expanded: bool) -> Self {
        let angle = if expanded { FRAC_PI_2 } else { 0.0 };
        Self {
            expanded,
            from: angle,
            to: angle,
            started_at: None,
        }
    }

    fn set_expanded(&mut self, expanded: bool, now: Instant, no_motion: bool) {
        let target = if expanded { FRAC_PI_2 } else { 0.0 };
        if self.expanded != expanded {
            let (cur, _) = self.sample(now);
            self.expanded = expanded;
            if no_motion {
                self.from = target;
                self.to = target;
                self.started_at = None;
            } else {
                self.from = cur;
                self.to = target;
                self.started_at = Some(now);
            }
        } else if no_motion {
            self.from = target;
            self.to = target;
            self.started_at = None;
        }
    }

    fn sample(&self, now: Instant) -> (f32, bool) {
        let Some(start) = self.started_at else {
            return (self.to, false);
        };
        let raw = now.saturating_duration_since(start).as_secs_f32() / Self::DURATION_SECS;
        if raw >= 1.0 {
            (self.to, false)
        } else {
            let d = theme::ease_apple_spring(raw);
            (self.from + (self.to - self.from) * d, true)
        }
    }
}

struct RotatingChevron {
    id: ElementId,
    expanded: bool,
    reduced_motion: bool,
}

impl IntoElement for RotatingChevron {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for RotatingChevron {
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let expanded = self.expanded;
        let no_motion = self.reduced_motion || theme::reduced_motion();
        window.with_element_state(
            global_id.unwrap(),
            |state: Option<ChevronAnimState>, window| {
                let now = Instant::now();
                let mut st = state.unwrap_or_else(|| ChevronAnimState::settled(expanded));
                st.set_expanded(expanded, now, no_motion);
                let (angle, animating) = st.sample(now);
                if animating {
                    window.request_animation_frame();
                } else {
                    st.from = st.to;
                    st.started_at = None;
                }
                let sz = theme::s(12.0);
                let mut el = svg()
                    .path(icons::CHEVRON_RIGHT)
                    .w(sz)
                    .h(sz)
                    .text_color(theme::ink_muted())
                    .flex_shrink_0()
                    .with_transformation(Transformation::rotate(radians(angle)))
                    .into_any_element();
                let layout_id = el.request_layout(window, cx);
                ((layout_id, el), st)
            },
        )
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        element: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        element.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        element: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        element.paint(window, cx);
    }
}

/// Progressive disclosure inset card (`disclosure-controls.md`, `settings.md`).
/// Keeps advanced/secondary tuning cleanly tucked away until expanded.
pub fn disclosure_card(
    id: &'static str,
    title: &'static str,
    sub: &'static str,
    expanded: bool,
    reveal_anim_seq: Option<u64>,
    reduced_motion: bool,
    on_toggle: impl Fn(&mut Window, &mut App) + 'static,
    rows: Vec<AnyElement>,
) -> AnyElement {
    let header_radius = theme::s(12.0);
    let header = div()
        .id(id)
        .px(theme::s(14.0))
        .py(theme::s(10.0))
        .min_h(theme::s(40.0))
        .overflow_hidden()
        // GPUI clips overflow_hidden by axis-aligned rects, so header MUST carry the card's
        // corner radius explicitly (all corners when collapsed, top corners when expanded).
        .when(!expanded, |el| el.rounded(header_radius))
        .when(expanded, |el| el.rounded_t(header_radius))
        .tab_index(0)
        // Zero-reflow keyboard focus ring (never add border_1() on :focus, which shifts height by 2px).
        .focus(|s| s.shadow(focus_ring_shadow()))
        .hover(|s| s.bg(theme::bg_elevated()))
        .active(|s| s.bg(theme::bg_input_hover()))
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_between()
        .gap(theme::s(10.0))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(move |_, w, cx| {
            cx.stop_propagation();
            on_toggle(w, cx);
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .flex_col()
                .gap(theme::s(2.0))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .truncate()
                        .text_size(theme::st(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::ink_primary())
                        .child(title),
                )
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_size(theme::st(11.0))
                        .text_color(theme::ink_muted())
                        .child(sub),
                ),
        )
        .child(RotatingChevron {
            id: ElementId::Name(SharedString::from(format!("disc-chev-{id}"))),
            expanded,
            reduced_motion,
        })
        .into_any_element();

    let mut card = div()
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .rounded(header_radius)
        .bg(theme::bg_surface())
        .when(theme::is_light_theme(), |el| el.shadow_sm())
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(div().w_full().min_w_0().child(header));

    if expanded && !rows.is_empty() {
        let mut body = div().w_full().min_w_0().flex().flex_col();
        for row in rows {
            body = body
                .child(
                    div()
                        .w_full()
                        .px(theme::s(14.0))
                        .child(div().w_full().h(px(1.0)).bg(theme::border_subtle())),
                )
                .child(div().w_full().min_w_0().child(row));
        }
        let body_el: AnyElement = if let (Some(seq), false) =
            (reveal_anim_seq, reduced_motion || theme::reduced_motion())
        {
            body.with_animation(
                SharedString::from(format!("disc-reveal-{id}-{seq}")),
                Animation::new(Duration::from_millis(165)).with_easing(theme::ease_apple_spring),
                |el, d| el.mt(px(theme::sf((1.0 - d) * -6.0))).opacity(0.15 + 0.85 * d),
            )
            .into_any_element()
        } else {
            body.into_any_element()
        };
        card = card.child(body_el);
    }

    card.into_any_element()
}

/// Clean Apple macOS empty / offline state component (no dishonest ghost actions).
pub fn empty_state(
    icon_el: AnyElement,
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    actions: Vec<AnyElement>,
) -> AnyElement {
    div()
        .w_full()
        .max_w(theme::s(420.0))
        .py(theme::s(40.0))
        .overflow_hidden()
        .flex()
        .flex_col()
        .items_center()
        .gap(theme::s(12.0))
        .child(icon_el)
        .child(
            div()
                .max_w_full()
                .text_size(theme::st(19.0))
                .line_height(relative(1.15))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme::ink_bright())
                .text_center()
                .child(title.into()),
        )
        .child(
            div()
                .max_w(theme::s(360.0))
                .text_size(theme::st(12.5))
                .text_color(theme::ink_secondary())
                .text_center()
                .child(subtitle.into()),
        )
        .when(!actions.is_empty(), |col| {
            col.child(
                div()
                    .mt(theme::s(6.0))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_center()
                    .gap(theme::s(10.0))
                    .children(actions),
            )
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::point;

    #[test]
    fn popup_menu_state_tracks_selection_and_wraps_keyboard_steps() {
        let mut st = PopupMenuState::default();
        let noop: UiCallback = Rc::new(|_, _| {});
        st.show(
            point(px(10.0), px(20.0)),
            vec![
                PopupOption {
                    label: "One".into(),
                    value: "1".into(),
                    selected: false,
                    on_select: noop.clone(),
                },
                PopupOption {
                    label: "Two".into(),
                    value: "2".into(),
                    selected: true,
                    on_select: noop.clone(),
                },
                PopupOption {
                    label: "Three".into(),
                    value: "3".into(),
                    selected: false,
                    on_select: noop,
                },
            ],
        );
        assert!(st.open);
        assert_eq!(st.highlighted, 1);
        st.step(1);
        assert_eq!(st.highlighted, 2);
        st.step(1);
        assert_eq!(st.highlighted, 0);
        st.step(-1);
        assert_eq!(st.highlighted, 2);
        assert!(st.set_highlighted(0));
        assert!(!st.set_highlighted(0));
        assert!(!st.set_highlighted(99));
        st.close();
        assert!(!st.open);
        assert!(st.options.is_empty());
    }

    #[test]
    fn toggle_metrics_keeps_thumb_inside_track_across_fractional_scales() {
        for scale in [0.75_f32, 0.85, 1.0, 1.25, 1.5] {
            let (track_w, track_h, pad_x, thumb_sz, travel) = toggle_metrics(scale);
            assert_eq!(pad_x + travel + thumb_sz + pad_x, track_w, "scale={scale}");
            assert_eq!(pad_x + thumb_sz + pad_x, track_h, "scale={scale}");
            assert!(travel > 0.0, "scale={scale}");
        }
    }

    #[test]
    fn chevron_anim_state_starts_settled_and_interrupts_from_current_angle() {
        let t0 = Instant::now();
        let mut st = ChevronAnimState::settled(false);
        assert_eq!(st.sample(t0), (0.0, false));

        // Expand starts animating from 0 -> FRAC_PI_2
        st.set_expanded(true, t0, false);
        let t_mid = t0 + Duration::from_millis(45);
        let (mid_angle, animating) = st.sample(t_mid);
        assert!(animating);
        assert!(mid_angle > 0.0 && mid_angle < FRAC_PI_2);

        // Interrupt mid-flight back to collapsed: starts from exact current angle (no jump)
        st.set_expanded(false, t_mid, false);
        let (turn_angle, animating2) = st.sample(t_mid);
        assert!(animating2);
        assert!((turn_angle - mid_angle).abs() < 1e-4);

        // Settles cleanly at 0.0 after duration
        let (end_angle, done) = st.sample(t_mid + Duration::from_millis(200));
        assert!(!done);
        assert_eq!(end_angle, 0.0);

        // Reduced motion snaps immediately
        st.set_expanded(true, t_mid, true);
        assert_eq!(st.sample(t_mid), (FRAC_PI_2, false));
    }

    /// Scans `desktop/src/views/*.rs` to prevent recurring GPUI rendering micro-bugs:
    /// 1. Negative or zero-endpoint animation offsets passed to `theme::s(...)` (clamps to +1px).
    /// 2. `.border_[lrtb]_2()` directly on a `.rounded(...)` container outside `.drag_over(...)`.
    /// 3. Negative corner badge offsets nested inside a bordered parent (GPUI paints borders over children).
    /// 4. Pulsing `.opacity(...)` on a circular badge that draws a `.border(px(...))` cutout ring.
    #[test]
    fn ui_hygiene_source_guard() {
        let views_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/views");
        let mut violations: Vec<String> = Vec::new();
        let mut entries: Vec<_> = std::fs::read_dir(&views_dir)
            .expect("read src/views")
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("rs"))
            .collect();
        entries.sort_by_key(|e| e.file_name());

        for entry in entries {
            let path = entry.path();
            let file_name = path.file_name().unwrap().to_string_lossy().to_string();
            let full = std::fs::read_to_string(&path).expect("read view file");
            // Exclude unit-test modules at the bottom of view files.
            let prod = full.split("\n#[cfg(test)]").next().unwrap_or(&full);
            let lines: Vec<&str> = prod.lines().collect();

            for (i, line) in lines.iter().enumerate() {
                let ln = i + 1;
                let trimmed = line.trim();
                if trimmed.starts_with("//") {
                    continue;
                }

                // 1. Negative or zero-endpoint animation offset clamped by theme::s(...)
                let mut rest = *line;
                while let Some(pos) = rest.find("theme::s(") {
                    let after = &rest[pos + "theme::s(".len()..];
                    let mut depth = 1usize;
                    let mut end = after.len();
                    for (idx, ch) in after.char_indices() {
                        match ch {
                            '(' => depth += 1,
                            ')' => {
                                depth -= 1;
                                if depth == 0 {
                                    end = idx;
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                    let arg = after[..end].trim();
                    if arg.starts_with('-') || arg.contains("1.0 -") || arg.contains("* -") {
                        violations.push(format!(
                            "{file_name}:{ln}: theme::s({arg}) clamps <= 0 to 1px — use px(theme::sf(...))"
                        ));
                    }
                    rest = &after[end.min(after.len())..];
                }

                // 2. Curved single-edge thick border on a rounded div (outside drag_over)
                if trimmed.contains(".border_l_2()")
                    || trimmed.contains(".border_r_2()")
                    || trimmed.contains(".border_t_2()")
                    || trimmed.contains(".border_b_2()")
                {
                    let start = i.saturating_sub(14);
                    let window = lines[start..=i].join("\n");
                    if let Some(last_div) = window.rsplit("div()").next() {
                        if last_div.contains(".rounded") && !last_div.contains("drag_over") {
                            violations.push(format!(
                                "{file_name}:{ln}: single-edge *_2 border on a .rounded() div curves around corners — use ui::left_accent_pill"
                            ));
                        }
                    }
                }

                // 3. Negative corner pip offset inside a bordered parent div
                if (trimmed.contains(".right(px(-") || trimmed.contains(".bottom(px(-"))
                    && !file_name.ends_with("ui.rs")
                {
                    let start = i.saturating_sub(24);
                    let prior = lines[start..i].join("\n");
                    if prior.contains(".border_1()") || prior.contains(".border_2()") {
                        violations.push(format!(
                            "{file_name}:{ln}: negative corner offset inside bordered parent gets sliced by GPUI border-after-children — use ui::squircle_with_corner_badge"
                        ));
                    }
                }

                // 4. Pulsing opacity on an element that directly paints a cutout border ring
                if trimmed.contains("pulsating_between(") {
                    let start = i.saturating_sub(18);
                    let prior = lines[start..i].join("\n");
                    if prior.contains(".rounded_full()") && prior.contains(".border(px(") {
                        violations.push(format!(
                            "{file_name}:{ln}: pulsing opacity on a .border(px(...)) cutout ring causes background bleed-through — keep cutout opaque and pulse only inner dot"
                        ));
                    }
                }
            }
        }

        assert!(
            violations.is_empty(),
            "GPUI UI hygiene violations found:\n{}",
            violations.join("\n")
        );
    }
}
