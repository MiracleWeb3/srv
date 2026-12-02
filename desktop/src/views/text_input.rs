use gpui::{
    div, prelude::*, px, App, Context, FocusHandle, Focusable, KeyDownEvent,
    SharedString, Window,
};
use std::rc::Rc;

use crate::terminal::{clipboard, emulator::normalize_hotkey};
use crate::theme;

/// Reusable VS Code Dark Modern single-line or multi-line GPUI text input.
pub struct TextInput {
    pub value: String,
    pub cursor: usize,
    pub placeholder: String,
    pub multiline: bool,
    pub monospace: bool,
    pub focus_handle: FocusHandle,
    selected_all: bool,
    on_submit: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    on_escape: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    on_change: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
}

impl TextInput {
    pub fn new(placeholder: impl Into<String>, cx: &mut Context<Self>) -> Self {
        Self {
            value: String::new(),
            cursor: 0,
            placeholder: placeholder.into(),
            multiline: false,
            monospace: false,
            focus_handle: cx.focus_handle(),
            selected_all: false,
            on_submit: None,
            on_escape: None,
            on_change: None,
        }
    }

    pub fn with_value(mut self, value: impl Into<String>) -> Self {
        self.value = value.into();
        self.cursor = self.value.len();
        self
    }

    pub fn with_multiline(mut self, multiline: bool) -> Self {
        self.multiline = multiline;
        self
    }

    pub fn with_monospace(mut self, monospace: bool) -> Self {
        self.monospace = monospace;
        self
    }

    pub fn on_submit(mut self, f: impl Fn(String, &mut Window, &mut App) + 'static) -> Self {
        self.on_submit = Some(Rc::new(f));
        self
    }

    pub fn on_escape(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_escape = Some(Rc::new(f));
        self
    }

    pub fn on_change(mut self, f: impl Fn(String, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }

    pub fn set_value(&mut self, value: impl Into<String>, cx: &mut Context<Self>) {
        self.value = value.into();
        self.cursor = self.value.len();
        self.selected_all = false;
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.value.clear();
        self.cursor = 0;
        self.selected_all = false;
        cx.notify();
    }

    fn prev_char_boundary(&self, idx: usize) -> usize {
        if idx == 0 {
            return 0;
        }
        let mut i = idx.min(self.value.len()) - 1;
        while i > 0 && !self.value.is_char_boundary(i) {
            i -= 1;
        }
        i
    }

    fn next_char_boundary(&self, idx: usize) -> usize {
        let len = self.value.len();
        if idx >= len {
            return len;
        }
        let mut i = idx + 1;
        while i < len && !self.value.is_char_boundary(i) {
            i += 1;
        }
        i
    }

    fn insert_str(&mut self, s: &str) {
        if self.selected_all {
            self.value.clear();
            self.cursor = 0;
            self.selected_all = false;
        }
        let pos = self.cursor.min(self.value.len());
        self.value.insert_str(pos, s);
        self.cursor = pos + s.len();
    }

    fn notify_change(&self, window: &mut Window, cx: &mut App) {
        if let Some(cb) = self.on_change.clone() {
            let val = self.value.clone();
            window.defer(cx, move |w, cx| cb(val, w, cx));
        }
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        let key = ks.key.to_ascii_lowercase();
        let mods = ks.modifiers;
        let norm = normalize_hotkey(&key, ks.key_char.as_deref());

        if key == "escape" {
            self.selected_all = false;
            cx.stop_propagation();
            if let Some(cb) = self.on_escape.clone() {
                window.defer(cx, move |w, cx| cb(w, cx));
            }
            cx.notify();
            return;
        }

        if key == "enter" || key == "return" {
            cx.stop_propagation();
            if self.multiline && mods.shift {
                self.insert_str("\n");
                self.notify_change(window, cx);
                cx.notify();
                return;
            }
            if let Some(cb) = self.on_submit.clone() {
                let val = self.value.clone();
                window.defer(cx, move |w, cx| cb(val, w, cx));
            }
            cx.notify();
            return;
        }

        if (mods.control || mods.platform) && norm == Some('a') {
            cx.stop_propagation();
            self.selected_all = true;
            self.cursor = self.value.len();
            cx.notify();
            return;
        }

        if (mods.control || mods.platform) && norm == Some('u') {
            cx.stop_propagation();
            self.value.clear();
            self.cursor = 0;
            self.selected_all = false;
            self.notify_change(window, cx);
            cx.notify();
            return;
        }

        if ((mods.control || mods.platform) && norm == Some('c'))
            || (mods.control && !mods.shift && !mods.alt && key == "insert")
        {
            cx.stop_propagation();
            if !self.value.is_empty() {
                clipboard::copy_text_to_system(self.value.clone(), cx);
            }
            return;
        }

        if ((mods.control || mods.platform) && norm == Some('v'))
            || (mods.shift && !mods.control && !mods.alt && key == "insert")
        {
            cx.stop_propagation();
            let text_opt = cx
                .read_from_clipboard()
                .and_then(|item| item.text())
                .filter(|s| !s.is_empty())
                .or_else(|| match clipboard::read_clipboard_or_primary() {
                    Ok(clipboard::ClipboardPayload::Text(txt)) if !txt.is_empty() => Some(txt),
                    _ => None,
                });
            if let Some(txt) = text_opt {
                let cleaned = if self.multiline {
                    txt.replace("\r\n", "\n")
                } else {
                    txt.replace(['\r', '\n'], " ")
                };
                self.insert_str(&cleaned);
                self.notify_change(window, cx);
                cx.notify();
            }
            return;
        }

        match key.as_str() {
            "backspace" => {
                if self.selected_all {
                    self.value.clear();
                    self.cursor = 0;
                    self.selected_all = false;
                } else if self.cursor > 0 {
                    let prev = self.prev_char_boundary(self.cursor);
                    self.value.drain(prev..self.cursor);
                    self.cursor = prev;
                }
                self.notify_change(window, cx);
                cx.notify();
                return;
            }
            "delete" => {
                if self.selected_all {
                    self.value.clear();
                    self.cursor = 0;
                    self.selected_all = false;
                } else if self.cursor < self.value.len() {
                    let next = self.next_char_boundary(self.cursor);
                    self.value.drain(self.cursor..next);
                }
                self.notify_change(window, cx);
                cx.notify();
                return;
            }
            "left" => {
                self.selected_all = false;
                self.cursor = self.prev_char_boundary(self.cursor);
                cx.notify();
                return;
            }
            "right" => {
                self.selected_all = false;
                self.cursor = self.next_char_boundary(self.cursor);
                cx.notify();
                return;
            }
            "home" => {
                self.selected_all = false;
                self.cursor = 0;
                cx.notify();
                return;
            }
            "end" => {
                self.selected_all = false;
                self.cursor = self.value.len();
                cx.notify();
                return;
            }
            "space" if !mods.control && !mods.alt && !mods.platform => {
                self.insert_str(" ");
                self.notify_change(window, cx);
                cx.notify();
                return;
            }
            _ => {}
        }

        if mods.control || mods.alt || mods.platform {
            return;
        }

        if let Some(ref text) = ks.key_char {
            if !text.is_empty() && !text.chars().all(|c| c.is_control()) {
                self.insert_str(text);
                self.notify_change(window, cx);
                cx.notify();
            }
        }
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        let border = if focused {
            theme::focus()
        } else {
            theme::border_strong()
        };

        let cursor_pos = self.cursor.min(self.value.len());
        let before = self.value[..cursor_pos].to_string();
        let after = self.value[cursor_pos..].to_string();
        let is_empty = self.value.is_empty();

        let mut container = div()
            .track_focus(&self.focus_handle)
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _ev, window, cx| {
                    cx.stop_propagation();
                    this.focus_handle.focus(window);
                    this.selected_all = false;
                    cx.notify();
                }),
            )
            .on_key_down(cx.listener(Self::handle_key_down))
            .w_full()
            .px(theme::s(9.0))
            .py(theme::s(if self.multiline { 6.0 } else { 4.0 }))
            .bg(theme::bg_input())
            .border_1()
            .border_color(border)
            .rounded(theme::s(6.0))
            .text_size(theme::st(12.5))
            .text_color(if is_empty {
                theme::ink_placeholder()
            } else {
                theme::ink_primary()
            })
            .flex()
            .items_center()
            .overflow_hidden();

        if self.monospace {
            container = container.font_family(theme::mono_font_family());
        }
        if self.multiline {
            container = container.min_h(theme::s(64.0)).items_start();
        } else {
            container = container.h(theme::s(29.0));
        }

        if is_empty {
            container.child(
                div()
                    .flex()
                    .items_center()
                    .when(!self.multiline, |el| el.whitespace_nowrap())
                    .when(focused, |el| {
                        el.child(
                            div()
                                .w(px(1.5))
                                .h(theme::s(14.0))
                                .flex_shrink_0()
                                .bg(theme::terminal_cursor())
                                .mr(theme::s(2.0)),
                        )
                    })
                    .child(SharedString::from(self.placeholder.clone())),
            )
        } else if self.selected_all && focused {
            container.child(
                div()
                    .px(theme::s(3.0))
                    .rounded(theme::s(3.0))
                    .when(!self.multiline, |el| el.whitespace_nowrap())
                    .bg(theme::selection_tint())
                    .text_color(theme::ink_bright())
                    .child(SharedString::from(self.value.clone())),
            )
        } else {
            container.child(
                div()
                    .flex()
                    .when(self.multiline, |el| el.flex_wrap())
                    .when(!self.multiline, |el| el.whitespace_nowrap())
                    .items_center()
                    .child(SharedString::from(before))
                    .when(focused, |el| {
                        el.child(
                            div()
                                .w(px(1.5))
                                .h(theme::s(14.0))
                                .flex_shrink_0()
                                .bg(theme::terminal_cursor()),
                        )
                    })
                    .child(SharedString::from(after)),
            )
        }
    }
}
