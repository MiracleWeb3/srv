use gpui::{
    canvas, div, img, prelude::*, px, Bounds, Context, Entity, FocusHandle, Focusable, Image,
    ImageFormat, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ObjectFit, Pixels, Point, RenderImage, ScrollDelta, ScrollWheelEvent, SharedString, Window,
};
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, Notify};

use crate::client::{BrowserOutbound, BrowserStreamEvent, BrowserTab, NodeClient};
use crate::icons;
use crate::theme;
use crate::views::text_input::TextInput;
use crate::views::tooltip;
use crate::views::ui;

pub struct BrowserWindow {
    pub server_host: String,
    out_tx: mpsc::UnboundedSender<BrowserOutbound>,
    tabs: Vec<BrowserTab>,
    active_tab_id: String,
    current_url: String,
    current_title: String,
    viewport_w: i32,
    viewport_h: i32,
    canvas_bounds: Rc<RefCell<Bounds<Pixels>>>,
    frame: Option<Arc<RenderImage>>,
    connected: bool,
    status_error: Option<String>,
    url_input: Entity<TextInput>,
    url_dirty: bool,
    focus_handle: FocusHandle,
    last_mouse_move: Instant,
    last_sent_size: (i32, i32),
    last_resize_at: Instant,
}

/// Maps a GPUI window mouse coordinate onto Chrome CSS viewport coordinates `(x, y)`,
/// compensating for `ObjectFit::Contain` letterboxing inside the viewport bounds.
pub(crate) fn map_point_to_cdp(
    pos: Point<Pixels>,
    bounds: Bounds<Pixels>,
    viewport_w: i32,
    viewport_h: i32,
) -> Option<(f64, f64)> {
    let bw = f32::from(bounds.size.width);
    let bh = f32::from(bounds.size.height);
    if bw < 2.0 || bh < 2.0 || viewport_w <= 0 || viewport_h <= 0 {
        return None;
    }
    let vw = viewport_w as f32;
    let vh = viewport_h as f32;
    let scale = (bw / vw).min(bh / vh).max(0.001);
    let draw_w = vw * scale;
    let draw_h = vh * scale;
    let off_x = (bw - draw_w) * 0.5;
    let off_y = (bh - draw_h) * 0.5;
    let rx = f32::from(pos.x - bounds.origin.x) - off_x;
    let ry = f32::from(pos.y - bounds.origin.y) - off_y;
    let cx = (rx / scale).clamp(0.0, vw - 1.0) as f64;
    let cy = (ry / scale).clamp(0.0, vh - 1.0) as f64;
    Some((cx, cy))
}

fn cdp_modifiers(m: &gpui::Modifiers) -> i32 {
    let mut bits = 0;
    if m.alt {
        bits |= 1;
    }
    if m.control {
        bits |= 2;
    }
    if m.platform {
        bits |= 4;
    }
    if m.shift {
        bits |= 8;
    }
    bits
}

fn cdp_button_name(b: MouseButton) -> &'static str {
    match b {
        MouseButton::Left => "left",
        MouseButton::Middle => "middle",
        MouseButton::Right => "right",
        _ => "none",
    }
}

/// Maps a GPUI key name to `(cdp_key, cdp_code, windows_virtual_key_code)`.
fn map_special_key(key: &str) -> Option<(&'static str, &'static str, i32)> {
    match key {
        "enter" | "return" => Some(("Enter", "Enter", 13)),
        "backspace" => Some(("Backspace", "Backspace", 8)),
        "delete" => Some(("Delete", "Delete", 46)),
        "tab" => Some(("Tab", "Tab", 9)),
        "escape" => Some(("Escape", "Escape", 27)),
        "up" => Some(("ArrowUp", "ArrowUp", 38)),
        "down" => Some(("ArrowDown", "ArrowDown", 40)),
        "left" => Some(("ArrowLeft", "ArrowLeft", 37)),
        "right" => Some(("ArrowRight", "ArrowRight", 39)),
        "home" => Some(("Home", "Home", 36)),
        "end" => Some(("End", "End", 35)),
        "pageup" => Some(("PageUp", "PageUp", 33)),
        "pagedown" => Some(("PageDown", "PageDown", 34)),
        "space" => Some((" ", "Space", 32)),
        _ => None,
    }
}

impl BrowserWindow {
    pub fn new(
        server_host: String,
        client: NodeClient,
        rt: tokio::runtime::Handle,
        initial_url: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_window_activation(window, |_, window, cx| {
            window.set_background_appearance(theme::preferred_window_background());
            cx.notify();
        })
        .detach();
        let init_w = 1360;
        let init_h = 820;
        let (out_tx, mut ev_rx) =
            client.spawn_browser_stream(&rt, init_w, init_h, initial_url.clone());

        let focus_handle = cx.focus_handle();
        let out_submit = out_tx.clone();
        let fh_esc = focus_handle.clone();
        let ws_self = cx.entity().downgrade();
        let ws_esc = cx.entity().downgrade();
        let ws_chg = cx.entity().downgrade();
        let url_input = cx.new(|cx| {
            TextInput::new("Enter URL or search (localhost:3000, https://...)", cx)
                .with_value(initial_url.unwrap_or_default())
                .on_change(move |_, _, cx| {
                    if let Some(ent) = ws_chg.upgrade() {
                        ent.update(cx, |bw, _| bw.url_dirty = true);
                    }
                })
                .on_submit(move |val, window, cx| {
                    let trimmed = val.trim().to_string();
                    if !trimmed.is_empty() {
                        let _ = out_submit.send(BrowserOutbound::Json(
                            json!({ "type": "navigate", "url": trimmed }).to_string(),
                        ));
                    }
                    if let Some(ent) = ws_self.upgrade() {
                        ent.update(cx, |bw, _| bw.url_dirty = false);
                    }
                    fh_esc.focus(window);
                })
                .on_escape(move |window, cx| {
                    if let Some(ent) = ws_esc.upgrade() {
                        ent.update(cx, |bw, cx| {
                            bw.url_dirty = false;
                            let cur = bw.current_url.clone();
                            bw.url_input.update(cx, |ti, cx| ti.set_value(cur, cx));
                            bw.focus_handle.focus(window);
                            cx.notify();
                        });
                    }
                })
        });

        // Release GPU image texture and shut down WebSocket cleanly when BrowserWindow closes.
        let out_drop = out_tx.clone();
        cx.on_release(move |bw, cx| {
            let _ = out_drop.send(BrowserOutbound::Close);
            if let Some(img) = bw.frame.take() {
                cx.defer(move |cx| cx.drop_image(img, None));
            }
        })
        .detach();

        // Latest-frame-wins JPEG decoding slot so screencast never lags or queues unbounded frames.
        let latest_jpeg: Arc<Mutex<Option<Vec<u8>>>> = Arc::new(Mutex::new(None));
        let frame_notify = Arc::new(Notify::new());
        let (img_tx, mut img_rx) = mpsc::unbounded_channel::<Arc<RenderImage>>();
        let (meta_tx, mut meta_rx) = mpsc::unbounded_channel::<BrowserStreamEvent>();

        let latest_for_rx = latest_jpeg.clone();
        let notify_for_rx = frame_notify.clone();
        rt.spawn(async move {
            while let Some(ev) = ev_rx.recv().await {
                match ev {
                    BrowserStreamEvent::Frame(bytes) => {
                        if let Ok(mut guard) = latest_for_rx.lock() {
                            *guard = Some(bytes);
                        }
                        notify_for_rx.notify_one();
                    }
                    other => {
                        if meta_tx.send(other).is_err() {
                            break;
                        }
                    }
                }
            }
        });

        let svg_renderer = cx.svg_renderer();
        let latest_for_dec = latest_jpeg;
        let notify_for_dec = frame_notify;
        let rt_dec = rt.clone();
        rt.spawn(async move {
            loop {
                notify_for_dec.notified().await;
                loop {
                    let bytes = {
                        let Ok(mut guard) = latest_for_dec.lock() else {
                            return;
                        };
                        guard.take()
                    };
                    let Some(jpeg) = bytes else {
                        break;
                    };
                    let svg_r = svg_renderer.clone();
                    let decoded = rt_dec
                        .spawn_blocking(move || {
                            Image::from_bytes(ImageFormat::Jpeg, jpeg)
                                .to_image_data_capped(svg_r, 2048)
                        })
                        .await;
                    if let Ok(Ok(render_img)) = decoded {
                        if img_tx.send(render_img).is_err() {
                            return;
                        }
                    }
                }
            }
        });

        // Apply decoded frames on UI thread and drop previous GPU texture immediately.
        cx.spawn(async move |this, cx| {
            while let Some(render_img) = img_rx.recv().await {
                let ok = this
                    .update(cx, |bw, cx| {
                        if let Some(old) = bw.frame.replace(render_img) {
                            cx.defer(move |cx| cx.drop_image(old, None));
                        }
                        bw.connected = true;
                        bw.status_error = None;
                        cx.notify();
                    })
                    .is_ok();
                if !ok {
                    break;
                }
            }
        })
        .detach();

        // Apply tab/URL state & connection events on UI thread.
        cx.spawn(async move |this, cx| {
            while let Some(ev) = meta_rx.recv().await {
                let ok = this
                    .update(cx, |bw, cx| {
                        match ev {
                            BrowserStreamEvent::Connected => {
                                bw.connected = true;
                                bw.status_error = None;
                            }
                            BrowserStreamEvent::Disconnected(msg) => {
                                bw.connected = false;
                                bw.status_error = Some(msg);
                            }
                            BrowserStreamEvent::State(st) => {
                                bw.connected = st.error.is_empty();
                                bw.status_error = if st.error.is_empty() {
                                    None
                                } else {
                                    Some(st.error)
                                };
                                bw.tabs = st.tabs;
                                bw.active_tab_id = st.active_tab_id;
                                bw.current_title = st.title;
                                if st.width >= 320 && st.height >= 240 {
                                    bw.viewport_w = st.width;
                                    bw.viewport_h = st.height;
                                }
                                if st.url != bw.current_url {
                                    bw.current_url = st.url.clone();
                                    if !bw.url_dirty {
                                        bw.url_input.update(cx, |ti, cx| ti.set_value(st.url, cx));
                                    }
                                }
                            }
                            BrowserStreamEvent::Frame(_) => {}
                        }
                        cx.notify();
                    })
                    .is_ok();
                if !ok {
                    break;
                }
            }
        })
        .detach();

        Self {
            server_host,
            out_tx,
            tabs: Vec::new(),
            active_tab_id: String::new(),
            current_url: String::new(),
            current_title: String::new(),
            viewport_w: init_w,
            viewport_h: init_h,
            canvas_bounds: Rc::new(RefCell::new(Bounds::default())),
            frame: None,
            connected: false,
            status_error: None,
            url_input,
            url_dirty: false,
            focus_handle,
            last_mouse_move: Instant::now() - Duration::from_secs(1),
            last_sent_size: (init_w, init_h),
            last_resize_at: Instant::now() - Duration::from_secs(1),
        }
    }

    pub fn navigate(&mut self, url: &str, cx: &mut Context<Self>) {
        let trimmed = url.trim();
        if trimmed.is_empty() {
            return;
        }
        self.url_dirty = false;
        self.url_input
            .update(cx, |ti, cx| ti.set_value(trimmed.to_string(), cx));
        self.send_json(json!({ "type": "navigate", "url": trimmed }));
    }

    pub fn focus_page(&self, window: &mut Window) {
        self.focus_handle.focus(window);
    }

    fn send_json(&self, val: serde_json::Value) {
        let _ = self.out_tx.send(BrowserOutbound::Json(val.to_string()));
    }

    fn maybe_sync_viewport_size(&mut self) {
        let b = *self.canvas_bounds.borrow();
        let w = (f32::from(b.size.width).round() as i32).clamp(320, 2560);
        let h = (f32::from(b.size.height).round() as i32).clamp(240, 1600);
        if w < 320 || h < 240 {
            return;
        }
        if ((w - self.last_sent_size.0).abs() >= 12 || (h - self.last_sent_size.1).abs() >= 12)
            && self.last_resize_at.elapsed() >= Duration::from_millis(180)
        {
            self.last_sent_size = (w, h);
            self.last_resize_at = Instant::now();
            self.send_json(json!({ "type": "resize", "width": w, "height": h }));
        }
    }

    /// Closes the active browser tab when more than one tab is open; returns `false`
    /// when on the final tab (or disconnected) so the caller can close the window instead.
    pub(crate) fn try_close_active_tab(&mut self) -> bool {
        if can_close_browser_tab(self.tabs.len(), &self.active_tab_id) {
            self.send_json(json!({ "type": "tab_close", "tab_id": self.active_tab_id }));
            true
        } else {
            false
        }
    }

    fn handle_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.url_input.read(cx).focus_handle(cx).is_focused(window) {
            return;
        }
        let ks = &ev.keystroke;
        let key = ks.key.to_ascii_lowercase();
        let mods = ks.modifiers;
        let cmd = mods.control || mods.platform;

        if cmd && !mods.alt && !mods.shift {
            match key.as_str() {
                "l" => {
                    cx.stop_propagation();
                    let fh = self.url_input.read(cx).focus_handle(cx);
                    fh.focus(window);
                    return;
                }
                "t" => {
                    cx.stop_propagation();
                    self.send_json(json!({ "type": "tab_new" }));
                    return;
                }
                "w" => {
                    cx.stop_propagation();
                    self.send_json(json!({ "type": "tab_close", "tab_id": self.active_tab_id }));
                    return;
                }
                "r" => {
                    cx.stop_propagation();
                    self.send_json(json!({ "type": "reload" }));
                    return;
                }
                "v" => {
                    cx.stop_propagation();
                    if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                        if !text.is_empty() {
                            self.send_json(json!({ "type": "paste", "text": text }));
                        }
                    }
                    return;
                }
                _ => {}
            }
        }
        if key == "f5" && !cmd && !mods.alt {
            cx.stop_propagation();
            self.send_json(json!({ "type": "reload" }));
            return;
        }

        let mod_bits = cdp_modifiers(&mods);
        if let Some((cdp_key, cdp_code, vk)) = map_special_key(&key) {
            cx.stop_propagation();
            let text = if cdp_key == "Enter" {
                "\r"
            } else if cdp_key == " " {
                " "
            } else {
                ""
            };
            self.send_json(json!({
                "type": "key",
                "event": "keyDown",
                "key": cdp_key,
                "code": cdp_code,
                "text": text,
                "vk": vk,
                "modifiers": mod_bits,
            }));
            self.send_json(json!({
                "type": "key",
                "event": "keyUp",
                "key": cdp_key,
                "code": cdp_code,
                "vk": vk,
                "modifiers": mod_bits,
            }));
            return;
        }

        // Ctrl+A / C / X / Z etc. sent as rawKeyDown so in-page editing works.
        if cmd && key.len() == 1 {
            let ch = key.chars().next().unwrap();
            let vk = ch.to_ascii_uppercase() as i32;
            cx.stop_propagation();
            self.send_json(json!({
                "type": "key",
                "event": "rawKeyDown",
                "key": key,
                "code": format!("Key{}", ch.to_ascii_uppercase()),
                "vk": vk,
                "modifiers": mod_bits,
            }));
            self.send_json(json!({
                "type": "key",
                "event": "keyUp",
                "key": key,
                "code": format!("Key{}", ch.to_ascii_uppercase()),
                "vk": vk,
                "modifiers": mod_bits,
            }));
            return;
        }

        if let Some(ref kc) = ks.key_char {
            if !kc.is_empty() && !mods.control && !mods.platform && !mods.alt {
                cx.stop_propagation();
                if kc.is_ascii() {
                    let vk = kc.chars().next().map(|c| c.to_ascii_uppercase() as i32).unwrap_or(0);
                    self.send_json(json!({
                        "type": "key",
                        "event": "keyDown",
                        "key": kc,
                        "text": kc,
                        "vk": vk,
                        "modifiers": mod_bits,
                    }));
                    self.send_json(json!({
                        "type": "key",
                        "event": "keyUp",
                        "key": kc,
                        "vk": vk,
                        "modifiers": mod_bits,
                    }));
                } else {
                    // Non-ASCII (e.g. Cyrillic) inserts cleanly via CDP Input.insertText.
                    self.send_json(json!({ "type": "paste", "text": kc }));
                }
            }
        }
    }
}

impl Focusable for BrowserWindow {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for BrowserWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.maybe_sync_viewport_size();
        let bounds_ref = self.canvas_bounds.clone();
        let ui_font = theme::ui_font_family();
        let is_macos_chrome = cfg!(target_os = "macos") && !window.is_fullscreen();
        let window_active = window.is_window_active();

        let tab_bar = div()
            .id("bw-titlebar")
            .h(theme::s(if cfg!(target_os = "macos") { 38.0 } else { 34.0 }))
            .w_full()
            .pl(if is_macos_chrome {
                px(78.0)
            } else {
                theme::s(8.0)
            })
            .pr(theme::s(8.0))
            .bg(theme::bg_rail())
            .border_b_1()
            .border_color(theme::border_subtle())
            .when(!window_active, |el| el.opacity(0.62))
            .flex()
            .items_center()
            .gap(theme::s(4.0))
            .child(
                div()
                    .px(theme::s(7.0))
                    .h(theme::s(22.0))
                    .rounded(theme::s(5.0))
                    .bg(theme::bg_elevated())
                    .border_1()
                    .border_color(theme::border_subtle())
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(theme::s(5.0))
                    .child(icons::icon(icons::GLOBE, 12.5, theme::accent_link()))
                    .child(
                        div()
                            .text_size(theme::st(11.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme::ink_bright())
                            .child(SharedString::from(self.server_host.clone())),
                    ),
            )
            .child(
                div()
                    .id("bw-tabs-scroll")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(theme::s(2.0))
                    .overflow_x_scroll()
                    .children(self.tabs.iter().enumerate().map(|(idx, tab)| {
                        let is_active = tab.active || tab.id == self.active_tab_id;
                        let tid_sel = tab.id.clone();
                        let tid_cls = tab.id.clone();
                        let label = if tab.title.trim().is_empty() {
                            if tab.url.trim().is_empty() {
                                "New Tab".to_string()
                            } else {
                                tab.url.clone()
                            }
                        } else {
                            tab.title.clone()
                        };
                        div()
                            .id(SharedString::from(format!("bw-tab-{idx}")))
                            .h(theme::s(26.0))
                            .max_w(theme::s(220.0))
                            .px(theme::s(8.0))
                            .rounded(theme::s(6.0))
                            .bg(if is_active {
                                theme::bg_canvas()
                            } else {
                                theme::bg_rail()
                            })
                            .border_1()
                            .border_color(if is_active {
                                theme::accent()
                            } else {
                                theme::border_subtle()
                            })
                            .hover(|s| s.bg(theme::bg_elevated()))
                            .cursor_pointer()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(theme::s(6.0))
                            .on_click(cx.listener(move |bw, _, window, cx| {
                                cx.stop_propagation();
                                bw.send_json(json!({ "type": "tab_select", "tab_id": tid_sel }));
                                bw.focus_handle.focus(window);
                            }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_size(theme::st(11.5))
                                    .text_color(if is_active {
                                        theme::ink_bright()
                                    } else {
                                        theme::ink_secondary()
                                    })
                                    .child(SharedString::from(label)),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("bw-tab-x-{idx}")))
                                    .w(theme::s(22.0))
                                    .h(theme::s(22.0))
                                    .rounded(theme::s(4.0))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(|s| s.bg(theme::bg_input()))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(move |bw, _, _, cx| {
                                        cx.stop_propagation();
                                        bw.send_json(
                                            json!({ "type": "tab_close", "tab_id": tid_cls }),
                                        );
                                    }))
                                    .child(icons::icon(icons::CLOSE, 11.0, theme::ink_muted())),
                            )
                    }))
                    .child(
                        div()
                            .id("bw-tab-new")
                            .w(theme::s(24.0))
                            .h(theme::s(24.0))
                            .rounded(theme::s(5.0))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .tab_index(0)
                            .focus(|s| s.shadow(ui::focus_ring_shadow()))
                            .cursor_pointer()
                            .hover(|s| s.bg(theme::bg_elevated()))
                            .tooltip(tooltip::tip("New Tab", Some("Ctrl+T")))
                            .on_click(cx.listener(|bw, _, _, cx| {
                                cx.stop_propagation();
                                bw.send_json(json!({ "type": "tab_new" }));
                            }))
                            .child(icons::icon(icons::ADD, 13.0, theme::ink_primary())),
                    )
                    // Empty trailing titlebar drag / double-click zoom spacer (never intercepts tab clicks).
                    .child(
                        div()
                            .id("bw-titlebar-drag-spacer")
                            .flex_1()
                            .min_w(theme::s(24.0))
                            .h_full()
                            .when(cfg!(target_os = "macos"), |el| {
                                el.window_control_area(gpui::WindowControlArea::Drag)
                                    .on_mouse_down(MouseButton::Left, |ev, window, _| {
                                        if ev.click_count == 2 {
                                            window.titlebar_double_click();
                                        }
                                    })
                            }),
                    ),
            )
            .child(
                div()
                    .px(theme::s(7.0))
                    .h(theme::s(20.0))
                    .rounded(theme::s(10.0))
                    .bg(theme::bg_canvas())
                    .border_1()
                    .border_color(theme::border_subtle())
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(theme::s(5.0))
                    .child(
                        div()
                            .w(theme::s(6.0))
                            .h(theme::s(6.0))
                            .rounded(theme::s(3.0))
                            .bg(if self.connected {
                                theme::ready()
                            } else {
                                theme::waiting()
                            }),
                    )
                    .child(
                        div()
                            .font_family(theme::mono_font_family())
                            .text_size(theme::st(10.0))
                            .text_color(if self.connected {
                                theme::ink_primary()
                            } else {
                                theme::waiting()
                            })
                            .child(if self.connected { "LIVE" } else { "CONNECTING" }),
                    ),
            );

        let nav_bar = div()
            .h(theme::s(38.0))
            .w_full()
            .px(theme::s(8.0))
            .bg(theme::bg_canvas())
            .border_b_1()
            .border_color(theme::border_subtle())
            .flex()
            .items_center()
            .gap(theme::s(4.0))
            .child(
                div()
                    .id("bw-back")
                    .w(theme::s(26.0))
                    .h(theme::s(26.0))
                    .rounded(theme::s(6.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .tab_index(0)
                    .focus(|s| s.shadow(ui::focus_ring_shadow()))
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::bg_elevated()))
                    .tooltip(tooltip::tip("Back", None))
                    .on_click(cx.listener(|bw, _, _, cx| {
                        cx.stop_propagation();
                        bw.send_json(json!({ "type": "back" }));
                    }))
                    .child(icons::icon(icons::ARROW_LEFT, 13.5, theme::ink_primary())),
            )
            .child(
                div()
                    .id("bw-fwd")
                    .w(theme::s(26.0))
                    .h(theme::s(26.0))
                    .rounded(theme::s(6.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .tab_index(0)
                    .focus(|s| s.shadow(ui::focus_ring_shadow()))
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::bg_elevated()))
                    .tooltip(tooltip::tip("Forward", None))
                    .on_click(cx.listener(|bw, _, _, cx| {
                        cx.stop_propagation();
                        bw.send_json(json!({ "type": "forward" }));
                    }))
                    .child(icons::icon(icons::ARROW_RIGHT, 13.5, theme::ink_primary())),
            )
            .child(
                div()
                    .id("bw-reload")
                    .w(theme::s(26.0))
                    .h(theme::s(26.0))
                    .rounded(theme::s(6.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .tab_index(0)
                    .focus(|s| s.shadow(ui::focus_ring_shadow()))
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::bg_elevated()))
                    .tooltip(tooltip::tip("Reload", Some("Ctrl+R")))
                    .on_click(cx.listener(|bw, _, _, cx| {
                        cx.stop_propagation();
                        bw.send_json(json!({ "type": "reload" }));
                    }))
                    .child(icons::icon(icons::REFRESH, 13.0, theme::ink_primary())),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(theme::s(28.0))
                    .child(self.url_input.clone()),
            );

        let viewport = div()
            .id("bw-viewport")
            .relative()
            .flex_1()
            .size_full()
            .min_h_0()
            .bg(theme::bg_canvas())
            .overflow_hidden()
            .cursor_default()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|bw, ev: &MouseDownEvent, window, _| {
                    bw.focus_handle.focus(window);
                    let b = *bw.canvas_bounds.borrow();
                    if let Some((x, y)) = map_point_to_cdp(ev.position, b, bw.viewport_w, bw.viewport_h) {
                        bw.send_json(json!({
                            "type": "mouse",
                            "event": "mousePressed",
                            "x": x,
                            "y": y,
                            "button": "left",
                            "click_count": ev.click_count.max(1),
                            "modifiers": cdp_modifiers(&ev.modifiers),
                        }));
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|bw, ev: &MouseDownEvent, window, _| {
                    bw.focus_handle.focus(window);
                    let b = *bw.canvas_bounds.borrow();
                    if let Some((x, y)) = map_point_to_cdp(ev.position, b, bw.viewport_w, bw.viewport_h) {
                        bw.send_json(json!({
                            "type": "mouse",
                            "event": "mousePressed",
                            "x": x,
                            "y": y,
                            "button": "right",
                            "click_count": 1,
                            "modifiers": cdp_modifiers(&ev.modifiers),
                        }));
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|bw, ev: &MouseDownEvent, window, _| {
                    bw.focus_handle.focus(window);
                    let b = *bw.canvas_bounds.borrow();
                    if let Some((x, y)) = map_point_to_cdp(ev.position, b, bw.viewport_w, bw.viewport_h) {
                        bw.send_json(json!({
                            "type": "mouse",
                            "event": "mousePressed",
                            "x": x,
                            "y": y,
                            "button": "middle",
                            "click_count": 1,
                            "modifiers": cdp_modifiers(&ev.modifiers),
                        }));
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|bw, ev: &MouseUpEvent, _, _| {
                    let b = *bw.canvas_bounds.borrow();
                    if let Some((x, y)) = map_point_to_cdp(ev.position, b, bw.viewport_w, bw.viewport_h) {
                        bw.send_json(json!({
                            "type": "mouse",
                            "event": "mouseReleased",
                            "x": x,
                            "y": y,
                            "button": cdp_button_name(ev.button),
                            "click_count": ev.click_count.max(1),
                            "modifiers": cdp_modifiers(&ev.modifiers),
                        }));
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|bw, ev: &MouseUpEvent, _, _| {
                    let b = *bw.canvas_bounds.borrow();
                    if let Some((x, y)) = map_point_to_cdp(ev.position, b, bw.viewport_w, bw.viewport_h) {
                        bw.send_json(json!({
                            "type": "mouse",
                            "event": "mouseReleased",
                            "x": x,
                            "y": y,
                            "button": "right",
                            "click_count": 1,
                            "modifiers": cdp_modifiers(&ev.modifiers),
                        }));
                    }
                }),
            )
            .on_mouse_move(cx.listener(|bw, ev: &MouseMoveEvent, _, _| {
                if bw.last_mouse_move.elapsed() < Duration::from_millis(16) {
                    return;
                }
                bw.last_mouse_move = Instant::now();
                let b = *bw.canvas_bounds.borrow();
                if let Some((x, y)) = map_point_to_cdp(ev.position, b, bw.viewport_w, bw.viewport_h) {
                    bw.send_json(json!({
                        "type": "mouse",
                        "event": "mouseMoved",
                        "x": x,
                        "y": y,
                        "button": ev.pressed_button.map(cdp_button_name).unwrap_or("none"),
                        "modifiers": cdp_modifiers(&ev.modifiers),
                    }));
                }
            }))
            .on_scroll_wheel(cx.listener(|bw, ev: &ScrollWheelEvent, _, _| {
                let b = *bw.canvas_bounds.borrow();
                if let Some((x, y)) = map_point_to_cdp(ev.position, b, bw.viewport_w, bw.viewport_h) {
                    let (dx, dy) = match ev.delta {
                        ScrollDelta::Pixels(p) => (-f32::from(p.x) as f64, -f32::from(p.y) as f64),
                        ScrollDelta::Lines(l) => (-(l.x * 48.0) as f64, -(l.y * 48.0) as f64),
                    };
                    bw.send_json(json!({
                        "type": "mouse",
                        "event": "mouseWheel",
                        "x": x,
                        "y": y,
                        "delta_x": dx,
                        "delta_y": dy,
                        "modifiers": cdp_modifiers(&ev.modifiers),
                    }));
                }
            }))
            .child(
                canvas(
                    move |bounds, _, _| {
                        *bounds_ref.borrow_mut() = bounds;
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .when_some(self.frame.clone(), |el, frame| {
                el.child(img(frame).size_full().object_fit(ObjectFit::Contain))
            })
            .when(self.frame.is_none(), |el| {
                let msg = self
                    .status_error
                    .clone()
                    .unwrap_or_else(|| format!("Starting remote Chrome on {}…", self.server_host));
                el.child(
                    div()
                        .size_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(theme::s(10.0))
                        .child(icons::icon(icons::GLOBE, 36.0, theme::bg_watermark()))
                        .child(
                            div()
                                .text_size(theme::st(13.0))
                                .text_color(theme::ink_secondary())
                                .child(SharedString::from(msg)),
                        ),
                )
            });

        div()
            .id("bw-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .size_full()
            .bg(theme::bg_canvas())
            .text_color(theme::ink_primary())
            .font_family(ui_font)
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(tab_bar)
            .child(nav_bar)
            .child(viewport)
    }
}

fn can_close_browser_tab(tab_count: usize, active_tab_id: &str) -> bool {
    tab_count > 1 && !active_tab_id.trim().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, size};

    #[test]
    fn maps_letterboxed_viewport_points_accurately_to_cdp() {
        let bounds = Bounds::new(point(px(10.0), px(20.0)), size(px(1600.0), px(800.0)));
        // 1200x800 image inside 1600x800 box -> 200px left/right letterbox.
        let top_left = map_point_to_cdp(point(px(210.0), px(20.0)), bounds, 1200, 800).unwrap();
        assert!((top_left.0 - 0.0).abs() < 0.5 && (top_left.1 - 0.0).abs() < 0.5);
        let center = map_point_to_cdp(point(px(810.0), px(420.0)), bounds, 1200, 800).unwrap();
        assert!((center.0 - 600.0).abs() < 0.5 && (center.1 - 400.0).abs() < 0.5);
    }

    #[test]
    fn close_tab_action_closes_tab_only_when_multiple_tabs_open() {
        assert!(!can_close_browser_tab(0, ""));
        assert!(!can_close_browser_tab(1, "tab-1"));
        assert!(!can_close_browser_tab(2, "   "));
        assert!(can_close_browser_tab(2, "tab-2"));
    }
}
