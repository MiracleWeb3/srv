use gpui::{
    div, prelude::*, px, uniform_list, App, Context, CursorStyle, DragMoveEvent, FocusHandle,
    Focusable, KeyDownEvent, MouseButton, Pixels, Rgba, ScrollDelta, ScrollStrategy,
    ScrollWheelEvent, SharedString, UniformListScrollHandle, Window,
};
use std::collections::HashSet;
use std::rc::Rc;
use tokio::runtime::Handle;
use tokio::sync::mpsc;

use crate::client::{FilePreview, FileWatchEvent, NodeClient};
use crate::icons;
use crate::terminal::clipboard;
use crate::theme;
use crate::views::drag::EmptyDrag;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DragEditorScrollX;

fn expanded_visual_col(line: &str, char_col: usize) -> usize {
    let mut col = 0usize;
    for ch in line.chars().take(char_col) {
        if ch == '\t' {
            col += 4;
        } else {
            col += 1;
        }
    }
    col
}

fn expanded_line_len(line: &str) -> usize {
    line.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum()
}

fn clamp_scroll_x_for_cursor(
    scroll_x: f32,
    caret_x: f32,
    viewport_w: f32,
    max_scroll: f32,
) -> f32 {
    let mut next = scroll_x.clamp(0.0, max_scroll);
    let pad = 24.0_f32.min(viewport_w * 0.25);
    if caret_x < next + pad {
        next = (caret_x - pad).max(0.0);
    } else if caret_x > next + viewport_w - pad {
        next = (caret_x - viewport_w + pad).min(max_scroll);
    }
    next.clamp(0.0, max_scroll)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineDiff {
    Unchanged,
    Added,
    Modified,
    DeletedAbove,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffResult {
    pub marks: Vec<LineDiff>,
    pub added: usize,
    pub modified: usize,
    pub deleted: usize,
    pub first_changed: Option<usize>,
}

/// Computes a fast line-by-line diff between `old` and `new` snapshots for the
/// VS Code gutter (green added, blue modified, red deleted marker).
pub fn compute_line_diff(old: &[String], new: &[String]) -> DiffResult {
    let n = new.len();
    let m = old.len();
    let mut marks = vec![LineDiff::Unchanged; n];
    if n == 0 {
        return DiffResult {
            marks,
            added: 0,
            modified: 0,
            deleted: m,
            first_changed: None,
        };
    }

    // 1. Trim identical prefix and suffix in O(min(m, n)).
    let mut prefix = 0;
    while prefix < m && prefix < n && old[prefix] == new[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < (m - prefix)
        && suffix < (n - prefix)
        && old[m - 1 - suffix] == new[n - 1 - suffix]
    {
        suffix += 1;
    }

    let old_mid = &old[prefix..m - suffix];
    let new_mid = &new[prefix..n - suffix];

    let mut added = 0usize;
    let mut modified = 0usize;
    let mut deleted = 0usize;

    if old_mid.is_empty() && new_mid.is_empty() {
        return DiffResult {
            marks,
            added: 0,
            modified: 0,
            deleted: 0,
            first_changed: None,
        };
    }

    if old_mid.is_empty() {
        for mark in &mut marks[prefix..prefix + new_mid.len()] {
            *mark = LineDiff::Added;
            added += 1;
        }
    } else if new_mid.is_empty() {
        deleted = old_mid.len();
        let anchor = prefix.min(n - 1);
        marks[anchor] = LineDiff::DeletedAbove;
    } else if old_mid.len() * new_mid.len() <= 120_000 {
        // Exact LCS on the changed middle window.
        let om = old_mid.len();
        let nm = new_mid.len();
        let mut dp = vec![0u32; (om + 1) * (nm + 1)];
        let stride = nm + 1;
        for i in (0..om).rev() {
            for j in (0..nm).rev() {
                dp[i * stride + j] = if old_mid[i] == new_mid[j] {
                    dp[(i + 1) * stride + (j + 1)] + 1
                } else {
                    dp[(i + 1) * stride + j].max(dp[i * stride + (j + 1)])
                };
            }
        }
        let mut i = 0usize;
        let mut j = 0usize;
        while i < om || j < nm {
            if i < om && j < nm && old_mid[i] == new_mid[j] {
                i += 1;
                j += 1;
            } else {
                // Collect contiguous edit hunk (deletions + insertions).
                let start_i = i;
                let start_j = j;
                while i < om || j < nm {
                    if i < om && j < nm && old_mid[i] == new_mid[j] {
                        break;
                    }
                    if i < om && (j == nm || dp[(i + 1) * stride + j] >= dp[i * stride + (j + 1)]) {
                        i += 1;
                    } else {
                        j += 1;
                    }
                }
                let del_n = i - start_i;
                let ins_n = j - start_j;
                let mod_n = del_n.min(ins_n);
                for k in 0..mod_n {
                    marks[prefix + start_j + k] = LineDiff::Modified;
                }
                modified += mod_n;
                if ins_n > del_n {
                    for k in mod_n..ins_n {
                        marks[prefix + start_j + k] = LineDiff::Added;
                    }
                    added += ins_n - del_n;
                } else if del_n > ins_n {
                    deleted += del_n - ins_n;
                    if ins_n == 0 {
                        let anchor = (prefix + start_j).min(n - 1);
                        if marks[anchor] == LineDiff::Unchanged {
                            marks[anchor] = LineDiff::DeletedAbove;
                        }
                    }
                }
            }
        }
    } else {
        // O(N) hash-set fallback for massive changed regions so UI never stalls.
        let old_set: HashSet<&str> = old_mid.iter().map(String::as_str).collect();
        for (idx, line) in new_mid.iter().enumerate() {
            if !old_set.contains(line.as_str()) {
                marks[prefix + idx] = if idx < old_mid.len() {
                    modified += 1;
                    LineDiff::Modified
                } else {
                    added += 1;
                    LineDiff::Added
                };
            }
        }
        if old_mid.len() > new_mid.len() {
            deleted = old_mid.len() - new_mid.len();
        }
    }

    let first_changed = marks.iter().position(|m| *m != LineDiff::Unchanged);
    DiffResult {
        marks,
        added,
        modified,
        deleted,
        first_changed,
    }
}

fn file_extension(path: &str) -> &str {
    path.rsplit('/').next().and_then(|name| {
        name.rsplit_once('.').map(|(_, ext)| ext)
    }).unwrap_or("")
}

fn is_keyword(word: &str, ext: &str) -> bool {
    match ext {
        "rs" => matches!(
            word,
            "fn" | "let" | "mut" | "pub" | "struct" | "enum" | "impl" | "trait" | "use"
                | "mod" | "if" | "else" | "match" | "for" | "while" | "loop" | "return"
                | "async" | "await" | "move" | "const" | "static" | "type" | "where"
                | "true" | "false" | "self" | "Self" | "break" | "continue" | "in" | "ref"
        ),
        "go" => matches!(
            word,
            "func" | "package" | "import" | "type" | "struct" | "interface" | "var" | "const"
                | "if" | "else" | "for" | "range" | "switch" | "case" | "default" | "return"
                | "defer" | "go" | "select" | "chan" | "map" | "nil" | "true" | "false"
                | "break" | "continue"
        ),
        "py" => matches!(
            word,
            "def" | "class" | "import" | "from" | "as" | "if" | "elif" | "else" | "for"
                | "while" | "return" | "yield" | "async" | "await" | "try" | "except"
                | "finally" | "with" | "pass" | "break" | "continue" | "None" | "True"
                | "False" | "and" | "or" | "not" | "in" | "is" | "lambda" | "raise"
        ),
        "js" | "ts" | "jsx" | "tsx" | "mjs" | "cjs" => matches!(
            word,
            "function" | "const" | "let" | "var" | "class" | "interface" | "type" | "export"
                | "import" | "from" | "default" | "if" | "else" | "for" | "while" | "switch"
                | "case" | "return" | "async" | "await" | "new" | "try" | "catch" | "finally"
                | "throw" | "true" | "false" | "null" | "undefined" | "this" | "of" | "in"
        ),
        "sh" | "bash" | "zsh" => matches!(
            word,
            "if" | "then" | "else" | "elif" | "fi" | "for" | "do" | "done" | "while"
                | "case" | "esac" | "function" | "local" | "export" | "return" | "set"
        ),
        "json" | "yaml" | "yml" | "toml" => matches!(word, "true" | "false" | "null"),
        _ => matches!(
            word,
            "if" | "else" | "for" | "while" | "return" | "true" | "false" | "null" | "fn" | "func" | "def" | "class"
        ),
    }
}

/// Lightweight zero-dependency syntax tokenizer matching VS Code Dark Modern.
fn tokenize_line(line: &str, ext: &str) -> Vec<(String, Rgba)> {
    let mut out: Vec<(String, Rgba)> = Vec::new();
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let base = theme::ink_primary();

    let push_tok = |out: &mut Vec<(String, Rgba)>, s: &str, color: Rgba| {
        if s.is_empty() {
            return;
        }
        if let Some((prev_s, prev_c)) = out.last_mut() {
            if *prev_c == color {
                prev_s.push_str(s);
                return;
            }
        }
        out.push((s.to_string(), color));
    };

    let hash_comments = matches!(ext, "py" | "sh" | "bash" | "zsh" | "yaml" | "yml" | "toml" | "conf");
    let slash_comments = matches!(ext, "rs" | "go" | "js" | "ts" | "jsx" | "tsx" | "c" | "h" | "cpp" | "java" | "css" | "jsonc");

    while i < len {
        let b = bytes[i];
        if slash_comments && b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            push_tok(&mut out, &line[i..], theme::syn_comment());
            break;
        }
        if hash_comments && b == b'#' {
            push_tok(&mut out, &line[i..], theme::syn_comment());
            break;
        }
        if b == b'"' || b == b'\'' || b == b'`' {
            let quote = b;
            let start = i;
            i += 1;
            while i < len {
                if bytes[i] == b'\\' && i + 1 < len {
                    i += 2;
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            push_tok(&mut out, &line[start..i], theme::syn_string());
            continue;
        }
        if b.is_ascii_digit() {
            let start = i;
            i += 1;
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.' || bytes[i] == b'_') {
                i += 1;
            }
            push_tok(&mut out, &line[start..i], theme::syn_number());
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            i += 1;
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &line[start..i];
            let color = if is_keyword(word, ext) {
                theme::syn_keyword()
            } else if i < len && bytes[i] == b'(' {
                theme::syn_func()
            } else if word.as_bytes()[0].is_ascii_uppercase() {
                theme::syn_type()
            } else if matches!(ext, "yaml" | "yml" | "toml") && i < len && (bytes[i] == b':' || bytes[i] == b'=') {
                theme::syn_ident()
            } else {
                base
            };
            push_tok(&mut out, word, color);
            continue;
        }

        // Advance one full UTF-8 char safely.
        let ch = line[i..].chars().next().unwrap_or(' ');
        let next = i + ch.len_utf8();
        push_tok(&mut out, &line[i..next], base);
        i = next;
    }

    if out.is_empty() {
        out.push((" ".to_string(), base));
    }
    out
}

pub struct EditorPane {
    pub server_host: String,
    pub path: String,
    client: NodeClient,
    rt: Handle,
    stop_tx: Option<mpsc::UnboundedSender<()>>,
    pub live_ws: bool,
    pub loading: bool,
    pub binary: bool,
    pub truncated: bool,
    pub deleted: bool,
    pub mod_time: i64,
    pub size: i64,

    lines: Vec<String>,
    saved_lines: Vec<String>,
    line_diffs: Vec<LineDiff>,
    pub added_count: usize,
    pub modified_count: usize,
    pub deleted_count: usize,
    pub dirty: bool,
    pub saving: bool,
    pub follow_edits: bool,
    pub external_conflict: bool,
    pending_remote: Option<FilePreview>,

    pub cursor_line: usize,
    pub cursor_col: usize,
    scroll_x: f32,
    max_line_cols: usize,
    scroll_handle: UniformListScrollHandle,

    pub search_open: bool,
    pub search_query: String,
    pub search_matches: Vec<usize>,
    pub search_idx: usize,

    pub font_size: Pixels,
    pub font_family: String,
    editor_scroll_speed: f32,
    pub status_toast: Option<(String, bool)>,
    pub focus_handle: FocusHandle,
    on_context_menu: Option<Rc<dyn Fn(gpui::Point<Pixels>, &mut Window, &mut App)>>,
}

impl EditorPane {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        server_host: String,
        path: String,
        client: NodeClient,
        rt: Handle,
        font_size: Pixels,
        font_family: String,
        editor_scroll_speed: f32,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let mut pane = Self {
            server_host,
            path,
            client,
            rt,
            stop_tx: None,
            live_ws: false,
            loading: true,
            binary: false,
            truncated: false,
            deleted: false,
            mod_time: 0,
            size: 0,
            lines: Vec::new(),
            saved_lines: Vec::new(),
            line_diffs: Vec::new(),
            added_count: 0,
            modified_count: 0,
            deleted_count: 0,
            dirty: false,
            saving: false,
            follow_edits: true,
            external_conflict: false,
            pending_remote: None,
            cursor_line: 0,
            cursor_col: 0,
            scroll_x: 0.0,
            max_line_cols: 0,
            scroll_handle: UniformListScrollHandle::new(),
            search_open: false,
            search_query: String::new(),
            search_matches: Vec::new(),
            search_idx: 0,
            font_size,
            font_family,
            editor_scroll_speed: editor_scroll_speed.clamp(0.25, 3.0),
            status_toast: None,
            focus_handle,
            on_context_menu: None,
        };
        pane.start_watch(cx);
        pane
    }

    pub fn set_scroll_speed(&mut self, speed: f32) {
        self.editor_scroll_speed = speed.clamp(0.25, 3.0);
    }

    pub fn set_on_context_menu(
        &mut self,
        cb: impl Fn(gpui::Point<Pixels>, &mut Window, &mut App) + 'static,
    ) {
        self.on_context_menu = Some(Rc::new(cb));
    }

    pub fn copy_all(&mut self, cx: &mut Context<Self>) {
        let content = self.lines.join("\n");
        let _ = clipboard::write_clipboard_text(&content);
        self.set_toast(format!("Copied {} lines", self.lines.len()), false, cx);
    }

    pub fn open_search(&mut self, cx: &mut Context<Self>) {
        self.search_open = true;
        cx.notify();
    }

    pub fn rename_path(&mut self, new_path: String, cx: &mut Context<Self>) {
        self.path = new_path;
        self.start_watch(cx);
        cx.notify();
    }

    pub fn file_name(&self) -> String {
        self.path
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.path)
            .to_string()
    }

    pub fn set_font(&mut self, size: Pixels, family: String, cx: &mut Context<Self>) {
        if self.font_size != size || self.font_family != family {
            self.font_size = size;
            self.font_family = family;
            cx.notify();
        }
    }

    pub fn toggle_follow_edits(&mut self, cx: &mut Context<Self>) {
        self.follow_edits = !self.follow_edits;
        cx.notify();
    }

    fn start_watch(&mut self, cx: &mut Context<Self>) {
        if let Some(prev) = self.stop_tx.take() {
            let _ = prev.send(());
        }
        let (stop_tx, mut ev_rx) = self.client.spawn_file_watch(&self.rt, self.path.clone());
        self.stop_tx = Some(stop_tx);

        cx.spawn(async move |this, cx| {
            while let Some(ev) = ev_rx.recv().await {
                let alive = this.update(cx, |pane, cx| {
                    match ev {
                        FileWatchEvent::Connected { live_ws } => {
                            pane.live_ws = live_ws;
                        }
                        FileWatchEvent::Change(prev) => {
                            pane.apply_remote_snapshot(prev, cx);
                        }
                        FileWatchEvent::Deleted(_) => {
                            pane.loading = false;
                            pane.deleted = true;
                            pane.set_toast("File deleted on server".into(), true, cx);
                        }
                        FileWatchEvent::Error(err) => {
                            pane.loading = false;
                            pane.set_toast(format!("Watch error: {err}"), true, cx);
                        }
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn split_lines(content: &str) -> Vec<String> {
        if content.is_empty() {
            return vec![String::new()];
        }
        content
            .replace("\r\n", "\n")
            .split('\n')
            .map(|s| s.to_string())
            .collect()
    }

    fn apply_remote_snapshot(&mut self, prev: FilePreview, cx: &mut Context<Self>) {
        let was_loading = self.loading;
        self.loading = false;
        self.deleted = false;
        self.binary = prev.binary;
        self.truncated = prev.truncated;
        self.size = prev.size;

        let incoming_lines = if prev.binary {
            Vec::new()
        } else {
            Self::split_lines(&prev.content)
        };

        if self.dirty && !was_loading {
            if incoming_lines != self.saved_lines {
                self.external_conflict = true;
                self.pending_remote = Some(prev);
                self.set_toast(
                    "Changed on server — click Reload or Ctrl+Shift+S to overwrite".into(),
                    true,
                    cx,
                );
            }
            return;
        }

        self.mod_time = prev.mod_time;
        if was_loading {
            self.lines = incoming_lines.clone();
            self.saved_lines = incoming_lines;
            self.line_diffs = vec![LineDiff::Unchanged; self.lines.len()];
            self.added_count = 0;
            self.modified_count = 0;
            self.deleted_count = 0;
        } else {
            let diff = compute_line_diff(&self.lines, &incoming_lines);
            self.lines = incoming_lines.clone();
            self.saved_lines = incoming_lines;
            self.line_diffs = diff.marks;
            self.added_count = diff.added;
            self.modified_count = diff.modified;
            self.deleted_count = diff.deleted;
            self.external_conflict = false;
            self.pending_remote = None;
            self.cursor_line = self.cursor_line.min(self.lines.len().saturating_sub(1));
            self.clamp_cursor_col();
            if self.follow_edits {
                if let Some(first_line) = diff.first_changed {
                    self.scroll_handle
                        .scroll_to_item(first_line, ScrollStrategy::Center);
                }
            }
        }
        self.recompute_max_line_cols();
        self.recompute_search_matches();
    }

    pub fn reload_from_remote(&mut self, cx: &mut Context<Self>) {
        if let Some(prev) = self.pending_remote.take() {
            self.dirty = false;
            self.external_conflict = false;
            self.apply_remote_snapshot(prev, cx);
            self.set_toast("Reloaded latest remote changes".into(), false, cx);
            return;
        }
        let client = self.client.clone();
        let path = self.path.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.rt.spawn(async move {
            let _ = tx.send(client.preview_file(&path).await.map_err(|e| e.to_string()));
        });
        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.await {
                let _ = this.update(cx, |pane, cx| match res {
                    Ok(prev) => {
                        pane.dirty = false;
                        pane.external_conflict = false;
                        pane.apply_remote_snapshot(prev, cx);
                        pane.set_toast("Reloaded".into(), false, cx);
                    }
                    Err(e) => pane.set_toast(format!("Reload failed: {e}"), true, cx),
                });
            }
        })
        .detach();
    }

    pub fn save(&mut self, force: bool, cx: &mut Context<Self>) {
        if self.saving || self.binary {
            return;
        }
        let content = self.lines.join("\n");
        let client = self.client.clone();
        let path = self.path.clone();
        let expected_mod = if force { 0 } else { self.mod_time };
        self.saving = true;
        cx.notify();

        let (tx, rx) = tokio::sync::oneshot::channel();
        self.rt.spawn(async move {
            let _ = tx.send(
                client
                    .write_file(&path, &content, expected_mod)
                    .await
                    .map_err(|e| e.to_string()),
            );
        });

        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.await {
                let _ = this.update(cx, |pane, cx| {
                    pane.saving = false;
                    match res {
                        Ok(resp) => {
                            let diff = compute_line_diff(&pane.saved_lines, &pane.lines);
                            pane.saved_lines = pane.lines.clone();
                            pane.line_diffs = diff.marks;
                            pane.added_count = diff.added;
                            pane.modified_count = diff.modified;
                            pane.deleted_count = diff.deleted;
                            pane.mod_time = resp.mod_time;
                            pane.size = resp.size;
                            pane.dirty = false;
                            pane.external_conflict = false;
                            pane.pending_remote = None;
                            pane.set_toast("Saved to server".into(), false, cx);
                        }
                        Err(e) => {
                            if e.contains("HTTP 409") {
                                pane.external_conflict = true;
                                pane.set_toast(
                                    "Conflict: changed on server (Ctrl+Shift+S to force save)".into(),
                                    true,
                                    cx,
                                );
                            } else {
                                pane.set_toast(format!("Save failed: {e}"), true, cx);
                            }
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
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

    fn clamp_cursor_col(&mut self) {
        let char_len = self
            .lines
            .get(self.cursor_line)
            .map(|l| l.chars().count())
            .unwrap_or(0);
        self.cursor_col = self.cursor_col.min(char_len);
    }

    fn char_to_byte(s: &str, char_idx: usize) -> usize {
        s.char_indices()
            .nth(char_idx)
            .map(|(b, _)| b)
            .unwrap_or(s.len())
    }

    fn char_width_px(&self) -> f32 {
        (f32::from(self.font_size) * 0.72).max(6.5)
    }

    fn code_viewport_width(&self) -> f32 {
        let total = f32::from(self.scroll_handle.0.borrow().base_handle.bounds().size.width);
        let fallback = if total > 60.0 { total } else { 520.0 };
        (fallback - 48.0).max(120.0)
    }

    fn content_width_px(&self) -> f32 {
        (self.max_line_cols as f32) * self.char_width_px() + 64.0
    }

    fn max_scroll_x(&self) -> f32 {
        (self.content_width_px() - self.code_viewport_width()).max(0.0)
    }

    fn recompute_max_line_cols(&mut self) {
        self.max_line_cols = self
            .lines
            .iter()
            .map(|l| expanded_line_len(l))
            .max()
            .unwrap_or(0);
        let max_x = self.max_scroll_x();
        self.scroll_x = self.scroll_x.clamp(0.0, max_x);
    }

    fn scroll_horizontal_by(&mut self, delta_px: f32) -> bool {
        let max_x = self.max_scroll_x();
        let next = (self.scroll_x + delta_px).clamp(0.0, max_x);
        if (next - self.scroll_x).abs() >= 0.5 {
            self.scroll_x = next;
            true
        } else {
            false
        }
    }

    fn ensure_cursor_visible_x(&mut self) {
        let vis_col = self
            .lines
            .get(self.cursor_line)
            .map(|l| expanded_visual_col(l, self.cursor_col))
            .unwrap_or(0);
        let caret_x = vis_col as f32 * self.char_width_px();
        let vp_w = self.code_viewport_width();
        let max_x = self.max_scroll_x();
        self.scroll_x = clamp_scroll_x_for_cursor(self.scroll_x, caret_x, vp_w, max_x);
    }

    fn on_scroll_wheel(
        &mut self,
        event: &ScrollWheelEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let speed = self.editor_scroll_speed.clamp(0.25, 3.0);
        let step_px = self.char_width_px() * 4.5;
        let row_h = (f32::from(self.font_size) * 1.48).round().max(14.0);
        let (dx_px, dy_px, dy_vert_px) = match event.delta {
            ScrollDelta::Lines(pt) => (pt.x * step_px, pt.y * step_px, pt.y * row_h),
            ScrollDelta::Pixels(pt) => (f32::from(pt.x), f32::from(pt.y), f32::from(pt.y)),
        };
        let horiz = if dx_px.abs() > 0.01 {
            -dx_px * speed
        } else if event.modifiers.shift && dy_px.abs() > 0.01 {
            -dy_px * speed
        } else {
            0.0
        };
        if horiz.abs() > 0.01 {
            if event.modifiers.shift {
                cx.stop_propagation();
            }
            if self.scroll_horizontal_by(horiz) {
                cx.notify();
            }
            return;
        }
        // Apply custom vertical scroll multiplier cleanly via UniformList's base ScrollHandle.
        if !event.modifiers.shift && dy_vert_px.abs() > 0.01 && (speed - 1.0).abs() > 0.01 {
            cx.stop_propagation();
            let base = &self.scroll_handle.0.borrow().base_handle;
            let off = base.offset();
            let max_off = base.max_offset();
            let next_y = (off.y + px(dy_vert_px * speed)).clamp(-max_off.height, px(0.0));
            if next_y != off.y {
                base.set_offset(gpui::point(off.x, next_y));
                cx.notify();
            }
        }
    }

    fn mark_local_edit(&mut self) {
        self.dirty = self.lines != self.saved_lines;
        let diff = compute_line_diff(&self.saved_lines, &self.lines);
        self.line_diffs = diff.marks;
        self.added_count = diff.added;
        self.modified_count = diff.modified;
        self.deleted_count = diff.deleted;
        self.recompute_max_line_cols();
        self.ensure_cursor_visible_x();
        self.recompute_search_matches();
    }

    fn recompute_search_matches(&mut self) {
        self.search_matches.clear();
        let q = self.search_query.trim().to_lowercase();
        if q.is_empty() {
            self.search_idx = 0;
            return;
        }
        for (i, line) in self.lines.iter().enumerate() {
            if line.to_lowercase().contains(&q) {
                self.search_matches.push(i);
            }
        }
        if self.search_idx >= self.search_matches.len() {
            self.search_idx = 0;
        }
    }

    fn jump_search(&mut self, delta: isize) {
        if self.search_matches.is_empty() {
            return;
        }
        let len = self.search_matches.len() as isize;
        self.search_idx = ((self.search_idx as isize + delta).rem_euclid(len)) as usize;
        let line_idx = self.search_matches[self.search_idx];
        self.cursor_line = line_idx;
        self.clamp_cursor_col();
        self.scroll_handle
            .scroll_to_item(line_idx, ScrollStrategy::Center);
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let key = ks.key.to_ascii_lowercase();
        let mods = ks.modifiers;

        // Let workspace-level shortcuts bubble up.
        if (mods.control || mods.platform)
            && !mods.alt
            && matches!(key.as_str(), "k" | "b" | "d" | "\\" | "n" | "=" | "+" | "-" | "0" | ",")
        {
            return;
        }
        if key == "f1" && !mods.control && !mods.alt && !mods.shift {
            return;
        }

        // Ctrl+S / Ctrl+Shift+S -> save to server.
        if (mods.control || mods.platform) && !mods.alt && key == "s" {
            cx.stop_propagation();
            self.save(mods.shift, cx);
            return;
        }

        // Ctrl+F -> toggle find bar.
        if (mods.control || mods.platform) && !mods.alt && key == "f" {
            cx.stop_propagation();
            self.search_open = !self.search_open;
            if self.search_open {
                self.recompute_search_matches();
            }
            cx.notify();
            return;
        }

        // Handle typing inside inline search bar when open.
        if self.search_open {
            match key.as_str() {
                "escape" => {
                    cx.stop_propagation();
                    self.search_open = false;
                    cx.notify();
                    return;
                }
                "enter" | "return" => {
                    cx.stop_propagation();
                    self.jump_search(if mods.shift { -1 } else { 1 });
                    cx.notify();
                    return;
                }
                "backspace" => {
                    cx.stop_propagation();
                    self.search_query.pop();
                    self.recompute_search_matches();
                    if let Some(&first) = self.search_matches.first() {
                        self.scroll_handle
                            .scroll_to_item(first, ScrollStrategy::Center);
                    }
                    cx.notify();
                    return;
                }
                _ if !mods.control && !mods.alt && !mods.platform => {
                    if let Some(ch_str) = ks.key_char.as_deref() {
                        if !ch_str.is_empty() && !ch_str.chars().any(|c| c.is_control()) {
                            cx.stop_propagation();
                            self.search_query.push_str(ch_str);
                            self.recompute_search_matches();
                            if let Some(&first) = self.search_matches.first() {
                                self.scroll_handle
                                    .scroll_to_item(first, ScrollStrategy::Center);
                            }
                            cx.notify();
                            return;
                        }
                    }
                }
                _ => {}
            }
        }

        if self.binary || self.lines.is_empty() {
            return;
        }

        // Ctrl+C copies current line.
        if (mods.control || mods.platform) && !mods.alt && key == "c" {
            cx.stop_propagation();
            if let Some(line) = self.lines.get(self.cursor_line) {
                let _ = clipboard::write_clipboard_text(line);
                self.set_toast("Copied line".into(), false, cx);
            }
            return;
        }

        // Ctrl+V pastes clipboard text at cursor.
        if (mods.control || mods.platform) && !mods.alt && key == "v" {
            cx.stop_propagation();
            if let Ok(clipboard::ClipboardPayload::Text(txt)) = clipboard::read_clipboard() {
                let clean = txt.replace("\r\n", "\n");
                let mut parts = clean.split('\n');
                if let Some(first) = parts.next() {
                    let b_idx = Self::char_to_byte(&self.lines[self.cursor_line], self.cursor_col);
                    let tail = self.lines[self.cursor_line][b_idx..].to_string();
                    self.lines[self.cursor_line].truncate(b_idx);
                    self.lines[self.cursor_line].push_str(first);
                    let rest: Vec<&str> = parts.collect();
                    if rest.is_empty() {
                        self.cursor_col += first.chars().count();
                        self.lines[self.cursor_line].push_str(&tail);
                    } else {
                        for (offset, part) in rest.iter().enumerate() {
                            self.lines
                                .insert(self.cursor_line + 1 + offset, (*part).to_string());
                        }
                        self.cursor_line += rest.len();
                        self.cursor_col = self.lines[self.cursor_line].chars().count();
                        self.lines[self.cursor_line].push_str(&tail);
                    }
                    self.mark_local_edit();
                    cx.notify();
                }
            }
            return;
        }

        match key.as_str() {
            "up" => {
                cx.stop_propagation();
                self.cursor_line = self.cursor_line.saturating_sub(1);
                self.clamp_cursor_col();
                self.scroll_handle
                    .scroll_to_item(self.cursor_line, ScrollStrategy::Center);
                cx.notify();
            }
            "down" => {
                cx.stop_propagation();
                if self.cursor_line + 1 < self.lines.len() {
                    self.cursor_line += 1;
                    self.clamp_cursor_col();
                    self.scroll_handle
                        .scroll_to_item(self.cursor_line, ScrollStrategy::Center);
                    cx.notify();
                }
            }
            "pageup" => {
                cx.stop_propagation();
                self.cursor_line = self.cursor_line.saturating_sub(24);
                self.clamp_cursor_col();
                self.scroll_handle
                    .scroll_to_item(self.cursor_line, ScrollStrategy::Center);
                cx.notify();
            }
            "pagedown" => {
                cx.stop_propagation();
                self.cursor_line = (self.cursor_line + 24).min(self.lines.len().saturating_sub(1));
                self.clamp_cursor_col();
                self.scroll_handle
                    .scroll_to_item(self.cursor_line, ScrollStrategy::Center);
                cx.notify();
            }
            "left" => {
                cx.stop_propagation();
                if self.cursor_col > 0 {
                    self.cursor_col -= 1;
                } else if self.cursor_line > 0 {
                    self.cursor_line -= 1;
                    self.cursor_col = self.lines[self.cursor_line].chars().count();
                }
                self.ensure_cursor_visible_x();
                cx.notify();
            }
            "right" => {
                cx.stop_propagation();
                let len = self.lines[self.cursor_line].chars().count();
                if self.cursor_col < len {
                    self.cursor_col += 1;
                } else if self.cursor_line + 1 < self.lines.len() {
                    self.cursor_line += 1;
                    self.cursor_col = 0;
                }
                self.ensure_cursor_visible_x();
                cx.notify();
            }
            "home" => {
                cx.stop_propagation();
                self.cursor_col = 0;
                self.ensure_cursor_visible_x();
                cx.notify();
            }
            "end" => {
                cx.stop_propagation();
                self.cursor_col = self.lines[self.cursor_line].chars().count();
                self.ensure_cursor_visible_x();
                cx.notify();
            }
            "backspace" if !mods.control && !mods.alt => {
                cx.stop_propagation();
                if self.cursor_col > 0 {
                    let b_end = Self::char_to_byte(&self.lines[self.cursor_line], self.cursor_col);
                    let b_start =
                        Self::char_to_byte(&self.lines[self.cursor_line], self.cursor_col - 1);
                    self.lines[self.cursor_line].replace_range(b_start..b_end, "");
                    self.cursor_col -= 1;
                    self.mark_local_edit();
                } else if self.cursor_line > 0 {
                    let cur = self.lines.remove(self.cursor_line);
                    self.cursor_line -= 1;
                    self.cursor_col = self.lines[self.cursor_line].chars().count();
                    self.lines[self.cursor_line].push_str(&cur);
                    self.mark_local_edit();
                }
                cx.notify();
            }
            "delete" if !mods.control && !mods.alt => {
                cx.stop_propagation();
                let len = self.lines[self.cursor_line].chars().count();
                if self.cursor_col < len {
                    let b_start = Self::char_to_byte(&self.lines[self.cursor_line], self.cursor_col);
                    let b_end =
                        Self::char_to_byte(&self.lines[self.cursor_line], self.cursor_col + 1);
                    self.lines[self.cursor_line].replace_range(b_start..b_end, "");
                    self.mark_local_edit();
                } else if self.cursor_line + 1 < self.lines.len() {
                    let next = self.lines.remove(self.cursor_line + 1);
                    self.lines[self.cursor_line].push_str(&next);
                    self.mark_local_edit();
                }
                cx.notify();
            }
            "enter" | "return" if !mods.control && !mods.alt => {
                cx.stop_propagation();
                let b_idx = Self::char_to_byte(&self.lines[self.cursor_line], self.cursor_col);
                let indent: String = self.lines[self.cursor_line]
                    .chars()
                    .take_while(|c| *c == ' ' || *c == '\t')
                    .collect();
                let tail = self.lines[self.cursor_line][b_idx..].to_string();
                self.lines[self.cursor_line].truncate(b_idx);
                let new_line = format!("{indent}{tail}");
                let new_col = indent.chars().count();
                self.lines.insert(self.cursor_line + 1, new_line);
                self.cursor_line += 1;
                self.cursor_col = new_col;
                self.mark_local_edit();
                self.scroll_handle
                    .scroll_to_item(self.cursor_line, ScrollStrategy::Center);
                cx.notify();
            }
            "tab" if !mods.control && !mods.alt => {
                cx.stop_propagation();
                let indent = if file_extension(&self.path) == "go" {
                    "\t"
                } else {
                    "    "
                };
                let b_idx = Self::char_to_byte(&self.lines[self.cursor_line], self.cursor_col);
                self.lines[self.cursor_line].insert_str(b_idx, indent);
                self.cursor_col += indent.chars().count();
                self.mark_local_edit();
                cx.notify();
            }
            _ if !mods.control && !mods.alt && !mods.platform => {
                let text = ks.key_char.as_deref().or_else(|| {
                    if key == "space" {
                        Some(" ")
                    } else {
                        None
                    }
                });
                if let Some(txt) = text {
                    if !txt.is_empty() && !txt.chars().any(|c| c.is_control()) {
                        cx.stop_propagation();
                        let b_idx =
                            Self::char_to_byte(&self.lines[self.cursor_line], self.cursor_col);
                        self.lines[self.cursor_line].insert_str(b_idx, txt);
                        self.cursor_col += txt.chars().count();
                        self.mark_local_edit();
                        cx.notify();
                    }
                }
            }
            _ => {}
        }
    }
}

impl Drop for EditorPane {
    fn drop(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
    }
}

impl Focusable for EditorPane {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for EditorPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        let line_count = self.lines.len();
        let line_h = px((f32::from(self.font_size) * 1.42).round().max(14.0));
        let font_sz = self.font_size;
        let font_fam: SharedString = self.font_family.clone().into();
        let ext = file_extension(&self.path).to_string();
        let cur_line = self.cursor_line;
        let cur_col = self.cursor_col;
        let search_q = if self.search_open && !self.search_query.trim().is_empty() {
            Some(self.search_query.trim().to_lowercase())
        } else {
            None
        };

        let max_scroll_x = self.max_scroll_x();
        let scroll_x = self.scroll_x.clamp(0.0, max_scroll_x);
        let vp_w = self.code_viewport_width();
        let content_w = self.content_width_px().max(vp_w);
        let show_hscroll = !self.loading && !self.binary && max_scroll_x > 0.5;
        let thumb_frac = (vp_w / content_w).clamp(0.08, 1.0);
        let thumb_left_frac = if max_scroll_x > 0.0 {
            (scroll_x / max_scroll_x).clamp(0.0, 1.0) * (1.0 - thumb_frac)
        } else {
            0.0
        };

        div()
            .id(SharedString::from(format!("editor-pane-{}", self.path)))
            .track_focus(&self.focus_handle)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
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
            .relative()
            .flex_1()
            .size_full()
            .bg(theme::bg_canvas())
            .flex()
            .flex_col()
            .overflow_hidden()
            // Inline Ctrl+F search widget (top-right, scaled & rounded)
            .when(self.search_open, |el| {
                let match_label = if self.search_query.is_empty() {
                    "Type to find...".to_string()
                } else if self.search_matches.is_empty() {
                    "No results".to_string()
                } else {
                    format!("{}/{}", self.search_idx + 1, self.search_matches.len())
                };
                el.child(
                    div()
                        .h(theme::s(32.0))
                        .px(theme::s(10.0))
                        .bg(theme::bg_surface())
                        .border_b_1()
                        .border_color(theme::border_strong())
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(theme::s(8.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(theme::s(6.0))
                                .child(icons::icon(icons::SEARCH, 13.0, theme::ink_secondary()))
                                .child(
                                    div()
                                        .min_w(theme::s(180.0))
                                        .px(theme::s(7.0))
                                        .py(theme::s(2.5))
                                        .rounded(theme::s(5.0))
                                        .bg(theme::bg_input())
                                        .border_1()
                                        .border_color(theme::accent())
                                        .font_family(theme::mono_font_family())
                                        .text_size(theme::st(11.0))
                                        .text_color(theme::ink_bright())
                                        .child(SharedString::from(if self.search_query.is_empty() {
                                            "Find...".to_string()
                                        } else {
                                            self.search_query.clone()
                                        })),
                                )
                                .child(
                                    div()
                                        .font_family(theme::mono_font_family())
                                        .text_size(theme::st(10.5))
                                        .text_color(theme::ink_muted())
                                        .child(SharedString::from(match_label)),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(theme::s(4.0))
                                .child(
                                    div()
                                        .px(theme::s(7.0))
                                        .py(theme::s(2.5))
                                        .rounded(theme::s(5.0))
                                        .hover(|s| s.bg(theme::bg_elevated()))
                                        .text_size(theme::st(10.5))
                                        .text_color(theme::ink_secondary())
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.jump_search(-1);
                                                cx.notify();
                                            }),
                                        )
                                        .child("Prev"),
                                )
                                .child(
                                    div()
                                        .px(theme::s(7.0))
                                        .py(theme::s(2.5))
                                        .rounded(theme::s(5.0))
                                        .hover(|s| s.bg(theme::bg_elevated()))
                                        .text_size(theme::st(10.5))
                                        .text_color(theme::ink_secondary())
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.jump_search(1);
                                                cx.notify();
                                            }),
                                        )
                                        .child("Next"),
                                )
                                .child(
                                    div()
                                        .w(theme::s(20.0))
                                        .h(theme::s(20.0))
                                        .rounded(theme::s(5.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .hover(|s| s.bg(theme::bg_elevated()))
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.search_open = false;
                                                cx.notify();
                                            }),
                                        )
                                        .child(icons::icon(icons::CLOSE, 12.0, theme::ink_muted())),
                                ),
                        ),
                )
            })
            // Body: loading / binary / virtualized code lines
            .child(if self.loading {
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(theme::st(12.0))
                    .text_color(theme::ink_muted())
                    .child("Loading remote file...")
                    .into_any_element()
            } else if self.binary {
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(theme::st(12.0))
                    .text_color(theme::ink_muted())
                    .child("Binary file — text editor unavailable.")
                    .into_any_element()
            } else {
                let entity = cx.entity().clone();
                uniform_list(
                    SharedString::from(format!("ed-lines-{}", self.path)),
                    line_count,
                    cx.processor(move |this, range: std::ops::Range<usize>, _window, _cx| {
                        let mut rows = Vec::with_capacity(range.len());
                        for idx in range {
                            let line_text = this
                                .lines
                                .get(idx)
                                .map(String::as_str)
                                .unwrap_or("");
                            let diff = this
                                .line_diffs
                                .get(idx)
                                .copied()
                                .unwrap_or(LineDiff::Unchanged);
                            let is_cur = idx == cur_line;
                            let is_match = search_q
                                .as_deref()
                                .map(|q| line_text.to_lowercase().contains(q))
                                .unwrap_or(false);
                            let row_bg = match diff {
                                LineDiff::Added => Some(theme::diff_added_bg()),
                                LineDiff::Modified => Some(theme::diff_modified_bg()),
                                _ if is_match => Some(theme::selection_match_tint()),
                                _ if is_cur && focused => Some(theme::bg_active_line()),
                                _ => None,
                            };
                            let gutter_bar = match diff {
                                LineDiff::Added => Some(theme::diff_added_bar()),
                                LineDiff::Modified => Some(theme::diff_modified_bar()),
                                LineDiff::DeletedAbove => Some(theme::diff_deleted_bar()),
                                LineDiff::Unchanged => None,
                            };

                            let display_line = line_text.replace('\t', "    ");
                            let tokens = tokenize_line(&display_line, &ext);
                            let ent = entity.clone();

                            let mut line_content = div()
                                .h_full()
                                .ml(px(-scroll_x))
                                .flex()
                                .items_center()
                                .whitespace_nowrap()
                                .font_family(font_fam.clone())
                                .text_size(font_sz);

                            if is_cur && focused {
                                // Show exact caret marker on the active editing line.
                                let byte_pos = Self::char_to_byte(line_text, cur_col);
                                let left_str = line_text[..byte_pos].replace('\t', "    ");
                                let right_str = line_text[byte_pos..].replace('\t', "    ");
                                for (seg, col) in tokenize_line(&left_str, &ext) {
                                    if !left_str.is_empty() {
                                        line_content = line_content
                                            .child(div().text_color(col).child(SharedString::from(seg)));
                                    }
                                }
                                line_content = line_content.child(
                                    div()
                                        .w(px(1.5))
                                        .h(line_h - px(2.0))
                                        .bg(theme::accent_link()),
                                );
                                if !right_str.is_empty() {
                                    for (seg, col) in tokenize_line(&right_str, &ext) {
                                        line_content = line_content
                                            .child(div().text_color(col).child(SharedString::from(seg)));
                                    }
                                }
                            } else {
                                for (seg, col) in tokens {
                                    line_content = line_content
                                        .child(div().text_color(col).child(SharedString::from(seg)));
                                }
                            }

                            let mut row = div()
                                .id(SharedString::from(format!("ed-row-{idx}")))
                                .w_full()
                                .h(line_h)
                                .flex()
                                .items_center()
                                .cursor_text()
                                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                    ent.update(cx, |ed, cx| {
                                        ed.cursor_line = idx;
                                        ed.cursor_col = ed
                                            .lines
                                            .get(idx)
                                            .map(|l| l.chars().count())
                                            .unwrap_or(0);
                                        ed.focus_handle.focus(window);
                                        cx.notify();
                                    });
                                });

                            if let Some(bg) = row_bg {
                                row = row.bg(bg);
                            }

                            row = row
                                // 3px VS Code Diff Gutter Bar
                                .child(
                                    div()
                                        .w(px(4.0))
                                        .h_full()
                                        .flex_shrink_0()
                                        .when(diff == LineDiff::DeletedAbove, |g| {
                                            g.child(
                                                div()
                                                    .w(px(4.0))
                                                    .h(px(3.0))
                                                    .bg(theme::diff_deleted_bar()),
                                            )
                                        })
                                        .when(
                                            diff != LineDiff::DeletedAbove && gutter_bar.is_some(),
                                            |g| g.bg(gutter_bar.unwrap()),
                                        ),
                                )
                                // Line number column
                                .child(
                                    div()
                                        .w(px(44.0))
                                        .pr(px(10.0))
                                        .flex_shrink_0()
                                        .flex()
                                        .justify_end()
                                        .font_family(theme::mono_font_family())
                                        .text_size(px((f32::from(font_sz) - 0.5).max(8.0)))
                                        .text_color(if is_cur {
                                            theme::ink_primary()
                                        } else {
                                            theme::ink_muted()
                                        })
                                        .child(SharedString::from((idx + 1).to_string())),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .h_full()
                                        .overflow_hidden()
                                        .child(line_content),
                                );

                            rows.push(row);
                        }
                        rows
                    }),
                )
                .track_scroll(self.scroll_handle.clone())
                .on_scroll_wheel(cx.listener(Self::on_scroll_wheel))
                .flex_1()
                .h_full()
                .py(px(6.0))
                .into_any_element()
            })
            // Draggable & clickable VS Code horizontal scrollbar (shown whenever long lines overflow)
            .when(show_hscroll, |el| {
                el.child(
                    div()
                        .h(px(12.0))
                        .w_full()
                        .flex_shrink_0()
                        .bg(theme::bg_canvas())
                        .border_t_1()
                        .border_color(theme::border_subtle())
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .w(px(48.0))
                                .h_full()
                                .flex_shrink_0()
                                .border_r_1()
                                .border_color(theme::border_subtle()),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("ed-hscroll-{}", self.path)))
                                .relative()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .px(px(2.0))
                                .py(px(2.0))
                                .cursor(CursorStyle::PointingHand)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                                        cx.stop_propagation();
                                        let b = this.scroll_handle.0.borrow().base_handle.bounds();
                                        let track_x = f32::from(b.origin.x) + 48.0;
                                        let track_w = (f32::from(b.size.width) - 48.0).max(1.0);
                                        let rel = ((f32::from(ev.position.x) - track_x) / track_w)
                                            .clamp(0.0, 1.0);
                                        let max_x = this.max_scroll_x();
                                        this.scroll_x = (rel * max_x).clamp(0.0, max_x);
                                        cx.notify();
                                    }),
                                )
                                .on_drag(DragEditorScrollX, |_, _, _, cx| cx.new(|_| EmptyDrag))
                                .on_drag_move::<DragEditorScrollX>(cx.listener(
                                    |this, ev: &DragMoveEvent<DragEditorScrollX>, _, cx| {
                                        let track_w = f32::from(ev.bounds.size.width).max(1.0);
                                        let rel = (f32::from(
                                            ev.event.position.x - ev.bounds.origin.x,
                                        ) / track_w)
                                            .clamp(0.0, 1.0);
                                        let max_x = this.max_scroll_x();
                                        let next = (rel * max_x).clamp(0.0, max_x);
                                        if (next - this.scroll_x).abs() >= 0.5 {
                                            this.scroll_x = next;
                                            cx.notify();
                                        }
                                    },
                                ))
                                .child(
                                    div()
                                        .relative()
                                        .size_full()
                                        .child(
                                            div()
                                                .absolute()
                                                .top_0()
                                                .bottom_0()
                                                .left(gpui::relative(thumb_left_frac))
                                                .w(gpui::relative(thumb_frac))
                                                .rounded(px(4.0))
                                                .bg(theme::border_widget())
                                                .hover(|s| s.bg(theme::accent())),
                                        ),
                                ),
                        ),
                )
            })
            // Bottom-right toast notification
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
                        .text_size(theme::st(11.5))
                        .text_color(if is_err {
                            theme::danger()
                        } else {
                            theme::ink_primary()
                        })
                        .child(SharedString::from(msg)),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_added_modified_and_deleted_line_diffs() {
        let old: Vec<String> = ["a", "b", "c", "d"].iter().map(|s| s.to_string()).collect();
        let new: Vec<String> = ["a", "b_mod", "c", "d", "e"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let res = compute_line_diff(&old, &new);
        assert_eq!(res.marks[0], LineDiff::Unchanged);
        assert_eq!(res.marks[1], LineDiff::Modified);
        assert_eq!(res.marks[2], LineDiff::Unchanged);
        assert_eq!(res.marks[4], LineDiff::Added);
        assert_eq!(res.modified, 1);
        assert_eq!(res.added, 1);
        assert_eq!(res.deleted, 0);
        assert_eq!(res.first_changed, Some(1));

        // Pure deletion marks anchor line as DeletedAbove.
        let shrunk: Vec<String> = ["a", "d"].iter().map(|s| s.to_string()).collect();
        let del = compute_line_diff(&old, &shrunk);
        assert_eq!(del.deleted, 2);
        assert_eq!(del.marks[1], LineDiff::DeletedAbove);
        assert_eq!(del.first_changed, Some(1));
    }

    #[test]
    fn horizontal_scroll_clamps_and_follows_cursor() {
        assert_eq!(expanded_line_len("\tabc"), 7);
        assert_eq!(expanded_visual_col("\tabc", 2), 5);
        // Caret moving right past viewport advances scroll_x
        let s1 = clamp_scroll_x_for_cursor(0.0, 480.0, 300.0, 600.0);
        assert!((s1 - 204.0).abs() < 0.01);
        // Caret moving back left brings scroll_x back cleanly
        let s2 = clamp_scroll_x_for_cursor(s1, 40.0, 300.0, 600.0);
        assert!((s2 - 16.0).abs() < 0.01);
        // Never exceeds max_scroll or drops below 0
        assert_eq!(clamp_scroll_x_for_cursor(0.0, 9999.0, 300.0, 600.0), 600.0);
        assert_eq!(clamp_scroll_x_for_cursor(200.0, 0.0, 300.0, 600.0), 0.0);
    }
}
