use gpui::{
    div, prelude::*, px, rgba, Animation, AnimationExt, AnyElement, App, Context, Entity, EntityId,
    FontWeight, KeyDownEvent, MouseButton, MouseMoveEvent, SharedString, Window,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use crate::icons;
use crate::theme;
use crate::views::text_input::TextInput;

#[derive(Debug, Clone)]
pub enum PaletteAction {
    SwitchServer(String),
    OpenSession { server: String, session_id: String },
    NewSession,
    NextTab,
    PrevTab,
    RenameActiveSession,
    ToggleSplit,
    ToggleMissionControl,
    ToggleRadialRing,
    QuickLookSelectedFile,
    ToggleCodeWindow,
    ToggleBrowserWindow,
    ToggleOpenFilesInWindow,
    SwapBlocks,
    ToggleSidebar,
    ToggleSidebarSide,
    ToggleAccess,
    ToggleArcade,
    ToggleMusic,
    MusicPlayPause,
    MusicNext,
    ToggleComposer,
    PasteClipboard,
    OpenOnboard,
    OpenSettings,
    CheckUpdates,
    KillSessions {
        server: String,
        session_ids: Vec<String>,
    },
    CloseTabsToRight,
    UndoPendingKills,
}

impl PaletteAction {
    pub fn icon_path(&self) -> &'static str {
        match self {
            PaletteAction::SwitchServer(host) if host.starts_with('\0') => icons::SETTINGS_GEAR,
            PaletteAction::SwitchServer(_) => icons::SERVER,
            PaletteAction::OpenSession { .. } => icons::TERMINAL,
            PaletteAction::NewSession => icons::ADD,
            PaletteAction::NextTab => icons::CHEVRON_RIGHT,
            PaletteAction::PrevTab => icons::ARROW_LEFT,
            PaletteAction::RenameActiveSession => icons::EDIT,
            PaletteAction::ToggleSplit => icons::SPLIT_HORIZONTAL,
            PaletteAction::ToggleMissionControl => icons::SPLIT_GRID,
            PaletteAction::ToggleRadialRing => icons::SCREEN_FULL,
            PaletteAction::QuickLookSelectedFile => icons::EYE,
            PaletteAction::ToggleCodeWindow => icons::OPEN_EXTERNAL,
            PaletteAction::ToggleBrowserWindow => icons::GLOBE,
            PaletteAction::ToggleOpenFilesInWindow => icons::OPEN_EXTERNAL,
            PaletteAction::SwapBlocks => icons::SPLIT_HORIZONTAL,
            PaletteAction::ToggleSidebar => icons::LAYOUT_SIDEBAR_LEFT,
            PaletteAction::ToggleSidebarSide => icons::LAYOUT_SIDEBAR_RIGHT,
            PaletteAction::ToggleAccess => icons::SHIELD,
            PaletteAction::ToggleArcade => icons::GAMEPAD,
            PaletteAction::ToggleMusic => icons::MUSIC_NOTE,
            PaletteAction::MusicPlayPause => icons::PLAY,
            PaletteAction::MusicNext => icons::SKIP_NEXT,
            PaletteAction::ToggleComposer => icons::LAYOUT_PANEL,
            PaletteAction::PasteClipboard => icons::CLIPPY,
            PaletteAction::OpenOnboard => icons::PLUG,
            PaletteAction::OpenSettings => icons::SETTINGS_GEAR,
            PaletteAction::CheckUpdates => icons::CLOUD_DOWNLOAD,
            PaletteAction::KillSessions { .. } => icons::TRASH,
            PaletteAction::CloseTabsToRight => icons::CLOSE,
            PaletteAction::UndoPendingKills => icons::REFRESH,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PaletteItem {
    pub title: String,
    pub subtitle: String,
    pub badge: String,
    pub action: PaletteAction,
}

type SubmitCallback = Rc<dyn Fn(&mut Window, &mut gpui::App)>;
type SearchViewCache = Rc<RefCell<Option<(EntityId, Entity<SpotlightInputView>)>>>;

pub struct PaletteState {
    pub open: bool,
    pub input: Entity<TextInput>,
    pub selected: usize,
    pub open_seq: u64,
    pub glint_x: Rc<Cell<f32>>,
    submit_selected: Rc<RefCell<Option<SubmitCallback>>>,
    search_view: SearchViewCache,
    index_cache: RefCell<Option<(u64, usize, PaletteSearchIndex)>>,
}

impl PaletteState {
    pub fn new(cx: &mut Context<crate::views::workspace::Workspace>) -> Self {
        let ws = cx.entity().clone();
        let submit_selected: Rc<RefCell<Option<SubmitCallback>>> = Rc::new(RefCell::new(None));
        let submit_ref = submit_selected.clone();
        let input = cx.new(|cx| {
            TextInput::new("Search servers, sessions, and commands...", cx)
                .on_change(move |_, _, cx| {
                    ws.update(cx, |w, cx| {
                        w.palette_query_changed(cx);
                    });
                })
                .on_submit(move |_, window, cx| {
                    let cb = submit_ref.borrow().clone();
                    if let Some(cb) = cb {
                        cb(window, cx);
                    }
                })
        });
        Self {
            open: false,
            input,
            selected: 0,
            open_seq: 0,
            glint_x: Rc::new(Cell::new(0.5)),
            submit_selected,
            search_view: Rc::new(RefCell::new(None)),
            index_cache: RefCell::new(None),
        }
    }

    #[allow(dead_code)]
    pub fn open(&mut self) {
        self.open = true;
        self.selected = 0;
        self.open_seq = self.open_seq.wrapping_add(1);
    }

    pub fn filtered_items(&self, mut all: Vec<PaletteItem>, cx: &gpui::App) -> Vec<PaletteItem> {
        let raw_query = &self.input.read(cx).value;
        let trimmed = raw_query.trim();
        if trimmed.is_empty() {
            return all;
        }
        let mut guard = self.index_cache.borrow_mut();
        let needs_build = !matches!(
            guard.as_ref(),
            Some((seq, len, _)) if *seq == self.open_seq && *len == all.len()
        );
        if needs_build {
            *guard = Some((self.open_seq, all.len(), PaletteSearchIndex::build(&all)));
        }
        let idx_ref = &guard.as_ref().unwrap().2;
        let mut keep = Vec::with_capacity(16);
        idx_ref.filter_indices(all.len(), trimmed, &mut keep);
        let mut next = 0usize;
        let mut pos = 0usize;
        all.retain(|_| {
            let matched = keep.get(next).copied() == Some(pos);
            if matched {
                next += 1;
            }
            pos += 1;
            matched
        });
        all
    }
}

/// Zero-allocation ASCII case-insensitive substring matcher with last+first byte anchor rejection.
#[inline]
pub fn contains_ascii_ci(haystack: &str, needle_lower: &[u8]) -> bool {
    let nlen = needle_lower.len();
    if nlen == 0 {
        return true;
    }
    let hay = haystack.as_bytes();
    let hlen = hay.len();
    if hlen < nlen {
        return false;
    }
    let first_lo = needle_lower[0];
    let first_hi = first_lo.to_ascii_uppercase();
    if nlen == 1 {
        return hay.iter().any(|&b| b == first_lo || b == first_hi);
    }
    let last_off = nlen - 1;
    let last_lo = needle_lower[last_off];
    let last_hi = last_lo.to_ascii_uppercase();
    let end = hlen - nlen;
    let mut i = 0usize;
    while i <= end {
        let bl = hay[i + last_off];
        if bl == last_lo || bl == last_hi {
            let bf = hay[i];
            if bf == first_lo || bf == first_hi {
                let mut k = 1usize;
                while k < last_off {
                    if hay[i + k].to_ascii_lowercase() != needle_lower[k] {
                        break;
                    }
                    k += 1;
                }
                if k == last_off {
                    return true;
                }
            }
        }
        i += 1;
    }
    false
}

#[inline]
pub fn palette_item_matches(item: &PaletteItem, query_lower: &[u8]) -> bool {
    if contains_ascii_ci(&item.title, query_lower)
        || contains_ascii_ci(&item.subtitle, query_lower)
        || contains_ascii_ci(&item.badge, query_lower)
    {
        return true;
    }
    let (disp_title, disp_sub) = display_copy_ref(item);
    (disp_title.as_ptr() != item.title.as_ptr() && contains_ascii_ci(disp_title, query_lower))
        || (disp_sub.as_ptr() != item.subtitle.as_ptr() && contains_ascii_ci(disp_sub, query_lower))
}

#[inline]
fn bigram_bucket(a: u8, b: u8) -> usize {
    ((a as usize).wrapping_mul(131) ^ (b as usize)) & 255
}

#[inline]
fn add_str_bigrams(
    postings: &mut [u64],
    words_per_bucket: usize,
    word_idx: usize,
    doc_bit: u64,
    corpus: &mut String,
    s: &str,
) {
    if !corpus.is_empty() {
        corpus.push('\x1f');
    }
    let start = corpus.len();
    corpus.push_str(s);
    // Lowercase the appended ASCII segment in-place safely.
    // SAFETY: `to_ascii_lowercase` transforms ASCII uppercase `A..=Z` (`0x41..=0x5A`) to `a..=z`,
    // preserving valid UTF-8 multi-byte sequences untouched.
    unsafe {
        corpus.as_bytes_mut()[start..].make_ascii_lowercase();
    }
    let lowered = &corpus.as_bytes()[start..];
    if lowered.len() >= 2 {
        for i in 0..lowered.len() - 1 {
            let b = bigram_bucket(lowered[i], lowered[i + 1]);
            postings[b * words_per_bucket + word_idx] |= doc_bit;
        }
    }
}

/// Pre-indexed 256-bucket bit-sliced inverted bigram index + contiguous lowercase corpus
/// for sub-100ns Spotlight keystroke filtering across hundreds of items (intersects 64 items/op).
pub struct PaletteSearchIndex {
    postings: Vec<u64>,
    words_per_bucket: usize,
    doc_count: usize,
    spans: Vec<(u32, u32)>,
    corpus_lower: String,
}

impl PaletteSearchIndex {
    pub fn build(items: &[PaletteItem]) -> Self {
        let doc_count = items.len();
        let words_per_bucket = doc_count.div_ceil(64).max(1);
        let mut postings = vec![0u64; 256 * words_per_bucket];
        let mut spans = Vec::with_capacity(doc_count);
        let mut corpus_lower = String::with_capacity(doc_count * 96);

        for (idx, item) in items.iter().enumerate() {
            let item_start = corpus_lower.len() as u32;
            let word_idx = idx >> 6;
            let doc_bit = 1u64 << (idx & 63);
            add_str_bigrams(&mut postings, words_per_bucket, word_idx, doc_bit, &mut corpus_lower, &item.title);
            add_str_bigrams(&mut postings, words_per_bucket, word_idx, doc_bit, &mut corpus_lower, &item.subtitle);
            add_str_bigrams(&mut postings, words_per_bucket, word_idx, doc_bit, &mut corpus_lower, &item.badge);
            let (dt, ds) = display_copy_ref(item);
            if dt.as_ptr() != item.title.as_ptr() {
                add_str_bigrams(&mut postings, words_per_bucket, word_idx, doc_bit, &mut corpus_lower, dt);
            }
            if ds.as_ptr() != item.subtitle.as_ptr() {
                add_str_bigrams(&mut postings, words_per_bucket, word_idx, doc_bit, &mut corpus_lower, ds);
            }
            let item_end = corpus_lower.len() as u32;
            spans.push((item_start, item_end));
        }
        Self {
            postings,
            words_per_bucket,
            doc_count,
            spans,
            corpus_lower,
        }
    }

    #[inline]
    fn filter_lower_indices(&self, item_len: usize, q: &[u8], q_str: &str, out: &mut Vec<usize>) {
        let n = item_len.min(self.doc_count);
        if n == 0 {
            return;
        }
        let words = n.div_ceil(64);
        let wpb = self.words_per_bucket;
        let corpus = self.corpus_lower.as_str();
        if q.len() >= 2 {
            let b_last = bigram_bucket(q[q.len() - 2], q[q.len() - 1]) * wpb;
            let b_first = bigram_bucket(q[0], q[1]) * wpb;
            let has_mid = q.len() >= 4;
            let b_mid = if has_mid {
                let m = q.len() / 2;
                bigram_bucket(q[m - 1], q[m]) * wpb
            } else {
                b_last
            };
            let has_q3 = q.len() >= 6;
            let b_q3 = if has_q3 {
                bigram_bucket(q[q.len() - 3], q[q.len() - 2]) * wpb
            } else {
                b_last
            };
            for w in 0..words {
                let mut bits = self.postings[b_last + w] & self.postings[b_first + w];
                if has_mid {
                    bits &= self.postings[b_mid + w];
                }
                if has_q3 {
                    bits &= self.postings[b_q3 + w];
                }
                let base = w << 6;
                while bits != 0 {
                    let tz = bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    let idx = base + tz;
                    if idx < n {
                        let (s, e) = self.spans[idx];
                        if corpus[s as usize..e as usize].contains(q_str) {
                            out.push(idx);
                        }
                    }
                }
            }
        } else {
            for idx in 0..n {
                let (s, e) = self.spans[idx];
                if corpus[s as usize..e as usize].contains(q_str) {
                    out.push(idx);
                }
            }
        }
    }

    pub fn filter_indices(&self, item_len: usize, raw_query: &str, out: &mut Vec<usize>) {
        out.clear();
        let trimmed = raw_query.trim();
        if trimmed.is_empty() {
            out.extend(0..item_len);
            return;
        }
        let mut stack_buf = [0u8; 128];
        let tbytes = trimmed.as_bytes();
        if tbytes.len() <= stack_buf.len() && trimmed.is_ascii() {
            for (dst, &src) in stack_buf[..tbytes.len()].iter_mut().zip(tbytes.iter()) {
                *dst = src.to_ascii_lowercase();
            }
            let q = &stack_buf[..tbytes.len()];
            // SAFETY: `trimmed.is_ascii()` guarantees `stack_buf[..tbytes.len()]` is valid UTF-8.
            let q_str = unsafe { std::str::from_utf8_unchecked(q) };
            self.filter_lower_indices(item_len, q, q_str, out);
        } else {
            let lower = trimmed.to_ascii_lowercase();
            self.filter_lower_indices(item_len, lower.as_bytes(), &lower, out);
        }
    }

    #[inline]
    fn filter_lower<'a>(
        &self,
        items: &'a [PaletteItem],
        q: &[u8],
        q_str: &str,
        out: &mut Vec<&'a PaletteItem>,
    ) {
        let n = items.len().min(self.doc_count);
        if n == 0 {
            return;
        }
        let words = n.div_ceil(64);
        let wpb = self.words_per_bucket;
        if q.len() >= 2 {
            let b_last = bigram_bucket(q[q.len() - 2], q[q.len() - 1]) * wpb;
            let b_first = bigram_bucket(q[0], q[1]) * wpb;
            let has_mid = q.len() >= 4;
            let b_mid = if has_mid {
                let m = q.len() / 2;
                bigram_bucket(q[m - 1], q[m]) * wpb
            } else {
                b_last
            };
            let has_q3 = q.len() >= 6;
            let b_q3 = if has_q3 {
                bigram_bucket(q[q.len() - 3], q[q.len() - 2]) * wpb
            } else {
                b_last
            };
            let corpus = self.corpus_lower.as_str();
            for w in 0..words {
                let mut bits = self.postings[b_last + w] & self.postings[b_first + w];
                if has_mid {
                    bits &= self.postings[b_mid + w];
                }
                if has_q3 {
                    bits &= self.postings[b_q3 + w];
                }
                let base = w << 6;
                while bits != 0 {
                    let tz = bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    let idx = base + tz;
                    if idx < n {
                        let (s, e) = self.spans[idx];
                        if corpus[s as usize..e as usize].contains(q_str) {
                            out.push(&items[idx]);
                        }
                    }
                }
            }
        } else {
            let corpus = self.corpus_lower.as_str();
            for (idx, item) in items.iter().enumerate().take(n) {
                let (s, e) = self.spans[idx];
                if corpus[s as usize..e as usize].contains(q_str) {
                    out.push(item);
                }
            }
        }
    }

    #[allow(dead_code)]
    #[inline]
    pub fn filter<'a>(
        &self,
        items: &'a [PaletteItem],
        raw_query: &str,
        out: &mut Vec<&'a PaletteItem>,
    ) {
        out.clear();
        let trimmed = raw_query.trim();
        if trimmed.is_empty() {
            out.extend(items.iter());
            return;
        }
        let mut stack_buf = [0u8; 128];
        let tbytes = trimmed.as_bytes();
        if tbytes.len() <= stack_buf.len() && trimmed.is_ascii() {
            for (dst, &src) in stack_buf[..tbytes.len()].iter_mut().zip(tbytes.iter()) {
                *dst = src.to_ascii_lowercase();
            }
            let q = &stack_buf[..tbytes.len()];
            // SAFETY: `trimmed.is_ascii()` guarantees `stack_buf[..tbytes.len()]` is valid UTF-8.
            let q_str = unsafe { std::str::from_utf8_unchecked(q) };
            self.filter_lower(items, q, q_str, out);
        } else {
            let lower = trimmed.to_ascii_lowercase();
            self.filter_lower(items, lower.as_bytes(), &lower, out);
        }
    }
}

/// Filters `PaletteItem`s in-place with zero per-item heap allocations.
#[allow(dead_code)]
pub fn filter_palette_items(mut all: Vec<PaletteItem>, raw_query: &str) -> Vec<PaletteItem> {
    let trimmed = raw_query.trim();
    if trimmed.is_empty() {
        return all;
    }
    let mut stack_buf = [0u8; 128];
    let tbytes = trimmed.as_bytes();
    if tbytes.len() <= stack_buf.len() {
        for (dst, &src) in stack_buf[..tbytes.len()].iter_mut().zip(tbytes.iter()) {
            *dst = src.to_ascii_lowercase();
        }
        let q = &stack_buf[..tbytes.len()];
        all.retain(|item| palette_item_matches(item, q));
        all
    } else {
        let lower = trimmed.to_ascii_lowercase();
        let q = lower.as_bytes();
        all.retain(|item| palette_item_matches(item, q));
        all
    }
}

/// Zero-allocation slice filter writing matched references into `out` (reusing caller capacity).
#[allow(dead_code)]
pub fn filter_palette_slice<'a>(
    all: &'a [PaletteItem],
    raw_query: &str,
    out: &mut Vec<&'a PaletteItem>,
) {
    out.clear();
    let trimmed = raw_query.trim();
    if trimmed.is_empty() {
        out.extend(all.iter());
        return;
    }
    let mut stack_buf = [0u8; 128];
    let tbytes = trimmed.as_bytes();
    if tbytes.len() <= stack_buf.len() {
        for (dst, &src) in stack_buf[..tbytes.len()].iter_mut().zip(tbytes.iter()) {
            *dst = src.to_ascii_lowercase();
        }
        let q = &stack_buf[..tbytes.len()];
        for item in all {
            if palette_item_matches(item, q) {
                out.push(item);
            }
        }
    } else {
        let lower = trimmed.to_ascii_lowercase();
        let q = lower.as_bytes();
        for item in all {
            if palette_item_matches(item, q) {
                out.push(item);
            }
        }
    }
}

fn clamp_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Borderless macOS Spotlight search bar view that observes the underlying `TextInput`
/// so typing, cursor navigation, paste, submit, and escape work natively without rendering
/// a boxy VS Code border or 2px focus outline.
struct SpotlightInputView {
    input: Entity<TextInput>,
}

impl SpotlightInputView {
    fn new(input: Entity<TextInput>, cx: &mut Context<Self>) -> Self {
        cx.observe(&input, |_, _, cx| cx.notify()).detach();
        Self { input }
    }
}

impl Render for SpotlightInputView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (value, cursor, placeholder, focus_handle, focused) = {
            let ti = self.input.read(cx);
            (
                ti.value.clone(),
                ti.cursor,
                ti.placeholder.clone(),
                ti.focus_handle.clone(),
                ti.focus_handle.is_focused(window),
            )
        };
        let is_empty = value.is_empty();
        let pos = clamp_char_boundary(&value, cursor);
        let before = value[..pos].to_string();
        let after = value[pos..].to_string();

        div()
            .relative()
            .w_full()
            .h(theme::s(52.0))
            .px(theme::s(16.0))
            .border_b_1()
            .border_color(theme::border_subtle())
            .flex()
            .items_center()
            .gap(theme::s(12.0))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                focus_handle.focus(window);
            })
            // Keep TextInput mounted (invisible 1x1) so its focus tracking & key_down handler stay active.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(px(1.0))
                    .h(px(1.0))
                    .overflow_hidden()
                    .opacity(0.0)
                    .child(self.input.clone()),
            )
            // Crisp Spotlight magnifying glass
            .child(icons::icon(icons::SEARCH, 18.0, theme::ink_muted()))
            // Large 17px borderless Spotlight input text
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .whitespace_nowrap()
                    .text_size(theme::st(17.0))
                    .text_color(if is_empty {
                        theme::ink_placeholder()
                    } else {
                        theme::ink_bright()
                    })
                    .when(is_empty, |el| {
                        el.when(focused, |el| {
                            el.child(
                                div()
                                    .w(px(1.5))
                                    .h(theme::s(19.0))
                                    .flex_shrink_0()
                                    .rounded(px(1.0))
                                    .bg(theme::terminal_cursor())
                                    .mr(theme::s(2.0)),
                            )
                        })
                        .child(SharedString::from(placeholder))
                    })
                    .when(!is_empty, |el| {
                        el.child(SharedString::from(before))
                            .when(focused, |el| {
                                el.child(
                                    div()
                                        .w(px(1.5))
                                        .h(theme::s(19.0))
                                        .flex_shrink_0()
                                        .rounded(px(1.0))
                                        .bg(theme::terminal_cursor()),
                                )
                            })
                            .child(SharedString::from(after))
                    }),
            )
    }
}

#[derive(IntoElement)]
struct SpotlightSearchHost {
    input: Entity<TextInput>,
    cache: SearchViewCache,
}

impl RenderOnce for SpotlightSearchHost {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let target_id = self.input.entity_id();
        let mut slot = self.cache.borrow_mut();
        let view = match slot.as_ref() {
            Some((id, existing)) if *id == target_id => existing.clone(),
            _ => {
                let input = self.input.clone();
                let created = cx.new(|cx| SpotlightInputView::new(input, cx));
                *slot = Some((target_id, created.clone()));
                created
            }
        };
        view
    }
}

fn spotlight_rim() -> gpui::Rgba {
    if theme::is_light_theme() {
        rgba(0x0000001C)
    } else {
        theme::glass_rim()
    }
}

fn palette_section(action: &PaletteAction) -> &'static str {
    match action {
        PaletteAction::SwitchServer(host) if !host.starts_with('\0') => "Servers",
        PaletteAction::OpenSession { .. } => "Sessions",
        _ => "Commands",
    }
}

/// Borrowed zero-allocation normalized display strings for Spotlight rows and search matching.
fn display_copy_ref(item: &PaletteItem) -> (&str, &str) {
    match &item.action {
        PaletteAction::SwitchServer(host) if host.starts_with('\0') => (
            "Keyboard Shortcuts",
            "All workbench and terminal shortcuts",
        ),
        PaletteAction::SwitchServer(_) => {
            let clean_title = item.title.strip_prefix("Server: ").unwrap_or(&item.title);
            (clean_title, item.subtitle.as_str())
        }
        PaletteAction::OpenSession { .. } => (item.title.as_str(), item.subtitle.as_str()),
        PaletteAction::NewSession => ("New Session", "Launch an AI agent or shell"),
        PaletteAction::NextTab => ("Next Open Tab", "Switch to next open tab"),
        PaletteAction::PrevTab => ("Previous Open Tab", "Switch to previous open tab"),
        PaletteAction::RenameActiveSession => (
            "Rename Active Session",
            "Set a custom session label",
        ),
        PaletteAction::ToggleSplit => (
            "Toggle Split View",
            "Pair panes side-by-side or stacked",
        ),
        PaletteAction::ToggleMissionControl => (
            "Agent Mission Control",
            "Spatial overview of all live agent sessions",
        ),
        PaletteAction::ToggleRadialRing => (
            "Radial Command Ring",
            "6-sector Apple Liquid Glass command wheel",
        ),
        PaletteAction::QuickLookSelectedFile => (
            "Quick Look Selected File",
            "Preview file without opening a tab",
        ),
        PaletteAction::ToggleCodeWindow => {
            let title = if item.title.starts_with("Dock") {
                "Dock File View"
            } else {
                "Pop Out File View"
            };
            (title, "Open file in standalone window")
        }
        PaletteAction::ToggleBrowserWindow => {
            let title = if item.title.starts_with("Focus") {
                "Focus Remote Browser"
            } else {
                "Open Remote Browser"
            };
            (title, "Live Chrome session")
        }
        PaletteAction::ToggleOpenFilesInWindow => {
            let sub = if item.title.contains(": ON") {
                "Currently standalone — switch to inline split"
            } else {
                "Currently inline — switch to standalone window"
            };
            ("Open Files in Separate Window", sub)
        }
        PaletteAction::SwapBlocks => (
            "Swap Code & Agent Panes",
            "Flip left and right panes",
        ),
        PaletteAction::ToggleSidebar => (
            "Toggle Sidebar",
            "Show or hide Explorer sidebar",
        ),
        PaletteAction::ToggleSidebarSide => (
            "Move Sidebar Left / Right",
            "Dock Explorer on opposite edge",
        ),
        PaletteAction::ToggleAccess => (
            "Access Control",
            "Workers, limits, sessions & QR",
        ),
        PaletteAction::ToggleArcade => (
            "SRV Arcade 3D",
            "3D ASCII games & courtyard",
        ),
        PaletteAction::ToggleMusic => (
            "Music Player Deck",
            "YouTube, Spotify, SoundCloud, Radio & Local",
        ),
        PaletteAction::MusicPlayPause => (item.title.as_str(), item.subtitle.as_str()),
        PaletteAction::MusicNext => (
            "Music: Next Track",
            "Skip to next item in music queue",
        ),
        PaletteAction::ToggleComposer => (
            "Toggle Prompt Composer",
            "Multi-line prompt panel",
        ),
        PaletteAction::PasteClipboard => (
            "Paste Clipboard",
            "Upload screenshot or paste text",
        ),
        PaletteAction::OpenOnboard => ("Add Server", "Connect a new Linux node"),
        PaletteAction::OpenSettings => (
            "Settings…",
            "Appearance, fonts, notifications & updates",
        ),
        PaletteAction::CheckUpdates => (
            "Check for Updates",
            "Check and install app updates",
        ),
        PaletteAction::KillSessions { .. } => (item.title.as_str(), item.subtitle.as_str()),
        PaletteAction::CloseTabsToRight => (
            "Close Tabs to the Right",
            "Close all tabs to the right of the active tab",
        ),
        PaletteAction::UndoPendingKills => (item.title.as_str(), item.subtitle.as_str()),
    }
}

/// Normalizes overly verbose titles/subtitles so Spotlight rows stay crisp and never truncate mid-word.
fn display_copy(item: &PaletteItem) -> (String, String) {
    let (t, s) = display_copy_ref(item);
    (t.to_string(), s.to_string())
}

pub fn render_palette(
    state: &PaletteState,
    items: Vec<PaletteItem>,
    on_select: impl Fn(PaletteAction, &mut Window, &mut gpui::App) + 'static + Clone,
    on_close: impl Fn(&mut Window, &mut gpui::App) + 'static + Clone,
    on_nav: impl Fn(i32, &mut Window, &mut gpui::App) + 'static + Clone,
) -> AnyElement {
    let selected = state.selected.min(items.len().saturating_sub(1));
    let selected_action = items.get(selected).map(|i| i.action.clone());
    *state.submit_selected.borrow_mut() = selected_action.clone().map(|act| {
        let cb = on_select.clone();
        Rc::new(move |window: &mut Window, cx: &mut gpui::App| {
            cb(act.clone(), window, cx);
        }) as SubmitCallback
    });
    let close_bg = on_close.clone();
    let close_esc = on_close.clone();
    let select_enter = on_select.clone();

    // Build grouped rows with quiet 11px macOS Spotlight section headers while preserving flat indices.
    let mut list_children: Vec<AnyElement> = Vec::new();
    if items.is_empty() {
        list_children.push(
            div()
                .px(theme::s(12.0))
                .py(theme::s(20.0))
                .flex()
                .justify_center()
                .text_size(theme::st(13.0))
                .text_color(theme::ink_muted())
                .child("No matching results")
                .into_any_element(),
        );
    } else {
        let mut last_section: Option<&'static str> = None;
        for (idx, item) in items.into_iter().enumerate() {
            let section = palette_section(&item.action);
            if last_section != Some(section) {
                let is_first = last_section.is_none();
                last_section = Some(section);
                list_children.push(
                    div()
                        .px(theme::s(10.0))
                        .pt(theme::s(if is_first { 2.0 } else { 10.0 }))
                        .pb(theme::s(4.0))
                        .text_size(theme::st(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme::ink_muted())
                        .child(section)
                        .into_any_element(),
                );
            }

            let is_sel = idx == selected;
            let icon_path = item.action.icon_path();
            let (disp_title, disp_sub) = display_copy(&item);
            let is_shortcut =
                item.badge.contains('+') || item.badge.contains('⌘') || item.badge == "F1";
            let is_waiting = item.badge == "WAITING";
            let is_exited = item.badge == "EXITED";
            let shortcut_badge = if is_shortcut {
                Some(item.badge.clone())
            } else {
                None
            };
            let act = item.action.clone();
            let cb = on_select.clone();

            list_children.push(
                div()
                    .id(SharedString::from(format!("pal-{idx}")))
                    .h(theme::s(38.0))
                    .px(theme::s(10.0))
                    .rounded(theme::s(9.0))
                    .when(is_sel, |el| el.bg(theme::bg_list_active()))
                    .hover(|s| {
                        if is_sel {
                            s.bg(theme::bg_list_active())
                        } else {
                            s.bg(theme::bg_elevated())
                        }
                    })
                    .active(|s| s.opacity(0.78))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(theme::s(12.0))
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        cb(act.clone(), window, cx);
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .gap(theme::s(10.0))
                            .child(
                                div()
                                    .w(theme::s(24.0))
                                    .h(theme::s(24.0))
                                    .flex_shrink_0()
                                    .rounded(theme::s(6.0))
                                    .bg(if is_sel {
                                        theme::accent_tint()
                                    } else {
                                        theme::bg_elevated()
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icons::icon(
                                        icon_path,
                                        13.5,
                                        if is_sel {
                                            theme::accent_link()
                                        } else {
                                            theme::ink_secondary()
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .max_w(gpui::relative(0.56))
                                    .truncate()
                                    .text_size(theme::st(13.0))
                                    .font_weight(if is_sel {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if is_sel {
                                        theme::ink_bright()
                                    } else {
                                        theme::ink_primary()
                                    })
                                    .child(SharedString::from(disp_title)),
                            )
                            .when(!disp_sub.is_empty(), |el| {
                                el.child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(theme::st(11.5))
                                        .text_color(if is_sel {
                                            theme::ink_secondary()
                                        } else {
                                            theme::ink_muted()
                                        })
                                        .child(SharedString::from(disp_sub)),
                                )
                            }),
                    )
                    // Quiet right-aligned shortcut glyphs or subtle session status (zero loud pills!)
                    .when_some(shortcut_badge, |row, combo| {
                        row.child(render_spotlight_shortcut(&combo, is_sel))
                    })
                    .when(is_waiting, |row| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap(theme::s(5.0))
                                .child(
                                    div()
                                        .w(theme::s(6.0))
                                        .h(theme::s(6.0))
                                        .rounded(theme::s(3.0))
                                        .bg(theme::waiting()),
                                )
                                .child(
                                    div()
                                        .whitespace_nowrap()
                                        .text_size(theme::st(11.0))
                                        .text_color(theme::waiting())
                                        .child("Waiting"),
                                ),
                        )
                    })
                    .when(is_exited, |row| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .whitespace_nowrap()
                                .text_size(theme::st(11.0))
                                .text_color(theme::ink_muted())
                                .child("Exited"),
                        )
                    })
                    .into_any_element(),
            );
        }
    }

    // Single unified container entrance (no per-row stagger; 0ms snap under Reduce Motion).
    let reduced = theme::reduced_motion();
    let open_seq = state.open_seq;
    let glint_cell = state.glint_x.clone();
    let glint_val = glint_cell.get();
    let card = div()
        .relative()
        .w(theme::s(600.0))
        .max_w(gpui::relative(0.92))
        .max_h(theme::s(456.0))
        .bg(theme::glass_surface())
        .border_1()
        .border_color(spotlight_rim())
        .rounded(theme::s(16.0))
        .shadow(crate::views::ui::elevation_modal())
        .flex()
        .flex_col()
        .overflow_hidden()
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .when(!reduced, |el| {
            let gc = glint_cell.clone();
            el.on_mouse_move(move |ev: &MouseMoveEvent, window, _| {
                let vw = f32::from(window.viewport_size().width).max(1.0);
                let cw = theme::sf(600.0).min(vw * 0.92).max(1.0);
                let left = (vw - cw) * 0.5;
                let rel = ((f32::from(ev.position.x) - left) / cw).clamp(0.06, 0.94);
                if (rel - gc.get()).abs() > 0.015 {
                    gc.set(rel);
                    window.refresh();
                }
            })
            .child(crate::motion::render_cursor_glint(
                glint_val,
                0.0,
                theme::accent_link(),
                theme::s(14.0),
            ))
        })
        // Borderless macOS Spotlight search header + 1px hairline divider
        .child(SpotlightSearchHost {
            input: state.input.clone(),
            cache: state.search_view.clone(),
        })
        // Grouped Spotlight results list with soft scroll-edge fades (zero footer bar!)
        .child(
            div()
                .relative()
                .flex_1()
                .w_full()
                .min_h_0()
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(
                    div()
                        .id("palette-list")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px(theme::s(8.0))
                        .py(theme::s(8.0))
                        .flex()
                        .flex_col()
                        .gap(theme::s(1.0))
                        .children(list_children),
                )
                .child(crate::motion::render_scroll_edge_fade(
                    true,
                    theme::glass_surface(),
                    theme::s(8.0),
                ))
                .child(crate::motion::render_scroll_edge_fade(
                    false,
                    theme::glass_surface(),
                    theme::s(14.0),
                )),
        );

    let animated_card: AnyElement = if reduced {
        card.into_any_element()
    } else {
        card.with_animation(
            SharedString::from(format!("palette-card-open-{open_seq}")),
            Animation::new(Duration::from_millis(170)).with_easing(theme::ease_apple_spring),
            |el, d| {
                el.opacity(0.15 + 0.85 * d)
                    .mt(px(theme::sf((1.0 - d) * -10.0)))
            },
        )
        .into_any_element()
    };

    div()
        .id("palette-backdrop")
        .absolute()
        .inset_0()
        .bg(rgba(0x00000050))
        .flex()
        .justify_center()
        .items_start()
        .pt(theme::s(56.0))
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            close_bg(window, cx);
        })
        .on_key_down(move |ev: &KeyDownEvent, window, cx| {
            let key = ev.keystroke.key.to_ascii_lowercase();
            match key.as_str() {
                "escape" => {
                    cx.stop_propagation();
                    close_esc(window, cx);
                }
                "down" => {
                    cx.stop_propagation();
                    on_nav(1, window, cx);
                }
                "up" => {
                    cx.stop_propagation();
                    on_nav(-1, window, cx);
                }
                "enter" | "return" => {
                    cx.stop_propagation();
                    if let Some(ref act) = selected_action {
                        select_enter(act.clone(), window, cx);
                    }
                }
                _ => {}
            }
        })
        .child(animated_card)
        .into_any_element()
}

/// Quiet muted Spotlight shortcut glyphs without heavy boxed keycaps.
fn render_spotlight_shortcut(combo: &str, selected: bool) -> AnyElement {
    div()
        .flex_shrink_0()
        .whitespace_nowrap()
        .text_size(theme::st(11.5))
        .text_color(if selected {
            theme::ink_secondary()
        } else {
            theme::ink_muted()
        })
        .child(SharedString::from(combo.to_string()))
        .into_any_element()
}

/// Renders a clean macOS-style shortcut glyph sequence (used by Spotlight and Shortcuts modal).
pub fn render_keybinding_caps(combo: &str, selected: bool) -> AnyElement {
    let formatted = crate::views::tooltip::format_shortcut(combo);
    div()
        .flex_shrink_0()
        .whitespace_nowrap()
        .px(theme::s(4.0))
        .text_size(theme::st(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if selected {
            theme::ink_bright()
        } else {
            theme::ink_muted()
        })
        .child(SharedString::from(formatted))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_sections_classify_servers_sessions_and_commands() {
        assert_eq!(
            palette_section(&PaletteAction::SwitchServer("srv-prod".into())),
            "Servers"
        );
        assert_eq!(
            palette_section(&PaletteAction::SwitchServer("\0shortcuts".into())),
            "Commands"
        );
        assert_eq!(
            palette_section(&PaletteAction::OpenSession {
                server: "srv-prod".into(),
                session_id: "s1".into(),
            }),
            "Sessions"
        );
        assert_eq!(palette_section(&PaletteAction::NewSession), "Commands");
    }

    #[test]
    fn spotlight_copy_tightens_verbose_subtitles() {
        let code_item = PaletteItem {
            title: "Pop Out File View to Fullscreen Window".into(),
            subtitle: "Open editor in its own OS window for Alt+Tab switching".into(),
            badge: "Ctrl+Shift+O".into(),
            action: PaletteAction::ToggleCodeWindow,
        };
        assert_eq!(
            display_copy(&code_item),
            (
                "Pop Out File View".to_string(),
                "Open file in standalone window".to_string()
            )
        );

        let browser_item = PaletteItem {
            title: "Open Remote Browser (Live Chrome + /browser)".into(),
            subtitle: "Interactive Chrome window on server — live view of /browser & localhost"
                .into(),
            badge: "Ctrl+Shift+U".into(),
            action: PaletteAction::ToggleBrowserWindow,
        };
        assert_eq!(
            display_copy(&browser_item),
            (
                "Open Remote Browser".to_string(),
                "Live Chrome session".to_string()
            )
        );

        let srv_item = PaletteItem {
            title: "Server: srv-prod".into(),
            subtitle: "https://srv.example.com".into(),
            badge: "PRODUCTION".into(),
            action: PaletteAction::SwitchServer("srv-prod".into()),
        };
        assert_eq!(
            display_copy(&srv_item),
            (
                "srv-prod".to_string(),
                "https://srv.example.com".to_string()
            )
        );
    }

    #[test]
    fn clamp_char_boundary_handles_multibyte_utf8() {
        let s = "привет";
        assert_eq!(clamp_char_boundary(s, 0), 0);
        assert_eq!(clamp_char_boundary(s, 1), 0);
        assert_eq!(clamp_char_boundary(s, 2), 2);
        assert_eq!(clamp_char_boundary(s, 99), s.len());
    }
}
