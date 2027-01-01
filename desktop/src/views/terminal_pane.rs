use gpui::{
    div, prelude::*, px, Animation, AnimationExt, App, Context,
    CursorStyle, ExternalPaths, FocusHandle, Focusable, KeyDownEvent, MouseButton, Pixels,
    ScrollDelta, ScrollWheelEvent, SharedString, Window,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::runtime::Handle;
use tokio::sync::mpsc;

use crate::client::{NodeClient, SessionInfo, TerminalOutbound, TerminalStreamEvent};
use crate::icons;
use crate::motion::{ActivityMeter, SmearCursorState};
use crate::settings::DesktopSettings;
use crate::terminal::clipboard::{self, ClipboardPayload, GpuiClipboardSnapshot};
use crate::terminal::element::{RowShapeCache, TerminalElement};
use crate::terminal::emulator::{
    self, encode_mouse_button, normalize_hotkey, CursorShape, NetworkLinkStats, PredictionState,
    SelectionType, Side, TerminalEmulator, TerminalLink, TerminalLinkKind, TerminalSnapshot,
};
use crate::theme;
use crate::views::ui;

fn parse_cursor_shape(raw: &str) -> Option<CursorShape> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "block" => Some(CursorShape::Block),
        "beam" => Some(CursorShape::Beam),
        "underline" => Some(CursorShape::Underline),
        _ => None,
    }
}

/// Suppresses full-window repaints from +/-1..9 ms RTT jitter on idle pings while
/// updating immediately on real spikes or latency color threshold crossings.
pub fn should_update_displayed_latency(prev: Option<u32>, next: u32) -> bool {
    let Some(p) = prev else {
        return true;
    };
    let bucket = |ms: u32| {
        if ms < 80 {
            0u8
        } else if ms < 180 {
            1
        } else {
            2
        }
    };
    bucket(p) != bucket(next) || p.abs_diff(next) >= 10
}

fn is_code_hint_ext(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "rs" | "go" | "ts" | "tsx" | "js" | "jsx" | "py" | "toml" | "yaml" | "yml" | "json"
            | "md" | "css" | "scss" | "html" | "sh" | "bash" | "zsh" | "sql" | "c" | "h"
            | "cpp" | "hpp" | "java" | "kt" | "swift" | "rb" | "php"
    )
}

pub fn detect_agent_file_hint(snap: &TerminalSnapshot) -> Option<(String, Option<usize>)> {
    let lines = snap.plain_lines();
    let total = lines.len();
    // Skip bottom prompt/status chrome when searching most recent tool activity.
    let end = total.saturating_sub(2).max(total.min(1));
    let start = end.saturating_sub(14);

    let parse_token = |raw: &str| -> Option<(String, Option<usize>)> {
        let mut s = raw.trim().trim_matches(|c: char| {
            matches!(c, '(' | ')' | '[' | ']' | '{' | '}' | '"' | '\'' | '`' | ',' | ';')
        });
        if s.is_empty()
            || s.starts_with("http://")
            || s.starts_with("https://")
            || s.starts_with("file://")
            || s.starts_with('-')
            || s.contains("://")
        {
            return None;
        }
        if let Some(rest) = s.strip_prefix("#L") {
            let _ = rest;
        }
        let mut line_num: Option<usize> = None;
        if let Some((path_part, rest)) = s.rsplit_once(':') {
            if !path_part.is_empty() && !rest.is_empty() {
                let digits: String = rest
                    .split(':')
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if let Ok(n) = digits.parse::<usize>() {
                    if n > 0 && n < 200_000 {
                        s = path_part;
                        line_num = Some(n);
                    }
                }
            }
        }
        if s.contains(' ') || s.len() < 3 || s.len() > 260 {
            return None;
        }
        let fname = s.rsplit('/').next().unwrap_or(s);
        let (_, ext) = fname.rsplit_once('.')?;
        if !is_code_hint_ext(ext) {
            return None;
        }
        Some((s.to_string(), line_num))
    };

    for line in lines[start..end].iter().rev() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let has_tool_verb = trimmed.contains("Read(")
            || trimmed.contains("Edit(")
            || trimmed.contains("Write(")
            || trimmed.contains("Update(")
            || trimmed.contains("View(")
            || trimmed.starts_with("● ")
            || trimmed.starts_with("✓ ")
            || trimmed.starts_with("Reading ")
            || trimmed.starts_with("Editing ")
            || trimmed.starts_with("Updated ")
            || trimmed.starts_with("Read ");
        for tok in trimmed.split_whitespace() {
            if let Some(inner) = tok
                .strip_prefix("Read(")
                .or_else(|| tok.strip_prefix("Edit("))
                .or_else(|| tok.strip_prefix("Write("))
                .or_else(|| tok.strip_prefix("Update("))
                .or_else(|| tok.strip_prefix("View("))
            {
                if let Some(hit) = parse_token(inner) {
                    return Some(hit);
                }
            } else if has_tool_verb {
                if let Some(hit) = parse_token(tok) {
                    return Some(hit);
                }
            } else if tok.contains('/') && tok.contains(':') {
                if let Some(hit) = parse_token(tok) {
                    return Some(hit);
                }
            }
        }
    }
    None
}

/// Returns true when a keystroke belongs to a non-conflicting workbench shortcut
/// and should bubble up to `Workspace` instead of being sent to the remote PTY.
/// Plain `Ctrl+B`/`D`/`W`/`K`/`N` are intentionally NEVER intercepted so tmux, EOF,
/// kill-word, kill-line, and shell history work natively.
pub(crate) fn should_bubble_terminal_shortcut(
    key: &str,
    key_char: Option<&str>,
    ctrl: bool,
    alt: bool,
    shift: bool,
    platform: bool,
) -> bool {
    let lower = key.to_ascii_lowercase();
    let norm = normalize_hotkey(&lower, key_char);

    if emulator::match_tab_hotkey(&lower, key_char, ctrl, alt, shift, platform).is_some() {
        return true;
    }
    if alt && !ctrl && !platform && !shift && matches!(norm, Some('1'..='9' | 'r')) {
        return true;
    }
    if !ctrl && !alt && !shift && !platform && matches!(lower.as_str(), "f1" | "f3" | "f11") {
        return true;
    }
    if (ctrl || platform)
        && shift
        && !alt
        && matches!(norm, Some('p' | 'o' | 'b' | 'd' | 'w' | 'n' | 'm' | 'g' | 'j'))
    {
        return true;
    }
    if (ctrl || platform)
        && !alt
        && (matches!(norm, Some('\\' | '=' | '+' | '-' | '_' | '0' | ')'))
            || (!shift && norm == Some(','))
            || matches!(lower.as_str(), "\\" | "=" | "+" | "-" | "_" | "0" | ")")
            || (!shift && lower == ","))
    {
        return true;
    }
    false
}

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
    pub opened_at: Instant,
    pub seen_in_server_list: bool,
    pub keep_open_on_exit: bool,
    pub latency_ms: Option<u32>,
    pub status_toast: Option<(String, bool, u64, bool)>,
    toast_seq: u64,
    pub focus_handle: FocusHandle,
    pending_resize: Arc<Mutex<Option<(usize, usize)>>>,
    resize_tx: mpsc::UnboundedSender<(usize, usize)>,
    pred_sweep_armed: bool,
    predictive_echo: bool,
    terminal_scroll_speed: f32,
    tui_wheel_sensitivity: f32,
    line_height_mult: f32,
    cursor_shape_override: Option<CursorShape>,
    copy_on_select: bool,
    term_scroll_accum: f32,
    tui_scroll_accum: f32,
    selecting: bool,
    drag_pointer_pos: Option<gpui::Point<Pixels>>,
    drag_autoscroll_armed: bool,
    mouse_button_down: Option<(u8, usize, usize)>,
    last_mouse_cell: Option<(usize, usize)>,
    hovered_link: Option<TerminalLink>,
    link_hover_seq: u64,
    pending_link_click: Option<(usize, usize, TerminalLink)>,
    on_context_menu: Option<Rc<dyn Fn(gpui::Point<Pixels>, Option<TerminalLinkKind>, &mut Window, &mut App)>>,
    on_zoom: Option<Rc<dyn Fn(f32, &mut Window, &mut App)>>,
    on_open_link: Option<Rc<dyn Fn(TerminalLinkKind, bool, &mut Window, &mut App)>>,
    on_exit: Option<Rc<dyn Fn(String, &mut App)>>,
    on_file_hint: Option<Rc<dyn Fn(String, Option<usize>, &mut App)>>,
    on_alert: Option<Rc<dyn Fn(String, Option<String>, &mut App)>>,
    on_user_input: Option<Rc<dyn Fn(String, bool, &mut App)>>,
    on_interrupt: Option<Rc<dyn Fn(&mut App)>>,
    on_close_tab: Option<Box<dyn Fn(&mut Window, &mut App) + 'static>>,
    on_bg_activity: Option<Rc<dyn Fn(&mut App)>>,
    on_toast: Option<Rc<dyn Fn(String, bool, &mut App)>>,
    on_connection_change: Option<Rc<dyn Fn(bool, &mut App)>>,
    saw_initial_frame: bool,
    ever_had_frame: bool,
    stream_gen: u64,
    reconnect_attempt: u32,
    disconnect_reason: Option<String>,
    last_file_hint: Option<String>,
    visible: Arc<AtomicBool>,
    snapshot_dirty: bool,
    follow_agent_code: bool,
    smear: SmearCursorState,
    smooth_cursor: bool,
    activity: ActivityMeter,
    last_bg_activity_ping: Option<Instant>,
    motion_ticking: bool,
    last_motion_tick: Instant,
    paste_in_flight: Option<(u64, Instant)>,
    paste_gen: u64,
}

impl TerminalPane {
    pub fn new(
        server_host: String,
        session: SessionInfo,
        client: NodeClient,
        rt: Handle,
        settings: &DesktopSettings,
        cx: &mut Context<Self>,
    ) -> Self {
        let cols = if session.cols >= 20 { session.cols } else { 100 };
        let rows = if session.rows >= 6 { session.rows } else { 32 };
        let mut emulator = TerminalEmulator::new_with_scrollback(
            cols,
            rows,
            settings.terminal_scrollback,
        );
        let snapshot = emulator.snapshot_arc();
        let focus_handle = cx.focus_handle();
        let (resize_tx, mut resize_rx) = mpsc::unbounded_channel::<(usize, usize)>();

        let pane_key = crate::settings::terminal_pane_settings_key(&server_host, &session.id);
        let ov = settings.pane_settings.get(&pane_key);
        let eff_font_size = ov
            .and_then(|o| o.font_size)
            .unwrap_or(settings.terminal_font_size)
            .clamp(6.0, 24.0);
        let eff_font_family = ov
            .and_then(|o| o.font_family.as_ref())
            .filter(|f| !f.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| settings.terminal_font_family.clone());
        let eff_predictive = ov
            .and_then(|o| o.predictive_echo)
            .unwrap_or(settings.predictive_echo);
        let eff_scroll = ov
            .and_then(|o| o.scroll_speed)
            .unwrap_or(settings.terminal_scroll_speed)
            .clamp(0.25, 3.0);
        let eff_tui_wheel = ov
            .and_then(|o| o.tui_wheel_sensitivity)
            .unwrap_or(settings.tui_wheel_sensitivity)
            .clamp(0.25, 3.0);
        let eff_line_height = ov
            .and_then(|o| o.line_height)
            .unwrap_or(settings.terminal_line_height)
            .clamp(1.00, 1.60);
        let eff_cursor = ov
            .and_then(|o| o.cursor_shape.as_deref())
            .unwrap_or(&settings.terminal_cursor_shape);
        let eff_copy_on_select = ov
            .and_then(|o| o.copy_on_select)
            .unwrap_or(settings.copy_on_select);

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
            font_size: px(eff_font_size),
            font_family: eff_font_family,
            out_tx: None,
            connected: false,
            exited: false,
            opened_at: Instant::now(),
            seen_in_server_list: false,
            keep_open_on_exit: false,
            latency_ms: None,
            status_toast: None,
            toast_seq: 0,
            focus_handle,
            pending_resize: Arc::new(Mutex::new(None)),
            resize_tx,
            pred_sweep_armed: false,
            predictive_echo: eff_predictive,
            terminal_scroll_speed: eff_scroll,
            tui_wheel_sensitivity: eff_tui_wheel,
            line_height_mult: eff_line_height,
            cursor_shape_override: parse_cursor_shape(eff_cursor),
            copy_on_select: eff_copy_on_select,
            term_scroll_accum: 0.0,
            tui_scroll_accum: 0.0,
            selecting: false,
            drag_pointer_pos: None,
            drag_autoscroll_armed: false,
            mouse_button_down: None,
            last_mouse_cell: None,
            hovered_link: None,
            link_hover_seq: 0,
            pending_link_click: None,
            on_context_menu: None,
            on_zoom: None,
            on_open_link: None,
            on_exit: None,
            on_file_hint: None,
            on_alert: None,
            on_user_input: None,
            on_interrupt: None,
            on_close_tab: None,
            on_bg_activity: None,
            on_toast: None,
            on_connection_change: None,
            saw_initial_frame: false,
            ever_had_frame: false,
            stream_gen: 0,
            reconnect_attempt: 0,
            disconnect_reason: None,
            last_file_hint: None,
            visible: Arc::new(AtomicBool::new(true)),
            snapshot_dirty: false,
            follow_agent_code: settings.follow_agent_code,
            smear: SmearCursorState::new(),
            smooth_cursor: settings.smooth_cursor,
            activity: ActivityMeter::new(),
            last_bg_activity_ping: None,
            motion_ticking: false,
            last_motion_tick: Instant::now(),
            paste_in_flight: None,
            paste_gen: 0,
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
                            pane.snapshot = pane.emulator.snapshot_arc();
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

    pub fn visible_flag(&self) -> Arc<AtomicBool> {
        self.visible.clone()
    }

    pub fn activity_energy(&self) -> f32 {
        self.activity.energy()
    }

    pub fn activity_bars(&self) -> [f32; 3] {
        self.activity.bar_heights()
    }

    pub fn activity_phase(&self) -> f32 {
        self.activity.phase()
    }

    /// Extracts up to `max_lines` trailing non-empty trimmed lines from the live terminal snapshot
    /// for Agent Mission Control cards without extra memory or background work.
    pub fn preview_lines(&self, max_lines: usize) -> Vec<String> {
        if max_lines == 0 {
            return Vec::new();
        }
        let mut out: Vec<String> = self
            .snapshot
            .plain_lines()
            .into_iter()
            .rev()
            .filter_map(|line| {
                let trimmed = line.trim_end();
                (!trimmed.trim().is_empty()).then(|| trimmed.to_string())
            })
            .take(max_lines)
            .collect();
        out.reverse();
        out
    }

    fn ensure_motion_ticker(&mut self, cx: &mut Context<Self>) {
        // Only run the 60Hz smear cursor ticker while this pane is actually visible.
        // ActivityMeter decays functionally via Instant and never requires a timer.
        if self.motion_ticking
            || theme::reduced_motion()
            || !self.visible.load(Ordering::Relaxed)
        {
            return;
        }
        self.motion_ticking = true;
        self.last_motion_tick = Instant::now();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let keep_going = this
                    .update(cx, |pane, cx| {
                        if !pane.visible.load(Ordering::Relaxed) {
                            pane.smear = SmearCursorState::new();
                            pane.motion_ticking = false;
                            return false;
                        }
                        if theme::reduced_motion() {
                            pane.activity.reset();
                            pane.smear = SmearCursorState::new();
                            pane.motion_ticking = false;
                            cx.notify();
                            return false;
                        }
                        let dt = pane.last_motion_tick.elapsed().as_secs_f32();
                        pane.last_motion_tick = Instant::now();
                        let animating = pane.smear.step(dt);
                        cx.notify();
                        if !animating {
                            pane.motion_ticking = false;
                            false
                        } else {
                            true
                        }
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn set_on_context_menu(
        &mut self,
        cb: impl Fn(gpui::Point<Pixels>, Option<TerminalLinkKind>, &mut Window, &mut App) + 'static,
    ) {
        self.on_context_menu = Some(Rc::new(cb));
    }

    pub fn set_on_zoom(&mut self, cb: impl Fn(f32, &mut Window, &mut App) + 'static) {
        self.on_zoom = Some(Rc::new(cb));
    }

    pub fn set_on_open_link(
        &mut self,
        cb: impl Fn(TerminalLinkKind, bool, &mut Window, &mut App) + 'static,
    ) {
        self.on_open_link = Some(Rc::new(cb));
    }

    pub fn set_on_exit(&mut self, cb: impl Fn(String, &mut App) + 'static) {
        self.on_exit = Some(Rc::new(cb));
    }

    pub fn set_on_file_hint(&mut self, cb: impl Fn(String, Option<usize>, &mut App) + 'static) {
        self.on_file_hint = Some(Rc::new(cb));
    }

    pub fn set_on_alert(&mut self, cb: impl Fn(String, Option<String>, &mut App) + 'static) {
        self.on_alert = Some(Rc::new(cb));
    }

    pub fn set_on_user_input(&mut self, cb: impl Fn(String, bool, &mut App) + 'static) {
        self.on_user_input = Some(Rc::new(cb));
    }

    pub fn set_on_interrupt(&mut self, cb: impl Fn(&mut App) + 'static) {
        self.on_interrupt = Some(Rc::new(cb));
    }

    pub fn set_on_close_tab(&mut self, cb: impl Fn(&mut Window, &mut App) + 'static) {
        self.on_close_tab = Some(Box::new(cb));
    }

    pub fn set_on_bg_activity(&mut self, cb: impl Fn(&mut App) + 'static) {
        self.on_bg_activity = Some(Rc::new(cb));
    }

    pub fn set_on_toast(&mut self, cb: impl Fn(String, bool, &mut App) + 'static) {
        self.on_toast = Some(Rc::new(cb));
    }

    pub fn set_on_connection_change(&mut self, cb: impl Fn(bool, &mut App) + 'static) {
        self.on_connection_change = Some(Rc::new(cb));
    }

    fn notify_user_input(&self, submitted: bool, cx: &mut App) {
        if let Some(ref cb) = self.on_user_input {
            cb(self.session.id.clone(), submitted, cx);
        }
    }

    pub fn has_selection(&self) -> bool {
        self.emulator.has_selection()
    }

    pub fn copy_selection(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(text) = self.emulator.selected_text() {
            clipboard::copy_text_to_system(text, cx);
            self.set_toast("Copied selection".into(), false, cx);
            true
        } else {
            false
        }
    }

    fn ensure_drag_autoscroll(&mut self, cx: &mut Context<Self>) {
        if self.drag_autoscroll_armed || !self.selecting {
            return;
        }
        self.drag_autoscroll_armed = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(55))
                    .await;
                let keep_going = this
                    .update(cx, |pane, cx| {
                        if !pane.selecting {
                            pane.drag_autoscroll_armed = false;
                            return false;
                        }
                        let Some(pos) = pane.drag_pointer_pos else {
                            pane.drag_autoscroll_armed = false;
                            return false;
                        };
                        let delta = pane.row_cache.borrow().drag_scroll_delta(pos);
                        if delta == 0 {
                            pane.drag_autoscroll_armed = false;
                            return false;
                        }
                        if pane.emulator.alt_screen() && pane.snapshot.display_offset == 0 {
                            pane.drag_autoscroll_armed = false;
                            return false;
                        }
                        pane.emulator.scroll_lines(delta);
                        let (col, raw_row, side) = pane.row_cache.borrow().cell_coords_and_side(
                            pos,
                            pane.snapshot.cols,
                            pane.snapshot.rows,
                        );
                        let row = if delta > 0 {
                            1
                        } else if delta < 0 {
                            pane.snapshot.rows.max(1)
                        } else {
                            raw_row
                        };
                        pane.last_mouse_cell = Some((col, row));
                        pane.emulator.update_selection(col, row, side);
                        pane.snapshot = Arc::new(pane.emulator.snapshot());
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn copy_screen(&mut self, cx: &mut Context<Self>) {
        let text = self.snapshot.plain_lines().join("\n");
        let trimmed = text.trim_end().to_string();
        clipboard::copy_text_to_system(trimmed, cx);
        self.set_toast("Copied terminal view".into(), false, cx);
    }

    pub fn send_ctrl_c(&mut self, cx: &mut Context<Self>) {
        self.prediction.reset();
        if let Some(ref cb) = self.on_interrupt {
            cb(cx);
        }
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

    /// Drops shaped glyph cache and transient snapshot scratch buffers for hidden tabs.
    pub fn clear_render_cache(&mut self) {
        let mut cache = self.row_cache.borrow_mut();
        if !cache.is_empty() {
            cache.clear_entries();
        }
        drop(cache);
        self.emulator.release_cached_rows();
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

    pub fn apply_settings(
        &mut self,
        s: &DesktopSettings,
        theme_changed: bool,
        cx: &mut Context<Self>,
    ) {
        let pane_key = crate::settings::terminal_pane_settings_key(&self.server_host, &self.session.id);
        let ov = s.pane_settings.get(&pane_key);
        let eff_font_size = ov
            .and_then(|o| o.font_size)
            .unwrap_or(s.terminal_font_size)
            .clamp(6.0, 24.0);
        let eff_font_family = ov
            .and_then(|o| o.font_family.as_ref())
            .filter(|f| !f.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| s.terminal_font_family.clone());
        self.set_font(px(eff_font_size), eff_font_family, cx);
        self.set_predictive_echo(
            ov.and_then(|o| o.predictive_echo).unwrap_or(s.predictive_echo),
            cx,
        );
        self.terminal_scroll_speed = ov
            .and_then(|o| o.scroll_speed)
            .unwrap_or(s.terminal_scroll_speed)
            .clamp(0.25, 3.0);
        self.tui_wheel_sensitivity = ov
            .and_then(|o| o.tui_wheel_sensitivity)
            .unwrap_or(s.tui_wheel_sensitivity)
            .clamp(0.25, 3.0);
        let next_lh = ov
            .and_then(|o| o.line_height)
            .unwrap_or(s.terminal_line_height)
            .clamp(1.00, 1.60);
        if (self.line_height_mult - next_lh).abs() > 0.001 {
            self.line_height_mult = next_lh;
            self.row_cache.borrow_mut().invalidate();
            cx.notify();
        }
        let next_cur = parse_cursor_shape(
            ov.and_then(|o| o.cursor_shape.as_deref())
                .unwrap_or(&s.terminal_cursor_shape),
        );
        if self.cursor_shape_override != next_cur {
            self.cursor_shape_override = next_cur;
            cx.notify();
        }
        self.copy_on_select = ov
            .and_then(|o| o.copy_on_select)
            .unwrap_or(s.copy_on_select);
        self.follow_agent_code = s.follow_agent_code;
        if self.smooth_cursor != s.smooth_cursor {
            self.smooth_cursor = s.smooth_cursor;
            if !self.smooth_cursor {
                self.smear = SmearCursorState::new();
            }
            cx.notify();
        }
        if theme::reduced_motion() {
            self.smear = SmearCursorState::new();
            self.activity = ActivityMeter::new();
        }
        if theme_changed {
            self.refresh_theme(cx);
        }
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
                    if pane.prediction.is_active() {
                        pane.arm_prediction_sweep(cx);
                    }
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
        if changed && self.visible.load(Ordering::Relaxed) {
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
        self.saw_initial_frame = false;
        self.disconnect_reason = None;
        self.reconnect_attempt = 0;
        self.stream_gen = self.stream_gen.wrapping_add(1);
        let gen = self.stream_gen;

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
                let mut pending_exit: Option<(String, Rc<dyn Fn(String, &mut App)>)> = None;
                let mut pending_hint: Option<(String, Option<usize>, Rc<dyn Fn(String, Option<usize>, &mut App)>)> = None;
                let mut pending_alert: Option<(String, Option<String>, Rc<dyn Fn(String, Option<String>, &mut App)>)> = None;
                let mut pending_bg_activity: Option<Rc<dyn Fn(&mut App)>> = None;
                let mut pending_conn_change: Option<(bool, Rc<dyn Fn(bool, &mut App)>)> = None;
                let mut stale_stream = false;
                let alive = this.update(cx, |pane, cx| {
                    if pane.stream_gen != gen {
                        stale_stream = true;
                        return;
                    }
                    let mut got_frame = false;
                    let mut got_activity_bytes = false;
                    let mut dirty = false;
                    let mut osc_alert: Option<String> = None;
                    for ev in batch {
                        match ev {
                            TerminalStreamEvent::Connected => {
                                let was_reconnecting = pane.ever_had_frame && pane.reconnect_attempt > 0;
                                if !pane.connected || pane.disconnect_reason.is_some() {
                                    dirty = true;
                                }
                                pane.connected = true;
                                pane.saw_initial_frame = false;
                                pane.disconnect_reason = None;
                                pane.reconnect_attempt = 0;
                                if was_reconnecting {
                                    if let Some(ref cb) = pane.on_connection_change {
                                        pending_conn_change = Some((true, cb.clone()));
                                    }
                                }
                                if pane
                                    .status_toast
                                    .as_ref()
                                    .map(|(_, e, _, _)| *e)
                                    .unwrap_or(false)
                                {
                                    pane.status_toast = None;
                                    dirty = true;
                                }
                            }
                            TerminalStreamEvent::LatencyMs(ms) => {
                                pane.link_stats.observe_rtt(ms);
                                if pane.visible.load(Ordering::Relaxed)
                                    && should_update_displayed_latency(pane.latency_ms, ms)
                                {
                                    pane.latency_ms = Some(ms);
                                    dirty = true;
                                }
                            }
                            TerminalStreamEvent::Frame(frame) => {
                                got_frame = true;
                                dirty = true;
                                pane.connected = true;
                                pane.disconnect_reason = None;
                                pane.reconnect_attempt = 0;
                                if pane
                                    .status_toast
                                    .as_ref()
                                    .map(|(_, e, _, _)| *e)
                                    .unwrap_or(false)
                                {
                                    pane.status_toast = None;
                                }
                                if frame.cols >= 20 && frame.rows >= 6 {
                                    pane.emulator.resize(frame.cols, frame.rows);
                                }
                                if !frame.data.is_empty() {
                                    if !theme::reduced_motion() {
                                        // Pure timestamp-based pulse (zero timers, zero cx.notify on hidden tabs).
                                        pane.activity.pulse(frame.data.len());
                                        got_activity_bytes = true;
                                    }
                                    if pane.saw_initial_frame {
                                        if let Some(msg) =
                                            crate::notifications::extract_osc_notification(&frame.data)
                                        {
                                            osc_alert = Some(msg);
                                        }
                                    }
                                    let clean_wire =
                                        emulator::sanitize_srv_wire_frame(frame.data.as_bytes());
                                    pane.emulator.feed_bytes(&clean_wire);
                                }
                                if !pane.saw_initial_frame {
                                    pane.saw_initial_frame = true;
                                    pane.ever_had_frame = true;
                                    let _ = pane.emulator.take_bell_fired();
                                }
                                if !frame.clipboard.is_empty() {
                                    clipboard::copy_text_to_system(frame.clipboard, cx);
                                    pane.set_toast("Copied to clipboard".into(), false, cx);
                                }
                                if frame.exited && !pane.exited {
                                    pane.exited = true;
                                    // Keep tabs that exited immediately after launch open so the user can read the error output.
                                    if pane.opened_at.elapsed() < Duration::from_secs(5) {
                                        pane.keep_open_on_exit = true;
                                    } else if let Some(cb) = pane.on_exit.clone() {
                                        pending_exit = Some((pane.session.id.clone(), cb));
                                    }
                                }
                            }
                            TerminalStreamEvent::Disconnected(reason) => {
                                if reason == "closed" {
                                    continue;
                                }
                                if pane.connected {
                                    dirty = true;
                                }
                                pane.connected = false;
                                if !pane.exited {
                                    let prev_attempt = pane.reconnect_attempt;
                                    pane.reconnect_attempt = pane.reconnect_attempt.saturating_add(1);
                                    if pane.ever_had_frame && prev_attempt == 0 {
                                        if let Some(ref cb) = pane.on_connection_change {
                                            pending_conn_change = Some((false, cb.clone()));
                                        }
                                    }
                                    if reason != "reconnecting" {
                                        pane.disconnect_reason = Some(reason);
                                    }
                                    dirty = true;
                                }
                            }
                        }
                    }
                    let is_visible = pane.visible.load(Ordering::Relaxed);
                    if got_frame {
                        let bell_fired = pane.emulator.take_bell_fired();
                        if !pane.exited && (bell_fired || osc_alert.is_some()) {
                            if let Some(cb) = pane.on_alert.clone() {
                                pending_alert = Some((pane.session.id.clone(), osc_alert, cb));
                            }
                        }
                        if is_visible {
                            pane.snapshot = pane.emulator.snapshot_arc();
                            pane.snapshot_dirty = false;
                            pane.prediction
                                .reconcile(&pane.snapshot, &mut pane.link_stats);
                            if !pane.exited && pane.follow_agent_code {
                                if let Some(ref cb) = pane.on_file_hint {
                                    if let Some((path, line)) =
                                        detect_agent_file_hint(&pane.snapshot)
                                    {
                                        let key = format!("{path}:{}", line.unwrap_or(0));
                                        if pane.last_file_hint.as_deref() != Some(key.as_str()) {
                                            pane.last_file_hint = Some(key);
                                            pending_hint = Some((path, line, cb.clone()));
                                        }
                                    }
                                }
                            }
                        } else {
                            pane.snapshot_dirty = true;
                            dirty = false;
                            let mut rc = pane.row_cache.borrow_mut();
                            if !rc.is_empty() {
                                rc.clear_entries();
                            }
                            drop(rc);
                            pane.emulator.release_cached_rows();
                            if got_activity_bytes
                                && !theme::reduced_motion()
                                && pane
                                    .last_bg_activity_ping
                                    .map_or(true, |t| t.elapsed() >= Duration::from_millis(125))
                            {
                                pane.last_bg_activity_ping = Some(Instant::now());
                                pending_bg_activity = pane.on_bg_activity.clone();
                            }
                        }
                    }
                    if dirty && is_visible {
                        cx.notify();
                    }
                });
                if stale_stream {
                    break;
                }
                if let Some((online, cb)) = pending_conn_change {
                    let _ = cx.update(|cx| cb(online, cx));
                }
                if let Some(cb) = pending_bg_activity {
                    let _ = cx.update(|app| cb(app));
                }
                if let Some((sid, msg, cb)) = pending_alert {
                    let _ = cx.update(|app| cb(sid, msg, app));
                }
                if let Some((path, line, cb)) = pending_hint {
                    let _ = cx.update(|app| cb(path, line, app));
                }
                if let Some((sid, cb)) = pending_exit {
                    let _ = cx.update(|app| cb(sid, app));
                }
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn reconnect(&mut self, cx: &mut Context<Self>) {
        self.set_toast("Reconnecting...".into(), false, cx);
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
        self.notify_user_input(false, cx);
        self.send_raw_bytes(quoted.into_bytes());
        self.set_toast(format!("Inserted {}", path), false, cx);
    }

    pub fn set_toast(&mut self, msg: String, is_err: bool, cx: &mut Context<Self>) {
        // Forward into the single unified top-center iOS notification stack when hosted in Workspace
        // so terminal toasts never appear in a separate top-right corner.
        if let Some(cb) = self.on_toast.clone() {
            cb(msg, is_err, cx);
            return;
        }
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let seq = self.toast_seq;
        self.status_toast = Some((msg, is_err, seq, false));
        cx.notify();
        let hold = if is_err { 4200 } else { 2800 };
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(hold))
                .await;
            let should_finish = this
                .update(cx, |pane, cx| {
                    if let Some((_, _, s, exiting)) = pane.status_toast.as_mut() {
                        if *s == seq && !*exiting {
                            *exiting = true;
                            cx.notify();
                            return true;
                        }
                    }
                    false
                })
                .unwrap_or(false);
            if should_finish {
                cx.background_executor()
                    .timer(Duration::from_millis(175))
                    .await;
                let _ = this.update(cx, |pane, cx| {
                    if pane
                        .status_toast
                        .as_ref()
                        .map(|(_, _, s, _)| *s == seq)
                        .unwrap_or(false)
                    {
                        pane.status_toast = None;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn dismiss_toast(&mut self, cx: &mut Context<Self>) {
        let Some((_, _, seq, exiting)) = self.status_toast.as_mut() else {
            return;
        };
        if *exiting {
            return;
        }
        let target_seq = *seq;
        *exiting = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(175))
                .await;
            let _ = this.update(cx, |pane, cx| {
                if pane
                    .status_toast
                    .as_ref()
                    .map(|(_, _, s, _)| *s == target_seq)
                    .unwrap_or(false)
                {
                    pane.status_toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Ultra-fast native clipboard paste:
    /// - Text -> instant 0 ms bracketed paste directly onto the live WS.
    /// - Image -> single native GPUI read (no double-read / subprocess stall) -> smart
    ///   compression (<=220 KB 0 ms passthrough, >220 KB/4K shrunk 10x–35x to crisp JPEG)
    ///   -> SHA-256 0 ms repeat cache -> single-RTT `POST /api/sessions/{id}/png?paste=1`.
    pub fn paste_from_clipboard(&mut self, cx: &mut Context<Self>) {
        self.paste_from_clipboard_impl(false, cx);
    }

    fn paste_from_clipboard_impl(&mut self, prefer_primary: bool, cx: &mut Context<Self>) {
        if self.session.read_only {
            self.set_toast("Session is read-only".into(), true, cx);
            return;
        }
        self.notify_user_input(false, cx);

        // Single native GPUI clipboard snapshot (keeps BOTH image and text without discarding images).
        let gpui_clip = if prefer_primary {
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            {
                clipboard::extract_gpui_clipboard(cx.read_from_primary())
                    .or_else(|| clipboard::extract_gpui_clipboard(cx.read_from_clipboard()))
            }
            #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
            {
                clipboard::extract_gpui_clipboard(cx.read_from_clipboard())
            }
        } else {
            clipboard::extract_gpui_clipboard(cx.read_from_clipboard())
        };

        // Fast 0 ms synchronous text paste when OS clipboard clearly holds text.
        if let Some(GpuiClipboardSnapshot::Text(text)) = gpui_clip {
            if let Some(ref tx) = self.out_tx {
                let bytes = clipboard::format_paste_bytes(&text, self.emulator.bracketed_paste());
                let _ = tx.send(TerminalOutbound::RawBytes(bytes));
            }
            return;
        }

        // Single-flight guard prevents key-repeat or impatient retries from spawning duplicate
        // uploads, with a hard 18s watchdog so a wedged OS clipboard/socket can never lock paste.
        if let Some((_, started_at)) = self.paste_in_flight {
            if started_at.elapsed() < Duration::from_secs(18) {
                self.set_toast("Screenshot still uploading…".into(), false, cx);
                return;
            }
        }
        self.paste_gen = self.paste_gen.wrapping_add(1);
        let gen = self.paste_gen;
        self.paste_in_flight = Some((gen, Instant::now()));

        let showed_uploading = matches!(gpui_clip, Some(GpuiClipboardSnapshot::Image { .. }));
        if showed_uploading {
            self.set_toast("Uploading screenshot…".into(), false, cx);
        }

        let client = self.client.clone();
        let server_base = client.base_url().to_string();
        let sid = self.session.id.clone();
        let bracketed = self.emulator.bracketed_paste();
        let out_tx = self.out_tx.clone();
        let rt = self.rt.clone();
        enum PasteEvent {
            Progress(String),
            Done(Result<Option<String>, String>),
        }
        let (ev_tx, mut ev_rx) = tokio::sync::mpsc::unbounded_channel::<PasteEvent>();

        rt.spawn(async move {
            let started = Instant::now();
            let ev_tx_inner = ev_tx.clone();
            let run = async move {
                let payload: Result<ClipboardPayload, String> = match gpui_clip {
                    Some(GpuiClipboardSnapshot::Image { bytes, format }) => {
                        tokio::task::spawn_blocking(move || {
                            clipboard::prepare_encoded_image(bytes, Some(format))
                        })
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| r.map_err(|e| e.to_string()))
                        .map(|prep| ClipboardPayload::Image {
                            bytes: prep.bytes,
                            mime: prep.mime,
                            width: prep.width,
                            height: prep.height,
                            raw_bytes: prep.raw_bytes,
                            sha256: prep.sha256,
                        })
                    }
                    _ => match tokio::time::timeout(
                        Duration::from_secs(4),
                        tokio::task::spawn_blocking(clipboard::read_clipboard_or_primary),
                    )
                    .await
                    {
                        Ok(joined) => joined
                            .map_err(|e| e.to_string())
                            .and_then(|r| r.map_err(|e| e.to_string())),
                        Err(_) => Err("OS clipboard timed out".into()),
                    },
                };

                match payload {
                    Ok(ClipboardPayload::Image {
                        bytes,
                        mime,
                        width,
                        height,
                        raw_bytes,
                        sha256,
                    }) => {
                        let kb = (bytes.len() + 1023) / 1024;
                        if let Some(cached_path) =
                            clipboard::lookup_cached_upload(&server_base, &sha256)
                        {
                            if let Some(tx) = out_tx {
                                let insert = format!("{cached_path} ");
                                let _ = tx.send(TerminalOutbound::RawBytes(insert.into_bytes()));
                            }
                            let ms = started.elapsed().as_millis();
                            return Ok(Some(format!(
                                "Pasted {kb} KB ({width}x{height}, cached) in {ms} ms"
                            )));
                        }

                        if !showed_uploading {
                            let _ = ev_tx_inner
                                .send(PasteEvent::Progress("Uploading screenshot…".into()));
                        }

                        match client
                            .upload_image_with_paste(&sid, bytes.clone(), mime, true)
                            .await
                        {
                            Ok(uploaded) => {
                                let ms = started.elapsed().as_millis();
                                clipboard::remember_cached_upload(
                                    &server_base,
                                    sha256,
                                    uploaded.path.clone(),
                                );
                                if !uploaded.pasted {
                                    if let Some(tx) = out_tx {
                                        let insert = format!("{} ", uploaded.path);
                                        let _ = tx.send(TerminalOutbound::RawBytes(
                                            insert.into_bytes(),
                                        ));
                                    }
                                }
                                let saved_note = if raw_bytes > bytes.len() + 32 * 1024 {
                                    let pct = 100u64.saturating_sub(
                                        ((bytes.len() as u64) * 100) / (raw_bytes.max(1) as u64),
                                    );
                                    format!(", -{pct}%")
                                } else {
                                    String::new()
                                };
                                Ok(Some(format!(
                                    "Pasted {kb} KB ({width}x{height}{saved_note}) in {ms} ms"
                                )))
                            }
                            Err(e) => Err(format!("Image upload failed: {e}")),
                        }
                    }
                    Ok(ClipboardPayload::Text(text)) => {
                        if let Some(tx) = out_tx {
                            let bytes = clipboard::format_paste_bytes(&text, bracketed);
                            let _ = tx.send(TerminalOutbound::RawBytes(bytes));
                        }
                        Ok(None)
                    }
                    Ok(ClipboardPayload::Empty) => Ok(Some("Clipboard is empty".into())),
                    Err(e) => Err(format!("Clipboard error: {e}")),
                }
            };

            let final_res = match tokio::time::timeout(Duration::from_secs(18), run).await {
                Ok(r) => r,
                Err(_) => Err("Image upload timed out (18s)".into()),
            };
            let _ = ev_tx.send(PasteEvent::Done(final_res));
        });

        cx.spawn(async move |this, cx| {
            while let Some(ev) = ev_rx.recv().await {
                match ev {
                    PasteEvent::Progress(msg) => {
                        let _ = this.update(cx, |pane, cx| {
                            if pane.paste_in_flight.is_some_and(|(g, _)| g == gen) {
                                pane.set_toast(msg, false, cx);
                            }
                        });
                    }
                    PasteEvent::Done(res) => {
                        let _ = this.update(cx, |pane, cx| {
                            if pane.paste_in_flight.is_some_and(|(g, _)| g == gen) {
                                pane.paste_in_flight = None;
                            }
                            match res {
                                Ok(Some(msg)) => pane.set_toast(msg, false, cx),
                                Ok(None) => {}
                                Err(err) => pane.set_toast(err, true, cx),
                            }
                        });
                        break;
                    }
                }
            }
            // Safety clear if task exited/dropped without emitting Done.
            let _ = this.update(cx, |pane, _| {
                if pane.paste_in_flight.is_some_and(|(g, _)| g == gen) {
                    pane.paste_in_flight = None;
                }
            });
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
                    let (send_bytes, send_mime) =
                        match tokio::task::spawn_blocking(move || {
                            clipboard::prepare_encoded_image(bytes, None)
                        })
                        .await
                        {
                            Ok(Ok(prep)) => (prep.bytes, prep.mime),
                            _ => {
                                let _ = res_tx.send(Err("Failed to prepare image".into()));
                                return;
                            }
                        };
                    let _ = mime;
                    match client.upload_image(&sid, send_bytes, send_mime).await {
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

    fn clear_stale_resize(&self) {
        if let Ok(mut guard) = self.pending_resize.lock() {
            if guard.is_some_and(|(c, r)| c != self.snapshot.cols || r != self.snapshot.rows) {
                *guard = None;
            }
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.clear_stale_resize();
        let ks = &event.keystroke;
        let key = ks.key.to_ascii_lowercase();
        let mods = ks.modifiers;
        let norm = normalize_hotkey(&key, ks.key_char.as_deref());

        // Bubble ONLY safe non-conflicting workbench shortcuts; keep plain Ctrl+B/D/W/K/N in PTY.
        if should_bubble_terminal_shortcut(
            &key,
            ks.key_char.as_deref(),
            mods.control,
            mods.alt,
            mods.shift,
            mods.platform,
        ) {
            return;
        }

        // Ctrl+V / Ctrl+Shift+V / Cmd+V / Shift+Insert: native image/text clipboard paste.
        // Ignore key-repeat (`event.is_held`) so holding Ctrl+V never triggers duplicate uploads.
        let is_ctrl_paste = (mods.control || mods.platform) && !mods.alt && norm == Some('v');
        let is_shift_insert =
            mods.shift && !mods.control && !mods.alt && !mods.platform && key == "insert";
        if is_ctrl_paste || is_shift_insert {
            cx.stop_propagation();
            if !event.is_held {
                self.paste_from_clipboard_impl(is_shift_insert, cx);
            }
            return;
        }

        // Cmd+C (macOS), Ctrl+Shift+C, or Ctrl+Insert: copy active selection (or visible view).
        if (((mods.platform && !mods.control) || (mods.control && mods.shift))
            && !mods.alt
            && norm == Some('c'))
            || (mods.control && !mods.shift && !mods.alt && !mods.platform && key == "insert")
        {
            cx.stop_propagation();
            if !self.copy_selection(cx) {
                self.copy_screen(cx);
            }
            return;
        }

        // Smart Ctrl+C: when text is selected locally, copy & clear selection; otherwise pass SIGINT (0x03).
        if mods.control && !mods.shift && !mods.alt && !mods.platform && norm == Some('c') {
            if self.copy_selection(cx) {
                cx.stop_propagation();
                self.emulator.clear_selection();
                self.snapshot = self.emulator.snapshot_arc();
                cx.notify();
                return;
            }
        }

        // Never leak unhandled macOS Cmd shortcuts into the remote PTY.
        if mods.platform {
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
            if self.emulator.clear_selection() {
                self.snapshot = self.emulator.snapshot_arc();
                cx.notify();
            }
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
            let is_ctrl_c = bytes.as_slice() == [0x03];
            let submitted = !mods.shift
                && !mods.alt
                && !mods.control
                && !mods.platform
                && matches!(key.as_str(), "enter" | "return");
            if is_ctrl_c {
                if let Some(ref cb) = self.on_interrupt {
                    cb(cx);
                }
            }
            self.notify_user_input(submitted, cx);
            self.send_raw_bytes(bytes);
        }
    }

    fn on_scroll_wheel(
        &mut self,
        event: &ScrollWheelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();

        let notches = scroll_delta_to_notches(event.delta);
        if notches == 0.0 {
            return;
        }

        // Ctrl/Cmd + Wheel zooms THIS pane's font size independently without affecting other panes.
        if (event.modifiers.control || event.modifiers.platform) && !event.modifiers.alt {
            if let Some(cb) = self.on_zoom.clone() {
                let step = if notches > 0.0 { 0.5 } else { -0.5 };
                cb(step, window, cx);
            }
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
            self.notify_user_input(false, cx);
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
            self.notify_user_input(false, cx);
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

    #[test]
    fn detects_agent_file_and_line_hints() {
        let mut emu = TerminalEmulator::new(80, 10);
        emu.feed_bytes("● Edit(desktop/src/views/editor_pane.rs)\r\n  Updated src/lib.rs:42\r\n❯ ".as_bytes());
        let snap = emu.snapshot();
        assert_eq!(
            detect_agent_file_hint(&snap),
            Some(("src/lib.rs".to_string(), Some(42)))
        );
    }

    #[test]
    fn latency_display_suppresses_small_jitter_but_tracks_real_changes() {
        assert!(should_update_displayed_latency(None, 42));
        assert!(!should_update_displayed_latency(Some(42), 45));
        assert!(!should_update_displayed_latency(Some(42), 34));
        assert!(should_update_displayed_latency(Some(42), 52));
        // Crossing color threshold (80ms / 180ms) always updates immediately.
        assert!(should_update_displayed_latency(Some(78), 81));
        assert!(should_update_displayed_latency(Some(179), 182));
    }

    #[test]
    fn terminal_key_passthrough_preserves_pty_ctrl_keys_and_bubbles_safe_shortcuts() {
        // Essential shell / tmux control keys MUST NOT be intercepted.
        for (k, ch) in [("b", "b"), ("d", "d"), ("w", "w"), ("k", "k"), ("n", "n"), ("c", "c")] {
            assert!(
                !should_bubble_terminal_shortcut(k, Some(ch), true, false, false, false),
                "plain Ctrl+{ch} must pass through to remote PTY"
            );
        }

        // Safe Ctrl+Shift workbench shortcuts bubble cleanly (EN + RU layouts).
        for (k, ch) in [
            ("p", "P"),
            ("o", "O"),
            ("b", "B"),
            ("d", "D"),
            ("w", "W"),
            ("n", "N"),
            ("m", "M"),
            ("g", "G"),
            ("j", "J"),
            ("щ", "Щ"), // RU Ctrl+Shift+O
            ("з", "З"), // RU Ctrl+Shift+P
            ("п", "П"), // RU Ctrl+Shift+G
            ("о", "О"), // RU Ctrl+Shift+J
        ] {
            assert!(
                should_bubble_terminal_shortcut(k, Some(ch), true, false, true, false),
                "expected Ctrl+Shift+{ch} to bubble to Workspace"
            );
        }

        // Alt+M (EN, RU ь/Ь, macOS Option+M µ) MUST stay in the terminal (\x1bm) so
        // Antigravity CLI "Send immediately" and Claude Code mode toggles work natively.
        for (k, ch) in [("m", "m"), ("ь", "ь"), ("Ь", "Ь"), ("µ", "µ")] {
            assert!(
                !should_bubble_terminal_shortcut(k, Some(ch), false, true, false, false),
                "Alt+{k} must pass through to remote PTY"
            );
        }

        // Non-conflicting split, settings, zoom, tab, rename, and function keys bubble.
        assert!(should_bubble_terminal_shortcut("\\", Some("\\"), true, false, false, false));
        assert!(should_bubble_terminal_shortcut(",", Some(","), true, false, false, false));
        assert!(should_bubble_terminal_shortcut("=", Some("="), true, false, false, false));
        assert!(should_bubble_terminal_shortcut("-", Some("-"), true, false, false, false));
        assert!(should_bubble_terminal_shortcut("0", Some("0"), true, false, false, false));
        assert!(should_bubble_terminal_shortcut("tab", None, true, false, false, false));
        assert!(should_bubble_terminal_shortcut("tab", None, true, false, true, false));
        assert!(should_bubble_terminal_shortcut("1", Some("1"), false, true, false, false));
        assert!(should_bubble_terminal_shortcut("9", Some("9"), false, true, false, false));
        assert!(should_bubble_terminal_shortcut("r", Some("r"), false, true, false, false));
        assert!(should_bubble_terminal_shortcut("f1", None, false, false, false, false));
        assert!(should_bubble_terminal_shortcut("f3", None, false, false, false, false));
        assert!(should_bubble_terminal_shortcut("f11", None, false, false, false, false));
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
        let was_visible = self.visible.swap(true, Ordering::Relaxed);
        if self.snapshot_dirty {
            self.snapshot = Arc::new(self.emulator.snapshot());
            self.snapshot_dirty = false;
        }
        if !was_visible {
            self.clear_stale_resize();
        }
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

        let link_spans = self
            .hovered_link
            .as_ref()
            .map(|l| l.spans.clone())
            .unwrap_or_default();
        let has_hover_link = !link_spans.is_empty();

        let hovered_link_hint = self
            .hovered_link
            .as_ref()
            .map(|lnk| compact_link_preview(&lnk.kind));
        let link_hover_seq = self.link_hover_seq;

        let (cw, lh) = self
            .row_cache
            .borrow()
            .cell_metrics_px(self.font_size, self.line_height_mult);
        let cursor = self.snapshot.cursor;
        let virt_pred_row =
            if !cursor.visible && self.prediction.is_active() && self.prediction.virtual_mode {
                self.prediction.row
            } else {
                None
            };
        let active_cursor = if self.snapshot.display_offset > 0 {
            None
        } else if cursor.visible {
            let col = self
                .prediction
                .predicted_cursor_col(cursor.col, self.snapshot.cols);
            let shape = if cursor.shape == CursorShape::Hidden {
                CursorShape::Hidden
            } else {
                self.cursor_shape_override.unwrap_or(cursor.shape)
            };
            Some((col, cursor.row, shape))
        } else if let Some(pr) = virt_pred_row {
            let base_col = self
                .snapshot
                .effective_cursor()
                .map(|(c, _, _)| c)
                .unwrap_or(cursor.col);
            let col = self
                .prediction
                .predicted_cursor_col(base_col, self.snapshot.cols);
            Some((col, pr, CursorShape::Block))
        } else if let Some((vc, vr)) = self.snapshot.virtual_cursor {
            let col = self
                .prediction
                .predicted_cursor_col(vc, self.snapshot.cols);
            Some((col, vr, CursorShape::Block))
        } else {
            None
        };

        if let Some((cursor_col, draw_row, draw_shape)) = active_cursor {
            if draw_shape != CursorShape::Hidden {
                let base_x = cw * (cursor_col as f32);
                let base_y = lh * (draw_row as f32);
                let (cx_local, cy_local, cw_cur, ch_cur) = match draw_shape {
                    CursorShape::Beam => (base_x, base_y, 2.5, lh),
                    CursorShape::Underline => (base_x, base_y + lh - 2.5, cw, 2.5),
                    CursorShape::Block | CursorShape::HollowBlock => (base_x, base_y, cw, lh),
                    CursorShape::Hidden => (base_x, base_y, cw, lh),
                };
                let instant =
                    !self.smooth_cursor || theme::reduced_motion() || !focused || !was_visible;
                if self
                    .smear
                    .update_target(cx_local, cy_local, cw_cur, ch_cur, instant)
                {
                    self.ensure_motion_ticker(cx);
                }
            }
        }

        let smear_trail = if self.smooth_cursor
            && !theme::reduced_motion()
            && focused
            && self.snapshot.display_offset == 0
        {
            self.smear.trail()
        } else {
            None
        };

        let term_el = TerminalElement::new(
            SharedString::from(format!("term-{}", self.session.id)),
            self.snapshot.clone(),
            self.prediction.clone(),
            self.link_stats.srtt_ms(),
            self.font_size,
            self.line_height_mult,
            self.cursor_shape_override,
            link_spans,
            self.font_family.clone(),
            self.row_cache.clone(),
            focused,
            Some(on_resize),
        )
        .with_smear_trail(smear_trail);

        let scrolled = self.snapshot.display_offset;

        div()
            .id(SharedString::from(format!("pane-{}", self.session.id)))
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &crate::EditCopy, _, cx| {
                if !this.copy_selection(cx) {
                    this.copy_screen(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &crate::EditPaste, _, cx| {
                this.paste_from_clipboard(cx);
            }))
            .when(has_hover_link, |el| el.cursor(CursorStyle::PointingHand))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &gpui::MouseDownEvent, window, cx| {
                    this.focus_handle.focus(window);
                    this.clear_stale_resize();
                    let (col, row, side) = this.row_cache.borrow().cell_coords_and_side(
                        ev.position,
                        this.snapshot.cols,
                        this.snapshot.rows,
                    );
                    let mod_held = ev.modifiers.control || ev.modifiers.platform;
                    let click_link = if ev.click_count <= 1 {
                        this.snapshot.link_at(col, row)
                    } else {
                        None
                    };
                    let direct_link_click = !mod_held
                        && click_link
                            .as_ref()
                            .map(|l| l.allows_direct_click(this.emulator.mouse_mode()))
                            .unwrap_or(false);

                    if mod_held && click_link.is_some() {
                        this.mouse_button_down = None;
                        this.last_mouse_cell = Some((col, row));
                        this.selecting = false;
                        if this.emulator.clear_selection() {
                            this.snapshot = this.emulator.snapshot_arc();
                        }
                        this.pending_link_click = click_link.map(|l| (col, row, l));
                        cx.notify();
                        return;
                    }

                    if direct_link_click && this.emulator.mouse_mode() && !ev.modifiers.shift {
                        this.mouse_button_down = None;
                        this.last_mouse_cell = Some((col, row));
                        this.selecting = true;
                        this.emulator
                            .start_selection(col, row, side, SelectionType::Simple);
                        this.snapshot = this.emulator.snapshot_arc();
                        this.pending_link_click = click_link.map(|l| (col, row, l));
                        cx.notify();
                        return;
                    }

                    let forward_tui = this.emulator.mouse_mode()
                        && !ev.modifiers.shift
                        && this.snapshot.display_offset == 0;
                    if forward_tui && ev.click_count <= 1 {
                        this.pending_link_click = None;
                        this.mouse_button_down = Some((0, col, row));
                        this.last_mouse_cell = Some((col, row));
                        this.selecting = false;
                        let bytes = encode_mouse_button(
                            0,
                            col,
                            row,
                            true,
                            false,
                            ev.modifiers.shift,
                            ev.modifiers.alt,
                            ev.modifiers.control,
                            this.emulator.sgr_mouse(),
                        );
                        this.send_raw_bytes(bytes);
                    } else {
                        let ty = match ev.click_count {
                            2 => SelectionType::Semantic,
                            n if n >= 3 => SelectionType::Lines,
                            _ => SelectionType::Simple,
                        };
                        this.pending_link_click = if direct_link_click {
                            click_link.map(|l| (col, row, l))
                        } else {
                            None
                        };
                        this.mouse_button_down = None;
                        this.last_mouse_cell = Some((col, row));
                        this.emulator.start_selection(col, row, side, ty);
                        this.selecting = true;
                        this.snapshot = this.emulator.snapshot_arc();
                    }
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, _, cx| {
                let (col, row, side) = this.row_cache.borrow().cell_coords_and_side(
                    ev.position,
                    this.snapshot.cols,
                    this.snapshot.rows,
                );
                if !ev.dragging() {
                    if this.selecting {
                        this.selecting = false;
                        this.drag_pointer_pos = None;
                        if this.copy_on_select && this.emulator.has_selection() {
                            this.copy_selection(cx);
                        }
                        cx.notify();
                    }
                    let mod_held = ev.modifiers.control || ev.modifiers.platform;
                    let mouse_mode = this.emulator.mouse_mode();
                    let candidate = this
                        .snapshot
                        .link_at(col, row)
                        .filter(|lnk| mod_held || lnk.allows_direct_click(mouse_mode));
                    if this.hovered_link != candidate {
                        if candidate.is_some()
                            && this.hovered_link.as_ref().map(|l| &l.kind)
                                != candidate.as_ref().map(|l| &l.kind)
                        {
                            this.link_hover_seq = this.link_hover_seq.wrapping_add(1);
                        }
                        this.hovered_link = candidate;
                        cx.notify();
                    }
                    if this.emulator.mouse_any_motion_mode()
                        && this.snapshot.display_offset == 0
                        && !ev.modifiers.shift
                        && this.last_mouse_cell != Some((col, row))
                    {
                        this.last_mouse_cell = Some((col, row));
                        let bytes = encode_mouse_button(
                            3,
                            col,
                            row,
                            false,
                            true,
                            ev.modifiers.shift,
                            ev.modifiers.alt,
                            ev.modifiers.control,
                            this.emulator.sgr_mouse(),
                        );
                        this.send_raw_bytes(bytes);
                    }
                    return;
                }
                if this
                    .pending_link_click
                    .as_ref()
                    .map(|(dc, dr, lnk)| {
                        !lnk.contains_cell(col, row)
                            || dc.abs_diff(col) > 1
                            || dr.abs_diff(row) > 1
                    })
                    .unwrap_or(false)
                {
                    this.pending_link_click = None;
                }
                if this.selecting {
                    this.drag_pointer_pos = Some(ev.position);
                    this.last_mouse_cell = Some((col, row));
                    this.emulator.update_selection(col, row, side);
                    this.snapshot = Arc::new(this.emulator.snapshot());
                    if this.row_cache.borrow().drag_scroll_delta(ev.position) != 0 {
                        this.ensure_drag_autoscroll(cx);
                    }
                    cx.notify();
                    return;
                }
                if let Some((btn, down_col, down_row)) = this.mouse_button_down {
                    if Some((col, row)) == this.last_mouse_cell {
                        return;
                    }
                    this.last_mouse_cell = Some((col, row));
                    if this.emulator.mouse_drag_mode() && !ev.modifiers.shift {
                        let bytes = encode_mouse_button(
                            btn,
                            col,
                            row,
                            true,
                            true,
                            ev.modifiers.shift,
                            ev.modifiers.alt,
                            ev.modifiers.control,
                            this.emulator.sgr_mouse(),
                        );
                        this.send_raw_bytes(bytes);
                    } else if btn == 0 && (col != down_col || row != down_row) {
                        // Click-only TUI (1000 without 1002/1003): release press cleanly and start local selection.
                        let rel = encode_mouse_button(
                            0,
                            down_col,
                            down_row,
                            false,
                            false,
                            ev.modifiers.shift,
                            ev.modifiers.alt,
                            ev.modifiers.control,
                            this.emulator.sgr_mouse(),
                        );
                        this.send_raw_bytes(rel);
                        this.mouse_button_down = None;
                        this.selecting = true;
                        this.emulator
                            .start_selection(down_col, down_row, Side::Left, SelectionType::Simple);
                        this.emulator.update_selection(col, row, side);
                        this.snapshot = this.emulator.snapshot_arc();
                        cx.notify();
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, ev: &gpui::MouseUpEvent, window, cx| {
                    let (col, row, _) = this.row_cache.borrow().cell_coords_and_side(
                        ev.position,
                        this.snapshot.cols,
                        this.snapshot.rows,
                    );
                    if let Some((dcol, drow, link)) = this.pending_link_click.take() {
                        let within_slop = link.contains_cell(col, row)
                            && dcol.abs_diff(col) <= 1
                            && drow.abs_diff(row) <= 1;
                        if within_slop {
                            this.selecting = false;
                            if this.emulator.clear_selection() {
                                this.snapshot = this.emulator.snapshot_arc();
                            }
                            if let Some(cb) = this.on_open_link.clone() {
                                cb(link.kind, ev.modifiers.shift, window, cx);
                            }
                            cx.notify();
                            return;
                        }
                    }
                    if this.selecting {
                        this.selecting = false;
                        this.drag_pointer_pos = None;
                        if ev.click_count <= 1 && this.last_mouse_cell == Some((col, row)) && !this.emulator.has_selection() {
                            this.emulator.clear_selection();
                            this.snapshot = this.emulator.snapshot_arc();
                        } else if this.copy_on_select && this.emulator.has_selection() {
                            this.copy_selection(cx);
                        }
                        cx.notify();
                    } else if let Some((btn, _, _)) = this.mouse_button_down.take() {
                        let bytes = encode_mouse_button(
                            btn,
                            col,
                            row,
                            false,
                            false,
                            ev.modifiers.shift,
                            ev.modifiers.alt,
                            ev.modifiers.control,
                            this.emulator.sgr_mouse(),
                        );
                        this.send_raw_bytes(bytes);
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.selecting {
                        this.selecting = false;
                        this.drag_pointer_pos = None;
                        if this.copy_on_select && this.emulator.has_selection() {
                            this.copy_selection(cx);
                        }
                        cx.notify();
                    } else {
                        this.mouse_button_down = None;
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, ev: &gpui::MouseDownEvent, window, _cx| {
                    this.focus_handle.focus(window);
                    if this.emulator.mouse_mode()
                        && !ev.modifiers.shift
                        && this.snapshot.display_offset == 0
                    {
                        let (col, row, _) = this.row_cache.borrow().cell_coords_and_side(
                            ev.position,
                            this.snapshot.cols,
                            this.snapshot.rows,
                        );
                        this.mouse_button_down = Some((1, col, row));
                        let bytes = encode_mouse_button(
                            1,
                            col,
                            row,
                            true,
                            false,
                            ev.modifiers.shift,
                            ev.modifiers.alt,
                            ev.modifiers.control,
                            this.emulator.sgr_mouse(),
                        );
                        this.send_raw_bytes(bytes);
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, ev: &gpui::MouseUpEvent, _, _| {
                    if let Some((btn, _, _)) = this.mouse_button_down.take() {
                        let (col, row, _) = this.row_cache.borrow().cell_coords_and_side(
                            ev.position,
                            this.snapshot.cols,
                            this.snapshot.rows,
                        );
                        let bytes = encode_mouse_button(
                            btn,
                            col,
                            row,
                            false,
                            false,
                            ev.modifiers.shift,
                            ev.modifiers.alt,
                            ev.modifiers.control,
                            this.emulator.sgr_mouse(),
                        );
                        this.send_raw_bytes(bytes);
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &gpui::MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.selecting = false;
                    this.focus_handle.focus(window);
                    let (col, row, _) = this.row_cache.borrow().cell_coords_and_side(
                        ev.position,
                        this.snapshot.cols,
                        this.snapshot.rows,
                    );
                    let link_hit = this.snapshot.link_at(col, row).map(|l| l.kind);
                    if let Some(cb) = this.on_context_menu.clone() {
                        cb(ev.position, link_hit, window, cx);
                    }
                }),
            )
            .on_key_down(cx.listener(Self::on_key_down))
            .on_scroll_wheel(cx.listener(Self::on_scroll_wheel))
            .drag_over::<ExternalPaths>(|s, _, _, _| s.border_2().border_color(theme::accent()))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _window, cx| {
                cx.stop_propagation();
                this.handle_dropped_paths(paths, cx);
            }))
            .relative()
            .flex_1()
            .size_full()
            .bg(theme::bg_terminal())
            .overflow_hidden()
            .child(term_el)
            // Apple HIG connection card: shown ONLY during initial connect / snapshot load
            // (live mid-session disconnects render ONLY the non-blocking top-right reconnect pill).
            .when(!self.ever_had_frame && !self.exited, |el| {
                let host_lbl = self.server_host.clone();
                let sess_lbl = self.session.display_title();
                let agent_id = self.session.agent.clone();
                let (brand_bg, brand_fg) = theme::agent_semantic_colors(&agent_id);
                let attempt = self.reconnect_attempt;
                let reason = self.disconnect_reason.clone();
                let title = if self.connected {
                    format!("Loading session from {host_lbl}…")
                } else if attempt > 0 {
                    format!("Reconnecting to {host_lbl} · #{attempt}")
                } else {
                    format!("Connecting to {host_lbl}")
                };
                let dot_color = if reason.is_some() {
                    theme::danger()
                } else {
                    theme::waiting()
                };
                let card_bg = if theme::is_light_theme() {
                    theme::bg_surface()
                } else {
                    theme::bg_elevated()
                };
                let stream_gen = self.stream_gen;
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .px(theme::s(12.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(ui::maybe_animate(
                            div()
                                .id(SharedString::from(format!("term-conn-card-{stream_gen}")))
                                .w(theme::s(344.0))
                                .max_w_full()
                                .rounded(theme::s(16.0))
                                .overflow_hidden()
                                .bg(card_bg)
                                .border_1()
                                .border_color(theme::glass_rim())
                                .shadow(ui::elevation_popover())
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .px(theme::s(12.0))
                                        .py(theme::s(11.0))
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .justify_between()
                                        .gap(theme::s(11.0))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w(theme::s(110.0))
                                                .max_w_full()
                                                .flex()
                                                .items_center()
                                                .gap(theme::s(11.0))
                                                .child(ui::squircle_with_corner_badge(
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
                                                        .child(icons::icon(
                                                            icons::agent_icon(&agent_id),
                                                            19.0,
                                                            brand_fg,
                                                        ))
                                                        .into_any_element(),
                                                    theme::s(12.0),
                                                    px(theme::sf(-2.5)),
                                                    card_bg,
                                                    ui::maybe_animate(
                                                        div()
                                                            .w(theme::s(8.0))
                                                            .h(theme::s(8.0))
                                                            .rounded_full()
                                                            .bg(dot_color),
                                                        SharedString::from(format!(
                                                            "term-conn-dot-{stream_gen}"
                                                        )),
                                                        Animation::new(Duration::from_millis(3800))
                                                            .with_easing(
                                                                crate::motion::finite_pulse(
                                                                    4.0, 0.42, 1.0, 0.85,
                                                                ),
                                                            ),
                                                        |d_el, v| d_el.opacity(v),
                                                    ),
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
                                                                .min_w_0()
                                                                .truncate()
                                                                .text_size(theme::st(13.0))
                                                                .font_weight(
                                                                    gpui::FontWeight::SEMIBOLD,
                                                                )
                                                                .text_color(theme::ink_bright())
                                                                .child(SharedString::from(title)),
                                                        )
                                                        .child(
                                                            div()
                                                                .w_full()
                                                                .min_w_0()
                                                                .truncate()
                                                                .text_size(theme::st(11.5))
                                                                .text_color(theme::ink_secondary())
                                                                .child(SharedString::from(
                                                                    sess_lbl,
                                                                )),
                                                        ),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id("term-conn-retry")
                                                .flex_shrink_0()
                                                .px(theme::s(11.0))
                                                .py(theme::s(5.0))
                                                .rounded_full()
                                                .bg(theme::bg_surface())
                                                .border_1()
                                                .border_color(theme::border_strong())
                                                .hover(|s| {
                                                    s.bg(theme::bg_elevated())
                                                        .border_color(theme::accent_link())
                                                })
                                                .active(|s| s.opacity(0.75))
                                                .whitespace_nowrap()
                                                .text_size(theme::st(11.5))
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(theme::ink_bright())
                                                .cursor_pointer()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.reconnect(cx);
                                                }))
                                                .child("Retry"),
                                        ),
                                )
                                .when_some(reason, |card, err| {
                                    card.child(
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .truncate()
                                            .px(theme::s(12.0))
                                            .pb(theme::s(10.0))
                                            .text_size(theme::st(11.0))
                                            .text_color(theme::waiting())
                                            .child(SharedString::from(err)),
                                    )
                                }),
                            SharedString::from(format!("term-conn-in-{stream_gen}")),
                            Animation::new(Duration::from_millis(200))
                                .with_easing(theme::ease_spring_critically_damped),
                            |c, d| c.opacity(d).mt(px(theme::sf((1.0 - d) * 6.0))),
                        )),
                )
            })
            // Single consolidated top-right overlay stack so status toast, live status/exited chip,
            // Read-Only pill, scrollback pill, and link preview NEVER overlap.
            .when(
                self.status_toast.is_some()
                    || self.exited
                    || (!self.connected && self.ever_had_frame)
                    || self.session.read_only
                    || scrolled > 0
                    || hovered_link_hint.is_some(),
                |el| {
                    let show_live_chip = self.exited || (!self.connected && self.ever_had_frame);
                    let is_read_only = self.session.read_only;
                    let toast_state = self.status_toast.clone();
                    let link_hint = hovered_link_hint;
                    let pill_surface = if theme::is_light_theme() {
                        theme::bg_surface()
                    } else {
                        theme::bg_elevated()
                    };
                    el.child(
                        div()
                            .absolute()
                            .top(theme::s(10.0))
                            .left(theme::s(12.0))
                            .right(theme::s(12.0))
                            .flex()
                            .flex_col()
                            .items_end()
                            .gap(theme::s(6.0))
                            // 1. Floating Apple toast (explicitly sized & occluded so text wraps cleanly
                            //    without Taffy AnimationElement width collapse or clipped shadows)
                            .when_some(toast_state, |stack, (msg, is_err, seq, exiting)| {
                                let accent_col = if is_err {
                                    theme::danger()
                                } else {
                                    theme::ready()
                                };
                                let mut err_border = theme::danger();
                                err_border.a = 0.55;
                                let (title_str, detail_opt) = if is_err {
                                    if let Some((h, d)) = msg.split_once(": ") {
                                        let ht = h.trim();
                                        let dt = d.trim();
                                        if !ht.is_empty() && !dt.is_empty() {
                                            (ht.to_string(), Some(dt.to_string()))
                                        } else {
                                            (msg, None)
                                        }
                                    } else {
                                        (msg, None)
                                    }
                                } else {
                                    (msg, None)
                                };
                                let card = div()
                                    .id(SharedString::from(format!("term-toast-{seq}")))
                                    .when(is_err, |c| c.w(theme::s(336.0)).max_w_full())
                                    .when(!is_err, |c| c.max_w(theme::s(336.0)))
                                    .rounded(theme::s(10.0))
                                    .overflow_hidden()
                                    .occlude()
                                    .bg(pill_surface)
                                    .border_1()
                                    .border_color(if is_err {
                                        err_border
                                    } else {
                                        theme::border_strong()
                                    })
                                    .shadow(ui::elevation_popover())
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.dismiss_toast(cx);
                                        }),
                                    )
                                    .px(theme::s(12.0))
                                    .py(theme::s(if is_err { 9.5 } else { 8.0 }))
                                    .flex()
                                    .items_start()
                                    .gap(theme::s(9.5))
                                    .child(
                                        div()
                                            .w(theme::s(24.0))
                                            .h(theme::s(24.0))
                                            .rounded(theme::s(6.5))
                                            .flex_shrink_0()
                                            .bg(theme::bg_surface())
                                            .border_1()
                                            .border_color(theme::border_subtle())
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(icons::icon(
                                                if is_err {
                                                    icons::CLOSE
                                                } else {
                                                    icons::CHECK
                                                },
                                                12.0,
                                                accent_col,
                                            )),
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
                                                    .text_size(theme::st(12.5))
                                                    .line_height(theme::st(16.5))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(if is_err {
                                                        theme::danger_ink()
                                                    } else {
                                                        theme::ink_bright()
                                                    })
                                                    .child(SharedString::from(title_str)),
                                            )
                                            .when_some(detail_opt, |col, d| {
                                                col.child(
                                                    div()
                                                        .w_full()
                                                        .min_w_0()
                                                        .text_size(theme::st(11.5))
                                                        .line_height(theme::st(15.5))
                                                        .text_color(theme::ink_secondary())
                                                        .child(SharedString::from(d)),
                                                )
                                            }),
                                    )
                                    .when(is_err, |c| {
                                        c.child(
                                            div()
                                                .w(theme::s(18.0))
                                                .h(theme::s(18.0))
                                                .mt(theme::s(1.0))
                                                .rounded_full()
                                                .flex_shrink_0()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .hover(|s| s.bg(theme::danger_tint()))
                                                .child(icons::icon(
                                                    icons::CLOSE,
                                                    10.0,
                                                    theme::ink_muted(),
                                                )),
                                        )
                                    });

                                let toast_el = if theme::reduced_motion() {
                                    if exiting {
                                        card.opacity(0.0).into_any_element()
                                    } else {
                                        card.into_any_element()
                                    }
                                } else if exiting {
                                    card.with_animation(
                                        SharedString::from(format!("term-toast-out-{seq}")),
                                        Animation::new(Duration::from_millis(160))
                                            .with_easing(theme::ease_out_cubic),
                                        |c, d| c.opacity(1.0 - d),
                                    )
                                    .into_any_element()
                                } else {
                                    card.with_animation(
                                        SharedString::from(format!("term-toast-in-{seq}")),
                                        Animation::new(Duration::from_millis(200))
                                            .with_easing(theme::ease_spring_critically_damped),
                                        |c, d| c.opacity(d),
                                    )
                                    .into_any_element()
                                };
                                stack.child(
                                    div()
                                        .when(is_err, |w| w.w(theme::s(360.0)).max_w_full())
                                        .when(!is_err, |w| w.max_w(theme::s(360.0)))
                                        .flex()
                                        .justify_end()
                                        .child(toast_el),
                                )
                            })
                            // 2. Live status / exited / reconnect capsule
                            .when(show_live_chip, |stack| {
                                let is_exited = self.exited;
                                let dot_col = if is_exited {
                                    theme::ink_muted()
                                } else {
                                    theme::waiting()
                                };
                                let label = if is_exited {
                                    "Session exited".to_string()
                                } else if self.reconnect_attempt > 0 {
                                    format!("Reconnecting… #{}", self.reconnect_attempt)
                                } else {
                                    "Reconnecting…".to_string()
                                };
                                stack.child(ui::maybe_animate(
                                    div()
                                        .id("term-live-status-chip")
                                        .max_w_full()
                                        .overflow_hidden()
                                        .rounded_full()
                                        .bg(pill_surface)
                                        .border_1()
                                        .border_color(if is_exited {
                                            theme::glass_rim()
                                        } else {
                                            theme::waiting()
                                        })
                                        .shadow(ui::elevation_card())
                                        .px(theme::s(11.0))
                                        .py(theme::s(5.5))
                                        .flex()
                                        .items_center()
                                        .gap(theme::s(8.0))
                                        .child(
                                            div()
                                                .w(theme::s(7.0))
                                                .h(theme::s(7.0))
                                                .rounded_full()
                                                .flex_shrink_0()
                                                .bg(dot_col),
                                        )
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .whitespace_nowrap()
                                                .text_size(theme::st(12.0))
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(theme::ink_bright())
                                                .child(SharedString::from(label)),
                                        )
                                        .when(!is_exited, |bar| {
                                            bar.child(
                                                div()
                                                    .id("term-chip-retry")
                                                    .flex_shrink_0()
                                                    .px(theme::s(9.0))
                                                    .py(theme::s(2.5))
                                                    .rounded_full()
                                                    .bg(theme::bg_surface())
                                                    .border_1()
                                                    .border_color(theme::border_strong())
                                                    .hover(|s| {
                                                        s.bg(theme::bg_elevated())
                                                            .border_color(theme::accent_link())
                                                    })
                                                    .whitespace_nowrap()
                                                    .text_size(theme::st(11.0))
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(theme::ink_bright())
                                                    .cursor_pointer()
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.reconnect(cx);
                                                        }),
                                                    )
                                                    .child("Retry"),
                                            )
                                        })
                                        .when(is_exited, |bar| {
                                            bar.child(
                                                div()
                                                    .id("term-chip-close-tab")
                                                    .flex_shrink_0()
                                                    .px(theme::s(9.0))
                                                    .py(theme::s(2.5))
                                                    .rounded_full()
                                                    .bg(theme::bg_surface())
                                                    .border_1()
                                                    .border_color(theme::border_strong())
                                                    .hover(|s| {
                                                        s.bg(theme::bg_elevated())
                                                            .border_color(theme::accent_link())
                                                    })
                                                    .whitespace_nowrap()
                                                    .text_size(theme::st(11.0))
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(theme::ink_bright())
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        cx.stop_propagation();
                                                        if let Some(ref cb) = this.on_close_tab {
                                                            cb(window, cx);
                                                        } else if let Some(cb) =
                                                            this.on_exit.clone()
                                                        {
                                                            let sid = this.session.id.clone();
                                                            window.defer(cx, move |_w, cx| {
                                                                cb(sid, cx);
                                                            });
                                                        }
                                                    }))
                                                    .child("Close Tab"),
                                            )
                                        }),
                                    SharedString::from(format!(
                                        "term-chip-in-{}-{}",
                                        self.stream_gen, is_exited
                                    )),
                                    Animation::new(Duration::from_millis(180))
                                        .with_easing(theme::ease_spring_critically_damped),
                                    |c, d| c.opacity(d),
                                ))
                            })
                            // 3. Read-Only session indicator pill
                            .when(is_read_only, |stack| {
                                stack.child(
                                    div()
                                        .id("term-readonly-pill")
                                        .max_w_full()
                                        .overflow_hidden()
                                        .px(theme::s(10.0))
                                        .py(theme::s(4.5))
                                        .rounded_full()
                                        .bg(pill_surface)
                                        .border_1()
                                        .border_color(theme::glass_rim())
                                        .shadow(ui::elevation_card())
                                        .flex()
                                        .items_center()
                                        .gap(theme::s(6.0))
                                        .child(icons::icon(icons::EYE, 12.0, theme::waiting()))
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .whitespace_nowrap()
                                                .text_size(theme::st(11.5))
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(theme::ink_primary())
                                                .child("Read-Only"),
                                        ),
                                )
                            })
                            // 4. Scrollback indicator pill (only when scrolled up)
                            .when(scrolled > 0, |stack| {
                                stack.child(
                                    div()
                                        .id("term-scrollback-pill")
                                        .max_w_full()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .truncate()
                                        .px(theme::s(11.0))
                                        .py(theme::s(4.5))
                                        .rounded_full()
                                        .bg(pill_surface)
                                        .border_1()
                                        .border_color(theme::glass_rim())
                                        .shadow(ui::elevation_card())
                                        .hover(|s| {
                                            s.bg(theme::bg_surface())
                                                .text_color(theme::ink_bright())
                                        })
                                        .text_size(theme::st(11.5))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(theme::ink_primary())
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.emulator.scroll_to_bottom();
                                                this.snapshot = this.emulator.snapshot_arc();
                                                cx.notify();
                                            }),
                                        )
                                        .child(SharedString::from(format!(
                                            "↑ {scrolled} lines · Jump to bottom"
                                        ))),
                                )
                            })
                            // 5. Architectural link preview chip (never covers TUI bottom status bar)
                            .when_some(
                                link_hint,
                                |stack, (icon_svg, crumb, primary_name, is_file)| {
                                    stack.child(
                                        div()
                                            .w_full()
                                            .max_w(theme::s(620.0))
                                            .flex()
                                            .justify_end()
                                            .child(ui::maybe_animate(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "term-link-chip-{link_hover_seq}"
                                                    )))
                                                    .max_w_full()
                                                    .px(theme::s(8.0))
                                                    .py(theme::s(5.0))
                                                    .rounded(theme::s(7.0))
                                                    .bg(theme::bg_surface())
                                                    .border_1()
                                                    .border_color(theme::border_widget())
                                                    .shadow(ui::elevation_popover())
                                                    .flex()
                                                    .items_center()
                                                    .gap(theme::s(7.0))
                                                    .overflow_hidden()
                                                    .child(
                                                        div()
                                                            .w(theme::s(20.0))
                                                            .h(theme::s(20.0))
                                                            .rounded(theme::s(5.0))
                                                            .flex_shrink_0()
                                                            .bg(theme::accent_tint())
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .child(icons::icon(
                                                                icon_svg,
                                                                12.0,
                                                                theme::accent_link(),
                                                            )),
                                                    )
                                                    .child(
                                                        div()
                                                            .min_w_0()
                                                            .overflow_hidden()
                                                            .flex()
                                                            .items_center()
                                                            .when(!crumb.is_empty(), |row| {
                                                                row.child(
                                                                    div()
                                                                        .min_w_0()
                                                                        .truncate()
                                                                        .font_family(
                                                                            theme::mono_font_family(),
                                                                        )
                                                                        .text_size(theme::st(10.5))
                                                                        .text_color(theme::ink_muted())
                                                                        .child(SharedString::from(crumb)),
                                                                )
                                                            })
                                                            .child(
                                                                div()
                                                                    .min_w_0()
                                                                    .truncate()
                                                                    .font_family(theme::mono_font_family())
                                                                    .text_size(theme::st(11.0))
                                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                                    .text_color(theme::ink_bright())
                                                                    .child(SharedString::from(
                                                                        primary_name,
                                                                    )),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .w(px(1.0))
                                                            .h(theme::s(12.0))
                                                            .flex_shrink_0()
                                                            .bg(theme::border_subtle()),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_shrink_0()
                                                            .flex()
                                                            .items_center()
                                                            .gap(theme::s(5.0))
                                                            .child(
                                                                div()
                                                                    .flex_shrink_0()
                                                                    .px(theme::s(5.0))
                                                                    .py(theme::s(1.0))
                                                                    .rounded(theme::s(4.0))
                                                                    .bg(theme::bg_input())
                                                                    .border_1()
                                                                    .border_color(theme::border_subtle())
                                                                    .whitespace_nowrap()
                                                                    .text_size(theme::st(10.5))
                                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                                    .text_color(theme::ink_primary())
                                                                    .child("Click"),
                                                            )
                                                            .child(
                                                                div()
                                                                    .flex_shrink_0()
                                                                    .text_size(theme::st(10.5))
                                                                    .text_color(theme::ink_secondary())
                                                                    .whitespace_nowrap()
                                                                    .child(if is_file {
                                                                        "File View"
                                                                    } else {
                                                                        "Browser"
                                                                    }),
                                                            )
                                                            .when(is_file, |acts| {
                                                                acts.child(
                                                                    div()
                                                                        .w(px(1.0))
                                                                        .h(theme::s(10.0))
                                                                        .flex_shrink_0()
                                                                        .bg(theme::border_subtle()),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .flex_shrink_0()
                                                                        .px(theme::s(5.0))
                                                                        .py(theme::s(1.0))
                                                                        .rounded(theme::s(4.0))
                                                                        .bg(theme::bg_input())
                                                                        .border_1()
                                                                        .border_color(
                                                                            theme::border_subtle(),
                                                                        )
                                                                        .text_size(theme::st(10.5))
                                                                        .font_weight(
                                                                            gpui::FontWeight::MEDIUM,
                                                                        )
                                                                        .text_color(theme::ink_primary())
                                                                        .whitespace_nowrap()
                                                                        .child("⇧Click: PC"),
                                                                )
                                                            }),
                                                    ),
                                                SharedString::from(format!(
                                                    "term-link-in-{link_hover_seq}"
                                                )),
                                                Animation::new(Duration::from_millis(155))
                                                    .with_easing(theme::ease_out_quart),
                                                |c, d| c.opacity(d),
                                            )),
                                    )
                                },
                            ),
                    )
                },
            )
        }
}

/// Formats a hovered link into `(icon_svg, muted_parent_crumb, bright_primary_name, is_file)`
/// so long remote paths never clip the right-side action badges.
fn compact_link_preview(kind: &TerminalLinkKind) -> (&'static str, String, String, bool) {
    match kind {
        TerminalLinkKind::Url(u) => {
            let trimmed = u
                .strip_prefix("https://")
                .or_else(|| u.strip_prefix("http://"))
                .unwrap_or(u);
            let display = if trimmed.chars().count() > 38 {
                format!("{}…", trimmed.chars().take(37).collect::<String>())
            } else {
                trimmed.to_string()
            };
            (icons::REMOTE, String::new(), display, false)
        }
        TerminalLinkKind::File { path, line } => {
            let norm = path.replace('\\', "/");
            let mut segs: Vec<&str> = norm.split('/').filter(|s| !s.is_empty()).collect();
            let fname = segs.pop().unwrap_or(path.as_str());
            let ext = fname
                .rsplit_once('.')
                .map(|(_, e)| e.to_ascii_lowercase())
                .unwrap_or_default();
            let icon = match ext.as_str() {
                "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" | "ico" | "tif"
                | "tiff" => icons::FILE_MEDIA,
                _ => icons::FILE_CODE,
            };
            let primary = match line {
                Some(ln) => format!("{fname}:{ln}"),
                None => fname.to_string(),
            };
            let crumb = if segs.is_empty() {
                String::new()
            } else if segs.len() <= 2 {
                format!("{}/", segs.join("/"))
            } else {
                let tail = &segs[segs.len() - 2..];
                let joined = format!("…/{}/", tail.join("/"));
                if joined.chars().count() > 26 {
                    format!("…/{}/", tail[1])
                } else {
                    joined
                }
            };
            (icon, crumb, primary, true)
        }
    }
}

#[cfg(test)]
mod link_preview_tests {
    use super::*;

    #[test]
    fn formats_long_file_paths_into_compact_crumb_and_filename() {
        let (icon, crumb, name, is_file) = compact_link_preview(&TerminalLinkKind::File {
            path: "/root/parserx-work/frontend/src/screens/AIEngine/HarnessWorkspace.tsx".into(),
            line: Some(60),
        });
        assert!(is_file);
        assert_eq!(icon, icons::FILE_CODE);
        assert_eq!(crumb, "…/screens/AIEngine/");
        assert_eq!(name, "HarnessWorkspace.tsx:60");

        let (m_icon, _, m_name, _) = compact_link_preview(&TerminalLinkKind::File {
            path: "/tmp/shot.png".into(),
            line: None,
        });
        assert_eq!(m_icon, icons::FILE_MEDIA);
        assert_eq!(m_name, "shot.png");

        let (u_icon, u_crumb, u_name, u_is_file) =
            compact_link_preview(&TerminalLinkKind::Url("https://github.com/MiracleWeb3/srv".into()));
        assert!(!u_is_file);
        assert_eq!(u_icon, icons::REMOTE);
        assert!(u_crumb.is_empty());
        assert_eq!(u_name, "github.com/MiracleWeb3/srv");
    }
}
