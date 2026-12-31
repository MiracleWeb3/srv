//! Hardware-accelerated GPUI Audio Capsule & Split/Compact Hi-Fi Music Deck for SRV Desktop.
//! - Two-column Split Hi-Fi Studio Deck (724×476) + 1-click Compact Popover (424px, auto on narrow windows)
//! - Clean 4-tab browser (`YT Music` · `Queue` · `♥ Liked` · `Radio`) with dedicated scroll — zero bottom clipping
//! - Live YouTube Music Songs-only search + real 38×38 square album covers + ∞ Autoplay Radio + Preload Next
//! - Single-batch GPUI `canvas` 16-bar spectrum overlay + integrated 28-bar clickable waveform scrubber
//! - Works first-class in both Dark (`Anodized Obsidian`) and Daylight (`Swiss Ceramic`) themes

use gpui::{
    canvas, div, fill, img, point, prelude::*, px, rgb, rgba, size, Animation, AnimationExt,
    AnyElement, App, Bounds, Entity, FontWeight, MouseButton, ObjectFit, Pixels, RenderImage, Rgba,
    SharedString, Window,
};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use crate::icons;
use crate::music::engine::MusicPlayer;
use crate::music::resolver::classify_input_badge_for_provider;
use crate::music::{
    builtin_radio_presets, format_timecode, DeckLayout, DeckTab, LiveAudioTelemetry, PlaybackState,
    SearchProvider, Track, VizMode,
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
    ToggleAutoplay,
    RefreshAutoplay,
    ToggleLikeCurrent,
    ToggleLikeTrack(Track),
    SetDeckTab(DeckTab),
    SetSearchProvider(SearchProvider),
    ToggleDeckLayout,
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

fn play_button_icon_fg(btn_bg: Rgba) -> Rgba {
    let lum = 0.2126 * btn_bg.r + 0.7152 * btn_bg.g + 0.0722 * btn_bg.b;
    if lum > 0.38 {
        rgb(0x0B0C10)
    } else {
        rgb(0xFFFFFF)
    }
}

/// Compact Titlebar Audio Capsule (sits gracefully alongside Notify/Search pills without stealing layout).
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
            .tooltip(tooltip::tip(
                "Music Player (YouTube Music · Spotify · SoundCloud · Radio)",
                Some("Ctrl+Shift+J"),
            ))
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
    let active_viz = is_playing && player.viz_mode != VizMode::Eco;
    let has_cover = active_cover.is_some();

    let mini_eq = is_playing.then(|| {
        canvas(
            move |_, _, _| {},
            move |bounds: Bounds<Pixels>, _, window, _| {
                let ox = f32::from(bounds.origin.x);
                let oy = f32::from(bounds.origin.y);
                let bw = f32::from(bounds.size.width);
                let bh = f32::from(bounds.size.height);
                for (rx, ry, w, h) in mini_eq_bar_rects(bw, bh, bands, active_viz) {
                    let mut quad = fill(
                        Bounds::new(point(px(ox + rx), px(oy + ry)), size(px(w), px(h))),
                        bar_accent,
                    );
                    quad.corner_radii = gpui::Corners::all(px(w * 0.5));
                    window.paint_quad(quad);
                }
            },
        )
        .w(theme::s(12.0))
        .h(theme::s(12.0))
        .flex_shrink_0()
    });

    let act_toggle = on_action.clone();
    let act_play = on_action.clone();
    let act_next = on_action;

    div()
        .id("tb-music-capsule")
        .h(theme::s(28.0))
        .max_w(theme::s(226.0))
        .pl(theme::s(if has_cover { 5.0 } else { 9.0 }))
        .pr(theme::s(4.0))
        .rounded_full()
        .bg(if deck_open {
            theme::bg_elevated()
        } else {
            theme::bg_surface()
        })
        .border_1()
        .border_color(if is_playing || deck_open {
            rgba_with_alpha(accent, 0.48)
        } else {
            theme::border_subtle()
        })
        .hover(|s| s.bg(theme::bg_elevated()))
        .cursor_pointer()
        .flex()
        .items_center()
        .gap(theme::s(6.0))
        .tooltip(tooltip::tip(
            format!("{title} [{badge}] · Click to toggle Music Deck"),
            Some("Ctrl+Shift+J"),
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
                    .rounded(theme::s(4.5))
                    .overflow_hidden()
                    .flex_shrink_0()
                    .border_1()
                    .border_color(rgba_with_alpha(accent, 0.45))
                    .child(img(cover).size_full().object_fit(ObjectFit::Cover)),
            )
        })
        .when_some(mini_eq, |el, eq| el.child(eq))
        .when(!is_playing && !has_cover, |el| {
            el.child(icons::icon(
                icons::MUSIC_NOTE,
                12.0,
                if is_loading {
                    accent
                } else {
                    theme::ink_muted()
                },
            ))
        })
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
/// Renders as a 2-column Split Hi-Fi Studio Deck (`724×476`) or 1-click Compact Popover (`424px`).
#[allow(clippy::too_many_arguments)]
pub fn render_music_deck_overlay(
    player: &MusicPlayer,
    search_input: &Entity<TextInput>,
    query_text: &str,
    active_cover: Option<&Arc<RenderImage>>,
    thumb_cache: &HashMap<String, Arc<RenderImage>>,
    viewport_size: (f32, f32),
    anim_seq: u64,
    reduced_motion: bool,
    on_action: impl Fn(MusicAction, &mut Window, &mut App) + 'static + Clone,
) -> AnyElement {
    let (vw, vh) = viewport_size;
    let use_split = player.deck_layout == DeckLayout::Split && vw >= 820.0;

    let tel = player.telemetry();
    let cur = player.current_track();
    let is_playing = player.playback == PlaybackState::Playing;
    let is_loading = player.playback == PlaybackState::Loading;
    let accent = cur
        .map(|t| track_accent_ink(t.effective_accent()))
        .unwrap_or_else(theme::accent_link);
    let is_cur_liked = cur.is_some_and(|t| player.is_liked(&t.id));

    let dur_secs = cur.and_then(|t| t.duration_secs).unwrap_or(0);
    let is_live = cur.is_some_and(|t| t.is_live);
    let pos_secs = tel.position_secs.max(0.0);
    let progress = if !is_live && dur_secs > 0 {
        (pos_secs / dur_secs as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let title_str = cur
        .map(|t| t.title.clone())
        .unwrap_or_else(|| "SRV Studio Deck".into());
    let is_error = player.playback == PlaybackState::Error;
    let sub_str = if is_error {
        player
            .status_msg
            .clone()
            .unwrap_or_else(|| "Playback failed".into())
    } else if let Some(t) = cur {
        t.artist.clone()
    } else {
        "Search SoundCloud, YT Music, Deezer, Audius or paste URL".into()
    };
    let loading_label = player
        .status_msg
        .clone()
        .unwrap_or_else(|| "Buffering…".into());
    let source_badge = cur.map(|t| t.source.short_badge()).unwrap_or("ALL");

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

    let scrubber = render_integrated_waveform_scrubber(
        tel,
        is_playing,
        accent,
        cur.map(|t| t.waveform.clone()).unwrap_or_default(),
        progress,
        is_live,
        if use_split { 64 } else { 64 },
        on_action.clone(),
    );
    let vol_bar = render_volume_slider(
        player.meter.raw_volume(),
        player.meter.is_muted(),
        accent,
        if use_split { 126.0 } else { 72.0 },
        on_action.clone(),
    );

    let transport = render_transport_row(player, is_playing, accent, use_split, on_action.clone());
    let right_browser = render_browser_panel(
        player,
        search_input,
        query_text,
        accent,
        tel.ducking,
        use_split,
        thumb_cache,
        on_action.clone(),
    );

    let card = if use_split {
        let deck_h = (vh - 86.0).clamp(420.0, 478.0);
        let deck_w = (vw - 36.0).clamp(640.0, 724.0);
        let act_like = on_action.clone();
        let left_bg = if theme::is_light_theme() {
            theme::bg_elevated()
        } else {
            theme::bg_canvas()
        };

        // Left column: Clean square cover + live spectrum overlay + waveform scrubber + transport + volume
        let big_cover_stage = render_split_cover_stage(
            active_cover,
            tel,
            player.viz_mode,
            is_playing,
            is_live,
            is_cur_liked,
            accent,
            move |w, cx| act_like(MusicAction::ToggleLikeCurrent, w, cx),
        );

        let left_col = div()
            .w(theme::s(276.0))
            .h_full()
            .flex_shrink_0()
            .bg(left_bg)
            .border_r_1()
            .border_color(theme::border_subtle())
            .p(theme::s(15.0))
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(theme::s(10.0))
                    .child(big_cover_stage)
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(theme::s(2.0))
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(theme::st(14.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::ink_bright())
                                    .child(SharedString::from(title_str)),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(theme::s(6.0))
                                    .child(
                                        div()
                                            .id("md-track-sub")
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(theme::st(11.5))
                                            .text_color(if player.playback == PlaybackState::Error {
                                                theme::danger()
                                            } else {
                                                theme::ink_secondary()
                                            })
                                            .when(player.playback == PlaybackState::Error, |el| {
                                                el.tooltip(tooltip::tip(sub_str.clone(), None))
                                            })
                                            .child(SharedString::from(sub_str)),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .px(theme::s(5.0))
                                            .py(theme::s(1.0))
                                            .rounded(theme::s(4.0))
                                            .bg(rgba_with_alpha(accent, 0.16))
                                            .font_family(theme::mono_font_family())
                                            .text_size(theme::st(9.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(accent)
                                            .child(source_badge),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(theme::s(3.0))
                            .child(scrubber)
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
                                    .when(is_loading, |el| {
                                        el.child(
                                            div()
                                                .max_w(theme::s(160.0))
                                                .truncate()
                                                .text_color(theme::ink_secondary())
                                                .child(SharedString::from(loading_label.clone())),
                                        )
                                    })
                                    .child(SharedString::from(time_right)),
                            ),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(theme::s(8.0))
                    .child(transport)
                    .child(vol_bar),
            );

        div()
            .id("music-deck-card")
            .absolute()
            .top(theme::s(46.0))
            .right(theme::s(16.0))
            .w(theme::s(deck_w))
            .h(theme::s(deck_h))
            .rounded(theme::s(16.0))
            .bg(theme::bg_surface())
            .border_1()
            .border_color(theme::border_strong())
            .shadow(ui::elevation_island())
            .overflow_hidden()
            .flex()
            .flex_row()
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .child(left_col)
            .child(right_browser)
    } else {
        // Compact Mode (424px popover — clean Hero + integrated scrubber + 4 tabs with independent scroll)
        let compact_h = (vh - 86.0).clamp(420.0, 620.0);
        let act_like = on_action.clone();
        let act_expand = on_action.clone();
        let act_close = on_action.clone();
        let act_duck = on_action.clone();

        let compact_hero = div()
            .w_full()
            .flex_shrink_0()
            .px(theme::s(14.0))
            .pt(theme::s(12.0))
            .pb(theme::s(11.0))
            .border_b_1()
            .border_color(theme::border_subtle())
            .flex()
            .flex_col()
            .gap(theme::s(10.0))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap(theme::s(11.0))
                    .child(
                        div()
                            .w(theme::s(60.0))
                            .h(theme::s(60.0))
                            .rounded(theme::s(10.0))
                            .overflow_hidden()
                            .flex_shrink_0()
                            .bg(rgba_with_alpha(accent, 0.16))
                            .border_1()
                            .border_color(rgba_with_alpha(accent, 0.42))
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
                                    22.0,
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
                            .gap(theme::s(2.0))
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(theme::st(14.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::ink_bright())
                                    .child(SharedString::from(title_str)),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(theme::st(11.5))
                                    .text_color(if player.playback == PlaybackState::Error {
                                        theme::danger()
                                    } else {
                                        theme::ink_secondary()
                                    })
                                    .child(SharedString::from(sub_str)),
                            )
                            .child(
                                div()
                                    .mt(theme::s(2.0))
                                    .flex()
                                    .items_center()
                                    .gap(theme::s(5.0))
                                    .child(
                                        div()
                                            .px(theme::s(5.0))
                                            .py(theme::s(1.0))
                                            .rounded(theme::s(4.0))
                                            .bg(rgba_with_alpha(accent, 0.16))
                                            .font_family(theme::mono_font_family())
                                            .text_size(theme::st(9.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(accent)
                                            .child(source_badge),
                                    )
                                    .child(duck_chip(tel.ducking, player.auto_duck, move |w, cx| {
                                        act_duck(MusicAction::ToggleAutoDuck, w, cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(theme::s(4.0))
                            .child(heart_chip("md-c-like", is_cur_liked, move |w, cx| {
                                act_like(MusicAction::ToggleLikeCurrent, w, cx);
                            }))
                            .when(vw >= 820.0, |el| {
                                el.child(small_action_chip(
                                    "md-c-expand",
                                    "◧",
                                    "Expand to Split Hi-Fi Deck",
                                    move |w, cx| act_expand(MusicAction::ToggleDeckLayout, w, cx),
                                ))
                            })
                            .child(
                                div()
                                    .id("md-c-close")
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
                                    .child(icons::icon(icons::CLOSE, 11.5, theme::ink_muted())),
                            ),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(theme::s(3.0))
                    .child(scrubber)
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
                            .when(is_loading, |el| {
                                el.child(
                                    div()
                                        .max_w(theme::s(200.0))
                                        .truncate()
                                        .text_color(theme::ink_secondary())
                                        .child(SharedString::from(loading_label)),
                                )
                            })
                            .child(SharedString::from(time_right)),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(theme::s(8.0))
                    .child(transport)
                    .child(vol_bar),
            );

        div()
            .id("music-deck-card")
            .absolute()
            .top(theme::s(46.0))
            .right(theme::s(16.0))
            .w(theme::s(424.0))
            .h(theme::s(compact_h))
            .rounded(theme::s(16.0))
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
            .child(
                div()
                    .w_full()
                    .h(px(2.5))
                    .flex_shrink_0()
                    .bg(rgba_with_alpha(accent, if is_playing { 0.92 } else { 0.45 })),
            )
            .child(compact_hero)
            .child(right_browser)
    };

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

/// Large 1:1 album cover stage for the Split Hi-Fi left column.
/// Never overlaps top cover titles; paints a crisp live 16-bar GPU spectrum along the bottom edge while playing.
#[allow(clippy::too_many_arguments)]
fn render_split_cover_stage(
    active_cover: Option<&Arc<RenderImage>>,
    tel: LiveAudioTelemetry,
    viz_mode: VizMode,
    is_playing: bool,
    is_live: bool,
    is_liked: bool,
    accent: Rgba,
    on_like: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let show_spec = is_playing && viz_mode != VizMode::Eco;
    let bands = tel.bands;
    let spec_accent = accent;
    let spec_glow = rgba_with_alpha(accent, 0.34);

    div()
        .relative()
        .w_full()
        .h(theme::s(216.0))
        .rounded(theme::s(12.0))
        .overflow_hidden()
        .bg(rgba_with_alpha(accent, 0.14))
        .border_1()
        .border_color(rgba_with_alpha(accent, 0.34))
        .flex()
        .items_center()
        .justify_center()
        .child(if let Some(cover) = active_cover {
            img(cover.clone())
                .size_full()
                .object_fit(ObjectFit::Cover)
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(theme::s(8.0))
                .child(icons::icon(
                    if is_live { icons::RADIO } else { icons::MUSIC_NOTE },
                    42.0,
                    accent,
                ))
                .child(
                    div()
                        .font_family(theme::mono_font_family())
                        .text_size(theme::st(10.0))
                        .text_color(theme::ink_muted())
                        .child("PURE RUST AUDIO"),
                )
                .into_any_element()
        })
        // Bottom live real-audio GPU visualizer floating over subtle dark scrim while playing
        // (100% driven by live 8-band Goertzel DSP from SpectrumTapSource — zero fake oscillation).
        .when(show_spec, |el| {
            let is_wave_mode = viz_mode == VizMode::Wave;
            let cap_color = rgba(0xFFFFFFD8);
            el.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(theme::s(68.0))
                    .bg(rgba(0x0A0B0EC8))
                    .px(theme::s(10.0))
                    .pb(theme::s(8.0))
                    .pt(theme::s(10.0))
                    .child(
                        canvas(
                            move |_, _, _| {},
                            move |bounds: Bounds<Pixels>, _, window, _| {
                                let ox = f32::from(bounds.origin.x);
                                let oy = f32::from(bounds.origin.y);
                                let bw = f32::from(bounds.size.width).max(1.0);
                                let bh = f32::from(bounds.size.height).max(1.0);
                                let n = if is_wave_mode { 32usize } else { 24usize };
                                let gap = if is_wave_mode { 2.0_f32 } else { 2.5_f32 };
                                let w = ((bw - gap * (n as f32 - 1.0)) / n as f32).max(1.8);
                                let mid_y = oy + bh * 0.52;
                                for i in 0..n {
                                    let fpos = (i as f32 / (n - 1) as f32) * 7.0;
                                    let lo = (fpos.floor() as usize).min(7);
                                    let hi = (lo + 1).min(7);
                                    let frac = fpos - lo as f32;
                                    let v = (bands[lo] * (1.0 - frac) + bands[hi] * frac)
                                        .clamp(0.04, 1.0);
                                    let x = ox + i as f32 * (w + gap);
                                    if is_wave_mode {
                                        // Centered real-audio symmetrical ribbon
                                        let half_h = (bh * 0.44 * v).max(1.5);
                                        if v > 0.30 {
                                            window.paint_quad(fill(
                                                Bounds::new(
                                                    point(px(x - 0.4), px(mid_y - half_h - 1.5)),
                                                    size(px(w + 0.8), px(half_h * 2.0 + 3.0)),
                                                ),
                                                spec_glow,
                                            ));
                                        }
                                        window.paint_quad(fill(
                                            Bounds::new(
                                                point(px(x), px(mid_y - half_h)),
                                                size(px(w), px(half_h * 2.0)),
                                            ),
                                            spec_accent,
                                        ));
                                    } else {
                                        // Studio 24-bar Goertzel spectrum with crisp LED peak cap
                                        let h = (bh * v).max(2.0);
                                        let y = oy + (bh - h);
                                        if v > 0.32 {
                                            window.paint_quad(fill(
                                                Bounds::new(
                                                    point(px(x - 0.4), px((y - 2.0).max(oy))),
                                                    size(px(w + 0.8), px(h + 2.0)),
                                                ),
                                                spec_glow,
                                            ));
                                        }
                                        window.paint_quad(fill(
                                            Bounds::new(point(px(x), px(y)), size(px(w), px(h))),
                                            spec_accent,
                                        ));
                                        if v > 0.14 {
                                            window.paint_quad(fill(
                                                Bounds::new(
                                                    point(px(x), px(y)),
                                                    size(px(w), px(2.0)),
                                                ),
                                                cap_color,
                                            ));
                                        }
                                    }
                                }
                            },
                        )
                        .size_full(),
                    ),
            )
        })
        // Clean floating ♥ Like button top-right (never obstructs album cover titles)
        .child(
            div()
                .id("md-art-like")
                .absolute()
                .top(theme::s(8.0))
                .right(theme::s(8.0))
                .w(theme::s(26.0))
                .h(theme::s(26.0))
                .rounded_full()
                .bg(rgba(0x0A0B0EB8))
                .border_1()
                .border_color(rgba(0xFFFFFF28))
                .hover(|s| s.bg(rgba(0x0A0B0EE0)))
                .cursor_pointer()
                .tooltip(tooltip::tip(
                    if is_liked {
                        "Remove from ♥ Liked"
                    } else {
                        "Save to ♥ Liked (offline library)"
                    },
                    None,
                ))
                .flex()
                .items_center()
                .justify_center()
                .text_size(theme::st(12.5))
                .text_color(if is_liked {
                    rgb(0xFF5C8A)
                } else {
                    rgb(0xE6E9F0)
                })
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    cx.stop_propagation();
                    on_like(w, cx);
                })
                .child(if is_liked { "♥" } else { "♡" }),
        )
        .into_any_element()
}

/// Right column (in Split) or lower browser (in Compact):
/// Tabs (`YT Music` · `Queue` · `♥ Liked` · `Radio`), smart URL/YTM search input, scrollable cover-art rows, 1-line footer.
#[allow(clippy::too_many_arguments)]
fn render_browser_panel(
    player: &MusicPlayer,
    search_input: &Entity<TextInput>,
    query_text: &str,
    accent: Rgba,
    is_ducking: bool,
    use_split: bool,
    thumb_cache: &HashMap<String, Arc<RenderImage>>,
    on_action: impl Fn(MusicAction, &mut Window, &mut App) + 'static + Clone,
) -> AnyElement {
    let (src_badge, btn_lbl, badge_hex) =
        classify_input_badge_for_provider(query_text, player.search_provider);
    let badge_col = track_accent_ink(badge_hex);
    let input_for_go = search_input.clone();

    let act_submit = on_action.clone();
    let act_duck = on_action.clone();
    let act_layout = on_action.clone();
    let act_close = on_action.clone();
    let act_viz = on_action.clone();
    let act_rep = on_action.clone();
    let act_cookies = on_action.clone();

    let tab_bar = render_tab_bar(player, on_action.clone());

    let provider_strip = div()
        .w_full()
        .flex()
        .items_center()
        .gap(theme::s(4.0))
        .children(SearchProvider::ALL.iter().map(|&prov| {
            let active = player.search_provider == prov;
            let p_col = track_accent_ink(prov.accent_hex());
            let act_p = on_action.clone();
            div()
                .id(SharedString::from(format!("md-prov-{prov:?}")))
                .px(theme::s(7.0))
                .py(theme::s(2.0))
                .rounded(theme::s(5.0))
                .bg(if active {
                    rgba_with_alpha(p_col, 0.18)
                } else {
                    theme::bg_canvas()
                })
                .border_1()
                .border_color(if active {
                    rgba_with_alpha(p_col, 0.45)
                } else {
                    theme::border_subtle()
                })
                .hover(|s| s.border_color(rgba_with_alpha(p_col, 0.55)))
                .cursor_pointer()
                .whitespace_nowrap()
                .font_family(theme::mono_font_family())
                .text_size(theme::st(9.5))
                .font_weight(if active {
                    FontWeight::BOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if active {
                    p_col
                } else {
                    theme::ink_muted()
                })
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    cx.stop_propagation();
                    act_p(MusicAction::SetSearchProvider(prov), w, cx);
                })
                .child(prov.label())
        }));

    let search_bar = div()
        .w_full()
        .flex()
        .items_center()
        .gap(theme::s(6.0))
        .child(
            div()
                .flex_shrink_0()
                .px(theme::s(6.0))
                .py(theme::s(3.0))
                .rounded(theme::s(5.0))
                .bg(rgba_with_alpha(badge_col, 0.16))
                .border_1()
                .border_color(rgba_with_alpha(badge_col, 0.36))
                .font_family(theme::mono_font_family())
                .text_size(theme::st(9.0))
                .font_weight(FontWeight::BOLD)
                .text_color(badge_col)
                .child(src_badge),
        )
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
                .hover(|s| s.border_color(badge_col))
                .active(|s| s.opacity(0.78))
                .cursor_pointer()
                .flex_shrink_0()
                .flex()
                .items_center()
                .text_size(theme::st(11.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme::ink_bright())
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    cx.stop_propagation();
                    let val = input_for_go.read(cx).value.clone();
                    act_submit(MusicAction::SubmitQuery(val), w, cx);
                })
                .child(if player.search_loading { "…" } else { btn_lbl }),
        );

    let header = {
        let base = div()
            .w_full()
            .flex_shrink_0()
            .px(theme::s(12.0))
            .py(theme::s(10.0))
            .border_b_1()
            .border_color(theme::border_subtle())
            .flex()
            .flex_col()
            .gap(theme::s(8.0));
        if use_split {
            base.child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(theme::s(6.0))
                    .child(tab_bar)
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(theme::s(4.0))
                            .child(duck_chip(is_ducking, player.auto_duck, move |w, cx| {
                                act_duck(MusicAction::ToggleAutoDuck, w, cx);
                            }))
                            .child(small_action_chip(
                                "md-split-compact",
                                "◫",
                                "Switch to Compact Popover (424px)",
                                move |w, cx| act_layout(MusicAction::ToggleDeckLayout, w, cx),
                            ))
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
                                    .child(icons::icon(icons::CLOSE, 11.5, theme::ink_muted())),
                            ),
                    ),
            )
            .child(search_bar)
            .child(provider_strip)
        } else {
            base.child(search_bar).child(provider_strip).child(tab_bar)
        }
    };

    let list_body = render_active_tab_list(player, accent, thumb_cache, on_action.clone());
    let next_cached = player
        .next_up_track()
        .is_some_and(|t| player.is_track_cached(t));

    let footer = div()
        .w_full()
        .h(theme::s(28.0))
        .flex_shrink_0()
        .px(theme::s(12.0))
        .border_t_1()
        .border_color(theme::border_subtle())
        .bg(theme::bg_rail())
        .flex()
        .items_center()
        .justify_between()
        .gap(theme::s(8.0))
        .font_family(theme::mono_font_family())
        .text_size(theme::st(9.5))
        .text_color(theme::ink_muted())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child("All · SC · YTM · Deezer · Audius · Spotify URL"),
        )
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(theme::s(8.0))
                .when(next_cached, |el| {
                    el.child(
                        div()
                            .text_color(theme::ready())
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Next ✓"),
                    )
                })
                .child(
                    div()
                        .id("md-repeat-cycle")
                        .cursor_pointer()
                        .hover(|s| s.text_color(theme::ink_bright()))
                        .tooltip(tooltip::tip(
                            match player.repeat {
                                crate::music::RepeatMode::Off => "Repeat: Off (click to cycle)",
                                crate::music::RepeatMode::Queue => "Repeat: Queue (click to cycle)",
                                crate::music::RepeatMode::One => "Repeat: One track (click to cycle)",
                            },
                            None,
                        ))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            cx.stop_propagation();
                            act_rep(MusicAction::CycleRepeat, w, cx);
                        })
                        .child(match player.repeat {
                            crate::music::RepeatMode::Off => "Rpt:Off",
                            crate::music::RepeatMode::Queue => "Rpt:All",
                            crate::music::RepeatMode::One => "Rpt:1",
                        }),
                )
                .child(
                    div()
                        .id("md-viz-mode")
                        .cursor_pointer()
                        .hover(|s| s.text_color(theme::ink_bright()))
                        .tooltip(tooltip::tip(
                            "Cycle visualizer: Spectrum / Wave / Eco (0% GPU)",
                            None,
                        ))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            cx.stop_propagation();
                            act_viz(MusicAction::CycleVizMode, w, cx);
                        })
                        .child(player.viz_mode.label()),
                )
                .child(
                    div()
                        .id("md-cookies-cycle")
                        .cursor_pointer()
                        .hover(|s| s.text_color(theme::ink_bright()))
                        .tooltip(tooltip::tip(
                            "YouTube browser-cookies mode (--cookies-from-browser fallback)",
                            None,
                        ))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            cx.stop_propagation();
                            act_cookies(MusicAction::CycleCookiesBrowser, w, cx);
                        })
                        .child(SharedString::from(format!(
                            "YT: {}",
                            player.cookies_browser.label()
                        ))),
                ),
        );

    div()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .flex()
        .flex_col()
        .child(header)
        .when_some(player.search_error.clone(), |el, err| {
            el.child(
                div()
                    .flex_shrink_0()
                    .mx(theme::s(10.0))
                    .mt(theme::s(6.0))
                    .px(theme::s(9.0))
                    .py(theme::s(5.0))
                    .rounded(theme::s(6.0))
                    .bg(theme::danger_tint())
                    .text_size(theme::st(11.0))
                    .text_color(theme::danger())
                    .child(SharedString::from(err)),
            )
        })
        .child(
            div()
                .id("md-tab-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px(theme::s(8.0))
                .py(theme::s(6.0))
                .flex()
                .flex_col()
                .gap(theme::s(3.0))
                .child(list_body),
        )
        .child(footer)
        .into_any_element()
}

fn render_tab_bar(
    player: &MusicPlayer,
    on_action: impl Fn(MusicAction, &mut Window, &mut App) + 'static + Clone,
) -> AnyElement {
    let tabs: &[(DeckTab, String)] = &[
        (
            DeckTab::Search,
            if player.search_results.is_empty() {
                "Search".into()
            } else {
                format!("Results ({})", player.search_results.len())
            },
        ),
        (DeckTab::Queue, format!("Queue ({})", player.queue.len())),
        (
            DeckTab::Liked,
            if player.liked.is_empty() {
                "♥ Liked".into()
            } else {
                format!("♥ {}", player.liked.len())
            },
        ),
        (DeckTab::Radio, "Radio".into()),
    ];

    div()
        .p(px(2.5))
        .rounded(theme::s(8.0))
        .bg(theme::bg_canvas())
        .border_1()
        .border_color(theme::border_subtle())
        .flex()
        .items_center()
        .gap(theme::s(2.0))
        .children(tabs.iter().map(|(tab, label)| {
            let active = player.deck_tab == *tab;
            let t = *tab;
            let act = on_action.clone();
            div()
                .id(SharedString::from(format!("md-tab-{t:?}")))
                .px(theme::s(8.0))
                .py(theme::s(3.5))
                .rounded(theme::s(6.0))
                .bg(if active {
                    theme::bg_elevated()
                } else {
                    rgba(0x00000000)
                })
                .when(!active, |el| {
                    el.hover(|s| s.text_color(theme::ink_primary()))
                })
                .cursor_pointer()
                .whitespace_nowrap()
                .text_size(theme::st(11.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if active {
                    theme::ink_bright()
                } else {
                    theme::ink_muted()
                })
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    cx.stop_propagation();
                    act(MusicAction::SetDeckTab(t), w, cx);
                })
                .child(SharedString::from(label.clone()))
        }))
        .into_any_element()
}

fn render_active_tab_list(
    player: &MusicPlayer,
    accent: Rgba,
    thumb_cache: &HashMap<String, Arc<RenderImage>>,
    on_action: impl Fn(MusicAction, &mut Window, &mut App) + 'static + Clone,
) -> AnyElement {
    let active_id = player.current_track().map(|t| t.id.as_str());

    match player.deck_tab {
        DeckTab::Search => {
            if player.search_results.is_empty() {
                let quick_queries = [
                    "The Weeknd",
                    "Synthwave coding",
                    "Daft Punk",
                    "Lo-Fi Beats",
                    "Cyberpunk Ambient",
                ];
                return div()
                    .w_full()
                    .px(theme::s(10.0))
                    .py(theme::s(18.0))
                    .flex()
                    .flex_col()
                    .gap(theme::s(10.0))
                    .child(
                        div()
                            .text_size(theme::st(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::ink_primary())
                            .child("Search SoundCloud, YT Music, Deezer, Audius & Apple"),
                    )
                    .child(
                        div()
                            .text_size(theme::st(11.0))
                            .text_color(theme::ink_muted())
                            .child("All mode queries 4 platforms in parallel (~350ms, zero yt-dlp) with automatic SoundCloud playback failover. Paste Spotify / Deezer / SC / YT / Radio URLs anytime."),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_wrap()
                            .gap(theme::s(6.0))
                            .children(quick_queries.iter().enumerate().map(|(i, &q)| {
                                let act = on_action.clone();
                                div()
                                    .id(SharedString::from(format!("md-quick-q-{i}")))
                                    .px(theme::s(9.0))
                                    .py(theme::s(4.0))
                                    .rounded_full()
                                    .bg(theme::bg_elevated())
                                    .border_1()
                                    .border_color(theme::border_subtle())
                                    .hover(|s| s.border_color(accent))
                                    .cursor_pointer()
                                    .text_size(theme::st(11.0))
                                    .text_color(theme::ink_secondary())
                                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                        cx.stop_propagation();
                                        act(MusicAction::SubmitQuery(q.to_string()), w, cx);
                                    })
                                    .child(q)
                            })),
                    )
                    .into_any_element();
            }

            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(theme::s(3.0))
                .children(player.search_results.iter().enumerate().map(|(ri, tr)| {
                    let is_cur = active_id == Some(tr.id.as_str());
                    let is_liked = player.is_liked(&tr.id);
                    let cover = tr
                        .cover_url
                        .as_deref()
                        .and_then(|u| thumb_cache.get(u));
                    let t_play = tr.clone();
                    let t_q = tr.clone();
                    let t_like = tr.clone();
                    let a_play = on_action.clone();
                    let a_q = on_action.clone();
                    let a_like = on_action.clone();
                    render_track_row(
                        format!("md-sr-{ri}"),
                        tr,
                        cover,
                        is_cur,
                        None,
                        accent,
                        move |w, cx| a_play(MusicAction::PlaySearchResult(t_play.clone()), w, cx),
                        vec![
                            row_heart_btn(format!("md-sr-lk-{ri}"), is_liked, move |w, cx| {
                                a_like(MusicAction::ToggleLikeTrack(t_like.clone()), w, cx);
                            }),
                            row_mini_btn(
                                format!("md-sr-add-{ri}"),
                                if is_cur { "♪" } else { "+" },
                                is_cur,
                                accent,
                                "Add to queue",
                                move |w, cx| a_q(MusicAction::QueueSearchResult(t_q.clone()), w, cx),
                            ),
                        ],
                    )
                }))
                .into_any_element()
        }
        DeckTab::Queue => {
            let next_id = player.next_up_track().map(|t| t.id.as_str());
            let act_clear = on_action.clone();
            let act_refresh = on_action.clone();

            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(theme::s(3.0))
                .child(
                    div()
                        .w_full()
                        .px(theme::s(8.0))
                        .py(theme::s(3.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .font_family(theme::mono_font_family())
                        .text_size(theme::st(9.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme::ink_muted())
                        .child("NOW PLAYING & UP NEXT")
                        .when(!player.queue.is_empty(), |el| {
                            el.child(
                                div()
                                    .id("md-clear-q")
                                    .cursor_pointer()
                                    .hover(|s| s.text_color(theme::danger()))
                                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                        cx.stop_propagation();
                                        act_clear(MusicAction::ClearQueue, w, cx);
                                    })
                                    .child("CLEAR"),
                            )
                        }),
                )
                .children(player.queue.iter().enumerate().map(|(qi, tr)| {
                    let is_cur = player.current_index == Some(qi);
                    let is_next_cached = !is_cur
                        && next_id == Some(tr.id.as_str())
                        && player.is_track_cached(tr);
                    let cover = tr
                        .cover_url
                        .as_deref()
                        .and_then(|u| thumb_cache.get(u));
                    let a_play = on_action.clone();
                    let a_rem = on_action.clone();
                    render_track_row(
                        format!("md-q-{qi}"),
                        tr,
                        cover,
                        is_cur,
                        is_next_cached.then_some("NEXT · CACHED"),
                        accent,
                        move |w, cx| a_play(MusicAction::PlayQueueIndex(qi), w, cx),
                        vec![row_remove_btn(format!("md-q-rm-{qi}"), move |w, cx| {
                            a_rem(MusicAction::RemoveQueueIndex(qi), w, cx);
                        })],
                    )
                }))
                .when(player.autoplay && !player.autoplay_tracks.is_empty(), |el| {
                    let act_ref = act_refresh.clone();
                    el.child(
                        div()
                            .w_full()
                            .mt(theme::s(6.0))
                            .px(theme::s(8.0))
                            .py(theme::s(3.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .font_family(theme::mono_font_family())
                            .text_size(theme::st(9.5))
                            .font_weight(FontWeight::BOLD)
                            .child(
                                div()
                                    .text_color(accent)
                                    .child("∞ AUTOPLAY · YT MUSIC RADIO"),
                            )
                            .child(
                                div()
                                    .id("md-auto-refresh")
                                    .cursor_pointer()
                                    .text_color(theme::ink_muted())
                                    .hover(|s| s.text_color(theme::ink_bright()))
                                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                        cx.stop_propagation();
                                        act_ref(MusicAction::RefreshAutoplay, w, cx);
                                    })
                                    .child("REFRESH"),
                            ),
                    )
                    .children(player.autoplay_tracks.iter().take(6).enumerate().map(
                        |(ai, tr)| {
                            let is_liked = player.is_liked(&tr.id);
                            let cover = tr
                                .cover_url
                                .as_deref()
                                .and_then(|u| thumb_cache.get(u));
                            let t_play = tr.clone();
                            let t_like = tr.clone();
                            let a_play = on_action.clone();
                            let a_like = on_action.clone();
                            render_track_row(
                                format!("md-auto-{ai}"),
                                tr,
                                cover,
                                false,
                                None,
                                accent,
                                move |w, cx| {
                                    a_play(MusicAction::PlaySearchResult(t_play.clone()), w, cx)
                                },
                                vec![row_heart_btn(format!("md-auto-lk-{ai}"), is_liked, move |w, cx| {
                                    a_like(MusicAction::ToggleLikeTrack(t_like.clone()), w, cx);
                                })],
                            )
                        },
                    ))
                })
                .into_any_element()
        }
        DeckTab::Liked => {
            if player.liked.is_empty() {
                return div()
                    .w_full()
                    .px(theme::s(10.0))
                    .py(theme::s(22.0))
                    .flex()
                    .flex_col()
                    .gap(theme::s(6.0))
                    .child(
                        div()
                            .text_size(theme::st(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::ink_primary())
                            .child("No ♥ Liked tracks yet"),
                    )
                    .child(
                        div()
                            .text_size(theme::st(11.0))
                            .text_color(theme::ink_muted())
                            .child("Click ♥ on any song to build your offline local library in ~/.config/srv/music.json (no account needed)."),
                    )
                    .into_any_element();
            }

            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(theme::s(3.0))
                .children(player.liked.iter().enumerate().map(|(li, tr)| {
                    let is_cur = active_id == Some(tr.id.as_str());
                    let offline = player.is_track_cached(tr);
                    let cover = tr
                        .cover_url
                        .as_deref()
                        .and_then(|u| thumb_cache.get(u));
                    let t_play = tr.clone();
                    let t_unlike = tr.clone();
                    let a_play = on_action.clone();
                    let a_unlike = on_action.clone();
                    render_track_row(
                        format!("md-lk-{li}"),
                        tr,
                        cover,
                        is_cur,
                        offline.then_some("OFFLINE"),
                        accent,
                        move |w, cx| a_play(MusicAction::PlaySearchResult(t_play.clone()), w, cx),
                        vec![row_heart_btn(format!("md-lk-rm-{li}"), true, move |w, cx| {
                            a_unlike(MusicAction::ToggleLikeTrack(t_unlike.clone()), w, cx);
                        })],
                    )
                }))
                .into_any_element()
        }
        DeckTab::Radio => {
            let presets = builtin_radio_presets();
            let act_restore = on_action.clone();
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(theme::s(3.0))
                .child(
                    div()
                        .w_full()
                        .px(theme::s(8.0))
                        .py(theme::s(3.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .font_family(theme::mono_font_family())
                        .text_size(theme::st(9.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme::ink_muted())
                        .child("BUILT-IN CODING RADIO (PURE RUST HTTPS)")
                        .child(
                            div()
                                .id("md-restore-radio")
                                .cursor_pointer()
                                .hover(|s| s.text_color(theme::ink_bright()))
                                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                    cx.stop_propagation();
                                    act_restore(MusicAction::RestoreRadioPresets, w, cx);
                                })
                                .child("+ QUEUE ALL"),
                        ),
                )
                .children(presets.into_iter().enumerate().map(|(ri, tr)| {
                    let is_cur = active_id == Some(tr.id.as_str());
                    let is_liked = player.is_liked(&tr.id);
                    let t_play = tr.clone();
                    let t_like = tr.clone();
                    let a_play = on_action.clone();
                    let a_like = on_action.clone();
                    render_track_row(
                        format!("md-rad-{ri}"),
                        &tr,
                        None,
                        is_cur,
                        Some("LIVE"),
                        accent,
                        move |w, cx| a_play(MusicAction::PlaySearchResult(t_play.clone()), w, cx),
                        vec![row_heart_btn(format!("md-rad-lk-{ri}"), is_liked, move |w, cx| {
                            a_like(MusicAction::ToggleLikeTrack(t_like.clone()), w, cx);
                        })],
                    )
                }))
                .into_any_element()
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_track_row(
    id: String,
    tr: &Track,
    cover: Option<&Arc<RenderImage>>,
    active: bool,
    pill_tag: Option<&'static str>,
    deck_accent: Rgba,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    trailing: Vec<AnyElement>,
) -> AnyElement {
    let tr_accent = track_accent_ink(tr.effective_accent());
    let hi = if active { deck_accent } else { tr_accent };
    let dur_str = if tr.is_live {
        "LIVE".to_string()
    } else {
        tr.duration_secs
            .map(format_timecode)
            .unwrap_or_else(|| tr.source.short_badge().to_string())
    };

    div()
        .id(SharedString::from(id))
        .w_full()
        .px(theme::s(7.0))
        .py(theme::s(5.5))
        .rounded(theme::s(8.5))
        .bg(if active {
            rgba_with_alpha(hi, 0.13)
        } else {
            rgba(0x00000000)
        })
        .border_1()
        .border_color(if active {
            rgba_with_alpha(hi, 0.34)
        } else {
            rgba(0x00000000)
        })
        .hover(|s| s.bg(theme::bg_elevated()))
        .cursor_pointer()
        .flex()
        .items_center()
        .gap(theme::s(9.0))
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
        })
        // Crisp 38×38 square album cover (or graceful source badge while loading)
        .child(
            div()
                .w(theme::s(38.0))
                .h(theme::s(38.0))
                .rounded(theme::s(7.0))
                .overflow_hidden()
                .flex_shrink_0()
                .bg(rgba_with_alpha(tr_accent, 0.16))
                .border_1()
                .border_color(rgba_with_alpha(tr_accent, 0.28))
                .flex()
                .items_center()
                .justify_center()
                .child(if let Some(img_arc) = cover {
                    img(img_arc.clone())
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .into_any_element()
                } else {
                    div()
                        .font_family(theme::mono_font_family())
                        .text_size(theme::st(9.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(tr_accent)
                        .child(tr.source.short_badge())
                        .into_any_element()
                }),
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
                                .text_size(theme::st(12.0))
                                .font_weight(if active {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::MEDIUM
                                })
                                .text_color(if active {
                                    theme::ink_bright()
                                } else {
                                    theme::ink_primary()
                                })
                                .child(SharedString::from(tr.title.clone())),
                        )
                        .when_some(pill_tag, |el, tag| {
                            el.child(
                                div()
                                    .flex_shrink_0()
                                    .px(theme::s(5.0))
                                    .py(theme::s(1.0))
                                    .rounded(theme::s(4.0))
                                    .bg(rgba_with_alpha(theme::ready(), 0.14))
                                    .border_1()
                                    .border_color(rgba_with_alpha(theme::ready(), 0.30))
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(8.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::ready())
                                    .child(tag),
                            )
                        }),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(theme::s(5.0))
                        .child(
                            div()
                                .flex_shrink_0()
                                .px(theme::s(4.0))
                                .py(px(0.5))
                                .rounded(theme::s(3.5))
                                .bg(rgba_with_alpha(tr_accent, 0.16))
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
                                .truncate()
                                .text_size(theme::st(10.5))
                                .text_color(theme::ink_muted())
                                .child(SharedString::from(tr.artist.clone())),
                        ),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .font_family(theme::mono_font_family())
                .text_size(theme::st(10.0))
                .text_color(if active { hi } else { theme::ink_muted() })
                .child(SharedString::from(dur_str)),
        )
        .children(trailing)
        .into_any_element()
}

fn render_transport_row(
    player: &MusicPlayer,
    is_playing: bool,
    accent: Rgba,
    spread: bool,
    on_action: impl Fn(MusicAction, &mut Window, &mut App) + 'static + Clone,
) -> AnyElement {
    let act_shuffle = on_action.clone();
    let act_prev = on_action.clone();
    let act_play = on_action.clone();
    let act_next = on_action.clone();
    let act_auto = on_action;

    let play_sz = if spread { 38.0 } else { 34.0 };
    let row = div()
        .flex()
        .items_center()
        .when(spread, |el| el.w_full().justify_between())
        .when(!spread, |el| el.gap(theme::s(4.0)))
        .child(transport_icon_btn(
            "md-shuffle",
            icons::SHUFFLE,
            12.5,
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
                .w(theme::s(play_sz))
                .h(theme::s(play_sz))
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
                    play_button_icon_fg(accent),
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
        .child(
            div()
                .id("md-autoplay-toggle")
                .w(theme::s(28.0))
                .h(theme::s(28.0))
                .rounded_full()
                .bg(if player.autoplay {
                    rgba_with_alpha(accent, 0.16)
                } else {
                    rgba(0x00000000)
                })
                .hover(|s| s.bg(theme::bg_elevated()))
                .active(|s| s.opacity(0.75))
                .cursor_pointer()
                .tooltip(tooltip::tip(
                    if player.autoplay {
                        "∞ Autoplay ON: queue similar YouTube Music songs automatically"
                    } else {
                        "∞ Autoplay OFF: click to enable endless YouTube Music radio"
                    },
                    None,
                ))
                .flex()
                .items_center()
                .justify_center()
                .text_size(theme::st(14.0))
                .font_weight(FontWeight::BOLD)
                .text_color(if player.autoplay {
                    accent
                } else {
                    theme::ink_muted()
                })
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    cx.stop_propagation();
                    act_auto(MusicAction::ToggleAutoplay, w, cx);
                })
                .child("∞"),
        );

    row.into_any_element()
}

fn duck_chip(
    ducking: bool,
    auto_duck: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id("md-duck-toggle")
        .h(theme::s(22.0))
        .px(theme::s(7.0))
        .rounded(theme::s(6.0))
        .bg(if ducking {
            rgba_with_alpha(theme::waiting(), 0.22)
        } else if auto_duck {
            rgba_with_alpha(theme::ready(), 0.14)
        } else {
            theme::bg_elevated()
        })
        .border_1()
        .border_color(if ducking {
            theme::waiting()
        } else if auto_duck {
            rgba_with_alpha(theme::ready(), 0.36)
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
        .text_size(theme::st(9.5))
        .text_color(if ducking {
            theme::waiting()
        } else if auto_duck {
            theme::ready()
        } else {
            theme::ink_muted()
        })
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
        })
        .child(if ducking { "DUCK" } else { "Duck" })
        .into_any_element()
}

fn small_action_chip(
    id: &'static str,
    label: &'static str,
    tip: &'static str,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .w(theme::s(22.0))
        .h(theme::s(22.0))
        .rounded(theme::s(6.0))
        .bg(theme::bg_elevated())
        .border_1()
        .border_color(theme::border_subtle())
        .hover(|s| s.border_color(theme::border_strong()).text_color(theme::ink_bright()))
        .cursor_pointer()
        .tooltip(tooltip::tip(tip, None))
        .flex()
        .items_center()
        .justify_center()
        .text_size(theme::st(11.0))
        .text_color(theme::ink_secondary())
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
        })
        .child(label)
        .into_any_element()
}

fn heart_chip(
    id: &'static str,
    liked: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .w(theme::s(22.0))
        .h(theme::s(22.0))
        .rounded(theme::s(6.0))
        .bg(if liked {
            rgba(0xFF5C8A22)
        } else {
            theme::bg_elevated()
        })
        .border_1()
        .border_color(if liked {
            rgba(0xFF5C8A55)
        } else {
            theme::border_subtle()
        })
        .cursor_pointer()
        .tooltip(tooltip::tip(
            if liked { "Remove from ♥ Liked" } else { "Save to ♥ Liked" },
            None,
        ))
        .flex()
        .items_center()
        .justify_center()
        .text_size(theme::st(11.0))
        .text_color(if liked {
            rgb(0xFF5C8A)
        } else {
            theme::ink_muted()
        })
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
        })
        .child(if liked { "♥" } else { "♡" })
        .into_any_element()
}

fn row_heart_btn(
    id: String,
    liked: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(SharedString::from(id))
        .w(theme::s(22.0))
        .h(theme::s(22.0))
        .rounded(theme::s(6.0))
        .flex_shrink_0()
        .bg(if liked {
            rgba(0xFF5C8A20)
        } else {
            theme::bg_elevated()
        })
        .hover(|s| s.bg(rgba(0xFF5C8A30)))
        .flex()
        .items_center()
        .justify_center()
        .text_size(theme::st(11.0))
        .text_color(if liked {
            rgb(0xFF5C8A)
        } else {
            theme::ink_muted()
        })
        .tooltip(tooltip::tip(
            if liked { "Remove from ♥ Liked" } else { "Save to ♥ Liked" },
            None,
        ))
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
        })
        .child(if liked { "♥" } else { "♡" })
        .into_any_element()
}

fn row_mini_btn(
    id: String,
    label: &'static str,
    active: bool,
    accent: Rgba,
    tip: &'static str,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(SharedString::from(id))
        .w(theme::s(22.0))
        .h(theme::s(22.0))
        .rounded(theme::s(6.0))
        .flex_shrink_0()
        .bg(if active {
            rgba_with_alpha(accent, 0.2)
        } else {
            theme::bg_elevated()
        })
        .hover(|s| s.bg(theme::bg_list_active()))
        .flex()
        .items_center()
        .justify_center()
        .text_size(theme::st(11.5))
        .text_color(if active {
            accent
        } else {
            theme::ink_secondary()
        })
        .tooltip(tooltip::tip(tip, None))
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
        })
        .child(label)
        .into_any_element()
}

fn row_remove_btn(
    id: String,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(SharedString::from(id))
        .w(theme::s(20.0))
        .h(theme::s(20.0))
        .rounded(theme::s(5.0))
        .flex_shrink_0()
        .hover(|s| s.bg(theme::danger_tint()))
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
        })
        .child(icons::icon(icons::CLOSE, 10.0, theme::ink_muted()))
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
            rgba(0x00000000)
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

/// Integrated clickable SoundCloud-style 64-bar true-RMS waveform scrubber.
/// NEVER draws fake placeholder waves: shows a crisp hairline progress track until the real
/// full-track RMS waveform finishes decoding (~300ms off-thread), or live real-audio Goertzel
/// bars on infinite radio streams.
#[allow(clippy::too_many_arguments)]
fn render_integrated_waveform_scrubber(
    tel: LiveAudioTelemetry,
    is_playing: bool,
    accent: Rgba,
    waveform: Vec<u8>,
    progress: f32,
    is_live: bool,
    bars_count: usize,
    on_action: impl Fn(MusicAction, &mut Window, &mut App) + 'static + Clone,
) -> AnyElement {
    let bounds_cell: Rc<Cell<Bounds<Pixels>>> = Rc::new(Cell::new(Bounds::default()));
    let bounds_click = bounds_cell.clone();
    let bar_dim_top = rgba_with_alpha(theme::ink_muted(), 0.34);
    let bar_dim_bot = rgba_with_alpha(theme::ink_muted(), 0.14);
    let bar_hi_top = accent;
    let bar_hi_bot = rgba_with_alpha(accent, 0.34);
    let horizon_col = rgba_with_alpha(theme::ink_muted(), 0.16);
    let playhead_col = theme::ink_bright();

    let viz = canvas(
        move |bounds, _, _| {
            bounds_cell.set(bounds);
        },
        move |bounds: Bounds<Pixels>, _, window, _| {
            let ox = f32::from(bounds.origin.x);
            let oy = f32::from(bounds.origin.y);
            let bw = f32::from(bounds.size.width).max(1.0);
            let bh = f32::from(bounds.size.height).max(1.0);

            // Clean honest hairline progress bar when no real waveform is decoded yet (never fake wave!).
            if waveform.is_empty() && !(is_live && is_playing) {
                let track_h = 3.0_f32;
                let ty = oy + (bh - track_h) * 0.5;
                window.paint_quad(
                    fill(
                        Bounds::new(point(px(ox), px(ty)), size(px(bw), px(track_h))),
                        bar_dim_top,
                    )
                    .corner_radii(px(1.5)),
                );
                let fill_w = (bw * progress.clamp(0.0, 1.0)).max(if progress > 0.0 { 3.0 } else { 0.0 });
                if fill_w > 0.0 {
                    window.paint_quad(
                        fill(
                            Bounds::new(point(px(ox), px(ty)), size(px(fill_w), px(track_h))),
                            bar_hi_top,
                        )
                        .corner_radii(px(1.5)),
                    );
                }
                return;
            }

            // Asymmetric SoundCloud silhouette: 68% upper bars + 32% subtle mirrored reflection.
            let n = if !waveform.is_empty() {
                bars_count.min(waveform.len()).max(24)
            } else {
                32
            };
            let gap = 1.5_f32;
            let w = ((bw - gap * (n as f32 - 1.0)) / n as f32).max(1.6);
            let base_y = oy + bh * 0.68;
            let max_top = (bh * 0.64).max(4.0);
            let max_bot = (bh * 0.28).max(2.0);

            // Subtle 1px horizon divider between waveform and its reflection
            window.paint_quad(fill(
                Bounds::new(point(px(ox), px(base_y)), size(px(bw), px(1.0))),
                horizon_col,
            ));

            for i in 0..n {
                let amp = if !waveform.is_empty() {
                    let lo = (i * waveform.len()) / n;
                    let hi = (((i + 1) * waveform.len()) / n).max(lo + 1).min(waveform.len());
                    let sum: u32 = waveform[lo..hi].iter().map(|&b| b as u32).sum();
                    let avg = (sum as f32 / (hi - lo).max(1) as f32) / 255.0;
                    avg.clamp(0.08, 1.0)
                } else {
                    // Live infinite radio: 100% real-time Goertzel 8-band spectrum interpolated across 32 bars.
                    let fpos = (i as f32 / (n - 1) as f32) * 7.0;
                    let lo = (fpos.floor() as usize).min(7);
                    let hi = (lo + 1).min(7);
                    let frac = fpos - lo as f32;
                    (tel.bands[lo] * (1.0 - frac) + tel.bands[hi] * frac).clamp(0.06, 1.0)
                };
                let top_h = (max_top * amp).max(1.8);
                let bot_h = (max_bot * amp).max(1.2);
                let x = ox + i as f32 * (w + gap);
                let played = is_live || (i as f32 / n as f32) <= progress;

                window.paint_quad(fill(
                    Bounds::new(point(px(x), px(base_y - top_h)), size(px(w), px(top_h))),
                    if played { bar_hi_top } else { bar_dim_top },
                ));
                window.paint_quad(fill(
                    Bounds::new(point(px(x), px(base_y + 1.0)), size(px(w), px(bot_h))),
                    if played { bar_hi_bot } else { bar_dim_bot },
                ));
            }

            // Crisp vertical playhead cursor while playing or scrubbed past 0:00
            if !is_live && progress > 0.002 {
                let px_x = (ox + bw * progress.clamp(0.0, 1.0)).clamp(ox, ox + bw - 1.5);
                window.paint_quad(fill(
                    Bounds::new(point(px(px_x), px(oy + 1.0)), size(px(1.5), px(bh - 2.0))),
                    playhead_col,
                ));
            }
        },
    )
    .w_full()
    .h(theme::s(28.0));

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
                let frac =
                    ((f32::from(ev.position.x) - f32::from(b.origin.x)) / bw).clamp(0.0, 1.0);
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
    slider_w: f32,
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
                .w(theme::s(22.0))
                .h(theme::s(22.0))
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
                    12.5,
                    theme::ink_secondary(),
                )),
        )
        .child(
            div()
                .id("md-vol-slider")
                .w(theme::s(slider_w))
                .h(theme::s(18.0))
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

fn mini_eq_bar_rects(
    bw: f32,
    bh: f32,
    bands: [f32; 8],
    active_viz: bool,
) -> [(f32, f32, f32, f32); 3] {
    let n = 3usize;
    let gap = (bw * 0.16).clamp(1.0, 2.0);
    let bar_w = ((bw - gap * (n as f32 - 1.0)) / n as f32).clamp(1.0, 3.0);
    let total_w = bar_w * n as f32 + gap * (n as f32 - 1.0);
    let start_x = ((bw - total_w) * 0.5).max(0.0);
    let idxs = [1usize, 4, 6];
    let fallback = [0.48_f32, 0.84, 0.62];
    let mut out = [(0.0, 0.0, 0.0, 0.0); 3];
    for i in 0..n {
        let raw = if active_viz {
            bands[idxs[i]].clamp(0.24, 1.0)
        } else {
            fallback[i]
        };
        let h = (bh * raw).clamp(2.5, bh.max(2.5));
        let x = start_x + i as f32 * (bar_w + gap);
        let y = (bh - h) * 0.5;
        out[i] = (x, y, bar_w, h);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::mini_eq_bar_rects;

    #[test]
    fn mini_eq_bars_never_overflow_bounds_at_any_ui_scale() {
        for bw in [6.0_f32, 8.4, 10.5, 12.0, 18.0] {
            let bh = bw;
            let rects = mini_eq_bar_rects(bw, bh, [0.5; 8], true);
            for (x, y, w, h) in rects {
                assert!(x >= 0.0, "x={x} negative for bw={bw}");
                assert!(
                    x + w <= bw + 0.01,
                    "bar overflows right edge: x+w={} > bw={bw}",
                    x + w
                );
                assert!(y >= -0.01 && y + h <= bh + 0.01);
            }
        }
    }
}
