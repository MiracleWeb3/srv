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
    match tone {
        ToastTone::Attention => (
            theme::waiting(),
            theme::waiting_tint(),
            icons::BELL,
            surface,
            theme::glass_rim(),
        ),
        ToastTone::Success => (
            theme::ready(),
            theme::ready_tint(),
            icons::CHECK,
            surface,
            theme::glass_rim(),
        ),
        ToastTone::Error => (
            theme::danger(),
            theme::danger_tint(),
            icons::CLOSE,
            theme::danger_surface(),
            theme::danger(),
        ),
        ToastTone::Info => (
            theme::accent_link(),
            theme::accent_tint(),
            icons::SRV_MARK,
            surface,
            theme::glass_rim(),
        ),
    }
}

fn render_extra_badge(extra: usize) -> AnyElement {
    div()
        .flex_shrink_0()
        .whitespace_nowrap()
        .px(theme::s(6.5))
        .py(theme::s(1.5))
        .rounded_full()
        .bg(theme::bg_surface())
        .border_1()
        .border_color(theme::border_strong())
        .text_size(theme::st(10.5))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(theme::ink_secondary())
        .child(SharedString::from(format!("+{extra}")))
        .into_any_element()
}

/// Communication-style 36×36 leading squircle avatar (Apple HIG `notifications.md` +
/// `accessibility.md › Vision`: brand vector + corner status pip with distinct glyph, never color alone).
fn render_notification_avatar(
    agent: Option<&str>,
    tone: ToastTone,
    tone_color: Rgba,
    badge_bg: Rgba,
    icon_svg: &'static str,
    ring_bg: Rgba,
) -> AnyElement {
    let agent_clean = agent.map(str::trim).filter(|a| !a.is_empty());
    if let Some(agent_id) = agent_clean {
        let (brand_bg, brand_fg) = theme::agent_semantic_colors(agent_id);
        let pip_fg = if matches!(tone, ToastTone::Attention | ToastTone::Success)
            && !theme::is_light_theme()
        {
            gpui::rgb(0x111113)
        } else {
            gpui::rgb(0xFFFFFF)
        };
        let pip_icon = match tone {
            ToastTone::Success => icons::CHECK,
            ToastTone::Error => icons::CLOSE,
            ToastTone::Attention | ToastTone::Info => icons::BELL,
        };
        crate::views::ui::squircle_with_corner_badge(
            theme::s(36.0),
            div()
                .size_full()
                .rounded(theme::s(9.5))
                .bg(brand_bg)
                .border_1()
                .border_color(theme::border_subtle())
                .flex()
                .items_center()
                .justify_center()
                .child(icons::icon(icons::agent_icon(agent_id), 19.0, brand_fg))
                .into_any_element(),
            theme::s(18.0),
            px(theme::sf(-3.0)),
            ring_bg,
            div()
                .w(theme::s(14.0))
                .h(theme::s(14.0))
                .rounded_full()
                .bg(tone_color)
                .flex()
                .items_center()
                .justify_center()
                .child(icons::icon(pip_icon, 8.5, pip_fg))
                .into_any_element(),
        )
    } else {
        div()
            .w(theme::s(34.0))
            .h(theme::s(34.0))
            .rounded(theme::s(9.0))
            .flex_shrink_0()
            .bg(badge_bg)
            .border_1()
            .border_color(theme::border_subtle())
            .flex()
            .items_center()
            .justify_center()
            .child(icons::icon(icon_svg, 16.0, tone_color))
            .into_any_element()
    }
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
    pub tier: NotificationTier,
    pub is_question: bool,
    pub streak: u8,
    pub ttl_ms: u64,
    pub exiting: bool,
    pub target_session: Option<(String, String)>,
    pub restart_on_click: bool,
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

/// Compact 3-bar Apple Codec wave shown inside Question banners (fuses MGS Codec signal with
/// macOS Siri/Liquid Glass minimalism).
fn render_codec_wave(color: Rgba, id: u64) -> AnyElement {
    let base = div().flex_shrink_0().child(motion::render_activity_bars(
        [0.42, 0.92, 0.58],
        0.92,
        theme::s(13.0),
        theme::s(11.0),
        color,
    ));
    if theme::reduced_motion() {
        return base.into_any_element();
    }
    div()
        .flex_shrink_0()
        .with_animation(
            SharedString::from(format!("codec-wave-{id}")),
            Animation::new(Duration::from_millis(3400)),
            move |el, d| {
                let bars = if d >= 0.999 {
                    [0.42, 0.92, 0.58]
                } else {
                    let p = d * 4.0 * std::f32::consts::TAU;
                    let fade = if d > 0.80 {
                        ((1.0 - d) / 0.20).clamp(0.0, 1.0)
                    } else {
                        1.0
                    };
                    let w0 = 0.28 + 0.64 * (0.5 + 0.5 * (p + 0.2).sin());
                    let w1 = 0.34 + 0.66 * (0.5 + 0.5 * (p * 1.4 + 1.5).sin());
                    let w2 = 0.26 + 0.64 * (0.5 + 0.5 * (p * 1.1 + 3.0).sin());
                    [
                        0.42 + (w0 - 0.42) * fade,
                        0.92 + (w1 - 0.92) * fade,
                        0.58 + (w2 - 0.58) * fade,
                    ]
                };
                el.child(motion::render_activity_bars(
                    bars,
                    0.95,
                    theme::s(13.0),
                    theme::s(11.0),
                    color,
                ))
            },
        )
        .into_any_element()
}

fn render_elapsed_pill(secs: u64, tone: ToastTone, is_major: bool) -> AnyElement {
    let fg = if is_major {
        theme::ready()
    } else if matches!(tone, ToastTone::Attention) {
        theme::waiting()
    } else {
        theme::ink_secondary()
    };
    let bg = if is_major {
        theme::ready_tint()
    } else {
        theme::bg_surface()
    };
    div()
        .flex_shrink_0()
        .whitespace_nowrap()
        .px(theme::s(6.0))
        .py(theme::s(1.5))
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(if is_major {
            theme::ready()
        } else {
            theme::border_subtle()
        })
        .font_family(theme::mono_font_family())
        .text_size(theme::st(10.0))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(fg)
        .child(SharedString::from(motion::format_duration_compact(secs)))
        .into_any_element()
}

/// Ultra-slim single-row Apple Liquid Glass Kill-Feed chip used both for `CompactFeed` mode
/// and for older stacked alerts beneath the primary Liquid Trophy banner.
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
    let (tone_color, badge_bg, icon_svg, card_bg, border_color) = tone_tokens(t.tone);
    let title_text = truncate_chars(&t.title, 34);
    let dur_text = t
        .elapsed_secs
        .filter(|&s| s >= 10)
        .map(motion::format_duration_compact);
    let agent_clean = t.agent.as_deref().map(str::trim).filter(|a| !a.is_empty());

    let chip = div()
        .id(SharedString::from(format!("{id_prefix}-feed-{id}")))
        .max_w(theme::s(336.0))
        .rounded_full()
        .overflow_hidden()
        .bg(card_bg)
        .border_1()
        .border_color(if hovered {
            theme::accent_link()
        } else {
            border_color
        })
        .shadow(crate::views::ui::elevation_card())
        .cursor_pointer()
        .occlude()
        .px(theme::s(9.0))
        .py(theme::s(5.5))
        .flex()
        .items_center()
        .gap(theme::s(7.5))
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
        .child(if let Some(agent_id) = agent_clean {
            let (brand_bg, brand_fg) = theme::agent_semantic_colors(agent_id);
            div()
                .w(theme::s(20.0))
                .h(theme::s(20.0))
                .rounded(theme::s(6.0))
                .flex_shrink_0()
                .bg(brand_bg)
                .flex()
                .items_center()
                .justify_center()
                .child(icons::icon(icons::agent_icon(agent_id), 12.0, brand_fg))
        } else {
            div()
                .w(theme::s(20.0))
                .h(theme::s(20.0))
                .rounded_full()
                .flex_shrink_0()
                .bg(badge_bg)
                .flex()
                .items_center()
                .justify_center()
                .child(icons::icon(icon_svg, 11.0, tone_color))
        })
        .child(
            div()
                .w(theme::s(6.0))
                .h(theme::s(6.0))
                .rounded_full()
                .flex_shrink_0()
                .bg(tone_color),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(theme::st(12.0))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(theme::ink_bright())
                .child(SharedString::from(title_text)),
        )
        .when(t.is_question, |row| {
            row.child(render_codec_wave(tone_color, id))
        })
        .when_some(dur_text, |row, d| {
            row.child(
                div()
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .font_family(theme::mono_font_family())
                    .text_size(theme::st(10.0))
                    .text_color(theme::ink_secondary())
                    .child(SharedString::from(d)),
            )
        })
        .when(hovered && !exiting, |row| {
            row.child(
                div()
                    .id(SharedString::from(format!("{id_prefix}-feed-x-{id}")))
                    .w(theme::s(16.0))
                    .h(theme::s(16.0))
                    .rounded_full()
                    .flex_shrink_0()
                    .bg(theme::bg_surface())
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        on_dismiss(window, cx);
                    })
                    .child(icons::icon(icons::CLOSE, 8.5, theme::ink_primary())),
            )
        });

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
            |c, d| c.opacity(1.0 - d).mr(px(theme::sf(-d * 14.0))),
        )
        .into_any_element()
    } else {
        chip.with_animation(
            SharedString::from(format!("{id_prefix}-feed-in-{id}")),
            Animation::new(Duration::from_millis(190))
                .with_easing(theme::ease_spring_critically_damped),
            |c, d| c.opacity(d).mr(px(theme::sf((1.0 - d) * -16.0))),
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

/// Renders an in-app notification banner in the chosen Apple × Game presentation style:
/// - `LiquidTrophy`: Apple Liquid Glass concentric capsule with GPU specular sheen sweep,
///   live Codec equalizer bars for `Question`, compact elapsed-time & streak pills for `Major`
///   completions, spoken voice-pack quote line, and compact Kill-Feed stacking for older items.
/// - `CompactFeed`: ultra-slim 1-row Apple Glass Kill-Feed chips for high-concurrency multi-agent work.
/// - `ClassicApple`: quiet macOS Communication Notification banner.
pub fn render_toast_card_styled(
    t: &ToastCardData,
    id_prefix: &str,
    style: NotificationStyle,
    compact_stack_item: bool,
    on_hover: impl Fn(bool, &mut Window, &mut App) + 'static,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    if matches!(style, NotificationStyle::CompactFeed)
        || (matches!(style, NotificationStyle::LiquidTrophy) && compact_stack_item)
    {
        return render_compact_feed_chip(t, id_prefix, on_hover, on_click, on_dismiss);
    }

    let id = t.id;
    let exiting = t.exiting;
    let hovered = is_toast_hovered(id);
    let is_trophy = matches!(style, NotificationStyle::LiquidTrophy);
    let is_major = is_trophy && matches!(t.tier, NotificationTier::Major);
    let (tone_color, badge_bg, icon_svg, card_bg, base_border) = tone_tokens(t.tone);
    let border_color = if is_major {
        let mut c = tone_color;
        c.a = 0.62;
        c
    } else if is_trophy && t.is_question {
        let mut c = theme::waiting();
        c.a = 0.48;
        c
    } else {
        base_border
    };
    let sheen_accent = t
        .agent
        .as_deref()
        .map(str::trim)
        .filter(|a| !a.is_empty())
        .map(|a| theme::agent_semantic_colors(a).1)
        .unwrap_or(tone_color);
    let title_text = truncate_chars(&t.title, 42);
    let meta_text = t.eyebrow.trim();
    let meta_str = if meta_text.is_empty() {
        None
    } else {
        Some(truncate_chars(meta_text, 24))
    };
    let quote_text = t
        .voice_quote
        .as_deref()
        .map(str::trim)
        .filter(|q| !q.is_empty())
        .map(|q| format!("“{}”", truncate_chars(q, 58)));
    let detail_limit = if matches!(t.tone, ToastTone::Error) {
        180
    } else {
        110
    };
    let detail_text = t
        .detail
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(|d| truncate_chars(d, detail_limit));
    let elapsed_badge = t.elapsed_secs.filter(|&s| s >= 10);
    let show_streak = is_trophy && t.streak >= 2 && matches!(t.tone, ToastTone::Success);
    let meta_color = match t.tone {
        ToastTone::Error => theme::danger_ink(),
        ToastTone::Attention => theme::waiting(),
        ToastTone::Success if is_major => theme::ready(),
        _ => theme::ink_secondary(),
    };
    let action_hint = if t.restart_on_click {
        Some("Restart")
    } else if t.target_session.is_some() {
        Some(if t.is_question { "Jump" } else { "Open" })
    } else {
        None
    };

    let corner_r = if is_trophy {
        theme::s(18.0)
    } else {
        theme::s(16.0)
    };

    let sheen_overlay = if is_trophy && !theme::reduced_motion() && !exiting {
        Some(
            div()
                .absolute()
                .inset_0()
                .with_animation(
                    SharedString::from(format!("{id_prefix}-sheen-{id}")),
                    Animation::new(Duration::from_millis(if is_major { 760 } else { 560 }))
                        .with_easing(theme::ease_out_cubic),
                    move |el, d| {
                        el.child(motion::render_trophy_sheen(
                            d,
                            sheen_accent,
                            is_major,
                            corner_r,
                        ))
                    },
                )
                .into_any_element(),
        )
    } else {
        None
    };

    let banner = div()
        .id(SharedString::from(format!("{id_prefix}-card-{id}")))
        .relative()
        .w(theme::s(if is_trophy { 398.0 } else { 348.0 }))
        .rounded(corner_r)
        .overflow_hidden()
        .bg(card_bg)
        .border_1()
        .border_color(border_color)
        .shadow(if is_major {
            crate::views::ui::elevation_island()
        } else {
            crate::views::ui::elevation_popover()
        })
        .cursor_pointer()
        .occlude()
        .active(|s| s.opacity(0.92))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
        })
        .px(theme::s(13.0))
        .py(theme::s(11.0))
        .flex()
        .items_center()
        .gap(theme::s(11.0))
        .when_some(sheen_overlay, |el, s| el.child(s))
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
                .gap(theme::s(2.5))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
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
                        .when(is_trophy && t.is_question && !hovered, |row| {
                            row.child(render_codec_wave(theme::waiting(), id))
                        })
                        .when(show_streak && !hovered, |row| {
                            row.child(
                                div()
                                    .flex_shrink_0()
                                    .whitespace_nowrap()
                                    .px(theme::s(5.5))
                                    .py(theme::s(1.0))
                                    .rounded_full()
                                    .bg(theme::accent_tint())
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(9.5))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme::accent_link())
                                    .child(SharedString::from(format!("×{}", t.streak))),
                            )
                        })
                        .when_some(
                            if !hovered { elapsed_badge } else { None },
                            |row, secs| row.child(render_elapsed_pill(secs, t.tone, is_major)),
                        )
                        .when_some(
                            if hovered {
                                action_hint.map(String::from).or(meta_str.clone())
                            } else {
                                meta_str
                            },
                            |row, m| {
                                let is_action = hovered && action_hint.is_some();
                                row.child(
                                    div()
                                        .flex_shrink_0()
                                        .whitespace_nowrap()
                                        .when(is_action, |el| {
                                            el.px(theme::s(7.5))
                                                .py(theme::s(1.5))
                                                .rounded_full()
                                                .bg(theme::accent_tint())
                                                .text_color(theme::accent_link())
                                        })
                                        .when(!is_action, |el| el.text_color(meta_color))
                                        .text_size(theme::st(11.0))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .child(SharedString::from(m)),
                                )
                            },
                        ),
                )
                .when_some(quote_text, |col, q| {
                    col.child(
                        div()
                            .truncate()
                            .text_size(theme::st(11.5))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(if t.is_question {
                                theme::waiting()
                            } else if is_major {
                                theme::ready()
                            } else {
                                theme::accent_link()
                            })
                            .child(SharedString::from(q)),
                    )
                })
                .when_some(detail_text, |col, d| {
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
                }),
        );

    // Outer relative wrapper allows the macOS-style circular close pill to sit cleanly on the
    // top-left corner on hover without being clipped by the banner's concentric rounded bounds.
    let card = div()
        .id(SharedString::from(format!("{id_prefix}-wrap-{id}")))
        .relative()
        .pt(theme::s(6.0))
        .pl(theme::s(6.0))
        .on_hover(move |&entered, window, cx| {
            if entered {
                set_hovered_toast(Some(id));
            } else {
                clear_hovered_toast(id);
            }
            on_hover(entered, window, cx);
        })
        .child(banner)
        .when(hovered && !exiting, |wrap| {
            wrap.child(
                div()
                    .id(SharedString::from(format!("{id_prefix}-x-{id}")))
                    .absolute()
                    .left(px(0.0))
                    .top(px(0.0))
                    .w(theme::s(22.0))
                    .h(theme::s(22.0))
                    .rounded_full()
                    .bg(theme::bg_elevated())
                    .border_1()
                    .border_color(theme::border_strong())
                    .shadow(crate::views::ui::elevation_card())
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(theme::bg_surface()))
                    .active(|s| s.opacity(0.75))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        on_dismiss(window, cx);
                    })
                    .child(icons::icon(icons::CLOSE, 10.5, theme::ink_primary())),
            )
        });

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
            Animation::new(Duration::from_millis(160)).with_easing(theme::ease_out_cubic),
            |c, d| c.opacity(1.0 - d).mr(px(theme::sf(-d * 18.0))),
        )
        .into_any_element()
    } else {
        card.with_animation(
            SharedString::from(format!("{id_prefix}-in-{id}")),
            Animation::new(Duration::from_millis(220))
                .with_easing(theme::ease_spring_critically_damped),
            |c, d| c.opacity(d).mr(px(theme::sf((1.0 - d) * -20.0))),
        )
        .into_any_element()
    }
}

pub const OVERLAY_CARD_W: f32 = 352.0;
pub const OVERLAY_CARD_H: f32 = 84.0;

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
    let is_major = matches!(t.tier, NotificationTier::Major);
    let title_text = truncate_chars(&t.title, 30);
    let meta_text = t.eyebrow.trim();
    let meta_str = if meta_text.is_empty() {
        None
    } else {
        Some(truncate_chars(meta_text, 18))
    };
    let quote_or_detail = t
        .voice_quote
        .as_deref()
        .map(str::trim)
        .filter(|q| !q.is_empty())
        .map(|q| (true, format!("“{}”", truncate_chars(q, 54))))
        .or_else(|| {
            t.detail
                .as_deref()
                .map(str::trim)
                .filter(|d| !d.is_empty())
                .map(|d| (false, truncate_chars(d, 86)))
        });
    let elapsed_badge = t.elapsed_secs.filter(|&s| s >= 10);
    let meta_color = match t.tone {
        ToastTone::Error => theme::danger_ink(),
        ToastTone::Attention => theme::waiting(),
        ToastTone::Success if is_major => theme::ready(),
        _ => theme::ink_secondary(),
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
        .active(|s| s.opacity(0.92))
        .on_hover(move |&entered, window, cx| {
            on_hover(entered, window, cx);
        })
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
        })
        .px(theme::s(12.0))
        .py(theme::s(10.0))
        .flex()
        .items_center()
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
                .gap(theme::s(2.5))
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
                                .text_size(theme::st(13.0))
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
                        .when(t.is_question, |row| {
                            row.child(render_codec_wave(theme::waiting(), id))
                        })
                        .when_some(elapsed_badge, |row, secs| {
                            row.child(render_elapsed_pill(secs, t.tone, is_major))
                        })
                        .when_some(meta_str, |row, m| {
                            row.child(
                                div()
                                    .flex_shrink_0()
                                    .whitespace_nowrap()
                                    .text_size(theme::st(11.0))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(meta_color)
                                    .child(SharedString::from(m)),
                            )
                        })
                        .when(extra_count > 0, |row| {
                            row.child(render_extra_badge(extra_count))
                        }),
                )
                .when_some(quote_or_detail, |col, (is_quote, d)| {
                    col.child(
                        div()
                            .text_size(theme::st(12.0))
                            .line_height(theme::st(15.5))
                            .when(is_quote, |el| el.font_weight(gpui::FontWeight::MEDIUM))
                            .text_color(if is_quote {
                                theme::accent_link()
                            } else {
                                theme::ink_secondary()
                            })
                            .overflow_hidden()
                            .child(SharedString::from(d)),
                    )
                }),
        )
        .when(is_hovered, |row| {
            row.child(
                div()
                    .id(SharedString::from(format!("sys-toast-x-{id}")))
                    .w(theme::s(22.0))
                    .h(theme::s(22.0))
                    .rounded_full()
                    .flex_shrink_0()
                    .bg(theme::bg_surface())
                    .border_1()
                    .border_color(theme::border_strong())
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(theme::bg_elevated()))
                    .active(|s| s.opacity(0.75))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        on_dismiss(window, cx);
                    })
                    .child(icons::icon(icons::CLOSE, 10.5, theme::ink_primary())),
            )
        })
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
