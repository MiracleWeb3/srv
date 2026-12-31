use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use gpui::prelude::*;
#[cfg(target_os = "windows")]
use gpui::TitlebarOptions;
use gpui::{
    div, point, px, size, Animation, AnimationExt, AnyElement, App, Bounds, Context, MouseButton,
    Rgba, SharedString, Window, WindowBackgroundAppearance, WindowBounds, WindowDecorations,
    WindowHandle, WindowKind, WindowOptions,
};

use crate::settings::NotificationStyle;
use crate::{icons, motion, theme};

const MAX_QUEUED_CARDS: usize = 16;
const HOVER_TICK_MS: u64 = 200;

static HOVERED_TOAST_ID: AtomicU64 = AtomicU64::new(0);

/// Tracks the currently hovered toast ID so callers (including in-app stacks) can pause auto-dismiss.
pub fn set_hovered_toast(id: Option<u64>) {
    HOVERED_TOAST_ID.store(id.unwrap_or(0), Ordering::Relaxed);
}

pub fn clear_hovered_toast(id: u64) {
    let _ = HOVERED_TOAST_ID.compare_exchange(id, 0, Ordering::Relaxed, Ordering::Relaxed);
}

pub fn is_toast_hovered(id: u64) -> bool {
    id != 0 && HOVERED_TOAST_ID.load(Ordering::Relaxed) == id
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let mut chars = s.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_none() {
        return prefix;
    }
    let keep = max_chars.saturating_sub(1);
    let mut trimmed: String = s.chars().take(keep).collect();
    while trimmed.ends_with(char::is_whitespace) {
        trimmed.pop();
    }
    trimmed.push('…');
    trimmed
}

fn tone_tokens(tone: ToastTone) -> (Rgba, Rgba, &'static str, Rgba, Rgba) {
    let surface = if theme::is_light_theme() {
        theme::bg_surface()
    } else {
        theme::bg_elevated()
    };
    let border = theme::border_strong();
    match tone {
        ToastTone::Attention => (
            theme::waiting(),
            theme::waiting_tint(),
            icons::BELL,
            surface,
            border,
        ),
        ToastTone::Success => (
            theme::ready(),
            theme::ready_tint(),
            icons::CHECK,
            surface,
            border,
        ),
        ToastTone::Error => (
            theme::danger(),
            theme::danger_tint(),
            icons::CLOSE,
            surface,
            border,
        ),
        ToastTone::Info => (
            theme::accent_link(),
            theme::accent_tint(),
            icons::SRV_MARK,
            surface,
            border,
        ),
    }
}

fn render_extra_badge(extra: usize) -> AnyElement {
    div()
        .flex_shrink_0()
        .whitespace_nowrap()
        .px(theme::s(5.5))
        .py(theme::s(1.0))
        .rounded(theme::s(4.0))
        .bg(theme::bg_surface())
        .border_1()
        .border_color(theme::border_subtle())
        .font_family(theme::mono_font_family())
        .text_size(theme::st(10.0))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(theme::ink_secondary())
        .child(SharedString::from(format!("+{extra}")))
        .into_any_element()
}

/// iOS 18 32×32 continuous squircle icon tile — single crisp icon, zero double-icon clutter.
fn render_notification_avatar(
    agent: Option<&str>,
    _tone: ToastTone,
    tone_color: Rgba,
    badge_bg: Rgba,
    icon_svg: &'static str,
    _ring_bg: Rgba,
) -> AnyElement {
    let agent_clean = agent.map(str::trim).filter(|a| !a.is_empty());
    let (svg, fg, tile_bg) = if let Some(agent_id) = agent_clean {
        let (_, brand_fg) = theme::agent_semantic_colors(agent_id);
        (icons::agent_icon(agent_id), brand_fg, theme::bg_surface())
    } else {
        (icon_svg, tone_color, badge_bg)
    };
    div()
        .w(theme::s(32.0))
        .h(theme::s(32.0))
        .rounded(theme::s(9.0))
        .flex_shrink_0()
        .bg(tile_bg)
        .border_1()
        .border_color(theme::border_subtle())
        .flex()
        .items_center()
        .justify_center()
        .child(icons::icon(svg, 15.0, fg))
        .into_any_element()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastTone {
    Info,
    Success,
    Attention,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationTier {
    /// Quick checkpoint or <15s ping.
    Micro,
    /// Standard agent completion, question, or error.
    Standard,
    /// Major milestone (long autonomous run >= 2m or multi-agent completion streak >= 2).
    Major,
}

impl Default for NotificationTier {
    fn default() -> Self {
        Self::Standard
    }
}

#[derive(Debug, Clone)]
pub struct ToastCardData {
    pub id: u64,
    pub tone: ToastTone,
    pub agent: Option<String>,
    pub eyebrow: String,
    pub title: String,
    pub detail: Option<String>,
    /// Elapsed active work time in seconds when known.
    pub elapsed_secs: Option<u64>,
    /// Exact spoken quote from an installed game/media voice pack (e.g. `«Готов вкалывать!»`).
    pub voice_quote: Option<String>,
    #[allow(dead_code)]
    pub tier: NotificationTier,
    #[allow(dead_code)]
    pub is_question: bool,
    #[allow(dead_code)]
    pub streak: u8,
    pub ttl_ms: u64,
    pub exiting: bool,
    pub target_session: Option<(String, String)>,
    pub restart_on_click: bool,
    /// Optional semantic key used to replace stale/duplicate banners in-place (e.g. `"srv-update"`).
    pub dedup_key: Option<String>,
}

pub fn tier_for_notification(
    tone: ToastTone,
    elapsed_secs: Option<u64>,
    streak: u8,
) -> NotificationTier {
    if matches!(tone, ToastTone::Info) {
        return NotificationTier::Micro;
    }
    if matches!(tone, ToastTone::Success) && (elapsed_secs.unwrap_or(0) >= 120 || streak >= 2) {
        return NotificationTier::Major;
    }
    NotificationTier::Standard
}

/// Clean single-row iOS glass capsule used ONLY when the user explicitly selects `CompactFeed`.
fn render_compact_feed_chip(
    t: &ToastCardData,
    id_prefix: &str,
    on_hover: impl Fn(bool, &mut Window, &mut App) + 'static,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let id = t.id;
    let exiting = t.exiting;
    let hovered = is_toast_hovered(id);
    let (tone_color, badge_bg, icon_svg, _, _) = tone_tokens(t.tone);
    let title_text = truncate_chars(&t.title, 34);
    let meta_short = t
        .elapsed_secs
        .filter(|&s| s >= 10)
        .map(motion::format_duration_compact)
        .or_else(|| {
            let e = t.eyebrow.trim();
            (!e.is_empty()).then(|| truncate_chars(e, 16))
        });
    let agent_clean = t.agent.as_deref().map(str::trim).filter(|a| !a.is_empty());
    let (svg, fg, tile_bg) = if let Some(agent_id) = agent_clean {
        (
            icons::agent_icon(agent_id),
            theme::agent_semantic_colors(agent_id).1,
            theme::bg_surface(),
        )
    } else {
        (icon_svg, tone_color, badge_bg)
    };

    let chip = div()
        .id(SharedString::from(format!("{id_prefix}-feed-{id}")))
        .max_w(theme::s(356.0))
        .rounded_full()
        .overflow_hidden()
        .bg(theme::glass_surface())
        .border_1()
        .border_color(if hovered {
            theme::ink_muted()
        } else {
            theme::glass_rim()
        })
        .shadow(crate::views::ui::elevation_popover())
        .cursor_pointer()
        .occlude()
        .flex()
        .on_hover(move |&entered, window, cx| {
            if entered {
                set_hovered_toast(Some(id));
            } else {
                clear_hovered_toast(id);
            }
            on_hover(entered, window, cx);
        })
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .pl(theme::s(7.0))
                .pr(theme::s(8.0))
                .py(theme::s(6.0))
                .flex()
                .items_center()
                .gap(theme::s(8.0))
                .child(
                    div()
                        .w(theme::s(22.0))
                        .h(theme::s(22.0))
                        .rounded_full()
                        .flex_shrink_0()
                        .bg(tile_bg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icons::icon(svg, 11.5, fg)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(theme::st(12.5))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(theme::ink_bright())
                        .child(SharedString::from(title_text)),
                )
                .when_some(meta_short, |row, m| {
                    row.child(
                        div()
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .text_size(theme::st(10.5))
                            .text_color(theme::ink_muted())
                            .child(SharedString::from(m)),
                    )
                })
                .child(
                    div()
                        .id(SharedString::from(format!("{id_prefix}-feed-x-{id}")))
                        .w(theme::s(20.0))
                        .h(theme::s(20.0))
                        .rounded_full()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .opacity(if hovered { 0.92 } else { 0.36 })
                        .hover(|s| s.bg(theme::bg_surface()).opacity(1.0))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            on_dismiss(window, cx);
                        })
                        .child(icons::icon(icons::CLOSE, 9.5, theme::ink_secondary())),
                ),
        );

    if theme::reduced_motion() {
        return if exiting {
            chip.opacity(0.0).into_any_element()
        } else {
            chip.into_any_element()
        };
    }
    if exiting {
        chip.with_animation(
            SharedString::from(format!("{id_prefix}-feed-out-{id}")),
            Animation::new(Duration::from_millis(140)).with_easing(theme::ease_out_cubic),
            |c, d| c.opacity(1.0 - d).mt(px(theme::sf(-d * 10.0))),
        )
        .into_any_element()
    } else {
        chip.with_animation(
            SharedString::from(format!("{id_prefix}-feed-in-{id}")),
            Animation::new(Duration::from_millis(200)).with_easing(theme::ease_apple_spring),
            |c, d| c.opacity(d).mt(px(theme::sf((1.0 - d) * -12.0))),
        )
        .into_any_element()
    }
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

/// Apple HIG macOS Communication Notification banner used inside the main SRV window
/// and Code Window: concentric 16px squircle geometry, 36×36 agent avatar with status pip,
/// 13pt macOS title + compact metadata, hover-revealed circular macOS close pill, and no
/// distracting linear countdown bar (`notifications.md`, `accessibility.md › Cognitive`).
#[allow(dead_code)]
pub fn render_toast_card(
    t: &ToastCardData,
    id_prefix: &str,
    on_hover: impl Fn(bool, &mut Window, &mut App) + 'static,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    render_toast_card_styled(
        t,
        id_prefix,
        NotificationStyle::LiquidTrophy,
        false,
        on_hover,
        on_click,
        on_dismiss,
    )
}

/// Renders a unified iOS 18 push notification banner (`rounded(18)`, 32×32 continuous squircle
/// icon tile, single icon, calm frosted glass surface + rim, top-down spring drop-in).
/// Every card in the stack keeps the exact same visual grammar — no mismatched chip morphing.
pub fn render_toast_card_styled(
    t: &ToastCardData,
    id_prefix: &str,
    style: NotificationStyle,
    _compact_stack_item: bool,
    on_hover: impl Fn(bool, &mut Window, &mut App) + 'static,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    if matches!(style, NotificationStyle::CompactFeed) {
        return render_compact_feed_chip(t, id_prefix, on_hover, on_click, on_dismiss);
    }

    let id = t.id;
    let exiting = t.exiting;
    let hovered = is_toast_hovered(id);
    let (tone_color, badge_bg, icon_svg, card_bg, _) = tone_tokens(t.tone);
    let title_text = truncate_chars(&t.title, 38);
    let meta_text = t.eyebrow.trim();
    let elapsed_str = t
        .elapsed_secs
        .filter(|&s| s >= 10)
        .map(motion::format_duration_compact);
    let right_meta = match (
        (!meta_text.is_empty()).then(|| truncate_chars(meta_text, 18)),
        elapsed_str,
    ) {
        (Some(m), Some(d)) => Some(format!("{m} · {d}")),
        (Some(m), None) => Some(m),
        (None, Some(d)) => Some(d),
        (None, None) => None,
    };
    let detail_limit = if matches!(t.tone, ToastTone::Error) {
        160
    } else {
        104
    };
    let detail_text = t
        .detail
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(|d| truncate_chars(d, detail_limit));
    let quote_text = t
        .voice_quote
        .as_deref()
        .map(str::trim)
        .filter(|q| !q.is_empty())
        .map(|q| format!("“{}”", truncate_chars(q, 58)));
    let is_single_line = detail_text.is_none() && quote_text.is_none();
    let action_hint = if t.restart_on_click {
        Some("Restart")
    } else if t.target_session.is_some() {
        Some("Open")
    } else {
        None
    };

    let card = div()
        .id(SharedString::from(format!("{id_prefix}-card-{id}")))
        .relative()
        .w(theme::s(356.0))
        .rounded(theme::s(18.0))
        .overflow_hidden()
        .bg(theme::glass_surface())
        .border_1()
        .border_color(if hovered {
            theme::ink_muted()
        } else {
            theme::glass_rim()
        })
        .shadow(crate::views::ui::elevation_popover())
        .cursor_pointer()
        .occlude()
        .active(|s| s.opacity(0.94))
        .on_hover(move |&entered, window, cx| {
            if entered {
                set_hovered_toast(Some(id));
            } else {
                clear_hovered_toast(id);
            }
            on_hover(entered, window, cx);
        })
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
        })
        .flex()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .px(theme::s(13.0))
                .py(theme::s(10.5))
                .flex()
                .when(is_single_line, |el| el.items_center())
                .when(!is_single_line, |el| el.items_start())
                .gap(theme::s(11.0))
                .child(render_notification_avatar(
                    t.agent.as_deref(),
                    t.tone,
                    tone_color,
                    badge_bg,
                    icon_svg,
                    card_bg,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(theme::s(2.0))
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .gap(theme::s(6.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(theme::st(13.0))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(if matches!(t.tone, ToastTone::Error) {
                                            theme::danger_ink()
                                        } else {
                                            theme::ink_bright()
                                        })
                                        .child(SharedString::from(title_text)),
                                )
                                .when_some(
                                    if hovered && action_hint.is_some() {
                                        action_hint.map(String::from)
                                    } else {
                                        right_meta
                                    },
                                    |row, m| {
                                        let is_act = hovered && action_hint.is_some();
                                        row.child(
                                            div()
                                                .flex_shrink_0()
                                                .whitespace_nowrap()
                                                .when(is_act, |el| {
                                                    el.px(theme::s(8.0))
                                                        .py(px(1.5))
                                                        .rounded_full()
                                                        .bg(theme::bg_surface())
                                                        .border_1()
                                                        .border_color(theme::border_subtle())
                                                        .text_color(theme::ink_bright())
                                                })
                                                .when(!is_act, |el| {
                                                    el.text_color(theme::ink_muted())
                                                })
                                                .text_size(theme::st(10.5))
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .child(SharedString::from(m)),
                                        )
                                    },
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!("{id_prefix}-x-{id}")))
                                        .w(theme::s(20.0))
                                        .h(theme::s(20.0))
                                        .rounded_full()
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .opacity(if hovered { 0.92 } else { 0.34 })
                                        .hover(|s| s.bg(theme::bg_surface()).opacity(1.0))
                                        .active(|s| s.opacity(0.75))
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation()
                                        })
                                        .on_click(move |_, window, cx| {
                                            cx.stop_propagation();
                                            on_dismiss(window, cx);
                                        })
                                        .child(icons::icon(
                                            icons::CLOSE,
                                            9.5,
                                            theme::ink_secondary(),
                                        )),
                                ),
                        )
                        .when_some(detail_text.clone(), |col, d| {
                            col.child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .text_size(theme::st(12.0))
                                    .line_height(theme::st(16.0))
                                    .text_color(theme::ink_secondary())
                                    .overflow_hidden()
                                    .child(SharedString::from(d)),
                            )
                        })
                        .when_some(quote_text, |col, q| {
                            col.child(
                                div()
                                    .truncate()
                                    .text_size(theme::st(11.0))
                                    .text_color(if detail_text.is_some() {
                                        theme::ink_muted()
                                    } else {
                                        theme::ink_secondary()
                                    })
                                    .child(SharedString::from(q)),
                            )
                        }),
                ),
        );

    if theme::reduced_motion() {
        return if exiting {
            card.opacity(0.0).into_any_element()
        } else {
            card.into_any_element()
        };
    }

    if exiting {
        card.with_animation(
            SharedString::from(format!("{id_prefix}-out-{id}")),
            Animation::new(Duration::from_millis(145)).with_easing(theme::ease_out_cubic),
            |c, d| c.opacity(1.0 - d).mt(px(theme::sf(-d * 10.0))),
        )
        .into_any_element()
    } else {
        card.with_animation(
            SharedString::from(format!("{id_prefix}-in-{id}")),
            Animation::new(Duration::from_millis(215)).with_easing(theme::ease_apple_spring),
            |c, d| c.opacity(d).mt(px(theme::sf((1.0 - d) * -14.0))),
        )
        .into_any_element()
    }
}

pub const OVERLAY_CARD_W: f32 = 356.0;
pub const OVERLAY_CARD_H: f32 = 76.0;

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
/// never apply backdrop blur or capture clicks outside the card itself, while preserving the
/// exact macOS Communication Notification interior anatomy (36×36 agent squircle + status pip,
/// 13pt Semibold title + metadata, hover close pill, zero countdown bar clutter).
fn render_overlay_card_row(
    t: &ToastCardData,
    with_top_divider: bool,
    is_hovered: bool,
    extra_count: usize,
    on_hover: impl Fn(bool, &mut Window, &mut App) + 'static,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let id = t.id;
    let (tone_color, badge_bg, icon_svg, card_bg, _) = tone_tokens(t.tone);
    let title_text = truncate_chars(&t.title, 28);
    let meta_text = t.eyebrow.trim();
    let elapsed_str = t
        .elapsed_secs
        .filter(|&s| s >= 10)
        .map(motion::format_duration_compact);
    let meta_str = match (
        (!meta_text.is_empty()).then(|| truncate_chars(meta_text, 16)),
        elapsed_str,
    ) {
        (Some(m), Some(d)) => Some(format!("{m} · {d}")),
        (Some(m), None) => Some(m),
        (None, Some(d)) => Some(d),
        (None, None) => None,
    };
    let subtitle = t
        .detail
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(|d| truncate_chars(d, 76))
        .or_else(|| {
            t.voice_quote
                .as_deref()
                .map(str::trim)
                .filter(|q| !q.is_empty())
                .map(|q| format!("“{}”", truncate_chars(q, 54)))
        });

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
        .active(|s| s.opacity(0.94))
        .on_hover(move |&entered, window, cx| {
            on_hover(entered, window, cx);
        })
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
        })
        .flex()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .px(theme::s(12.0))
                .py(theme::s(9.5))
                .flex()
                .items_center()
                .gap(theme::s(10.0))
                .child(render_notification_avatar(
                    t.agent.as_deref(),
                    t.tone,
                    tone_color,
                    badge_bg,
                    icon_svg,
                    card_bg,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(theme::s(2.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(theme::s(6.0))
                                .min_w_0()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(theme::st(12.5))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(if matches!(t.tone, ToastTone::Error) {
                                            theme::danger_ink()
                                        } else {
                                            theme::ink_bright()
                                        })
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .child(SharedString::from(title_text)),
                                )
                                .when_some(meta_str, |row, m| {
                                    row.child(
                                        div()
                                            .flex_shrink_0()
                                            .whitespace_nowrap()
                                            .font_family(theme::mono_font_family())
                                            .text_size(theme::st(10.0))
                                            .text_color(theme::ink_muted())
                                            .child(SharedString::from(m)),
                                    )
                                })
                                .when(extra_count > 0, |row| {
                                    row.child(render_extra_badge(extra_count))
                                }),
                        )
                        .when_some(subtitle, |col, d| {
                            col.child(
                                div()
                                    .text_size(theme::st(11.5))
                                    .line_height(theme::st(15.0))
                                    .text_color(theme::ink_secondary())
                                    .overflow_hidden()
                                    .child(SharedString::from(d)),
                            )
                        }),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("sys-toast-x-{id}")))
                        .w(theme::s(20.0))
                        .h(theme::s(20.0))
                        .rounded_full()
                        .flex_shrink_0()
                        .opacity(if is_hovered { 0.92 } else { 0.36 })
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover(|s| s.bg(theme::bg_surface()).opacity(1.0))
                        .active(|s| s.opacity(0.75))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            on_dismiss(window, cx);
                        })
                        .child(icons::icon(icons::CLOSE, 9.5, theme::ink_secondary())),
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
    hovered_id: Option<u64>,
    own_handle: Option<WindowHandle<Self>>,
    on_click: Rc<dyn Fn(ToastCardData, &mut App)>,
    on_closed: Rc<dyn Fn(&mut App)>,
}

impl NotificationOverlay {
    fn schedule_auto_dismiss(id: u64, ttl_ms: u64, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut remaining = ttl_ms;
            while remaining > 0 {
                let step = remaining.min(HOVER_TICK_MS);
                cx.background_executor()
                    .timer(Duration::from_millis(step))
                    .await;
                let mut alive = false;
                let mut paused = false;
                let res = this.update(cx, |ov, _| {
                    alive = ov.cards.iter().any(|c| c.id == id);
                    paused = ov.hovered_id == Some(id);
                });
                if res.is_err() || !alive {
                    return;
                }
                if !paused {
                    remaining = remaining.saturating_sub(step);
                }
            }
            let _ = this.update(cx, |ov, cx| {
                ov.dismiss_card(id, cx);
            });
        })
        .detach();
    }

    fn new(
        first_card: ToastCardData,
        on_click: Rc<dyn Fn(ToastCardData, &mut App)>,
        on_closed: Rc<dyn Fn(&mut App)>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::schedule_auto_dismiss(first_card.id, first_card.ttl_ms, cx);
        Self {
            cards: vec![first_card],
            hovered_id: None,
            own_handle: None,
            on_click,
            on_closed,
        }
    }

    pub fn set_window_handle(&mut self, handle: WindowHandle<Self>) {
        self.own_handle = Some(handle);
    }

    fn set_card_hovered(&mut self, id: u64, entered: bool, cx: &mut Context<Self>) {
        if entered {
            set_hovered_toast(Some(id));
            if self.hovered_id != Some(id) {
                self.hovered_id = Some(id);
                cx.notify();
            }
        } else {
            clear_hovered_toast(id);
            if self.hovered_id == Some(id) {
                self.hovered_id = None;
                cx.notify();
            }
        }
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
        if let Some(ref key) = card.dedup_key {
            if let Some(pos) = self
                .cards
                .iter()
                .position(|c| c.dedup_key.as_deref() == Some(key.as_str()))
            {
                let old = self.cards.remove(pos);
                if self.hovered_id == Some(old.id) {
                    self.hovered_id = None;
                    clear_hovered_toast(old.id);
                }
            }
        }
        self.cards.push(card);
        while self.cards.len() > MAX_QUEUED_CARDS {
            let dropped = self.cards.remove(0);
            if self.hovered_id == Some(dropped.id) {
                self.hovered_id = None;
                clear_hovered_toast(dropped.id);
            }
        }
        self.sync_window_geometry(window);
        cx.notify();

        Self::schedule_auto_dismiss(id, ttl_ms, cx);
    }

    pub fn dismiss_card(&mut self, id: u64, cx: &mut Context<Self>) {
        let prev_len = self.cards.len();
        self.cards.retain(|c| c.id != id);
        if self.hovered_id == Some(id) {
            self.hovered_id = None;
            clear_hovered_toast(id);
        }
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
        let visible_start = self.cards.len().saturating_sub(2);
        let extra = visible_start;
        let visible = &self.cards[visible_start..];
        let vis_len = visible.len();

        let outer_bg = if theme::is_light_theme() {
            theme::bg_surface()
        } else {
            theme::bg_elevated()
        };
        div()
            .id("srv-system-notify-overlay")
            .size_full()
            .overflow_hidden()
            .bg(outer_bg)
            .border_1()
            .border_color(theme::glass_rim())
            .flex()
            .flex_col()
            .children(visible.iter().enumerate().map(|(idx, t)| {
                let card_clone = t.clone();
                let id = t.id;
                let is_hovered = self.hovered_id == Some(id);
                let extra_for_row = if idx + 1 == vis_len { extra } else { 0 };
                let ent_hover = entity.clone();
                let ent_click = entity.clone();
                let ent_dismiss = entity.clone();
                let cb = on_click_cb.clone();
                render_overlay_card_row(
                    t,
                    idx > 0,
                    is_hovered,
                    extra_for_row,
                    move |entered, _, cx| {
                        if let Some(e) = ent_hover.upgrade() {
                            e.update(cx, |ov, cx| ov.set_card_hovered(id, entered, cx));
                        }
                    },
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

    #[test]
    fn truncate_chars_respects_utf8_boundaries_and_ellipsis() {
        assert_eq!(truncate_chars("hello", 10), "hello");
        assert_eq!(truncate_chars("hello", 5), "hello");
        assert_eq!(truncate_chars("hello world", 7), "hello…");
        assert_eq!(truncate_chars("привет мир", 7), "привет…");
    }

    #[test]
    fn hover_tracking_clears_only_matching_toast_id() {
        set_hovered_toast(Some(42));
        assert!(is_toast_hovered(42));
        assert!(!is_toast_hovered(99));

        // Stale leave from a previous toast must not wipe the newly hovered toast.
        clear_hovered_toast(99);
        assert!(is_toast_hovered(42));

        clear_hovered_toast(42);
        assert!(!is_toast_hovered(42));
    }
}
