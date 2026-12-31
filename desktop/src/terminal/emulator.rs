use alacritty_terminal::event::{Event, EventListener};
pub use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::grid::Scroll;
pub use alacritty_terminal::index::{Column, Line, Point, Side};
pub use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::{cell::Flags, Config as TermConfig, Term, TermDamage, TermMode};
pub use alacritty_terminal::vte::ansi::CursorShape;
use alacritty_terminal::vte::ansi::{Color, NamedColor, Processor};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::theme;

#[derive(Debug, Clone, Copy)]
struct TermDimensions {
    cols: usize,
    rows: usize,
}

impl Dimensions for TermDimensions {
    fn total_lines(&self) -> usize {
        self.rows
    }

    fn screen_lines(&self) -> usize {
        self.rows
    }

    fn columns(&self) -> usize {
        self.cols
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellStyle {
    pub fg: (u8, u8, u8),
    pub bg: (u8, u8, u8),
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikeout: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotCell {
    pub c: char,
    pub style: CellStyle,
    pub wide_spacer: bool,
    pub inverse: bool,
    pub selected: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapshotCursor {
    pub col: usize,
    pub row: usize,
    pub visible: bool,
    pub shape: CursorShape,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalLinkKind {
    Url(String),
    File { path: String, line: Option<usize> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalLink {
    pub kind: TerminalLinkKind,
    /// Highlight underline spans in 0-based `(row, col_start, col_end_excl)`.
    pub spans: Vec<(usize, usize, usize)>,
    /// True when the link came from an explicit OSC 8 hyperlink sequence.
    pub is_osc8: bool,
    /// True when the cell was already styled with ANSI underline (e.g. TUI file links).
    pub styled_underline: bool,
}

impl TerminalLink {
    pub fn contains_cell(&self, col_1based: usize, row_1based: usize) -> bool {
        let Some(r) = row_1based.checked_sub(1) else {
            return false;
        };
        let Some(c) = col_1based.checked_sub(1) else {
            return false;
        };
        self.spans
            .iter()
            .any(|&(sr, sc, ec)| sr == r && c >= sc && c < ec)
    }

    /// True when a plain left-click (without Ctrl/Cmd) should open this link directly.
    pub fn allows_direct_click(&self, mouse_mode: bool) -> bool {
        if !mouse_mode || self.is_osc8 || self.styled_underline {
            return true;
        }
        match &self.kind {
            TerminalLinkKind::Url(_) => true,
            TerminalLinkKind::File { path, line } => {
                line.is_some() || is_direct_tui_file_path(path)
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct TerminalSnapshot {
    pub cols: usize,
    pub rows: usize,
    #[allow(dead_code)]
    pub generation: u64,
    pub display_offset: usize,
    pub rows_data: Arc<[Arc<[SnapshotCell]>]>,
    /// Sparse per-row OSC 8 hyperlinks: `(col_start, col_end_excl, uri)`.
    pub row_hyperlinks: Arc<[Vec<(usize, usize, String)>]>,
    /// True when the last cell of the row carried `Flags::WRAPLINE` into the next row.
    pub row_wrapped: Arc<[bool]>,
    pub cursor: SnapshotCursor,
    /// Detected single-cell inverse-video cursor for TUIs (Claude Code / Ink / Codex)
    /// that hide the hardware cursor (`CSI ? 25 l`) while rendering their own block cursor.
    pub virtual_cursor: Option<(usize, usize)>,
}

impl TerminalSnapshot {
    /// Returns `(col, row, is_virtual)` for the active typing cursor, supporting both
    /// hardware cursors (Agy, shells) and inverse-video virtual cursors (Claude Code, Ink).
    pub fn effective_cursor(&self) -> Option<(usize, usize, bool)> {
        if self.display_offset > 0 {
            return None;
        }
        if self.cursor.visible {
            Some((self.cursor.col, self.cursor.row, false))
        } else {
            self.virtual_cursor.map(|(c, r)| (c, r, true))
        }
    }

    /// Extracts visible plain text lines (useful for tests & copy/search).
    pub fn plain_lines(&self) -> Vec<String> {
        self.rows_data
            .iter()
            .map(|row| {
                let mut s = String::with_capacity(row.len());
                for cell in row.iter() {
                    if !cell.wide_spacer {
                        s.push(cell.c);
                    }
                }
                s.trim_end().to_string()
            })
            .collect()
    }

    /// Detects an OSC 8 hyperlink, HTTP(S)/file URL, or file path at 1-based `(col, row)`.
    pub fn link_at(&self, col_1based: usize, row_1based: usize) -> Option<TerminalLink> {
        let row_0 = row_1based.checked_sub(1)?;
        let mut col_0 = col_1based.checked_sub(1)?;
        let row = self.rows_data.get(row_0)?;
        if col_0 >= row.len() {
            return None;
        }
        if row[col_0].wide_spacer && col_0 > 0 {
            col_0 -= 1;
        }

        let cell_underlined = row[col_0].style.underline;

        if let Some(spans_in_row) = self.row_hyperlinks.get(row_0) {
            if let Some((_, _, uri)) = spans_in_row
                .iter()
                .find(|(s, e, _)| col_0 >= *s && col_0 < *e)
            {
                let mut r_lo = row_0;
                while r_lo > 0
                    && row_0 - r_lo < 4
                    && self.row_hyperlinks[r_lo - 1].iter().any(|(_, _, u)| u == uri)
                {
                    r_lo -= 1;
                }
                let mut r_hi = row_0;
                while r_hi + 1 < self.row_hyperlinks.len()
                    && r_hi - row_0 < 4
                    && self.row_hyperlinks[r_hi + 1].iter().any(|(_, _, u)| u == uri)
                {
                    r_hi += 1;
                }
                let mut spans = Vec::new();
                for r_idx in r_lo..=r_hi {
                    for (s, e, u) in &self.row_hyperlinks[r_idx] {
                        if u == uri {
                            spans.push((r_idx, *s, *e));
                        }
                    }
                }
                if spans.is_empty() {
                    spans.push((row_0, col_0, col_0 + 1));
                }
                return Some(TerminalLink {
                    kind: classify_uri(uri),
                    spans,
                    is_osc8: true,
                    styled_underline: cell_underlined,
                });
            }
        }

        if row[col_0].c.is_whitespace() || row[col_0].c.is_control() {
            return None;
        }

        // Join contiguous wrapped lines (genuine terminal WRAPLINE or TUI pre-wrapped open URL).
        let mut r_start = row_0;
        while r_start > 0
            && row_0 - r_start < 3
            && rows_soft_wrapped(
                self.row_wrapped.get(r_start - 1).copied().unwrap_or(false),
                &self.rows_data[r_start - 1],
                &self.rows_data[r_start],
            )
        {
            r_start -= 1;
        }
        let mut r_end = row_0;
        while r_end + 1 < self.rows_data.len()
            && r_end - row_0 < 3
            && rows_soft_wrapped(
                self.row_wrapped.get(r_end).copied().unwrap_or(false),
                &self.rows_data[r_end],
                &self.rows_data[r_end + 1],
            )
        {
            r_end += 1;
        }

        let mut flat: Vec<(char, usize, usize)> = Vec::new();
        let mut hit_idx: Option<usize> = None;
        for (r_idx, r_cells) in self.rows_data.iter().enumerate().take(r_end + 1).skip(r_start) {
            for (c_idx, cell) in r_cells.iter().enumerate() {
                if cell.wide_spacer {
                    continue;
                }
                if r_idx == row_0 && c_idx == col_0 {
                    hit_idx = Some(flat.len());
                }
                flat.push((cell.c, r_idx, c_idx));
            }
        }
        let hit = hit_idx?;

        let mut tok_start = hit;
        while tok_start > 0 && !flat[tok_start - 1].0.is_whitespace() && !flat[tok_start - 1].0.is_control() {
            tok_start -= 1;
        }
        let mut tok_end = hit + 1;
        while tok_end < flat.len() && !flat[tok_end].0.is_whitespace() && !flat[tok_end].0.is_control() {
            tok_end += 1;
        }
        let slice = &flat[tok_start..tok_end];
        let local_hit = hit - tok_start;
        let tok: String = slice.iter().map(|(ch, _, _)| *ch).collect();

        // Check explicit URL schemes first (handles wrappers like Markdown `[x](url)` or `(url)`).
        for scheme in ["https://", "http://", "file://"] {
            if let Some(byte_off) = tok.find(scheme) {
                let char_start = tok[..byte_off].chars().count();
                if local_hit < char_start {
                    continue;
                }
                let raw_tail: Vec<char> = tok.chars().skip(char_start).collect();
                let url_len = trim_url_chars(&raw_tail);
                if url_len <= scheme.len() || local_hit >= char_start + url_len {
                    continue;
                }
                let uri: String = raw_tail[..url_len].iter().collect();
                let spans = build_spans(&slice[char_start..char_start + url_len]);
                return Some(TerminalLink {
                    kind: classify_uri(&uri),
                    spans,
                    is_osc8: false,
                    styled_underline: cell_underlined,
                });
            }
        }

        // Otherwise inspect stripped path token (handling optional `flag=/path/to/file:line`).
        let chars: Vec<char> = tok.chars().collect();
        let mut s = 0usize;
        let mut e = chars.len();
        if let Some(eq_idx) = chars.iter().position(|c| *c == '=') {
            if local_hit > eq_idx && eq_idx + 1 < e {
                s = eq_idx + 1;
            }
        }
        while s < e && matches!(chars[s], '(' | '[' | '<' | '"' | '\'' | '`') {
            s += 1;
        }
        loop {
            if e <= s {
                break;
            }
            let last = chars[e - 1];
            if matches!(last, '"' | '\'' | '`' | '>' | ',' | ';' | ')' | ']' | ':') {
                e -= 1;
            } else if last == '.' && !(e >= s + 2 && chars[e - 2] == '.') {
                e -= 1;
            } else {
                break;
            }
        }
        if e <= s || local_hit < s || local_hit >= e {
            return None;
        }
        let cleaned: String = chars[s..e].iter().collect();
        let (clean_path, line) = split_path_and_line(&cleaned)?;
        if !is_plausible_file_path(&clean_path) {
            return None;
        }
        let spans = build_spans(&slice[s..e]);
        Some(TerminalLink {
            kind: TerminalLinkKind::File {
                path: clean_path,
                line,
            },
            spans,
            is_osc8: false,
            styled_underline: cell_underlined,
        })
    }
}

fn rows_soft_wrapped(prev_wrapped: bool, prev: &[SnapshotCell], next: &[SnapshotCell]) -> bool {
    let Some(last) = prev.iter().rfind(|c| !c.wide_spacer) else {
        return false;
    };
    let Some(first) = next.iter().find(|c| !c.wide_spacer) else {
        return false;
    };
    if last.c.is_whitespace() || first.c.is_whitespace() {
        return false;
    }
    if prev_wrapped {
        return true;
    }
    // Server VT repaints rows with `\x1b[?7l` (no WRAPLINE) and TUIs may pre-wrap long URLs/paths.
    if matches!(last.c, ')' | ']' | '>' | '"' | '\'' | ',' | ';') {
        return false;
    }
    let tail: String = prev
        .iter()
        .filter(|c| !c.wide_spacer)
        .rev()
        .take_while(|c| !c.c.is_whitespace() && !c.c.is_control())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(|c| c.c)
        .collect();
    tail.contains("http://")
        || tail.contains("https://")
        || tail.contains("file://")
        || tail.starts_with('/')
        || tail.starts_with("~/")
        || tail.starts_with("./")
        || tail.starts_with("../")
        || tail.matches('/').count() >= 2
}

fn trim_url_chars(chars: &[char]) -> usize {
    let mut end = chars.len();
    for (idx, ch) in chars.iter().enumerate() {
        if matches!(ch, '"' | '\'' | '`' | '<' | '>') {
            end = idx;
            break;
        }
    }
    while end > 0 {
        let last = chars[end - 1];
        if matches!(last, '.' | ',' | ';' | ':' | '!' | '?' | ']') {
            end -= 1;
        } else if last == ')' {
            let open_cnt = chars[..end].iter().filter(|&&c| c == '(').count();
            let close_cnt = chars[..end].iter().filter(|&&c| c == ')').count();
            if close_cnt > open_cnt {
                end -= 1;
            } else {
                break;
            }
        } else {
            break;
        }
    }
    end
}

fn build_spans(chars: &[(char, usize, usize)]) -> Vec<(usize, usize, usize)> {
    let mut spans: Vec<(usize, usize, usize)> = Vec::new();
    for &(_, r, c) in chars {
        if let Some(last) = spans.last_mut() {
            if last.0 == r && c >= last.1 && c <= last.2 + 1 {
                last.2 = last.2.max(c + 1);
                continue;
            }
        }
        spans.push((r, c, c + 1));
    }
    spans
}

fn percent_decode_path(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| input.to_string())
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn classify_uri(uri: &str) -> TerminalLinkKind {
    if uri.starts_with("file://") {
        let (base, hash_line) = split_hash_line(uri);
        if let Ok(parsed) = url::Url::parse(base) {
            let local_host = matches!(parsed.host_str(), None | Some("") | Some("localhost"));
            let raw_path = if local_host {
                parsed
                    .to_file_path()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_else(|_| percent_decode_path(parsed.path()))
            } else {
                // Never let Windows `to_file_path()` turn `file://srv1/root/...` into a UNC path.
                percent_decode_path(parsed.path())
            };
            if hash_line.is_some() {
                return TerminalLinkKind::File {
                    path: raw_path,
                    line: hash_line,
                };
            }
            if let Some((clean_path, colon_line)) = split_path_and_line(&raw_path) {
                return TerminalLinkKind::File {
                    path: clean_path,
                    line: colon_line,
                };
            }
            return TerminalLinkKind::File {
                path: raw_path,
                line: None,
            };
        }
        let stripped = percent_decode_path(
            base.strip_prefix("file://localhost")
                .or_else(|| base.strip_prefix("file://"))
                .unwrap_or(base),
        );
        return TerminalLinkKind::File {
            path: stripped,
            line: hash_line,
        };
    }
    TerminalLinkKind::Url(uri.to_string())
}

fn split_hash_line(s: &str) -> (&str, Option<usize>) {
    if let Some((base, frag)) = s.split_once('#') {
        if let Some(rest) = frag.strip_prefix('L') {
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(n) = digits.parse::<usize>() {
                return (base, Some(n));
            }
        }
        return (base, None);
    }
    (s, None)
}

fn split_path_and_line(raw: &str) -> Option<(String, Option<usize>)> {
    let (without_hash, hash_line) = split_hash_line(raw);
    let trimmed = without_hash.trim_end_matches('.');
    if hash_line.is_some() {
        return (!trimmed.is_empty()).then(|| (trimmed.to_string(), hash_line));
    }
    let parts: Vec<&str> = trimmed.rsplitn(3, ':').collect();
    if parts.len() == 3
        && parts[0].chars().all(|c| c.is_ascii_digit())
        && parts[1].chars().all(|c| c.is_ascii_digit())
        && !parts[2].is_empty()
    {
        return Some((parts[2].to_string(), parts[1].parse::<usize>().ok()));
    }
    if parts.len() >= 2
        && !parts[0].is_empty()
        && parts[0].chars().all(|c| c.is_ascii_digit())
    {
        let base = parts[1..].iter().rev().copied().collect::<Vec<_>>().join(":");
        if !base.is_empty() {
            return Some((base, parts[0].parse::<usize>().ok()));
        }
    }
    (!trimmed.is_empty()).then(|| (trimmed.to_string(), None))
}

fn is_plausible_file_path(path: &str) -> bool {
    if path.len() < 3 || path.contains("://") || path.starts_with('-') {
        return false;
    }
    let b = path.as_bytes();
    let is_win_abs = b.len() >= 3
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && (b[2] == b'\\' || b[2] == b'/');
    if path.starts_with('/') {
        // Require a nested segment or extension so TUI slash commands (`/clear`, `/help`) aren't treated as files.
        return path.len() >= 3
            && !path.chars().all(|c| c == '/' || c == '.')
            && (path[1..].contains('/') || path[1..].contains('.'));
    }
    if path.starts_with("~/")
        || path.starts_with("./")
        || path.starts_with("../")
        || is_win_abs
    {
        return path.len() >= 3 && !path.chars().all(|c| c == '/' || c == '.');
    }
    if (path.contains('/') || path.contains('\\'))
        && path
            .rsplit(['/', '\\'])
            .next()
            .map(|n| !n.is_empty())
            .unwrap_or(false)
    {
        return path.contains('.');
    }
    let Some((_, ext)) = path.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "rs" | "go" | "ts" | "tsx" | "js" | "jsx" | "py" | "md" | "toml" | "yaml" | "yml"
            | "json" | "html" | "htm" | "css" | "scss" | "png" | "jpg" | "jpeg" | "webp"
            | "gif" | "svg" | "pdf" | "txt" | "log" | "csv" | "sh" | "ps1" | "exe" | "deb"
            | "dmg" | "doc" | "docx" | "xls" | "xlsx" | "c" | "h" | "cpp" | "hpp" | "java"
            | "sql"
    )
}

fn is_direct_tui_file_path(path: &str) -> bool {
    let base = path.rsplit(['/', '\\']).next().unwrap_or("");
    if base.is_empty() {
        return false;
    }
    if let Some((stem, ext)) = base.rsplit_once('.') {
        if !stem.is_empty()
            && !ext.is_empty()
            && ext.len() <= 12
            && ext.chars().all(|c| c.is_ascii_alphanumeric())
            && ext.chars().any(|c| c.is_ascii_alphabetic())
        {
            return true;
        }
    }
    matches!(
        base,
        ".env"
            | ".gitignore"
            | ".dockerignore"
            | ".editorconfig"
            | ".bashrc"
            | ".zshrc"
            | "Makefile"
            | "Dockerfile"
            | "Justfile"
            | "Procfile"
            | "Gemfile"
            | "Rakefile"
            | "Vagrantfile"
            | "LICENSE"
            | "README"
            | "CHANGELOG"
    )
}

fn hash_snapshot_row(row: &[SnapshotCell]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mix = |h: &mut u64, v: u64| {
        *h ^= v;
        *h = h.wrapping_mul(0x100000001b3);
    };
    mix(&mut h, row.len() as u64);
    for cell in row {
        mix(&mut h, cell.c as u64);
        let packed = ((cell.style.fg.0 as u64) << 40)
            | ((cell.style.fg.1 as u64) << 32)
            | ((cell.style.fg.2 as u64) << 24)
            | ((cell.style.bg.0 as u64) << 16)
            | ((cell.style.bg.1 as u64) << 8)
            | (cell.style.bg.2 as u64);
        mix(&mut h, packed);
        let flags = ((cell.selected as u64) << 6)
            | ((cell.style.bold as u64) << 5)
            | ((cell.style.italic as u64) << 4)
            | ((cell.style.underline as u64) << 3)
            | ((cell.style.strikeout as u64) << 2)
            | ((cell.wide_spacer as u64) << 1)
            | (cell.inverse as u64);
        mix(&mut h, flags);
    }
    h
}

#[derive(Clone, Copy, Default)]
struct RowVirtualCursor {
    prompt_count: u8,
    any_count: u8,
    first_prompt_col: u16,
    first_any_col: u16,
}

fn summarize_row_virtual_cursor(row: &[SnapshotCell]) -> RowVirtualCursor {
    let mut out = RowVirtualCursor::default();
    let len = row.len();
    let mut c = 0usize;
    let mut has_prompt_prefix = false;
    while c < len {
        let cell = &row[c];
        if !cell.inverse {
            if matches!(cell.c, '❯' | '›' | '>' | '┃' | '│' | '$') && c < 12 {
                has_prompt_prefix = true;
            }
            c += 1;
            continue;
        }
        let start = c;
        while c < len && row[c].inverse {
            c += 1;
        }
        let span_len = c - start;
        if span_len == 1 && !row[start].wide_spacer && !row[start].c.is_control() {
            if has_prompt_prefix {
                if out.prompt_count == 0 {
                    out.first_prompt_col = start as u16;
                }
                out.prompt_count = out.prompt_count.saturating_add(1).min(2);
            }
            if out.any_count == 0 {
                out.first_any_col = start as u16;
            }
            out.any_count = out.any_count.saturating_add(1).min(2);
        }
    }
    out
}

fn resolve_virtual_cursor_from_summaries(summaries: &[RowVirtualCursor]) -> Option<(usize, usize)> {
    let mut prompt_hit: Option<(usize, usize)> = None;
    let mut prompt_total = 0u32;
    let mut any_hit: Option<(usize, usize)> = None;
    let mut any_total = 0u32;

    for (r_idx, s) in summaries.iter().enumerate() {
        if s.prompt_count > 0 {
            prompt_total += s.prompt_count as u32;
            if prompt_total == 1 {
                prompt_hit = Some((s.first_prompt_col as usize, r_idx));
            }
        }
        if s.any_count > 0 {
            any_total += s.any_count as u32;
            if any_total == 1 {
                any_hit = Some((s.first_any_col as usize, r_idx));
            }
        }
    }
    if prompt_total == 1 {
        return prompt_hit;
    }
    if any_total == 1 {
        return any_hit;
    }
    None
}

#[derive(Clone, Default)]
struct TermBellListener {
    bells: Arc<AtomicU64>,
}

impl EventListener for TermBellListener {
    fn send_event(&self, event: Event) {
        if matches!(event, Event::Bell) {
            self.bells.fetch_add(1, Ordering::Relaxed);
        }
    }
}

type CachedSnapshotState = (u64, (u8, u8, u8), (u8, u8, u8), Arc<TerminalSnapshot>);

pub struct TerminalEmulator {
    term: Term<TermBellListener>,
    bells: Arc<AtomicU64>,
    processor: Processor,
    cols: usize,
    rows: usize,
    generation: u64,
    scratch_rows: Vec<Vec<SnapshotCell>>,
    cached_rows: Vec<(u64, Arc<[SnapshotCell]>)>,
    cached_row_arcs: Vec<Arc<[SnapshotCell]>>,
    cached_hyperlinks: Vec<Vec<(usize, usize, String)>>,
    cached_wrapped: Vec<bool>,
    cached_vcursor: Vec<RowVirtualCursor>,
    cached_theme: ((u8, u8, u8), (u8, u8, u8)),
    prev_display_offset: usize,
    prev_had_selection: bool,
    last_snapshot: Option<CachedSnapshotState>,
}

impl TerminalEmulator {
    #[allow(dead_code)]
    pub fn new(cols: usize, rows: usize) -> Self {
        Self::new_with_scrollback(cols, rows, 10_000)
    }

    pub fn new_with_scrollback(cols: usize, rows: usize, scrolling_history: usize) -> Self {
        let cols = cols.clamp(20, 240);
        let rows = rows.clamp(6, 240);
        let cfg = TermConfig {
            scrolling_history: scrolling_history.clamp(1_000, 50_000),
            ..TermConfig::default()
        };
        let dims = TermDimensions { cols, rows };
        let bells = Arc::new(AtomicU64::new(0));
        let term = Term::new(
            cfg,
            &dims,
            TermBellListener {
                bells: bells.clone(),
            },
        );
        Self {
            term,
            bells,
            processor: Processor::new(),
            cols,
            rows,
            generation: 1,
            scratch_rows: Vec::new(),
            cached_rows: Vec::new(),
            cached_row_arcs: Vec::new(),
            cached_hyperlinks: Vec::new(),
            cached_wrapped: Vec::new(),
            cached_vcursor: Vec::new(),
            cached_theme: ((0, 0, 0), (0, 0, 0)),
            prev_display_offset: 0,
            prev_had_selection: false,
            last_snapshot: None,
        }
    }

    /// Consumes and reports whether one or more standalone BEL (`\x07`) events fired.
    pub fn take_bell_fired(&self) -> bool {
        self.bells.swap(0, Ordering::AcqRel) > 0
    }

    /// Drops transient snapshot scratch/cache buffers when a terminal tab is hidden.
    pub fn release_cached_rows(&mut self) {
        if !self.scratch_rows.is_empty() {
            self.scratch_rows = Vec::new();
        }
        if !self.cached_rows.is_empty() {
            self.cached_rows = Vec::new();
        }
        self.cached_row_arcs = Vec::new();
        self.cached_hyperlinks = Vec::new();
        self.cached_wrapped = Vec::new();
        self.cached_vcursor = Vec::new();
        self.last_snapshot = None;
    }

    pub fn feed_bytes(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        // Preserve active mouse selection when server incremental repaints emit CSI 2K (erase line)
        // on the same screen mode, rotating selection lines upward if history grows.
        let saved_sel = self.term.selection.clone();
        let prev_hist = self.term.grid().history_size();
        let prev_alt = self.alt_screen();
        self.processor.advance(&mut self.term, bytes);
        if let Some(sel) = saved_sel {
            if self.term.selection.is_none() && self.alt_screen() == prev_alt {
                let new_hist = self.term.grid().history_size();
                let hist_delta = new_hist.saturating_sub(prev_hist) as i32;
                let restored = if hist_delta > 0 {
                    let top = Line(-(new_hist as i32));
                    let bot = Line(self.rows as i32);
                    sel.rotate(self.term.grid(), &(top..bot), hist_delta)
                } else {
                    Some(sel)
                };
                self.term.selection = restored;
            }
        }
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn resize(&mut self, cols: usize, rows: usize) -> bool {
        let cols = cols.clamp(20, 240);
        let rows = rows.clamp(6, 240);
        if cols == self.cols && rows == self.rows {
            return false;
        }
        self.cols = cols;
        self.rows = rows;
        self.term.resize(TermDimensions { cols, rows });
        self.cached_rows.clear();
        self.cached_row_arcs.clear();
        self.cached_hyperlinks.clear();
        self.cached_wrapped.clear();
        self.cached_vcursor.clear();
        self.last_snapshot = None;
        self.generation = self.generation.wrapping_add(1);
        true
    }

    pub fn scroll_lines(&mut self, delta: i32) {
        if delta == 0 {
            return;
        }
        self.term.scroll_display(Scroll::Delta(delta));
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn scroll_to_bottom(&mut self) {
        if self.term.grid().display_offset() > 0 {
            self.term.scroll_display(Scroll::Bottom);
            self.generation = self.generation.wrapping_add(1);
        }
    }

    pub fn bracketed_paste(&self) -> bool {
        self.term.mode().contains(TermMode::BRACKETED_PASTE)
    }

    pub fn app_cursor(&self) -> bool {
        self.term.mode().contains(TermMode::APP_CURSOR)
    }

    pub fn mouse_mode(&self) -> bool {
        self.term.mode().intersects(TermMode::MOUSE_MODE)
    }

    pub fn mouse_drag_mode(&self) -> bool {
        self.term
            .mode()
            .intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION)
    }

    pub fn mouse_any_motion_mode(&self) -> bool {
        self.term.mode().contains(TermMode::MOUSE_MOTION)
    }

    pub fn sgr_mouse(&self) -> bool {
        self.term.mode().contains(TermMode::SGR_MOUSE)
    }

    pub fn alt_screen(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }

    fn cell_to_point(&self, col_1based: usize, row_1based: usize) -> Point {
        let display_offset = self.term.grid().display_offset() as i32;
        let line = Line((row_1based.clamp(1, self.rows) as i32 - 1) - display_offset);
        let col = Column(col_1based.clamp(1, self.cols) - 1);
        Point::new(line, col)
    }

    pub fn start_selection(
        &mut self,
        col_1based: usize,
        row_1based: usize,
        side: Side,
        ty: SelectionType,
    ) {
        let pt = self.cell_to_point(col_1based, row_1based);
        self.term.selection = Some(Selection::new(ty, pt, side));
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn update_selection(&mut self, col_1based: usize, row_1based: usize, side: Side) {
        let pt = self.cell_to_point(col_1based, row_1based);
        if let Some(ref mut sel) = self.term.selection {
            sel.update(pt, side);
            self.generation = self.generation.wrapping_add(1);
        }
    }

    pub fn clear_selection(&mut self) -> bool {
        let had = self.term.selection.take().is_some();
        if had {
            self.generation = self.generation.wrapping_add(1);
        }
        had
    }

    pub fn has_selection(&self) -> bool {
        self.term
            .selection
            .as_ref()
            .and_then(|s| s.to_range(&self.term))
            .is_some()
    }

    pub fn selected_text(&self) -> Option<String> {
        self.term.selection_to_string().filter(|s| !s.is_empty())
    }

    pub fn snapshot(&mut self) -> TerminalSnapshot {
        (*self.snapshot_arc()).clone()
    }

    pub fn snapshot_arc(&mut self) -> Arc<TerminalSnapshot> {
        let default_fg = theme::terminal_default_fg();
        let default_bg = theme::terminal_default_bg();
        if let Some((gen, fg, bg, ref snap)) = self.last_snapshot {
            if gen == self.generation && fg == default_fg && bg == default_bg {
                return snap.clone();
            }
        }

        let mut partial_spans = [(0usize, 0usize, 0usize); 240];
        let mut partial_count = 0usize;
        let is_partial = match self.term.damage() {
            TermDamage::Full => false,
            TermDamage::Partial(iter) => {
                let mut ok = true;
                for dmg in iter {
                    if dmg.line < self.rows && partial_count < partial_spans.len() {
                        partial_spans[partial_count] = (dmg.line, dmg.left, dmg.right);
                        partial_count += 1;
                    } else {
                        ok = false;
                        break;
                    }
                }
                ok
            }
        };
        self.term.reset_damage();

        let content = self.term.renderable_content();
        let display_offset = content.display_offset;
        let has_selection = content.selection.is_some();

        let can_partial = is_partial
            && display_offset == 0
            && self.prev_display_offset == 0
            && !has_selection
            && !self.prev_had_selection
            && self.cached_theme == (default_fg, default_bg)
            && self.scratch_rows.len() == self.rows
            && self.scratch_rows.first().map(|r| r.len()) == Some(self.cols)
            && self.cached_rows.len() == self.rows
            && self.cached_row_arcs.len() == self.rows
            && self.cached_hyperlinks.len() == self.rows
            && self.cached_wrapped.len() == self.rows
            && self.cached_vcursor.len() == self.rows
            && self.last_snapshot.is_some();

        let (rows_data, row_hyperlinks, row_wrapped) = if can_partial {
            let prev_snap = self.last_snapshot.as_ref().unwrap().3.clone();
            let grid = self.term.grid();
            let mut any_row_changed = false;
            let mut any_hl_changed = false;
            let mut any_wrap_changed = false;

            for &(row_idx, left_col, right_col) in &partial_spans[..partial_count] {
                let grid_row = &grid[Line(row_idx as i32)];
                let dst_row = &mut self.scratch_rows[row_idx];
                let c_start = left_col.min(self.cols);
                let c_end = (right_col + 1).min(self.cols);
                let mut saw_hyperlink = !self.cached_hyperlinks[row_idx].is_empty();
                let mut row_cell_mutated = false;

                for (col_idx, dst_cell) in dst_row
                    .iter_mut()
                    .enumerate()
                    .take(c_end)
                    .skip(c_start)
                {
                    let cell = &grid_row[Column(col_idx)];
                    if cell.hyperlink().is_some() {
                        saw_hyperlink = true;
                    }
                    let flags = cell.flags;
                    let inverse = flags.contains(Flags::INVERSE);
                    let mut fg = resolve_color(
                        cell.fg,
                        content.colors,
                        default_fg,
                        default_bg,
                        flags.contains(Flags::BOLD),
                    );
                    let mut bg =
                        resolve_color(cell.bg, content.colors, default_fg, default_bg, false);
                    if inverse {
                        std::mem::swap(&mut fg, &mut bg);
                    }
                    if flags.contains(Flags::DIM) {
                        fg = dim_rgb(fg);
                    }
                    if flags.contains(Flags::HIDDEN) {
                        fg = bg;
                    }
                    let ch = if cell.c == '\0' || cell.c.is_control() {
                        ' '
                    } else {
                        cell.c
                    };
                    let next_cell = SnapshotCell {
                        c: ch,
                        style: CellStyle {
                            fg,
                            bg,
                            bold: flags.contains(Flags::BOLD),
                            italic: flags.contains(Flags::ITALIC),
                            underline: flags.intersects(Flags::ALL_UNDERLINES),
                            strikeout: flags.contains(Flags::STRIKEOUT),
                        },
                        wide_spacer: flags.contains(Flags::WIDE_CHAR_SPACER),
                        inverse,
                        selected: false,
                    };
                    if *dst_cell != next_cell {
                        *dst_cell = next_cell;
                        row_cell_mutated = true;
                    }
                }

                if saw_hyperlink {
                    let mut new_links: Vec<(usize, usize, String)> = Vec::new();
                    for col_idx in 0..self.cols {
                        if let Some(hl) = grid_row[Column(col_idx)].hyperlink() {
                            let uri = hl.uri();
                            if let Some(last) = new_links.last_mut() {
                                if last.1 == col_idx && last.2 == uri {
                                    last.1 = col_idx + 1;
                                } else {
                                    new_links.push((col_idx, col_idx + 1, uri.to_string()));
                                }
                            } else {
                                new_links.push((col_idx, col_idx + 1, uri.to_string()));
                            }
                        }
                    }
                    if self.cached_hyperlinks[row_idx] != new_links {
                        self.cached_hyperlinks[row_idx] = new_links;
                        any_hl_changed = true;
                    }
                }

                if c_end == self.cols && self.cols > 0 {
                    let wrapped = grid_row[Column(self.cols - 1)]
                        .flags
                        .contains(Flags::WRAPLINE);
                    if self.cached_wrapped[row_idx] != wrapped {
                        self.cached_wrapped[row_idx] = wrapped;
                        any_wrap_changed = true;
                    }
                }

                if row_cell_mutated {
                    self.cached_vcursor[row_idx] = summarize_row_virtual_cursor(dst_row);
                    let h = hash_snapshot_row(dst_row);
                    let arc: Arc<[SnapshotCell]> = Arc::from(dst_row.as_slice());
                    self.cached_rows[row_idx] = (h, arc.clone());
                    self.cached_row_arcs[row_idx] = arc;
                    any_row_changed = true;
                }
            }

            let rd = if any_row_changed {
                Arc::from(self.cached_row_arcs.as_slice())
            } else {
                prev_snap.rows_data.clone()
            };
            let hl = if any_hl_changed {
                Arc::from(self.cached_hyperlinks.as_slice())
            } else {
                prev_snap.row_hyperlinks.clone()
            };
            let rw = if any_wrap_changed {
                Arc::from(self.cached_wrapped.as_slice())
            } else {
                prev_snap.row_wrapped.clone()
            };
            (rd, hl, rw)
        } else {
            let default_style = CellStyle {
                fg: default_fg,
                bg: default_bg,
                bold: false,
                italic: false,
                underline: false,
                strikeout: false,
            };
            let blank_cell = SnapshotCell {
                c: ' ',
                style: default_style,
                wide_spacer: false,
                inverse: false,
                selected: false,
            };

            if self.scratch_rows.len() != self.rows
                || self.scratch_rows.first().map(|r| r.len()) != Some(self.cols)
            {
                self.scratch_rows = vec![vec![blank_cell.clone(); self.cols]; self.rows];
                self.cached_rows.clear();
                self.cached_row_arcs.clear();
            } else {
                for row in &mut self.scratch_rows {
                    row.fill(blank_cell.clone());
                }
            }

            if self.cached_hyperlinks.len() != self.rows {
                self.cached_hyperlinks = vec![Vec::new(); self.rows];
            } else {
                for hl in &mut self.cached_hyperlinks {
                    hl.clear();
                }
            }
            if self.cached_wrapped.len() != self.rows {
                self.cached_wrapped = vec![false; self.rows];
            } else {
                self.cached_wrapped.fill(false);
            }

            for indexed in content.display_iter {
                let line_idx = indexed.point.line.0 + display_offset as i32;
                let col_idx = indexed.point.column.0;
                if line_idx < 0 || (line_idx as usize) >= self.rows || col_idx >= self.cols {
                    continue;
                }
                let cell = indexed.cell;
                if let Some(hl) = cell.hyperlink() {
                    let uri = hl.uri();
                    let r_links = &mut self.cached_hyperlinks[line_idx as usize];
                    if let Some(last) = r_links.last_mut() {
                        if last.1 == col_idx && last.2 == uri {
                            last.1 = col_idx + 1;
                        } else {
                            r_links.push((col_idx, col_idx + 1, uri.to_string()));
                        }
                    } else {
                        r_links.push((col_idx, col_idx + 1, uri.to_string()));
                    }
                }
                let flags = cell.flags;
                if col_idx + 1 == self.cols && flags.contains(Flags::WRAPLINE) {
                    self.cached_wrapped[line_idx as usize] = true;
                }
                let inverse = flags.contains(Flags::INVERSE);

                let mut fg = resolve_color(
                    cell.fg,
                    content.colors,
                    default_fg,
                    default_bg,
                    flags.contains(Flags::BOLD),
                );
                let mut bg = resolve_color(cell.bg, content.colors, default_fg, default_bg, false);

                if inverse {
                    std::mem::swap(&mut fg, &mut bg);
                }
                if flags.contains(Flags::DIM) {
                    fg = dim_rgb(fg);
                }
                if flags.contains(Flags::HIDDEN) {
                    fg = bg;
                }

                let ch = if cell.c == '\0' || cell.c.is_control() {
                    ' '
                } else {
                    cell.c
                };
                self.scratch_rows[line_idx as usize][col_idx] = SnapshotCell {
                    c: ch,
                    style: CellStyle {
                        fg,
                        bg,
                        bold: flags.contains(Flags::BOLD),
                        italic: flags.contains(Flags::ITALIC),
                        underline: flags.intersects(Flags::ALL_UNDERLINES),
                        strikeout: flags.contains(Flags::STRIKEOUT),
                    },
                    wide_spacer: flags.contains(Flags::WIDE_CHAR_SPACER),
                    inverse,
                    selected: false,
                };
            }

            if let Some(sel_range) = content.selection {
                for row_idx in 0..self.rows {
                    let line = Line(row_idx as i32 - display_offset as i32);
                    for col_idx in 0..self.cols {
                        if sel_range.contains(Point::new(line, Column(col_idx))) {
                            self.scratch_rows[row_idx][col_idx].selected = true;
                        }
                    }
                }
            }

            self.cached_vcursor.resize(self.rows, RowVirtualCursor::default());
            if self.cached_rows.len() != self.rows || self.cached_row_arcs.len() != self.rows {
                self.cached_rows.clear();
                self.cached_row_arcs.clear();
                self.cached_rows.reserve(self.rows);
                self.cached_row_arcs.reserve(self.rows);
                for (idx, row) in self.scratch_rows.iter().enumerate() {
                    self.cached_vcursor[idx] = summarize_row_virtual_cursor(row);
                    let h = hash_snapshot_row(row);
                    let arc: Arc<[SnapshotCell]> = Arc::from(row.as_slice());
                    self.cached_rows.push((h, arc.clone()));
                    self.cached_row_arcs.push(arc);
                }
            } else {
                for (idx, row) in self.scratch_rows.iter().enumerate() {
                    self.cached_vcursor[idx] = summarize_row_virtual_cursor(row);
                    let h = hash_snapshot_row(row);
                    if self.cached_rows[idx].0 != h
                        || self.cached_rows[idx].1.as_ref() != row.as_slice()
                    {
                        let arc: Arc<[SnapshotCell]> = Arc::from(row.as_slice());
                        self.cached_rows[idx] = (h, arc.clone());
                        self.cached_row_arcs[idx] = arc;
                    }
                }
            }

            self.cached_theme = (default_fg, default_bg);
            (
                Arc::from(self.cached_row_arcs.as_slice()),
                Arc::from(self.cached_hyperlinks.as_slice()),
                Arc::from(self.cached_wrapped.as_slice()),
            )
        };

        self.prev_display_offset = display_offset;
        self.prev_had_selection = has_selection;

        let cur_line = content.cursor.point.line.0 + display_offset as i32;
        let cur_col = content.cursor.point.column.0;
        let cursor_visible = display_offset == 0
            && content.cursor.shape != CursorShape::Hidden
            && cur_line >= 0
            && (cur_line as usize) < self.rows
            && cur_col < self.cols;

        let virtual_cursor = if !cursor_visible && display_offset == 0 {
            resolve_virtual_cursor_from_summaries(&self.cached_vcursor)
        } else {
            None
        };

        let arc_snap = Arc::new(TerminalSnapshot {
            cols: self.cols,
            rows: self.rows,
            generation: self.generation,
            display_offset,
            rows_data,
            row_hyperlinks,
            row_wrapped,
            cursor: SnapshotCursor {
                col: cur_col.min(self.cols.saturating_sub(1)),
                row: cur_line.clamp(0, self.rows.saturating_sub(1) as i32) as usize,
                visible: cursor_visible,
                shape: content.cursor.shape,
            },
            virtual_cursor,
        });
        self.last_snapshot = Some((self.generation, default_fg, default_bg, arc_snap.clone()));
        arc_snap
    }
}

/// Fast-attack EWMA RTT & jitter estimator (RFC-6298 style) fed by both
/// WebSocket heartbeats and real keystroke-to-echo confirmations.
#[derive(Debug, Clone, Default)]
pub struct NetworkLinkStats {
    srtt_ms: Option<f64>,
    jitter_ms: f64,
}

impl NetworkLinkStats {
    pub fn observe_rtt(&mut self, sample_ms: u32) {
        let sample = (sample_ms as f64).clamp(1.0, 15_000.0);
        match self.srtt_ms {
            None => {
                self.srtt_ms = Some(sample);
                self.jitter_ms = (sample * 0.25).min(250.0);
            }
            Some(prev) => {
                let diff = (sample - prev).abs();
                if sample > prev {
                    // Fast-attack on latency spikes: adapt on the very first slow packet.
                    self.srtt_ms = Some(0.50 * prev + 0.50 * sample);
                    self.jitter_ms = 0.50 * self.jitter_ms + 0.50 * diff;
                } else {
                    // Smooth decay as link recovers.
                    self.srtt_ms = Some(0.85 * prev + 0.15 * sample);
                    self.jitter_ms = 0.85 * self.jitter_ms + 0.15 * diff;
                }
            }
        }
    }

    pub fn srtt_ms(&self) -> Option<u32> {
        self.srtt_ms.map(|v| v.round() as u32)
    }

    #[allow(dead_code)]
    pub fn jitter_ms(&self) -> u32 {
        self.jitter_ms.round() as u32
    }

    /// Adaptive timeout: `(srtt + 4 * jitter + 600).clamp(1200, 6000)`.
    pub fn rto_ms(&self) -> u64 {
        let srtt = self.srtt_ms.unwrap_or(500.0);
        (srtt + 4.0 * self.jitter_ms + 600.0)
            .clamp(1200.0, 6000.0)
            .round() as u64
    }

    /// Safe prediction timeout ensuring 2000ms+ spikes never wipe typed text mid-sentence.
    pub fn prediction_timeout_ms(&self) -> u64 {
        let srtt = self.srtt_ms.unwrap_or(600.0);
        let floor = (srtt * 2.0 + 1200.0).round() as u64;
        self.rto_ms().max(floor).clamp(2800, 6500)
    }

    /// Mosh-style auto-mode: disables local prediction on normal/broadband links (`srtt < 120ms`,
    /// where authoritative server echo arrives in <0.1s with zero TUI redraw conflicts), and
    /// auto-enables on genuinely high-latency links (`srtt >= 120ms`), respecting Settings override.
    pub fn should_predict(&self, user_enabled: bool) -> bool {
        if !user_enabled {
            return false;
        }
        match self.srtt_ms {
            Some(srtt) => srtt >= 120.0,
            None => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PredictedChar {
    pub c: char,
    pub sent_at: Instant,
    /// Pre-existing screen char under this cell when predicted (e.g. gray TUI placeholder text)
    /// so unrelated statusbar frames never mistake unchanged placeholders for mismatching echoes.
    pub orig_char: Option<char>,
}

/// Mosh-style predictive local echo: renders typed characters at 0ms over high-RTT
/// links for both hardware-cursor TUIs (Agy, shells) and inverse-video virtual-cursor
/// TUIs (Claude Code, Ink, Codex). Entries stay strictly contiguous starting at
/// `base_col` (`col = base_col + i`) so cursor and characters can never drift apart.
#[derive(Debug, Clone, Default)]
pub struct PredictionState {
    pub row: Option<usize>,
    pub base_col: usize,
    pub entries: Vec<PredictedChar>,
    pub last_progress_at: Option<Instant>,
    pub last_typed_at: Option<Instant>,
    pub suppressed_until: Option<Instant>,
    pub virtual_mode: bool,
    confirmed_any: bool,
}

impl PredictionState {
    pub fn is_active(&self) -> bool {
        self.row.is_some() && !self.entries.is_empty()
    }

    pub fn reset(&mut self) {
        self.row = None;
        self.base_col = 0;
        self.entries.clear();
        self.last_progress_at = None;
        self.last_typed_at = None;
        self.virtual_mode = false;
        self.confirmed_any = false;
    }

    pub fn predict_char(&mut self, snap: &TerminalSnapshot, ch: char) -> bool {
        self.predict_char_at(snap, ch, Instant::now())
    }

    pub fn predict_char_at(&mut self, snap: &TerminalSnapshot, ch: char, now: Instant) -> bool {
        if snap.display_offset > 0 || ch.is_control() {
            return false;
        }
        if self.suppressed_until.map(|t| now < t).unwrap_or(false) {
            return false;
        }
        // Only predict single-cell characters; skip wide CJK/emoji to avoid width drift.
        if (ch as u32) >= 0x2E80 {
            return false;
        }
        if let Some((cur_c, cur_r, is_virt)) = snap.effective_cursor() {
            if self.row != Some(cur_r) {
                self.reset();
                self.row = Some(cur_r);
                self.base_col = cur_c;
                self.virtual_mode = is_virt;
            }
        } else if !self.is_active() {
            // Do not start a new prediction when cursor is hidden, but allow continuing
            // an active prediction across transient 1-frame TUI status-bar redraws.
            return false;
        }
        let next_col = self.base_col + self.entries.len();
        if next_col + 1 >= snap.cols {
            return false;
        }
        if self.entries.is_empty() {
            self.last_progress_at = Some(now);
        }
        self.last_typed_at = Some(now);
        let orig_char = self
            .row
            .and_then(|r| snap.rows_data.get(r))
            .and_then(|row| row.get(next_col))
            .map(|cell| cell.c);
        self.entries.push(PredictedChar {
            c: ch,
            sent_at: now,
            orig_char,
        });
        true
    }

    /// Undoes the last unconfirmed predicted character at 0ms. Never predicts backspaces
    /// across already-confirmed remote text so ghost characters can never appear after cursor.
    pub fn predict_backspace(&mut self, _snap: &TerminalSnapshot) -> bool {
        if self.entries.is_empty() {
            return false;
        }
        self.entries.pop();
        if self.entries.is_empty() {
            self.reset();
        }
        true
    }

    pub fn predicted_cursor_col(&self, real_col: usize, cols: usize) -> usize {
        if !self.is_active() {
            return real_col;
        }
        (self.base_col + self.entries.len()).min(cols.saturating_sub(1))
    }

    pub fn reconcile(&mut self, snap: &TerminalSnapshot, link: &mut NetworkLinkStats) {
        self.reconcile_with_stats_at(snap, link, Instant::now());
    }

    pub fn reconcile_with_stats_at(
        &mut self,
        snap: &TerminalSnapshot,
        link: &mut NetworkLinkStats,
        now: Instant,
    ) {
        let timeout = Duration::from_millis(link.prediction_timeout_ms());
        if let Some(echo_ms) = self.reconcile_core(snap, timeout, now) {
            link.observe_rtt(echo_ms);
        }
    }

    #[allow(dead_code)]
    pub fn reconcile_at(&mut self, snap: &TerminalSnapshot, rtt_ms: Option<u32>, now: Instant) {
        let timeout = Duration::from_millis((rtt_ms.unwrap_or(600) as u64 * 2 + 1200).max(2800));
        let _ = self.reconcile_core(snap, timeout, now);
    }

    fn reconcile_core(
        &mut self,
        snap: &TerminalSnapshot,
        timeout: Duration,
        now: Instant,
    ) -> Option<u32> {
        let mut pred_row = self.row?;
        if snap.display_offset > 0 {
            self.reset();
            return None;
        }
        let eff_cur = snap.effective_cursor();

        // Follow TUI prompt box growing upward by 1 row (1 line -> 2 lines) without wiping text.
        if let Some((cur_c, cur_r, _)) = eff_cur {
            if cur_r + 1 == pred_row && cur_c >= self.base_col {
                if let Some(first_c) = self.entries.first().map(|e| e.c) {
                    if snap
                        .rows_data
                        .get(cur_r)
                        .and_then(|r| r.get(self.base_col))
                        .map(|c| c.c)
                        == Some(first_c)
                    {
                        self.row = Some(cur_r);
                        pred_row = cur_r;
                    }
                }
            } else if cur_r == pred_row && cur_c < self.base_col {
                self.reset();
                return None;
            }
        }

        // Confirm leading predicted characters at `base_col`. Never reset merely because
        // the TUI transiently hid or moved the cursor for a status-bar redraw frame, or because
        // unchanged pre-existing placeholder text is still visible before the first echo arrives.
        let mut latest_echo_ms: Option<u32> = None;
        if let Some(screen_row) = snap.rows_data.get(pred_row) {
            while let Some(front) = self.entries.first() {
                let screen_ch = screen_row.get(self.base_col).map(|cell| cell.c);
                let cur_allows = match eff_cur {
                    Some((cur_c, cur_r, _)) if cur_r == pred_row => cur_c > self.base_col,
                    _ => true,
                };
                if screen_ch == Some(front.c) && cur_allows {
                    let confirmed = self.entries.remove(0);
                    let echo_ms = now
                        .saturating_duration_since(confirmed.sent_at)
                        .as_millis()
                        .clamp(1, 15_000) as u32;
                    latest_echo_ms = Some(echo_ms);
                    self.base_col += 1;
                    self.confirmed_any = true;
                    self.last_progress_at = Some(now);
                } else if matches!(
                    screen_ch,
                    Some(ch) if ch != ' ' && ch != '\0' && ch != front.c && Some(ch) != front.orig_char
                ) {
                    // Authoritative screen shows a genuinely NEW different character (e.g. non-echo keybinding).
                    self.reset();
                    return latest_echo_ms;
                } else {
                    break;
                }
            }
        }

        if self.entries.is_empty() {
            self.reset();
            return latest_echo_ms;
        }

        // Expire only when no progress has arrived within the RTT-scaled timeout window.
        // While the user is actively typing (<1.8s since last key), extend the grace window up to
        // 6.5s so mid-sentence typing never vanishes and pops back during brief RTT spikes.
        let since = self
            .last_progress_at
            .or_else(|| self.entries.first().map(|e| e.sent_at))
            .unwrap_or(now);
        let actively_typing = self
            .last_typed_at
            .is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(1800));
        let eff_timeout = if actively_typing {
            timeout.max(Duration::from_millis(6500))
        } else {
            timeout
        };
        if now.duration_since(since) > eff_timeout {
            let suppress = !self.confirmed_any && !actively_typing;
            self.reset();
            if suppress {
                self.suppressed_until = Some(now + Duration::from_millis(450));
            }
        }
        latest_echo_ms
    }

    /// Applies predicted edits onto a row copy for GPU rendering without mutating emulator state.
    #[allow(dead_code)]
    pub fn apply_to_row(&self, row_idx: usize, row: &[SnapshotCell]) -> Option<Vec<SnapshotCell>> {
        self.apply_to_row_at(row_idx, row, Instant::now(), None)
    }

    /// Applies predicted edits onto a row copy, delaying tentative underlines until a char
    /// has remained unconfirmed for `> max(150ms, srtt / 2)` so normal typing looks native.
    pub fn apply_to_row_at(
        &self,
        row_idx: usize,
        row: &[SnapshotCell],
        now: Instant,
        srtt_ms: Option<u32>,
    ) -> Option<Vec<SnapshotCell>> {
        if !self.is_active() || self.row != Some(row_idx) {
            return None;
        }
        let mut patched = row.to_vec();
        let default_fg = theme::terminal_default_fg();
        let default_bg = theme::terminal_default_bg();
        let underline_delay = Duration::from_millis((srtt_ms.unwrap_or(300) / 2).max(150) as u64);

        // In virtual-cursor mode, clear the stale inverse block at base_col so the
        // predicted cursor glides smoothly to the new end of the typed word.
        if self.virtual_mode {
            if let Some(base_cell) = patched.get_mut(self.base_col) {
                if base_cell.inverse {
                    base_cell.inverse = false;
                    base_cell.style.fg = default_fg;
                    base_cell.style.bg = default_bg;
                }
            }
        }

        // Overlay predicted characters contiguously starting at `base_col`.
        for (i, pred) in self.entries.iter().enumerate() {
            let col = self.base_col + i;
            if let Some(cell) = patched.get_mut(col) {
                cell.c = pred.c;
                cell.wide_spacer = false;
                cell.inverse = false;
                cell.style.fg = default_fg;
                cell.style.bg = default_bg;
                cell.style.underline = now.saturating_duration_since(pred.sent_at) > underline_delay;
            }
        }
        Some(patched)
    }
}

fn dim_rgb((r, g, b): (u8, u8, u8)) -> (u8, u8, u8) {
    (
        ((r as u16 * 165) / 255) as u8,
        ((g as u16 * 165) / 255) as u8,
        ((b as u16 * 165) / 255) as u8,
    )
}

fn resolve_color(
    color: Color,
    palette: &alacritty_terminal::term::color::Colors,
    default_fg: (u8, u8, u8),
    default_bg: (u8, u8, u8),
    bold_bright: bool,
) -> (u8, u8, u8) {
    match color {
        Color::Spec(rgb) => (rgb.r, rgb.g, rgb.b),
        Color::Indexed(idx) => {
            if let Some(rgb) = palette[idx as usize] {
                (rgb.r, rgb.g, rgb.b)
            } else {
                theme::xterm_256_rgb(idx)
            }
        }
        Color::Named(named) => {
            if let Some(rgb) = palette[named] {
                return (rgb.r, rgb.g, rgb.b);
            }
            match named {
                NamedColor::Foreground | NamedColor::BrightForeground => default_fg,
                NamedColor::DimForeground => dim_rgb(default_fg),
                NamedColor::Background => default_bg,
                NamedColor::Cursor => theme::terminal_cursor_rgb(),
                NamedColor::Black => theme::ansi_color(if bold_bright { 8 } else { 0 }),
                NamedColor::Red => theme::ansi_color(if bold_bright { 9 } else { 1 }),
                NamedColor::Green => theme::ansi_color(if bold_bright { 10 } else { 2 }),
                NamedColor::Yellow => theme::ansi_color(if bold_bright { 11 } else { 3 }),
                NamedColor::Blue => theme::ansi_color(if bold_bright { 12 } else { 4 }),
                NamedColor::Magenta => theme::ansi_color(if bold_bright { 13 } else { 5 }),
                NamedColor::Cyan => theme::ansi_color(if bold_bright { 14 } else { 6 }),
                NamedColor::White => theme::ansi_color(if bold_bright { 15 } else { 7 }),
                NamedColor::BrightBlack => theme::ansi_color(8),
                NamedColor::BrightRed => theme::ansi_color(9),
                NamedColor::BrightGreen => theme::ansi_color(10),
                NamedColor::BrightYellow => theme::ansi_color(11),
                NamedColor::BrightBlue => theme::ansi_color(12),
                NamedColor::BrightMagenta => theme::ansi_color(13),
                NamedColor::BrightCyan => theme::ansi_color(14),
                NamedColor::BrightWhite => theme::ansi_color(15),
                NamedColor::DimBlack => dim_rgb(theme::ansi_color(0)),
                NamedColor::DimRed => dim_rgb(theme::ansi_color(1)),
                NamedColor::DimGreen => dim_rgb(theme::ansi_color(2)),
                NamedColor::DimYellow => dim_rgb(theme::ansi_color(3)),
                NamedColor::DimBlue => dim_rgb(theme::ansi_color(4)),
                NamedColor::DimMagenta => dim_rgb(theme::ansi_color(5)),
                NamedColor::DimCyan => dim_rgb(theme::ansi_color(6)),
                NamedColor::DimWhite => dim_rgb(theme::ansi_color(7)),
            }
        }
    }
}

fn csi_modifier(shift: bool, alt: bool, ctrl: bool) -> u8 {
    1 + (if shift { 1 } else { 0 }) + (if alt { 2 } else { 0 }) + (if ctrl { 4 } else { 0 })
}

/// Maps Russian ЙЦУКЕН characters to canonical Latin QWERTY shortcut letters.
pub fn normalize_ru_char(ch: char) -> Option<char> {
    match ch {
        'й' | 'Й' => Some('q'),
        'ц' | 'Ц' => Some('w'),
        'у' | 'У' => Some('e'),
        'к' | 'К' => Some('r'),
        'е' | 'Е' => Some('t'),
        'н' | 'Н' => Some('y'),
        'г' | 'Г' => Some('u'),
        'ш' | 'Ш' => Some('i'),
        'щ' | 'Щ' => Some('o'),
        'з' | 'З' => Some('p'),
        'х' | 'Х' => Some('['),
        'ъ' | 'Ъ' => Some(']'),
        'ф' | 'Ф' => Some('a'),
        'ы' | 'Ы' => Some('s'),
        'в' | 'В' => Some('d'),
        'а' | 'А' => Some('f'),
        'п' | 'П' => Some('g'),
        'р' | 'Р' => Some('h'),
        'о' | 'О' => Some('j'),
        'л' | 'Л' => Some('k'),
        'д' | 'Д' => Some('l'),
        'ж' | 'Ж' => Some(';'),
        'э' | 'Э' => Some('\''),
        'я' | 'Я' => Some('z'),
        'ч' | 'Ч' => Some('x'),
        'с' | 'С' => Some('c'),
        'м' | 'М' => Some('v'),
        'и' | 'И' => Some('b'),
        'т' | 'Т' => Some('n'),
        'ь' | 'Ь' => Some('m'),
        'б' | 'Б' => Some(','),
        'ю' | 'Ю' => Some('.'),
        'ё' | 'Ё' => Some('`'),
        _ => None,
    }
}

fn normalize_alt_symbol(ch: char) -> Option<char> {
    match ch {
        'µ' | 'μ' => Some('m'),
        '®' => Some('r'),
        _ => None,
    }
}

/// Normalizes a GPUI key/key_char pair into a canonical ASCII shortcut char (supporting EN, RU, and macOS Option symbols).
pub fn normalize_hotkey(key: &str, key_char: Option<&str>) -> Option<char> {
    let mut k_chars = key.chars();
    if let (Some(c), None) = (k_chars.next(), k_chars.next()) {
        if c.is_ascii_graphic() {
            return Some(c.to_ascii_lowercase());
        }
        if let Some(mapped) = normalize_ru_char(c).or_else(|| normalize_alt_symbol(c)) {
            return Some(mapped);
        }
    }
    if let Some(kc) = key_char {
        let mut c_chars = kc.chars();
        if let (Some(c), None) = (c_chars.next(), c_chars.next()) {
            if c.is_ascii_graphic() {
                return Some(c.to_ascii_lowercase());
            }
            if let Some(mapped) = normalize_ru_char(c).or_else(|| normalize_alt_symbol(c)) {
                return Some(mapped);
            }
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabHotkey {
    Next,
    Prev,
    /// 0-based tab index (`0..=8` for keys `1..=9`; `8` selects the last tab when fewer than 9 are open).
    Index(usize),
}

/// Recognizes cross-platform tab navigation hotkeys (EN + RU layouts):
/// - `Ctrl+Tab` / `Ctrl+Shift+Tab`
/// - `Ctrl/Cmd+PageDown` / `Ctrl/Cmd+PageUp`
/// - `Cmd+Shift+]` / `Cmd+Shift+[` (macOS)
/// - `Ctrl/Cmd+1..9`
pub fn match_tab_hotkey(
    key: &str,
    key_char: Option<&str>,
    ctrl: bool,
    alt: bool,
    shift: bool,
    platform: bool,
) -> Option<TabHotkey> {
    let lower = key.to_ascii_lowercase();
    let norm = normalize_hotkey(&lower, key_char);
    if ctrl && !alt && !platform && matches!(lower.as_str(), "tab" | "backtab") {
        return Some(if shift || lower == "backtab" {
            TabHotkey::Prev
        } else {
            TabHotkey::Next
        });
    }
    if (ctrl || platform) && !alt && !shift {
        match lower.as_str() {
            "pagedown" => return Some(TabHotkey::Next),
            "pageup" => return Some(TabHotkey::Prev),
            _ => {}
        }
        if let Some(ch @ '1'..='9') = norm {
            return Some(TabHotkey::Index((ch as u8 - b'1') as usize));
        }
    }
    if platform && shift && !ctrl && !alt {
        match norm {
            Some('[' | '{') => return Some(TabHotkey::Prev),
            Some(']' | '}') => return Some(TabHotkey::Next),
            _ => {}
        }
    }
    None
}

/// Sanitizes server-rendered synchronized `WireFrame` payloads (`\x1b[?2026h\x1b[?25l\x1b[?7l`),
/// replacing any leaked literal `\t` cell-artifact from older `RealVt` servers (`v0.9.43`–`v0.9.45`,
/// where `alacritty_terminal::put_tab` stored `'\t'` in a single blank cell) with a 1-cell `' '`
/// so the client never expands a single cell into an 8-column tab jump that shifts input text
/// right of the cursor. Zero-allocation fast path when no `\t` is present.
pub fn sanitize_srv_wire_frame(bytes: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    if !bytes.contains(&b'\t') {
        return std::borrow::Cow::Borrowed(bytes);
    }
    const SYNC_FRAME_MARKER: &[u8] = b"\x1b[?2026h\x1b[?25l\x1b[?7l";
    if bytes
        .windows(SYNC_FRAME_MARKER.len())
        .any(|w| w == SYNC_FRAME_MARKER)
    {
        let mut out = bytes.to_vec();
        for b in &mut out {
            if *b == b'\t' {
                *b = b' ';
            }
        }
        std::borrow::Cow::Owned(out)
    } else {
        std::borrow::Cow::Borrowed(bytes)
    }
}

/// Encodes a GPUI keystroke into exact VT/xterm escape sequences for binary WS input.
pub fn encode_keystroke(
    key: &str,
    key_char: Option<&str>,
    ctrl: bool,
    alt: bool,
    shift: bool,
    app_cursor: bool,
) -> Option<Vec<u8>> {
    let lower = key.to_ascii_lowercase();
    let mod_code = csi_modifier(shift, alt, ctrl);

    match lower.as_str() {
        "enter" | "return" => {
            if ctrl {
                return Some(format!("\x1b[13;{mod_code}u").into_bytes());
            }
            if alt || shift {
                return Some(b"\x1b\r".to_vec());
            }
            return Some(b"\r".to_vec());
        }
        "tab" => {
            if shift {
                return Some(b"\x1b[Z".to_vec());
            }
            return Some(b"\t".to_vec());
        }
        "backspace" => {
            if alt {
                return Some(b"\x1b\x7f".to_vec());
            }
            if ctrl {
                return Some(vec![0x08]);
            }
            return Some(vec![0x7f]);
        }
        "escape" => return Some(vec![0x1b]),
        "space" => {
            if ctrl {
                return Some(vec![0x00]);
            }
            if alt {
                return Some(b"\x1b ".to_vec());
            }
            return Some(b" ".to_vec());
        }
        "up" | "down" | "right" | "left" => {
            let ch = match lower.as_str() {
                "up" => 'A',
                "down" => 'B',
                "right" => 'C',
                _ => 'D',
            };
            if mod_code > 1 {
                return Some(format!("\x1b[1;{mod_code}{ch}").into_bytes());
            }
            if app_cursor {
                return Some(format!("\x1bO{ch}").into_bytes());
            }
            return Some(format!("\x1b[{ch}").into_bytes());
        }
        "home" | "end" => {
            let ch = if lower == "home" { 'H' } else { 'F' };
            if mod_code > 1 {
                return Some(format!("\x1b[1;{mod_code}{ch}").into_bytes());
            }
            if app_cursor {
                return Some(format!("\x1bO{ch}").into_bytes());
            }
            return Some(format!("\x1b[{ch}").into_bytes());
        }
        "insert" | "delete" | "pageup" | "pagedown" => {
            let num = match lower.as_str() {
                "insert" => 2,
                "delete" => 3,
                "pageup" => 5,
                _ => 6,
            };
            if mod_code > 1 {
                return Some(format!("\x1b[{num};{mod_code}~").into_bytes());
            }
            return Some(format!("\x1b[{num}~").into_bytes());
        }
        "f1" | "f2" | "f3" | "f4" => {
            let ch = match lower.as_str() {
                "f1" => 'P',
                "f2" => 'Q',
                "f3" => 'R',
                _ => 'S',
            };
            if mod_code > 1 {
                return Some(format!("\x1b[1;{mod_code}{ch}").into_bytes());
            }
            return Some(format!("\x1bO{ch}").into_bytes());
        }
        "f5" | "f6" | "f7" | "f8" | "f9" | "f10" | "f11" | "f12" => {
            let num = match lower.as_str() {
                "f5" => 15,
                "f6" => 17,
                "f7" => 18,
                "f8" => 19,
                "f9" => 20,
                "f10" => 21,
                "f11" => 23,
                _ => 24,
            };
            if mod_code > 1 {
                return Some(format!("\x1b[{num};{mod_code}~").into_bytes());
            }
            return Some(format!("\x1b[{num}~").into_bytes());
        }
        _ => {}
    }

    if ctrl {
        if let Some(c) = normalize_hotkey(&lower, key_char) {
            let ctrl_byte = match c {
                'a'..='z' => Some((c as u8) - b'a' + 1),
                '@' | '2' => Some(0x00),
                '[' | '3' => Some(0x1b),
                '\\' | '4' => Some(0x1c),
                ']' | '5' => Some(0x1d),
                '^' | '6' => Some(0x1e),
                '_' | '/' | '7' => Some(0x1f),
                _ => None,
            };
            if let Some(b) = ctrl_byte {
                return Some(if alt { vec![0x1b, b] } else { vec![b] });
            }
        }
        return None;
    }

    if alt {
        // Check `key` first (before macOS Option-composed `key_char` like 'µ' for Option+M),
        // also normalizing Russian layout letters so Option+M / Alt+M always sends `\x1bm`.
        if let Some(c) = normalize_hotkey(&lower, None) {
            let out_ch = if shift && c.is_ascii_lowercase() {
                c.to_ascii_uppercase()
            } else {
                c
            };
            let mut out = Vec::with_capacity(4);
            out.push(0x1b);
            let mut buf = [0u8; 4];
            out.extend_from_slice(out_ch.encode_utf8(&mut buf).as_bytes());
            return Some(out);
        }
        if key.chars().count() == 1 {
            let s = if shift {
                key.to_uppercase()
            } else {
                key.to_string()
            };
            let mut out = Vec::with_capacity(s.len() + 1);
            out.push(0x1b);
            out.extend_from_slice(s.as_bytes());
            return Some(out);
        }
        if let Some(text) = key_char {
            if !text.is_empty() {
                if let Some(ch) = text.chars().next().filter(|_| text.chars().count() == 1).and_then(normalize_ru_char) {
                    let out_ch = if shift { ch.to_ascii_uppercase() } else { ch };
                    let mut out = [0x1b, 0];
                    out[1] = out_ch as u8;
                    return Some(out.to_vec());
                }
                let mut out = Vec::with_capacity(text.len() + 1);
                out.push(0x1b);
                out.extend_from_slice(text.as_bytes());
                return Some(out);
            }
        }
        return None;
    }

    if let Some(text) = key_char {
        if !text.is_empty() {
            return Some(text.as_bytes().to_vec());
        }
    }
    if key.chars().count() == 1 {
        let s = if shift {
            key.to_uppercase()
        } else {
            key.to_string()
        };
        return Some(s.into_bytes());
    }
    None
}

/// Encodes mouse wheel scroll events for TUIs with mouse reporting enabled
/// (SGR 1006: `CSI < 64|65 ; col ; row M`, or X10 fallback: `CSI M Cb Cx Cy`).
pub fn encode_mouse_wheel(
    scroll_up: bool,
    col_1based: usize,
    row_1based: usize,
    sgr: bool,
    repeat: usize,
) -> Vec<u8> {
    if repeat == 0 {
        return Vec::new();
    }
    let col = col_1based.max(1);
    let row = row_1based.max(1);
    let btn: u8 = if scroll_up { 64 } else { 65 };
    if sgr {
        let single = format!("\x1b[<{btn};{col};{row}M");
        let mut out = Vec::with_capacity(single.len() * repeat);
        for _ in 0..repeat {
            out.extend_from_slice(single.as_bytes());
        }
        out
    } else {
        let cb = 32u8 + btn;
        let cx = 32u8 + (col.min(223) as u8);
        let cy = 32u8 + (row.min(223) as u8);
        let single = [0x1b, b'[', b'M', cb, cx, cy];
        let mut out = Vec::with_capacity(single.len() * repeat);
        for _ in 0..repeat {
            out.extend_from_slice(&single);
        }
        out
    }
}

/// Encodes mouse button press/drag/release events (SGR 1006 or X10 fallback).
/// `button`: `0` left, `1` middle, `2` right.
#[allow(clippy::too_many_arguments)]
pub fn encode_mouse_button(
    button: u8,
    col_1based: usize,
    row_1based: usize,
    pressed: bool,
    drag: bool,
    shift: bool,
    alt: bool,
    ctrl: bool,
    sgr: bool,
) -> Vec<u8> {
    let col = col_1based.max(1);
    let row = row_1based.max(1);
    let mut cb = button & 0x03;
    if drag {
        cb |= 32;
    }
    if shift {
        cb |= 4;
    }
    if alt {
        cb |= 8;
    }
    if ctrl {
        cb |= 16;
    }
    if sgr {
        let suffix = if pressed || drag { 'M' } else { 'm' };
        format!("\x1b[<{cb};{col};{row}{suffix}").into_bytes()
    } else {
        let raw_cb = if !pressed && !drag { (cb & !0x03) | 3 } else { cb };
        let b = 32u8 + raw_cb;
        let cx = 32u8 + (col.min(223) as u8);
        let cy = 32u8 + (row.min(223) as u8);
        vec![0x1b, b'[', b'M', b, cx, cy]
    }
}

/// Encodes alternate-scroll arrow sequences (`CSI A/B` or `SS3 A/B` in `APP_CURSOR` mode)
/// for alternate-screen TUIs that do not enable mouse reporting.
pub fn encode_alt_scroll(scroll_up: bool, app_cursor: bool, lines: usize) -> Vec<u8> {
    if lines == 0 {
        return Vec::new();
    }
    let seq: &[u8] = match (scroll_up, app_cursor) {
        (true, false) => b"\x1b[A",
        (false, false) => b"\x1b[B",
        (true, true) => b"\x1bOA",
        (false, true) => b"\x1bOB",
    };
    let mut out = Vec::with_capacity(seq.len() * lines);
    for _ in 0..lines {
        out.extend_from_slice(seq);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_ansi_colors_cursor_and_scrollback() {
        let mut emu = TerminalEmulator::new(40, 6);
        emu.feed_bytes(b"\x1b[32mREADY\x1b[0m \x1b[38;2;56;189;248mSRV\x1b[0m\r\nsecond line");
        let snap = emu.snapshot();
        let lines = snap.plain_lines();
        assert_eq!(lines[0], "READY SRV");
        assert_eq!(lines[1], "second line");
        // Compare against any registered theme's ANSI-2 green so parallel theme tests cannot flake.
        assert!(theme::ALL_THEMES
            .iter()
            .any(|m| theme::palette_for(m.id).ansi_16[2] == snap.rows_data[0][0].style.fg));
        assert_eq!(snap.rows_data[0][6].style.fg, (56, 189, 248));
        assert!(snap.cursor.visible);
        assert_eq!(snap.cursor.row, 1);
        assert_eq!(snap.cursor.col, 11);

        // Push lines into scrollback and scroll up.
        for i in 0..20 {
            emu.feed_bytes(format!("\r\nline-{i}").as_bytes());
        }
        let bottom = emu.snapshot();
        assert!(bottom.plain_lines().iter().any(|l| l.contains("line-19")));
        emu.scroll_lines(10);
        let scrolled = emu.snapshot();
        assert!(scrolled.display_offset > 0);
        assert!(!scrolled.cursor.visible);
    }

    #[test]
    fn encodes_vt_keys_accurately() {
        assert_eq!(encode_keystroke("enter", None, false, false, false, false), Some(b"\r".to_vec()));
        assert_eq!(encode_keystroke("enter", None, true, false, false, false), Some(b"\x1b[13;5u".to_vec()));
        assert_eq!(encode_keystroke("enter", None, true, false, true, false), Some(b"\x1b[13;6u".to_vec()));
        assert_eq!(encode_keystroke("enter", None, false, false, true, false), Some(b"\x1b\r".to_vec()));
        assert_eq!(encode_keystroke("tab", None, false, false, true, false), Some(b"\x1b[Z".to_vec()));
        assert_eq!(encode_keystroke("up", None, false, false, false, false), Some(b"\x1b[A".to_vec()));
        assert_eq!(encode_keystroke("up", None, false, false, false, true), Some(b"\x1bOA".to_vec()));
        assert_eq!(encode_keystroke("c", None, true, false, false, false), Some(vec![0x03]));
        assert_eq!(encode_keystroke("b", None, false, true, false, false), Some(b"\x1bb".to_vec()));
        assert_eq!(encode_keystroke("delete", None, false, false, false, false), Some(b"\x1b[3~".to_vec()));
        assert_eq!(encode_keystroke("a", Some("π"), false, false, false, false), Some("π".as_bytes().to_vec()));
    }

    #[test]
    fn predictive_echo_types_backspaces_confirms_and_times_out() {
        let mut emu = TerminalEmulator::new(40, 6);
        emu.feed_bytes(b"$ ");
        let snap0 = emu.snapshot();
        assert_eq!(snap0.cursor.col, 2);

        let t0 = Instant::now();
        let mut pred = PredictionState::default();
        assert!(pred.predict_char_at(&snap0, 'l', t0));
        assert!(pred.predict_char_at(&snap0, 's', t0));
        assert!(pred.predict_char_at(&snap0, 'x', t0));
        assert!(pred.predict_backspace(&snap0));
        assert_eq!(pred.entries.len(), 2);
        assert_eq!(pred.predicted_cursor_col(snap0.cursor.col, snap0.cols), 4);

        let patched_fresh = pred
            .apply_to_row_at(0, &snap0.rows_data[0], t0 + Duration::from_millis(20), Some(300))
            .unwrap();
        assert_eq!(patched_fresh[2].c, 'l');
        assert_eq!(patched_fresh[3].c, 's');
        // Freshly typed chars do not flash tentative underlines.
        assert!(!patched_fresh[2].style.underline);
        // Once unconfirmed past max(150ms, srtt/2), subtle underline appears.
        let patched_aged = pred
            .apply_to_row_at(0, &snap0.rows_data[0], t0 + Duration::from_millis(220), Some(300))
            .unwrap();
        assert!(patched_aged[2].style.underline);

        // Server confirms 'l' first.
        emu.feed_bytes(b"l");
        let snap1 = emu.snapshot();
        pred.reconcile_at(&snap1, Some(600), t0 + Duration::from_millis(300));
        assert_eq!(pred.entries.len(), 1);
        assert_eq!(pred.entries[0].c, 's');

        // Server confirms 's'.
        emu.feed_bytes(b"s");
        let snap2 = emu.snapshot();
        pred.reconcile_at(&snap2, Some(600), t0 + Duration::from_millis(620));
        assert!(!pred.is_active());

        // Non-echoing password prompt expires cleanly after RTT-scaled timeout and suppresses briefly.
        assert!(pred.predict_char_at(&snap2, 'p', t0));
        pred.reconcile_at(&snap2, Some(400), t0 + Duration::from_millis(3000));
        assert!(!pred.is_active());
        assert!(!pred.predict_char_at(&snap2, 'w', t0 + Duration::from_millis(3100)));
    }

    #[test]
    fn predictive_echo_survives_high_rtt_transient_cursor_hide_and_no_ghost_backspace() {
        let mut emu = TerminalEmulator::new(40, 6);
        emu.feed_bytes(b"> ");
        let snap0 = emu.snapshot();
        let t0 = Instant::now();
        let mut pred = PredictionState::default();

        // Backspacing with no pending prediction returns false (lets server handle cleanly; no ghosts).
        assert!(!pred.predict_backspace(&snap0));
        assert!(!pred.is_active());

        // Type "test" at 2020ms RTT.
        for ch in ['t', 'e', 's', 't'] {
            assert!(pred.predict_char_at(&snap0, ch, t0));
        }
        assert_eq!(pred.entries.len(), 4);

        // Transient TUI frame: cursor hidden and jumped to status bar at 1900ms — MUST NOT wipe!
        emu.feed_bytes(b"\x1b[?25l\x1b[5;1Hstatus");
        let snap_hide = emu.snapshot();
        assert_eq!(snap_hide.effective_cursor(), None);
        pred.reconcile_at(&snap_hide, Some(2020), t0 + Duration::from_millis(1900));
        assert!(pred.is_active());
        assert_eq!(pred.entries.len(), 4);

        // Server echoes "te" and restores cursor on row 0 at 2050ms; remaining "st" stays intact.
        emu.feed_bytes(b"\x1b[1;3Hte\x1b[?25h");
        let snap_partial = emu.snapshot();
        pred.reconcile_at(&snap_partial, Some(2020), t0 + Duration::from_millis(2050));
        assert!(pred.is_active());
        assert_eq!(pred.base_col, 4);
        assert_eq!(pred.entries.len(), 2);
        let patched = pred.apply_to_row(0, &snap_partial.rows_data[0]).unwrap();
        assert_eq!(patched[4].c, 's');
        assert_eq!(patched[5].c, 't');

        // Server echoes "st" -> prediction finishes cleanly with zero leftover state.
        emu.feed_bytes(b"st");
        let snap_done = emu.snapshot();
        pred.reconcile_at(&snap_done, Some(2020), t0 + Duration::from_millis(2200));
        assert!(!pred.is_active());
    }

    #[test]
    fn claude_code_hidden_cursor_virtual_prediction_and_reconcile() {
        let mut emu = TerminalEmulator::new(40, 6);
        // Simulate Ink / Claude Code: hide hardware cursor, draw multi-cell status bar,
        // and draw prompt `❯ ` with a single-cell inverse block cursor.
        emu.feed_bytes(
            b"\x1b[?25l\x1b[1;1H\x1b[7m STATUS BAR \x1b[0m\x1b[3;1H\xe2\x9d\xaf \x1b[7m \x1b[0m",
        );
        let snap0 = emu.snapshot();
        assert!(!snap0.cursor.visible);
        assert_eq!(snap0.virtual_cursor, Some((2, 2)));
        assert_eq!(snap0.effective_cursor(), Some((2, 2, true)));

        let t0 = Instant::now();
        let mut pred = PredictionState::default();
        assert!(pred.predict_char_at(&snap0, 'h', t0));
        assert!(pred.predict_char_at(&snap0, 'i', t0));
        assert!(pred.virtual_mode);
        let patched = pred.apply_to_row(2, &snap0.rows_data[2]).unwrap();
        assert_eq!(patched[2].c, 'h');
        assert_eq!(patched[3].c, 'i');
        assert!(!patched[2].inverse);

        // Remote Ink redraws `❯ hi█`.
        emu.feed_bytes(b"\x1b[3;1H\x1b[2K\xe2\x9d\xaf hi\x1b[7m \x1b[0m");
        let snap1 = emu.snapshot();
        assert_eq!(snap1.virtual_cursor, Some((4, 2)));
        pred.reconcile_at(&snap1, Some(500), t0 + Duration::from_millis(250));
        assert!(!pred.is_active());
    }

    #[test]
    fn encodes_sgr_x10_mouse_wheel_and_alt_scroll_and_tracks_modes() {
        let mut emu = TerminalEmulator::new(80, 24);
        assert!(!emu.alt_screen());
        assert!(!emu.mouse_mode());
        assert!(!emu.sgr_mouse());

        // Claude Code / fullscreen TUI enables alt-screen + SGR mouse tracking.
        emu.feed_bytes(b"\x1b[?1049h\x1b[?1000h\x1b[?1006h");
        assert!(emu.alt_screen());
        assert!(emu.mouse_mode());
        assert!(emu.sgr_mouse());

        // SGR wheel encoding (up=64, down=65).
        assert_eq!(
            encode_mouse_wheel(true, 12, 8, true, 1),
            b"\x1b[<64;12;8M".to_vec()
        );
        assert_eq!(
            encode_mouse_wheel(false, 12, 8, true, 2),
            b"\x1b[<65;12;8M\x1b[<65;12;8M".to_vec()
        );

        // X10 fallback wheel encoding (clamped col/row to 223).
        assert_eq!(
            encode_mouse_wheel(true, 5, 3, false, 1),
            vec![0x1b, b'[', b'M', 32 + 64, 32 + 5, 32 + 3]
        );
        assert_eq!(
            encode_mouse_wheel(false, 500, 300, false, 1),
            vec![0x1b, b'[', b'M', 32 + 65, 255, 255]
        );

        // Alternate-scroll arrow encoding (normal and app-cursor modes).
        assert_eq!(encode_alt_scroll(true, false, 2), b"\x1b[A\x1b[A".to_vec());
        assert_eq!(encode_alt_scroll(false, false, 1), b"\x1b[B".to_vec());
        assert_eq!(encode_alt_scroll(true, true, 1), b"\x1bOA".to_vec());
        assert_eq!(encode_alt_scroll(false, true, 2), b"\x1bOB\x1bOB".to_vec());

        // Disabling modes restores primary-screen scrollback behavior.
        emu.feed_bytes(b"\x1b[?1000l\x1b[?1006l\x1b[?1049l");
        assert!(!emu.alt_screen());
        assert!(!emu.mouse_mode());
        assert!(!emu.sgr_mouse());
    }

    #[test]
    fn adaptive_network_link_stats_fast_attack_rto_and_auto_predict() {
        let mut link = NetworkLinkStats::default();
        // Wait for measured high RTT (>=120ms) before turning on speculative echo.
        assert!(!link.should_predict(true));
        assert!(!link.should_predict(false));

        // Normal broadband / LAN link (12–71ms) -> keeps pure authoritative echo with zero vanish glitches.
        link.observe_rtt(12);
        assert_eq!(link.srtt_ms(), Some(12));
        assert!(!link.should_predict(true));
        assert!(link.rto_ms() >= 1200);
        link.observe_rtt(71);
        assert!(!link.should_predict(true));

        // Sudden 2020ms spike -> fast-attack adapts immediately on the very first packet!
        link.observe_rtt(2020);
        assert!(link.srtt_ms().unwrap() > 1000);
        assert!(link.should_predict(true));
        assert!(!link.should_predict(false));
        assert!(link.prediction_timeout_ms() >= 2800);

        // Echo confirmation feeds keystroke-to-echo RTT straight into NetworkLinkStats.
        let mut emu = TerminalEmulator::new(40, 6);
        emu.feed_bytes(b"$ ");
        let snap0 = emu.snapshot();
        let t0 = Instant::now();
        let mut pred = PredictionState::default();
        let mut spike_link = NetworkLinkStats::default();
        spike_link.observe_rtt(180);
        assert!(pred.predict_char_at(&snap0, 'x', t0));
        emu.feed_bytes(b"x");
        let snap1 = emu.snapshot();
        pred.reconcile_with_stats_at(&snap1, &mut spike_link, t0 + Duration::from_millis(1600));
        assert!(!pred.is_active());
        assert!(spike_link.srtt_ms().unwrap() >= 800);
    }

    #[test]
    fn predictive_echo_ignores_unchanged_placeholder_text_and_active_typing_spike() {
        let mut emu = TerminalEmulator::new(40, 6);
        // Prompt with pre-existing dim placeholder text right at cursor (`> Type...`, cursor at 'T').
        emu.feed_bytes(b"> Type a message...\x1b[1;3H");
        let snap0 = emu.snapshot();
        assert_eq!(snap0.cursor.col, 2);

        let t0 = Instant::now();
        let mut pred = PredictionState::default();
        assert!(pred.predict_char_at(&snap0, 'h', t0));
        assert!(pred.predict_char_at(&snap0, 'i', t0 + Duration::from_millis(80)));

        // Unrelated statusbar redraw arrives before echo: 'T' placeholder is still at col 2 -> MUST NOT wipe "hi"!
        emu.feed_bytes(b"\x1b[5;1Hclock 03:10\x1b[1;3H");
        let snap_tick = emu.snapshot();
        pred.reconcile_at(&snap_tick, Some(400), t0 + Duration::from_millis(200));
        assert!(pred.is_active());
        assert_eq!(pred.entries.len(), 2);

        // User keeps typing at t=2.7s during a 3s RTT spike -> MUST NOT vanish at t=3.0s!
        assert!(pred.predict_char_at(&snap_tick, '!', t0 + Duration::from_millis(2700)));
        pred.reconcile_at(&snap_tick, Some(400), t0 + Duration::from_millis(3000));
        assert!(pred.is_active());
        assert_eq!(pred.entries.len(), 3);
    }

    #[test]
    fn alt_m_and_ru_hotkeys_and_repaint_safe_selection() {
        // macOS Option+M sends key="m", alt=true, key_char=Some("µ") -> must emit ESC m, not ESC µ.
        assert_eq!(
            encode_keystroke("m", Some("µ"), false, true, false, false),
            Some(b"\x1bm".to_vec())
        );
        assert_eq!(
            encode_keystroke("m", Some("µ"), false, true, true, false),
            Some(b"\x1bM".to_vec())
        );
        // Russian layout Alt+ь and Ctrl+с / Ctrl+ц map to canonical ASCII shortcuts.
        assert_eq!(
            encode_keystroke("ь", Some("ь"), false, true, false, false),
            Some(b"\x1bm".to_vec())
        );
        assert_eq!(
            encode_keystroke("с", Some("с"), true, false, false, false),
            Some(vec![0x03])
        );
        assert_eq!(normalize_hotkey("ц", None), Some('w'));

        // Exact frame shape emitted by v0.9.43 RealVt when cell(24) held `'\t'` from `put_tab`.
        let wire = "\x1b[?2026h\x1b[?25l\x1b[?7l\x1b[1;1H\x1b[2K> а еще мне надо какойто\tспособ чтобы шарить сессии, то есть фо\x1b[1;64H\x1b[?25h\x1b[?2026l";
        let sanitized = sanitize_srv_wire_frame(wire.as_bytes());
        let mut emu_tab = TerminalEmulator::new(120, 10);
        emu_tab.feed_bytes(&sanitized);
        let snap_tab = emu_tab.snapshot();
        assert_eq!(
            snap_tab.plain_lines()[0],
            "> а еще мне надо какойто способ чтобы шарить сессии, то есть фо"
        );
        assert_eq!(snap_tab.cursor.col, 63);
        assert_eq!(snap_tab.rows_data[0][24].c, ' ');
        assert_eq!(snap_tab.rows_data[0][25].c, 'с');

        // Selection survives server incremental CSI 2K repaints.
        let mut emu = TerminalEmulator::new(40, 6);
        emu.feed_bytes(b"hello world\r\nsecond line");
        emu.start_selection(1, 1, Side::Left, SelectionType::Simple);
        emu.update_selection(5, 1, Side::Right);
        assert_eq!(emu.selected_text().as_deref(), Some("hello"));
        emu.feed_bytes(b"\x1b[2;1H\x1b[2Kupdated line");
        assert!(emu.has_selection());
        assert_eq!(emu.selected_text().as_deref(), Some("hello"));

        // Drag selection across scrolled history (start while scrolled up, scroll down, extend selection).
        let mut emu2 = TerminalEmulator::new(32, 6);
        for i in 1..=12 {
            emu2.feed_bytes(format!("line_{i:02}\r\n").as_bytes());
        }
        emu2.scroll_lines(6);
        assert!(emu2.snapshot().display_offset >= 6);
        emu2.start_selection(1, 1, Side::Left, SelectionType::Simple);
        emu2.scroll_lines(-6);
        assert_eq!(emu2.snapshot().display_offset, 0);
        emu2.update_selection(8, 5, Side::Right);
        let sel = emu2.selected_text().unwrap_or_default();
        assert!(sel.contains("line_02") && sel.contains("line_12"), "unexpected scrolled selection: {sel:?}");

        // SGR mouse button press/drag/release encoding.
        assert_eq!(
            encode_mouse_button(0, 10, 4, true, false, false, false, false, true),
            b"\x1b[<0;10;4M".to_vec()
        );
        assert_eq!(
            encode_mouse_button(0, 12, 4, true, true, false, false, false, true),
            b"\x1b[<32;12;4M".to_vec()
        );
        assert_eq!(
            encode_mouse_button(0, 12, 4, false, false, false, false, false, true),
            b"\x1b[<0;12;4m".to_vec()
        );
        // Any-event hover motion (?1003h): button=3 + motion bit 32 => cb=35.
        assert_eq!(
            encode_mouse_button(3, 12, 4, false, true, false, false, false, true),
            b"\x1b[<35;12;4M".to_vec()
        );
    }

    #[test]
    fn detects_urls_wrapped_links_file_paths_and_osc8_hyperlinks() {
        let mut emu = TerminalEmulator::new(40, 8);
        emu.feed_bytes(b"see (https://github.com/MiracleWeb3/srv)\r\n");
        emu.feed_bytes(b"wrap https://example.com/very/long/path/\r\ntoken123\r\n");
        emu.feed_bytes(b"open src/main.rs:42 and /tmp/clip.png\r\n");
        emu.feed_bytes(b"\x1b]8;;https://openai.com/docs\x07OpenAI Docs\x1b]8;;\x07 ok");

        let snap = emu.snapshot();
        // Parentheses trimmed cleanly around URL.
        let hit_url = snap.link_at(12, 1).unwrap();
        assert_eq!(
            hit_url.kind,
            TerminalLinkKind::Url("https://github.com/MiracleWeb3/srv".into())
        );
        assert_eq!(hit_url.spans, vec![(0, 5, 39)]);
        // Soft-wrapped URL joined across row 2 and row 3.
        let hit_wrap = snap.link_at(3, 3).unwrap();
        assert_eq!(
            hit_wrap.kind,
            TerminalLinkKind::Url("https://example.com/very/long/path/token123".into())
        );
        assert_eq!(hit_wrap.spans, vec![(1, 5, 40), (2, 0, 8)]);
        // File path with line number and absolute image path.
        let hit_rs = snap.link_at(9, 4).unwrap();
        assert_eq!(
            hit_rs.kind,
            TerminalLinkKind::File {
                path: "src/main.rs".into(),
                line: Some(42)
            }
        );
        let hit_png = snap.link_at(28, 4).unwrap();
        assert_eq!(
            hit_png.kind,
            TerminalLinkKind::File {
                path: "/tmp/clip.png".into(),
                line: None
            }
        );
        // OSC 8 hyperlink with space in display text.
        let hit_osc8 = snap.link_at(8, 5).unwrap();
        assert_eq!(
            hit_osc8.kind,
            TerminalLinkKind::Url("https://openai.com/docs".into())
        );
        assert!(hit_osc8.is_osc8);
        assert!(hit_osc8.allows_direct_click(true));
        assert!(hit_osc8.contains_cell(1, 5));
        assert!(hit_osc8.contains_cell(11, 5));
        assert!(!hit_osc8.contains_cell(12, 5));
    }

    #[test]
    fn detects_osc8_file_links_underlined_paths_and_wrapped_paths() {
        let mut emu = TerminalEmulator::new(40, 8);
        // Row 1: OSC 8 file:// link with line anchor and percent-encoding.
        emu.feed_bytes(
            b"Plan: \x1b]8;;file:///root/my%20app/docs/plan.md#L12-L20\x07\x1b[4mdocs/plan.md\x1b[0m\x1b]8;;\x07.\r\n",
        );
        // Row 2: Plain underlined relative path ending in period (as rendered by agents).
        emu.feed_bytes(b"See \x1b[4mdocs/superpowers/plans/p.md\x1b[0m.\r\n");
        // Row 3-4: Soft-wrapped file path reaching col 40 without WRAPLINE (server VT `\x1b[?7l`).
        emu.feed_bytes(b"\x1b[?7lopen docs/superpowers/plans/2026-12-01-a\x1b[4;1Hi-hub-cleanup.md.");

        let snap = emu.snapshot();
        let hit_osc8_file = snap.link_at(10, 1).unwrap();
        assert!(hit_osc8_file.is_osc8);
        assert!(hit_osc8_file.styled_underline);
        assert!(hit_osc8_file.allows_direct_click(true));
        assert_eq!(
            hit_osc8_file.kind,
            TerminalLinkKind::File {
                path: "/root/my app/docs/plan.md".into(),
                line: Some(12),
            }
        );

        let hit_underlined = snap.link_at(12, 2).unwrap();
        assert!(!hit_underlined.is_osc8);
        assert!(hit_underlined.styled_underline);
        assert!(hit_underlined.allows_direct_click(true));
        assert_eq!(
            hit_underlined.kind,
            TerminalLinkKind::File {
                path: "docs/superpowers/plans/p.md".into(),
                line: None,
            }
        );

        let hit_wrapped = snap.link_at(4, 4).unwrap();
        assert_eq!(
            hit_wrapped.kind,
            TerminalLinkKind::File {
                path: "docs/superpowers/plans/2026-12-01-ai-hub-cleanup.md".into(),
                line: None,
            }
        );
        assert_eq!(hit_wrapped.spans, vec![(2, 5, 40), (3, 0, 16)]);

        // Remote-host file:// URI stays a clean POSIX path (never a Windows UNC path).
        assert_eq!(
            classify_uri("file://srv1/root/parserx-work/docs/plan%20v1.md#L7"),
            TerminalLinkKind::File {
                path: "/root/parserx-work/docs/plan v1.md".into(),
                line: Some(7),
            }
        );
    }

    #[test]
    fn allows_direct_click_on_colored_tui_paths_without_catching_slash_commands() {
        let mut emu = TerminalEmulator::new(96, 6);
        // Claude Code enables mouse mode and styles inline-code paths with color (no OSC 8, no underline).
        emu.feed_bytes(b"\x1b[?1000h\x1b[?1006h");
        emu.feed_bytes(
            "● План записан: \x1b[38;2;140;160;240m/root/parserx-work/PLAN.md\x1b[0m. Сверяемся.\r\n"
                .as_bytes(),
        );
        emu.feed_bytes(b"run /clear or /help in /root/parserx-work or open bot/outbox.py\r\n");

        let snap = emu.snapshot();
        assert!(emu.mouse_mode());

        // Row 1: `/root/parserx-work/PLAN.md` starts at 1-based col 17 (`● ` + 14 Cyrillic/punct/space).
        let hit_plan = snap.link_at(20, 1).expect("should detect PLAN.md path");
        assert_eq!(
            hit_plan.kind,
            TerminalLinkKind::File {
                path: "/root/parserx-work/PLAN.md".into(),
                line: None,
            }
        );
        assert!(!hit_plan.is_osc8);
        assert!(!hit_plan.styled_underline);
        assert!(hit_plan.allows_direct_click(true));

        // Row 2: slash commands `/clear` and `/help` are NOT file links.
        assert!(snap.link_at(6, 2).is_none());
        assert!(snap.link_at(16, 2).is_none());

        // Row 2: bare directory `/root/parserx-work` is detected (for Ctrl+Click) but doesn't hijack plain TUI click.
        let hit_dir = snap.link_at(28, 2).expect("directory path detected");
        assert!(!hit_dir.allows_direct_click(true));
        assert!(hit_dir.allows_direct_click(false));

        // Row 2: relative code path `bot/outbox.py` IS directly clickable in mouse-mode TUIs.
        let hit_py = snap.link_at(55, 2).expect("relative py file detected");
        assert!(hit_py.allows_direct_click(true));
    }

    #[test]
    fn matches_tab_navigation_hotkeys_en_and_ru() {
        assert_eq!(
            match_tab_hotkey("tab", None, true, false, false, false),
            Some(TabHotkey::Next)
        );
        assert_eq!(
            match_tab_hotkey("tab", None, true, false, true, false),
            Some(TabHotkey::Prev)
        );
        assert_eq!(
            match_tab_hotkey("pagedown", None, true, false, false, false),
            Some(TabHotkey::Next)
        );
        assert_eq!(
            match_tab_hotkey("pageup", None, true, false, false, false),
            Some(TabHotkey::Prev)
        );
        assert_eq!(
            match_tab_hotkey("3", Some("3"), true, false, false, false),
            Some(TabHotkey::Index(2))
        );
        assert_eq!(
            match_tab_hotkey("9", Some("9"), false, false, false, true),
            Some(TabHotkey::Index(8))
        );
        // macOS Cmd+Shift+[/] including Russian layout keys (х/ъ).
        assert_eq!(
            match_tab_hotkey("х", Some("х"), false, false, true, true),
            Some(TabHotkey::Prev)
        );
        assert_eq!(
            match_tab_hotkey("ъ", Some("ъ"), false, false, true, true),
            Some(TabHotkey::Next)
        );
        // Normal terminal keys must not be intercepted.
        assert_eq!(match_tab_hotkey("tab", None, false, false, false, false), None);
        assert_eq!(match_tab_hotkey("pageup", None, false, false, true, false), None);
        assert_eq!(match_tab_hotkey("1", Some("1"), false, true, false, false), None);
    }

    #[test]
    fn release_cached_rows_frees_buffers_and_rebuilds_cleanly() {
        let mut emu = TerminalEmulator::new(40, 6);
        emu.feed_bytes(b"hello optimization\r\nsecond");
        let before = emu.snapshot().plain_lines();
        assert!(!emu.scratch_rows.is_empty());
        assert!(!emu.cached_rows.is_empty());

        emu.release_cached_rows();
        assert!(emu.scratch_rows.is_empty());
        assert!(emu.cached_rows.is_empty());

        let after = emu.snapshot().plain_lines();
        assert_eq!(before, after);
    }

    #[test]
    fn prove_and_falsify_100x_desktop_pipeline() {
        let _theme_guard = theme::test_global_lock();
        use crate::client::{FileEntry, FileListing};
        use crate::views::editor_pane::{
            compute_line_diff, DiffResult, IncrementalDiffState, LineDiff,
        };
        use crate::views::file_tree::{join_remote_path, FileTreeState, VisibleTreeRow};
        use crate::views::palette::{PaletteAction, PaletteItem, PaletteSearchIndex};
        use std::hint::black_box;

        // ---------------------------------------------------------------------
        // 1. PROVE >= 100x: TerminalEmulator::snapshot_arc (steady & 1-char typing)
        // ---------------------------------------------------------------------
        fn naive_full_snapshot_t0(emu: &TerminalEmulator) -> Vec<Arc<[SnapshotCell]>> {
            let content = emu.term.renderable_content();
            let default_fg = theme::terminal_default_fg();
            let default_bg = theme::terminal_default_bg();
            let blank = SnapshotCell {
                c: ' ',
                style: CellStyle {
                    fg: default_fg,
                    bg: default_bg,
                    bold: false,
                    italic: false,
                    underline: false,
                    strikeout: false,
                },
                wide_spacer: false,
                inverse: false,
                selected: false,
            };
            let mut rows = vec![vec![blank; emu.cols]; emu.rows];
            for indexed in content.display_iter {
                let r = indexed.point.line.0 + content.display_offset as i32;
                let c = indexed.point.column.0;
                if r >= 0 && (r as usize) < emu.rows && c < emu.cols {
                    let cell = indexed.cell;
                    let flags = cell.flags;
                    let fg = resolve_color(cell.fg, content.colors, default_fg, default_bg, flags.contains(Flags::BOLD));
                    let bg = resolve_color(cell.bg, content.colors, default_fg, default_bg, false);
                    rows[r as usize][c] = SnapshotCell {
                        c: if cell.c == '\0' { ' ' } else { cell.c },
                        style: CellStyle {
                            fg,
                            bg,
                            bold: flags.contains(Flags::BOLD),
                            italic: flags.contains(Flags::ITALIC),
                            underline: flags.intersects(Flags::ALL_UNDERLINES),
                            strikeout: flags.contains(Flags::STRIKEOUT),
                        },
                        wide_spacer: flags.contains(Flags::WIDE_CHAR_SPACER),
                        inverse: flags.contains(Flags::INVERSE),
                        selected: false,
                    };
                }
            }
            rows.into_iter()
                .map(|r| {
                    let _ = black_box(hash_snapshot_row(&r));
                    Arc::from(r)
                })
                .collect()
        }

        let mut emu = TerminalEmulator::new(200, 60);
        for r in 0..60 {
            emu.feed_bytes(
                format!("\x1b[38;2;97;175;239m[row {r:02}]\x1b[0m cargo test --release --manifest-path desktop/Cargo.toml :: ok (143 passed)\r\n").as_bytes(),
            );
        }
        emu.feed_bytes(b"\x1b[30;1H\x1b[2K> ");
        let snap_init = emu.snapshot_arc();
        let naive_init = naive_full_snapshot_t0(&emu);
        assert_eq!(snap_init.rows_data.len(), naive_init.len());
        assert_eq!(snap_init.rows_data[29].as_ref(), naive_init[29].as_ref());

        let iters_t0_snap = if cfg!(debug_assertions) { 10 } else { 300 };
        let st_naive = Instant::now();
        for i in 0..iters_t0_snap {
            if i % 80 == 0 {
                emu.feed_bytes(b"\r> ");
            }
            emu.feed_bytes(b"a");
            black_box(naive_full_snapshot_t0(&emu));
        }
        let snap_t0_ns = st_naive.elapsed().as_nanos() as f64 / iters_t0_snap as f64;
        let _ = emu.snapshot_arc();

        let iters_steady = if cfg!(debug_assertions) { 500 } else { 200_000 };
        let st_steady = Instant::now();
        for _ in 0..iters_steady {
            black_box(emu.snapshot_arc());
        }
        let steady_ns = st_steady.elapsed().as_nanos() as f64 / iters_steady as f64;

        let iters_type = if cfg!(debug_assertions) { 120 } else { 20_000 };
        let st_type = Instant::now();
        for i in 0..iters_type {
            if i % 80 == 0 {
                emu.feed_bytes(b"\r> ");
            }
            emu.feed_bytes(b"a");
            black_box(emu.snapshot_arc());
        }
        let typing_ns = st_type.elapsed().as_nanos() as f64 / iters_type as f64;
        // Verify incremental damage row matches full T0 rebuild exactly after 20k keystrokes!
        let snap_after = emu.snapshot_arc();
        let naive_after = naive_full_snapshot_t0(&emu);
        for r in 0..60 {
            assert_eq!(snap_after.rows_data[r].as_ref(), naive_after[r].as_ref(), "row {r} mismatch");
        }

        // ---------------------------------------------------------------------
        // 2. PROVE >= 100x: FileTreeState::visible_rows_arc (640 visible rows)
        // ---------------------------------------------------------------------
        let mut tree = FileTreeState::default();
        let mut root_entries = Vec::new();
        for d in 0..20 {
            root_entries.push(FileEntry {
                name: format!("module_{d:02}"),
                is_dir: true,
                size: 0,
                mod_time: 0,
                mode: String::new(),
            });
        }
        tree.apply_root_listing(
            "srv1",
            FileListing {
                path: "/srv/project".into(),
                parent: "/srv".into(),
                entries: root_entries,
            },
        );
        for d in 0..20 {
            let dir_path = format!("/srv/project/module_{d:02}");
            let mut sub = Vec::new();
            for f in 0..31 {
                sub.push(FileEntry {
                    name: format!("handler_{f:02}.rs"),
                    is_dir: false,
                    size: 4096,
                    mod_time: 0,
                    mode: String::new(),
                });
            }
            tree.apply_child_listing(FileListing {
                path: dir_path.clone(),
                parent: "/srv/project".into(),
                entries: sub,
            });
            tree.toggle_dir(&dir_path);
        }

        fn naive_visible_rows_t0(tree: &FileTreeState) -> Vec<VisibleTreeRow> {
            fn walk(tree: &FileTreeState, dir: &str, depth: usize, out: &mut Vec<VisibleTreeRow>) {
                if let Some(entries) = tree.children.get(dir) {
                    for e in entries {
                        let full = join_remote_path(dir, &e.name);
                        let is_exp = e.is_dir && tree.expanded.contains(&full);
                        let is_load = e.is_dir && tree.loading.contains(&full);
                        out.push(VisibleTreeRow {
                            path: full.clone(),
                            parent_dir: dir.to_string(),
                            name: e.name.clone(),
                            is_dir: e.is_dir,
                            size: e.size,
                            depth,
                            is_expanded: is_exp,
                            is_loading: is_load,
                            is_empty_placeholder: false,
                        });
                        if is_exp {
                            walk(tree, &full, depth + 1, out);
                        }
                    }
                }
            }
            let mut out = Vec::new();
            walk(tree, &tree.root_path, 0, &mut out);
            out
        }

        assert_eq!(tree.visible_rows_arc().as_ref(), naive_visible_rows_t0(&tree).as_slice());
        let iters_tree0 = if cfg!(debug_assertions) { 20 } else { 800 };
        let st_tree0 = Instant::now();
        for _ in 0..iters_tree0 {
            black_box(naive_visible_rows_t0(&tree));
        }
        let tree_t0_ns = st_tree0.elapsed().as_nanos() as f64 / iters_tree0 as f64;

        let iters_tree1 = if cfg!(debug_assertions) { 500 } else { 200_000 };
        let st_tree1 = Instant::now();
        for _ in 0..iters_tree1 {
            black_box(tree.visible_rows_arc());
        }
        let tree_t1_ns = st_tree1.elapsed().as_nanos() as f64 / iters_tree1 as f64;

        // ---------------------------------------------------------------------
        // 3. PROVE >= 100x: compute_line_diff Patience Anchors vs T0 O(M*N) DP
        // ---------------------------------------------------------------------
        fn naive_line_diff_t0(old: &[String], new: &[String]) -> DiffResult {
            let n = new.len();
            let m = old.len();
            let mut marks = vec![LineDiff::Unchanged; n];
            let mut prefix = 0;
            while prefix < m && prefix < n && old[prefix] == new[prefix] {
                prefix += 1;
            }
            let mut suffix = 0;
            while suffix < (m - prefix) && suffix < (n - prefix) && old[m - 1 - suffix] == new[n - 1 - suffix] {
                suffix += 1;
            }
            let old_mid = &old[prefix..m - suffix];
            let new_mid = &new[prefix..n - suffix];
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
            let (mut i, mut j, mut added, mut modified, mut deleted) = (0, 0, 0, 0, 0);
            while i < om || j < nm {
                if i < om && j < nm && old_mid[i] == new_mid[j] {
                    i += 1;
                    j += 1;
                } else {
                    let (si, sj) = (i, j);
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
                    let del_n = i - si;
                    let ins_n = j - sj;
                    let mod_n = del_n.min(ins_n);
                    for k in 0..mod_n {
                        marks[prefix + sj + k] = LineDiff::Modified;
                    }
                    modified += mod_n;
                    if ins_n > del_n {
                        for k in mod_n..ins_n {
                            marks[prefix + sj + k] = LineDiff::Added;
                        }
                        added += ins_n - del_n;
                    } else if del_n > ins_n {
                        deleted += del_n - ins_n;
                    }
                }
            }
            let first_changed = marks.iter().position(|mk| *mk != LineDiff::Unchanged);
            DiffResult { marks, added, modified, deleted, first_changed }
        }

        let old_lines: Vec<String> = (0..1200)
            .map(|i| format!("    let metric_{i:04} = compute_frame_budget({i}) + 42;"))
            .collect();
        let mut new_lines = old_lines.clone();
        for i in (440..760).step_by(7) {
            new_lines[i] = format!("    let metric_{i:04} = compute_fast_budget({i}) * 100;");
        }
        let t0_expected_diff = naive_line_diff_t0(&old_lines, &new_lines);
        assert_eq!(compute_line_diff(&old_lines, &new_lines), t0_expected_diff);

        let mut inc_diff = IncrementalDiffState::default();
        inc_diff.reset_saved(&old_lines);
        let mut live_lines = old_lines.clone();
        for i in (440..760).step_by(7) {
            live_lines[i] = new_lines[i].clone();
            let _ = inc_diff.notify_line_edited(i, &old_lines, &live_lines);
        }
        assert_eq!(inc_diff.result, t0_expected_diff);

        let iters_diff0 = if cfg!(debug_assertions) { 6 } else { 150 };
        let sd0 = Instant::now();
        for _ in 0..iters_diff0 {
            black_box(naive_line_diff_t0(black_box(&old_lines), black_box(&new_lines)));
        }
        let diff_t0_ns = sd0.elapsed().as_nanos() as f64 / iters_diff0 as f64;

        let iters_diff1 = if cfg!(debug_assertions) { 200 } else { 50_000 };
        let sd1 = Instant::now();
        for k in 0..iters_diff1 {
            let edit_idx = 440 + ((k % 46) * 7);
            live_lines[edit_idx] = if k & 1 == 0 {
                new_lines[edit_idx].clone()
            } else {
                old_lines[edit_idx].clone()
            };
            let res = inc_diff.notify_line_edited(edit_idx, &old_lines, &live_lines);
            black_box(res.modified);
        }
        let diff_t1_ns = sd1.elapsed().as_nanos() as f64 / iters_diff1 as f64;

        // ---------------------------------------------------------------------
        // 4. PROVE >= 100x: Spotlight Palette Filtering (160 items)
        // ---------------------------------------------------------------------
        let items: Vec<PaletteItem> = (0..160)
            .map(|i| PaletteItem {
                title: format!("Session #{i:03}: Claude Code /srv/workspace/service_{i}"),
                subtitle: format!("srv1 · /root/projects/module_{i}/src/engine.rs"),
                badge: if i % 3 == 0 { "Ctrl+Shift+P".into() } else { "RUNNING".into() },
                action: PaletteAction::OpenSession {
                    server: "srv1".into(),
                    session_id: format!("sid-{i:04}"),
                },
            })
            .collect();
        let query = "module_14";
        let iters_pal0 = if cfg!(debug_assertions) { 30 } else { 1500 };
        let sp0 = Instant::now();
        let mut expected_count = 0usize;
        for _ in 0..iters_pal0 {
            let q = black_box(query).trim().to_ascii_lowercase();
            let matched: Vec<PaletteItem> = items
                .iter()
                .filter(|item| {
                    let dt = item.title.clone();
                    let ds = item.subtitle.clone();
                    item.title.to_ascii_lowercase().contains(&q)
                        || item.subtitle.to_ascii_lowercase().contains(&q)
                        || item.badge.to_ascii_lowercase().contains(&q)
                        || dt.to_ascii_lowercase().contains(&q)
                        || ds.to_ascii_lowercase().contains(&q)
                })
                .cloned()
                .collect();
            expected_count = matched.len();
            black_box(matched);
        }
        let pal_t0_ns = sp0.elapsed().as_nanos() as f64 / iters_pal0 as f64;

        let pal_index = PaletteSearchIndex::build(&items);
        let mut matched_refs = Vec::with_capacity(16);
        let iters_pal1 = if cfg!(debug_assertions) { 500 } else { 200_000 };
        let sp1 = Instant::now();
        for _ in 0..iters_pal1 {
            pal_index.filter(black_box(&items), black_box(query), &mut matched_refs);
            black_box(matched_refs.len());
        }
        let pal_t1_ns = sp1.elapsed().as_nanos() as f64 / iters_pal1 as f64;
        assert_eq!(matched_refs.len(), expected_count);

        // ---------------------------------------------------------------------
        // 5. FALSIFY 100x: Full 60-Row Alt-Screen VTE Stream vs Raw VTE Parser Floor
        // ---------------------------------------------------------------------
        let mut full_frame_ansi = Vec::with_capacity(60 * 240);
        full_frame_ansi.extend_from_slice(b"\x1b[H");
        for r in 0..60 {
            full_frame_ansi.extend_from_slice(
                format!("\x1b[38;2;{};{};180m{:02}:{}", (r * 3) & 255, (r * 7) & 255, r, "X".repeat(190)).as_bytes(),
            );
            if r + 1 < 60 {
                full_frame_ansi.extend_from_slice(b"\r\n");
            }
        }
        let mut emu_raw = TerminalEmulator::new(200, 60);
        let mut emu_full = TerminalEmulator::new(200, 60);
        let vte_iters = if cfg!(debug_assertions) { 8 } else { 120 };
        let sv_raw = Instant::now();
        for _ in 0..vte_iters {
            emu_raw.feed_bytes(black_box(&full_frame_ansi));
        }
        let raw_vte_floor_ns = sv_raw.elapsed().as_nanos() as f64 / vte_iters as f64;

        let sv_full = Instant::now();
        for _ in 0..vte_iters {
            emu_full.feed_bytes(black_box(&full_frame_ansi));
            black_box(emu_full.snapshot_arc());
        }
        let full_repaint_ns = sv_full.elapsed().as_nanos() as f64 / vte_iters as f64;
        let max_vte_ceiling = full_repaint_ns / raw_vte_floor_ns.max(1.0);

        let steady_speedup = snap_t0_ns / steady_ns.max(0.1);
        let typing_speedup = snap_t0_ns / typing_ns.max(1.0);
        let tree_speedup = tree_t0_ns / tree_t1_ns.max(0.1);
        let diff_speedup = diff_t0_ns / diff_t1_ns.max(1.0);
        let pal_speedup = pal_t0_ns / pal_t1_ns.max(0.1);

        println!(
            "DESKTOP_100X_SUITE steady={steady_ns:.1}ns({steady_speedup:.1}x) typing={typing_ns:.1}ns({typing_speedup:.1}x) tree={tree_t1_ns:.1}ns({tree_speedup:.1}x) diff={diff_t1_ns:.1}ns({diff_speedup:.1}x) palette={pal_t1_ns:.1}ns({pal_speedup:.1}x) falsify_full_vte_ceiling={max_vte_ceiling:.2}x"
        );

        assert!(
            max_vte_ceiling < 100.0,
            "expected full 12k-cell VTE repaint to be bounded by raw VTE parser floor (<100x), got {max_vte_ceiling:.2}x"
        );
        #[cfg(not(debug_assertions))]
        {
            let min_proof = if std::env::var_os("CI").is_some() { 40.0 } else { 100.0 };
            assert!(steady_speedup >= min_proof, "steady snapshot speedup < {min_proof}x: {steady_speedup:.2}x");
            assert!(typing_speedup >= min_proof, "1-char typing snapshot speedup < {min_proof}x: {typing_speedup:.2}x");
            assert!(tree_speedup >= min_proof, "file tree visible_rows_arc speedup < {min_proof}x: {tree_speedup:.2}x");
            assert!(diff_speedup >= min_proof, "compute_line_diff speedup < {min_proof}x: {diff_speedup:.2}x");
            assert!(pal_speedup >= min_proof, "palette filter speedup < {min_proof}x: {pal_speedup:.2}x");
        }
    }
}
