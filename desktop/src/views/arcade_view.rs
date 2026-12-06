use gpui::{
    div, fill, point, prelude::*, px, quad, size, AnyElement, App, BorderStyle, Bounds,
    ContentMask, Context, Corners, Edges, Element, ElementId, Entity, FocusHandle, Focusable,
    GlobalElementId, Hsla, InspectorElementId, IntoElement, KeyDownEvent, KeyUpEvent, LayoutId,
    ModifiersChangedEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, Rgba, ScrollWheelEvent, SharedString, Style, TextRun, Window,
};
use srv_arcade::{
    create_game, find_meta, game_badge, game_controls, game_hook, game_long_desc,
    theme_index_by_key, tr, unpack, AsciiScene, Category, Game, GameMeta, HeldKeys, HudAlign,
    HudText, Key, Lang, Rgb, RoninDiorama, Sfx, SfxKind, Theme, GAMES, THEMES,
};
use std::rc::Rc;
use std::time::Instant;

use crate::terminal::emulator::normalize_hotkey;
use crate::theme;
use crate::views::terminal_pane::scroll_delta_to_notches;
use crate::views::tooltip;

const MAX_STEP_DT: f32 = 0.05;

fn rgb_to_rgba(c: Rgb, alpha: f32) -> Rgba {
    let (r, g, b) = unpack(c);
    Rgba {
        r: (r as f32) / 255.0,
        g: (g as f32) / 255.0,
        b: (b as f32) / 255.0,
        a: alpha.clamp(0.0, 1.0),
    }
}

fn rgb_to_hsla(c: Rgb, alpha: f32) -> Hsla {
    rgb_to_rgba(c, alpha).into()
}

/// Maps a GPUI keystroke into a platform-neutral `srv_arcade::Key` (EN + RU layouts supported).
pub fn map_gpui_key_to_arcade(
    key: &str,
    key_char: Option<&str>,
    ctrl: bool,
    alt: bool,
    platform: bool,
) -> Option<Key> {
    let k = key.to_ascii_lowercase();
    if ctrl && !alt && !platform {
        if normalize_hotkey(&k, key_char) == Some('g') {
            return Some(Key::Finish);
        }
        return None;
    }
    if alt || platform {
        return None;
    }

    match k.as_str() {
        "up" => return Some(Key::Up),
        "down" => return Some(Key::Down),
        "left" => return Some(Key::Left),
        "right" => return Some(Key::Right),
        "space" | " " => return Some(Key::Space),
        "enter" | "return" => return Some(Key::Enter),
        "tab" => return Some(Key::Tab),
        "escape" => return Some(Key::Esc),
        "pageup" => return Some(Key::PgUp),
        "pagedown" => return Some(Key::PgDn),
        "f1" => return Some(Key::Help),
        "f2" => return Some(Key::Finish),
        "shift" | "leftshift" | "rightshift" => return Some(Key::Dash),
        _ => {}
    }

    if let Some(kc) = key_char {
        match kc {
            " " => return Some(Key::Space),
            "?" | "/" => return Some(Key::Help),
            "+" | "=" => return Some(Key::ZoomIn),
            "-" | "_" => return Some(Key::ZoomOut),
            _ => {}
        }
    }

    let ch = normalize_hotkey(&k, key_char)?;
    match ch {
        'w' => Some(Key::Up),
        's' => Some(Key::Down),
        'a' => Some(Key::Left),
        'd' => Some(Key::Right),
        'z' | 'e' | 'f' => Some(Key::Action),
        'x' | 'c' => Some(Key::Alt),
        'r' => Some(Key::Restart),
        't' => Some(Key::Theme),
        'm' => Some(Key::Mute),
        'g' => Some(Key::Games),
        '?' | '/' => Some(Key::Help),
        'q' => Some(Key::Quit),
        'l' => Some(Key::Lang),
        '+' | '=' => Some(Key::ZoomIn),
        '-' | '_' => Some(Key::ZoomOut),
        '0'..='9' => Some(Key::Digit(ch as u8 - b'0')),
        _ => None,
    }
}

/// Converts a window-space pointer position into normalized `[0.0, 1.0]` stage coordinates.
pub fn stage_point_to_normalized(pos: Point<Pixels>, bounds: Bounds<Pixels>) -> Option<(f32, f32)> {
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    if w <= 1.0 || h <= 1.0 {
        return None;
    }
    let nx = (f32::from(pos.x) - f32::from(bounds.origin.x)) / w;
    let ny = (f32::from(pos.y) - f32::from(bounds.origin.y)) / h;
    if (0.0..=1.0).contains(&nx) && (0.0..=1.0).contains(&ny) {
        Some((nx, ny))
    } else {
        None
    }
}

enum ArcadeMode {
    Lobby,
    Playing {
        slug: &'static str,
        game: Box<dyn Game>,
        last_cols: usize,
        last_rows: usize,
    },
}

pub struct ArcadeView {
    active: bool,
    mode: ArcadeMode,
    diorama: RoninDiorama,
    scene: AsciiScene,
    sprite_scratch: Vec<(Bounds<Pixels>, u8, Hsla, f32)>,
    sfx: Sfx,
    lang: Lang,
    theme_idx: usize,
    category: Category,
    selected_slug: &'static str,
    lobby_drawer_open: bool,
    show_help: bool,
    font_family: String,
    last_tick: Option<Instant>,
    stage_bounds: Bounds<Pixels>,
    held_keys: HeldKeys,
    right_dragging: bool,
    last_drag_pos: Option<Point<Pixels>>,
    focus_handle: FocusHandle,
    on_prefs_changed: Option<Rc<dyn Fn(Lang, &'static str, &mut App)>>,
}

impl Focusable for ArcadeView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ArcadeView {
    pub fn new(
        lang_code: &str,
        theme_key: &str,
        font_family: String,
        cx: &mut Context<Self>,
    ) -> Self {
        let lang = Lang::from_str_lossy(lang_code);
        let theme_idx = theme_index_by_key(theme_key);
        let default_slug = find_meta("katana-zero").slug;
        Self {
            active: false,
            mode: ArcadeMode::Lobby,
            diorama: RoninDiorama::new(),
            scene: AsciiScene::new(),
            sprite_scratch: Vec::new(),
            sfx: Sfx::new(true),
            lang,
            theme_idx,
            category: Category::All,
            selected_slug: default_slug,
            lobby_drawer_open: true,
            show_help: false,
            font_family,
            last_tick: None,
            stage_bounds: Bounds::default(),
            held_keys: HeldKeys::default(),
            right_dragging: false,
            last_drag_pos: None,
            focus_handle: cx.focus_handle(),
            on_prefs_changed: None,
        }
    }

    pub fn set_on_prefs_changed(&mut self, cb: impl Fn(Lang, &'static str, &mut App) + 'static) {
        self.on_prefs_changed = Some(Rc::new(cb));
    }

    pub fn apply_font_family(&mut self, family: String, cx: &mut Context<Self>) {
        if self.font_family != family {
            self.font_family = family;
            if self.active {
                cx.notify();
            }
        }
    }

    pub fn is_playing(&self) -> bool {
        matches!(self.mode, ArcadeMode::Playing { .. })
    }

    pub fn has_open_overlay(&self) -> bool {
        self.show_help
    }

    /// Activates or pauses the Arcade animation loop; pausing frees transient scene & sprite buffers.
    pub fn set_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.active == active {
            return;
        }
        self.active = active;
        if active {
            self.last_tick = Some(Instant::now());
            cx.notify();
        } else {
            self.release_idle_state();
        }
    }

    fn release_idle_state(&mut self) {
        self.last_tick = None;
        self.held_keys.clear();
        self.right_dragging = false;
        self.last_drag_pos = None;
        self.scene.release_memory();
        self.sprite_scratch = Vec::new();
    }

    fn current_theme(&self) -> Theme {
        THEMES[self.theme_idx % THEMES.len()]
    }

    fn filtered_games(&self) -> Vec<&'static GameMeta> {
        GAMES
            .iter()
            .filter(|m| self.category == Category::All || m.category == self.category)
            .collect()
    }

    fn ensure_selection_in_filter(&mut self) {
        let list = self.filtered_games();
        if !list.iter().any(|m| m.slug == self.selected_slug) {
            if let Some(first) = list.first() {
                self.selected_slug = first.slug;
            }
        }
    }

    fn notify_prefs(&self, cx: &mut App) {
        if let Some(ref cb) = self.on_prefs_changed {
            cb(self.lang, self.current_theme().key, cx);
        }
    }

    fn toggle_lang(&mut self, cx: &mut Context<Self>) {
        self.lang = self.lang.toggle();
        if let ArcadeMode::Playing { game, .. } = &mut self.mode {
            game.set_lang(self.lang);
        }
        self.sfx.play(SfxKind::Select);
        self.notify_prefs(cx);
        cx.notify();
    }

    fn cycle_theme(&mut self, cx: &mut Context<Self>) {
        self.theme_idx = (self.theme_idx + 1) % THEMES.len();
        let theme = self.current_theme();
        if let ArcadeMode::Playing { game, .. } = &mut self.mode {
            game.set_theme(theme);
        }
        self.sfx.play(SfxKind::Select);
        self.notify_prefs(cx);
        cx.notify();
    }

    fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        self.sfx.enabled = !self.sfx.enabled;
        if self.sfx.enabled {
            self.sfx.play(SfxKind::Select);
        }
        cx.notify();
    }

    fn toggle_lobby_drawer(&mut self, cx: &mut Context<Self>) {
        self.lobby_drawer_open = !self.lobby_drawer_open;
        self.sfx.play(SfxKind::Select);
        cx.notify();
    }

    fn launch_game(&mut self, slug: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let w = f32::from(self.stage_bounds.size.width).max(960.0);
        let h = f32::from(self.stage_bounds.size.height).max(600.0);
        let cols = (w / 10.0).round().clamp(80.0, 160.0) as usize;
        let rows = (h / 18.0).round().clamp(26.0, 56.0) as usize;
        let mut game = create_game(slug, cols, rows);
        game.set_theme(self.current_theme());
        game.set_lang(self.lang);
        self.selected_slug = slug;
        self.show_help = false;
        self.held_keys.clear();
        self.mode = ArcadeMode::Playing {
            slug,
            game,
            last_cols: cols,
            last_rows: rows,
        };
        self.last_tick = Some(Instant::now());
        self.sfx.play(SfxKind::Confirm);
        self.focus_handle.focus(window);
        cx.notify();
    }

    fn return_to_lobby(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_help = false;
        self.held_keys.clear();
        self.mode = ArcadeMode::Lobby;
        self.last_tick = Some(Instant::now());
        self.sfx.play(SfxKind::Select);
        self.focus_handle.focus(window);
        cx.notify();
    }

    fn send_game_key(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        match key {
            Key::Theme => {
                self.cycle_theme(cx);
                return;
            }
            Key::Mute => {
                self.toggle_mute(cx);
                return;
            }
            Key::Lang => {
                self.toggle_lang(cx);
                return;
            }
            Key::Help => {
                self.show_help = !self.show_help;
                self.sfx.play(SfxKind::Select);
                cx.notify();
                return;
            }
            Key::Esc => {
                if self.show_help {
                    self.show_help = false;
                    cx.notify();
                } else {
                    self.return_to_lobby(window, cx);
                }
                return;
            }
            Key::Games => {
                self.return_to_lobby(window, cx);
                return;
            }
            _ => {}
        }

        if self.show_help {
            return;
        }

        if let ArcadeMode::Playing { game, .. } = &mut self.mode {
            if key == Key::ZoomIn {
                self.scene.camera.adjust_zoom(0.14);
            } else if key == Key::ZoomOut {
                self.scene.camera.adjust_zoom(-0.14);
            }
            game.set_held_keys(self.held_keys);
            game.on_key(key, &mut self.sfx);
            cx.notify();
        }
    }

    fn handle_lobby_key(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        match key {
            Key::Lang => self.toggle_lang(cx),
            Key::Theme => self.cycle_theme(cx),
            Key::Mute => self.toggle_mute(cx),
            Key::ZoomIn => {
                self.diorama.adjust_zoom(0.16);
                cx.notify();
            }
            Key::ZoomOut => {
                self.diorama.adjust_zoom(-0.16);
                cx.notify();
            }
            Key::Up => {
                let list = self.filtered_games();
                if !list.is_empty() {
                    let cur = list
                        .iter()
                        .position(|m| m.slug == self.selected_slug)
                        .unwrap_or(0);
                    let prev = (cur + list.len() - 1) % list.len();
                    self.selected_slug = list[prev].slug;
                    self.sfx.play(SfxKind::Select);
                    cx.notify();
                }
            }
            Key::Down => {
                let list = self.filtered_games();
                if !list.is_empty() {
                    let cur = list
                        .iter()
                        .position(|m| m.slug == self.selected_slug)
                        .unwrap_or(0);
                    let next = (cur + 1) % list.len();
                    self.selected_slug = list[next].slug;
                    self.sfx.play(SfxKind::Select);
                    cx.notify();
                }
            }
            Key::Left => {
                let cur = Category::ALL
                    .iter()
                    .position(|&c| c == self.category)
                    .unwrap_or(0);
                self.category = Category::ALL[(cur + Category::ALL.len() - 1) % Category::ALL.len()];
                self.ensure_selection_in_filter();
                self.sfx.play(SfxKind::Select);
                cx.notify();
            }
            Key::Right => {
                let cur = Category::ALL
                    .iter()
                    .position(|&c| c == self.category)
                    .unwrap_or(0);
                self.category = Category::ALL[(cur + 1) % Category::ALL.len()];
                self.ensure_selection_in_filter();
                self.sfx.play(SfxKind::Select);
                cx.notify();
            }
            Key::Tab => {
                self.toggle_lobby_drawer(cx);
            }
            Key::Enter => {
                let slug = self.selected_slug;
                self.launch_game(slug, window, cx);
            }
            Key::Space => {
                self.diorama.trigger_slash();
                self.sfx.play(SfxKind::Slash);
                cx.notify();
            }
            _ => {}
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let mods = ks.modifiers;
        let Some(arcade_key) = map_gpui_key_to_arcade(
            &ks.key,
            ks.key_char.as_deref(),
            mods.control,
            mods.alt,
            mods.platform,
        ) else {
            return;
        };

        if matches!(self.mode, ArcadeMode::Lobby) && arcade_key == Key::Esc {
            // Let Workspace handle Esc in Lobby to return cleanly to Terminal.
            return;
        }

        cx.stop_propagation();
        match self.mode {
            ArcadeMode::Lobby => self.handle_lobby_key(arcade_key, window, cx),
            ArcadeMode::Playing { slug, .. } => {
                self.held_keys.set_key(arcade_key, true);
                let continuous_move = matches!(
                    slug,
                    "katana-zero"
                        | "vampire-shell"
                        | "space-blaster"
                        | "typerunner-kinetic"
                        | "sigkill-rootkit"
                ) && matches!(arcade_key, Key::Up | Key::Down | Key::Left | Key::Right);
                // Avoid OS key-repeat pulse jitter on smooth 8-way continuous movement games;
                // initial press + real-time `held_keys` drive silky diagonal motion!
                if !event.is_held || !continuous_move {
                    self.send_game_key(arcade_key, window, cx);
                }
            }
        }
    }

    fn on_key_up(&mut self, event: &KeyUpEvent, _window: &mut Window, _cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        if let Some(arcade_key) = map_gpui_key_to_arcade(
            &ks.key,
            ks.key_char.as_deref(),
            false,
            false,
            false,
        ) {
            self.held_keys.set_key(arcade_key, false);
            if let ArcadeMode::Playing { game, .. } = &mut self.mode {
                game.set_held_keys(self.held_keys);
            }
        }
    }

    fn on_modifiers_changed(
        &mut self,
        event: &ModifiersChangedEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shift_now = event.modifiers.shift;
        if shift_now != self.held_keys.dash {
            self.held_keys.dash = shift_now;
            if let ArcadeMode::Playing { game, .. } = &mut self.mode {
                game.set_held_keys(self.held_keys);
            }
            if shift_now && matches!(self.mode, ArcadeMode::Playing { .. }) && !self.show_help {
                self.send_game_key(Key::Dash, window, cx);
            }
        }
    }

    fn on_stage_left_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_handle.focus(window);
        let Some((nx, ny)) = stage_point_to_normalized(event.position, self.stage_bounds) else {
            return;
        };
        match &mut self.mode {
            ArcadeMode::Lobby => {
                self.diorama.trigger_slash();
                self.sfx.play(SfxKind::Slash);
                cx.notify();
            }
            ArcadeMode::Playing { game, .. } => {
                if self.show_help {
                    self.show_help = false;
                    cx.notify();
                    return;
                }
                if let Some(action) = self.scene.hit_test(nx, ny) {
                    if (0.08..=0.88).contains(&ny) {
                        game.on_stage_aim(nx, ny);
                    }
                    game.on_hit(action, &mut self.sfx);
                    cx.notify();
                }
            }
        }
    }

    fn on_stage_right_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        self.focus_handle.focus(window);
        self.right_dragging = true;
        self.last_drag_pos = Some(event.position);
    }

    fn on_stage_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.right_dragging {
            return;
        }
        if event.pressed_button != Some(MouseButton::Right) {
            self.right_dragging = false;
            self.last_drag_pos = None;
            return;
        }
        if let Some(prev) = self.last_drag_pos {
            let dx = f32::from(event.position.x) - f32::from(prev.x);
            let dy = f32::from(event.position.y) - f32::from(prev.y);
            self.last_drag_pos = Some(event.position);
            match &mut self.mode {
                ArcadeMode::Lobby => {
                    self.diorama.pan(dx, dy);
                    cx.notify();
                }
                ArcadeMode::Playing { .. } => {
                    self.scene.camera.target.x =
                        (self.scene.camera.target.x - dx * 0.012).clamp(-8.0, 8.0);
                    self.scene.camera.target.z =
                        (self.scene.camera.target.z - dy * 0.012).clamp(-8.0, 8.0);
                    cx.notify();
                }
            }
        }
    }

    fn on_stage_right_up(
        &mut self,
        _event: &MouseUpEvent,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        self.right_dragging = false;
        self.last_drag_pos = None;
    }

    fn on_stage_scroll(
        &mut self,
        event: &ScrollWheelEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let notches = scroll_delta_to_notches(event.delta);
        if notches.abs() < 0.02 {
            return;
        }
        match &mut self.mode {
            ArcadeMode::Lobby => {
                self.diorama.adjust_zoom(notches * 0.14);
                cx.notify();
            }
            ArcadeMode::Playing { game, .. } => {
                let key = if notches > 0.0 {
                    self.scene.camera.adjust_zoom(0.12);
                    Key::ZoomIn
                } else {
                    self.scene.camera.adjust_zoom(-0.12);
                    Key::ZoomOut
                };
                game.on_key(key, &mut self.sfx);
                cx.notify();
            }
        }
    }

    /// Advances simulation and builds the `AsciiScene` for the current frame inside `stage_bounds`.
    fn step_and_build_scene(&mut self, bounds: Bounds<Pixels>) {
        self.stage_bounds = bounds;
        let w = f32::from(bounds.size.width).max(1.0);
        let h = f32::from(bounds.size.height).max(1.0);
        let now = Instant::now();
        let dt = self
            .last_tick
            .map(|prev| now.duration_since(prev).as_secs_f32().clamp(0.0, MAX_STEP_DT))
            .unwrap_or(1.0 / 60.0);
        self.last_tick = Some(now);

        let th = self.current_theme();
        match &mut self.mode {
            ArcadeMode::Lobby => {
                self.diorama.step(dt);
                self.scene.begin_frame(w, h, th.bg);
                self.diorama.render(&mut self.scene, th);
                self.scene.finalize();
            }
            ArcadeMode::Playing {
                game,
                last_cols,
                last_rows,
                ..
            } => {
                let cols = (w / 10.0).round().clamp(80.0, 160.0) as usize;
                let rows = (h / 18.0).round().clamp(26.0, 56.0) as usize;
                if cols != *last_cols || rows != *last_rows {
                    *last_cols = cols;
                    *last_rows = rows;
                    game.resize(cols, rows);
                }
                if !self.show_help {
                    game.set_held_keys(self.held_keys);
                    game.step(dt, &mut self.sfx);
                } else {
                    self.held_keys.clear();
                }
                self.scene.begin_frame(w, h, th.bg);
                game.render_scene(&mut self.scene);
                self.scene.finalize();
            }
        }
    }

    fn render_stage_container(&self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity().clone();
        div()
            .id("arcade-gpu-stage")
            .size_full()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_stage_left_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_stage_right_down))
            .on_mouse_move(cx.listener(Self::on_stage_mouse_move))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::on_stage_right_up))
            .on_scroll_wheel(cx.listener(Self::on_stage_scroll))
            .child(AsciiStageElement { view })
            .into_any_element()
    }

    fn render_lobby_drawer(&self, cx: &mut Context<Self>) -> AnyElement {
        let th = self.current_theme();
        let lang = self.lang;
        let filtered = self.filtered_games();
        let selected_meta = find_meta(self.selected_slug);

        let drawer_bg = rgb_to_rgba(th.bg2, 0.88);
        let card_bg = rgb_to_rgba(th.panel, 0.72);
        let card_sel_bg = rgb_to_rgba(th.accent, 0.16);
        let border_col = rgb_to_rgba(th.border, 0.72);
        let accent_col = rgb_to_rgba(th.accent, 1.0);
        let text_col = rgb_to_rgba(th.text, 1.0);
        let muted_col = rgb_to_rgba(th.muted, 1.0);
        let gold_col = rgb_to_rgba(th.gold, 1.0);

        let total_badge = if lang == Lang::Ru {
            format!("{} ИГР", GAMES.len())
        } else {
            format!("{} GAMES", GAMES.len())
        };
        let sfx_label = if self.sfx.enabled {
            tr(lang, "ЗВУК ВКЛ", "SFX ON")
        } else {
            tr(lang, "ТИХО", "MUTED")
        };

        div()
            .id("arcade-lobby-drawer")
            .absolute()
            .left(theme::s(14.0))
            .top(theme::s(14.0))
            .bottom(theme::s(14.0))
            .w(theme::s(314.0))
            .bg(drawer_bg)
            .border_1()
            .border_color(border_col)
            .rounded(theme::s(12.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            // Header + quick controls
            .child(
                div()
                    .px(theme::s(12.0))
                    .pt(theme::s(11.0))
                    .pb(theme::s(9.0))
                    .border_b_1()
                    .border_color(border_col)
                    .flex()
                    .flex_col()
                    .gap(theme::s(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(theme::s(6.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(1.0))
                                    .child(
                                        div()
                                            .font_family(theme::mono_font_family())
                                            .text_size(theme::st(13.5))
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(gold_col)
                                            .child("SRV ARCADE 3D"),
                                    )
                                    .child(
                                        div()
                                            .text_size(theme::st(10.5))
                                            .text_color(muted_col)
                                            .child(tr(
                                                lang,
                                                "GPU 3D ASCII · Каталог игр",
                                                "GPU 3D ASCII · Game Catalog",
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(theme::s(5.0))
                                    .child(
                                        div()
                                            .px(theme::s(6.0))
                                            .py(theme::s(2.0))
                                            .rounded(theme::s(4.0))
                                            .bg(rgb_to_rgba(th.accent, 0.16))
                                            .border_1()
                                            .border_color(rgb_to_rgba(th.accent, 0.45))
                                            .font_family(theme::mono_font_family())
                                            .text_size(theme::st(10.0))
                                            .text_color(accent_col)
                                            .child(SharedString::from(total_badge)),
                                    )
                                    .child(arcade_chip_button_tip(
                                        "arc-drawer-hide",
                                        "‹ [Tab]".to_string(),
                                        th,
                                        false,
                                        Some((
                                            tr(lang, "Скрыть каталог игр", "Hide Game Catalog"),
                                            Some("Tab"),
                                        )),
                                        cx.listener(|this, _, _, cx| this.toggle_lobby_drawer(cx)),
                                    )),
                            ),
                    )
                    // Lang / Theme / Mute compact action bar
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme::s(5.0))
                            .child(arcade_chip_button(
                                "arc-btn-lang",
                                format!("{} [L]", lang.label()),
                                th,
                                true,
                                cx.listener(|this, _, _, cx| this.toggle_lang(cx)),
                            ))
                            .child(arcade_chip_button(
                                "arc-btn-theme",
                                format!("{} [T]", th.name),
                                th,
                                false,
                                cx.listener(|this, _, _, cx| this.cycle_theme(cx)),
                            ))
                            .child(arcade_chip_button(
                                "arc-btn-mute",
                                format!("{sfx_label} [M]"),
                                th,
                                self.sfx.enabled,
                                cx.listener(|this, _, _, cx| this.toggle_mute(cx)),
                            )),
                    ),
            )
            // Category filter pills
            .child(
                div()
                    .px(theme::s(10.0))
                    .py(theme::s(7.0))
                    .border_b_1()
                    .border_color(border_col)
                    .flex()
                    .flex_wrap()
                    .gap(theme::s(4.0))
                    .children(Category::ALL.iter().enumerate().map(|(i, &cat)| {
                        let is_active = self.category == cat;
                        let badge_c = cat.badge_rgb();
                        div()
                            .id(SharedString::from(format!("arc-cat-{i}")))
                            .px(theme::s(7.0))
                            .py(theme::s(2.5))
                            .rounded(theme::s(5.0))
                            .bg(if is_active {
                                rgb_to_rgba(badge_c, 0.24)
                            } else {
                                rgb_to_rgba(th.panel, 0.55)
                            })
                            .border_1()
                            .border_color(if is_active {
                                rgb_to_rgba(badge_c, 0.85)
                            } else {
                                rgb_to_rgba(th.border, 0.45)
                            })
                            .cursor_pointer()
                            .text_size(theme::st(10.5))
                            .text_color(if is_active {
                                rgb_to_rgba(th.text, 1.0)
                            } else {
                                muted_col
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.category = cat;
                                    this.ensure_selection_in_filter();
                                    this.sfx.play(SfxKind::Select);
                                    cx.notify();
                                }),
                            )
                            .child(cat.label_lang(lang))
                    })),
            )
            // Scrollable 37-game catalog list
            .child(
                div()
                    .id("arcade-games-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(theme::s(8.0))
                    .py(theme::s(6.0))
                    .flex()
                    .flex_col()
                    .gap(theme::s(4.0))
                    .children(filtered.into_iter().map(|meta| {
                        let is_sel = meta.slug == self.selected_slug;
                        let slug = meta.slug;
                        let badge_rgb = meta.category.badge_rgb();
                        div()
                            .id(SharedString::from(format!("arc-game-{slug}")))
                            .px(theme::s(9.0))
                            .py(theme::s(7.0))
                            .rounded(theme::s(7.0))
                            .bg(if is_sel { card_sel_bg } else { card_bg })
                            .border_1()
                            .border_color(if is_sel {
                                rgb_to_rgba(th.accent, 0.85)
                            } else {
                                rgb_to_rgba(th.border, 0.38)
                            })
                            .hover(|s| {
                                if is_sel {
                                    s.bg(card_sel_bg)
                                } else {
                                    s.bg(rgb_to_rgba(th.panel, 0.92))
                                }
                            })
                            .cursor_pointer()
                            .flex()
                            .flex_col()
                            .gap(theme::s(3.0))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                    cx.stop_propagation();
                                    if ev.click_count >= 2 {
                                        this.launch_game(slug, window, cx);
                                    } else {
                                        this.selected_slug = slug;
                                        this.sfx.play(SfxKind::Select);
                                        this.focus_handle.focus(window);
                                        cx.notify();
                                    }
                                }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(theme::s(6.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_size(theme::st(12.0))
                                            .font_weight(if is_sel {
                                                gpui::FontWeight::SEMIBOLD
                                            } else {
                                                gpui::FontWeight::MEDIUM
                                            })
                                            .text_color(if is_sel { gold_col } else { text_col })
                                            .child(meta.title),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .px(theme::s(5.0))
                                            .py(px(1.0))
                                            .rounded(theme::s(4.0))
                                            .bg(rgb_to_rgba(badge_rgb, 0.18))
                                            .font_family(theme::mono_font_family())
                                            .text_size(theme::st(10.0))
                                            .text_color(rgb_to_rgba(badge_rgb, 1.0))
                                            .child(game_badge(meta, lang)),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(theme::st(10.5))
                                    .text_color(muted_col)
                                    .child(game_hook(meta, lang)),
                            )
                    })),
            )
            // Bottom selected-game details strip
            .child(self.render_selected_details_strip(selected_meta, cx))
            .into_any_element()
    }

    fn render_selected_details_strip(
        &self,
        meta: &'static GameMeta,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let th = self.current_theme();
        let lang = self.lang;
        let slug = meta.slug;
        let desc = game_long_desc(meta, lang)
            .first()
            .copied()
            .unwrap_or_else(|| game_hook(meta, lang));
        let controls = game_controls(meta, lang);

        div()
            .px(theme::s(11.0))
            .py(theme::s(9.0))
            .border_t_1()
            .border_color(rgb_to_rgba(th.border, 0.75))
            .bg(rgb_to_rgba(th.bg, 0.82))
            .flex()
            .flex_col()
            .gap(theme::s(6.0))
            .child(
                div()
                    .text_size(theme::st(11.0))
                    .text_color(rgb_to_rgba(th.text, 0.92))
                    .child(desc),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(theme::s(4.0))
                    .children(controls.iter().take(4).map(|&(k, act)| {
                        div()
                            .px(theme::s(5.0))
                            .py(px(1.5))
                            .rounded(theme::s(4.0))
                            .bg(rgb_to_rgba(th.panel, 0.85))
                            .border_1()
                            .border_color(rgb_to_rgba(th.border, 0.55))
                            .text_size(theme::st(10.0))
                            .text_color(rgb_to_rgba(th.muted, 1.0))
                            .child(SharedString::from(format!("{k}: {act}")))
                    })),
            )
            .child(
                div()
                    .id("arcade-launch-primary")
                    .w_full()
                    .h(theme::s(30.0))
                    .rounded(theme::s(6.0))
                    .bg(rgb_to_rgba(th.accent, 1.0))
                    .hover(|s| s.opacity(0.9))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_family(theme::mono_font_family())
                    .text_size(theme::st(11.5))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(rgb_to_rgba(th.bg, 1.0))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.launch_game(slug, window, cx);
                        }),
                    )
                    .child(SharedString::from(format!(
                        "{} · {} [Enter]",
                        tr(lang, "ЗАПУСТИТЬ", "LAUNCH"),
                        meta.title
                    ))),
            )
            .into_any_element()
    }

    fn render_playing_top_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let th = self.current_theme();
        let lang = self.lang;
        let (title, badge, score, best) = match &self.mode {
            ArcadeMode::Playing { slug, game, .. } => {
                let badge = game_badge(find_meta(slug), lang);
                (game.title().to_string(), badge, game.score(), game.best())
            }
            ArcadeMode::Lobby => (String::new(), "", 0, 0),
        };
        let sfx_label = if self.sfx.enabled {
            tr(lang, "ЗВУК", "SFX")
        } else {
            tr(lang, "ТИХО", "MUTE")
        };

        div()
            .id("arcade-playing-topbar")
            .w_full()
            .h(theme::s(36.0))
            .px(theme::s(10.0))
            .bg(rgb_to_rgba(th.bg2, 0.98))
            .border_b_1()
            .border_color(rgb_to_rgba(th.border, 0.72))
            .flex()
            .items_center()
            .justify_between()
            .gap(theme::s(8.0))
            .overflow_hidden()
            // Left: Back + Title
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme::s(8.0))
                    .min_w_0()
                    .child(arcade_chip_button(
                        "arc-top-back",
                        format!("← {} [Esc]", tr(lang, "Каталог", "Lobby")),
                        th,
                        false,
                        cx.listener(|this, _, window, cx| this.return_to_lobby(window, cx)),
                    ))
                    .child(
                        div()
                            .font_family(theme::mono_font_family())
                            .text_size(theme::st(12.5))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(rgb_to_rgba(th.gold, 1.0))
                            .whitespace_nowrap()
                            .child(SharedString::from(title)),
                    )
                    .child(
                        div()
                            .px(theme::s(5.0))
                            .py(px(1.0))
                            .rounded(theme::s(4.0))
                            .bg(rgb_to_rgba(th.accent, 0.16))
                            .font_family(theme::mono_font_family())
                            .text_size(theme::st(10.0))
                            .text_color(rgb_to_rgba(th.accent, 1.0))
                            .child(badge),
                    ),
            )
            // Center: Score / Best
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme::s(12.0))
                    .font_family(theme::mono_font_family())
                    .text_size(theme::st(11.5))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme::s(4.0))
                            .child(
                                div()
                                    .text_color(rgb_to_rgba(th.muted, 1.0))
                                    .child(tr(lang, "СЧЁТ", "SCORE")),
                            )
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb_to_rgba(th.text, 1.0))
                                    .child(SharedString::from(score.to_string())),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme::s(4.0))
                            .child(
                                div()
                                    .text_color(rgb_to_rgba(th.muted, 1.0))
                                    .child(tr(lang, "РЕКОРД", "BEST")),
                            )
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb_to_rgba(th.gold, 1.0))
                                    .child(SharedString::from(best.to_string())),
                            ),
                    ),
            )
            // Right: Zoom -/+, Theme, Mute, Lang, Help, Restart
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme::s(4.0))
                    .child(arcade_chip_button_tip(
                        "arc-top-zout",
                        "-".to_string(),
                        th,
                        false,
                        Some((tr(lang, "Уменьшить масштаб", "Zoom Out"), Some("-"))),
                        cx.listener(|this, _, window, cx| {
                            this.send_game_key(Key::ZoomOut, window, cx)
                        }),
                    ))
                    .child(arcade_chip_button_tip(
                        "arc-top-zin",
                        "+".to_string(),
                        th,
                        false,
                        Some((tr(lang, "Увеличить масштаб", "Zoom In"), Some("+"))),
                        cx.listener(|this, _, window, cx| {
                            this.send_game_key(Key::ZoomIn, window, cx)
                        }),
                    ))
                    .child(arcade_chip_button(
                        "arc-top-theme",
                        format!("{} [T]", th.name),
                        th,
                        false,
                        cx.listener(|this, _, _, cx| this.cycle_theme(cx)),
                    ))
                    .child(arcade_chip_button(
                        "arc-top-mute",
                        format!("{sfx_label} [M]"),
                        th,
                        self.sfx.enabled,
                        cx.listener(|this, _, _, cx| this.toggle_mute(cx)),
                    ))
                    .child(arcade_chip_button(
                        "arc-top-lang",
                        format!("{} [L]", lang.label()),
                        th,
                        true,
                        cx.listener(|this, _, _, cx| this.toggle_lang(cx)),
                    ))
                    .child(arcade_chip_button_tip(
                        "arc-top-help",
                        "?".to_string(),
                        th,
                        self.show_help,
                        Some((tr(lang, "Справка и управление", "Controls & Help"), Some("F1 / ?"))),
                        cx.listener(|this, _, window, cx| {
                            this.send_game_key(Key::Help, window, cx)
                        }),
                    ))
                    .child(arcade_chip_button(
                        "arc-top-restart",
                        format!("{} [R]", tr(lang, "Заново", "Restart")),
                        th,
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.send_game_key(Key::Restart, window, cx)
                        }),
                    )),
            )
            .into_any_element()
    }

    fn render_help_overlay(&self, slug: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let th = self.current_theme();
        let lang = self.lang;
        let meta = find_meta(slug);
        let desc = game_long_desc(meta, lang);
        let controls = game_controls(meta, lang);

        div()
            .id("arcade-help-backdrop")
            .absolute()
            .inset_0()
            .bg(rgb_to_rgba(th.bg, 0.70))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.show_help = false;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .w(theme::s(460.0))
                    .p(theme::s(18.0))
                    .rounded(theme::s(12.0))
                    .bg(rgb_to_rgba(th.bg2, 0.96))
                    .border_1()
                    .border_color(rgb_to_rgba(th.accent, 0.72))
                    .flex()
                    .flex_col()
                    .gap(theme::s(10.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(14.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb_to_rgba(th.gold, 1.0))
                                    .child(meta.title),
                            )
                            .child(arcade_chip_button(
                                "arc-help-close",
                                tr(lang, "Закрыть [Esc]", "Close [Esc]").to_string(),
                                th,
                                false,
                                cx.listener(|this, _, _, cx| {
                                    this.show_help = false;
                                    cx.notify();
                                }),
                            )),
                    )
                    .children(desc.iter().map(|&line| {
                        div()
                            .text_size(theme::st(12.0))
                            .text_color(rgb_to_rgba(th.text, 0.92))
                            .child(line)
                    }))
                    .child(
                        div()
                            .pt(theme::s(6.0))
                            .border_t_1()
                            .border_color(rgb_to_rgba(th.border, 0.65))
                            .flex()
                            .flex_col()
                            .gap(theme::s(5.0))
                            .children(controls.iter().map(|&(k, act)| {
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_size(theme::st(11.5))
                                    .child(
                                        div()
                                            .px(theme::s(6.0))
                                            .py(px(1.5))
                                            .rounded(theme::s(4.0))
                                            .bg(rgb_to_rgba(th.panel, 0.95))
                                            .font_family(theme::mono_font_family())
                                            .text_color(rgb_to_rgba(th.accent, 1.0))
                                            .child(k),
                                    )
                                    .child(
                                        div()
                                            .text_color(rgb_to_rgba(th.text, 0.92))
                                            .child(act),
                                    )
                            })),
                    ),
            )
            .into_any_element()
    }
}

fn arcade_chip_button(
    id: &'static str,
    label: String,
    th: Theme,
    highlighted: bool,
    on_click: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    arcade_chip_button_tip(id, label, th, highlighted, None, on_click)
}

fn arcade_chip_button_tip(
    id: &'static str,
    label: String,
    th: Theme,
    highlighted: bool,
    tip: Option<(&'static str, Option<&'static str>)>,
    on_click: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .px(theme::s(7.0))
        .py(theme::s(3.0))
        .rounded(theme::s(5.0))
        .bg(if highlighted {
            rgb_to_rgba(th.accent, 0.18)
        } else {
            rgb_to_rgba(th.panel, 0.85)
        })
        .border_1()
        .border_color(if highlighted {
            rgb_to_rgba(th.accent, 0.68)
        } else {
            rgb_to_rgba(th.border, 0.62)
        })
        .hover(|s| s.opacity(0.86))
        .when_some(tip, |el, (hint, sc)| el.tooltip(tooltip::tip(hint, sc)))
        .cursor_pointer()
        .font_family(theme::mono_font_family())
        .text_size(theme::st(10.0))
        .text_color(if highlighted {
            rgb_to_rgba(th.gold, 1.0)
        } else {
            rgb_to_rgba(th.text, 0.92)
        })
        .whitespace_nowrap()
        .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
            cx.stop_propagation();
            on_click(ev, window, cx);
        })
        .child(SharedString::from(label))
        .into_any_element()
}

impl Render for ArcadeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !window.is_window_active() || !self.focus_handle.is_focused(window) {
            self.held_keys.clear();
        }
        if self.active {
            window.request_animation_frame();
        }
        let th = self.current_theme();
        let lang = self.lang;

        let body: AnyElement = match &self.mode {
            ArcadeMode::Lobby => div()
                .relative()
                .size_full()
                .overflow_hidden()
                .child(self.render_stage_container(cx))
                .when(self.lobby_drawer_open, |el| {
                    el.child(self.render_lobby_drawer(cx))
                })
                .when(!self.lobby_drawer_open, |el| {
                    el.child(
                        div()
                            .id("arc-drawer-show")
                            .absolute()
                            .left(theme::s(14.0))
                            .top(theme::s(14.0))
                            .px(theme::s(11.0))
                            .py(theme::s(6.0))
                            .rounded(theme::s(8.0))
                            .bg(rgb_to_rgba(th.bg2, 0.86))
                            .border_1()
                            .border_color(rgb_to_rgba(th.accent, 0.68))
                            .hover(|s| s.opacity(0.9))
                            .active(|s| s.opacity(0.75))
                            .tooltip(tooltip::tip(
                                tr(lang, "Открыть каталог игр", "Show Game Catalog"),
                                Some("Tab"),
                            ))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(theme::s(6.0))
                            .font_family(theme::mono_font_family())
                            .text_size(theme::st(11.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb_to_rgba(th.gold, 1.0))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.toggle_lobby_drawer(cx);
                                }),
                            )
                            .child(SharedString::from(format!(
                                "› {} [Tab]",
                                tr(lang, "Каталог игр", "Games")
                            ))),
                    )
                })
                .child(
                    div()
                        .absolute()
                        .right(theme::s(14.0))
                        .bottom(theme::s(14.0))
                        .px(theme::s(10.0))
                        .py(theme::s(5.0))
                        .rounded(theme::s(7.0))
                        .bg(rgb_to_rgba(th.bg2, 0.78))
                        .border_1()
                        .border_color(rgb_to_rgba(th.border, 0.55))
                        .font_family(theme::mono_font_family())
                        .text_size(theme::st(10.0))
                        .text_color(rgb_to_rgba(th.muted, 0.95))
                        .child(tr(
                            lang,
                            "Клик: Удар · Колесо: Зум · ПКМ-драг: Камера · Tab: Каталог",
                            "Click: Slash · Wheel: Zoom · Right-Drag: Pan · Tab: Catalog",
                        )),
                )
                .into_any_element(),
            ArcadeMode::Playing { slug, .. } => {
                let slug = *slug;
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(self.render_playing_top_bar(cx))
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .w_full()
                            .min_h_0()
                            .overflow_hidden()
                            .child(self.render_stage_container(cx))
                            .when(self.show_help, |el| {
                                el.child(self.render_help_overlay(slug, cx))
                            }),
                    )
                    .into_any_element()
            }
        };

        div()
            .id("arcade-view-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_key_up(cx.listener(Self::on_key_up))
            .on_modifiers_changed(cx.listener(Self::on_modifiers_changed))
            .size_full()
            .bg(rgb_to_rgba(th.bg, 1.0))
            .overflow_hidden()
            .child(body)
    }
}

/// Custom GPU GPUI element rendering an `AsciiScene` in four crisp layers:
/// backdrop -> concentric soft radial `GlowQuad` halos -> single-batch `paint_ascii_sprites`
/// -> screen-space `HudBox` + native Unicode `HudText`.
struct AsciiStageElement {
    view: Entity<ArcadeView>,
}

impl IntoElement for AsciiStageElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for AsciiStageElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = gpui::relative(1.0).into();
        style.size.height = gpui::relative(1.0).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let w = f32::from(bounds.size.width);
        let h = f32::from(bounds.size.height);
        if w <= 1.0 || h <= 1.0 {
            return;
        }

        let (font_family, hud_boxes, hud_texts, hud_order): (
            String,
            Vec<srv_arcade::HudBox>,
            Vec<HudText>,
            Vec<(bool, usize)>,
        ) = self.view.update(cx, |arcade, _cx| {
            arcade.step_and_build_scene(bounds);
            let font_family = arcade.font_family.clone();
            let mono_font = theme::mono_font_with_family(&font_family, false, false);
            let font_id = window.text_system().resolve_font(&mono_font);
            let aspect = window.ascii_glyph_cell_aspect(font_id);

            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                // 1. Solid nocturnal backdrop quad.
                window.paint_quad(fill(bounds, rgb_to_hsla(arcade.scene.bg, 1.0)));

                // 2. Silky 14-step radial falloff GlowQuad bloom (eliminates visible ring banding).
                const RINGS: &[(f32, f32)] = &[
                    (1.42, 0.014),
                    (1.30, 0.017),
                    (1.18, 0.020),
                    (1.06, 0.024),
                    (0.95, 0.028),
                    (0.84, 0.032),
                    (0.73, 0.037),
                    (0.63, 0.042),
                    (0.53, 0.048),
                    (0.44, 0.054),
                    (0.35, 0.060),
                    (0.27, 0.068),
                    (0.19, 0.076),
                    (0.12, 0.085),
                ];
                for glow in &arcade.scene.glows {
                    let base_r = glow.radius_px.max(2.0);
                    for &(r_mul, a_mul) in RINGS {
                        let rad = base_r * r_mul;
                        let alpha = (glow.alpha * a_mul).clamp(0.0, 0.34);
                        if alpha <= 0.004 {
                            continue;
                        }
                        let rect = Bounds::new(
                            point(
                                bounds.origin.x + px(glow.sx - rad),
                                bounds.origin.y + px(glow.sy - rad),
                            ),
                            size(px(rad * 2.0), px(rad * 2.0)),
                        );
                        window.paint_quad(quad(
                            rect,
                            Corners::all(px(rad)),
                            rgb_to_hsla(glow.color, alpha),
                            Edges::default(),
                            gpui::transparent_black(),
                            BorderStyle::Solid,
                        ));
                    }
                }

                // 3. Single depth-preserving GPU MonochromeSprite batch for ALL 3D/world glyphs.
                arcade.sprite_scratch.clear();
                arcade.sprite_scratch.reserve(arcade.scene.glyphs.len());
                for g in &arcade.scene.glyphs {
                    let gh = g.scale;
                    let gw = gh * aspect;
                    let cell = Bounds::new(
                        point(
                            bounds.origin.x + px(g.sx - gw * 0.5),
                            bounds.origin.y + px(g.sy - gh * 0.5),
                        ),
                        size(px(gw), px(gh)),
                    );
                    let alpha = (g.alpha as f32) / 255.0;
                    arcade.sprite_scratch.push((
                        cell,
                        g.ch,
                        rgb_to_hsla(g.color, alpha),
                        g.rotation,
                    ));
                }
                window.paint_ascii_sprites(bounds, font_id, &arcade.sprite_scratch);
            });

            (
                font_family,
                std::mem::take(&mut arcade.scene.hud_boxes),
                std::mem::take(&mut arcade.scene.hud_texts),
                std::mem::take(&mut arcade.scene.hud_order),
            )
        });

        // 4. Interleaved screen-space HUD boxes & crisp native Unicode text in exact submission
        //    order so modal dialogs cleanly occlude earlier cards, buttons, and labels.
        if !hud_boxes.is_empty() || !hud_texts.is_empty() {
            let hud_font_reg = theme::mono_font_with_family(&font_family, false, false);
            let hud_font_bold = theme::mono_font_with_family(&font_family, true, false);
            let scale_k = (h / 720.0).clamp(0.75, 1.45);
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                let paint_box = |hb: &srv_arcade::HudBox, window: &mut Window| {
                    let rect = Bounds::new(
                        point(bounds.origin.x + px(hb.x * w), bounds.origin.y + px(hb.y * h)),
                        size(px(hb.w * w), px(hb.h * h)),
                    );
                    let (border_widths, border_color) = match hb.border {
                        Some(bc) => (Edges::all(px(1.0)), rgb_to_hsla(bc, 0.92)),
                        None => (Edges::default(), gpui::transparent_black()),
                    };
                    window.paint_quad(quad(
                        rect,
                        Corners::all(px(hb.radius.max(0.0))),
                        rgb_to_hsla(hb.bg, hb.alpha),
                        border_widths,
                        border_color,
                        BorderStyle::Solid,
                    ));
                };
                let paint_text = |ht: &HudText, window: &mut Window, cx: &mut App| {
                    let font_size = px((ht.size * scale_k).clamp(9.0, 42.0));
                    let line_height = px(f32::from(font_size) * 1.24);
                    let font = if ht.bold {
                        hud_font_bold.clone()
                    } else {
                        hud_font_reg.clone()
                    };
                    let color = rgb_to_hsla(ht.color, 1.0);
                    let anchor_x = bounds.origin.x + px(ht.x * w);
                    let anchor_y = bounds.origin.y + px(ht.y * h);

                    let lines: Vec<&str> = ht.text.split('\n').collect();
                    let total_h = line_height * (lines.len() as f32);
                    let start_y = anchor_y - total_h * 0.5;
                    for (idx, line_str) in lines.into_iter().enumerate() {
                        if line_str.is_empty() {
                            continue;
                        }
                        let run = TextRun {
                            len: line_str.len(),
                            font: font.clone(),
                            color,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let shaped = window.text_system().shape_line(
                            SharedString::from(line_str.to_string()),
                            font_size,
                            &[run],
                            None,
                        );
                        let draw_x = match ht.align {
                            HudAlign::Left => anchor_x,
                            HudAlign::Center => anchor_x - shaped.width * 0.5,
                            HudAlign::Right => anchor_x - shaped.width,
                        };
                        let draw_y = start_y + line_height * (idx as f32);
                        let _ = shaped.paint(point(draw_x, draw_y), line_height, window, cx);
                    }
                };

                if !hud_order.is_empty() {
                    for &(is_text, idx) in &hud_order {
                        if is_text {
                            if let Some(ht) = hud_texts.get(idx) {
                                paint_text(ht, window, cx);
                            }
                        } else if let Some(hb) = hud_boxes.get(idx) {
                            paint_box(hb, window);
                        }
                    }
                } else {
                    for hb in &hud_boxes {
                        paint_box(hb, window);
                    }
                    for ht in &hud_texts {
                        paint_text(ht, window, cx);
                    }
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use srv_arcade::{rgb, GlyphInstance};

    #[test]
    fn gpui_key_mapping_covers_wasd_arrows_actions_digits_and_russian_layout() {
        assert_eq!(map_gpui_key_to_arcade("up", None, false, false, false), Some(Key::Up));
        assert_eq!(map_gpui_key_to_arcade("w", Some("w"), false, false, false), Some(Key::Up));
        assert_eq!(map_gpui_key_to_arcade("ц", Some("ц"), false, false, false), Some(Key::Up));
        assert_eq!(map_gpui_key_to_arcade("s", Some("s"), false, false, false), Some(Key::Down));
        assert_eq!(map_gpui_key_to_arcade("a", Some("a"), false, false, false), Some(Key::Left));
        assert_eq!(map_gpui_key_to_arcade("d", Some("d"), false, false, false), Some(Key::Right));
        assert_eq!(map_gpui_key_to_arcade("space", Some(" "), false, false, false), Some(Key::Space));
        assert_eq!(map_gpui_key_to_arcade("enter", None, false, false, false), Some(Key::Enter));
        assert_eq!(map_gpui_key_to_arcade("escape", None, false, false, false), Some(Key::Esc));
        assert_eq!(map_gpui_key_to_arcade("z", Some("z"), false, false, false), Some(Key::Action));
        assert_eq!(map_gpui_key_to_arcade("e", Some("e"), false, false, false), Some(Key::Action));
        assert_eq!(map_gpui_key_to_arcade("f", Some("f"), false, false, false), Some(Key::Action));
        assert_eq!(map_gpui_key_to_arcade("x", Some("x"), false, false, false), Some(Key::Alt));
        assert_eq!(map_gpui_key_to_arcade("c", Some("c"), false, false, false), Some(Key::Alt));
        assert_eq!(map_gpui_key_to_arcade("r", Some("r"), false, false, false), Some(Key::Restart));
        assert_eq!(map_gpui_key_to_arcade("t", Some("t"), false, false, false), Some(Key::Theme));
        assert_eq!(map_gpui_key_to_arcade("m", Some("m"), false, false, false), Some(Key::Mute));
        assert_eq!(map_gpui_key_to_arcade("g", Some("g"), false, false, false), Some(Key::Games));
        assert_eq!(map_gpui_key_to_arcade("l", Some("l"), false, false, false), Some(Key::Lang));
        assert_eq!(map_gpui_key_to_arcade("f1", None, false, false, false), Some(Key::Help));
        assert_eq!(map_gpui_key_to_arcade("/", Some("?"), false, false, false), Some(Key::Help));
        assert_eq!(map_gpui_key_to_arcade("=", Some("+"), false, false, false), Some(Key::ZoomIn));
        assert_eq!(map_gpui_key_to_arcade("-", Some("-"), false, false, false), Some(Key::ZoomOut));
        assert_eq!(map_gpui_key_to_arcade("5", Some("5"), false, false, false), Some(Key::Digit(5)));
        assert_eq!(map_gpui_key_to_arcade("shift", None, false, false, false), Some(Key::Dash));
        // Global workspace Ctrl shortcuts pass through unconsumed.
        assert_eq!(map_gpui_key_to_arcade("k", Some("k"), true, false, false), None);
        assert_eq!(map_gpui_key_to_arcade("w", Some("w"), true, false, false), None);
    }

    #[test]
    fn held_keys_diagonal_press_and_release_produces_unit_diagonal() {
        let mut held = HeldKeys::default();
        held.set_key(Key::Up, true);
        held.set_key(Key::Right, true);
        let (dx, dy) = held.move_vec();
        assert!((dx - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-4);
        assert!((dy + std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-4);
        held.set_key(Key::Up, false);
        let (dx2, dy2) = held.move_vec();
        assert!((dx2 - 1.0).abs() < 1e-4 && dy2.abs() < 1e-4);
    }

    #[test]
    fn stage_point_normalization_maps_bounds_and_rejects_outside() {
        let bounds = Bounds::new(point(px(100.0), px(50.0)), size(px(800.0), px(400.0)));
        let (nx, ny) = stage_point_to_normalized(point(px(500.0), px(250.0)), bounds).unwrap();
        assert!((nx - 0.5).abs() < 1e-5);
        assert!((ny - 0.5).abs() < 1e-5);
        assert!(stage_point_to_normalized(point(px(50.0), px(250.0)), bounds).is_none());
        assert!(stage_point_to_normalized(point(px(950.0), px(250.0)), bounds).is_none());
    }

    #[test]
    fn pause_release_drops_scene_and_scratch_capacities() {
        let mut scene = AsciiScene::new();
        scene.begin_frame(1280.0, 720.0, rgb(9, 9, 13));
        for i in 0..500 {
            scene.emit_glyph(GlyphInstance {
                sx: i as f32,
                sy: 100.0,
                depth: i as f32 * 0.01,
                scale: 14.0,
                rotation: 0.0,
                ch: b'#',
                color: rgb(252, 184, 86),
                alpha: 255,
            });
        }
        assert!(scene.glyphs.capacity() >= 500);
        scene.release_memory();
        assert_eq!(scene.glyphs.capacity(), 0);
        assert_eq!(scene.world_cells.capacity(), 0);
        assert_eq!(scene.glows.capacity(), 0);
    }
}
