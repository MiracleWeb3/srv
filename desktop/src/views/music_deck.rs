//! Hardware-accelerated GPUI Audio Capsule & Floating Music Deck for SRV Desktop.
//! - Zero-reflow single-batch `canvas` GPU spectrum (16 bars), oscilloscope wave, and eco mode
//! - Interactive clickable 48-bar waveform seek scrubber + clickable volume slider
//! - Universal YouTube / Spotify / SoundCloud / Radio / Local File input + instant search results
//! - Works first-class in Dark themes AND Light themes, using a crisp 2px track-accent rim (never muddy wash)

use gpui::{
    canvas, div, fill, img, point, prelude::*, px, rgb, size, Animation, AnimationExt, AnyElement,
    App, Bounds, Entity, FontWeight, MouseButton, ObjectFit, Pixels, RenderImage, Rgba,
    SharedString, Window,
};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use crate::icons;
use crate::music::engine::MusicPlayer;
use crate::music::{
    format_timecode, LiveAudioTelemetry, PlaybackState, RepeatMode, Track, VizMode,
};
use crate::theme;
use crate::views::text_input::TextInput;
use crate::views::tooltip;
use crate::views::ui;

#[derive(Debug, Clone)]
pub enum MusicAction {
    ToggleDeck,
    CloseDeck,
    TogglePlayPause,
    Next,
    Prev,
    SeekFraction(f32),
    SetVolume(f32),
    ToggleMute,
    ToggleAutoDuck,
    CycleVizMode,
    CycleRepeat,
    ToggleShuffle,
    CycleCookiesBrowser,
    SubmitQuery(String),
    PlaySearchResult(Track),
    QueueSearchResult(Track),
    PlayQueueIndex(usize),
    RemoveQueueIndex(usize),
    ClearQueue,
    RestoreRadioPresets,
}

fn rgba_with_alpha(c: Rgba, alpha: f32) -> Rgba {
    Rgba {
        r: c.r,
        g: c.g,
        b: c.b,
        a: alpha.clamp(0.0, 1.0),
    }
}

/// Ensures bright track/cover accents (e.g. emerald `#34D399` or amber `#F0B45A`) stay crisp and
/// legible when rendered as text/badges on light ceramic/paper surfaces without dulling dark mode.
fn track_accent_ink(hex: u32) -> Rgba {
    let base = rgb(hex);
    if !theme::is_light_theme() {
        return base;
    }
    let lum = 0.2126 * base.r + 0.7152 * base.g + 0.0722 * base.b;
    if lum <= 0.42 {
        return base;
    }
    let scale = (0.42 / lum).clamp(0.55, 0.85);
    Rgba {
        r: base.r * scale,
        g: base.g * scale,
        b: base.b * scale,
        a: 1.0,
    }
}

/// Compact Titlebar Audio Capsule (sits gracefully alongside Notify/Search pills without stealing layout).
/// - Stopped & empty: quiet 28px circular music-note button (`Alt+M`)
/// - Loaded/Playing: compact live capsule with 5 real-audio GPU spectrum bars, title, and inline Play/Pause
pub fn render_titlebar_music_capsule(
    player: &MusicPlayer,
    deck_open: bool,
    active_cover: Option<&Arc<RenderImage>>,
    on_action: impl Fn(MusicAction, &mut Window, &mut App) + 'static + Clone,
) -> AnyElement {
    let tel = player.telemetry();
    let cur = player.current_track();
    let is_playing = player.playback == PlaybackState::Playing;
    let is_loading = player.playback == PlaybackState::Loading;

    let accent = cur
        .map(|t| track_accent_ink(t.effective_accent()))
        .unwrap_or_else(theme::accent_link);

    // Compact quiet button when nothing is playing/loaded and deck is closed.
    if cur.is_none() && !is_loading {
        let act = on_action.clone();
        return div()
            .id("tb-music-btn")
            .h(theme::s(28.0))
            .w(theme::s(28.0))
            .rounded_full()
            .bg(if deck_open {
                theme::bg_list_active()
            } else {
                theme::bg_surface()
            })
            .border_1()
            .border_color(if deck_open {
                rgba_with_alpha(accent, 0.55)
            } else {
                theme::border_subtle()
            })
            .hover(|s| s.bg(theme::bg_elevated()))
            .active(|s| s.opacity(0.76))
            .tooltip(tooltip::tip("Music Player (YouTube · Spotify · SoundCloud · Radio)", Some("Alt+M")))
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                cx.stop_propagation();
                act(MusicAction::ToggleDeck, w, cx);
            })
            .child(icons::icon(
                icons::MUSIC_NOTE,
                13.0,
                if deck_open {
                    theme::ink_bright()
                } else {
                    theme::ink_secondary()
                },
            ))
            .into_any_element();
    }

    let title = cur
        .map(|t| t.title.clone())
        .unwrap_or_else(|| "Buffering…".into());
    let badge = cur.map(|t| t.source.short_badge()).unwrap_or("…");
    let bands = tel.bands;
    let bar_accent = accent;
    let bar_muted = theme::ink_muted();
    let active_viz = is_playing && player.viz_mode != VizMode::Eco;

    let mini_eq = canvas(
        move |_, _, _| {},
        move |bounds: Bounds<Pixels>, _, window, _| {
            let ox = f32::from(bounds.origin.x);
            let oy = f32::from(bounds.origin.y);
            let bw = f32::from(bounds.size.width);
            let bh = f32::from(bounds.size.height);
            let n = 5usize;
            let gap = 1.6_f32;
            let w = ((bw - gap * (n as f32 - 1.0)) / n as f32).max(1.5);
            let idxs = [0usize, 2, 4, 5, 7];
            for (i, &bi) in idxs.iter().enumerate() {
                let raw = if active_viz {
                    bands[bi].clamp(0.14, 1.0)
                } else if is_playing {
                    0.35 + ((i % 3) as f32) * 0.14
                } else {
                    0.22
                };
                let h = (bh * raw).max(2.5);
                let x = ox + i as f32 * (w + gap);
                let y = oy + (bh - h);
                let col = if is_playing { bar_accent } else { bar_muted };
                window.paint_quad(fill(
                    Bounds::new(point(px(x), px(y)), size(px(w), px(h))),
                    col,
                ));
            }
        },
    )
    .w(theme::s(16.0))
    .h(theme::s(12.0))
    .flex_shrink_0();

    let act_toggle = on_action.clone();
    let act_play = on_action.clone();
    let act_next = on_action;

    div()
        .id("tb-music-capsule")
        .h(theme::s(28.0))
        .max_w(theme::s(226.0))
        .pl(theme::s(9.0))
        .pr(theme::s(4.0))
        .rounded_full()
        .bg(if deck_open {
            theme::bg_elevated()
        } else {
            theme::bg_surface()
        })
        .border_1()
        .border_color(if is_playing || deck_open {
            rgba_with_alpha(accent, 0.44)
        } else {
            theme::border_subtle()
        })
        .hover(|s| s.bg(theme::bg_elevated()))
        .cursor_pointer()
        .flex()
        .items_center()
        .gap(theme::s(6.0))
        .tooltip(tooltip::tip(
            format!("{title} [{badge}] · Click to open Music Deck"),
            Some("Alt+M"),
        ))
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            act_toggle(MusicAction::ToggleDeck, w, cx);
        })
        .when_some(active_cover.cloned(), |el, cover| {
            el.child(
                div()
                    .w(theme::s(18.0))
                    .h(theme::s(18.0))
                    .rounded(theme::s(4.0))
                    .overflow_hidden()
                    .flex_shrink_0()
                    .border_1()
                    .border_color(rgba_with_alpha(accent, 0.45))
                    .child(img(cover).size_full().object_fit(ObjectFit::Cover)),
            )
        })
        .child(mini_eq)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(theme::st(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if is_playing {
                    theme::ink_bright()
                } else {
                    theme::ink_secondary()
                })
                .child(SharedString::from(title)),
        )
        .child(
            div()
                .id("tb-music-playpause")
                .w(theme::s(20.0))
                .h(theme::s(20.0))
                .rounded_full()
                .flex_shrink_0()
                .hover(|s| s.bg(rgba_with_alpha(accent, 0.2)))
                .active(|s| s.opacity(0.72))
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    cx.stop_propagation();
                    act_play(MusicAction::TogglePlayPause, w, cx);
                })
                .child(icons::icon(
                    if is_playing { icons::PAUSE } else { icons::PLAY },
                    10.5,
                    if is_playing { accent } else { theme::ink_primary() },
                )),
        )
        .child(
            div()
                .id("tb-music-next")
                .w(theme::s(20.0))
                .h(theme::s(20.0))
                .rounded_full()
                .flex_shrink_0()
                .hover(|s| s.bg(theme::bg_surface()))
                .active(|s| s.opacity(0.72))
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    cx.stop_propagation();
                    act_next(MusicAction::Next, w, cx);
                })
                .child(icons::icon(icons::SKIP_NEXT, 10.5, theme::ink_secondary())),
        )
        .into_any_element()
}

/// Full Floating Music Deck overlay anchored cleanly top-right beneath the titlebar.
/// Zero disruption to File Tree, Sidebar, Terminal Splits, Access, or Arcade.
pub fn render_music_deck_overlay(
    player: &MusicPlayer,
    search_input: &Entity<TextInput>,
    active_cover: Option<&Arc<RenderImage>>,
    anim_seq: u64,
    reduced_motion: bool,
    on_action: impl Fn(MusicAction, &mut Window, &mut App) + 'static + Clone,
) -> AnyElement {
    let tel = player.telemetry();
    let cur = player.current_track();
    let is_playing = player.playback == PlaybackState::Playing;
    let is_loading = player.playback == PlaybackState::Loading;
    let accent = cur
        .map(|t| track_accent_ink(t.effective_accent()))
        .unwrap_or_else(theme::accent_link);

    let dur_secs = cur.and_then(|t| t.duration_secs).unwrap_or(0);
    let is_live = cur.is_some_and(|t| t.is_live);
    let pos_secs = tel.position_secs.max(0.0);
    let progress = if !is_live && dur_secs > 0 {
        (pos_secs / dur_secs as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let viz_canvas = render_visualizer_canvas(
        tel,
        player.viz_mode,
        is_playing,
        accent,
        cur.map(|t| t.waveform.clone()).unwrap_or_default(),
        progress,
        is_live,
        on_action.clone(),
    );

    let vol_bar = render_volume_slider(
        player.meter.raw_volume(),
        player.meter.is_muted(),
        accent,
        on_action.clone(),
    );

    let act_close = on_action.clone();
    let act_viz = on_action.clone();
    let act_duck = on_action.clone();
    let act_shuffle = on_action.clone();
    let act_prev = on_action.clone();
    let act_play = on_action.clone();
    let act_next = on_action.clone();
    let act_repeat = on_action.clone();
    let act_submit_btn = on_action.clone();
    let act_clear = on_action.clone();
    let act_presets = on_action.clone();
    let act_cookies = on_action.clone();
    let input_for_go = search_input.clone();

    let title_str = cur
        .map(|t| t.title.clone())
        .unwrap_or_else(|| "SRV Audio Deck".into());
    let sub_str = if let Some(msg) = &player.status_msg {
        msg.clone()
    } else if let Some(t) = cur {
        t.display_subtitle()
    } else {
        "Paste YouTube · Spotify · SoundCloud · Radio · Local path".into()
    };
    let source_badge = cur.map(|t| t.source.short_badge()).unwrap_or("RUST");

    let time_left = if is_live {
        "LIVE".to_string()
    } else {
        format_timecode(pos_secs as u32)
    };
    let time_right = if is_live {
        "∞".to_string()
    } else if dur_secs > 0 {
        format_timecode(dur_secs)
    } else {
        "--:--".to_string()
    };

    let card = div()
        .id("music-deck-card")
        .absolute()
        .top(theme::s(46.0))
        .right(theme::s(14.0))
        .w(theme::s(392.0))
        .max_h(theme::s(590.0))
        .rounded(theme::s(14.0))
        .bg(theme::bg_surface())
        .border_1()
        .border_color(theme::border_strong())
        .shadow(ui::elevation_island())
        .overflow_hidden()
        .flex()
        .flex_col()
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        // Signature 2px track-accent optical catchlight at very top (never washes dark chrome)
        .child(
            div()
                .w_full()
                .h(px(2.5))
                .bg(rgba_with_alpha(accent, if is_playing { 0.92 } else { 0.45 })),
        )
        // Header: Track identity + Viz/Duck chips + Close
        .child(
            div()
                .w_full()
                .px(theme::s(14.0))
                .pt(theme::s(11.0))
                .pb(theme::s(9.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(theme::s(8.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(theme::s(9.0))
                        .child(
                            div()
                                .w(theme::s(36.0))
                                .h(theme::s(36.0))
                                .rounded(theme::s(8.0))
                                .overflow_hidden()
                                .flex_shrink_0()
                                .bg(rgba_with_alpha(accent, 0.16))
                                .border_1()
                                .border_color(rgba_with_alpha(accent, 0.46))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(if let Some(cover) = active_cover {
                                    img(cover.clone())
                                        .size_full()
                                        .object_fit(ObjectFit::Cover)
                                        .into_any_element()
                                } else {
                                    icons::icon(
                                        if is_live { icons::RADIO } else { icons::MUSIC_NOTE },
                                        15.0,
                                        accent,
                                    )
                                    .into_any_element()
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .gap(theme::s(6.0))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(theme::st(13.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(theme::ink_bright())
                                                .child(SharedString::from(title_str)),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .px(theme::s(5.0))
                                                .py(theme::s(1.0))
                                                .rounded(theme::s(4.0))
                                                .bg(rgba_with_alpha(accent, 0.16))
                                                .font_family(theme::mono_font_family())
                                                .text_size(theme::st(9.5))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(accent)
                                                .child(source_badge),
                                        ),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(theme::st(11.0))
                                        .text_color(if player.playback == PlaybackState::Error {
                                            theme::danger()
                                        } else {
                                            theme::ink_muted()
                                        })
                                        .child(SharedString::from(sub_str)),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(theme::s(4.0))
                        .child(
                            div()
                                .id("md-viz-mode")
                                .h(theme::s(22.0))
                                .px(theme::s(7.0))
                                .rounded(theme::s(6.0))
                                .bg(theme::bg_elevated())
                                .border_1()
                                .border_color(theme::border_subtle())
                                .hover(|s| s.border_color(theme::border_strong()))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .tooltip(tooltip::tip("Cycle visualizer: Spectrum / Wave / Eco (0% GPU)", None))
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(10.0))
                                .text_color(theme::ink_secondary())
                                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                    cx.stop_propagation();
                                    act_viz(MusicAction::CycleVizMode, w, cx);
                                })
                                .child(player.viz_mode.label()),
                        )
                        .child(
                            div()
                                .id("md-duck-toggle")
                                .h(theme::s(22.0))
                                .px(theme::s(7.0))
                                .rounded(theme::s(6.0))
                                .bg(if tel.ducking {
                                    rgba_with_alpha(theme::waiting(), 0.22)
                                } else if player.auto_duck {
                                    rgba_with_alpha(theme::ready(), 0.14)
                                } else {
                                    theme::bg_elevated()
                                })
                                .border_1()
                                .border_color(if tel.ducking {
                                    theme::waiting()
                                } else if player.auto_duck {
                                    rgba_with_alpha(theme::ready(), 0.38)
                                } else {
                                    theme::border_subtle()
                                })
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .tooltip(tooltip::tip(
                                    "Auto-Duck: smoothly lower music -12 dB when OpenPeon agent voice speaks",
                                    None,
                                ))
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(10.0))
                                .text_color(if tel.ducking {
                                    theme::waiting()
                                } else if player.auto_duck {
                                    theme::ready()
                                } else {
                                    theme::ink_muted()
                                })
                                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                    cx.stop_propagation();
                                    act_duck(MusicAction::ToggleAutoDuck, w, cx);
                                })
                                .child(if tel.ducking { "DUCKING" } else { "Duck" }),
                        )
                        .child(
                            div()
                                .id("md-close-btn")
                                .w(theme::s(22.0))
                                .h(theme::s(22.0))
                                .rounded(theme::s(6.0))
                                .hover(|s| s.bg(theme::bg_elevated()))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                    cx.stop_propagation();
                                    act_close(MusicAction::CloseDeck, w, cx);
                                })
                                .child(icons::icon(icons::CLOSE, 12.0, theme::ink_muted())),
                        ),
                ),
        )
        // GPU Visualizer & Interactive Waveform Scrubber stage
        .child(
            div()
                .mx(theme::s(12.0))
                .p(theme::s(10.0))
                .rounded(theme::s(10.0))
                .bg(theme::bg_canvas())
                .border_1()
                .border_color(theme::border_subtle())
                .flex()
                .flex_col()
                .gap(theme::s(6.0))
                .child(viz_canvas)
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .font_family(theme::mono_font_family())
                        .text_size(theme::st(10.0))
                        .text_color(theme::ink_muted())
                        .child(SharedString::from(time_left))
                        .child(SharedString::from(if is_loading {
                            "Buffering stream…"
                        } else if is_playing {
                            "Pure Rust · Symphonia PCM"
                        } else {
                            "0.0% idle CPU"
                        }))
                        .child(SharedString::from(time_right)),
                ),
        )
        // Transport + Volume row
        .child(
            div()
                .w_full()
                .px(theme::s(14.0))
                .py(theme::s(10.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(theme::s(8.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::s(4.0))
                        .child(transport_icon_btn(
                            "md-shuffle",
                            icons::SHUFFLE,
                            13.0,
                            player.shuffle,
                            accent,
                            "Shuffle queue",
                            move |w, cx| act_shuffle(MusicAction::ToggleShuffle, w, cx),
                        ))
                        .child(transport_icon_btn(
                            "md-prev",
                            icons::SKIP_PREV,
                            13.5,
                            false,
                            accent,
                            "Previous track",
                            move |w, cx| act_prev(MusicAction::Prev, w, cx),
                        ))
                        .child(
                            div()
                                .id("md-play-main")
                                .w(theme::s(34.0))
                                .h(theme::s(34.0))
                                .rounded_full()
                                .bg(accent)
                                .hover(|s| s.opacity(0.9))
                                .active(|s| s.opacity(0.78))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .tooltip(tooltip::tip(
                                    if is_playing { "Pause" } else { "Play" },
                                    None,
                                ))
                                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                    cx.stop_propagation();
                                    act_play(MusicAction::TogglePlayPause, w, cx);
                                })
                                .child(icons::icon(
                                    if is_playing { icons::PAUSE } else { icons::PLAY },
                                    14.0,
                                    rgb(0x0B0C10),
                                )),
                        )
                        .child(transport_icon_btn(
                            "md-next",
                            icons::SKIP_NEXT,
                            13.5,
                            false,
                            accent,
                            "Next track",
                            move |w, cx| act_next(MusicAction::Next, w, cx),
                        ))
                        .child(transport_icon_btn(
                            "md-repeat",
                            icons::REPEAT,
                            13.0,
                            player.repeat != RepeatMode::Off,
                            accent,
                            match player.repeat {
                                RepeatMode::Off => "Repeat: Off",
                                RepeatMode::Queue => "Repeat: Queue",
                                RepeatMode::One => "Repeat: Current track",
                            },
                            move |w, cx| act_repeat(MusicAction::CycleRepeat, w, cx),
                        )),
                )
                .child(vol_bar),
        )
        // Universal Paste / Search bar (TextInput renders its own single focus ring — zero double border)
        .child(
            div()
                .w_full()
                .px(theme::s(12.0))
                .pb(theme::s(8.0))
                .flex()
                .items_center()
                .gap(theme::s(6.0))
                .child(div().flex_1().min_w_0().child(search_input.clone()))
                .child(
                    div()
                        .id("md-search-go")
                        .h(theme::s(30.0))
                        .px(theme::s(10.0))
                        .rounded(theme::s(8.0))
                        .bg(theme::bg_elevated())
                        .border_1()
                        .border_color(theme::border_strong())
                        .hover(|s| s.border_color(accent))
                        .active(|s| s.opacity(0.78))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .text_size(theme::st(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::ink_bright())
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            cx.stop_propagation();
                            let val = input_for_go.read(cx).value.clone();
                            act_submit_btn(MusicAction::SubmitQuery(val), w, cx);
                        })
                        .child(if player.search_loading { "…" } else { "Go" }),
                ),
        )
        // Search error banner (if any)
        .when_some(player.search_error.clone(), |el, err| {
            el.child(
                div()
                    .mx(theme::s(12.0))
                    .mb(theme::s(6.0))
                    .px(theme::s(9.0))
                    .py(theme::s(5.0))
                    .rounded(theme::s(6.0))
                    .bg(theme::danger_tint())
                    .text_size(theme::st(11.0))
                    .text_color(theme::danger())
                    .child(SharedString::from(err)),
            )
        })
        // Search results (when user typed a text query)
        .when(!player.search_results.is_empty(), |el| {
            let results = player.search_results.clone();
            let act_r = on_action.clone();
            el.child(
                div()
                    .w_full()
                    .px(theme::s(12.0))
                    .pb(theme::s(8.0))
                    .flex()
                    .flex_col()
                    .gap(theme::s(3.0))
                    .child(
                        div()
                            .px(theme::s(4.0))
                            .font_family(theme::mono_font_family())
                            .text_size(theme::st(9.5))
                            .text_color(theme::ink_muted())
                            .child("SEARCH RESULTS · CLICK TO PLAY"),
                    )
                    .children(results.into_iter().enumerate().map(move |(ri, tr)| {
                        let t_play = tr.clone();
                        let t_q = tr.clone();
                        let a1 = act_r.clone();
                        let a2 = act_r.clone();
                        let dur = tr
                            .duration_secs
                            .map(format_timecode)
                            .unwrap_or_else(|| "LIVE".into());
                        div()
                            .id(SharedString::from(format!("md-sr-{ri}")))
                            .w_full()
                            .px(theme::s(8.0))
                            .py(theme::s(5.0))
                            .rounded(theme::s(7.0))
                            .bg(theme::bg_canvas())
                            .hover(|s| s.bg(theme::bg_elevated()))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(theme::s(7.0))
                            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                cx.stop_propagation();
                                a1(MusicAction::PlaySearchResult(t_play.clone()), w, cx);
                            })
                            .child(icons::icon(icons::PLAY, 10.5, accent))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(theme::st(11.5))
                                            .text_color(theme::ink_primary())
                                            .child(SharedString::from(tr.title)),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(theme::st(10.0))
                                            .text_color(theme::ink_muted())
                                            .child(SharedString::from(format!(
                                                "{} · {dur}",
                                                tr.artist
                                            ))),
                                    ),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("md-sr-add-{ri}")))
                                    .px(theme::s(6.0))
                                    .py(theme::s(2.0))
                                    .rounded(theme::s(5.0))
                                    .bg(theme::bg_elevated())
                                    .hover(|s| s.bg(theme::bg_list_active()))
                                    .text_size(theme::st(10.5))
                                    .text_color(theme::ink_secondary())
                                    .tooltip(tooltip::tip("Add to queue", None))
                                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                        cx.stop_propagation();
                                        a2(MusicAction::QueueSearchResult(t_q.clone()), w, cx);
                                    })
                                    .child("+"),
                            )
                    })),
            )
        })
        // Queue header + scrollable Up Next list
        .child(
            div()
                .w_full()
                .px(theme::s(14.0))
                .py(theme::s(6.0))
                .border_t_1()
                .border_color(theme::border_subtle())
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .font_family(theme::mono_font_family())
                        .text_size(theme::st(10.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme::ink_muted())
                        .child(SharedString::from(format!(
                            "QUEUE ({})",
                            player.queue.len()
                        ))),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::s(8.0))
                        .child(
                            div()
                                .id("md-cookies-cycle")
                                .px(theme::s(6.0))
                                .py(theme::s(1.5))
                                .rounded(theme::s(5.0))
                                .bg(theme::bg_elevated())
                                .border_1()
                                .border_color(theme::border_subtle())
                                .hover(|s| s.border_color(theme::border_strong()))
                                .cursor_pointer()
                                .tooltip(tooltip::tip(
                                    "YouTube browser-cookies mode (--cookies-from-browser fallback on bot/sign-in checks)",
                                    None,
                                ))
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(9.5))
                                .text_color(theme::ink_secondary())
                                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                    cx.stop_propagation();
                                    act_cookies(MusicAction::CycleCookiesBrowser, w, cx);
                                })
                                .child(SharedString::from(format!(
                                    "YT: {}",
                                    player.cookies_browser.label()
                                ))),
                        )
                        .child(
                            div()
                                .id("md-restore-radio")
                                .cursor_pointer()
                                .text_size(theme::st(10.5))
                                .text_color(theme::ink_secondary())
                                .hover(|s| s.text_color(theme::ink_bright()))
                                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                    cx.stop_propagation();
                                    act_presets(MusicAction::RestoreRadioPresets, w, cx);
                                })
                                .child("+ Radio"),
                        )
                        .when(!player.queue.is_empty(), |el| {
                            el.child(
                                div()
                                    .id("md-clear-q")
                                    .cursor_pointer()
                                    .text_size(theme::st(10.5))
                                    .text_color(theme::ink_muted())
                                    .hover(|s| s.text_color(theme::danger()))
                                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                        cx.stop_propagation();
                                        act_clear(MusicAction::ClearQueue, w, cx);
                                    })
                                    .child("Clear"),
                            )
                        }),
                ),
        )
        .child(
            div()
                .id("md-queue-scroll")
                .flex_1()
                .min_h(theme::s(90.0))
                .max_h(theme::s(210.0))
                .overflow_y_scroll()
                .px(theme::s(8.0))
                .pb(theme::s(10.0))
                .flex()
                .flex_col()
                .gap(theme::s(2.0))
                .children(player.queue.iter().enumerate().map(|(qi, tr)| {
                    let active = player.current_index == Some(qi);
                    let tr_accent = track_accent_ink(tr.effective_accent());
                    let a_play = on_action.clone();
                    let a_rem = on_action.clone();
                    let right_meta = if tr.is_live {
                        "LIVE".to_string()
                    } else {
                        tr.duration_secs
                            .map(format_timecode)
                            .unwrap_or_else(|| tr.source.short_badge().to_string())
                    };
                    div()
                        .id(SharedString::from(format!("md-q-{qi}")))
                        .w_full()
                        .px(theme::s(8.0))
                        .py(theme::s(6.0))
                        .rounded(theme::s(7.0))
                        .bg(if active {
                            rgba_with_alpha(tr_accent, 0.14)
                        } else {
                            gpui::rgba(0x00000000)
                        })
                        .border_1()
                        .border_color(if active {
                            rgba_with_alpha(tr_accent, 0.36)
                        } else {
                            gpui::rgba(0x00000000)
                        })
                        .hover(|s| s.bg(theme::bg_elevated()))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(theme::s(8.0))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            cx.stop_propagation();
                            a_play(MusicAction::PlayQueueIndex(qi), w, cx);
                        })
                        .child(
                            div()
                                .w(theme::s(20.0))
                                .h(theme::s(20.0))
                                .rounded(theme::s(5.0))
                                .flex_shrink_0()
                                .bg(rgba_with_alpha(tr_accent, 0.16))
                                .flex()
                                .items_center()
                                .justify_center()
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(8.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(tr_accent)
                                .child(tr.source.short_badge()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(theme::st(11.5))
                                        .font_weight(if active {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(if active {
                                            theme::ink_bright()
                                        } else {
                                            theme::ink_primary()
                                        })
                                        .child(SharedString::from(tr.title.clone())),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(theme::st(10.0))
                                        .text_color(theme::ink_muted())
                                        .child(SharedString::from(tr.artist.clone())),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(10.0))
                                .text_color(if active { tr_accent } else { theme::ink_muted() })
                                .child(SharedString::from(right_meta)),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("md-q-rm-{qi}")))
                                .w(theme::s(18.0))
                                .h(theme::s(18.0))
                                .rounded(theme::s(4.0))
                                .flex_shrink_0()
                                .hover(|s| s.bg(theme::danger_tint()))
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                    cx.stop_propagation();
                                    a_rem(MusicAction::RemoveQueueIndex(qi), w, cx);
                                })
                                .child(icons::icon(icons::CLOSE, 10.0, theme::ink_muted())),
                        )
                })),
        );

    let card_el = if reduced_motion {
        card.into_any_element()
    } else {
        card.with_animation(
            SharedString::from(format!("music-deck-enter-{anim_seq}")),
            Animation::new(Duration::from_millis(165)).with_easing(theme::ease_apple_spring),
            |el, d| {
                let shift = (1.0 - d) * 8.0;
                el.opacity(0.2 + 0.8 * d).mt(px(theme::sf(-shift)))
            },
        )
        .into_any_element()
    };

    let act_bg = on_action;
    div()
        .id("music-deck-backdrop")
        .absolute()
        .inset_0()
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            act_bg(MusicAction::CloseDeck, w, cx);
        })
        .child(card_el)
        .into_any_element()
}

fn transport_icon_btn(
    id: &'static str,
    icon_path: &'static str,
    icon_sz: f32,
    active: bool,
    accent: Rgba,
    tip: &'static str,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .w(theme::s(28.0))
        .h(theme::s(28.0))
        .rounded_full()
        .bg(if active {
            rgba_with_alpha(accent, 0.16)
        } else {
            gpui::rgba(0x00000000)
        })
        .hover(|s| s.bg(theme::bg_elevated()))
        .active(|s| s.opacity(0.75))
        .cursor_pointer()
        .tooltip(tooltip::tip(tip, None))
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
        })
        .child(icons::icon(
            icon_path,
            icon_sz,
            if active { accent } else { theme::ink_secondary() },
        ))
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_visualizer_canvas(
    tel: LiveAudioTelemetry,
    viz_mode: VizMode,
    is_playing: bool,
    accent: Rgba,
    waveform: Vec<u8>,
    progress: f32,
    is_live: bool,
    on_action: impl Fn(MusicAction, &mut Window, &mut App) + 'static + Clone,
) -> AnyElement {
    let bounds_cell: Rc<Cell<Bounds<Pixels>>> = Rc::new(Cell::new(Bounds::default()));
    let bounds_click = bounds_cell.clone();

    let bar_dim = rgba_with_alpha(theme::ink_muted(), 0.28);
    let bar_hi = accent;
    let bar_glow = rgba_with_alpha(accent, 0.32);

    let viz = canvas(
        move |bounds, _, _| {
            bounds_cell.set(bounds);
        },
        move |bounds: Bounds<Pixels>, _, window, _| {
            let ox = f32::from(bounds.origin.x);
            let oy = f32::from(bounds.origin.y);
            let bw = f32::from(bounds.size.width).max(1.0);
            let bh = f32::from(bounds.size.height).max(1.0);

            match viz_mode {
                VizMode::Spectrum => {
                    // 16 interpolated logarithmic bars from real 8-band Goertzel audio telemetry
                    // overlaid cleanly above a crisp 4px progress scrubber line.
                    let scrub_h = 4.0_f32;
                    let spec_h = (bh - scrub_h - 6.0).max(12.0);
                    let n = 16usize;
                    let gap = 3.0_f32;
                    let w = ((bw - gap * (n as f32 - 1.0)) / n as f32).max(2.0);
                    for i in 0..n {
                        let fpos = (i as f32 / (n - 1) as f32) * 7.0;
                        let lo = (fpos.floor() as usize).min(7);
                        let hi = (lo + 1).min(7);
                        let frac = fpos - lo as f32;
                        let band_val = tel.bands[lo] * (1.0 - frac) + tel.bands[hi] * frac;
                        let norm = if is_playing {
                            band_val.clamp(0.08, 1.0)
                        } else {
                            0.10 + ((i % 4) as f32) * 0.03
                        };
                        let h = (spec_h * norm).max(3.0);
                        let x = ox + i as f32 * (w + gap);
                        let y = oy + (spec_h - h);
                        let filled = is_live || (i as f32 / n as f32) <= progress;
                        let col = if is_playing {
                            if filled {
                                bar_hi
                            } else {
                                rgba_with_alpha(bar_hi, 0.42)
                            }
                        } else {
                            bar_dim
                        };
                        // Soft bass glow behind active bar
                        if is_playing && norm > 0.35 {
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(px(x - 0.5), px((y - 2.0).max(oy))),
                                    size(px(w + 1.0), px(h + 2.0)),
                                ),
                                bar_glow,
                            ));
                        }
                        window.paint_quad(fill(
                            Bounds::new(point(px(x), px(y)), size(px(w), px(h))),
                            col,
                        ));
                    }

                    // Bottom seek bar
                    let sy = oy + bh - scrub_h;
                    window.paint_quad(fill(
                        Bounds::new(point(px(ox), px(sy)), size(px(bw), px(scrub_h))),
                        bar_dim,
                    ));
                    let fill_w = if is_live { bw } else { bw * progress };
                    if fill_w > 0.5 {
                        window.paint_quad(fill(
                            Bounds::new(point(px(ox), px(sy)), size(px(fill_w), px(scrub_h))),
                            bar_hi,
                        ));
                    }
                }
                VizMode::Wave => {
                    // 48-bar symmetric waveform (real extracted waveform if cached, or live RMS/bands).
                    let n = 48usize;
                    let gap = 2.0_f32;
                    let w = ((bw - gap * (n as f32 - 1.0)) / n as f32).max(1.5);
                    let mid_y = oy + bh * 0.5;
                    for i in 0..n {
                        let base_amp = if !waveform.is_empty() {
                            let wi = (i * waveform.len() / n).min(waveform.len() - 1);
                            (waveform[wi] as f32 / 255.0).clamp(0.12, 1.0)
                        } else {
                            let bi = (i * 8 / n).min(7);
                            if is_playing {
                                (tel.bands[bi] * 0.8 + tel.rms * 0.25).clamp(0.12, 1.0)
                            } else {
                                0.16 + (((i * 7) % 5) as f32) * 0.06
                            }
                        };
                        let live_boost = if is_playing {
                            0.82 + tel.bass * 0.28
                        } else {
                            0.72
                        };
                        let half_h = (bh * 0.46 * base_amp * live_boost).max(2.0);
                        let x = ox + i as f32 * (w + gap);
                        let played = is_live || (i as f32 / n as f32) <= progress;
                        let col = if played { bar_hi } else { bar_dim };
                        window.paint_quad(fill(
                            Bounds::new(
                                point(px(x), px(mid_y - half_h)),
                                size(px(w), px(half_h * 2.0)),
                            ),
                            col,
                        ));
                    }
                }
                VizMode::Eco => {
                    // Ultra-low-power minimal progress bar (0 animations, potato-PC friendly).
                    let bar_h = 6.0_f32;
                    let y = oy + (bh - bar_h) * 0.5;
                    window.paint_quad(fill(
                        Bounds::new(point(px(ox), px(y)), size(px(bw), px(bar_h))),
                        bar_dim,
                    ));
                    let fill_w = if is_live { bw } else { bw * progress };
                    if fill_w > 0.5 {
                        window.paint_quad(fill(
                            Bounds::new(point(px(ox), px(y)), size(px(fill_w), px(bar_h))),
                            bar_hi,
                        ));
                    }
                }
            }
        },
    )
    .w_full()
    .h(theme::s(match viz_mode {
        VizMode::Eco => 24.0,
        _ => 54.0,
    }));

    div()
        .id("md-seek-track")
        .w_full()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |ev, w, cx| {
            cx.stop_propagation();
            if is_live {
                return;
            }
            let b = bounds_click.get();
            let bw = f32::from(b.size.width);
            if bw > 1.0 {
                let frac = ((f32::from(ev.position.x) - f32::from(b.origin.x)) / bw).clamp(0.0, 1.0);
                on_action(MusicAction::SeekFraction(frac), w, cx);
            }
        })
        .child(viz)
        .into_any_element()
}

fn render_volume_slider(
    raw_vol: f32,
    muted: bool,
    accent: Rgba,
    on_action: impl Fn(MusicAction, &mut Window, &mut App) + 'static + Clone,
) -> AnyElement {
    let bounds_cell: Rc<Cell<Bounds<Pixels>>> = Rc::new(Cell::new(Bounds::default()));
    let bounds_click = bounds_cell.clone();
    let shown_vol = if muted { 0.0 } else { raw_vol.clamp(0.0, 1.0) };
    let track_bg = rgba_with_alpha(theme::ink_muted(), 0.28);

    let act_mute = on_action.clone();
    let act_vol = on_action;

    div()
        .flex()
        .items_center()
        .gap(theme::s(6.0))
        .child(
            div()
                .id("md-mute-btn")
                .w(theme::s(24.0))
                .h(theme::s(24.0))
                .rounded(theme::s(6.0))
                .hover(|s| s.bg(theme::bg_elevated()))
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .tooltip(tooltip::tip(if muted { "Unmute" } else { "Mute" }, None))
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    cx.stop_propagation();
                    act_mute(MusicAction::ToggleMute, w, cx);
                })
                .child(icons::icon(
                    if muted || shown_vol < 0.01 {
                        icons::VOLUME_MUTE
                    } else {
                        icons::VOLUME
                    },
                    13.0,
                    theme::ink_secondary(),
                )),
        )
        .child(
            div()
                .id("md-vol-slider")
                .w(theme::s(74.0))
                .h(theme::s(20.0))
                .cursor_pointer()
                .flex()
                .items_center()
                .on_mouse_down(MouseButton::Left, move |ev, w, cx| {
                    cx.stop_propagation();
                    let b = bounds_click.get();
                    let bw = f32::from(b.size.width);
                    if bw > 1.0 {
                        let frac = ((f32::from(ev.position.x) - f32::from(b.origin.x)) / bw)
                            .clamp(0.0, 1.0);
                        act_vol(MusicAction::SetVolume(frac), w, cx);
                    }
                })
                .child(
                    canvas(
                        move |b, _, _| bounds_cell.set(b),
                        move |b: Bounds<Pixels>, _, window, _| {
                            let ox = f32::from(b.origin.x);
                            let oy = f32::from(b.origin.y);
                            let bw = f32::from(b.size.width);
                            let bh = f32::from(b.size.height);
                            let h = 4.0_f32;
                            let y = oy + (bh - h) * 0.5;
                            window.paint_quad(fill(
                                Bounds::new(point(px(ox), px(y)), size(px(bw), px(h))),
                                track_bg,
                            ));
                            let fw = bw * shown_vol;
                            if fw > 0.5 {
                                window.paint_quad(fill(
                                    Bounds::new(point(px(ox), px(y)), size(px(fw), px(h))),
                                    accent,
                                ));
                            }
                        },
                    )
                    .w_full()
                    .h_full(),
                ),
        )
        .child(
            div()
                .w(theme::s(28.0))
                .font_family(theme::mono_font_family())
                .text_size(theme::st(10.0))
                .text_color(theme::ink_muted())
                .child(SharedString::from(format!(
                    "{}%",
                    (shown_vol * 100.0).round() as u32
                ))),
        )
        .into_any_element()
}
