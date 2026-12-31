use gpui::{
    div, img, prelude::*, px, relative, uniform_list, Animation, App, Context, CursorStyle,
    DragMoveEvent, FocusHandle, Focusable, Image, ImageFormat, KeyDownEvent, LineLayout,
    MouseButton, ObjectFit, Pixels, RenderImage, Rgba, ScrollDelta, ScrollStrategy,
    ScrollWheelEvent, SharedString, StyledText, TextLayout, TextRun, UniformListScrollHandle,
    Window,
};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::runtime::Handle;
use tokio::sync::mpsc;

use crate::client::{FilePreview, FileWatchEvent, NodeClient};
use crate::icons;
use crate::settings::DesktopSettings;
use crate::terminal::{
    clipboard,
    emulator::{match_tab_hotkey, normalize_hotkey},
};
use crate::theme;
use crate::views::drag::EmptyDrag;
use crate::views::tooltip;
use crate::views::ui;

const TRUNCATED_READONLY_TOAST: &str = "File is truncated (read-only) — use Open on PC";

fn resolve_save_expected_mod(force: bool, mod_time: i64, truncated: bool) -> Result<i64, &'static str> {
    if truncated {
        return Err(TRUNCATED_READONLY_TOAST);
    }
    Ok(if force { 0 } else { mod_time })
}

fn insert_text_into_lines(
    lines: &mut Vec<String>,
    cursor_line: &mut usize,
    cursor_col: &mut usize,
    truncated: bool,
    txt: &str,
) -> Result<(), &'static str> {
    if truncated {
        return Err(TRUNCATED_READONLY_TOAST);
    }
    if lines.is_empty() {
        return Ok(());
    }
    *cursor_line = (*cursor_line).min(lines.len().saturating_sub(1));
    let clean = txt.replace("\r\n", "\n").replace('\r', "\n");
    let mut parts = clean.split('\n');
    if let Some(first) = parts.next() {
        let b_idx = EditorPane::char_to_byte(&lines[*cursor_line], *cursor_col);
        let tail = lines[*cursor_line][b_idx..].to_string();
        lines[*cursor_line].truncate(b_idx);
        lines[*cursor_line].push_str(first);
        let rest: Vec<&str> = parts.collect();
        if rest.is_empty() {
            *cursor_col += first.chars().count();
            lines[*cursor_line].push_str(&tail);
        } else {
            for (offset, part) in rest.iter().enumerate() {
                lines.insert(*cursor_line + 1 + offset, (*part).to_string());
            }
            *cursor_line += rest.len();
            *cursor_col = lines[*cursor_line].chars().count();
            lines[*cursor_line].push_str(&tail);
        }
    }
    Ok(())
}

const DIFF_BAR_WIDTH_PX: f32 = 4.0;

fn compute_gutter_width(line_count: usize, char_w: f32, min_w: f32) -> f32 {
    let digits = (line_count.max(1).ilog10() as usize + 1).max(3);
    ((digits as f32) * char_w.max(3.5) + 16.0)
        .ceil()
        .max(min_w.round())
}

fn should_bubble_editor_shortcut(
    key: &str,
    key_char: Option<&str>,
    ctrl: bool,
    alt: bool,
    shift: bool,
    platform: bool,
) -> bool {
    let lower = key.to_ascii_lowercase();
    let norm = normalize_hotkey(&lower, key_char);

    if match_tab_hotkey(&lower, key_char, ctrl, alt, shift, platform).is_some() {
        return true;
    }
    if alt && !ctrl && !platform && !shift && matches!(norm, Some('1'..='9' | 'r')) {
        return true;
    }
    if !ctrl && !alt && !shift && !platform && matches!(lower.as_str(), "f1" | "f11") {
        return true;
    }
    if (ctrl || platform) && !alt {
        if shift {
            // Note: Ctrl+Shift+K is intentionally excluded so EditorPane's delete-line stays reachable.
            if matches!(
                norm,
                Some('p' | 'o' | 'b' | 'd' | 'w' | 'n' | 'm' | 'j' | '\\' | '=' | '+' | '-' | '_' | '0' | ')')
            ) || matches!(lower.as_str(), "\\" | "=" | "+" | "-" | "_" | "0" | ")")
            {
                return true;
            }
        } else if matches!(
            norm,
            Some('w' | 'k' | 'b' | 'd' | '\\' | 'n' | '=' | '+' | '-' | '0' | ',')
        ) || matches!(lower.as_str(), "\\" | "," | "=" | "+" | "-" | "0")
        {
            return true;
        }
    }
    false
}

fn tab_spaces(tab_size: usize) -> &'static str {
    match tab_size {
        2 => "  ",
        8 => "        ",
        _ => "    ",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DragEditorScrollX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DragEditorScrollY;

#[derive(Clone, Debug)]
struct EditSnapshot {
    lines: Vec<String>,
    cursor_line: usize,
    cursor_col: usize,
    sel_anchor: Option<(usize, usize)>,
}

const MAX_UNDO_ENTRIES: usize = 64;
const MAX_UNDO_BYTES: usize = 4 * 1024 * 1024;
const MIN_UNDO_ENTRIES: usize = 8;

fn snapshot_approx_bytes(snap: &EditSnapshot) -> usize {
    snap.lines.iter().map(|l| l.len() + 24).sum::<usize>() + 64
}

fn trim_undo_stack(stack: &mut Vec<EditSnapshot>, max_entries: usize, max_bytes: usize) {
    while stack.len() > max_entries {
        stack.remove(0);
    }
    let mut total: usize = stack.iter().map(snapshot_approx_bytes).sum();
    while stack.len() > MIN_UNDO_ENTRIES && total > max_bytes {
        let removed = stack.remove(0);
        total = total.saturating_sub(snapshot_approx_bytes(&removed));
    }
}

pub const TAB_FLAG_DIRTY: u8 = 1 << 0;
pub const TAB_FLAG_HAS_DIFF: u8 = 1 << 1;

#[derive(Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Space,
    Word,
    Punct,
}

fn char_class(ch: char) -> CharClass {
    if ch.is_whitespace() {
        CharClass::Space
    } else if ch.is_alphanumeric() || ch == '_' {
        CharClass::Word
    } else {
        CharClass::Punct
    }
}

fn word_boundary_left(line: &str, col: usize) -> usize {
    let chars: Vec<char> = line.chars().collect();
    let mut i = col.min(chars.len());
    while i > 0 && chars[i - 1].is_whitespace() {
        i -= 1;
    }
    if i == 0 {
        return 0;
    }
    let cls = char_class(chars[i - 1]);
    while i > 0 && char_class(chars[i - 1]) == cls {
        i -= 1;
    }
    i
}

fn word_boundary_right(line: &str, col: usize) -> usize {
    let chars: Vec<char> = line.chars().collect();
    let len = chars.len();
    let mut i = col.min(len);
    if i >= len {
        return len;
    }
    let cls = char_class(chars[i]);
    if cls == CharClass::Space {
        while i < len && chars[i].is_whitespace() {
            i += 1;
        }
        return i;
    }
    while i < len && char_class(chars[i]) == cls {
        i += 1;
    }
    while i < len && chars[i].is_whitespace() {
        i += 1;
    }
    i
}

fn first_non_ws_col(line: &str) -> usize {
    line.chars().take_while(|c| *c == ' ' || *c == '\t').count()
}

fn expanded_visual_col(line: &str, char_col: usize, tab_size: usize) -> usize {
    let tw = tab_size.clamp(2, 8);
    let mut col = 0usize;
    for ch in line.chars().take(char_col) {
        if ch == '\t' {
            col += tw;
        } else {
            col += 1;
        }
    }
    col
}

fn expanded_line_len(line: &str, tab_size: usize) -> usize {
    let tw = tab_size.clamp(2, 8);
    line.chars().map(|c| if c == '\t' { tw } else { 1 }).sum()
}

#[cfg(test)]
fn visual_col_to_char_col(line: &str, target_vis_col: usize, tab_size: usize) -> usize {
    let tw = tab_size.clamp(2, 8);
    let mut vis = 0usize;
    let mut chars = 0usize;
    for ch in line.chars() {
        let w = if ch == '\t' { tw } else { 1 };
        if vis + w > target_vis_col {
            break;
        }
        vis += w;
        chars += 1;
    }
    chars
}

fn char_col_to_display_byte(line: &str, char_col: usize, tab_size: usize) -> usize {
    let tab_w = tab_spaces(tab_size).len();
    let mut bytes = 0usize;
    for ch in line.chars().take(char_col) {
        if ch == '\t' {
            bytes += tab_w;
        } else {
            bytes += ch.len_utf8();
        }
    }
    bytes
}

fn display_byte_to_char_col(line: &str, display_byte: usize, tab_size: usize) -> usize {
    let tab_w = tab_spaces(tab_size).len();
    let mut cur_bytes = 0usize;
    let mut col = 0usize;
    for ch in line.chars() {
        let step = if ch == '\t' { tab_w } else { ch.len_utf8() };
        if display_byte < cur_bytes + step {
            if display_byte.saturating_sub(cur_bytes) * 2 >= step {
                col += 1;
            }
            return col;
        }
        cur_bytes += step;
        col += 1;
    }
    col
}

fn closest_byte_for_x(layout: &LineLayout, x: Pixels) -> usize {
    let mut prev_index = 0usize;
    let mut prev_x = px(0.0);
    for run in layout.runs.iter() {
        for glyph in run.glyphs.iter() {
            if glyph.position.x >= x {
                return if glyph.position.x - x < x - prev_x {
                    glyph.index
                } else {
                    prev_index
                };
            }
            prev_index = glyph.index;
            prev_x = glyph.position.x;
        }
    }
    if layout.width - x < x - prev_x {
        layout.len
    } else {
        prev_index
    }
}

fn build_line_runs(display_line: &str, ext: &str, font: &gpui::Font) -> Vec<TextRun> {
    if display_line.is_empty() {
        return Vec::new();
    }
    let mut runs: Vec<TextRun> = Vec::with_capacity(8);
    let mut last_rgba: Option<Rgba> = None;
    tokenize_line_spans(display_line, ext, |seg_len, col| {
        if seg_len == 0 {
            return;
        }
        if last_rgba == Some(col) {
            if let Some(prev) = runs.last_mut() {
                prev.len += seg_len;
                return;
            }
        }
        last_rgba = Some(col);
        runs.push(TextRun {
            len: seg_len,
            font: font.clone(),
            color: col.into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    });
    runs
}

fn first_diff_col(old_line: &str, new_line: &str) -> usize {
    let mut col = 0usize;
    let mut a = old_line.chars();
    let mut b = new_line.chars();
    while let (Some(ca), Some(cb)) = (a.next(), b.next()) {
        if ca != cb {
            break;
        }
        col += 1;
    }
    col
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

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiffResult {
    pub marks: Vec<LineDiff>,
    pub added: usize,
    pub modified: usize,
    pub deleted: usize,
    pub first_changed: Option<usize>,
}

/// Contiguous L1d 64-bit line-hash tracker eliminating O(N) heap `String` pointer chases
/// on every keystroke in `EditorPane`.
#[derive(Clone, Debug, Default)]
pub struct IncrementalDiffState {
    saved_hashes: Vec<u64>,
    saved_table: Vec<(u64, u32)>,
    saved_unique: Vec<bool>,
    cur_hashes: Vec<u64>,
    pub result: DiffResult,
}

impl IncrementalDiffState {
    pub fn reset_saved(&mut self, saved: &[String]) {
        self.saved_hashes.clear();
        self.saved_hashes.reserve(saved.len());
        let cap = (saved.len().next_power_of_two() * 2).max(64);
        self.saved_table.clear();
        self.saved_table.resize(cap, (0, 0));
        let mask = cap - 1;

        for s in saved {
            let h = fast_line_hash(s);
            self.saved_hashes.push(h);
            let mut idx = (h as usize) & mask;
            loop {
                let slot = &mut self.saved_table[idx];
                if slot.1 == 0 {
                    *slot = (h, 1);
                    break;
                }
                if slot.0 == h {
                    slot.1 = slot.1.saturating_add(1);
                    break;
                }
                idx = (idx + 1) & mask;
            }
        }

        self.saved_unique.clear();
        self.saved_unique.reserve(saved.len());
        for &h in &self.saved_hashes {
            self.saved_unique.push(self.saved_hash_count(h) == 1);
        }

        self.cur_hashes.clear();
        self.cur_hashes.extend_from_slice(&self.saved_hashes);
        self.result.marks.clear();
        self.result.marks.resize(saved.len(), LineDiff::Unchanged);
        self.result.added = 0;
        self.result.modified = 0;
        self.result.deleted = 0;
        self.result.first_changed = None;
    }

    #[inline]
    fn saved_hash_count(&self, h: u64) -> u32 {
        if self.saved_table.is_empty() {
            return 0;
        }
        let mask = self.saved_table.len() - 1;
        let mut idx = (h as usize) & mask;
        loop {
            let slot = self.saved_table[idx];
            if slot.1 == 0 {
                return 0;
            }
            if slot.0 == h {
                return slot.1;
            }
            idx = (idx + 1) & mask;
        }
    }

    /// O(1) single-line typing update (~40ns) when `current.len() == saved.len()` and
    /// no structural shift occurred; seamlessly falls back to full `recompute` otherwise.
    pub fn notify_line_edited(
        &mut self,
        line_idx: usize,
        saved: &[String],
        current: &[String],
    ) -> &DiffResult {
        if saved.len() != current.len()
            || self.saved_hashes.len() != saved.len()
            || self.cur_hashes.len() != current.len()
            || self.result.marks.len() != current.len()
            || line_idx >= current.len()
            || self.result.added > 0
            || self.result.deleted > 0
        {
            return self.recompute(saved, current);
        }

        let new_h = fast_line_hash(&current[line_idx]);
        self.cur_hashes[line_idx] = new_h;
        let old_h = self.saved_hashes[line_idx];
        let is_same = new_h == old_h && current[line_idx] == saved[line_idx];

        if !is_same && (!self.saved_unique[line_idx] || self.saved_hash_count(new_h) > 0) {
            // Edited line could match a shifted line elsewhere; verify via full hash-trimmed recompute.
            return self.recompute(saved, current);
        }

        let prev_mark = self.result.marks[line_idx];
        if is_same {
            if prev_mark == LineDiff::Modified {
                self.result.marks[line_idx] = LineDiff::Unchanged;
                self.result.modified = self.result.modified.saturating_sub(1);
                if self.result.first_changed == Some(line_idx) {
                    self.result.first_changed = if self.result.modified == 0 {
                        None
                    } else {
                        self.result.marks[line_idx + 1..]
                            .iter()
                            .position(|&mk| mk != LineDiff::Unchanged)
                            .map(|rel| line_idx + 1 + rel)
                    };
                }
            }
        } else if prev_mark == LineDiff::Unchanged {
            self.result.marks[line_idx] = LineDiff::Modified;
            self.result.modified += 1;
            self.result.first_changed = Some(
                self.result
                    .first_changed
                    .map_or(line_idx, |fc| fc.min(line_idx)),
            );
        }
        &self.result
    }

    /// Recomputes `DiffResult` using contiguous L1d `saved_hashes` to skip unchanged
    /// prefix/suffix lines without chasing scattered `String` heap allocations.
    pub fn recompute(&mut self, saved: &[String], current: &[String]) -> &DiffResult {
        if self.saved_hashes.len() != saved.len() {
            self.reset_saved(saved);
        }
        let m = saved.len();
        let n = current.len();
        self.cur_hashes.resize(n, 0);
        for (i, s) in current.iter().enumerate() {
            self.cur_hashes[i] = fast_line_hash(s);
        }

        let mut prefix = 0usize;
        while prefix < m
            && prefix < n
            && self.saved_hashes[prefix] == self.cur_hashes[prefix]
            && saved[prefix] == current[prefix]
        {
            prefix += 1;
        }
        let mut suffix = 0usize;
        while suffix < (m - prefix)
            && suffix < (n - prefix)
            && self.saved_hashes[m - 1 - suffix] == self.cur_hashes[n - 1 - suffix]
            && saved[m - 1 - suffix] == current[n - 1 - suffix]
        {
            suffix += 1;
        }

        self.result.marks.clear();
        self.result.marks.resize(n, LineDiff::Unchanged);
        if prefix + suffix >= m && prefix + suffix >= n {
            self.result.added = 0;
            self.result.modified = 0;
            self.result.deleted = 0;
            self.result.first_changed = None;
            return &self.result;
        }

        let mid = compute_line_diff(&saved[prefix..m - suffix], &current[prefix..n - suffix]);
        self.result.marks[prefix..prefix + mid.marks.len()].copy_from_slice(&mid.marks);
        self.result.added = mid.added;
        self.result.modified = mid.modified;
        self.result.deleted = mid.deleted;
        if mid.deleted > 0 && mid.marks.is_empty() && n > 0 {
            let anchor = prefix.min(n - 1);
            self.result.marks[anchor] = LineDiff::DeletedAbove;
            self.result.first_changed = Some(anchor);
        } else {
            self.result.first_changed = mid.first_changed.map(|fc| prefix + fc);
        }
        &self.result
    }
}

#[inline]
fn fast_line_hash(s: &str) -> u64 {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut h = (len as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xCBF2_9CE4_8422_2325;
    let mut i = 0usize;
    while i + 8 <= len {
        let mut chunk = [0u8; 8];
        chunk.copy_from_slice(&bytes[i..i + 8]);
        let w = u64::from_le_bytes(chunk);
        h = (h ^ w).wrapping_mul(0x517C_C1B7_2722_0A95);
        i += 8;
    }
    if i < len {
        let mut tail = 0u64;
        let mut shift = 0;
        while i < len {
            tail |= (bytes[i] as u64) << shift;
            shift += 8;
            i += 1;
        }
        h = (h ^ tail).wrapping_mul(0x517C_C1B7_2722_0A95);
    }
    let mixed = h ^ (h >> 32);
    if mixed == 0 { 1 } else { mixed }
}

#[derive(Clone, Copy)]
struct PatienceSlot {
    hash: u64,
    old_pos: u32,
    new_pos: u32,
}

impl PatienceSlot {
    const EMPTY: Self = Self {
        hash: 0,
        old_pos: 0,
        new_pos: 0,
    };
}

#[allow(clippy::too_many_arguments)]
fn diff_subwindow(
    old_mid: &[String],
    new_mid: &[String],
    old_hashes: &[u64],
    new_hashes: &[u64],
    base_prefix: usize,
    total_new_len: usize,
    marks: &mut [LineDiff],
    added: &mut usize,
    modified: &mut usize,
    deleted: &mut usize,
) {
    let om = old_mid.len();
    let nm = new_mid.len();
    if om == 0 && nm == 0 {
        return;
    }
    if om == 0 {
        for mark in &mut marks[base_prefix..base_prefix + nm] {
            *mark = LineDiff::Added;
            *added += 1;
        }
        return;
    }
    if nm == 0 {
        *deleted += om;
        let anchor = base_prefix.min(total_new_len - 1);
        if marks[anchor] == LineDiff::Unchanged {
            marks[anchor] = LineDiff::DeletedAbove;
        }
        return;
    }
    if om == 1 && nm == 1 {
        if old_hashes[0] != new_hashes[0] || old_mid[0] != new_mid[0] {
            marks[base_prefix] = LineDiff::Modified;
            *modified += 1;
        }
        return;
    }

    if om * nm <= 4096 {
        let mut dp = [0u16; 4356];
        let stride = nm + 1;
        for i in (0..om).rev() {
            let oh = old_hashes[i];
            for j in (0..nm).rev() {
                dp[i * stride + j] = if oh == new_hashes[j] && old_mid[i] == new_mid[j] {
                    dp[(i + 1) * stride + (j + 1)] + 1
                } else {
                    dp[(i + 1) * stride + j].max(dp[i * stride + (j + 1)])
                };
            }
        }
        let mut i = 0usize;
        let mut j = 0usize;
        while i < om || j < nm {
            if i < om && j < nm && old_hashes[i] == new_hashes[j] && old_mid[i] == new_mid[j] {
                i += 1;
                j += 1;
            } else {
                let start_i = i;
                let start_j = j;
                while i < om || j < nm {
                    if i < om
                        && j < nm
                        && old_hashes[i] == new_hashes[j]
                        && old_mid[i] == new_mid[j]
                    {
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
                    marks[base_prefix + start_j + k] = LineDiff::Modified;
                }
                *modified += mod_n;
                if ins_n > del_n {
                    for k in mod_n..ins_n {
                        marks[base_prefix + start_j + k] = LineDiff::Added;
                    }
                    *added += ins_n - del_n;
                } else if del_n > ins_n {
                    *deleted += del_n - ins_n;
                    if ins_n == 0 {
                        let anchor = (base_prefix + start_j).min(total_new_len - 1);
                        if marks[anchor] == LineDiff::Unchanged {
                            marks[anchor] = LineDiff::DeletedAbove;
                        }
                    }
                }
            }
        }
    } else if om * nm <= 120_000 {
        let mut dp = vec![0u32; (om + 1) * (nm + 1)];
        let stride = nm + 1;
        for i in (0..om).rev() {
            let oh = old_hashes[i];
            for j in (0..nm).rev() {
                dp[i * stride + j] = if oh == new_hashes[j] && old_mid[i] == new_mid[j] {
                    dp[(i + 1) * stride + (j + 1)] + 1
                } else {
                    dp[(i + 1) * stride + j].max(dp[i * stride + (j + 1)])
                };
            }
        }
        let mut i = 0usize;
        let mut j = 0usize;
        while i < om || j < nm {
            if i < om && j < nm && old_hashes[i] == new_hashes[j] && old_mid[i] == new_mid[j] {
                i += 1;
                j += 1;
            } else {
                let start_i = i;
                let start_j = j;
                while i < om || j < nm {
                    if i < om
                        && j < nm
                        && old_hashes[i] == new_hashes[j]
                        && old_mid[i] == new_mid[j]
                    {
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
                    marks[base_prefix + start_j + k] = LineDiff::Modified;
                }
                *modified += mod_n;
                if ins_n > del_n {
                    for k in mod_n..ins_n {
                        marks[base_prefix + start_j + k] = LineDiff::Added;
                    }
                    *added += ins_n - del_n;
                } else if del_n > ins_n {
                    *deleted += del_n - ins_n;
                    if ins_n == 0 {
                        let anchor = (base_prefix + start_j).min(total_new_len - 1);
                        if marks[anchor] == LineDiff::Unchanged {
                            marks[anchor] = LineDiff::DeletedAbove;
                        }
                    }
                }
            }
        }
    } else {
        let old_set: HashSet<&str> = old_mid.iter().map(String::as_str).collect();
        for (idx, line) in new_mid.iter().enumerate() {
            if !old_set.contains(line.as_str()) {
                marks[base_prefix + idx] = if idx < om {
                    *modified += 1;
                    LineDiff::Modified
                } else {
                    *added += 1;
                    LineDiff::Added
                };
            }
        }
        if om > nm {
            *deleted += om - nm;
        }
    }
}

/// Computes a fast line-by-line diff between `old` and `new` snapshots for the
/// VS Code gutter (green added, blue modified, red deleted marker), partitioning
/// multi-hunk edits via Patience unique-line anchors + 64-bit hashed stack-DP.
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
    let om = old_mid.len();
    let nm = new_mid.len();

    if om == 0 && nm == 0 {
        return DiffResult {
            marks,
            added: 0,
            modified: 0,
            deleted: 0,
            first_changed: None,
        };
    }

    let mut added = 0usize;
    let mut modified = 0usize;
    let mut deleted = 0usize;

    if om == 0 {
        for mark in &mut marks[prefix..prefix + nm] {
            *mark = LineDiff::Added;
            added += 1;
        }
        return DiffResult {
            marks,
            added,
            modified,
            deleted,
            first_changed: Some(prefix),
        };
    }
    if nm == 0 {
        deleted = om;
        let anchor = prefix.min(n - 1);
        marks[anchor] = LineDiff::DeletedAbove;
        return DiffResult {
            marks,
            added,
            modified,
            deleted,
            first_changed: Some(anchor),
        };
    }

    // 1b. Exact O(om) disjoint in-place modification fast path (`om == nm`, <= 64 modified lines):
    // When every mismatched old line `old_mid[k]` (`k in D`) does not appear anywhere in `new_mid`,
    // no common subsequence can include any `k in D`, so `U = {0..om} \ D` is the provably exact LCS.
    if om == nm {
        let mut diff_pos = [0usize; 64];
        let mut diff_cnt = 0usize;
        let mut within_cap = true;
        for idx in 0..om {
            if old_mid[idx] != new_mid[idx] {
                if diff_cnt < diff_pos.len() {
                    diff_pos[diff_cnt] = idx;
                    diff_cnt += 1;
                } else {
                    within_cap = false;
                    break;
                }
            }
        }
        if within_cap && diff_cnt > 0 {
            let mut old_d_bloom = [0u64; 4];
            let mut len_bloom = [0u64; 2];
            for &di in &diff_pos[..diff_cnt] {
                let s = &old_mid[di];
                let lb = s.len() & 127;
                len_bloom[lb >> 6] |= 1u64 << (lb & 63);
                let h = fast_line_hash(s);
                let b1 = (h as usize) & 255;
                let b2 = ((h >> 16) as usize) & 255;
                old_d_bloom[b1 >> 6] |= 1u64 << (b1 & 63);
                old_d_bloom[b2 >> 6] |= 1u64 << (b2 & 63);
            }
            let mut disjoint = true;
            for line in new_mid {
                let lb = line.len() & 127;
                if (len_bloom[lb >> 6] & (1u64 << (lb & 63))) == 0 {
                    continue;
                }
                let h = fast_line_hash(line);
                let b1 = (h as usize) & 255;
                let b2 = ((h >> 16) as usize) & 255;
                if (old_d_bloom[b1 >> 6] & (1u64 << (b1 & 63))) != 0
                    && (old_d_bloom[b2 >> 6] & (1u64 << (b2 & 63))) != 0
                    && diff_pos[..diff_cnt].iter().any(|&di| &old_mid[di] == line)
                {
                    disjoint = false;
                    break;
                }
            }
            if disjoint {
                for &di in &diff_pos[..diff_cnt] {
                    marks[prefix + di] = LineDiff::Modified;
                }
                return DiffResult {
                    marks,
                    added: 0,
                    modified: diff_cnt,
                    deleted: 0,
                    first_changed: Some(prefix + diff_pos[0]),
                };
            }
        }
    }

    // 2. Hash middle window lines once (stack-allocated up to 1024 combined lines).
    let mut stack_hashes = [0u64; 1024];
    let mut heap_hashes = Vec::new();
    let hashes: &mut [u64] = if om + nm <= stack_hashes.len() {
        &mut stack_hashes[..om + nm]
    } else {
        heap_hashes.resize(om + nm, 0);
        &mut heap_hashes[..]
    };
    for (idx, line) in old_mid.iter().enumerate() {
        hashes[idx] = fast_line_hash(line);
    }
    for (idx, line) in new_mid.iter().enumerate() {
        hashes[om + idx] = fast_line_hash(line);
    }
    let (old_hashes, new_hashes) = hashes.split_at(om);

    // Tiny middle windows skip anchor indexing and go straight to stack-DP.
    if om * nm <= 256 {
        diff_subwindow(
            old_mid,
            new_mid,
            old_hashes,
            new_hashes,
            prefix,
            n,
            &mut marks,
            &mut added,
            &mut modified,
            &mut deleted,
        );
        let first_changed = marks[prefix..n - suffix]
            .iter()
            .position(|mk| *mk != LineDiff::Unchanged)
            .map(|rel| prefix + rel);
        return DiffResult {
            marks,
            added,
            modified,
            deleted,
            first_changed,
        };
    }

    // 3. Patience unique-line anchor matching in an open-addressed table (stack up to om <= 512).
    let mut stack_table = [PatienceSlot::EMPTY; 1024];
    let mut heap_table = Vec::new();
    let cap = (om.next_power_of_two() * 2).max(64);
    let table: &mut [PatienceSlot] = if cap <= stack_table.len() {
        for slot in &mut stack_table[..cap] {
            *slot = PatienceSlot::EMPTY;
        }
        &mut stack_table[..cap]
    } else {
        heap_table.resize(cap, PatienceSlot::EMPTY);
        &mut heap_table[..]
    };
    let mask = cap - 1;

    for (i, &h) in old_hashes.iter().enumerate() {
        let mut idx = (h as usize) & mask;
        loop {
            let slot = &mut table[idx];
            if slot.old_pos == 0 {
                slot.hash = h;
                slot.old_pos = (i + 1) as u32;
                break;
            }
            if slot.hash == h {
                slot.old_pos = u32::MAX;
                break;
            }
            idx = (idx + 1) & mask;
        }
    }

    let mut stack_cands = [(0u32, 0u32, 0u32); 512];
    let mut heap_cands = Vec::new();
    let mut cand_len = 0usize;

    for (j, &h) in new_hashes.iter().enumerate() {
        let mut idx = (h as usize) & mask;
        loop {
            let slot = &mut table[idx];
            if slot.old_pos == 0 {
                break;
            }
            if slot.hash == h {
                if slot.old_pos != u32::MAX {
                    if slot.new_pos == 0 {
                        slot.new_pos = (j + 1) as u32;
                        let entry = (slot.old_pos - 1, j as u32, idx as u32);
                        if cand_len < stack_cands.len() && heap_cands.is_empty() {
                            stack_cands[cand_len] = entry;
                            cand_len += 1;
                        } else {
                            if heap_cands.is_empty() {
                                heap_cands.extend_from_slice(&stack_cands[..cand_len]);
                            }
                            heap_cands.push(entry);
                        }
                    } else {
                        slot.new_pos = u32::MAX;
                    }
                }
                break;
            }
            idx = (idx + 1) & mask;
        }
    }

    let raw_cands: &[(u32, u32, u32)] = if heap_cands.is_empty() {
        &stack_cands[..cand_len]
    } else {
        &heap_cands[..]
    };

    // Filter unique pairs (verifying exact string equality) and check monotonic order.
    let mut stack_pairs = [(0usize, 0usize); 512];
    let mut heap_pairs = Vec::new();
    let mut pair_len = 0usize;
    let mut monotonic = true;
    let mut prev_oi = 0usize;

    for &(oi_u32, nj_u32, slot_idx) in raw_cands {
        if table[slot_idx as usize].new_pos == u32::MAX {
            continue;
        }
        let oi = oi_u32 as usize;
        let nj = nj_u32 as usize;
        if old_mid[oi] != new_mid[nj] {
            continue;
        }
        if pair_len > 0 && oi <= prev_oi {
            monotonic = false;
        }
        prev_oi = oi;
        if pair_len < stack_pairs.len() && heap_pairs.is_empty() {
            stack_pairs[pair_len] = (oi, nj);
            pair_len += 1;
        } else {
            if heap_pairs.is_empty() {
                heap_pairs.extend_from_slice(&stack_pairs[..pair_len]);
            }
            heap_pairs.push((oi, nj));
        }
    }

    let pairs: &[(usize, usize)] = if heap_pairs.is_empty() {
        &stack_pairs[..pair_len]
    } else {
        &heap_pairs[..]
    };

    if pairs.is_empty() {
        diff_subwindow(
            old_mid,
            new_mid,
            old_hashes,
            new_hashes,
            prefix,
            n,
            &mut marks,
            &mut added,
            &mut modified,
            &mut deleted,
        );
    } else if monotonic {
        // O(K) zero-alloc path when unique anchors are already in order (99% of code edits).
        let mut oi_cur = 0usize;
        let mut nj_cur = 0usize;
        for &(mut anc_oi, mut anc_nj) in pairs {
            if anc_oi < oi_cur || anc_nj < nj_cur {
                continue;
            }
            // Extend anchor backwards across duplicate equal lines (e.g. `{`, `}`, blank lines).
            while anc_oi > oi_cur
                && anc_nj > nj_cur
                && old_hashes[anc_oi - 1] == new_hashes[anc_nj - 1]
                && old_mid[anc_oi - 1] == new_mid[anc_nj - 1]
            {
                anc_oi -= 1;
                anc_nj -= 1;
            }
            if anc_oi > oi_cur || anc_nj > nj_cur {
                diff_subwindow(
                    &old_mid[oi_cur..anc_oi],
                    &new_mid[nj_cur..anc_nj],
                    &old_hashes[oi_cur..anc_oi],
                    &new_hashes[nj_cur..anc_nj],
                    prefix + nj_cur,
                    n,
                    &mut marks,
                    &mut added,
                    &mut modified,
                    &mut deleted,
                );
            }
            oi_cur = anc_oi + 1;
            nj_cur = anc_nj + 1;
            while oi_cur < om
                && nj_cur < nm
                && old_hashes[oi_cur] == new_hashes[nj_cur]
                && old_mid[oi_cur] == new_mid[nj_cur]
            {
                oi_cur += 1;
                nj_cur += 1;
            }
        }
        if oi_cur < om || nj_cur < nm {
            diff_subwindow(
                &old_mid[oi_cur..om],
                &new_mid[nj_cur..nm],
                &old_hashes[oi_cur..om],
                &new_hashes[nj_cur..nm],
                prefix + nj_cur,
                n,
                &mut marks,
                &mut added,
                &mut modified,
                &mut deleted,
            );
        }
    } else {
        // O(K log K) Patience Longest Increasing Subsequence when code blocks were reordered.
        let k_len = pairs.len();
        let mut tails = Vec::with_capacity(k_len);
        let mut prev_link = vec![usize::MAX; k_len];
        for (idx, &(oi, _)) in pairs.iter().enumerate() {
            let pos = tails.partition_point(|&t_idx: &usize| pairs[t_idx].0 < oi);
            if pos > 0 {
                prev_link[idx] = tails[pos - 1];
            }
            if pos == tails.len() {
                tails.push(idx);
            } else {
                tails[pos] = idx;
            }
        }
        let mut lis = Vec::with_capacity(tails.len());
        if let Some(&last_idx) = tails.last() {
            let mut cur = last_idx;
            while cur != usize::MAX {
                lis.push(pairs[cur]);
                cur = prev_link[cur];
            }
            lis.reverse();
        }
        let mut oi_cur = 0usize;
        let mut nj_cur = 0usize;
        for (mut anc_oi, mut anc_nj) in lis {
            if anc_oi < oi_cur || anc_nj < nj_cur {
                continue;
            }
            while anc_oi > oi_cur
                && anc_nj > nj_cur
                && old_hashes[anc_oi - 1] == new_hashes[anc_nj - 1]
                && old_mid[anc_oi - 1] == new_mid[anc_nj - 1]
            {
                anc_oi -= 1;
                anc_nj -= 1;
            }
            if anc_oi > oi_cur || anc_nj > nj_cur {
                diff_subwindow(
                    &old_mid[oi_cur..anc_oi],
                    &new_mid[nj_cur..anc_nj],
                    &old_hashes[oi_cur..anc_oi],
                    &new_hashes[nj_cur..anc_nj],
                    prefix + nj_cur,
                    n,
                    &mut marks,
                    &mut added,
                    &mut modified,
                    &mut deleted,
                );
            }
            oi_cur = anc_oi + 1;
            nj_cur = anc_nj + 1;
            while oi_cur < om
                && nj_cur < nm
                && old_hashes[oi_cur] == new_hashes[nj_cur]
                && old_mid[oi_cur] == new_mid[nj_cur]
            {
                oi_cur += 1;
                nj_cur += 1;
            }
        }
        if oi_cur < om || nj_cur < nm {
            diff_subwindow(
                &old_mid[oi_cur..om],
                &new_mid[nj_cur..nm],
                &old_hashes[oi_cur..om],
                &new_hashes[nj_cur..nm],
                prefix + nj_cur,
                n,
                &mut marks,
                &mut added,
                &mut modified,
                &mut deleted,
            );
        }
    }

    let first_changed = marks[prefix..n - suffix]
        .iter()
        .position(|mk| *mk != LineDiff::Unchanged)
        .map(|rel| prefix + rel);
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

pub fn image_format_for_path(path: &str) -> Option<ImageFormat> {
    match file_extension(path).to_ascii_lowercase().as_str() {
        "png" => Some(ImageFormat::Png),
        "jpg" | "jpeg" => Some(ImageFormat::Jpeg),
        "webp" => Some(ImageFormat::Webp),
        "gif" => Some(ImageFormat::Gif),
        "bmp" => Some(ImageFormat::Bmp),
        "tif" | "tiff" => Some(ImageFormat::Tiff),
        "svg" => Some(ImageFormat::Svg),
        _ => None,
    }
}

fn format_preview_bytes(n: i64) -> String {
    let b = n.max(0) as f64;
    if b >= 1024.0 * 1024.0 {
        format!("{:.1} MB", b / (1024.0 * 1024.0))
    } else if b >= 1024.0 {
        format!("{:.1} KB", b / 1024.0)
    } else {
        format!("{n} B")
    }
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

/// Zero-allocation syntax span tokenizer matching VS Code Dark Modern.
fn tokenize_line_spans(line: &str, ext: &str, mut emit: impl FnMut(usize, Rgba)) {
    let bytes = line.as_bytes();
    let len = bytes.len();
    if len == 0 {
        emit(1, theme::ink_primary());
        return;
    }
    let mut i = 0usize;
    let base = theme::ink_primary();

    let hash_comments = matches!(
        ext,
        "py" | "sh" | "bash" | "zsh" | "yaml" | "yml" | "toml" | "conf"
    );
    let slash_comments = matches!(
        ext,
        "rs" | "go" | "js" | "ts" | "jsx" | "tsx" | "c" | "h" | "cpp" | "java" | "css" | "jsonc"
    );

    while i < len {
        let b = bytes[i];
        if slash_comments && b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            emit(len - i, theme::syn_comment());
            break;
        }
        if hash_comments && b == b'#' {
            emit(len - i, theme::syn_comment());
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
            emit(i - start, theme::syn_string());
            continue;
        }
        if b.is_ascii_digit() {
            let start = i;
            i += 1;
            while i < len
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.' || bytes[i] == b'_')
            {
                i += 1;
            }
            emit(i - start, theme::syn_number());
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
            } else if matches!(ext, "yaml" | "yml" | "toml")
                && i < len
                && (bytes[i] == b':' || bytes[i] == b'=')
            {
                theme::syn_ident()
            } else {
                base
            };
            emit(i - start, color);
            continue;
        }

        // Advance one full UTF-8 char safely.
        let ch = line[i..].chars().next().unwrap_or(' ');
        let step = ch.len_utf8();
        emit(step, base);
        i += step;
    }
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

    image_preview: Option<Arc<RenderImage>>,
    image_raw_bytes: Option<(ImageFormat, Arc<Vec<u8>>)>,
    image_loading: bool,
    image_error: Option<String>,
    image_loaded_mod: i64,
    image_load_gen: u64,
    image_zoom: f32,
    image_pan: (f32, f32),
    image_pan_drag: Option<(f32, f32, f32, f32)>,
    show_image_source: bool,

    lines: Vec<String>,
    saved_lines: Vec<String>,
    diff_state: IncrementalDiffState,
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
    desired_col: Option<usize>,
    sel_anchor: Option<(usize, usize)>,
    selecting: bool,
    undo_stack: Vec<EditSnapshot>,
    redo_stack: Vec<EditSnapshot>,
    last_edit_at: Option<Instant>,
    last_edit_was_typing: bool,
    pub agent_line: Option<usize>,
    pub agent_col: Option<usize>,
    pending_reveal_line: Option<usize>,
    agent_hot_lines: HashSet<usize>,
    agent_activity_seq: u64,
    pub last_agent_note: Option<String>,
    scroll_x: f32,
    max_line_cols: usize,
    measured_char_w: f32,
    measured_font_bits: u32,
    measured_font_family: String,
    scroll_handle: UniformListScrollHandle,

    pub search_open: bool,
    pub search_focused: bool,
    pub search_query: String,
    pub search_matches: Vec<usize>,
    pub search_idx: usize,
    find_anim_seq: u64,
    find_caret_visible: bool,
    find_caret_blink_gen: u64,

    pub font_size: Pixels,
    pub font_family: String,
    editor_scroll_speed: f32,
    line_height_mult: f32,
    tab_size: usize,
    pub focus_handle: FocusHandle,
    on_context_menu: Option<Rc<dyn Fn(gpui::Point<Pixels>, &mut Window, &mut App)>>,
    on_zoom: Option<Rc<dyn Fn(f32, &mut Window, &mut App)>>,
    on_toast: Option<Rc<dyn Fn(String, bool, &mut App)>>,
    on_open_on_pc: Option<Box<dyn Fn(&mut Window, &mut App) + 'static>>,
    tab_flags: Arc<AtomicU8>,
}

impl EditorPane {
    pub fn new(
        server_host: String,
        path: String,
        client: NodeClient,
        rt: Handle,
        settings: &DesktopSettings,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let pane_key = crate::settings::editor_pane_settings_key(&server_host, &path);
        let ov = settings.pane_settings.get(&pane_key);
        let eff_font_size = ov
            .and_then(|o| o.font_size)
            .unwrap_or(settings.editor_font_size)
            .clamp(6.0, 24.0);
        let eff_font_family = ov
            .and_then(|o| o.font_family.as_ref())
            .filter(|f| !f.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| settings.editor_font_family.clone());
        let eff_scroll = ov
            .and_then(|o| o.scroll_speed)
            .unwrap_or(settings.editor_scroll_speed)
            .clamp(0.25, 3.0);
        let eff_line_height = ov
            .and_then(|o| o.line_height)
            .unwrap_or(settings.editor_line_height)
            .clamp(1.05, 1.80);
        let eff_tab_size = ov
            .and_then(|o| o.tab_size)
            .unwrap_or(settings.editor_tab_size)
            .clamp(2, 8);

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
            image_preview: None,
            image_raw_bytes: None,
            image_loading: false,
            image_error: None,
            image_loaded_mod: -1,
            image_load_gen: 0,
            image_zoom: 1.0,
            image_pan: (0.0, 0.0),
            image_pan_drag: None,
            show_image_source: false,
            lines: Vec::new(),
            saved_lines: Vec::new(),
            diff_state: IncrementalDiffState::default(),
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
            desired_col: None,
            sel_anchor: None,
            selecting: false,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            last_edit_at: None,
            last_edit_was_typing: false,
            agent_line: None,
            agent_col: None,
            pending_reveal_line: None,
            agent_hot_lines: HashSet::new(),
            agent_activity_seq: 0,
            last_agent_note: None,
            scroll_x: 0.0,
            max_line_cols: 0,
            measured_char_w: (eff_font_size * 0.60).max(3.5),
            measured_font_bits: 0,
            measured_font_family: String::new(),
            scroll_handle: UniformListScrollHandle::new(),
            search_open: false,
            search_focused: false,
            search_query: String::new(),
            search_matches: Vec::new(),
            search_idx: 0,
            find_anim_seq: 0,
            find_caret_visible: true,
            find_caret_blink_gen: 0,
            font_size: px(eff_font_size),
            font_family: eff_font_family,
            editor_scroll_speed: eff_scroll,
            line_height_mult: eff_line_height,
            tab_size: eff_tab_size,
            focus_handle,
            on_context_menu: None,
            on_zoom: None,
            on_toast: None,
            on_open_on_pc: None,
            tab_flags: Arc::new(AtomicU8::new(0)),
        };
        cx.on_release(|pane, cx| {
            if let Some(img) = pane.image_preview.take() {
                cx.defer(move |cx| cx.drop_image(img, None));
            }
        })
        .detach();
        pane.start_watch(cx);
        if image_format_for_path(&pane.path).is_some() {
            pane.load_image_preview(cx);
        }
        pane
    }

    pub fn tab_flags(&self) -> Arc<AtomicU8> {
        self.tab_flags.clone()
    }

    fn sync_tab_flags(&self) {
        let mut flags = 0u8;
        if self.dirty {
            flags |= TAB_FLAG_DIRTY;
        }
        if self.added_count + self.modified_count + self.deleted_count > 0 {
            flags |= TAB_FLAG_HAS_DIFF;
        }
        self.tab_flags.store(flags, Ordering::Relaxed);
    }

    fn load_image_preview(&mut self, cx: &mut Context<Self>) {
        const MAX_IMAGE_PREVIEW_DIM: u32 = 2048;
        let Some(fmt) = image_format_for_path(&self.path) else {
            return;
        };
        self.image_loading = true;
        self.image_error = None;
        self.image_load_gen = self.image_load_gen.wrapping_add(1);
        let load_gen = self.image_load_gen;
        let client = self.client.clone();
        let path = self.path.clone();
        let mod_at_req = self.mod_time;
        let svg_renderer = cx.svg_renderer();
        let (tx, rx) = tokio::sync::oneshot::channel::<
            Result<(usize, Arc<Vec<u8>>, Arc<RenderImage>), String>,
        >();
        self.rt.spawn(async move {
            let res = match client.read_file_bytes(&path, 20 * 1024 * 1024).await {
                Ok(bytes) => {
                    let byte_len = bytes.len();
                    let raw_arc = Arc::new(bytes);
                    let raw_for_decode = (*raw_arc).clone();
                    tokio::task::spawn_blocking(move || {
                        Image::from_bytes(fmt, raw_for_decode)
                            .to_image_data_capped(svg_renderer, MAX_IMAGE_PREVIEW_DIM)
                            .map(|img| (byte_len, raw_arc, img))
                            .map_err(|e| e.to_string())
                    })
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()))
                }
                Err(e) => Err(e.to_string()),
            };
            let _ = tx.send(res);
        });
        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.await {
                let _ = this.update(cx, |pane, cx| {
                    if pane.image_load_gen != load_gen {
                        if let Ok((_, _, stale_img)) = res {
                            cx.defer(move |cx| cx.drop_image(stale_img, None));
                        }
                        return;
                    }
                    pane.image_loading = false;
                    match res {
                        Ok((byte_len, raw_arc, render_img)) => {
                            if pane.size == 0 {
                                pane.size = byte_len as i64;
                            }
                            if let Some(old) = pane.image_preview.replace(render_img) {
                                cx.defer(move |cx| cx.drop_image(old, None));
                            }
                            pane.image_raw_bytes = Some((fmt, raw_arc));
                            pane.image_loaded_mod = pane.mod_time.max(mod_at_req);
                            pane.image_error = None;
                            pane.loading = false;
                        }
                        Err(err) => {
                            pane.image_raw_bytes = None;
                            pane.image_error = Some(err);
                            pane.loading = false;
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn apply_settings(&mut self, s: &DesktopSettings, theme_changed: bool, cx: &mut Context<Self>) {
        let pane_key = crate::settings::editor_pane_settings_key(&self.server_host, &self.path);
        let ov = s.pane_settings.get(&pane_key);
        let eff_font_size = ov
            .and_then(|o| o.font_size)
            .unwrap_or(s.editor_font_size)
            .clamp(6.0, 24.0);
        let eff_font_family = ov
            .and_then(|o| o.font_family.as_ref())
            .filter(|f| !f.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| s.editor_font_family.clone());
        self.set_font(px(eff_font_size), eff_font_family, cx);
        self.editor_scroll_speed = ov
            .and_then(|o| o.scroll_speed)
            .unwrap_or(s.editor_scroll_speed)
            .clamp(0.25, 3.0);
        let next_lh = ov
            .and_then(|o| o.line_height)
            .unwrap_or(s.editor_line_height)
            .clamp(1.05, 1.80);
        let next_ts = ov
            .and_then(|o| o.tab_size)
            .unwrap_or(s.editor_tab_size)
            .clamp(2, 8);
        let mut dirty_ui = theme_changed;
        if (self.line_height_mult - next_lh).abs() > 0.001 {
            self.line_height_mult = next_lh;
            dirty_ui = true;
        }
        if self.tab_size != next_ts {
            self.tab_size = next_ts;
            self.recompute_max_line_cols();
            dirty_ui = true;
        }
        if dirty_ui {
            cx.notify();
        }
    }

    pub fn set_on_context_menu(
        &mut self,
        cb: impl Fn(gpui::Point<Pixels>, &mut Window, &mut App) + 'static,
    ) {
        self.on_context_menu = Some(Rc::new(cb));
    }

    pub fn set_on_zoom(&mut self, cb: impl Fn(f32, &mut Window, &mut App) + 'static) {
        self.on_zoom = Some(Rc::new(cb));
    }

    pub fn set_on_toast(&mut self, cb: impl Fn(String, bool, &mut App) + 'static) {
        self.on_toast = Some(Rc::new(cb));
    }

    pub fn set_on_open_on_pc(&mut self, cb: impl Fn(&mut Window, &mut App) + 'static) {
        self.on_open_on_pc = Some(Box::new(cb));
    }

    fn trigger_open_on_pc(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ref cb) = self.on_open_on_pc {
            cb(window, cx);
        } else {
            self.set_toast(
                "Right-click tab or Explorer row to Open on PC".into(),
                false,
                cx,
            );
        }
    }

    fn block_if_truncated(&mut self, cx: &mut Context<Self>) -> bool {
        if self.truncated {
            self.set_toast(TRUNCATED_READONLY_TOAST.into(), true, cx);
            true
        } else {
            false
        }
    }

    pub fn is_showing_image(&self) -> bool {
        let is_img = image_format_for_path(&self.path).is_some();
        let is_svg = self.path.to_ascii_lowercase().ends_with(".svg");
        is_img && !(is_svg && self.show_image_source)
    }

    pub fn copy_image(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some((fmt, ref raw_arc)) = self.image_raw_bytes {
            clipboard::copy_image_to_system(raw_arc.clone(), fmt, cx);
            let name = self.file_name();
            self.set_toast(format!("Copied image ({name})"), false, cx);
            true
        } else if self.is_showing_image() {
            self.set_toast("Image is still loading…".into(), false, cx);
            true
        } else {
            false
        }
    }

    pub fn copy_all(&mut self, cx: &mut Context<Self>) {
        if self.is_showing_image() {
            self.copy_image(cx);
            return;
        }
        let content = self.lines.join("\n");
        clipboard::copy_text_to_system(content, cx);
        self.set_toast(format!("Copied {} lines", self.lines.len()), false, cx);
    }

    pub fn normalized_selection(&self) -> Option<((usize, usize), (usize, usize))> {
        let anchor = self.sel_anchor?;
        let caret = (self.cursor_line, self.cursor_col);
        if anchor == caret {
            None
        } else if anchor <= caret {
            Some((anchor, caret))
        } else {
            Some((caret, anchor))
        }
    }

    pub fn selected_text(&self) -> Option<String> {
        let ((sl, sc), (el, ec)) = self.normalized_selection()?;
        if self.lines.is_empty() || sl >= self.lines.len() {
            return None;
        }
        let el = el.min(self.lines.len().saturating_sub(1));
        if sl == el {
            let line = &self.lines[sl];
            let b0 = Self::char_to_byte(line, sc);
            let b1 = Self::char_to_byte(line, ec);
            let slice = &line[b0.min(b1)..b0.max(b1)];
            return (!slice.is_empty()).then(|| slice.to_string());
        }
        let mut out = String::new();
        let first = &self.lines[sl];
        let b0 = Self::char_to_byte(first, sc);
        out.push_str(&first[b0..]);
        for line in &self.lines[sl + 1..el] {
            out.push('\n');
            out.push_str(line);
        }
        let last = &self.lines[el];
        let b1 = Self::char_to_byte(last, ec);
        out.push('\n');
        out.push_str(&last[..b1]);
        (!out.is_empty()).then_some(out)
    }

    pub fn copy_selection_or_line(&mut self, cx: &mut Context<Self>) {
        if self.is_showing_image() {
            self.copy_image(cx);
            return;
        }
        if let Some(sel) = self.selected_text() {
            clipboard::copy_text_to_system(sel, cx);
            self.set_toast("Copied selection".into(), false, cx);
        } else if let Some(line) = self.lines.get(self.cursor_line) {
            clipboard::copy_text_to_system(line.clone(), cx);
            self.set_toast("Copied line".into(), false, cx);
        }
    }

    pub fn reveal_agent_line(
        &mut self,
        line_1based: usize,
        note: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if self.lines.is_empty() {
            self.pending_reveal_line = Some(line_1based);
            return;
        }
        self.pending_reveal_line = None;
        let idx = line_1based.saturating_sub(1).min(self.lines.len().saturating_sub(1));
        self.agent_line = Some(idx);
        self.agent_col = Some(0);
        self.agent_hot_lines.insert(idx);
        self.last_agent_note = Some(
            note.map(str::to_string)
                .unwrap_or_else(|| format!("Agent · Ln {}", idx + 1)),
        );
        self.bump_agent_pulse(cx);
        if self.follow_edits {
            self.scroll_handle
                .scroll_to_item(idx, ScrollStrategy::Center);
            self.ensure_col_visible_x(idx, 0);
        }
        cx.notify();
    }

    fn bump_agent_pulse(&mut self, cx: &mut Context<Self>) {
        self.agent_activity_seq = self.agent_activity_seq.wrapping_add(1);
        let seq = self.agent_activity_seq;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(2600))
                .await;
            let _ = this.update(cx, |pane, cx| {
                if pane.agent_activity_seq == seq {
                    pane.agent_hot_lines.clear();
                    pane.agent_line = None;
                    pane.agent_col = None;
                    pane.last_agent_note = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Discrete 550ms finite caret blink (~1.8 Hz, max ~12s) that settles solid at 0 FPS / 0% CPU
    /// instead of driving 60 FPS `.repeat()` forever while Find is open.
    fn arm_find_caret_blink(&mut self, cx: &mut Context<Self>) {
        self.find_caret_visible = true;
        self.find_caret_blink_gen = self.find_caret_blink_gen.wrapping_add(1);
        let gen = self.find_caret_blink_gen;
        if theme::reduced_motion() || !self.search_open || !self.search_focused {
            return;
        }
        cx.spawn(async move |this, cx| {
            for _ in 0..22 {
                cx.background_executor()
                    .timer(Duration::from_millis(550))
                    .await;
                let keep = this
                    .update(cx, |pane, cx| {
                        if pane.find_caret_blink_gen != gen
                            || !pane.search_open
                            || !pane.search_focused
                            || theme::reduced_motion()
                        {
                            pane.find_caret_visible = true;
                            return false;
                        }
                        pane.find_caret_visible = !pane.find_caret_visible;
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep {
                    return;
                }
            }
            let _ = this.update(cx, |pane, cx| {
                if pane.find_caret_blink_gen == gen && !pane.find_caret_visible {
                    pane.find_caret_visible = true;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn open_search(&mut self, cx: &mut Context<Self>) {
        if !self.search_open {
            self.find_anim_seq = self.find_anim_seq.wrapping_add(1);
        }
        self.search_open = true;
        self.search_focused = true;
        self.arm_find_caret_blink(cx);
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
                    let changed = match ev {
                        FileWatchEvent::Connected { live_ws } => {
                            let c = pane.live_ws != live_ws;
                            pane.live_ws = live_ws;
                            c
                        }
                        FileWatchEvent::Change(prev) => pane.apply_remote_snapshot(prev, cx),
                        FileWatchEvent::Deleted(_) => {
                            pane.loading = false;
                            pane.deleted = true;
                            pane.set_toast("File deleted on server".into(), true, cx);
                            true
                        }
                        FileWatchEvent::Error(err) => {
                            pane.loading = false;
                            pane.set_toast(format!("Watch error: {err}"), true, cx);
                            true
                        }
                    };
                    if changed {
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

    fn apply_remote_snapshot(&mut self, prev: FilePreview, cx: &mut Context<Self>) -> bool {
        let was_loading = self.loading;
        let incoming_lines = if prev.binary {
            Vec::new()
        } else {
            Self::split_lines(&prev.content)
        };

        // Fast-path skip when watch delivers an unchanged snapshot (avoids redundant repaints
        // and duplicate PNG decoding/atlas uploads).
        if !was_loading
            && !self.deleted
            && self.mod_time == prev.mod_time
            && self.size == prev.size
            && self.binary == prev.binary
            && self.truncated == prev.truncated
            && (prev.binary || incoming_lines == self.lines)
        {
            return false;
        }

        self.loading = false;
        self.deleted = false;
        self.binary = prev.binary;
        self.truncated = prev.truncated;
        self.size = prev.size;

        if self.dirty && !was_loading {
            if incoming_lines != self.saved_lines {
                self.pending_remote = Some(prev);
                return true;
            }
            return false;
        }

        self.mod_time = prev.mod_time;
        if image_format_for_path(&self.path).is_some() {
            // If `EditorPane::new()` already decoded this exact image before `start_watch`
            // delivered the initial `mod_time`, adopt `mod_time` instead of decoding it twice.
            if self.image_loaded_mod == 0
                && prev.mod_time > 0
                && self.image_preview.is_some()
                && self.size == prev.size
            {
                self.image_loaded_mod = prev.mod_time;
            } else if !self.image_loading
                && (self.image_preview.is_none() || self.image_loaded_mod != prev.mod_time)
            {
                self.load_image_preview(cx);
            }
        }
        if was_loading {
            self.lines = incoming_lines.clone();
            self.saved_lines = incoming_lines;
            self.diff_state.reset_saved(&self.saved_lines);
            self.line_diffs = vec![LineDiff::Unchanged; self.lines.len()];
            self.added_count = 0;
            self.modified_count = 0;
            self.deleted_count = 0;
            if let Some(ln) = self.pending_reveal_line.take() {
                if !self.lines.is_empty() {
                    let idx = ln.saturating_sub(1).min(self.lines.len().saturating_sub(1));
                    self.cursor_line = idx;
                    self.cursor_col = 0;
                    self.agent_line = Some(idx);
                    self.agent_col = Some(0);
                    self.agent_hot_lines.insert(idx);
                    self.scroll_handle
                        .scroll_to_item(idx, ScrollStrategy::Center);
                    self.ensure_col_visible_x(idx, 0);
                    self.bump_agent_pulse(cx);
                }
            }
        } else {
            let prev_lines = std::mem::take(&mut self.lines);
            let diff = compute_line_diff(&prev_lines, &incoming_lines);
            self.lines = incoming_lines.clone();
            self.saved_lines = incoming_lines;
            self.diff_state.reset_saved(&self.saved_lines);
            self.line_diffs = diff.marks.clone();
            self.added_count = diff.added;
            self.modified_count = diff.modified;
            self.deleted_count = diff.deleted;
            self.external_conflict = false;
            self.pending_remote = None;
            self.cursor_line = self.cursor_line.min(self.lines.len().saturating_sub(1));
            self.clamp_cursor_col();
            if self.sel_anchor.is_some() && diff.first_changed.is_some() {
                self.sel_anchor = None;
            }
            if let Some(first_line) = diff.first_changed {
                let first_col = first_diff_col(
                    prev_lines.get(first_line).map(String::as_str).unwrap_or(""),
                    self.lines.get(first_line).map(String::as_str).unwrap_or(""),
                );
                self.agent_line = Some(first_line);
                self.agent_col = Some(first_col);
                self.agent_hot_lines.clear();
                for (i, mark) in diff.marks.iter().enumerate() {
                    if *mark != LineDiff::Unchanged {
                        self.agent_hot_lines.insert(i);
                    }
                }
                self.last_agent_note = Some(format!("Agent edit · Ln {}", first_line + 1));
                self.bump_agent_pulse(cx);
                if self.follow_edits {
                    self.scroll_handle
                        .scroll_to_item(first_line, ScrollStrategy::Center);
                    self.ensure_col_visible_x(first_line, first_col);
                }
            }
        }
        self.recompute_max_line_cols();
        self.recompute_search_matches();
        self.sync_tab_flags();
        true
    }

    pub fn reload_from_remote(&mut self, cx: &mut Context<Self>) {
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.last_edit_at = None;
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
        let expected_mod = match resolve_save_expected_mod(force, self.mod_time, self.truncated) {
            Ok(v) => v,
            Err(msg) => {
                self.set_toast(msg.into(), true, cx);
                return;
            }
        };
        let content = self.lines.join("\n");
        let client = self.client.clone();
        let path = self.path.clone();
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
                            pane.saved_lines = pane.lines.clone();
                            pane.diff_state.reset_saved(&pane.saved_lines);
                            pane.line_diffs.clear();
                            pane.line_diffs.resize(pane.lines.len(), LineDiff::Unchanged);
                            pane.added_count = 0;
                            pane.modified_count = 0;
                            pane.deleted_count = 0;
                            pane.mod_time = resp.mod_time;
                            pane.size = resp.size;
                            pane.dirty = false;
                            pane.deleted = false;
                            pane.external_conflict = false;
                            pane.pending_remote = None;
                            pane.sync_tab_flags();
                            pane.set_toast("Saved to server".into(), false, cx);
                        }
                        Err(e) => {
                            if e.contains("HTTP 409") {
                                pane.external_conflict = true;
                                pane.set_toast(
                                    format!(
                                        "Conflict: changed on server ({} to force save)",
                                        tooltip::format_shortcut("Ctrl+Shift+S")
                                    ),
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
        if let Some(cb) = self.on_toast.clone() {
            cb(msg, is_err, cx);
        }
    }

    fn push_undo(&mut self, is_typing: bool) {
        let now = Instant::now();
        let coalesce = is_typing
            && self.last_edit_was_typing
            && self
                .last_edit_at
                .map(|t| now.duration_since(t) < Duration::from_millis(700))
                .unwrap_or(false)
            && !self.undo_stack.is_empty();
        if !coalesce {
            self.undo_stack.push(EditSnapshot {
                lines: self.lines.clone(),
                cursor_line: self.cursor_line,
                cursor_col: self.cursor_col,
                sel_anchor: self.sel_anchor,
            });
            trim_undo_stack(&mut self.undo_stack, MAX_UNDO_ENTRIES, MAX_UNDO_BYTES);
        }
        self.redo_stack.clear();
        self.last_edit_at = Some(now);
        self.last_edit_was_typing = is_typing;
    }

    fn undo(&mut self) -> bool {
        if self.truncated {
            return false;
        }
        let Some(prev) = self.undo_stack.pop() else {
            return false;
        };
        self.redo_stack.push(EditSnapshot {
            lines: std::mem::replace(&mut self.lines, prev.lines),
            cursor_line: self.cursor_line,
            cursor_col: self.cursor_col,
            sel_anchor: self.sel_anchor,
        });
        self.cursor_line = prev.cursor_line.min(self.lines.len().saturating_sub(1));
        self.cursor_col = prev.cursor_col;
        self.clamp_cursor_col();
        self.sel_anchor = prev.sel_anchor;
        self.desired_col = None;
        self.last_edit_was_typing = false;
        self.mark_local_edit();
        self.ensure_cursor_visible_y();
        true
    }

    fn redo(&mut self) -> bool {
        if self.truncated {
            return false;
        }
        let Some(next) = self.redo_stack.pop() else {
            return false;
        };
        self.undo_stack.push(EditSnapshot {
            lines: std::mem::replace(&mut self.lines, next.lines),
            cursor_line: self.cursor_line,
            cursor_col: self.cursor_col,
            sel_anchor: self.sel_anchor,
        });
        self.cursor_line = next.cursor_line.min(self.lines.len().saturating_sub(1));
        self.cursor_col = next.cursor_col;
        self.clamp_cursor_col();
        self.sel_anchor = next.sel_anchor;
        self.desired_col = None;
        self.last_edit_was_typing = false;
        self.mark_local_edit();
        self.ensure_cursor_visible_y();
        true
    }

    fn perform_select_all(&mut self, cx: &mut Context<Self>) {
        if self.search_open && self.search_focused {
            return;
        }
        let last_line = self.lines.len().saturating_sub(1);
        let last_col = self.lines[last_line].chars().count();
        self.sel_anchor = Some((0, 0));
        self.cursor_line = last_line;
        self.cursor_col = last_col;
        self.desired_col = None;
        cx.notify();
    }

    fn perform_cut(&mut self, cx: &mut Context<Self>) {
        if self.search_open && self.search_focused {
            if !self.search_query.is_empty() {
                clipboard::copy_text_to_system(self.search_query.clone(), cx);
                self.search_query.clear();
                self.recompute_search_matches();
                cx.notify();
            }
            return;
        }
        if self.block_if_truncated(cx) {
            return;
        }
        if let Some(sel) = self.selected_text() {
            clipboard::copy_text_to_system(sel, cx);
            self.push_undo(false);
            self.delete_selection();
            self.mark_local_edit();
            self.ensure_cursor_visible_y();
            cx.notify();
        } else if let Some(line) = self.lines.get(self.cursor_line).cloned() {
            clipboard::copy_text_to_system(format!("{line}\n"), cx);
            self.push_undo(false);
            if self.lines.len() > 1 {
                self.lines.remove(self.cursor_line);
                self.cursor_line = self.cursor_line.min(self.lines.len().saturating_sub(1));
            } else {
                self.lines[0].clear();
            }
            self.clamp_cursor_col();
            self.desired_col = None;
            self.mark_local_edit();
            self.ensure_cursor_visible_y();
            cx.notify();
        }
    }

    fn perform_paste(&mut self, cx: &mut Context<Self>) {
        let text_opt = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .filter(|s| !s.is_empty())
            .or_else(|| match clipboard::read_clipboard_or_primary() {
                Ok(clipboard::ClipboardPayload::Text(txt)) if !txt.is_empty() => Some(txt),
                _ => None,
            });
        let Some(txt) = text_opt else {
            return;
        };
        if self.search_open && self.search_focused {
            self.search_query.push_str(&txt.replace(['\r', '\n'], " "));
            self.recompute_search_matches();
            if let Some(&first) = self.search_matches.first() {
                self.scroll_handle
                    .scroll_to_item(first, ScrollStrategy::Center);
            }
            cx.notify();
            return;
        }
        if self.block_if_truncated(cx) {
            return;
        }
        self.push_undo(false);
        self.insert_text_at_cursor(&txt);
        self.mark_local_edit();
        self.ensure_cursor_visible_y();
        cx.notify();
    }

    fn delete_selection(&mut self) -> bool {
        if self.truncated {
            return false;
        }
        let Some(((sl, sc), (el, ec))) = self.normalized_selection() else {
            return false;
        };
        if self.lines.is_empty() || sl >= self.lines.len() {
            self.sel_anchor = None;
            return false;
        }
        let el = el.min(self.lines.len().saturating_sub(1));
        if sl == el {
            let b0 = Self::char_to_byte(&self.lines[sl], sc);
            let b1 = Self::char_to_byte(&self.lines[sl], ec);
            self.lines[sl].replace_range(b0.min(b1)..b0.max(b1), "");
        } else {
            let b0 = Self::char_to_byte(&self.lines[sl], sc);
            let b1 = Self::char_to_byte(&self.lines[el], ec);
            let tail = self.lines[el][b1..].to_string();
            self.lines[sl].truncate(b0);
            self.lines[sl].push_str(&tail);
            self.lines.drain(sl + 1..=el);
        }
        self.cursor_line = sl;
        self.cursor_col = sc;
        self.sel_anchor = None;
        self.desired_col = None;
        true
    }

    fn insert_text_at_cursor(&mut self, txt: &str) {
        if self.truncated {
            return;
        }
        self.delete_selection();
        if insert_text_into_lines(
            &mut self.lines,
            &mut self.cursor_line,
            &mut self.cursor_col,
            self.truncated,
            txt,
        )
        .is_ok()
        {
            self.desired_col = None;
        }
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
        self.measured_char_w.max(3.5)
    }

    fn row_height_px(&self) -> f32 {
        (f32::from(self.font_size) * self.line_height_mult).round().max(7.5)
    }

    fn gutter_width(&self) -> f32 {
        compute_gutter_width(self.lines.len(), self.char_width_px(), theme::sf(44.0))
    }

    fn code_origin_offset_x(&self) -> f32 {
        DIFF_BAR_WIDTH_PX + self.gutter_width()
    }

    fn code_viewport_width(&self) -> f32 {
        let total = f32::from(self.scroll_handle.0.borrow().base_handle.bounds().size.width);
        let origin = self.code_origin_offset_x();
        let fallback = if total > origin + 12.0 { total } else { 520.0 };
        (fallback - origin - 10.0).max(120.0)
    }

    fn content_width_px(&self) -> f32 {
        (self.max_line_cols as f32) * self.char_width_px() + 64.0
    }

    fn max_scroll_x(&self) -> f32 {
        (self.content_width_px() - self.code_viewport_width()).max(0.0)
    }

    fn max_scroll_y(&self) -> f32 {
        let base = &self.scroll_handle.0.borrow().base_handle;
        let vp_h = f32::from(base.bounds().size.height);
        let est = ((self.lines.len() as f32) * self.row_height_px() + 12.0 - vp_h).max(0.0);
        f32::from(base.max_offset().height).max(est)
    }

    fn scroll_vertical_by(&mut self, delta_y_px: f32) -> bool {
        let max_y = self.max_scroll_y();
        let base = &self.scroll_handle.0.borrow().base_handle;
        let off = base.offset();
        let next_y = (f32::from(off.y) + delta_y_px).clamp(-max_y, 0.0);
        if (next_y - f32::from(off.y)).abs() >= 0.5 {
            base.set_offset(gpui::point(off.x, px(next_y)));
            true
        } else {
            false
        }
    }

    fn ensure_cursor_visible_y(&mut self) {
        let row_h = self.row_height_px();
        let max_y = self.max_scroll_y();
        let (vp_h, off_x, cur_top) = {
            let base = &self.scroll_handle.0.borrow().base_handle;
            let off = base.offset();
            (f32::from(base.bounds().size.height), off.x, -f32::from(off.y))
        };
        if vp_h < row_h * 2.0 {
            self.scroll_handle
                .scroll_to_item(self.cursor_line, ScrollStrategy::Top);
            return;
        }
        let row_top = 6.0 + (self.cursor_line as f32) * row_h;
        let row_bot = row_top + row_h;
        let margin = row_h.min(vp_h * 0.2);
        let next_top = if row_top < cur_top + margin {
            (row_top - margin).max(0.0)
        } else if row_bot > cur_top + vp_h - margin {
            (row_bot - vp_h + margin).min(max_y)
        } else {
            cur_top
        };
        if (next_top - cur_top).abs() >= 0.5 {
            let base = &self.scroll_handle.0.borrow().base_handle;
            base.set_offset(gpui::point(off_x, px(-next_top.clamp(0.0, max_y))));
        }
    }

    fn visible_page_lines(&self) -> usize {
        let vp_h = f32::from(self.scroll_handle.0.borrow().base_handle.bounds().size.height);
        let row_h = self.row_height_px();
        if vp_h > row_h * 3.0 {
            ((vp_h / row_h).floor() as usize).saturating_sub(2).max(4)
        } else {
            24
        }
    }

    fn recompute_max_line_cols(&mut self) {
        let tw = self.tab_size;
        self.max_line_cols = self
            .lines
            .iter()
            .map(|l| expanded_line_len(l, tw))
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

    fn col_x_px(&self, line_idx: usize, char_col: usize, window: Option<&Window>) -> f32 {
        let Some(line) = self.lines.get(line_idx) else {
            return 0.0;
        };
        if line.is_empty() || char_col == 0 {
            return 0.0;
        }
        if let Some(window) = window {
            let ts = tab_spaces(self.tab_size);
            let display_line = line.replace('\t', ts);
            let base_font = theme::mono_font_with_family(&self.font_family, false, false);
            let run = TextRun {
                len: display_line.len(),
                font: base_font,
                color: theme::ink_primary().into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let shaped = window.text_system().shape_line(
                SharedString::from(display_line),
                self.font_size,
                &[run],
                None,
            );
            let byte_idx = char_col_to_display_byte(line, char_col, self.tab_size);
            return f32::from(shaped.x_for_index(byte_idx));
        }
        let vis_col = expanded_visual_col(line, char_col, self.tab_size);
        vis_col as f32 * self.char_width_px()
    }

    fn ensure_col_visible_x_opt(&mut self, line_idx: usize, char_col: usize, window: Option<&Window>) {
        let caret_x = self.col_x_px(line_idx, char_col, window);
        let vp_w = self.code_viewport_width();
        let max_x = self.max_scroll_x().max((caret_x - vp_w + 64.0).max(0.0));
        self.scroll_x = clamp_scroll_x_for_cursor(self.scroll_x, caret_x, vp_w, max_x);
    }

    fn ensure_col_visible_x(&mut self, line_idx: usize, char_col: usize) {
        self.ensure_col_visible_x_opt(line_idx, char_col, None);
    }

    fn ensure_cursor_visible_x(&mut self) {
        self.ensure_col_visible_x_opt(self.cursor_line, self.cursor_col, None);
    }

    fn ensure_cursor_visible_x_with_window(&mut self, window: &Window) {
        self.ensure_col_visible_x_opt(self.cursor_line, self.cursor_col, Some(window));
    }

    fn x_to_char_col_with_layout(
        &self,
        line_idx: usize,
        pos_x: Pixels,
        layout: Option<&TextLayout>,
        window: &Window,
    ) -> usize {
        let Some(line) = self.lines.get(line_idx) else {
            return 0;
        };
        if line.is_empty() {
            return 0;
        }
        let base_x = f32::from(self.scroll_handle.0.borrow().base_handle.bounds().origin.x);
        let code_origin_x = base_x + self.code_origin_offset_x();
        if f32::from(pos_x) < code_origin_x {
            return 0;
        }
        if let Some(tl) = layout {
            if let Some(wrapped) = tl.line_layout_for_index(0) {
                let rel_x = (pos_x - tl.bounds().origin.x).max(px(0.0));
                let byte_idx = closest_byte_for_x(&wrapped.unwrapped_layout, rel_x);
                return display_byte_to_char_col(line, byte_idx, self.tab_size);
            }
        }
        let ts = tab_spaces(self.tab_size);
        let display_line = line.replace('\t', ts);
        let base_font = theme::mono_font_with_family(&self.font_family, false, false);
        let run = TextRun {
            len: display_line.len(),
            font: base_font,
            color: theme::ink_primary().into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let shaped = window.text_system().shape_line(
            SharedString::from(display_line),
            self.font_size,
            &[run],
            None,
        );
        let rel_x = px((f32::from(pos_x) - code_origin_x + self.scroll_x).max(0.0));
        let byte_idx = closest_byte_for_x(&shaped, rel_x);
        display_byte_to_char_col(line, byte_idx, self.tab_size)
    }

    fn on_scroll_wheel(
        &mut self,
        event: &ScrollWheelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if (event.modifiers.control || event.modifiers.platform) && !event.modifiers.alt {
            let dy = match event.delta {
                ScrollDelta::Lines(pt) => pt.y,
                ScrollDelta::Pixels(pt) => f32::from(pt.y),
            };
            if dy.abs() > 0.01 {
                cx.stop_propagation();
                if let Some(cb) = self.on_zoom.clone() {
                    cb(if dy > 0.0 { 0.5 } else { -0.5 }, window, cx);
                }
            }
            return;
        }
        let speed = self.editor_scroll_speed.clamp(0.25, 3.0);
        let step_x = self.char_width_px() * 4.0;
        let row_h = self.row_height_px();
        let (dx_px, dy_horiz_px, dy_vert_px) = match event.delta {
            ScrollDelta::Lines(pt) => (pt.x * step_x, pt.y * step_x, pt.y * row_h),
            ScrollDelta::Pixels(pt) => (f32::from(pt.x), f32::from(pt.y), f32::from(pt.y)),
        };

        if event.modifiers.shift {
            cx.stop_propagation();
            let horiz = if dx_px.abs() > 0.01 { -dx_px } else { -dy_horiz_px } * speed;
            if self.scroll_horizontal_by(horiz) {
                cx.notify();
            }
            return;
        }

        // Only treat wheel as horizontal when horizontal delta actually dominates vertical (prevents trackpad jitter from breaking vertical scroll).
        if dx_px.abs() > 0.5 && dx_px.abs() > dy_vert_px.abs() {
            cx.stop_propagation();
            if self.scroll_horizontal_by(-dx_px * speed) {
                cx.notify();
            }
            return;
        }

        if dy_vert_px.abs() > 0.01 {
            cx.stop_propagation();
            if self.scroll_vertical_by(dy_vert_px * speed) {
                cx.notify();
            }
        }
    }

    fn mark_local_edit(&mut self) {
        let diff = if self.last_edit_was_typing && self.lines.len() == self.saved_lines.len() {
            self.diff_state
                .notify_line_edited(self.cursor_line, &self.saved_lines, &self.lines)
                .clone()
        } else {
            self.diff_state
                .recompute(&self.saved_lines, &self.lines)
                .clone()
        };
        self.dirty = diff.added > 0 || diff.modified > 0 || diff.deleted > 0;
        self.line_diffs = diff.marks;
        self.added_count = diff.added;
        self.modified_count = diff.modified;
        self.deleted_count = diff.deleted;
        self.recompute_max_line_cols();
        self.ensure_cursor_visible_x();
        self.recompute_search_matches();
        self.sync_tab_flags();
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

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let key = ks.key.to_ascii_lowercase();
        let mods = ks.modifiers;
        let norm = normalize_hotkey(&key, ks.key_char.as_deref());

        // Let workspace-level shortcuts bubble up cleanly without hijacking EditorPane's Ctrl+Shift+K.
        if should_bubble_editor_shortcut(
            &key,
            ks.key_char.as_deref(),
            mods.control,
            mods.alt,
            mods.shift,
            mods.platform,
        ) {
            return;
        }

        // Ctrl+S / Ctrl+Shift+S -> save to server.
        if (mods.control || mods.platform) && !mods.alt && norm == Some('s') {
            cx.stop_propagation();
            self.save(mods.shift, cx);
            return;
        }

        // Ctrl+F -> open or focus find bar (toggle closed if already open & focused).
        if (mods.control || mods.platform) && !mods.alt && norm == Some('f') {
            cx.stop_propagation();
            if !self.search_open {
                self.search_open = true;
                self.search_focused = true;
                self.find_anim_seq = self.find_anim_seq.wrapping_add(1);
                self.recompute_search_matches();
                self.arm_find_caret_blink(cx);
            } else if !self.search_focused {
                self.search_focused = true;
                self.arm_find_caret_blink(cx);
            } else {
                self.search_open = false;
                self.search_focused = false;
            }
            cx.notify();
            return;
        }

        // Handle typing inside inline search bar ONLY when search bar itself is focused.
        if self.search_open && self.search_focused {
            self.arm_find_caret_blink(cx);
            if (mods.control || mods.platform) && !mods.alt && norm == Some('v') {
                cx.stop_propagation();
                let pasted = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .filter(|s| !s.is_empty())
                    .or_else(|| match clipboard::read_clipboard_or_primary() {
                        Ok(clipboard::ClipboardPayload::Text(txt)) if !txt.is_empty() => Some(txt),
                        _ => None,
                    });
                if let Some(txt) = pasted {
                    self.search_query.push_str(&txt.replace(['\r', '\n'], " "));
                    self.recompute_search_matches();
                    if let Some(&first) = self.search_matches.first() {
                        self.scroll_handle
                            .scroll_to_item(first, ScrollStrategy::Center);
                    }
                    cx.notify();
                }
                return;
            }
            if (mods.control || mods.platform) && !mods.alt && norm == Some('u') {
                cx.stop_propagation();
                self.search_query.clear();
                self.recompute_search_matches();
                cx.notify();
                return;
            }
            match key.as_str() {
                "escape" => {
                    cx.stop_propagation();
                    self.search_open = false;
                    self.search_focused = false;
                    cx.notify();
                    return;
                }
                "enter" | "return" => {
                    cx.stop_propagation();
                    self.jump_search(if mods.shift { -1 } else { 1 });
                    self.search_focused = false;
                    cx.notify();
                    return;
                }
                "backspace" => {
                    cx.stop_propagation();
                    if mods.control || mods.alt {
                        self.search_query.clear();
                    } else {
                        self.search_query.pop();
                    }
                    self.recompute_search_matches();
                    if let Some(&first) = self.search_matches.first() {
                        self.scroll_handle
                            .scroll_to_item(first, ScrollStrategy::Center);
                    }
                    cx.notify();
                    return;
                }
                "delete" | "tab" | "backtab" => {
                    cx.stop_propagation();
                    return;
                }
                _ if !mods.control && !mods.alt && !mods.platform => {
                    let ch_opt = ks.key_char.as_deref().or_else(|| {
                        if key == "space" {
                            Some(" ")
                        } else if ks.key.chars().count() == 1 {
                            Some(ks.key.as_str())
                        } else {
                            None
                        }
                    });
                    if let Some(ch_str) = ch_opt {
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
            // Keep all other keys isolated while Find input is focused so they cannot edit code behind it.
            return;
        }

        if self.is_showing_image()
            && (((mods.control || mods.platform) && !mods.alt && norm == Some('c'))
                || (mods.control && !mods.shift && !mods.alt && key == "insert"))
        {
            cx.stop_propagation();
            self.copy_image(cx);
            return;
        }

        if self.binary || self.lines.is_empty() {
            return;
        }

        // Ctrl/Cmd+Z -> Undo; Ctrl/Cmd+Shift+Z or Ctrl/Cmd+Y -> Redo.
        if (mods.control || mods.platform) && !mods.alt && norm == Some('z') {
            cx.stop_propagation();
            if self.block_if_truncated(cx) {
                return;
            }
            let changed = if mods.shift { self.redo() } else { self.undo() };
            if changed {
                cx.notify();
            }
            return;
        }
        if (mods.control || mods.platform) && !mods.alt && !mods.shift && norm == Some('y') {
            cx.stop_propagation();
            if self.block_if_truncated(cx) {
                return;
            }
            if self.redo() {
                cx.notify();
            }
            return;
        }

        // Ctrl/Cmd+A selects the entire file.
        if (mods.control || mods.platform) && !mods.alt && norm == Some('a') {
            cx.stop_propagation();
            let last_line = self.lines.len().saturating_sub(1);
            let last_col = self.lines[last_line].chars().count();
            self.sel_anchor = Some((0, 0));
            self.cursor_line = last_line;
            self.cursor_col = last_col;
            self.desired_col = None;
            cx.notify();
            return;
        }

        // Ctrl/Cmd+C or Ctrl+Insert copies active selection (or current line when nothing selected).
        if ((mods.control || mods.platform) && !mods.alt && norm == Some('c'))
            || (mods.control && !mods.shift && !mods.alt && key == "insert")
        {
            cx.stop_propagation();
            self.copy_selection_or_line(cx);
            return;
        }

        // Ctrl/Cmd+X cuts active selection (or current line when nothing selected).
        if (mods.control || mods.platform) && !mods.alt && !mods.shift && norm == Some('x') {
            cx.stop_propagation();
            if self.block_if_truncated(cx) {
                return;
            }
            if let Some(sel) = self.selected_text() {
                clipboard::copy_text_to_system(sel, cx);
                self.push_undo(false);
                self.delete_selection();
                self.mark_local_edit();
                self.ensure_cursor_visible_y();
                cx.notify();
            } else if let Some(line) = self.lines.get(self.cursor_line).cloned() {
                clipboard::copy_text_to_system(format!("{line}\n"), cx);
                self.push_undo(false);
                if self.lines.len() > 1 {
                    self.lines.remove(self.cursor_line);
                    self.cursor_line = self.cursor_line.min(self.lines.len().saturating_sub(1));
                } else {
                    self.lines[0].clear();
                }
                self.clamp_cursor_col();
                self.desired_col = None;
                self.mark_local_edit();
                self.ensure_cursor_visible_y();
                cx.notify();
            }
            return;
        }

        // Ctrl/Cmd+Shift+K deletes current line (or all selected lines).
        if (mods.control || mods.platform) && mods.shift && !mods.alt && norm == Some('k') {
            cx.stop_propagation();
            if self.block_if_truncated(cx) {
                return;
            }
            self.push_undo(false);
            let (sl, el) = self
                .normalized_selection()
                .map(|((a, _), (b, _))| (a, b))
                .unwrap_or((self.cursor_line, self.cursor_line));
            let el = el.min(self.lines.len().saturating_sub(1));
            if sl == 0 && el + 1 >= self.lines.len() {
                self.lines = vec![String::new()];
                self.cursor_line = 0;
                self.cursor_col = 0;
            } else {
                self.lines.drain(sl..=el);
                self.cursor_line = sl.min(self.lines.len().saturating_sub(1));
                self.clamp_cursor_col();
            }
            self.sel_anchor = None;
            self.desired_col = None;
            self.mark_local_edit();
            self.ensure_cursor_visible_y();
            cx.notify();
            return;
        }

        // Ctrl/Cmd+V or Shift+Insert pastes clipboard text at cursor (replacing active selection).
        if ((mods.control || mods.platform) && !mods.alt && norm == Some('v'))
            || (mods.shift && !mods.control && !mods.alt && key == "insert")
        {
            cx.stop_propagation();
            if self.block_if_truncated(cx) {
                return;
            }
            let text_opt = cx
                .read_from_clipboard()
                .and_then(|item| item.text())
                .filter(|s| !s.is_empty())
                .or_else(|| match clipboard::read_clipboard_or_primary() {
                    Ok(clipboard::ClipboardPayload::Text(txt)) if !txt.is_empty() => Some(txt),
                    _ => None,
                });
            if let Some(txt) = text_opt {
                self.push_undo(false);
                self.insert_text_at_cursor(&txt);
                self.mark_local_edit();
                self.ensure_cursor_visible_y();
                cx.notify();
            }
            return;
        }

        // Alt+Up / Alt+Down moves current line (or selected lines) up/down like VS Code & Zed.
        if mods.alt && !mods.control && !mods.platform && matches!(key.as_str(), "up" | "down") {
            cx.stop_propagation();
            if self.block_if_truncated(cx) {
                return;
            }
            let (sl, el) = self
                .normalized_selection()
                .map(|((a, _), (b, _))| (a, b))
                .unwrap_or((self.cursor_line, self.cursor_line));
            if key == "up" && sl > 0 {
                self.push_undo(false);
                let above = self.lines.remove(sl - 1);
                self.lines.insert(el, above);
                self.cursor_line = self.cursor_line.saturating_sub(1);
                if let Some((al, ac)) = self.sel_anchor {
                    self.sel_anchor = Some((al.saturating_sub(1), ac));
                }
                self.mark_local_edit();
                self.ensure_cursor_visible_y();
                cx.notify();
            } else if key == "down" && el + 1 < self.lines.len() {
                self.push_undo(false);
                let below = self.lines.remove(el + 1);
                self.lines.insert(sl, below);
                self.cursor_line += 1;
                if let Some((al, ac)) = self.sel_anchor {
                    self.sel_anchor = Some((al + 1, ac));
                }
                self.mark_local_edit();
                self.ensure_cursor_visible_y();
                cx.notify();
            }
            return;
        }

        // Ctrl+Up / Ctrl+Down scrolls viewport without losing cursor.
        if mods.control && !mods.shift && !mods.alt && !mods.platform && matches!(key.as_str(), "up" | "down") {
            cx.stop_propagation();
            let delta = if key == "up" { self.row_height_px() } else { -self.row_height_px() };
            if self.scroll_vertical_by(delta) {
                cx.notify();
            }
            return;
        }

        let word_mod = mods.control || (mods.alt && !mods.platform);

        match key.as_str() {
            "escape" if !mods.control && !mods.alt && !mods.platform => {
                if self.sel_anchor.is_some() {
                    cx.stop_propagation();
                    self.sel_anchor = None;
                    cx.notify();
                } else if self.search_open {
                    cx.stop_propagation();
                    self.search_open = false;
                    self.search_focused = false;
                    cx.notify();
                }
            }
            "up" if !mods.alt => {
                cx.stop_propagation();
                if mods.shift {
                    if self.sel_anchor.is_none() {
                        self.sel_anchor = Some((self.cursor_line, self.cursor_col));
                    }
                } else {
                    if let Some(((sl, sc), _)) = self.normalized_selection() {
                        self.cursor_line = sl;
                        self.cursor_col = sc;
                    }
                    self.sel_anchor = None;
                }
                if mods.platform {
                    self.cursor_line = 0;
                    self.cursor_col = 0;
                    self.desired_col = None;
                } else {
                    let target_col = self.desired_col.unwrap_or(self.cursor_col);
                    self.desired_col = Some(target_col);
                    if self.cursor_line > 0 {
                        self.cursor_line -= 1;
                        let len = self.lines[self.cursor_line].chars().count();
                        self.cursor_col = target_col.min(len);
                    } else {
                        self.cursor_col = 0;
                    }
                }
                self.ensure_cursor_visible_y();
                self.ensure_cursor_visible_x_with_window(window);
                cx.notify();
            }
            "down" if !mods.alt => {
                cx.stop_propagation();
                if mods.shift {
                    if self.sel_anchor.is_none() {
                        self.sel_anchor = Some((self.cursor_line, self.cursor_col));
                    }
                } else {
                    if let Some((_, (el, ec))) = self.normalized_selection() {
                        self.cursor_line = el;
                        self.cursor_col = ec;
                    }
                    self.sel_anchor = None;
                }
                if mods.platform {
                    self.cursor_line = self.lines.len().saturating_sub(1);
                    self.cursor_col = self.lines[self.cursor_line].chars().count();
                    self.desired_col = None;
                } else {
                    let target_col = self.desired_col.unwrap_or(self.cursor_col);
                    self.desired_col = Some(target_col);
                    if self.cursor_line + 1 < self.lines.len() {
                        self.cursor_line += 1;
                        let len = self.lines[self.cursor_line].chars().count();
                        self.cursor_col = target_col.min(len);
                    } else {
                        self.cursor_col = self.lines[self.cursor_line].chars().count();
                    }
                }
                self.ensure_cursor_visible_y();
                self.ensure_cursor_visible_x_with_window(window);
                cx.notify();
            }
            "pageup" if !mods.platform => {
                cx.stop_propagation();
                let step = self.visible_page_lines();
                if mods.shift {
                    if self.sel_anchor.is_none() {
                        self.sel_anchor = Some((self.cursor_line, self.cursor_col));
                    }
                } else {
                    self.sel_anchor = None;
                }
                let target_col = self.desired_col.unwrap_or(self.cursor_col);
                self.desired_col = Some(target_col);
                self.cursor_line = self.cursor_line.saturating_sub(step);
                self.cursor_col = target_col.min(self.lines[self.cursor_line].chars().count());
                self.ensure_cursor_visible_y();
                cx.notify();
            }
            "pagedown" if !mods.platform => {
                cx.stop_propagation();
                let step = self.visible_page_lines();
                if mods.shift {
                    if self.sel_anchor.is_none() {
                        self.sel_anchor = Some((self.cursor_line, self.cursor_col));
                    }
                } else {
                    self.sel_anchor = None;
                }
                let target_col = self.desired_col.unwrap_or(self.cursor_col);
                self.desired_col = Some(target_col);
                self.cursor_line = (self.cursor_line + step).min(self.lines.len().saturating_sub(1));
                self.cursor_col = target_col.min(self.lines[self.cursor_line].chars().count());
                self.ensure_cursor_visible_y();
                cx.notify();
            }
            "left" => {
                cx.stop_propagation();
                self.desired_col = None;
                if !mods.shift {
                    if let Some(((sl, sc), _)) = self.normalized_selection() {
                        self.cursor_line = sl;
                        self.cursor_col = sc;
                        self.sel_anchor = None;
                        self.ensure_cursor_visible_y();
                        self.ensure_cursor_visible_x_with_window(window);
                        cx.notify();
                        return;
                    }
                    self.sel_anchor = None;
                } else if self.sel_anchor.is_none() {
                    self.sel_anchor = Some((self.cursor_line, self.cursor_col));
                }
                if mods.platform {
                    let indent_col = first_non_ws_col(&self.lines[self.cursor_line]);
                    self.cursor_col = if self.cursor_col == indent_col { 0 } else { indent_col };
                } else if word_mod {
                    if self.cursor_col > 0 {
                        self.cursor_col = word_boundary_left(&self.lines[self.cursor_line], self.cursor_col);
                    } else if self.cursor_line > 0 {
                        self.cursor_line -= 1;
                        self.cursor_col = self.lines[self.cursor_line].chars().count();
                    }
                } else if self.cursor_col > 0 {
                    self.cursor_col -= 1;
                } else if self.cursor_line > 0 {
                    self.cursor_line -= 1;
                    self.cursor_col = self.lines[self.cursor_line].chars().count();
                }
                self.ensure_cursor_visible_y();
                self.ensure_cursor_visible_x_with_window(window);
                cx.notify();
            }
            "right" => {
                cx.stop_propagation();
                self.desired_col = None;
                if !mods.shift {
                    if let Some((_, (el, ec))) = self.normalized_selection() {
                        self.cursor_line = el;
                        self.cursor_col = ec;
                        self.sel_anchor = None;
                        self.ensure_cursor_visible_y();
                        self.ensure_cursor_visible_x_with_window(window);
                        cx.notify();
                        return;
                    }
                    self.sel_anchor = None;
                } else if self.sel_anchor.is_none() {
                    self.sel_anchor = Some((self.cursor_line, self.cursor_col));
                }
                let len = self.lines[self.cursor_line].chars().count();
                if mods.platform {
                    self.cursor_col = len;
                } else if word_mod {
                    if self.cursor_col < len {
                        self.cursor_col = word_boundary_right(&self.lines[self.cursor_line], self.cursor_col);
                    } else if self.cursor_line + 1 < self.lines.len() {
                        self.cursor_line += 1;
                        self.cursor_col = 0;
                    }
                } else if self.cursor_col < len {
                    self.cursor_col += 1;
                } else if self.cursor_line + 1 < self.lines.len() {
                    self.cursor_line += 1;
                    self.cursor_col = 0;
                }
                self.ensure_cursor_visible_y();
                self.ensure_cursor_visible_x_with_window(window);
                cx.notify();
            }
            "home" if !mods.alt => {
                cx.stop_propagation();
                self.desired_col = None;
                if !mods.shift {
                    self.sel_anchor = None;
                } else if self.sel_anchor.is_none() {
                    self.sel_anchor = Some((self.cursor_line, self.cursor_col));
                }
                if mods.control || mods.platform {
                    self.cursor_line = 0;
                    self.cursor_col = 0;
                } else {
                    let indent_col = first_non_ws_col(&self.lines[self.cursor_line]);
                    self.cursor_col = if self.cursor_col == indent_col { 0 } else { indent_col };
                }
                self.ensure_cursor_visible_y();
                self.ensure_cursor_visible_x_with_window(window);
                cx.notify();
            }
            "end" if !mods.alt => {
                cx.stop_propagation();
                self.desired_col = None;
                if !mods.shift {
                    self.sel_anchor = None;
                } else if self.sel_anchor.is_none() {
                    self.sel_anchor = Some((self.cursor_line, self.cursor_col));
                }
                if mods.control || mods.platform {
                    self.cursor_line = self.lines.len().saturating_sub(1);
                }
                self.cursor_col = self.lines[self.cursor_line].chars().count();
                self.ensure_cursor_visible_y();
                self.ensure_cursor_visible_x_with_window(window);
                cx.notify();
            }
            "backspace" if !mods.platform => {
                cx.stop_propagation();
                if self.block_if_truncated(cx) {
                    return;
                }
                self.desired_col = None;
                if self.normalized_selection().is_some() {
                    self.push_undo(false);
                    self.delete_selection();
                    self.mark_local_edit();
                } else if word_mod {
                    if self.cursor_col > 0 {
                        self.push_undo(false);
                        let new_col = word_boundary_left(&self.lines[self.cursor_line], self.cursor_col);
                        let b0 = Self::char_to_byte(&self.lines[self.cursor_line], new_col);
                        let b1 = Self::char_to_byte(&self.lines[self.cursor_line], self.cursor_col);
                        self.lines[self.cursor_line].replace_range(b0..b1, "");
                        self.cursor_col = new_col;
                        self.mark_local_edit();
                    } else if self.cursor_line > 0 {
                        self.push_undo(false);
                        let cur = self.lines.remove(self.cursor_line);
                        self.cursor_line -= 1;
                        self.cursor_col = self.lines[self.cursor_line].chars().count();
                        self.lines[self.cursor_line].push_str(&cur);
                        self.mark_local_edit();
                    }
                } else if self.cursor_col > 0 {
                    self.push_undo(true);
                    let b_end = Self::char_to_byte(&self.lines[self.cursor_line], self.cursor_col);
                    let b_start =
                        Self::char_to_byte(&self.lines[self.cursor_line], self.cursor_col - 1);
                    self.lines[self.cursor_line].replace_range(b_start..b_end, "");
                    self.cursor_col -= 1;
                    self.mark_local_edit();
                } else if self.cursor_line > 0 {
                    self.push_undo(false);
                    let cur = self.lines.remove(self.cursor_line);
                    self.cursor_line -= 1;
                    self.cursor_col = self.lines[self.cursor_line].chars().count();
                    self.lines[self.cursor_line].push_str(&cur);
                    self.mark_local_edit();
                }
                self.ensure_cursor_visible_y();
                cx.notify();
            }
            "delete" if !mods.platform => {
                cx.stop_propagation();
                if self.block_if_truncated(cx) {
                    return;
                }
                self.desired_col = None;
                let len = self.lines[self.cursor_line].chars().count();
                if self.normalized_selection().is_some() {
                    self.push_undo(false);
                    self.delete_selection();
                    self.mark_local_edit();
                } else if word_mod {
                    if self.cursor_col < len {
                        self.push_undo(false);
                        let end_col = word_boundary_right(&self.lines[self.cursor_line], self.cursor_col);
                        let b0 = Self::char_to_byte(&self.lines[self.cursor_line], self.cursor_col);
                        let b1 = Self::char_to_byte(&self.lines[self.cursor_line], end_col);
                        self.lines[self.cursor_line].replace_range(b0..b1, "");
                        self.mark_local_edit();
                    } else if self.cursor_line + 1 < self.lines.len() {
                        self.push_undo(false);
                        let next = self.lines.remove(self.cursor_line + 1);
                        self.lines[self.cursor_line].push_str(&next);
                        self.mark_local_edit();
                    }
                } else if self.cursor_col < len {
                    self.push_undo(true);
                    let b_start = Self::char_to_byte(&self.lines[self.cursor_line], self.cursor_col);
                    let b_end =
                        Self::char_to_byte(&self.lines[self.cursor_line], self.cursor_col + 1);
                    self.lines[self.cursor_line].replace_range(b_start..b_end, "");
                    self.mark_local_edit();
                } else if self.cursor_line + 1 < self.lines.len() {
                    self.push_undo(false);
                    let next = self.lines.remove(self.cursor_line + 1);
                    self.lines[self.cursor_line].push_str(&next);
                    self.mark_local_edit();
                }
                self.ensure_cursor_visible_y();
                cx.notify();
            }
            "enter" | "return" if !mods.control && !mods.alt && !mods.platform => {
                cx.stop_propagation();
                if self.block_if_truncated(cx) {
                    return;
                }
                self.push_undo(false);
                self.delete_selection();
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
                self.desired_col = None;
                self.mark_local_edit();
                self.ensure_cursor_visible_y();
                cx.notify();
            }
            "tab" | "backtab" if !mods.control && !mods.alt && !mods.platform => {
                cx.stop_propagation();
                if self.block_if_truncated(cx) {
                    return;
                }
                let outdent = mods.shift || key == "backtab";
                let indent = if file_extension(&self.path) == "go" {
                    "\t"
                } else {
                    tab_spaces(self.tab_size)
                };
                let indent_chars = indent.chars().count();
                let multi_sel = self
                    .normalized_selection()
                    .filter(|((sl, _), (el, _))| sl != el);
                if let Some(((sl, _), (el, _))) = multi_sel {
                    self.push_undo(false);
                    let el = el.min(self.lines.len().saturating_sub(1));
                    for idx in sl..=el {
                        if outdent {
                            if self.lines[idx].starts_with('\t') {
                                self.lines[idx].remove(0);
                            } else {
                                let sp = self.lines[idx]
                                    .chars()
                                    .take(self.tab_size)
                                    .take_while(|c| *c == ' ')
                                    .count();
                                if sp > 0 {
                                    self.lines[idx].drain(..sp);
                                }
                            }
                        } else {
                            self.lines[idx].insert_str(0, indent);
                        }
                    }
                    self.clamp_cursor_col();
                    self.mark_local_edit();
                    cx.notify();
                } else if outdent {
                    let removed = if self.lines[self.cursor_line].starts_with('\t') {
                        self.push_undo(false);
                        self.lines[self.cursor_line].remove(0);
                        1
                    } else {
                        let sp = self.lines[self.cursor_line]
                            .chars()
                            .take(self.tab_size)
                            .take_while(|c| *c == ' ')
                            .count();
                        if sp > 0 {
                            self.push_undo(false);
                            self.lines[self.cursor_line].drain(..sp);
                            sp
                        } else {
                            0
                        }
                    };
                    if removed > 0 {
                        self.cursor_col = self.cursor_col.saturating_sub(removed);
                        self.desired_col = None;
                        self.mark_local_edit();
                        cx.notify();
                    }
                } else {
                    self.push_undo(false);
                    self.delete_selection();
                    let b_idx = Self::char_to_byte(&self.lines[self.cursor_line], self.cursor_col);
                    self.lines[self.cursor_line].insert_str(b_idx, indent);
                    self.cursor_col += indent_chars;
                    self.desired_col = None;
                    self.mark_local_edit();
                    cx.notify();
                }
            }
            _ if !mods.control && !mods.alt && !mods.platform => {
                let text = ks.key_char.as_deref().or_else(|| {
                    if key == "space" {
                        Some(" ")
                    } else if ks.key.chars().count() == 1 {
                        Some(ks.key.as_str())
                    } else {
                        None
                    }
                });
                if let Some(txt) = text {
                    if !txt.is_empty() && !txt.chars().any(|c| c.is_control()) {
                        cx.stop_propagation();
                        if self.block_if_truncated(cx) {
                            return;
                        }
                        let had_sel = self.normalized_selection().is_some();
                        self.push_undo(!had_sel);
                        self.insert_text_at_cursor(txt);
                        self.mark_local_edit();
                        self.ensure_cursor_visible_y();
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
        let font_bits = f32::from(self.font_size).to_bits();
        if self.measured_font_bits != font_bits || self.measured_font_family != self.font_family {
            let base_font = theme::mono_font_with_family(&self.font_family, false, false);
            let sample = "MMMMMMMMMM";
            let run = TextRun {
                len: sample.len(),
                font: base_font,
                color: theme::ink_primary().into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let shaped = window.text_system().shape_line(
                SharedString::from(sample),
                self.font_size,
                &[run],
                None,
            );
            self.measured_char_w = (f32::from(shaped.width) / 10.0).max(3.5);
            self.measured_font_bits = font_bits;
            self.measured_font_family = self.font_family.clone();
        }
        let focused = self.focus_handle.is_focused(window);
        let line_count = self.lines.len();
        let tw = self.tab_size;
        let ts = tab_spaces(tw);
        let line_h = px(self.row_height_px());
        let font_sz = self.font_size;
        let base_font = theme::mono_font_with_family(&self.font_family, false, false);
        let ext = file_extension(&self.path).to_string();
        let cur_line = self.cursor_line;
        let cur_col = self.cursor_col;
        let sel_range = self.normalized_selection();
        let agent_line = self.agent_line;
        let agent_col = self.agent_col;
        let cw = self.char_width_px();
        let gutter_w = self.gutter_width();
        let gutter_total_w = self.code_origin_offset_x();
        let search_q = if self.search_open && !self.search_query.trim().is_empty() {
            Some(self.search_query.trim().to_lowercase())
        } else {
            None
        };

        let is_image_file = image_format_for_path(&self.path).is_some();
        let is_svg_file = file_extension(&self.path).eq_ignore_ascii_case("svg");
        let showing_image = is_image_file && !(is_svg_file && self.show_image_source);

        let max_scroll_x = self.max_scroll_x();
        let scroll_x = self.scroll_x.clamp(0.0, max_scroll_x);
        let vp_w = self.code_viewport_width();
        let content_w = self.content_width_px().max(vp_w);
        let show_hscroll = !self.loading && !self.binary && !showing_image && max_scroll_x > 0.5;
        let thumb_frac = (vp_w / content_w).clamp(0.08, 1.0);
        let thumb_left_frac = if max_scroll_x > 0.0 {
            (scroll_x / max_scroll_x).clamp(0.0, 1.0) * (1.0 - thumb_frac)
        } else {
            0.0
        };

        let max_scroll_y = self.max_scroll_y();
        let (scroll_y, vp_h) = {
            let base = &self.scroll_handle.0.borrow().base_handle;
            (
                (-f32::from(base.offset().y)).clamp(0.0, max_scroll_y),
                f32::from(base.bounds().size.height).max(1.0),
            )
        };
        let content_h = ((line_count as f32) * self.row_height_px() + 12.0).max(vp_h);
        let show_vscroll = !self.loading && !self.binary && !showing_image && max_scroll_y > 0.5;
        let vthumb_frac = (vp_h / content_h).clamp(0.06, 1.0);
        let vthumb_top_frac = if max_scroll_y > 0.0 {
            (scroll_y / max_scroll_y).clamp(0.0, 1.0) * (1.0 - vthumb_frac)
        } else {
            0.0
        };

        div()
            .id(SharedString::from(format!("editor-pane-{}", self.path)))
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &crate::EditUndo, _, cx| {
                if !this.search_focused && !this.block_if_truncated(cx) && this.undo() {
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &crate::EditRedo, _, cx| {
                if !this.search_focused && !this.block_if_truncated(cx) && this.redo() {
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &crate::EditCut, _, cx| {
                this.perform_cut(cx);
            }))
            .on_action(cx.listener(|this, _: &crate::EditCopy, _, cx| {
                if this.search_open && this.search_focused {
                    if !this.search_query.is_empty() {
                        clipboard::copy_text_to_system(this.search_query.clone(), cx);
                    }
                } else {
                    this.copy_selection_or_line(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &crate::EditPaste, _, cx| {
                this.perform_paste(cx);
            }))
            .on_action(cx.listener(|this, _: &crate::EditSelectAll, _, cx| {
                this.perform_select_all(cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.search_focused = false;
                    this.focus_handle.focus(window);
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &gpui::MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.selecting = false;
                    this.focus_handle.focus(window);
                    if let Some(cb) = this.on_context_menu.clone() {
                        cb(ev.position, window, cx);
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    let mut changed = false;
                    if this.selecting {
                        this.selecting = false;
                        if this.sel_anchor == Some((this.cursor_line, this.cursor_col)) {
                            this.sel_anchor = None;
                        }
                        changed = true;
                    }
                    if this.image_pan_drag.take().is_some() {
                        changed = true;
                    }
                    if changed {
                        cx.notify();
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
            // Inline Ctrl+F search widget
            .when(self.search_open, |el| {
                let match_label = if self.search_query.is_empty() {
                    "Type to find...".to_string()
                } else if self.search_matches.is_empty() {
                    "No results".to_string()
                } else {
                    format!("{}/{}", self.search_idx + 1, self.search_matches.len())
                };
                let find_active = self.search_focused && focused;
                let query_empty = self.search_query.is_empty();
                let query_text = self.search_query.clone();
                let find_anim_seq = self.find_anim_seq;
                el.child(ui::maybe_animate(
                    div()
                        .h(theme::s(34.0))
                        .px(theme::s(10.0))
                        .bg(theme::bg_surface())
                        .border_b_1()
                        .border_color(theme::border_strong())
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(theme::s(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .flex()
                                .items_center()
                                .gap(theme::s(6.0))
                                .child(icons::icon(icons::SEARCH, 13.0, theme::ink_secondary()))
                                .child(
                                    div()
                                        .id("ed-find-input")
                                        .flex_1()
                                        .min_w(theme::s(68.0))
                                        .max_w(theme::s(320.0))
                                        .h(theme::s(24.0))
                                        .px(theme::s(7.0))
                                        .rounded(theme::s(5.0))
                                        .overflow_hidden()
                                        .bg(theme::bg_input())
                                        .border_1()
                                        .border_color(if find_active {
                                            theme::accent()
                                        } else {
                                            theme::border_strong()
                                        })
                                        .cursor_text()
                                        .flex()
                                        .items_center()
                                        .font_family(theme::mono_font_family())
                                        .text_size(theme::st(11.0))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, window, cx| {
                                                cx.stop_propagation();
                                                this.search_focused = true;
                                                this.arm_find_caret_blink(cx);
                                                this.focus_handle.focus(window);
                                                cx.notify();
                                            }),
                                        )
                                        .when(query_empty, |box_el| {
                                            let caret_op = if self.find_caret_visible { 1.0 } else { 0.15 };
                                            box_el
                                                .when(find_active, |b| {
                                                    b.child(
                                                        div()
                                                            .w(px(1.5))
                                                            .h(theme::s(13.0))
                                                            .mr(px(1.0))
                                                            .flex_shrink_0()
                                                            .bg(theme::accent())
                                                            .opacity(caret_op),
                                                    )
                                                })
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .whitespace_nowrap()
                                                        .overflow_hidden()
                                                        .text_color(theme::ink_placeholder())
                                                        .child("Find..."),
                                                )
                                        })
                                        .when(!query_empty, |box_el| {
                                            let caret_op = if self.find_caret_visible { 1.0 } else { 0.15 };
                                            box_el
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .whitespace_nowrap()
                                                        .overflow_hidden()
                                                        .text_color(theme::ink_bright())
                                                        .child(SharedString::from(query_text)),
                                                )
                                                .when(find_active, |b| {
                                                    b.child(
                                                        div()
                                                            .w(px(1.5))
                                                            .h(theme::s(13.0))
                                                            .ml(px(1.0))
                                                            .flex_shrink_0()
                                                            .bg(theme::accent())
                                                            .opacity(caret_op),
                                                    )
                                                })
                                        }),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .whitespace_nowrap()
                                        .font_family(theme::mono_font_family())
                                        .text_size(theme::st(10.5))
                                        .text_color(theme::ink_muted())
                                        .child(SharedString::from(match_label)),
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
                                        .id("ed-find-prev")
                                        .flex_shrink_0()
                                        .min_w(theme::s(24.0))
                                        .h(theme::s(24.0))
                                        .px(theme::s(8.0))
                                        .rounded(theme::s(5.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .hover(|s| s.bg(theme::bg_elevated()))
                                        .whitespace_nowrap()
                                        .text_size(theme::st(10.5))
                                        .text_color(theme::ink_secondary())
                                        .cursor_pointer()
                                        .tooltip(tooltip::tip("Previous match", Some("Shift+Enter")))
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
                                        .id("ed-find-next")
                                        .flex_shrink_0()
                                        .min_w(theme::s(24.0))
                                        .h(theme::s(24.0))
                                        .px(theme::s(8.0))
                                        .rounded(theme::s(5.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .hover(|s| s.bg(theme::bg_elevated()))
                                        .whitespace_nowrap()
                                        .text_size(theme::st(10.5))
                                        .text_color(theme::ink_secondary())
                                        .cursor_pointer()
                                        .tooltip(tooltip::tip("Next match", Some("Enter")))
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
                                        .id("ed-find-close")
                                        .flex_shrink_0()
                                        .w(theme::s(24.0))
                                        .h(theme::s(24.0))
                                        .rounded(theme::s(5.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .hover(|s| s.bg(theme::bg_elevated()))
                                        .cursor_pointer()
                                        .tooltip(tooltip::tip("Close Find", Some("Esc")))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.search_open = false;
                                                this.search_focused = false;
                                                cx.notify();
                                            }),
                                        )
                                        .child(icons::icon(icons::CLOSE, 12.0, theme::ink_muted())),
                                ),
                        ),
                    SharedString::from(format!("ed-find-in-{find_anim_seq}")),
                    Animation::new(Duration::from_millis(165))
                        .with_easing(theme::ease_apple_spring),
                    |bar, d| bar.opacity(0.15 + 0.85 * d).mt(px(theme::sf((1.0 - d) * -8.0))),
                ))
            })
            // Inline top state banners (truncated preview, remote deletion, unsaved conflict)
            .when(self.truncated && !self.loading && !showing_image, |el| {
                el.child(
                    div()
                        .w_full()
                        .px(theme::s(12.0))
                        .py(theme::s(6.0))
                        .bg(theme::waiting_tint())
                        .border_b_1()
                        .border_color(theme::border_strong())
                        .overflow_hidden()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(theme::s(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w(theme::s(140.0))
                                .max_w_full()
                                .flex()
                                .items_center()
                                .gap(theme::s(8.0))
                                .child(
                                    div()
                                        .w(theme::s(7.0))
                                        .h(theme::s(7.0))
                                        .rounded(theme::s(4.0))
                                        .flex_shrink_0()
                                        .bg(theme::waiting()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(theme::st(11.5))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(theme::ink_bright())
                                        .child("Large file truncated for preview (read-only)"),
                                ),
                        )
                        .child(
                            div()
                                .id("ed-truncated-open-pc")
                                .flex_shrink_0()
                                .h(theme::s(24.0))
                                .px(theme::s(9.0))
                                .rounded(theme::s(5.0))
                                .bg(theme::btn_primary_bg())
                                .hover(|s| s.bg(theme::btn_primary_hover()))
                                .flex()
                                .items_center()
                                .gap(theme::s(5.0))
                                .text_size(theme::st(11.0))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(theme::btn_primary_fg())
                                .whitespace_nowrap()
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.trigger_open_on_pc(window, cx);
                                    }),
                                )
                                .child(icons::icon(icons::OPEN_EXTERNAL, 11.5, theme::btn_primary_fg()))
                                .child("Open on PC"),
                        ),
                )
            })
            .when(self.deleted && !self.loading, |el| {
                el.child(
                    div()
                        .w_full()
                        .px(theme::s(12.0))
                        .py(theme::s(6.0))
                        .bg(theme::danger_surface())
                        .border_b_1()
                        .border_color(theme::danger())
                        .overflow_hidden()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(theme::s(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w(theme::s(140.0))
                                .max_w_full()
                                .flex()
                                .items_center()
                                .gap(theme::s(8.0))
                                .child(icons::icon(icons::TRASH, 13.0, theme::danger()))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(theme::st(11.5))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(theme::danger_ink())
                                        .child("File was deleted on server"),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(theme::s(6.0))
                                .child(
                                    div()
                                        .id("ed-deleted-save-copy")
                                        .flex_shrink_0()
                                        .h(theme::s(24.0))
                                        .px(theme::s(9.0))
                                        .rounded(theme::s(5.0))
                                        .bg(theme::btn_primary_bg())
                                        .hover(|s| s.bg(theme::btn_primary_hover()))
                                        .flex()
                                        .items_center()
                                        .text_size(theme::st(11.0))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(theme::btn_primary_fg())
                                        .whitespace_nowrap()
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.save(true, cx);
                                            }),
                                        )
                                        .child("Save Copy"),
                                )
                                .child(
                                    div()
                                        .id("ed-deleted-reload")
                                        .flex_shrink_0()
                                        .h(theme::s(24.0))
                                        .px(theme::s(9.0))
                                        .rounded(theme::s(5.0))
                                        .bg(theme::bg_input())
                                        .border_1()
                                        .border_color(theme::border_strong())
                                        .hover(|s| s.bg(theme::bg_input_hover()))
                                        .flex()
                                        .items_center()
                                        .text_size(theme::st(11.0))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(theme::ink_primary())
                                        .whitespace_nowrap()
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.reload_from_remote(cx);
                                            }),
                                        )
                                        .child("Reload"),
                                ),
                        ),
                )
            })
            .when(
                !self.deleted
                    && !self.loading
                    && (self.external_conflict || self.pending_remote.is_some()),
                |el| {
                    el.child(
                        div()
                            .w_full()
                            .px(theme::s(12.0))
                            .py(theme::s(6.0))
                            .bg(theme::waiting_tint())
                            .border_b_1()
                            .border_color(theme::border_strong())
                            .overflow_hidden()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(theme::s(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(theme::s(140.0))
                                    .max_w_full()
                                    .flex()
                                    .items_center()
                                    .gap(theme::s(8.0))
                                    .child(
                                        div()
                                            .w(theme::s(7.0))
                                            .h(theme::s(7.0))
                                            .rounded(theme::s(4.0))
                                            .flex_shrink_0()
                                            .bg(theme::waiting()),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(theme::st(11.5))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(theme::ink_bright())
                                            .child("File changed remotely while you have unsaved edits"),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(theme::s(6.0))
                                    .child(
                                        div()
                                            .id("ed-conflict-reload")
                                            .flex_shrink_0()
                                            .h(theme::s(24.0))
                                            .px(theme::s(9.0))
                                            .rounded(theme::s(5.0))
                                            .bg(theme::btn_primary_bg())
                                            .hover(|s| s.bg(theme::btn_primary_hover()))
                                            .flex()
                                            .items_center()
                                            .text_size(theme::st(11.0))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(theme::btn_primary_fg())
                                            .whitespace_nowrap()
                                            .cursor_pointer()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.reload_from_remote(cx);
                                                }),
                                            )
                                            .child("Reload Remote"),
                                    )
                                    .child(
                                        div()
                                            .id("ed-conflict-overwrite")
                                            .flex_shrink_0()
                                            .h(theme::s(24.0))
                                            .px(theme::s(9.0))
                                            .rounded(theme::s(5.0))
                                            .bg(theme::danger_surface())
                                            .border_1()
                                            .border_color(theme::danger())
                                            .hover(|s| s.bg(theme::danger_tint()))
                                            .flex()
                                            .items_center()
                                            .text_size(theme::st(11.0))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(theme::danger_ink())
                                            .whitespace_nowrap()
                                            .cursor_pointer()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.save(true, cx);
                                                }),
                                            )
                                            .child("Overwrite"),
                                    ),
                            ),
                    )
                },
            )
            // Body: loading / inline GPU image viewer / binary / virtualized code lines
            .when(is_svg_file && self.show_image_source, |el| {
                el.child(
                    div()
                        .h(theme::s(26.0))
                        .px(theme::s(12.0))
                        .bg(theme::bg_rail())
                        .border_b_1()
                        .border_color(theme::border_subtle())
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(theme::s(8.0))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(theme::st(10.5))
                                .text_color(theme::ink_muted())
                                .child("SVG Source"),
                        )
                        .child(
                            div()
                                .id("img-toggle-svg-preview")
                                .flex_shrink_0()
                                .px(theme::s(7.0))
                                .py(theme::s(2.0))
                                .rounded(theme::s(5.0))
                                .bg(theme::bg_surface())
                                .border_1()
                                .border_color(theme::border_subtle())
                                .hover(|s| s.bg(theme::bg_elevated()))
                                .whitespace_nowrap()
                                .text_size(theme::st(10.5))
                                .text_color(theme::accent_link())
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.show_image_source = false;
                                        cx.notify();
                                    }),
                                )
                                .child("Preview SVG"),
                        ),
                )
            })
            .child(if showing_image {
                let fmt_label = file_extension(&self.path).to_ascii_uppercase();
                let size_label = format_preview_bytes(self.size);
                let zoom_pct = (self.image_zoom * 100.0).round() as u32;
                let zoom_val = self.image_zoom;
                div()
                    .flex_1()
                    .size_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    // Compact image viewer toolbar
                    .child(
                        div()
                            .h(theme::s(30.0))
                            .px(theme::s(12.0))
                            .bg(theme::bg_rail())
                            .border_b_1()
                            .border_color(theme::border_subtle())
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(theme::s(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .flex()
                                    .items_center()
                                    .gap(theme::s(8.0))
                                    .child(icons::icon(icons::FILE_MEDIA, 13.0, theme::accent_link()))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .font_family(theme::mono_font_family())
                                            .text_size(theme::st(11.0))
                                            .text_color(theme::ink_primary())
                                            .child(SharedString::from(format!(
                                                "{fmt_label} · {size_label}"
                                            ))),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap(theme::s(4.0))
                                    .when(is_svg_file, |bar| {
                                        bar.child(
                                            div()
                                                .id("img-toggle-svg-src")
                                                .flex_shrink_0()
                                                .px(theme::s(7.0))
                                                .py(theme::s(2.0))
                                                .rounded(theme::s(5.0))
                                                .bg(theme::bg_surface())
                                                .border_1()
                                                .border_color(theme::border_subtle())
                                                .hover(|s| s.bg(theme::bg_elevated()))
                                                .whitespace_nowrap()
                                                .text_size(theme::st(10.5))
                                                .text_color(theme::ink_primary())
                                                .cursor_pointer()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.show_image_source = true;
                                                        cx.notify();
                                                    }),
                                                )
                                                .child("Code"),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id("img-copy-btn")
                                            .flex_shrink_0()
                                            .px(theme::s(8.0))
                                            .py(theme::s(2.0))
                                            .rounded(theme::s(5.0))
                                            .bg(theme::bg_surface())
                                            .border_1()
                                            .border_color(theme::border_subtle())
                                            .hover(|s| s.bg(theme::bg_elevated()))
                                            .active(|s| s.opacity(0.75))
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .gap(theme::s(4.0))
                                            .tooltip(tooltip::tip("Copy Image to Clipboard", Some("Ctrl+C")))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.copy_image(cx);
                                                }),
                                            )
                                            .child(icons::icon(
                                                icons::COPY,
                                                11.0,
                                                theme::ink_primary(),
                                            ))
                                            .child(
                                                div()
                                                    .whitespace_nowrap()
                                                    .text_size(theme::st(10.5))
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(theme::ink_primary())
                                                    .child("Copy"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("img-zoom-out")
                                            .flex_shrink_0()
                                            .px(theme::s(6.0))
                                            .py(theme::s(2.0))
                                            .rounded(theme::s(5.0))
                                            .hover(|s| s.bg(theme::bg_elevated()))
                                            .whitespace_nowrap()
                                            .font_family(theme::mono_font_family())
                                            .text_size(theme::st(11.0))
                                            .text_color(theme::ink_secondary())
                                            .cursor_pointer()
                                            .tooltip(tooltip::tip("Zoom Out", None))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.image_zoom = (this.image_zoom - 0.25).clamp(0.25, 2.0);
                                                    if this.image_zoom <= 1.0 {
                                                        this.image_pan = (0.0, 0.0);
                                                        this.image_pan_drag = None;
                                                    }
                                                    cx.notify();
                                                }),
                                            )
                                            .child("−"),
                                    )
                                    .child(
                                        div()
                                            .id("img-zoom-fit")
                                            .flex_shrink_0()
                                            .px(theme::s(7.0))
                                            .py(theme::s(2.0))
                                            .rounded(theme::s(5.0))
                                            .bg(theme::bg_surface())
                                            .border_1()
                                            .border_color(theme::border_subtle())
                                            .hover(|s| s.bg(theme::bg_elevated()))
                                            .whitespace_nowrap()
                                            .font_family(theme::mono_font_family())
                                            .text_size(theme::st(10.5))
                                            .text_color(theme::ink_primary())
                                            .cursor_pointer()
                                            .tooltip(tooltip::tip("Reset Zoom & Pan", None))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.image_zoom = 1.0;
                                                    this.image_pan = (0.0, 0.0);
                                                    this.image_pan_drag = None;
                                                    cx.notify();
                                                }),
                                            )
                                            .child(SharedString::from(if zoom_pct == 100 {
                                                "Fit".to_string()
                                            } else {
                                                format!("{zoom_pct}%")
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id("img-zoom-in")
                                            .flex_shrink_0()
                                            .px(theme::s(6.0))
                                            .py(theme::s(2.0))
                                            .rounded(theme::s(5.0))
                                            .hover(|s| s.bg(theme::bg_elevated()))
                                            .whitespace_nowrap()
                                            .font_family(theme::mono_font_family())
                                            .text_size(theme::st(11.0))
                                            .text_color(theme::ink_secondary())
                                            .cursor_pointer()
                                            .tooltip(tooltip::tip("Zoom In", None))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.image_zoom = (this.image_zoom + 0.25).clamp(0.25, 2.0);
                                                    cx.notify();
                                                }),
                                            )
                                            .child("+"),
                                    ),
                            ),
                    )
                    // GPU image canvas (supports drag panning when zoomed > 100%)
                    .child({
                        let (pan_x, pan_y) = if zoom_val > 1.0 {
                            self.image_pan
                        } else {
                            (0.0, 0.0)
                        };
                        let dragging_pan = self.image_pan_drag.is_some();
                        div()
                            .id(SharedString::from(format!("img-canvas-{}", self.path)))
                            .flex_1()
                            .size_full()
                            .p(theme::s(16.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .overflow_hidden()
                            .when(zoom_val > 1.0, |el| {
                                el.cursor(if dragging_pan {
                                    CursorStyle::ClosedHand
                                } else {
                                    CursorStyle::OpenHand
                                })
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, ev: &gpui::MouseDownEvent, window, cx| {
                                    this.focus_handle.focus(window);
                                    if this.image_zoom > 1.0 {
                                        cx.stop_propagation();
                                        this.image_pan_drag = Some((
                                            f32::from(ev.position.x),
                                            f32::from(ev.position.y),
                                            this.image_pan.0,
                                            this.image_pan.1,
                                        ));
                                        cx.notify();
                                    }
                                }),
                            )
                            .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, _, cx| {
                                if let Some((sx, sy, bx, by)) = this.image_pan_drag {
                                    if ev.dragging() && this.image_zoom > 1.0 {
                                        let dx = f32::from(ev.position.x) - sx;
                                        let dy = f32::from(ev.position.y) - sy;
                                        let limit = 1600.0 * (this.image_zoom - 1.0).max(0.25);
                                        this.image_pan = (
                                            (bx + dx).clamp(-limit, limit),
                                            (by + dy).clamp(-limit, limit),
                                        );
                                        cx.notify();
                                    } else {
                                        this.image_pan_drag = None;
                                        cx.notify();
                                    }
                                }
                            }))
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    if this.image_pan_drag.take().is_some() {
                                        cx.notify();
                                    }
                                }),
                            )
                            .on_mouse_up_out(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    if this.image_pan_drag.take().is_some() {
                                        cx.notify();
                                    }
                                }),
                            )
                            .child(if let Some(ref image_arc) = self.image_preview {
                                div()
                                    .relative()
                                    .left(px(pan_x))
                                    .top(px(pan_y))
                                    .w(relative(zoom_val.min(1.0)))
                                    .h(relative(zoom_val.min(1.0)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        img(image_arc.clone())
                                            .object_fit(ObjectFit::Contain)
                                            .w(relative(zoom_val.max(1.0)))
                                            .h(relative(zoom_val.max(1.0)))
                                            .rounded(theme::s(6.0)),
                                    )
                                    .into_any_element()
                            } else if let Some(ref err) = self.image_error {
                                div()
                                    .text_size(theme::st(12.0))
                                    .text_color(theme::danger())
                                    .child(SharedString::from(format!("Preview error: {err}")))
                                    .into_any_element()
                            } else {
                                div()
                                    .text_size(theme::st(12.0))
                                    .text_color(theme::ink_muted())
                                    .child("Loading image preview...")
                                    .into_any_element()
                            })
                    })
                    .into_any_element()
            } else if self.loading {
                const SKELETON_ROWS: &[(f32, f32)] = &[
                    (0.0, 0.32),
                    (16.0, 0.58),
                    (16.0, 0.44),
                    (32.0, 0.72),
                    (32.0, 0.36),
                    (16.0, 0.62),
                    (0.0, 0.24),
                ];
                let mut skel = div()
                    .flex_1()
                    .size_full()
                    .py(theme::s(12.0))
                    .px(theme::s(8.0))
                    .flex()
                    .flex_col()
                    .gap(theme::s(10.0));
                for (indent, width_frac) in SKELETON_ROWS {
                    skel = skel.child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(theme::s(12.0))
                            .child(
                                div()
                                    .w(px(32.0))
                                    .h(theme::s(10.0))
                                    .rounded(theme::s(3.0))
                                    .bg(theme::bg_elevated())
                                    .opacity(0.5),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .pl(theme::s(*indent))
                                    .child(
                                        div()
                                            .w(relative(*width_frac))
                                            .max_w(theme::s(480.0))
                                            .h(theme::s(11.0))
                                            .rounded(theme::s(4.0))
                                            .bg(theme::bg_elevated()),
                                    ),
                            ),
                    );
                }
                ui::maybe_animate(
                    skel,
                    SharedString::from(format!("ed-loading-skel-{}", self.path)),
                    Animation::new(Duration::from_millis(3600))
                        .with_easing(crate::motion::finite_pulse(3.0, 0.45, 0.95, 0.72)),
                    |el, v| el.opacity(v),
                )
            } else if self.binary && self.image_preview.is_none() {
                let fname = self.file_name();
                let size_lbl = format_preview_bytes(self.size);
                div()
                    .flex_1()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(theme::s(10.0))
                    .child(icons::icon(icons::FILE, 24.0, theme::ink_muted()))
                    .child(
                        div()
                            .text_size(theme::st(13.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(theme::ink_bright())
                            .child(SharedString::from(format!("{fname} · {size_lbl}"))),
                    )
                    .child(
                        div()
                            .text_size(theme::st(11.5))
                            .text_color(theme::ink_secondary())
                            .child("Binary file cannot be edited inline"),
                    )
                    .child(
                        div()
                            .id("ed-binary-open-pc")
                            .mt(theme::s(4.0))
                            .px(theme::s(14.0))
                            .py(theme::s(7.0))
                            .rounded(theme::s(6.0))
                            .bg(theme::btn_primary_bg())
                            .hover(|s| s.bg(theme::btn_primary_hover()))
                            .flex()
                            .items_center()
                            .gap(theme::s(6.0))
                            .text_size(theme::st(12.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(theme::btn_primary_fg())
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.trigger_open_on_pc(window, cx);
                                }),
                            )
                            .child(icons::icon(icons::OPEN_EXTERNAL, 13.0, theme::btn_primary_fg()))
                            .child("Open on PC"),
                    )
                    .into_any_element()
            } else {
                let entity = cx.entity().clone();
                let list_el = uniform_list(
                    SharedString::from(format!("ed-lines-{}", self.path)),
                    line_count,
                    cx.processor(move |this, range: std::ops::Range<usize>, window, _cx| {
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
                            let is_agent_hot = this.agent_hot_lines.contains(&idx);
                            let is_agent_cur = agent_line == Some(idx);
                            let is_match = search_q
                                .as_deref()
                                .map(|q| line_text.to_lowercase().contains(q))
                                .unwrap_or(false);
                            let mut agent_tint: gpui::Hsla = theme::accent().into();
                            agent_tint.a = if is_agent_cur { 0.16 } else { 0.09 };
                            let row_bg: Option<gpui::Hsla> = if is_agent_hot || is_agent_cur {
                                Some(agent_tint)
                            } else {
                                match diff {
                                    LineDiff::Added => Some(theme::diff_added_bg().into()),
                                    LineDiff::Modified => Some(theme::diff_modified_bg().into()),
                                    _ if is_match => Some(theme::selection_match_tint().into()),
                                    _ if is_cur && focused => Some(theme::bg_active_line().into()),
                                    _ => None,
                                }
                            };
                            let gutter_bar = if is_agent_cur || is_agent_hot {
                                Some(theme::accent())
                            } else {
                                match diff {
                                    LineDiff::Added => Some(theme::diff_added_bar()),
                                    LineDiff::Modified => Some(theme::diff_modified_bar()),
                                    LineDiff::DeletedAbove => Some(theme::diff_deleted_bar()),
                                    LineDiff::Unchanged => None,
                                }
                            };

                            let display_line = line_text.replace('\t', ts);
                            let runs = build_line_runs(&display_line, &ext, &base_font);
                            let in_sel = sel_range
                                .map(|((sl, _), (el, _))| idx >= sl && idx <= el)
                                .unwrap_or(false);
                            let shaped_opt = if !display_line.is_empty()
                                && ((is_cur && focused) || is_agent_cur || in_sel)
                            {
                                Some(window.text_system().shape_line(
                                    SharedString::from(display_line.clone()),
                                    font_sz,
                                    &runs,
                                    None,
                                ))
                            } else {
                                None
                            };
                            let ent = entity.clone();
                            let ent_move = entity.clone();

                            // Compute exact pixel selection span from shaped glyph positions.
                            let sel_span_px: Option<(f32, f32)> = sel_range.and_then(|((sl, sc), (el, ec))| {
                                if idx < sl || idx > el {
                                    return None;
                                }
                                let line_chars = line_text.chars().count();
                                let c0 = if idx == sl { sc.min(line_chars) } else { 0 };
                                let c1 = if idx == el { ec.min(line_chars) } else { line_chars };
                                let b0 = char_col_to_display_byte(line_text, c0, tw);
                                let b1 = char_col_to_display_byte(line_text, c1, tw);
                                let x0 = shaped_opt
                                    .as_ref()
                                    .map(|s| f32::from(s.x_for_index(b0)))
                                    .unwrap_or(0.0);
                                let mut x1 = shaped_opt
                                    .as_ref()
                                    .map(|s| f32::from(s.x_for_index(b1)))
                                    .unwrap_or(0.0);
                                if idx < el {
                                    x1 = x1.max(x0) + cw;
                                }
                                let left = x0 - scroll_x;
                                let width = (x1 - x0).max(if idx < el { cw } else { 0.0 });
                                (width > 0.5).then_some((left, width))
                            });

                            let caret_x_px: Option<f32> = if is_cur && focused {
                                let b_cur = char_col_to_display_byte(line_text, cur_col, tw);
                                Some(
                                    shaped_opt
                                        .as_ref()
                                        .map(|s| f32::from(s.x_for_index(b_cur)))
                                        .unwrap_or(0.0),
                                )
                            } else {
                                None
                            };

                            let agent_x_px: Option<f32> = if is_agent_cur {
                                let acol = agent_col
                                    .unwrap_or(0)
                                    .min(line_text.chars().count());
                                let b_agent = char_col_to_display_byte(line_text, acol, tw);
                                Some(
                                    shaped_opt
                                        .as_ref()
                                        .map(|s| f32::from(s.x_for_index(b_agent)))
                                        .unwrap_or(0.0),
                                )
                            } else {
                                None
                            };

                            let mut line_content = div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left(px(-scroll_x))
                                .flex()
                                .items_center()
                                .whitespace_nowrap()
                                .text_size(font_sz)
                                .line_height(line_h);

                            let row_text_layout: Option<TextLayout> = if !display_line.is_empty() {
                                let styled = StyledText::new(SharedString::from(display_line))
                                    .with_runs(runs);
                                let tl = styled.layout().clone();
                                line_content = line_content.child(styled);
                                Some(tl)
                            } else {
                                None
                            };
                            let tl_down = row_text_layout.clone();
                            let tl_move = row_text_layout;

                            let mut row = div()
                                .id(SharedString::from(format!("ed-row-{idx}")))
                                .w_full()
                                .h(line_h)
                                .flex()
                                .items_center()
                                .cursor_text()
                                .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                                    cx.stop_propagation();
                                    ent.update(cx, |ed, cx| {
                                        ed.search_focused = false;
                                        let col = ed.x_to_char_col_with_layout(
                                            idx,
                                            ev.position.x,
                                            tl_down.as_ref(),
                                            window,
                                        );
                                        if ev.modifiers.shift {
                                            if ed.sel_anchor.is_none() {
                                                ed.sel_anchor = Some((ed.cursor_line, ed.cursor_col));
                                            }
                                            ed.cursor_line = idx;
                                            ed.cursor_col = col;
                                            ed.selecting = false;
                                        } else if ev.click_count == 2 {
                                            let line = ed.lines.get(idx).cloned().unwrap_or_default();
                                            let chars: Vec<char> = line.chars().collect();
                                            let c = col.min(chars.len());
                                            let mut s = c;
                                            let mut e = c;
                                            let is_word = |ch: char| ch.is_alphanumeric() || ch == '_';
                                            while s > 0 && is_word(chars[s - 1]) {
                                                s -= 1;
                                            }
                                            while e < chars.len() && is_word(chars[e]) {
                                                e += 1;
                                            }
                                            ed.sel_anchor = Some((idx, s));
                                            ed.cursor_line = idx;
                                            ed.cursor_col = e;
                                            ed.desired_col = None;
                                            ed.selecting = false;
                                        } else if ev.click_count >= 3 {
                                            let len = ed.lines.get(idx).map(|l| l.chars().count()).unwrap_or(0);
                                            ed.sel_anchor = Some((idx, 0));
                                            ed.cursor_line = idx;
                                            ed.cursor_col = len;
                                            ed.desired_col = None;
                                            ed.selecting = false;
                                        } else {
                                            ed.sel_anchor = Some((idx, col));
                                            ed.cursor_line = idx;
                                            ed.cursor_col = col;
                                            ed.desired_col = None;
                                            ed.selecting = true;
                                        }
                                        ed.focus_handle.focus(window);
                                        cx.notify();
                                    });
                                })
                                .on_mouse_move(move |ev, window, cx| {
                                    if !ev.dragging() {
                                        return;
                                    }
                                    ent_move.update(cx, |ed, cx| {
                                        if ed.selecting {
                                            let col = ed.x_to_char_col_with_layout(
                                                idx,
                                                ev.position.x,
                                                tl_move.as_ref(),
                                                window,
                                            );
                                            if ed.cursor_line != idx || ed.cursor_col != col {
                                                ed.cursor_line = idx;
                                                ed.cursor_col = col;
                                                cx.notify();
                                            }
                                        }
                                    });
                                });

                            if let Some(bg) = row_bg {
                                row = row.bg(bg);
                            }

                            let mut code_box = div()
                                .relative()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .overflow_hidden();
                            if let Some((sel_left, sel_w)) = sel_span_px {
                                code_box = code_box.child(
                                    div()
                                        .absolute()
                                        .top_0()
                                        .bottom_0()
                                        .left(px(sel_left))
                                        .w(px(sel_w))
                                        .bg(theme::selection_tint()),
                                );
                            }
                            code_box = code_box.child(line_content);
                            if let Some(ax) = agent_x_px {
                                let raw_left = ax - scroll_x;
                                let badge_font = px((f32::from(font_sz) * 0.72).clamp(8.5, 11.5));
                                code_box = code_box
                                    .child(
                                        div()
                                            .absolute()
                                            .top(px(1.0))
                                            .bottom(px(1.0))
                                            .left(px(raw_left))
                                            .w(px(2.0))
                                            .bg(theme::accent()),
                                    )
                                    .child(
                                        div()
                                            .absolute()
                                            .top(px(1.0))
                                            .bottom(px(1.0))
                                            .right(theme::s(8.0))
                                            .flex()
                                            .items_center()
                                            .child(
                                                div()
                                                    .px(theme::s(5.0))
                                                    .py(px(1.0))
                                                    .rounded(theme::s(3.0))
                                                    .bg(theme::accent())
                                                    .opacity(0.92)
                                                    .whitespace_nowrap()
                                                    .text_size(badge_font)
                                                    .line_height(relative(1.0))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(theme::accent_fg())
                                                    .child("AGENT"),
                                            ),
                                    );
                            }
                            if let Some(cx_px) = caret_x_px {
                                code_box = code_box.child(
                                    div()
                                        .absolute()
                                        .top(px(1.0))
                                        .bottom(px(1.0))
                                        .left(px(cx_px - scroll_x))
                                        .w(px(1.5))
                                        .bg(theme::accent_link()),
                                );
                            }

                            row = row
                                // 4px VS Code Diff Gutter Bar
                                .child(
                                    div()
                                        .w(px(DIFF_BAR_WIDTH_PX))
                                        .h_full()
                                        .flex_shrink_0()
                                        .when(diff == LineDiff::DeletedAbove && !is_agent_hot, |g| {
                                            g.child(
                                                div()
                                                    .w(px(DIFF_BAR_WIDTH_PX))
                                                    .h(px(3.0))
                                                    .bg(theme::diff_deleted_bar()),
                                            )
                                        })
                                        .when(
                                            (diff != LineDiff::DeletedAbove || is_agent_hot)
                                                && gutter_bar.is_some(),
                                            |g| g.bg(gutter_bar.unwrap()),
                                        ),
                                )
                                // Dynamic line number column
                                .child(
                                    div()
                                        .w(px(gutter_w))
                                        .pr(px(10.0))
                                        .flex_shrink_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .flex()
                                        .justify_end()
                                        .font_family(theme::mono_font_family())
                                        .text_size(px((f32::from(font_sz) - 0.5).max(5.5)))
                                        .line_height(line_h)
                                        .text_color(if is_agent_cur {
                                            theme::accent_link()
                                        } else if is_cur {
                                            theme::ink_primary()
                                        } else {
                                            theme::ink_muted()
                                        })
                                        .child(SharedString::from((idx + 1).to_string())),
                                )
                                .child(code_box);

                            rows.push(row);
                        }
                        rows
                    }),
                )
                .track_scroll(self.scroll_handle.clone())
                .on_scroll_wheel(cx.listener(Self::on_scroll_wheel))
                .flex_1()
                .h_full()
                .py(px(6.0));

                div()
                    .flex_1()
                    .min_h_0()
                    .size_full()
                    .flex()
                    .overflow_hidden()
                    .child(list_el)
                    .when(show_vscroll, |row| {
                        row.child(
                            div()
                                .id(SharedString::from(format!("ed-vscroll-{}", self.path)))
                                .w(theme::s(12.0))
                                .h_full()
                                .flex_shrink_0()
                                .px(px(2.0))
                                .py(px(2.0))
                                .bg(theme::bg_canvas())
                                .border_l_1()
                                .border_color(theme::border_subtle())
                                .cursor(CursorStyle::PointingHand)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                                        cx.stop_propagation();
                                        let b = this.scroll_handle.0.borrow().base_handle.bounds();
                                        let track_h = f32::from(b.size.height).max(1.0);
                                        let rel = ((f32::from(ev.position.y) - f32::from(b.origin.y)) / track_h)
                                            .clamp(0.0, 1.0);
                                        let max_y = this.max_scroll_y();
                                        let base = &this.scroll_handle.0.borrow().base_handle;
                                        let off = base.offset();
                                        base.set_offset(gpui::point(off.x, px(-(rel * max_y))));
                                        cx.notify();
                                    }),
                                )
                                .on_drag(DragEditorScrollY, |_, _, _, cx| cx.new(|_| EmptyDrag))
                                .on_drag_move::<DragEditorScrollY>(cx.listener(
                                    |this, ev: &DragMoveEvent<DragEditorScrollY>, _, cx| {
                                        let track_h = f32::from(ev.bounds.size.height).max(1.0);
                                        let rel = (f32::from(ev.event.position.y - ev.bounds.origin.y) / track_h)
                                            .clamp(0.0, 1.0);
                                        let max_y = this.max_scroll_y();
                                        let base = &this.scroll_handle.0.borrow().base_handle;
                                        let off = base.offset();
                                        base.set_offset(gpui::point(off.x, px(-(rel * max_y))));
                                        cx.notify();
                                    },
                                ))
                                .child(
                                    div()
                                        .relative()
                                        .size_full()
                                        .child(
                                            div()
                                                .absolute()
                                                .left_0()
                                                .right_0()
                                                .top(gpui::relative(vthumb_top_frac))
                                                .h(gpui::relative(vthumb_frac))
                                                .rounded(px(4.0))
                                                .bg(theme::border_widget())
                                                .hover(|s| s.bg(theme::accent())),
                                        ),
                                ),
                        )
                    })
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
                                .w(px(gutter_total_w))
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
                                        let gutter_total = this.code_origin_offset_x();
                                        let track_x = f32::from(b.origin.x) + gutter_total;
                                        let track_w = (f32::from(b.size.width) - gutter_total).max(1.0);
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
        assert_eq!(expanded_line_len("\tabc", 4), 7);
        assert_eq!(expanded_visual_col("\tabc", 2, 4), 5);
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

    #[test]
    fn visual_col_and_first_diff_col_helpers() {
        assert_eq!(visual_col_to_char_col("\tabc", 5, 4), 2);
        assert_eq!(first_diff_col("let x = 1;", "let x = 25;"), 8);
        assert_eq!(first_diff_col("same", "same"), 4);
    }

    #[test]
    fn detects_in_app_image_preview_formats() {
        assert_eq!(image_format_for_path("/tmp/clip.png"), Some(ImageFormat::Png));
        assert_eq!(image_format_for_path("shot.JPEG"), Some(ImageFormat::Jpeg));
        assert_eq!(image_format_for_path("anim.webp"), Some(ImageFormat::Webp));
        assert_eq!(image_format_for_path("logo.svg"), Some(ImageFormat::Svg));
        assert_eq!(image_format_for_path("docs/plan.md"), None);
        assert_eq!(image_format_for_path("report.pdf"), None);
    }

    #[test]
    fn word_boundaries_and_smart_home_handle_latin_and_cyrillic() {
        let s = "    привет, world_42!";
        assert_eq!(first_non_ws_col(s), 4);
        assert_eq!(word_boundary_right(s, 0), 4);
        assert_eq!(word_boundary_right(s, 4), 10);
        assert_eq!(word_boundary_right(s, 10), 12);
        assert_eq!(word_boundary_right(s, 12), 20);
        assert_eq!(word_boundary_left(s, 21), 20);
        assert_eq!(word_boundary_left(s, 20), 12);
        assert_eq!(word_boundary_left(s, 12), 10);
        assert_eq!(word_boundary_left(s, 10), 4);
    }

    #[test]
    fn display_byte_and_char_col_roundtrip_cyrillic_and_tabs() {
        let s = "\tища. Модель сама видит 8-12 ег";
        let chars: Vec<char> = s.chars().collect();
        for col in 0..=chars.len() {
            let b = char_col_to_display_byte(s, col, 4);
            assert_eq!(display_byte_to_char_col(s, b, 4), col);
        }
        // Mid-tab byte snaps to nearest boundary.
        assert_eq!(display_byte_to_char_col(s, 1, 4), 0);
        assert_eq!(display_byte_to_char_col(s, 2, 4), 1);
        // Past end of display string clamps to line end.
        assert_eq!(display_byte_to_char_col(s, 9999, 4), chars.len());
    }

    #[test]
    fn undo_stack_respects_entry_cap_byte_budget_and_min_floor() {
        let mut stack = Vec::new();
        for i in 0..80 {
            stack.push(EditSnapshot {
                lines: vec![format!("line-{i}: {}", "x".repeat(500))],
                cursor_line: 0,
                cursor_col: 0,
                sel_anchor: None,
            });
        }
        trim_undo_stack(&mut stack, 64, 4 * 1024 * 1024);
        assert_eq!(stack.len(), 64);

        // Tight byte budget evicts down to MIN_UNDO_ENTRIES but never below it.
        trim_undo_stack(&mut stack, 64, 1_024);
        assert_eq!(stack.len(), MIN_UNDO_ENTRIES);
        assert!(stack.last().unwrap().lines[0].starts_with("line-79:"));
    }

    #[test]
    fn truncated_buffer_blocks_edits_and_save_while_normal_save_tracks_mod_time() {
        // Truncated files block both save() and text insertion with the exact read-only message.
        assert_eq!(
            resolve_save_expected_mod(false, 1_700_000_000, true),
            Err(TRUNCATED_READONLY_TOAST)
        );
        assert_eq!(
            resolve_save_expected_mod(true, 1_700_000_000, true),
            Err(TRUNCATED_READONLY_TOAST)
        );

        let mut lines = vec!["hello".to_string()];
        let (mut cl, mut cc) = (0, 5);
        assert_eq!(
            insert_text_into_lines(&mut lines, &mut cl, &mut cc, true, " world"),
            Err(TRUNCATED_READONLY_TOAST)
        );
        assert_eq!(lines, vec!["hello"]);
        assert_eq!((cl, cc), (0, 5));

        // Non-truncated saves preserve expected mod_time unless force=true.
        assert_eq!(resolve_save_expected_mod(false, 42_000, false), Ok(42_000));
        assert_eq!(resolve_save_expected_mod(true, 42_000, false), Ok(0));

        // Non-truncated edits mutate lines cleanly.
        assert_eq!(
            insert_text_into_lines(&mut lines, &mut cl, &mut cc, false, " world"),
            Ok(())
        );
        assert_eq!(lines, vec!["hello world"]);
        assert_eq!((cl, cc), (0, 11));
    }

    #[test]
    fn editor_shortcuts_bubble_without_hijacking_delete_line() {
        // Ctrl+Shift+K must stay in EditorPane to delete lines.
        assert!(!should_bubble_editor_shortcut("k", Some("K"), true, false, true, false));
        // Plain Ctrl+K bubbles.
        assert!(should_bubble_editor_shortcut("k", Some("k"), true, false, false, false));
        // Workbench Ctrl+Shift+* shortcuts bubble cleanly.
        for (k, ch) in [
            ("p", "P"),
            ("o", "O"),
            ("b", "B"),
            ("d", "D"),
            ("w", "W"),
            ("n", "N"),
            ("m", "M"),
        ] {
            assert!(
                should_bubble_editor_shortcut(k, Some(ch), true, false, true, false),
                "expected Ctrl+Shift+{ch} to bubble"
            );
        }
        assert!(should_bubble_editor_shortcut("\\", Some("\\"), true, false, false, false));
        assert!(should_bubble_editor_shortcut(",", Some(","), true, false, false, false));
        assert!(should_bubble_editor_shortcut("_", Some("_"), true, false, true, false));
        assert!(should_bubble_editor_shortcut(")", Some(")"), true, false, true, false));
        assert!(should_bubble_editor_shortcut("+", Some("+"), true, false, true, false));
        assert!(should_bubble_editor_shortcut("f1", None, false, false, false, false));
        assert!(should_bubble_editor_shortcut("f11", None, false, false, false, false));
        // Normal editor actions do NOT bubble.
        assert!(!should_bubble_editor_shortcut("s", Some("s"), true, false, false, false));
        assert!(!should_bubble_editor_shortcut("f", Some("f"), true, false, false, false));
    }

    #[test]
    fn dynamic_gutter_width_scales_with_digits_and_font_size() {
        // Small files keep the 44px baseline at normal font size.
        assert_eq!(compute_gutter_width(120, 7.8, 44.0), 44.0);
        // 5-digit files expand beyond 44px so digits never collide with the diff bar or code.
        assert_eq!(compute_gutter_width(10_000, 7.8, 44.0), 55.0);
        // Large fonts (e.g. 24pt, ~14.4px char width) expand cleanly even for 3-digit files.
        assert_eq!(compute_gutter_width(100, 14.4, 44.0), 60.0);
        assert_eq!(compute_gutter_width(10_000, 14.4, 44.0), 88.0);
    }
}
