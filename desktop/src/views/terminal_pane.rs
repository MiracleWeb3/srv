use gpui::{
    div, prelude::*, App, Context, ExternalPaths, FocusHandle, Focusable, KeyDownEvent,
    MouseButton, Pixels, ScrollDelta, ScrollWheelEvent, SharedString, Window,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio::runtime::Handle;
use tokio::sync::mpsc;

use crate::client::{NodeClient, SessionInfo, TerminalOutbound, TerminalStreamEvent};
use crate::terminal::clipboard::{self, ClipboardPayload};
use crate::terminal::element::{RowShapeCache, TerminalElement};
use crate::terminal::emulator::{
    self, NetworkLinkStats, PredictionState, TerminalEmulator, TerminalSnapshot,
};
use crate::theme;

pub struct TerminalPane {
    pub server_host: String,
    pub session: SessionInfo,
    client: NodeClient,
    rt: Handle,
    emulator: TerminalEmulator,
    snapshot: Arc<TerminalSnapshot>,
    prediction: PredictionState,
    link_stats: NetworkLinkStats,
    row_cache: Rc<RefCell<RowShapeCache>>,
    pub font_size: Pixels,
    pub font_family: String,
    out_tx: Option<mpsc::UnboundedSender<TerminalOutbound>>,
    pub connected: bool,
    pub exited: bool,
    pub latency_ms: Option<u32>,
    pub status_toast: Option<(String, bool)>,
    pub focus_handle: FocusHandle,
    pending_resize: Arc<Mutex<Option<(usize, usize)>>>,
    resize_tx: mpsc::UnboundedSender<(usize, usize)>,
    pred_sweep_armed: bool,
    predictive_echo: bool,
    terminal_scroll_speed: f32,
    tui_wheel_sensitivity: f32,
    term_scroll_accum: f32,
    tui_scroll_accum: f32,
    on_context_menu: Option<Rc<dyn Fn(gpui::Point<Pixels>, &mut Window, &mut App)>>,
}

impl TerminalPane {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        server_host: String,
        session: SessionInfo,
        client: NodeClient,
        rt: Handle,
        font_size: Pixels,
        font_family: String,
        predictive_echo: bool,
        terminal_scroll_speed: f32,
        tui_wheel_sensitivity: f32,
        cx: &mut Context<Self>,
    ) -> Self {
        let cols = if session.cols >= 20 { session.cols } else { 100 };
        let rows = if session.rows >= 6 { session.rows } else { 32 };
        let mut emulator = TerminalEmulator::new(cols, rows);
        let snapshot = Arc::new(emulator.snapshot());
        let focus_handle = cx.focus_handle();
        let (resize_tx, mut resize_rx) = mpsc::unbounded_channel::<(usize, usize)>();

        let mut pane = Self {
            server_host,
            session,
            client,
            rt,
            emulator,
            snapshot,
            prediction: PredictionState::default(),
            link_stats: NetworkLinkStats::default(),
            row_cache: Rc::new(RefCell::new(RowShapeCache::default())),
            font_size,
            font_family,
            out_tx: None,
            connected: false,
            exited: false,
            latency_ms: None,
            status_toast: None,
            focus_handle,
            pending_resize: Arc::new(Mutex::new(None)),
            resize_tx,
            pred_sweep_armed: false,
            predictive_echo,
            terminal_scroll_speed: terminal_scroll_speed.clamp(0.25, 3.0),
            tui_wheel_sensitivity: tui_wheel_sensitivity.clamp(0.25, 3.0),
            term_scroll_accum: 0.0,
            tui_scroll_accum: 0.0,
            on_context_menu: None,
        };

        pane.connect_stream(cx);

        // Debounced resize worker so window drags never spam HTTP resize calls.
        let resize_client = pane.client.clone();
        let resize_sid = pane.session.id.clone();
        let resize_rt = pane.rt.clone();
        cx.spawn(async move |this, cx| {
            while let Some(mut target) = resize_rx.recv().await {
                // Coalesce burst resize events over 60ms.
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(60))
                    .await;
                while let Ok(newer) = resize_rx.try_recv() {
                    target = newer;
                }
                let (c, r) = target;
                let changed = this
                    .update(cx, |pane, cx| {
                        let c_changed = pane.emulator.resize(c, r);
                        if c_changed {
                            pane.snapshot = Arc::new(pane.emulator.snapshot());
                            cx.notify();
                        }
                        c_changed
                    })
                    .unwrap_or(false);
                if changed {
                    let client = resize_client.clone();
                    let sid = resize_sid.clone();
                    resize_rt.spawn(async move {
                        let _ = client.resize_session(&sid, c, r).await;
                    });
                }
            }
        })
        .detach();

        pane
    }

    pub fn set_on_context_menu(
        &mut self,
        cb: impl Fn(gpui::Point<Pixels>, &mut Window, &mut App) + 'static,
    ) {
        self.on_context_menu = Some(Rc::new(cb));
    }

    pub fn copy_screen(&mut self, cx: &mut Context<Self>) {
        let text = self.snapshot.plain_lines().join("\n");
        let _ = clipboard::write_clipboard_text(text.trim_end());
        self.set_toast("Copied terminal view".into(), false, cx);
    }

    pub fn send_ctrl_c(&mut self, cx: &mut Context<Self>) {
        self.prediction.reset();
        self.send_raw_bytes(vec![0x03]);
        self.set_toast("Sent Ctrl+C".into(), false, cx);
    }

    pub fn clear_redraw(&mut self, cx: &mut Context<Self>) {
        self.prediction.reset();
        self.send_raw_bytes(vec![0x0c]);
        self.set_toast("Redrawn terminal".into(), false, cx);
    }

    pub fn set_font(&mut self, size: Pixels, family: String, cx: &mut Context<Self>) {
        if self.font_size != size || self.font_family != family {
            self.font_size = size;
            self.font_family = family;
            self.row_cache.borrow_mut().invalidate();
            cx.notify();
        }
    }

    pub fn refresh_theme(&mut self, cx: &mut Context<Self>) {
        self.snapshot = Arc::new(self.emulator.snapshot());
        self.row_cache.borrow_mut().invalidate();
        cx.notify();
    }

    pub fn set_predictive_echo(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.predictive_echo != enabled {
            self.predictive_echo = enabled;
            if !enabled {
                self.prediction.reset();
            }
            cx.notify();
        }
    }

    pub fn set_scroll_speeds(&mut self, terminal_scroll_speed: f32, tui_wheel_sensitivity: f32) {
        self.terminal_scroll_speed = terminal_scroll_speed.clamp(0.25, 3.0);
        self.tui_wheel_sensitivity = tui_wheel_sensitivity.clamp(0.25, 3.0);
    }

    fn arm_prediction_sweep(&mut self, cx: &mut Context<Self>) {
        if self.pred_sweep_armed {
            return;
        }
        self.pred_sweep_armed = true;
        let delay_ms = self.link_stats.prediction_timeout_ms() + 150;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(delay_ms))
                .await;
            let _ = this.update(cx, |pane, cx| {
                pane.pred_sweep_armed = false;
                if pane.prediction.is_active() {
                    pane.prediction
                        .reconcile(&pane.snapshot, &mut pane.link_stats);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn update_session_meta(&mut self, info: SessionInfo, cx: &mut Context<Self>) {
        let changed = self.session.name != info.name
            || self.session.dir != info.dir
            || self.session.agent != info.agent
            || self.session.waiting != info.waiting
            || self.session.exited != info.exited
            || self.session.read_only != info.read_only;
        self.session = info;
        if self.session.exited {
            self.exited = true;
        }
        if changed {
            cx.notify();
        }
    }

    fn connect_stream(&mut self, cx: &mut Context<Self>) {
        if let Some(prev) = self.out_tx.take() {
            let _ = prev.send(TerminalOutbound::Close);
        }
        let (out_tx, mut ev_rx) = self
            .client
            .spawn_terminal_stream(&self.rt, self.session.id.clone());
        self.out_tx = Some(out_tx);
        self.connected = false;

        cx.spawn(async move |this, cx| {
            while let Some(first_ev) = ev_rx.recv().await {
                // Coalesce burst WebSocket frames into a single snapshot & GPU paint.
                let mut batch = Vec::with_capacity(8);
                batch.push(first_ev);
                while batch.len() < 64 {
                    match ev_rx.try_recv() {
                        Ok(more) => batch.push(more),
                        Err(_) => break,
                    }
                }
                let alive = this.update(cx, |pane, cx| {
                    let mut got_frame = false;
                    let mut dirty = false;
                    for ev in batch {
                        match ev {
                            TerminalStreamEvent::Connected => {
                                if !pane.connected {
                                    dirty = true;
                                }
                                pane.connected = true;
                                if pane.status_toast.as_ref().map(|(_, e)| *e).unwrap_or(false) {
                                    pane.status_toast = None;
                                    dirty = true;
                                }
                            }
                            TerminalStreamEvent::LatencyMs(ms) => {
                                pane.link_stats.observe_rtt(ms);
                                if pane.latency_ms != Some(ms) {
                                    pane.latency_ms = Some(ms);
                                    dirty = true;
                                }
                            }
                            TerminalStreamEvent::Frame(frame) => {
                                got_frame = true;
                                dirty = true;
                                pane.connected = true;
                                if pane.status_toast.as_ref().map(|(_, e)| *e).unwrap_or(false) {
                                    pane.status_toast = None;
                                }
                                if frame.cols >= 20 && frame.rows >= 6 {
                                    pane.emulator.resize(frame.cols, frame.rows);
                                }
                                if !frame.data.is_empty() {
                                    pane.emulator.feed_bytes(frame.data.as_bytes());
                                }
                                if !frame.clipboard.is_empty() {
                                    let clip = frame.clipboard;
                                    std::thread::spawn(move || {
                                        let _ = clipboard::write_clipboard_text(&clip);
                                    });
                                }
                                if frame.exited {
                                    pane.exited = true;
                                }
                            }
                            TerminalStreamEvent::Disconnected(reason) => {
                                if pane.connected {
                                    dirty = true;
                                }
                                pane.connected = false;
                                if !pane.exited && reason != "closed" && reason != "reconnecting" {
                                    pane.set_toast(format!("Reconnecting: {reason}"), true, cx);
                                    dirty = true;
                                }
                            }
                        }
                    }
                    if got_frame {
                        pane.snapshot = Arc::new(pane.emulator.snapshot());
                        pane.prediction
                            .reconcile(&pane.snapshot, &mut pane.link_stats);
                    }
                    if dirty {
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn reconnect(&mut self, cx: &mut Context<Self>) {
        self.status_toast = Some(("Reconnecting...".into(), false));
        self.connect_stream(cx);
        cx.notify();
    }

    pub fn send_raw_bytes(&mut self, bytes: Vec<u8>) {
        if bytes.is_empty() || self.session.read_only {
            return;
        }
        self.emulator.scroll_to_bottom();
        if let Some(ref tx) = self.out_tx {
            let _ = tx.send(TerminalOutbound::RawBytes(bytes));
        }
    }

    pub fn send_text_and_enter(&mut self, text: &str) {
        let mut bytes = clipboard::format_paste_bytes(text, self.emulator.bracketed_paste());
        bytes.push(b'\r');
        self.send_raw_bytes(bytes);
    }

    pub fn insert_path(&mut self, path: &str, cx: &mut Context<Self>) {
        let quoted = if path.contains(' ') {
            format!("'{path}' ")
        } else {
            format!("{path} ")
        };
        self.send_raw_bytes(quoted.into_bytes());
        self.set_toast(format!("Inserted {}", path), false, cx);
    }

    pub fn set_toast(&mut self, msg: String, is_err: bool, cx: &mut Context<Self>) {
        self.status_toast = Some((msg.clone(), is_err));
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(4))
                .await;
            let _ = this.update(cx, |pane, cx| {
                if pane
                    .status_toast
                    .as_ref()
                    .map(|(m, _)| m == &msg)
                    .unwrap_or(false)
                {
                    pane.status_toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Reads system clipboard on a background tokio task:
    /// - Image -> fast PNG encode -> POST `/api/sessions/{id}/png` -> sends path into terminal via binary WS!
    /// - Text -> bracketed paste straight into terminal at 0ms latency!
    pub fn paste_from_clipboard(&mut self, cx: &mut Context<Self>) {
        if self.session.read_only {
            self.set_toast("Session is read-only".into(), true, cx);
            return;
        }
        let client = self.client.clone();
        let sid = self.session.id.clone();
        let bracketed = self.emulator.bracketed_paste();
        let out_tx = self.out_tx.clone();
        let rt = self.rt.clone();
        let (res_tx, res_rx) = tokio::sync::oneshot::channel::<Result<Option<String>, String>>();

        rt.spawn(async move {
            let started = Instant::now();
            let payload = tokio::task::spawn_blocking(clipboard::read_clipboard)
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));

            match payload {
                Ok(ClipboardPayload::Image {
                    png_bytes,
                    width,
                    height,
                }) => {
                    let kb = (png_bytes.len() + 1023) / 1024;
                    match client.upload_image(&sid, png_bytes, "image/png").await {
                        Ok(remote_path) => {
                            let ms = started.elapsed().as_millis();
                            if let Some(tx) = out_tx {
                                let insert = format!("{remote_path} ");
                                let _ = tx.send(TerminalOutbound::RawBytes(insert.into_bytes()));
                            }
                            let _ = res_tx.send(Ok(Some(format!(
                                "Uploaded {kb} KB ({width}x{height}) in {ms} ms"
                            ))));
                        }
                        Err(e) => {
                            let _ = res_tx.send(Err(format!("Image upload failed: {e}")));
                        }
                    }
                }
                Ok(ClipboardPayload::Text(text)) => {
                    if let Some(tx) = out_tx {
                        let bytes = clipboard::format_paste_bytes(&text, bracketed);
                        let _ = tx.send(TerminalOutbound::RawBytes(bytes));
                    }
                    let _ = res_tx.send(Ok(None));
                }
                Ok(ClipboardPayload::Empty) => {
                    let _ = res_tx.send(Ok(Some("Clipboard is empty".into())));
                }
                Err(e) => {
                    let _ = res_tx.send(Err(format!("Clipboard error: {e}")));
                }
            }
        });

        cx.spawn(async move |this, cx| {
            if let Ok(result) = res_rx.await {
                let _ = this.update(cx, |pane, cx| match result {
                    Ok(Some(msg)) => pane.set_toast(msg, false, cx),
                    Ok(None) => {}
                    Err(err) => pane.set_toast(err, true, cx),
                });
            }
        })
        .detach();
    }

    pub fn handle_dropped_paths(&mut self, paths: &ExternalPaths, cx: &mut Context<Self>) {
        if self.session.read_only || paths.paths().is_empty() {
            return;
        }
        let files: Vec<std::path::PathBuf> = paths.paths().to_vec();
        let client = self.client.clone();
        let sid = self.session.id.clone();
        let dir = self.session.dir.clone();
        let out_tx = self.out_tx.clone();
        let rt = self.rt.clone();
        let (res_tx, res_rx) = tokio::sync::oneshot::channel::<Result<String, String>>();

        self.set_toast(format!("Uploading {} file(s)...", files.len()), false, cx);

        rt.spawn(async move {
            let started = Instant::now();
            let mut uploaded_paths = Vec::new();
            let mut total_bytes = 0usize;

            for path in files {
                let bytes = match tokio::fs::read(&path).await {
                    Ok(b) => b,
                    Err(e) => {
                        let _ = res_tx.send(Err(format!("Read {}: {e}", path.display())));
                        return;
                    }
                };
                total_bytes += bytes.len();
                let remote_path = if let Some(mime) = clipboard::detect_image_mime(&bytes) {
                    match client.upload_image(&sid, bytes, mime).await {
                        Ok(p) => p,
                        Err(e) => {
                            let _ = res_tx.send(Err(format!("Image upload: {e}")));
                            return;
                        }
                    }
                } else {
                    let name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("upload.bin")
                        .to_string();
                    match client.upload_file(&dir, &name, bytes).await {
                        Ok(resp) => resp.path,
                        Err(e) => {
                            let _ = res_tx.send(Err(format!("File upload {name}: {e}")));
                            return;
                        }
                    }
                };
                uploaded_paths.push(remote_path);
            }

            if let Some(tx) = out_tx {
                let joined = uploaded_paths
                    .iter()
                    .map(|p| {
                        if p.contains(' ') {
                            format!("'{p}'")
                        } else {
                            p.clone()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
                    + " ";
                let _ = tx.send(TerminalOutbound::RawBytes(joined.into_bytes()));
            }
            let kb = (total_bytes + 1023) / 1024;
            let ms = started.elapsed().as_millis();
            let _ = res_tx.send(Ok(format!(
                "Uploaded {} file(s) ({kb} KB) in {ms} ms",
                uploaded_paths.len()
            )));
        });

        cx.spawn(async move |this, cx| {
            if let Ok(result) = res_rx.await {
                let _ = this.update(cx, |pane, cx| match result {
                    Ok(msg) => pane.set_toast(msg, false, cx),
                    Err(err) => pane.set_toast(err, true, cx),
                });
            }
        })
        .detach();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let key = ks.key.to_ascii_lowercase();
        let mods = ks.modifiers;

        // Let workspace-level global shortcuts bubble up untouched.
        if (mods.control || mods.platform)
            && !mods.alt
            && matches!(key.as_str(), "k" | "b" | "d" | "\\" | "n" | "=" | "+" | "-" | "0" | ",")
        {
            return;
        }
        if key == "f1" && !mods.control && !mods.alt && !mods.shift {
            return;
        }
        if (mods.control || mods.platform) && mods.shift && key == "p" {
            return;
        }
        if mods.alt && !mods.control && key == "r" {
            return;
        }

        // Ctrl+V or Ctrl+Shift+V (or Cmd+V): native image/text clipboard paste.
        if (mods.control || mods.platform) && !mods.alt && key == "v" {
            cx.stop_propagation();
            self.paste_from_clipboard(cx);
            return;
        }

        // Ctrl+Shift+C: copy visible terminal screen text.
        if (mods.control || mods.platform) && mods.shift && key == "c" {
            cx.stop_propagation();
            let text = self.snapshot.plain_lines().join("\n");
            let _ = clipboard::write_clipboard_text(text.trim_end());
            self.set_toast("Copied terminal view".into(), false, cx);
            return;
        }

        // Shift+PageUp / Shift+PageDown: local scrollback navigation.
        if mods.shift && key == "pageup" {
            cx.stop_propagation();
            self.emulator.scroll_lines(12);
            self.snapshot = Arc::new(self.emulator.snapshot());
            cx.notify();
            return;
        }
        if mods.shift && key == "pagedown" {
            cx.stop_propagation();
            self.emulator.scroll_lines(-12);
            self.snapshot = Arc::new(self.emulator.snapshot());
            cx.notify();
            return;
        }

        if let Some(bytes) = emulator::encode_keystroke(
            &ks.key,
            ks.key_char.as_deref(),
            mods.control,
            mods.alt,
            mods.shift,
            self.emulator.app_cursor(),
        ) {
            cx.stop_propagation();
            if !self.session.read_only
                && (self.link_stats.should_predict(self.predictive_echo)
                    || self.prediction.is_active())
            {
                if !mods.control && !mods.alt && key == "backspace" {
                    if self.prediction.predict_backspace(&self.snapshot) {
                        self.arm_prediction_sweep(cx);
                        cx.notify();
                    }
                } else if !mods.control && !mods.alt && !mods.platform {
                    let pred_ch = ks
                        .key_char
                        .as_deref()
                        .and_then(|s| {
                            let mut it = s.chars();
                            match (it.next(), it.next()) {
                                (Some(c), None) if !c.is_control() => Some(c),
                                _ => None,
                            }
                        })
                        .or_else(|| {
                            if key == "space" {
                                Some(' ')
                            } else {
                                None
                            }
                        });
                    if let Some(ch) = pred_ch {
                        if self.prediction.predict_char(&self.snapshot, ch) {
                            self.arm_prediction_sweep(cx);
                            cx.notify();
                        }
                    } else {
                        self.prediction.reset();
                    }
                } else {
                    self.prediction.reset();
                }
            }
            self.send_raw_bytes(bytes);
        }
    }

    fn on_scroll_wheel(
        &mut self,
        event: &ScrollWheelEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();

        let notches = scroll_delta_to_notches(event.delta);
        if notches == 0.0 {
            return;
        }

        // 1. Mouse-reporting TUI (Claude Code, OpenCode, Vim, tmux):
        //    1 normalized physical notch emits exactly 1 SGR/X10 wheel event at 1.0 sensitivity.
        if self.emulator.mouse_mode() && !(event.modifiers.shift && !self.emulator.alt_screen()) {
            let ticks = compute_wheel_steps(
                &mut self.tui_scroll_accum,
                notches,
                1.0,
                self.tui_wheel_sensitivity,
                3,
            );
            if ticks == 0 {
                return;
            }
            let scroll_up = ticks > 0;
            let repeat = ticks.unsigned_abs() as usize;
            let (col, row) = self.row_cache.borrow().cell_coords_1based(
                event.position,
                self.snapshot.cols,
                self.snapshot.rows,
            );
            let bytes = emulator::encode_mouse_wheel(
                scroll_up,
                col,
                row,
                self.emulator.sgr_mouse(),
                repeat,
            );
            self.send_raw_bytes(bytes);
            return;
        }

        // 2. Alternate-screen TUI without mouse reporting (less, man, htop):
        //    translate normalized notches to alternate-scroll Up/Down arrow keys.
        if self.emulator.alt_screen() {
            let lines = compute_wheel_steps(
                &mut self.tui_scroll_accum,
                notches,
                3.0,
                self.tui_wheel_sensitivity,
                12,
            );
            if lines == 0 {
                return;
            }
            let bytes = emulator::encode_alt_scroll(
                lines > 0,
                self.emulator.app_cursor(),
                lines.unsigned_abs() as usize,
            );
            self.send_raw_bytes(bytes);
            return;
        }

        // 3. Primary screen (Agy, bash, standard scrollback): scroll local history buffer.
        let lines = compute_wheel_steps(
            &mut self.term_scroll_accum,
            notches,
            3.0,
            self.terminal_scroll_speed,
            24,
        );
        if lines != 0 {
            self.emulator.scroll_lines(lines);
            self.snapshot = Arc::new(self.emulator.snapshot());
            cx.notify();
        }
    }
}

/// Normalizes a GPUI `ScrollDelta` into physical mouse wheel notches (positive = scroll up,
/// negative = scroll down). On Linux X11 GPUI emits `Lines(3.0)` or `Pixels(48.0)` per notch.
pub fn scroll_delta_to_notches(delta: ScrollDelta) -> f32 {
    match delta {
        ScrollDelta::Lines(pt) => pt.y / 3.0,
        ScrollDelta::Pixels(pt) => f32::from(pt.y) / 48.0,
    }
}

/// Accumulates fractional scroll steps and returns signed integer steps clamped to `±max_abs`.
pub fn compute_wheel_steps(
    accum: &mut f32,
    notches: f32,
    units_per_notch: f32,
    sensitivity: f32,
    max_abs: i32,
) -> i32 {
    if notches == 0.0 {
        return 0;
    }
    if (*accum > 0.0 && notches < 0.0) || (*accum < 0.0 && notches > 0.0) {
        *accum = 0.0;
    }
    *accum += notches * units_per_notch * sensitivity.clamp(0.25, 3.0);
    let raw = accum.trunc() as i32;
    if raw != 0 {
        *accum -= raw as f32;
    }
    raw.clamp(-max_abs, max_abs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px};

    #[test]
    fn wheel_normalization_emits_single_tui_event_and_scales_cleanly() {
        // 1 X11 physical notch (Lines(3.0) or Pixels(48.0)) -> 1.0 notch.
        let n_lines = scroll_delta_to_notches(ScrollDelta::Lines(point(0.0, 3.0)));
        let n_px = scroll_delta_to_notches(ScrollDelta::Pixels(point(px(0.0), px(48.0))));
        assert!((n_lines - 1.0).abs() < 1e-6);
        assert!((n_px - 1.0).abs() < 1e-6);

        // Mouse-reporting TUI at 1.0 sensitivity: exactly 1 SGR event per physical notch.
        let mut tui_acc = 0.0;
        assert_eq!(compute_wheel_steps(&mut tui_acc, n_lines, 1.0, 1.0, 3), 1);
        assert_eq!(compute_wheel_steps(&mut tui_acc, -n_px, 1.0, 1.0, 3), -1);

        // 0.5 sensitivity: 1 event every 2 notches.
        let mut half_acc = 0.0;
        assert_eq!(compute_wheel_steps(&mut half_acc, n_lines, 1.0, 0.5, 3), 0);
        assert_eq!(compute_wheel_steps(&mut half_acc, n_lines, 1.0, 0.5, 3), 1);

        // 2.0 sensitivity: 2 events per notch.
        let mut fast_acc = 0.0;
        assert_eq!(compute_wheel_steps(&mut fast_acc, n_lines, 1.0, 2.0, 3), 2);

        // Primary scrollback at 1.0 speed: 3 lines per notch; at 2.0: 6 lines; at 0.5: 1 then 2.
        let mut term_acc = 0.0;
        assert_eq!(compute_wheel_steps(&mut term_acc, n_lines, 3.0, 1.0, 24), 3);
        assert_eq!(compute_wheel_steps(&mut term_acc, n_lines, 3.0, 2.0, 24), 6);
        let mut term_half = 0.0;
        assert_eq!(compute_wheel_steps(&mut term_half, n_lines, 3.0, 0.5, 24), 1);
        assert_eq!(compute_wheel_steps(&mut term_half, n_lines, 3.0, 0.5, 24), 2);
    }
}

impl Drop for TerminalPane {
    fn drop(&mut self) {
        if let Some(tx) = self.out_tx.take() {
            let _ = tx.send(TerminalOutbound::Close);
        }
    }
}

impl Focusable for TerminalPane {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TerminalPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        let resize_tx = self.resize_tx.clone();
        let pending = self.pending_resize.clone();

        let on_resize: Rc<dyn Fn(usize, usize)> = Rc::new(move |cols, rows| {
            if let Ok(mut guard) = pending.lock() {
                if *guard != Some((cols, rows)) {
                    *guard = Some((cols, rows));
                    let _ = resize_tx.send((cols, rows));
                }
            }
        });

        let term_el = TerminalElement::new(
            SharedString::from(format!("term-{}", self.session.id)),
            self.snapshot.clone(),
            self.prediction.clone(),
            self.link_stats.srtt_ms(),
            self.font_size,
            self.font_family.clone(),
            self.row_cache.clone(),
            focused,
            Some(on_resize),
        );

        let scrolled = self.snapshot.display_offset;

        div()
            .id(SharedString::from(format!("pane-{}", self.session.id)))
            .track_focus(&self.focus_handle)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, window, cx| {
                    this.focus_handle.focus(window);
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &gpui::MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.focus_handle.focus(window);
                    if let Some(cb) = this.on_context_menu.clone() {
                        cb(ev.position, window, cx);
                    }
                }),
            )
            .on_key_down(cx.listener(Self::on_key_down))
            .on_scroll_wheel(cx.listener(Self::on_scroll_wheel))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _window, cx| {
                this.handle_dropped_paths(paths, cx);
            }))
            .relative()
            .flex_1()
            .size_full()
            .bg(theme::bg_canvas())
            .overflow_hidden()
            .child(term_el)
            // Scrollback indicator pill (only when scrolled up)
            .when(scrolled > 0, |el| {
                el.child(
                    div()
                        .absolute()
                        .top(theme::s(10.0))
                        .right(theme::s(12.0))
                        .px(theme::s(10.0))
                        .py(theme::s(4.0))
                        .rounded(theme::s(8.0))
                        .bg(theme::bg_surface())
                        .border_1()
                        .border_color(theme::border_widget())
                        .hover(|s| s.bg(theme::bg_elevated()).text_color(theme::ink_bright()))
                        .text_size(theme::st(11.5))
                        .text_color(theme::ink_primary())
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.emulator.scroll_to_bottom();
                                this.snapshot = Arc::new(this.emulator.snapshot());
                                cx.notify();
                            }),
                        )
                        .child(SharedString::from(format!(
                            "↑ {scrolled} lines · Jump to bottom"
                        ))),
                )
            })
            // Floating bottom-right notification toast
            .when_some(self.status_toast.clone(), |el, (msg, is_err)| {
                el.child(
                    div()
                        .absolute()
                        .bottom(theme::s(12.0))
                        .right(theme::s(14.0))
                        .px(theme::s(12.0))
                        .py(theme::s(6.0))
                        .rounded(theme::s(8.0))
                        .bg(if is_err {
                            theme::danger_tint()
                        } else {
                            theme::bg_surface()
                        })
                        .border_1()
                        .border_color(if is_err {
                            theme::danger()
                        } else {
                            theme::border_widget()
                        })
                        .text_size(theme::st(12.0))
                        .text_color(if is_err {
                            theme::danger()
                        } else {
                            theme::ink_primary()
                        })
                        .child(SharedString::from(msg)),
                )
            })
            // Disconnected / Exited overlay pill
            .when(!self.connected || self.exited, |el| {
                el.child(
                    div()
                        .absolute()
                        .top(theme::s(10.0))
                        .left(theme::s(12.0))
                        .px(theme::s(12.0))
                        .py(theme::s(5.0))
                        .rounded(theme::s(8.0))
                        .bg(theme::bg_surface())
                        .border_1()
                        .border_color(if self.exited {
                            theme::border_widget()
                        } else {
                            theme::waiting()
                        })
                        .flex()
                        .items_center()
                        .gap(theme::s(8.0))
                        .text_size(theme::st(12.0))
                        .text_color(theme::ink_primary())
                        .child(SharedString::from(if self.exited {
                            "Session exited"
                        } else {
                            "Connecting stream..."
                        }))
                        .when(!self.exited, |bar| {
                            bar.child(
                                div()
                                    .px(theme::s(8.0))
                                    .py(theme::s(2.0))
                                    .rounded(theme::s(5.0))
                                    .bg(theme::btn_primary_bg())
                                    .hover(|s| s.bg(theme::btn_primary_hover()))
                                    .text_color(theme::btn_primary_fg())
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| this.reconnect(cx)),
                                    )
                                    .child("Retry"),
                            )
                        }),
                )
            })
    }
}
