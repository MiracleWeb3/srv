use gpui::{
    div, prelude::*, px, App, Context, FocusHandle, Focusable, KeyDownEvent,
    SharedString, Window,
};
use std::rc::Rc;

use crate::terminal::{clipboard, emulator::normalize_hotkey};
use crate::theme;

const MAX_UNDO_ENTRIES: usize = 64;

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn clamp_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn prev_word_boundary(s: &str, idx: usize) -> usize {
    let end = clamp_char_boundary(s, idx);
    if end == 0 {
        return 0;
    }
    let prefix = &s[..end];
    let mut iter = prefix.char_indices().rev().peekable();
    // Skip trailing whitespace before the target token.
    while let Some(&(_, c)) = iter.peek() {
        if c.is_whitespace() {
            iter.next();
        } else {
            break;
        }
    }
    let Some((mut start, first)) = iter.next() else {
        return 0;
    };
    let word = is_word_char(first);
    while let Some(&(i, c)) = iter.peek() {
        if c.is_whitespace() || is_word_char(c) != word {
            break;
        }
        start = i;
        iter.next();
    }
    start
}

fn next_word_boundary(s: &str, idx: usize) -> usize {
    let start = clamp_char_boundary(s, idx);
    if start >= s.len() {
        return s.len();
    }
    let suffix = &s[start..];
    let mut iter = suffix.char_indices().peekable();
    // Skip leading whitespace before the target token.
    while let Some(&(_, c)) = iter.peek() {
        if c.is_whitespace() {
            iter.next();
        } else {
            break;
        }
    }
    let Some((_, first)) = iter.next() else {
        return s.len();
    };
    let word = is_word_char(first);
    while let Some(&(rel_i, c)) = iter.peek() {
        if c.is_whitespace() || is_word_char(c) != word {
            return start + rel_i;
        }
        iter.next();
    }
    s.len()
}

fn push_undo_state(undo_stack: &mut Vec<(String, usize)>, value: &str, cursor: usize) {
    if undo_stack
        .last()
        .is_some_and(|(v, c)| v == value && *c == cursor)
    {
        return;
    }
    if undo_stack.len() >= MAX_UNDO_ENTRIES {
        undo_stack.remove(0);
    }
    undo_stack.push((value.to_string(), cursor));
}

fn apply_word_backspace(
    value: &mut String,
    cursor: &mut usize,
    selected_all: &mut bool,
    undo_stack: &mut Vec<(String, usize)>,
) -> bool {
    if *selected_all {
        if value.is_empty() {
            *selected_all = false;
            return false;
        }
        push_undo_state(undo_stack, value, *cursor);
        value.clear();
        *cursor = 0;
        *selected_all = false;
        return true;
    }
    let cur = clamp_char_boundary(value, *cursor);
    if cur == 0 {
        return false;
    }
    let prev = prev_word_boundary(value, cur);
    if prev == cur {
        return false;
    }
    push_undo_state(undo_stack, value, cur);
    value.drain(prev..cur);
    *cursor = prev;
    true
}

fn apply_undo(
    value: &mut String,
    cursor: &mut usize,
    selected_all: &mut bool,
    undo_stack: &mut Vec<(String, usize)>,
) -> bool {
    let Some((prev_val, prev_cur)) = undo_stack.pop() else {
        return false;
    };
    *value = prev_val;
    *cursor = clamp_char_boundary(value, prev_cur);
    *selected_all = false;
    true
}

fn mask_for_display(s: &str) -> String {
    "•".repeat(s.chars().count())
}

/// Reusable VS Code Dark Modern single-line or multi-line GPUI text input.
pub struct TextInput {
    pub value: String,
    pub cursor: usize,
    pub placeholder: String,
    pub multiline: bool,
    pub monospace: bool,
    pub masked: bool,
    pub focus_handle: FocusHandle,
    selected_all: bool,
    undo_stack: Vec<(String, usize)>,
    on_submit: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    on_escape: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    on_change: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    on_paste_image: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
}

impl TextInput {
    pub fn new(placeholder: impl Into<String>, cx: &mut Context<Self>) -> Self {
        Self {
            value: String::new(),
            cursor: 0,
            placeholder: placeholder.into(),
            multiline: false,
            monospace: false,
            masked: false,
            focus_handle: cx.focus_handle().tab_stop(true).tab_index(0),
            selected_all: false,
            undo_stack: Vec::new(),
            on_submit: None,
            on_escape: None,
            on_change: None,
            on_paste_image: None,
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

    #[allow(dead_code)]
    pub fn masked(mut self, m: bool) -> Self {
        self.masked = m;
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

    pub fn on_paste_image(mut self, cb: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_paste_image = Some(Rc::new(cb));
        self
    }

    pub fn set_value(&mut self, value: impl Into<String>, cx: &mut Context<Self>) {
        self.value = value.into();
        self.cursor = self.value.len();
        self.selected_all = false;
        self.undo_stack.clear();
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.value.clear();
        self.cursor = 0;
        self.selected_all = false;
        self.undo_stack.clear();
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
        if s.is_empty() && !(self.selected_all && !self.value.is_empty()) {
            return;
        }
        push_undo_state(&mut self.undo_stack, &self.value, self.cursor);
        if self.selected_all {
            self.value.clear();
            self.cursor = 0;
            self.selected_all = false;
        }
        let pos = clamp_char_boundary(&self.value, self.cursor);
        self.value.insert_str(pos, s);
        self.cursor = pos + s.len();
    }

    fn notify_change(&self, window: &mut Window, cx: &mut App) {
        if let Some(cb) = self.on_change.clone() {
            let val = self.value.clone();
            window.defer(cx, move |w, cx| cb(val, w, cx));
        }
    }

    fn perform_undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if apply_undo(
            &mut self.value,
            &mut self.cursor,
            &mut self.selected_all,
            &mut self.undo_stack,
        ) {
            self.notify_change(window, cx);
            cx.notify();
        }
    }

    fn perform_select_all(&mut self, cx: &mut Context<Self>) {
        self.selected_all = true;
        self.cursor = self.value.len();
        cx.notify();
    }

    fn perform_copy(&self, cx: &mut Context<Self>) {
        if !self.masked && !self.value.is_empty() {
            clipboard::copy_text_to_system(self.value.clone(), cx);
        }
    }

    fn perform_cut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.masked && !self.value.is_empty() {
            clipboard::copy_text_to_system(self.value.clone(), cx);
            push_undo_state(&mut self.undo_stack, &self.value, self.cursor);
            self.value.clear();
            self.cursor = 0;
            self.selected_all = false;
            self.notify_change(window, cx);
            cx.notify();
        }
    }

    fn perform_paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // When an image paste handler is wired (e.g. composer), check native GPUI clipboard
        // first (0 ms, zero subprocesses) so screenshots route straight to upload without
        // blocking the UI thread or double-reading the OS clipboard.
        let text_opt = if let Some(img_cb) = self.on_paste_image.clone() {
            match clipboard::extract_gpui_clipboard(cx.read_from_clipboard()) {
                Some(clipboard::GpuiClipboardSnapshot::Image { .. }) => {
                    window.defer(cx, move |w, cx| img_cb(w, cx));
                    return;
                }
                Some(clipboard::GpuiClipboardSnapshot::Text(txt)) => Some(txt),
                None => match clipboard::read_clipboard_or_primary() {
                    Ok(clipboard::ClipboardPayload::Image { .. }) => {
                        window.defer(cx, move |w, cx| img_cb(w, cx));
                        return;
                    }
                    Ok(clipboard::ClipboardPayload::Text(txt)) if !txt.is_empty() => Some(txt),
                    _ => None,
                },
            }
        } else {
            cx.read_from_clipboard()
                .and_then(|item| item.text())
                .filter(|s| !s.is_empty())
                .or_else(|| match clipboard::read_clipboard_or_primary() {
                    Ok(clipboard::ClipboardPayload::Text(txt)) if !txt.is_empty() => Some(txt),
                    _ => None,
                })
        };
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
            if let Some(cb) = self.on_escape.clone() {
                cx.stop_propagation();
                window.defer(cx, move |w, cx| cb(w, cx));
            }
            cx.notify();
            return;
        }

        if key == "enter" || key == "return" {
            if self.multiline && mods.shift {
                cx.stop_propagation();
                self.insert_str("\n");
                self.notify_change(window, cx);
                cx.notify();
                return;
            }
            if let Some(cb) = self.on_submit.clone() {
                cx.stop_propagation();
                let val = self.value.clone();
                window.defer(cx, move |w, cx| cb(val, w, cx));
            }
            cx.notify();
            return;
        }

        if (mods.control || mods.platform) && !mods.shift && !mods.alt && norm == Some('z') {
            cx.stop_propagation();
            self.perform_undo(window, cx);
            return;
        }

        if (mods.control || mods.platform) && norm == Some('a') {
            cx.stop_propagation();
            self.perform_select_all(cx);
            return;
        }

        if (mods.control || mods.platform) && !mods.shift && !mods.alt && norm == Some('x') {
            cx.stop_propagation();
            self.perform_cut(window, cx);
            return;
        }

        if (mods.control || mods.platform) && norm == Some('u') {
            cx.stop_propagation();
            if !self.value.is_empty() {
                push_undo_state(&mut self.undo_stack, &self.value, self.cursor);
                self.value.clear();
                self.cursor = 0;
                self.selected_all = false;
                self.notify_change(window, cx);
                cx.notify();
            }
            return;
        }

        if ((mods.control || mods.platform) && norm == Some('c'))
            || (mods.control && !mods.shift && !mods.alt && key == "insert")
        {
            cx.stop_propagation();
            self.perform_copy(cx);
            return;
        }

        if ((mods.control || mods.platform) && norm == Some('v'))
            || (mods.shift && !mods.control && !mods.alt && key == "insert")
        {
            cx.stop_propagation();
            self.perform_paste(window, cx);
            return;
        }

        match key.as_str() {
            "backspace" => {
                if mods.control || mods.alt {
                    cx.stop_propagation();
                    if apply_word_backspace(
                        &mut self.value,
                        &mut self.cursor,
                        &mut self.selected_all,
                        &mut self.undo_stack,
                    ) {
                        self.notify_change(window, cx);
                        cx.notify();
                    }
                    return;
                }
                if self.selected_all {
                    if !self.value.is_empty() {
                        push_undo_state(&mut self.undo_stack, &self.value, self.cursor);
                        self.value.clear();
                        self.cursor = 0;
                    }
                    self.selected_all = false;
                } else if self.cursor > 0 {
                    push_undo_state(&mut self.undo_stack, &self.value, self.cursor);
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
                    if !self.value.is_empty() {
                        push_undo_state(&mut self.undo_stack, &self.value, self.cursor);
                        self.value.clear();
                        self.cursor = 0;
                    }
                    self.selected_all = false;
                } else if self.cursor < self.value.len() {
                    push_undo_state(&mut self.undo_stack, &self.value, self.cursor);
                    let next = self.next_char_boundary(self.cursor);
                    self.value.drain(self.cursor..next);
                }
                self.notify_change(window, cx);
                cx.notify();
                return;
            }
            "left" => {
                self.selected_all = false;
                if mods.control || mods.alt {
                    cx.stop_propagation();
                    self.cursor = prev_word_boundary(&self.value, self.cursor);
                } else {
                    self.cursor = self.prev_char_boundary(self.cursor);
                }
                cx.notify();
                return;
            }
            "right" => {
                self.selected_all = false;
                if mods.control || mods.alt {
                    cx.stop_propagation();
                    self.cursor = next_word_boundary(&self.value, self.cursor);
                } else {
                    self.cursor = self.next_char_boundary(self.cursor);
                }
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

        let cursor_pos = clamp_char_boundary(&self.value, self.cursor);
        let (before, after, full_display) = if self.masked {
            (
                mask_for_display(&self.value[..cursor_pos]),
                mask_for_display(&self.value[cursor_pos..]),
                mask_for_display(&self.value),
            )
        } else {
            (
                self.value[..cursor_pos].to_string(),
                self.value[cursor_pos..].to_string(),
                self.value.clone(),
            )
        };
        let is_empty = self.value.is_empty();
        // Compensate padding by 1px when focused so switching 1px -> 2px ring causes zero jitter.
        let pad_x = if focused {
            (theme::s(9.0) - px(1.0)).max(px(1.0))
        } else {
            theme::s(9.0)
        };
        let pad_y_base = theme::s(if self.multiline { 6.0 } else { 4.0 });
        let pad_y = if focused {
            (pad_y_base - px(1.0)).max(px(1.0))
        } else {
            pad_y_base
        };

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
            .on_action(cx.listener(|this, _: &crate::EditUndo, w, cx| {
                this.perform_undo(w, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::EditCut, w, cx| {
                this.perform_cut(w, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::EditCopy, _, cx| {
                this.perform_copy(cx);
            }))
            .on_action(cx.listener(|this, _: &crate::EditPaste, w, cx| {
                this.perform_paste(w, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::EditSelectAll, _, cx| {
                this.perform_select_all(cx);
            }))
            .w_full()
            .px(pad_x)
            .py(pad_y)
            .bg(theme::bg_input())
            .when(focused, |el| el.border_2().border_color(theme::focus()))
            .when(!focused, |el| {
                el.border_1().border_color(theme::border_strong())
            })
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
                    .child(SharedString::from(full_display)),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_navigation_handles_spaces_paths_and_utf8() {
        let s = "hello   world/main.rs";
        assert_eq!(next_word_boundary(s, 0), 5);
        assert_eq!(next_word_boundary(s, 5), 13);
        assert_eq!(next_word_boundary(s, 13), 14);
        assert_eq!(next_word_boundary(s, 14), 18);
        assert_eq!(next_word_boundary(s, 18), 19);
        assert_eq!(next_word_boundary(s, 19), s.len());
        assert_eq!(next_word_boundary(s, s.len()), s.len());

        assert_eq!(prev_word_boundary(s, s.len()), 19);
        assert_eq!(prev_word_boundary(s, 19), 18);
        assert_eq!(prev_word_boundary(s, 18), 14);
        assert_eq!(prev_word_boundary(s, 14), 13);
        assert_eq!(prev_word_boundary(s, 13), 8);
        assert_eq!(prev_word_boundary(s, 8), 0);
        assert_eq!(prev_word_boundary(s, 0), 0);

        // Multibyte UTF-8 boundaries never panic or split codepoints.
        let ru = "привет мир";
        let mid = prev_word_boundary(ru, ru.len());
        assert_eq!(&ru[mid..], "мир");
        assert_eq!(prev_word_boundary(ru, mid), 0);
        let after_first = next_word_boundary(ru, 0);
        assert_eq!(&ru[..after_first], "привет");
    }

    #[test]
    fn word_backspace_deletes_word_and_undo_restores() {
        let mut val = "cargo test theme".to_string();
        let mut cursor = val.len();
        let mut sel_all = false;
        let mut undo = Vec::new();

        assert!(apply_word_backspace(&mut val, &mut cursor, &mut sel_all, &mut undo));
        assert_eq!(val, "cargo test ");
        assert_eq!(cursor, val.len());

        assert!(apply_word_backspace(&mut val, &mut cursor, &mut sel_all, &mut undo));
        assert_eq!(val, "cargo ");
        assert_eq!(cursor, val.len());

        assert!(apply_undo(&mut val, &mut cursor, &mut sel_all, &mut undo));
        assert_eq!(val, "cargo test ");
        assert_eq!(cursor, val.len());

        assert!(apply_undo(&mut val, &mut cursor, &mut sel_all, &mut undo));
        assert_eq!(val, "cargo test theme");
        assert_eq!(cursor, val.len());

        assert!(!apply_undo(&mut val, &mut cursor, &mut sel_all, &mut undo));
    }

    #[test]
    fn undo_stack_caps_at_64_entries_and_mask_preserves_char_count() {
        let mut undo = Vec::new();
        for i in 0..80usize {
            let s = format!("v{i}");
            push_undo_state(&mut undo, &s, s.len());
        }
        assert_eq!(undo.len(), MAX_UNDO_ENTRIES);
        assert_eq!(undo.first().unwrap().0, "v16");
        assert_eq!(undo.last().unwrap().0, "v79");

        assert_eq!(mask_for_display("s3cr3t!"), "•••••••");
        assert_eq!(mask_for_display("пароль"), "••••••");
        assert_eq!(mask_for_display(""), "");
    }
}
