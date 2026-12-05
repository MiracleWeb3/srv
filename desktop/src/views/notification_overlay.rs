use std::rc::Rc;
use std::time::Duration;

use gpui::prelude::*;
#[cfg(target_os = "windows")]
use gpui::TitlebarOptions;
use gpui::{
    div, point, px, size, Animation, AnimationExt, AnyElement, App, Bounds, Context, MouseButton,
    SharedString, Window, WindowBackgroundAppearance, WindowBounds, WindowDecorations,
    WindowHandle, WindowKind, WindowOptions,
};

use crate::{icons, theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastTone {
    Info,
    Success,
    Attention,
    Error,
}

#[derive(Debug, Clone)]
pub struct ToastCardData {
    pub id: u64,
    pub tone: ToastTone,
    pub eyebrow: String,
    pub title: String,
    pub detail: Option<String>,
    pub ttl_ms: u64,
    pub exiting: bool,
    pub target_session: Option<(String, String)>,
    pub restart_on_click: bool,
}

/// Returns true when the current desktop backend can render a real positioned borderless
/// system-wide floating GPUI overlay window (Linux X11 & Windows).
/// On Linux Wayland, GPUI 0.2.2 only supports `xdg_toplevel` (no `wlr-layer-shell`), so
/// background alerts fall back to a clean OS push while focused alerts use the in-app card.
pub fn supports_system_overlay() -> bool {
    #[cfg(target_os = "windows")]
    {
        true
    }
    #[cfg(target_os = "linux")]
    {
        let has_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
        let has_x11 = std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty());
        !has_wayland && has_x11
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        false
    }
}

/// Shared architectural notification card renderer used both inside the main SRV window
/// and inside the floating system-wide `NotificationOverlay` popup window.
pub fn render_toast_card(
    t: &ToastCardData,
    id_prefix: &str,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let id = t.id;
    let exiting = t.exiting;
    let ttl_ms = t.ttl_ms;
    let (rail_color, badge_bg, icon_svg) = match t.tone {
        ToastTone::Attention => (theme::waiting(), theme::waiting_tint(), icons::BELL),
        ToastTone::Success => (theme::ready(), theme::ready_tint(), icons::CHECK),
        ToastTone::Error => (theme::danger(), theme::danger_tint(), icons::CLOSE),
        ToastTone::Info => (theme::accent(), theme::accent_tint(), icons::BELL),
    };
    let card_bg = if matches!(t.tone, ToastTone::Error) {
        theme::danger_surface()
    } else {
        theme::bg_surface()
    };

    let card = div()
        .id(SharedString::from(format!("{id_prefix}-card-{id}")))
        .w(theme::s(336.0))
        .rounded(theme::s(8.0))
        .overflow_hidden()
        .bg(card_bg)
        .border_1()
        .border_color(theme::border_widget())
        .shadow_lg()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
        })
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .child(div().w(px(3.0)).flex_shrink_0().bg(rail_color))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .px(theme::s(11.0))
                        .py(theme::s(9.0))
                        .flex()
                        .items_center()
                        .gap(theme::s(10.0))
                        .child(
                            div()
                                .w(theme::s(24.0))
                                .h(theme::s(24.0))
                                .rounded(theme::s(6.0))
                                .flex_shrink_0()
                                .bg(badge_bg)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icons::icon(icon_svg, 13.0, rail_color)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(theme::s(1.5))
                                .child(
                                    div()
                                        .text_size(theme::st(9.5))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(rail_color)
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .child(SharedString::from(t.eyebrow.clone())),
                                )
                                .child(
                                    div()
                                        .text_size(theme::st(12.2))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(if matches!(t.tone, ToastTone::Error) {
                                            theme::danger_ink()
                                        } else {
                                            theme::ink_bright()
                                        })
                                        .overflow_hidden()
                                        .child(SharedString::from(t.title.clone())),
                                )
                                .when_some(t.detail.clone(), |col, d| {
                                    col.child(
                                        div()
                                            .text_size(theme::st(11.0))
                                            .text_color(theme::ink_secondary())
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .child(SharedString::from(d)),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("{id_prefix}-x-{id}")))
                                .w(theme::s(20.0))
                                .h(theme::s(20.0))
                                .rounded(theme::s(5.0))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .hover(|s| s.bg(theme::bg_elevated()))
                                .active(|s| s.opacity(0.7))
                                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                    cx.stop_propagation();
                                    on_dismiss(window, cx);
                                })
                                .child(icons::icon(icons::CLOSE, 11.5, theme::ink_muted())),
                        ),
                ),
        )
        .when(!exiting, |c| {
            c.child(
                div()
                    .h(px(2.0))
                    .w_full()
                    .bg(theme::border_subtle())
                    .child(
                        div()
                            .h_full()
                            .bg(rail_color)
                            .with_animation(
                                SharedString::from(format!("{id_prefix}-bar-{id}")),
                                Animation::new(Duration::from_millis(ttl_ms)),
                                |bar, d| bar.w(gpui::relative(1.0 - d)),
                            ),
                    ),
            )
        });

    if exiting {
        card.with_animation(
            SharedString::from(format!("{id_prefix}-out-{id}")),
            Animation::new(Duration::from_millis(175)).with_easing(theme::ease_out_cubic),
            |c, d| c.opacity(1.0 - d).mr(theme::s(-d * 18.0)),
        )
        .into_any_element()
    } else {
        card.with_animation(
            SharedString::from(format!("{id_prefix}-in-{id}")),
            Animation::new(Duration::from_millis(240)).with_easing(theme::ease_out_quart),
            |c, d| c.opacity(d).mr(theme::s((1.0 - d) * -22.0)),
        )
        .into_any_element()
    }
}

pub const OVERLAY_CARD_W: f32 = 340.0;
pub const OVERLAY_CARD_H: f32 = 82.0;

pub fn overlay_logical_size(card_count: usize) -> (gpui::Pixels, gpui::Pixels) {
    let n = card_count.clamp(1, 2) as f32;
    (theme::s(OVERLAY_CARD_W), theme::s(OVERLAY_CARD_H * n))
}

fn overlay_physical_size(card_count: usize, scale_factor: f32) -> (u32, u32) {
    let (w, h) = overlay_logical_size(card_count);
    let scale = if scale_factor.is_finite() && scale_factor > 0.1 {
        scale_factor
    } else {
        1.0
    };
    (
        (f32::from(w) * scale).round().max(1.0) as u32,
        (f32::from(h) * scale).round().max(1.0) as u32,
    )
}

/// Full-bleed opaque card row used inside the floating system-wide `NotificationOverlay` window.
/// Zero transparent margins or rounded cutouts guarantees X11 compositors (Picom, KWin, Compiz)
/// never apply backdrop blur or capture clicks outside the card itself.
fn render_overlay_card_row(
    t: &ToastCardData,
    with_top_divider: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let id = t.id;
    let ttl_ms = t.ttl_ms;
    let (rail_color, badge_bg, icon_svg) = match t.tone {
        ToastTone::Attention => (theme::waiting(), theme::waiting_tint(), icons::BELL),
        ToastTone::Success => (theme::ready(), theme::ready_tint(), icons::CHECK),
        ToastTone::Error => (theme::danger(), theme::danger_tint(), icons::CLOSE),
        ToastTone::Info => (theme::accent(), theme::accent_tint(), icons::BELL),
    };
    let card_bg = if matches!(t.tone, ToastTone::Error) {
        theme::danger_surface()
    } else {
        theme::bg_surface()
    };

    div()
        .id(SharedString::from(format!("sys-toast-card-{id}")))
        .w_full()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .bg(card_bg)
        .when(with_top_divider, |d| {
            d.border_t_1().border_color(theme::border_subtle())
        })
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
        })
        .flex()
        .flex_col()
        .child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(div().w(px(3.0)).flex_shrink_0().bg(rail_color))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .px(theme::s(11.0))
                        .py(theme::s(8.0))
                        .flex()
                        .items_center()
                        .gap(theme::s(10.0))
                        .child(
                            div()
                                .w(theme::s(24.0))
                                .h(theme::s(24.0))
                                .rounded(theme::s(6.0))
                                .flex_shrink_0()
                                .bg(badge_bg)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icons::icon(icon_svg, 13.0, rail_color)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(theme::s(1.5))
                                .child(
                                    div()
                                        .text_size(theme::st(9.5))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(rail_color)
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .child(SharedString::from(t.eyebrow.clone())),
                                )
                                .child(
                                    div()
                                        .text_size(theme::st(12.2))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(if matches!(t.tone, ToastTone::Error) {
                                            theme::danger_ink()
                                        } else {
                                            theme::ink_bright()
                                        })
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .child(SharedString::from(t.title.clone())),
                                )
                                .when_some(t.detail.clone(), |col, d| {
                                    col.child(
                                        div()
                                            .text_size(theme::st(11.0))
                                            .text_color(theme::ink_secondary())
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .child(SharedString::from(d)),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("sys-toast-x-{id}")))
                                .w(theme::s(20.0))
                                .h(theme::s(20.0))
                                .rounded(theme::s(5.0))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .hover(|s| s.bg(theme::bg_elevated()))
                                .active(|s| s.opacity(0.7))
                                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                    cx.stop_propagation();
                                    on_dismiss(window, cx);
                                })
                                .child(icons::icon(icons::CLOSE, 11.5, theme::ink_muted())),
                        ),
                ),
        )
        .child(
            div()
                .h(px(2.0))
                .w_full()
                .flex_shrink_0()
                .bg(theme::border_subtle())
                .child(
                    div()
                        .h_full()
                        .bg(rail_color)
                        .with_animation(
                            SharedString::from(format!("sys-toast-bar-{id}")),
                            Animation::new(Duration::from_millis(ttl_ms)),
                            |bar, d| bar.w(gpui::relative(1.0 - d)),
                        ),
                ),
        )
        .into_any_element()
}

/// Floating, borderless, exact-card-sized, opaque, always-on-top GPUI system notification window.
/// Renders crisp architectural SRV cards over every app on the desktop without any transparent
/// surround (so compositors never blur or eat clicks outside the card) and automatically closes
/// itself once the last notification exits.
pub struct NotificationOverlay {
    cards: Vec<ToastCardData>,
    own_handle: Option<WindowHandle<Self>>,
    on_click: Rc<dyn Fn(ToastCardData, &mut App)>,
    on_closed: Rc<dyn Fn(&mut App)>,
}

impl NotificationOverlay {
    fn new(
        first_card: ToastCardData,
        on_click: Rc<dyn Fn(ToastCardData, &mut App)>,
        on_closed: Rc<dyn Fn(&mut App)>,
        cx: &mut Context<Self>,
    ) -> Self {
        let id = first_card.id;
        let ttl_ms = first_card.ttl_ms;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(ttl_ms))
                .await;
            let _ = this.update(cx, |ov, cx| {
                ov.dismiss_card(id, cx);
            });
        })
        .detach();
        Self {
            cards: vec![first_card],
            own_handle: None,
            on_click,
            on_closed,
        }
    }

    pub fn set_window_handle(&mut self, handle: WindowHandle<Self>) {
        self.own_handle = Some(handle);
    }

    fn sync_window_geometry(&self, window: &mut Window) {
        let count = self.cards.len().clamp(1, 2);
        let (w, h) = overlay_logical_size(count);
        window.resize(size(w, h));
        let (phys_w, phys_h) = overlay_physical_size(count, window.scale_factor());
        crate::window_icon::configure_notification_overlay(phys_w, phys_h);
        window.refresh();
    }

    pub fn push_card(
        &mut self,
        card: ToastCardData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = card.id;
        let ttl_ms = card.ttl_ms;
        self.cards.push(card);
        while self.cards.len() > 2 {
            self.cards.remove(0);
        }
        self.sync_window_geometry(window);
        cx.notify();

        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(ttl_ms))
                .await;
            let _ = this.update(cx, |ov, cx| {
                ov.dismiss_card(id, cx);
            });
        })
        .detach();
    }

    pub fn dismiss_card(&mut self, id: u64, cx: &mut Context<Self>) {
        let prev_len = self.cards.len();
        self.cards.retain(|c| c.id != id);
        if self.cards.len() == prev_len {
            return;
        }
        cx.notify();

        let handle = self.own_handle;
        let on_closed = self.on_closed.clone();
        cx.spawn(async move |_, cx| {
            let _ = cx.update(|cx| {
                if let Some(h) = handle {
                    let mut should_close = false;
                    let _ = h.update(cx, |ov, window, _| {
                        // Re-check live card count so a card pushed during dismiss is never lost.
                        if ov.cards.is_empty() {
                            window.remove_window();
                            should_close = true;
                        } else {
                            ov.sync_window_geometry(window);
                        }
                    });
                    if should_close {
                        on_closed(cx);
                        crate::trim_process_memory();
                    }
                }
            });
        })
        .detach();
    }
}

impl Render for NotificationOverlay {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity().downgrade();
        let on_click_cb = self.on_click.clone();

        div()
            .id("srv-system-notify-overlay")
            .size_full()
            .overflow_hidden()
            .bg(theme::bg_surface())
            .border_1()
            .border_color(theme::border_widget())
            .flex()
            .flex_col()
            .children(self.cards.iter().enumerate().map(|(idx, t)| {
                let card_clone = t.clone();
                let id = t.id;
                let ent_click = entity.clone();
                let ent_dismiss = entity.clone();
                let cb = on_click_cb.clone();
                render_overlay_card_row(
                    t,
                    idx > 0,
                    move |_, cx| {
                        cb(card_clone.clone(), cx);
                        if let Some(e) = ent_click.upgrade() {
                            e.update(cx, |ov, cx| ov.dismiss_card(id, cx));
                        }
                    },
                    move |_, cx| {
                        if let Some(e) = ent_dismiss.upgrade() {
                            e.update(cx, |ov, cx| ov.dismiss_card(id, cx));
                        }
                    },
                )
            }))
    }
}

/// Opens a new floating, exact-card-sized, opaque system-wide GPUI overlay window positioned at
/// the bottom-right of the primary display.
pub fn open_overlay_window(
    first_card: ToastCardData,
    on_click: Rc<dyn Fn(ToastCardData, &mut App)>,
    on_closed: Rc<dyn Fn(&mut App)>,
    cx: &mut App,
) -> Option<WindowHandle<NotificationOverlay>> {
    let disp = cx
        .primary_display()
        .map(|d| d.bounds())
        .unwrap_or_else(|| Bounds::new(point(px(0.0), px(0.0)), size(px(1920.0), px(1080.0))));

    let (w, h) = overlay_logical_size(1);
    let margin_x = px(16.0);
    let margin_y = px(20.0);
    let origin = point(
        (disp.origin.x + disp.size.width - w - margin_x).max(disp.origin.x),
        (disp.origin.y + disp.size.height - h - margin_y).max(disp.origin.y),
    );
    let bounds = Bounds::new(origin, size(w, h));

    #[cfg(target_os = "windows")]
    let titlebar = Some(TitlebarOptions {
        title: Some("SRV Notification".into()),
        appears_transparent: true,
        traffic_light_position: None,
    });
    #[cfg(not(target_os = "windows"))]
    let titlebar = None;

    let handle = cx
        .open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(w, h)),
                titlebar,
                focus: false,
                show: true,
                kind: WindowKind::PopUp,
                is_movable: false,
                is_resizable: false,
                is_minimizable: false,
                window_background: WindowBackgroundAppearance::Opaque,
                window_decorations: Some(WindowDecorations::Client),
                app_id: Some("srv-desktop-notify".into()),
                ..Default::default()
            },
            move |window, cx| {
                // Pin exact physical dimensions + override_redirect BEFORE frame 0 draws so
                // tiling/auto-maximize WMs never stretch or flash the notification full-screen.
                let (phys_w, phys_h) = overlay_physical_size(1, window.scale_factor());
                crate::window_icon::configure_notification_overlay(phys_w, phys_h);
                window.refresh();
                cx.new(|cx| NotificationOverlay::new(first_card, on_click, on_closed, cx))
            },
        )
        .ok()?;

    let _ = handle.update(cx, |ov, window, cx| {
        ov.set_window_handle(handle);
        window.refresh();
        cx.notify();
    });
    Some(handle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_physical_size_scales_and_clamps_card_count() {
        let (w0, h0) = overlay_physical_size(0, 1.0);
        let (w1, h1) = overlay_physical_size(1, 1.0);
        let (w2, h2) = overlay_physical_size(2, 1.0);
        let (w9, h9) = overlay_physical_size(9, 1.0);
        assert_eq!((w0, h0), (w1, h1));
        assert_eq!(w1, w2);
        assert!((h2 as i32 - (h1 * 2) as i32).abs() <= 1);
        assert_eq!((w2, h2), (w9, h9));

        let (w_hi, h_hi) = overlay_physical_size(1, 1.5);
        assert!(w_hi > w1 && h_hi > h1);
        assert!(w_hi <= 800 && h_hi <= 260);
    }
}
