use gpui::{
    div, prelude::*, px, relative, size, Animation, AnimationExt, AnyElement, AnyWindowHandle, App,
    Bounds, Context, CursorStyle, DragMoveEvent, Entity, FocusHandle, Focusable, KeyDownEvent,
    MouseButton, Pixels, Point, SharedString, Subscription, Window, WindowAppearance,
    WindowBounds, WindowControlArea, WindowHandle, WindowOptions,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::runtime::Runtime;
use tokio::sync::mpsc;

use crate::client::{
    self, CatalogResponse, CreateGrantReq, CreateSessionReq, GrantView, NodeClient, NodeEvent,
    OnboardOutput, PatchGrantReq, SessionInfo, SystemStats,
};
use crate::config::{self, Config, Server};
use crate::icons;
use crate::motion;
use crate::notifications::{self, NotificationKind, SessionNotification, SessionNotifier};
use crate::settings::{self, DesktopSettings};
use crate::terminal::{
    clipboard,
    emulator::{normalize_hotkey, TerminalLinkKind},
};
use crate::theme;
use crate::transfer::engine::{
    self as transfer_engine, TransferDir, TransferItem, TransferState, TransferUpdate,
};
use crate::updater::{self, UpdateSourcePref, UpdateStatus};
use crate::views::access::{
    self, AccessAction, AccessModalAction, AccessModalState,
};
use crate::views::arcade_view::ArcadeView;
use crate::views::browser_window::BrowserWindow;
use crate::views::context_menu::{self, ContextEntry, ContextMenuState, SwatchOption};
use crate::views::drag::{
    DragBlock, DragFile, DragGhost, DragSession, DragSidebar, DragSplitter, DragTab, EmptyDrag,
};
use crate::views::editor_pane::{self, EditorPane};
use crate::views::file_tree::{self, FileTreeState, VisibleTreeRow};
use crate::views::notification_overlay::{self, NotificationOverlay, ToastCardData, ToastTone};
use crate::views::onboard::{self, OnboardState, OnboardTab};
use crate::views::palette::{self, PaletteAction, PaletteItem, PaletteState};
use crate::views::settings_view::{
    self, SettingsAction, SettingsTab, SettingsUiState, SettingsWindow,
};
use crate::views::sidebar::{self, SidebarAction, SidebarProps, SidebarSection};
use crate::views::terminal_pane::TerminalPane;
use crate::views::text_input::TextInput;
use crate::views::tooltip;
use crate::views::ui::{self, ButtonStyle};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Terminal,
    Access,
    Settings,
    Arcade,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GroupRole {
    Code,
    Agent,
}

impl GroupRole {
    fn label(self) -> &'static str {
        match self {
            Self::Code => "CODE",
            Self::Agent => "AGENT",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Code => icons::FILE_CODE,
            Self::Agent => icons::TERMINAL,
        }
    }
}

const MAX_SPLIT_PANES: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SplitOrientation {
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SplitSide {
    First,
    Second,
}

#[derive(Debug, Clone, PartialEq)]
enum SplitNode {
    Leaf(u64),
    Branch {
        id: u64,
        orientation: SplitOrientation,
        ratio: f32,
        first: Box<SplitNode>,
        second: Box<SplitNode>,
    },
}

impl SplitNode {
    fn leaf_count(&self) -> usize {
        match self {
            Self::Leaf(_) => 1,
            Self::Branch { first, second, .. } => first.leaf_count() + second.leaf_count(),
        }
    }

    fn leaf_ids(&self, out: &mut Vec<u64>) {
        match self {
            Self::Leaf(id) => out.push(*id),
            Self::Branch { first, second, .. } => {
                first.leaf_ids(out);
                second.leaf_ids(out);
            }
        }
    }

    fn contains(&self, tab_id: u64) -> bool {
        match self {
            Self::Leaf(id) => *id == tab_id,
            Self::Branch { first, second, .. } => {
                first.contains(tab_id) || second.contains(tab_id)
            }
        }
    }

    fn root_orientation(&self) -> SplitOrientation {
        match self {
            Self::Leaf(_) => SplitOrientation::Horizontal,
            Self::Branch { orientation, .. } => *orientation,
        }
    }

    fn parent_branch_id(&self, tab_id: u64) -> Option<u64> {
        match self {
            Self::Leaf(_) => None,
            Self::Branch {
                id, first, second, ..
            } => {
                if matches!(first.as_ref(), Self::Leaf(t) if *t == tab_id)
                    || matches!(second.as_ref(), Self::Leaf(t) if *t == tab_id)
                {
                    Some(*id)
                } else {
                    first
                        .parent_branch_id(tab_id)
                        .or_else(|| second.parent_branch_id(tab_id))
                }
            }
        }
    }

    fn split_leaf(
        &mut self,
        target_id: u64,
        new_id: u64,
        side: SplitSide,
        orientation: SplitOrientation,
        ratio: f32,
        next_branch_id: &mut u64,
    ) -> bool {
        match self {
            Self::Leaf(id) if *id == target_id => {
                let bid = *next_branch_id;
                *next_branch_id = next_branch_id.wrapping_add(1).max(1);
                let (first, second) = match side {
                    SplitSide::First => (
                        Box::new(Self::Leaf(new_id)),
                        Box::new(Self::Leaf(target_id)),
                    ),
                    SplitSide::Second => (
                        Box::new(Self::Leaf(target_id)),
                        Box::new(Self::Leaf(new_id)),
                    ),
                };
                *self = Self::Branch {
                    id: bid,
                    orientation,
                    ratio: ratio.clamp(0.18, 0.82),
                    first,
                    second,
                };
                true
            }
            Self::Leaf(_) => false,
            Self::Branch { first, second, .. } => {
                first.split_leaf(target_id, new_id, side, orientation, ratio, next_branch_id)
                    || second.split_leaf(
                        target_id,
                        new_id,
                        side,
                        orientation,
                        ratio,
                        next_branch_id,
                    )
            }
        }
    }

    fn remove_leaf(self, target_id: u64) -> Option<Self> {
        match self {
            Self::Leaf(id) => {
                if id == target_id {
                    None
                } else {
                    Some(Self::Leaf(id))
                }
            }
            Self::Branch {
                id,
                orientation,
                ratio,
                first,
                second,
            } => match (
                first.remove_leaf(target_id),
                second.remove_leaf(target_id),
            ) {
                (Some(f), Some(s)) => Some(Self::Branch {
                    id,
                    orientation,
                    ratio,
                    first: Box::new(f),
                    second: Box::new(s),
                }),
                (Some(f), None) => Some(f),
                (None, Some(s)) => Some(s),
                (None, None) => None,
            },
        }
    }

    fn prune_missing(self, live_ids: &HashSet<u64>) -> Option<Self> {
        match self {
            Self::Leaf(id) => live_ids.contains(&id).then_some(Self::Leaf(id)),
            Self::Branch {
                id,
                orientation,
                ratio,
                first,
                second,
            } => match (
                first.prune_missing(live_ids),
                second.prune_missing(live_ids),
            ) {
                (Some(f), Some(s)) => Some(Self::Branch {
                    id,
                    orientation,
                    ratio,
                    first: Box::new(f),
                    second: Box::new(s),
                }),
                (Some(f), None) => Some(f),
                (None, Some(s)) => Some(s),
                (None, None) => None,
            },
        }
    }

    fn map_leaves(&mut self, f: &mut impl FnMut(u64) -> u64) {
        match self {
            Self::Leaf(id) => *id = f(*id),
            Self::Branch { first, second, .. } => {
                first.map_leaves(f);
                second.map_leaves(f);
            }
        }
    }

    fn swap_leaves(&mut self, a: u64, b: u64) -> bool {
        if a == b || !self.contains(a) || !self.contains(b) {
            return false;
        }
        self.map_leaves(&mut |id| {
            if id == a {
                b
            } else if id == b {
                a
            } else {
                id
            }
        });
        true
    }

    fn replace_leaf(&mut self, target_id: u64, new_id: u64) -> bool {
        if !self.contains(target_id) {
            return false;
        }
        self.map_leaves(&mut |id| if id == target_id { new_id } else { id });
        true
    }

    fn reverse_branch(&mut self, branch_id: Option<u64>) -> bool {
        match self {
            Self::Leaf(_) => false,
            Self::Branch {
                id, first, second, ..
            } => {
                if branch_id.is_none() || branch_id == Some(*id) {
                    std::mem::swap(first, second);
                    true
                } else {
                    first.reverse_branch(branch_id) || second.reverse_branch(branch_id)
                }
            }
        }
    }

    fn toggle_orientation(&mut self, branch_id: Option<u64>) -> bool {
        match self {
            Self::Leaf(_) => false,
            Self::Branch {
                id,
                orientation,
                first,
                second,
                ..
            } => {
                if branch_id.is_none() || branch_id == Some(*id) {
                    *orientation = match *orientation {
                        SplitOrientation::Horizontal => SplitOrientation::Vertical,
                        SplitOrientation::Vertical => SplitOrientation::Horizontal,
                    };
                    true
                } else {
                    first.toggle_orientation(branch_id) || second.toggle_orientation(branch_id)
                }
            }
        }
    }

    fn set_branch_ratio(&mut self, branch_id: u64, new_ratio: f32) -> bool {
        match self {
            Self::Leaf(_) => false,
            Self::Branch {
                id,
                ratio,
                first,
                second,
                ..
            } => {
                if *id == branch_id {
                    let clamped = new_ratio.clamp(0.18, 0.82);
                    if (*ratio - clamped).abs() >= 0.002 {
                        *ratio = clamped;
                        return true;
                    }
                    return false;
                }
                first.set_branch_ratio(branch_id, new_ratio)
                    || second.set_branch_ratio(branch_id, new_ratio)
            }
        }
    }

    fn equalize(&mut self) {
        if let Self::Branch {
            ratio,
            first,
            second,
            ..
        } = self
        {
            *ratio = 0.50;
            first.equalize();
            second.equalize();
        }
    }

    fn branch_orientation(&self, branch_id: u64) -> Option<SplitOrientation> {
        match self {
            Self::Leaf(_) => None,
            Self::Branch {
                id,
                orientation,
                first,
                second,
                ..
            } => {
                if *id == branch_id {
                    Some(*orientation)
                } else {
                    first
                        .branch_orientation(branch_id)
                        .or_else(|| second.branch_orientation(branch_id))
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct SplitLayout {
    root: SplitNode,
}

impl SplitLayout {
    fn from_pair(
        first_id: u64,
        second_id: u64,
        orientation: SplitOrientation,
        ratio: f32,
        next_branch_id: &mut u64,
    ) -> Self {
        let bid = *next_branch_id;
        *next_branch_id = next_branch_id.wrapping_add(1).max(1);
        Self {
            root: SplitNode::Branch {
                id: bid,
                orientation,
                ratio: ratio.clamp(0.18, 0.82),
                first: Box::new(SplitNode::Leaf(first_id)),
                second: Box::new(SplitNode::Leaf(second_id)),
            },
        }
    }

    fn from_quad(ids: &[u64], next_branch_id: &mut u64) -> Option<Self> {
        match ids.len() {
            0 | 1 => None,
            2 => Some(Self::from_pair(
                ids[0],
                ids[1],
                SplitOrientation::Horizontal,
                0.50,
                next_branch_id,
            )),
            3 => {
                let top = Self::from_pair(
                    ids[0],
                    ids[1],
                    SplitOrientation::Horizontal,
                    0.50,
                    next_branch_id,
                );
                let bid = *next_branch_id;
                *next_branch_id = next_branch_id.wrapping_add(1).max(1);
                Some(Self {
                    root: SplitNode::Branch {
                        id: bid,
                        orientation: SplitOrientation::Vertical,
                        ratio: 0.50,
                        first: Box::new(top.root),
                        second: Box::new(SplitNode::Leaf(ids[2])),
                    },
                })
            }
            _ => {
                let top = Self::from_pair(
                    ids[0],
                    ids[1],
                    SplitOrientation::Horizontal,
                    0.50,
                    next_branch_id,
                );
                let bot = Self::from_pair(
                    ids[2],
                    ids[3],
                    SplitOrientation::Horizontal,
                    0.50,
                    next_branch_id,
                );
                let bid = *next_branch_id;
                *next_branch_id = next_branch_id.wrapping_add(1).max(1);
                Some(Self {
                    root: SplitNode::Branch {
                        id: bid,
                        orientation: SplitOrientation::Vertical,
                        ratio: 0.50,
                        first: Box::new(top.root),
                        second: Box::new(bot.root),
                    },
                })
            }
        }
    }

    fn leaf_ids(&self) -> Vec<u64> {
        let mut out = Vec::with_capacity(MAX_SPLIT_PANES);
        self.root.leaf_ids(&mut out);
        out
    }

    fn leaf_count(&self) -> usize {
        self.root.leaf_count()
    }

    fn split_leaf(
        &mut self,
        target_id: u64,
        new_id: u64,
        side: SplitSide,
        orientation: SplitOrientation,
        ratio: f32,
        next_branch_id: &mut u64,
    ) -> bool {
        if self.leaf_count() >= MAX_SPLIT_PANES || self.root.contains(new_id) {
            return false;
        }
        self.root
            .split_leaf(target_id, new_id, side, orientation, ratio, next_branch_id)
    }

    fn move_leaf_to_split(
        &mut self,
        src_id: u64,
        target_id: u64,
        side: SplitSide,
        orientation: SplitOrientation,
        ratio: f32,
        next_branch_id: &mut u64,
    ) -> bool {
        if src_id == target_id || !self.root.contains(src_id) || !self.root.contains(target_id) {
            return false;
        }
        let old = self.root.clone();
        if let Some(mut pruned) = self.root.clone().remove_leaf(src_id) {
            if pruned.split_leaf(target_id, src_id, side, orientation, ratio, next_branch_id) {
                self.root = pruned;
                return true;
            }
        }
        self.root = old;
        false
    }

    fn rotate_leaves(&mut self) -> bool {
        let ids = self.leaf_ids();
        if ids.len() < 2 {
            return false;
        }
        let len = ids.len();
        self.root.map_leaves(&mut |id| {
            if let Some(pos) = ids.iter().position(|&x| x == id) {
                ids[(pos + 1) % len]
            } else {
                id
            }
        });
        true
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PendingSplit {
    slot: usize,
    anchor_tab_id: u64,
    side: SplitSide,
    orientation: SplitOrientation,
    replace_anchor: bool,
}

#[derive(Clone)]
struct PaneSettingsPopover {
    slot: usize,
    tab_id: u64,
    position: Point<Pixels>,
    window: AnyWindowHandle,
    anim_seq: u64,
}

struct PaneGroup {
    role: GroupRole,
    tabs: Vec<OpenTab>,
    active_idx: Option<usize>,
    splits: HashMap<u64, SplitLayout>,
}

trait SplitSlot {
    fn tab_id(&self) -> u64;
    fn split_id(&self) -> Option<u64>;
    fn set_split_id(&mut self, id: Option<u64>);
}

impl SplitSlot for OpenTab {
    fn tab_id(&self) -> u64 {
        self.id
    }
    fn split_id(&self) -> Option<u64> {
        self.split_id
    }
    fn set_split_id(&mut self, id: Option<u64>) {
        self.split_id = id;
    }
}

fn split_indices_in<T: SplitSlot>(
    tabs: &[T],
    splits: &HashMap<u64, SplitLayout>,
    split_id: u64,
) -> Vec<usize> {
    let Some(layout) = splits.get(&split_id) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(MAX_SPLIT_PANES);
    for tid in layout.leaf_ids() {
        if let Some(idx) = tabs
            .iter()
            .position(|t| t.tab_id() == tid && t.split_id() == Some(split_id))
        {
            out.push(idx);
        }
    }
    out
}

fn sync_split_tab_order_in<T: SplitSlot>(
    tabs: &mut Vec<T>,
    active_idx: &mut Option<usize>,
    splits: &HashMap<u64, SplitLayout>,
    split_id: u64,
) {
    let Some(layout) = splits.get(&split_id) else {
        return;
    };
    let order = layout.leaf_ids();
    if order.len() < 2 {
        return;
    }
    let active_tid = active_idx.and_then(|i| tabs.get(i).map(|t| t.tab_id()));
    let id_set: HashSet<u64> = order.iter().copied().collect();
    let Some(insert_pos) = tabs
        .iter()
        .position(|t| t.split_id() == Some(split_id) && id_set.contains(&t.tab_id()))
    else {
        return;
    };
    let mut extracted: Vec<T> = Vec::with_capacity(order.len());
    let mut remaining: Vec<T> = Vec::with_capacity(tabs.len());
    let mut before_count = 0usize;
    for (idx, tab) in tabs.drain(..).enumerate() {
        if tab.split_id() == Some(split_id) && id_set.contains(&tab.tab_id()) {
            extracted.push(tab);
        } else {
            if idx < insert_pos {
                before_count += 1;
            }
            remaining.push(tab);
        }
    }
    let mut ordered: Vec<T> = Vec::with_capacity(extracted.len());
    for tid in order {
        if let Some(pos) = extracted.iter().position(|t| t.tab_id() == tid) {
            ordered.push(extracted.remove(pos));
        }
    }
    ordered.extend(extracted);
    let mut rebuilt = Vec::with_capacity(remaining.len() + ordered.len());
    let split_at = before_count.min(remaining.len());
    rebuilt.extend(remaining.drain(..split_at));
    rebuilt.extend(ordered);
    rebuilt.extend(remaining);
    *tabs = rebuilt;
    if let Some(atid) = active_tid {
        *active_idx = tabs.iter().position(|t| t.tab_id() == atid);
    }
}

fn cleanup_orphan_splits_in<T: SplitSlot>(
    tabs: &mut Vec<T>,
    active_idx: &mut Option<usize>,
    splits: &mut HashMap<u64, SplitLayout>,
) {
    let split_ids: Vec<u64> = splits.keys().copied().collect();
    let mut valid_sids: HashSet<u64> = HashSet::new();
    for sid in split_ids {
        let live_for_sid: HashSet<u64> = tabs
            .iter()
            .filter(|t| t.split_id() == Some(sid))
            .map(|t| t.tab_id())
            .collect();
        let survived = splits
            .get(&sid)
            .and_then(|l| l.root.clone().prune_missing(&live_for_sid));
        match survived {
            Some(root) if root.leaf_count() >= 2 => {
                let kept: HashSet<u64> = {
                    let mut v = Vec::new();
                    root.leaf_ids(&mut v);
                    v.into_iter().collect()
                };
                for t in tabs.iter_mut() {
                    if t.split_id() == Some(sid) && !kept.contains(&t.tab_id()) {
                        t.set_split_id(None);
                    }
                }
                if let Some(l) = splits.get_mut(&sid) {
                    l.root = root;
                }
                valid_sids.insert(sid);
            }
            _ => {
                splits.remove(&sid);
                for t in tabs.iter_mut() {
                    if t.split_id() == Some(sid) {
                        t.set_split_id(None);
                    }
                }
            }
        }
    }
    for t in tabs.iter_mut() {
        if let Some(sid) = t.split_id() {
            if !valid_sids.contains(&sid) {
                t.set_split_id(None);
            }
        }
    }
    for sid in valid_sids {
        sync_split_tab_order_in(tabs, active_idx, splits, sid);
    }
}

fn separate_split_in<T: SplitSlot>(
    tabs: &mut [T],
    splits: &mut HashMap<u64, SplitLayout>,
    split_id: u64,
) -> bool {
    let mut changed = splits.remove(&split_id).is_some();
    for t in tabs.iter_mut() {
        if t.split_id() == Some(split_id) {
            t.set_split_id(None);
            changed = true;
        }
    }
    changed
}

fn detach_tab_from_split_in<T: SplitSlot>(
    tabs: &mut Vec<T>,
    active_idx: &mut Option<usize>,
    splits: &mut HashMap<u64, SplitLayout>,
    tab_idx: usize,
) -> bool {
    let Some(sid) = tabs.get(tab_idx).and_then(|t| t.split_id()) else {
        return false;
    };
    let tid = tabs[tab_idx].tab_id();
    tabs[tab_idx].set_split_id(None);
    if let Some(layout) = splits.get_mut(&sid) {
        if let Some(next_root) = layout.root.clone().remove_leaf(tid) {
            layout.root = next_root;
        } else {
            splits.remove(&sid);
        }
    }
    cleanup_orphan_splits_in(tabs, active_idx, splits);
    true
}

fn reverse_split_in<T: SplitSlot>(
    tabs: &mut Vec<T>,
    active_idx: &mut Option<usize>,
    splits: &mut HashMap<u64, SplitLayout>,
    split_id: u64,
    branch_id: Option<u64>,
) -> bool {
    let changed = splits
        .get_mut(&split_id)
        .is_some_and(|l| l.root.reverse_branch(branch_id));
    if changed {
        sync_split_tab_order_in(tabs, active_idx, splits, split_id);
    }
    changed
}

fn rotate_split_in<T: SplitSlot>(
    tabs: &mut Vec<T>,
    active_idx: &mut Option<usize>,
    splits: &mut HashMap<u64, SplitLayout>,
    split_id: u64,
) -> bool {
    let changed = splits
        .get_mut(&split_id)
        .is_some_and(|l| l.rotate_leaves());
    if changed {
        sync_split_tab_order_in(tabs, active_idx, splits, split_id);
    }
    changed
}

fn swap_in_split_in<T: SplitSlot>(
    tabs: &mut Vec<T>,
    active_idx: &mut Option<usize>,
    splits: &mut HashMap<u64, SplitLayout>,
    idx_a: usize,
    idx_b: usize,
) -> bool {
    if idx_a == idx_b || idx_a >= tabs.len() || idx_b >= tabs.len() {
        return false;
    }
    let Some(sid) = tabs[idx_a].split_id() else {
        return false;
    };
    if tabs[idx_b].split_id() != Some(sid) {
        return false;
    }
    let tid_a = tabs[idx_a].tab_id();
    let tid_b = tabs[idx_b].tab_id();
    let changed = splits
        .get_mut(&sid)
        .is_some_and(|l| l.root.swap_leaves(tid_a, tid_b));
    if changed {
        sync_split_tab_order_in(tabs, active_idx, splits, sid);
    }
    changed
}

fn replace_in_split_in<T: SplitSlot>(
    tabs: &mut Vec<T>,
    active_idx: &mut Option<usize>,
    splits: &mut HashMap<u64, SplitLayout>,
    target_idx: usize,
    new_idx: usize,
) -> Option<u64> {
    if target_idx == new_idx || target_idx >= tabs.len() || new_idx >= tabs.len() {
        return None;
    }
    let sid = tabs[target_idx].split_id()?;
    let target_tid = tabs[target_idx].tab_id();
    let new_tid = tabs[new_idx].tab_id();
    if tabs[new_idx].split_id() == Some(sid) {
        if swap_in_split_in(tabs, active_idx, splits, target_idx, new_idx) {
            *active_idx = tabs.iter().position(|t| t.tab_id() == new_tid);
            return Some(sid);
        }
        return None;
    }
    if tabs[new_idx].split_id().is_some() {
        detach_tab_from_split_in(tabs, active_idx, splits, new_idx);
    }
    let t_pos = tabs.iter().position(|t| t.tab_id() == target_tid)?;
    let n_pos = tabs.iter().position(|t| t.tab_id() == new_tid)?;
    let replaced = splits
        .get_mut(&sid)
        .is_some_and(|l| l.root.replace_leaf(target_tid, new_tid));
    if !replaced {
        return None;
    }
    tabs[t_pos].set_split_id(None);
    tabs[n_pos].set_split_id(Some(sid));
    sync_split_tab_order_in(tabs, active_idx, splits, sid);
    *active_idx = tabs.iter().position(|t| t.tab_id() == new_tid);
    cleanup_orphan_splits_in(tabs, active_idx, splits);
    Some(sid)
}

/// Choose which side of an active split a newly opened file should occupy so an existing
/// `[File | Session]` or `[Session | File]` pair replaces its file half rather than the session.
#[cfg(test)]
fn preferred_file_split_side(first_is_editor: bool, second_is_editor: bool) -> SplitSide {
    if first_is_editor && !second_is_editor {
        SplitSide::First
    } else {
        SplitSide::Second
    }
}

/// Anchor the currently focused half of a split and open the picker on the opposite side.
#[cfg(test)]
fn switch_split_target(
    active_idx: Option<usize>,
    first_idx: usize,
    second_idx: usize,
) -> (usize, SplitSide) {
    if active_idx == Some(second_idx) {
        (second_idx, SplitSide::First)
    } else {
        (first_idx, SplitSide::Second)
    }
}

#[allow(clippy::too_many_arguments)]
fn add_to_split_in<T: SplitSlot>(
    tabs: &mut Vec<T>,
    active_idx: &mut Option<usize>,
    splits: &mut HashMap<u64, SplitLayout>,
    anchor_idx: usize,
    other_idx: usize,
    side: SplitSide,
    orientation: SplitOrientation,
    default_ratio: f32,
    next_split_id: &mut u64,
    next_branch_id: &mut u64,
) -> Option<u64> {
    if anchor_idx == other_idx || anchor_idx >= tabs.len() || other_idx >= tabs.len() {
        return None;
    }
    let anchor_tid = tabs[anchor_idx].tab_id();
    let other_tid = tabs[other_idx].tab_id();

    // Moving a pane inside the SAME split tree re-splits against anchor_tid cleanly.
    if let (Some(a_sid), Some(o_sid)) = (tabs[anchor_idx].split_id(), tabs[other_idx].split_id()) {
        if a_sid == o_sid {
            let moved = splits.get_mut(&a_sid).is_some_and(|l| {
                l.move_leaf_to_split(
                    other_tid,
                    anchor_tid,
                    side,
                    orientation,
                    default_ratio,
                    next_branch_id,
                )
            });
            if moved {
                sync_split_tab_order_in(tabs, active_idx, splits, a_sid);
                *active_idx = tabs.iter().position(|t| t.tab_id() == other_tid);
                return Some(a_sid);
            }
            return None;
        }
    }

    // Detach `other` from any unrelated split without destroying that split if it has >= 2 left.
    if tabs[other_idx].split_id().is_some() {
        detach_tab_from_split_in(tabs, active_idx, splits, other_idx);
    }

    let a_pos = tabs.iter().position(|t| t.tab_id() == anchor_tid)?;
    let o_pos = tabs.iter().position(|t| t.tab_id() == other_tid)?;

    // If anchor is already in a split, grow that split tree up to MAX_SPLIT_PANES (4).
    if let Some(a_sid) = tabs[a_pos].split_id() {
        let count = splits.get(&a_sid).map(|l| l.leaf_count()).unwrap_or(0);
        if count < MAX_SPLIT_PANES {
            let added = splits.get_mut(&a_sid).is_some_and(|l| {
                l.split_leaf(
                    anchor_tid,
                    other_tid,
                    side,
                    orientation,
                    default_ratio,
                    next_branch_id,
                )
            });
            if added {
                tabs[o_pos].set_split_id(Some(a_sid));
                sync_split_tab_order_in(tabs, active_idx, splits, a_sid);
                *active_idx = tabs.iter().position(|t| t.tab_id() == other_tid);
                cleanup_orphan_splits_in(tabs, active_idx, splits);
                return Some(a_sid);
            }
        } else {
            // Already 4 panes: replace anchor leaf cleanly instead of breaking the whole grid.
            return replace_in_split_in(tabs, active_idx, splits, a_pos, o_pos);
        }
    }

    // Anchor was unsplit: start a new 2-pane split layout.
    let sid = *next_split_id;
    *next_split_id = next_split_id.wrapping_add(1).max(1);
    let (first_id, second_id) = match side {
        SplitSide::First => (other_tid, anchor_tid),
        SplitSide::Second => (anchor_tid, other_tid),
    };
    let layout = SplitLayout::from_pair(
        first_id,
        second_id,
        orientation,
        default_ratio,
        next_branch_id,
    );
    tabs[a_pos].set_split_id(Some(sid));
    tabs[o_pos].set_split_id(Some(sid));
    splits.insert(sid, layout);
    sync_split_tab_order_in(tabs, active_idx, splits, sid);
    *active_idx = tabs.iter().position(|t| t.tab_id() == other_tid);
    cleanup_orphan_splits_in(tabs, active_idx, splits);
    Some(sid)
}

fn arrange_quad_in<T: SplitSlot>(
    tabs: &mut Vec<T>,
    active_idx: &mut Option<usize>,
    splits: &mut HashMap<u64, SplitLayout>,
    tab_ids: &[u64],
    next_split_id: &mut u64,
    next_branch_id: &mut u64,
) -> Option<u64> {
    let mut picked: Vec<u64> = Vec::with_capacity(MAX_SPLIT_PANES);
    for &tid in tab_ids {
        if picked.len() >= MAX_SPLIT_PANES {
            break;
        }
        if !picked.contains(&tid) && tabs.iter().any(|t| t.tab_id() == tid) {
            picked.push(tid);
        }
    }
    if picked.len() < 2 {
        return None;
    }
    let active_tid = active_idx
        .and_then(|i| tabs.get(i).map(|t| t.tab_id()))
        .filter(|id| picked.contains(id))
        .unwrap_or(picked[0]);
    for &tid in &picked {
        if let Some(pos) = tabs.iter().position(|t| t.tab_id() == tid) {
            if tabs[pos].split_id().is_some() {
                detach_tab_from_split_in(tabs, active_idx, splits, pos);
            }
        }
    }
    let layout = SplitLayout::from_quad(&picked, next_branch_id)?;
    let sid = *next_split_id;
    *next_split_id = next_split_id.wrapping_add(1).max(1);
    for &tid in &picked {
        if let Some(t) = tabs.iter_mut().find(|t| t.tab_id() == tid) {
            t.set_split_id(Some(sid));
        }
    }
    splits.insert(sid, layout);
    sync_split_tab_order_in(tabs, active_idx, splits, sid);
    *active_idx = tabs.iter().position(|t| t.tab_id() == active_tid);
    cleanup_orphan_splits_in(tabs, active_idx, splits);
    Some(sid)
}

impl PaneGroup {
    fn new(role: GroupRole) -> Self {
        Self {
            role,
            tabs: Vec::new(),
            active_idx: None,
            splits: HashMap::new(),
        }
    }

    fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    fn active_tab(&self) -> Option<&OpenTab> {
        self.active_idx.and_then(|i| self.tabs.get(i))
    }

    fn index_of_tab_id(&self, tab_id: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == tab_id)
    }

    fn split_indices(&self, split_id: u64) -> Vec<usize> {
        split_indices_in(&self.tabs, &self.splits, split_id)
    }

    fn active_split(&self) -> Option<(u64, Vec<usize>, SplitLayout)> {
        let idx = self.active_idx?;
        let sid = self.tabs.get(idx)?.split_id?;
        let layout = self.splits.get(&sid)?.clone();
        let indices = self.split_indices(sid);
        if indices.len() < 2 {
            return None;
        }
        Some((sid, indices, layout))
    }

    fn cleanup_orphan_splits(&mut self) {
        cleanup_orphan_splits_in(&mut self.tabs, &mut self.active_idx, &mut self.splits);
    }

    fn separate_split(&mut self, split_id: u64) -> bool {
        separate_split_in(&mut self.tabs, &mut self.splits, split_id)
    }

    fn detach_tab_from_split(&mut self, tab_idx: usize) -> bool {
        detach_tab_from_split_in(&mut self.tabs, &mut self.active_idx, &mut self.splits, tab_idx)
    }

    fn reverse_split(&mut self, split_id: u64, branch_id: Option<u64>) -> bool {
        reverse_split_in(
            &mut self.tabs,
            &mut self.active_idx,
            &mut self.splits,
            split_id,
            branch_id,
        )
    }

    fn rotate_split(&mut self, split_id: u64) -> bool {
        rotate_split_in(&mut self.tabs, &mut self.active_idx, &mut self.splits, split_id)
    }

    fn swap_in_split(&mut self, idx_a: usize, idx_b: usize) -> bool {
        swap_in_split_in(
            &mut self.tabs,
            &mut self.active_idx,
            &mut self.splits,
            idx_a,
            idx_b,
        )
    }

    fn replace_in_split(&mut self, target_idx: usize, new_idx: usize) -> Option<u64> {
        replace_in_split_in(
            &mut self.tabs,
            &mut self.active_idx,
            &mut self.splits,
            target_idx,
            new_idx,
        )
    }

    fn toggle_split_orientation(&mut self, split_id: u64, branch_id: Option<u64>) -> bool {
        self.splits
            .get_mut(&split_id)
            .is_some_and(|l| l.root.toggle_orientation(branch_id))
    }

    fn equalize_split(&mut self, split_id: u64) -> bool {
        if let Some(l) = self.splits.get_mut(&split_id) {
            l.root.equalize();
            true
        } else {
            false
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn add_to_split(
        &mut self,
        anchor_idx: usize,
        other_idx: usize,
        side: SplitSide,
        orientation: SplitOrientation,
        default_ratio: f32,
        next_split_id: &mut u64,
        next_branch_id: &mut u64,
    ) -> Option<u64> {
        add_to_split_in(
            &mut self.tabs,
            &mut self.active_idx,
            &mut self.splits,
            anchor_idx,
            other_idx,
            side,
            orientation,
            default_ratio,
            next_split_id,
            next_branch_id,
        )
    }

    fn arrange_quad(
        &mut self,
        tab_ids: &[u64],
        next_split_id: &mut u64,
        next_branch_id: &mut u64,
    ) -> Option<u64> {
        arrange_quad_in(
            &mut self.tabs,
            &mut self.active_idx,
            &mut self.splits,
            tab_ids,
            next_split_id,
            next_branch_id,
        )
    }
}

fn adjust_active_on_close(active: &mut Option<usize>, closed_idx: usize, new_len: usize) {
    if let Some(cur) = *active {
        if cur == closed_idx {
            *active = if new_len == 0 {
                None
            } else {
                Some(closed_idx.min(new_len - 1))
            };
        } else if cur > closed_idx {
            *active = Some(cur - 1);
        }
    }
}

fn visible_tab_slots(lengths: [usize; 2], split_open: bool, single_slot: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let slots: &[usize] = if split_open {
        &[0, 1]
    } else if single_slot < 2 {
        &[single_slot]
    } else {
        &[0]
    };
    for &slot in slots {
        for idx in 0..lengths[slot] {
            out.push((slot, idx));
        }
    }
    out
}

fn step_tab_slot(
    lengths: [usize; 2],
    split_open: bool,
    single_slot: usize,
    cur_group: usize,
    cur_idx: Option<usize>,
    delta: isize,
) -> Option<(usize, usize)> {
    let all = visible_tab_slots(lengths, split_open, single_slot);
    if all.is_empty() {
        return None;
    }
    let pos = cur_idx
        .and_then(|ci| all.iter().position(|&(s, i)| s == cur_group && i == ci))
        .unwrap_or(0);
    let next = (pos as isize + delta).rem_euclid(all.len() as isize) as usize;
    Some(all[next])
}

fn nth_tab_slot(
    lengths: [usize; 2],
    split_open: bool,
    single_slot: usize,
    target_idx: usize,
) -> Option<(usize, usize)> {
    let all = visible_tab_slots(lengths, split_open, single_slot);
    if all.is_empty() {
        return None;
    }
    if target_idx == 8 {
        Some(all[8.min(all.len() - 1)])
    } else {
        all.get(target_idx).copied()
    }
}

fn move_tab_generic<T>(
    groups: &mut [(Vec<T>, Option<usize>); 2],
    from_g: usize,
    from_idx: usize,
    to_g: usize,
    to_idx: Option<usize>,
) -> bool {
    if from_g >= 2 || to_g >= 2 || from_idx >= groups[from_g].0.len() {
        return false;
    }
    if from_g == to_g {
        let len = groups[from_g].0.len();
        let mut target = to_idx.unwrap_or(len.saturating_sub(1)).min(len.saturating_sub(1));
        if target == from_idx {
            return false;
        }
        let item = groups[from_g].0.remove(from_idx);
        if target > groups[from_g].0.len() {
            target = groups[from_g].0.len();
        }
        groups[from_g].0.insert(target, item);
        groups[from_g].1 = Some(target);
        true
    } else {
        let item = groups[from_g].0.remove(from_idx);
        let from_len = groups[from_g].0.len();
        adjust_active_on_close(&mut groups[from_g].1, from_idx, from_len);
        let insert_at = to_idx
            .map(|i| i.min(groups[to_g].0.len()))
            .unwrap_or(groups[to_g].0.len());
        groups[to_g].0.insert(insert_at, item);
        groups[to_g].1 = Some(insert_at);
        true
    }
}

fn reorder_keys(order: &mut Vec<String>, from_key: &str, to_key: &str) -> bool {
    if from_key == to_key {
        return false;
    }
    let Some(from_i) = order.iter().position(|k| k == from_key) else {
        return false;
    };
    let Some(to_i) = order.iter().position(|k| k == to_key) else {
        return false;
    };
    let item = order.remove(from_i);
    order.insert(to_i, item);
    true
}

fn reorder_session_ids(
    order: &mut Vec<String>,
    visible_ids: &[String],
    from_id: &str,
    to_id: Option<&str>,
) -> bool {
    if to_id == Some(from_id) {
        return false;
    }
    // Seed any live sessions missing from persisted order while preserving current display order.
    for id in visible_ids {
        if !order.iter().any(|x| x == id) {
            order.push(id.clone());
        }
    }
    let Some(from_i) = order.iter().position(|k| k == from_id) else {
        return false;
    };
    match to_id {
        Some(target) => {
            let Some(to_i) = order.iter().position(|k| k == target) else {
                return false;
            };
            if from_i == to_i {
                return false;
            }
            let item = order.remove(from_i);
            order.insert(to_i, item);
            true
        }
        None => {
            if from_i + 1 == order.len() {
                return false;
            }
            let item = order.remove(from_i);
            order.push(item);
            true
        }
    }
}

enum TabKind {
    Terminal {
        session_id: String,
        pane: Entity<TerminalPane>,
        visible: Arc<AtomicBool>,
        fallback_title: String,
    },
    Editor {
        path: String,
        pane: Entity<EditorPane>,
        tab_flags: Arc<AtomicU8>,
    },
}

struct OpenTab {
    id: u64,
    server_host: String,
    kind: TabKind,
    split_id: Option<u64>,
}

impl OpenTab {
    fn pane_settings_key(&self) -> String {
        match &self.kind {
            TabKind::Terminal { session_id, .. } => {
                settings::terminal_pane_settings_key(&self.server_host, session_id)
            }
            TabKind::Editor { path, .. } => {
                settings::editor_pane_settings_key(&self.server_host, path)
            }
        }
    }

    fn session_id(&self) -> Option<&str> {
        match &self.kind {
            TabKind::Terminal { session_id, .. } => Some(session_id.as_str()),
            TabKind::Editor { .. } => None,
        }
    }

    fn editor_path(&self) -> Option<&str> {
        match &self.kind {
            TabKind::Editor { path, .. } => Some(path.as_str()),
            TabKind::Terminal { .. } => None,
        }
    }

    fn terminal_pane(&self) -> Option<Entity<TerminalPane>> {
        match &self.kind {
            TabKind::Terminal { pane, .. } => Some(pane.clone()),
            TabKind::Editor { .. } => None,
        }
    }

    fn editor_pane(&self) -> Option<Entity<EditorPane>> {
        match &self.kind {
            TabKind::Editor { pane, .. } => Some(pane.clone()),
            TabKind::Terminal { .. } => None,
        }
    }

    fn focus(&self, window: &mut Window, cx: &App) {
        match &self.kind {
            TabKind::Terminal { pane, .. } => pane.read(cx).focus_handle.focus(window),
            TabKind::Editor { pane, .. } => pane.read(cx).focus_handle.focus(window),
        }
    }

    fn is_focused(&self, window: &Window, cx: &App) -> bool {
        match &self.kind {
            TabKind::Terminal { pane, .. } => pane.read(cx).focus_handle.contains_focused(window, cx),
            TabKind::Editor { pane, .. } => pane.read(cx).focus_handle.contains_focused(window, cx),
        }
    }

    fn apply_settings(&self, s: &DesktopSettings, theme_changed: bool, cx: &mut App) {
        match &self.kind {
            TabKind::Terminal { pane, .. } => pane.update(cx, |p, cx| {
                p.apply_settings(s, theme_changed, cx);
            }),
            TabKind::Editor { pane, .. } => pane.update(cx, |p, cx| {
                p.apply_settings(s, theme_changed, cx);
            }),
        }
    }

    fn into_pane_element(&self) -> AnyElement {
        match &self.kind {
            TabKind::Terminal { pane, .. } => pane.clone().into_any_element(),
            TabKind::Editor { pane, .. } => pane.clone().into_any_element(),
        }
    }
}

struct NewSessionModal {
    open: bool,
    selected_agent: String,
    dir_input: Entity<TextInput>,
    name_input: Entity<TextInput>,
    creating: bool,
    error: Option<String>,
}

struct RenameModal {
    open: bool,
    server_host: String,
    session_id: String,
    input: Entity<TextInput>,
}

#[derive(Debug, Clone)]
enum FilePromptKind {
    NewFile { dir: String },
    NewFolder { dir: String },
    Rename { old_path: String },
}

struct FilePromptModal {
    open: bool,
    server_host: String,
    kind: FilePromptKind,
    input: Entity<TextInput>,
    submitting: bool,
    error: Option<String>,
}

const SHORTCUTS_PALETTE_SENTINEL: &str = "\0shortcuts";

#[derive(Clone)]
enum ConfirmAction {
    CloseTab { group_idx: usize, tab_idx: usize },
    CloseOtherTabs { group_idx: usize, keep_idx: usize },
    CloseAllTabs { group_idx: usize },
    DeleteFile { server_host: String, path: String, is_dir: bool },
    KillSession { server_host: String, session_id: String },
    AccessKick { host: String, id: String },
    AccessRotate { host: String, id: String },
    AccessDelete { host: String, id: String },
    RemoveServer { host: String },
    ResetSettings,
    RestartForUpdate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveBlockingModal {
    Shortcuts,
    FilePrompt,
    Rename,
    NewSession,
    Access,
    Invite,
    Onboard,
}

#[derive(Clone)]
pub(crate) struct ConfirmModal {
    title: String,
    detail: String,
    confirm_label: &'static str,
    secondary_label: Option<&'static str>,
    danger: bool,
    action: ConfirmAction,
}

pub struct Workspace {
    config: Config,
    config_path: PathBuf,
    rt: Arc<Runtime>,
    clients: HashMap<String, NodeClient>,
    event_stops: HashMap<String, mpsc::UnboundedSender<()>>,
    pub(crate) active_server: String,
    online_map: HashMap<String, bool>,
    catalog_by_server: HashMap<String, CatalogResponse>,
    sessions_by_server: HashMap<String, Vec<SessionInfo>>,
    grants_by_server: HashMap<String, Vec<GrantView>>,
    stats_by_server: HashMap<String, SystemStats>,
    session_notifier: SessionNotifier,

    view_mode: ViewMode,
    sidebar_open: bool,
    servers_expanded: bool,
    personal_expanded: bool,
    team_expanded: bool,
    files_expanded: bool,
    groups: [PaneGroup; 2],
    active_group: usize,
    split_open: bool,
    next_tab_id: u64,
    next_split_id: u64,
    next_split_branch_id: u64,
    pending_split: Option<PendingSplit>,
    split_drag_active: bool,
    pane_settings_popover: Option<PaneSettingsPopover>,
    pane_settings_anim_seq: u64,
    pub(crate) settings: DesktopSettings,
    settings_path: PathBuf,
    pub(crate) settings_tab: SettingsTab,
    settings_tab_anim_seq: u64,
    settings_tab_dir: i8,
    pub(crate) settings_download_input: Entity<TextInput>,
    pub(crate) settings_mirror_input: Entity<TextInput>,
    settings_ui_state: SettingsUiState,
    settings_window: Option<WindowHandle<SettingsWindow>>,
    settings_window_focus: Option<FocusHandle>,
    settings_window_opening: bool,
    transfers: Vec<TransferItem>,
    next_transfer_id: u64,
    transfer_tx: mpsc::UnboundedSender<TransferUpdate>,
    transfers_open: bool,
    transfers_anim_seq: u64,
    pending_open_transfers: HashSet<u64>,
    pub(crate) update_status: UpdateStatus,
    update_cancel: Option<Arc<AtomicBool>>,
    update_auto_restart: bool,
    update_restart_countdown: Option<u8>,
    update_restart_seq: u64,

    composer_open: bool,
    composer_input: Entity<TextInput>,

    file_tree: FileTreeState,
    path_editing: bool,
    path_input: Entity<TextInput>,
    file_prompt_modal: FilePromptModal,
    context_menu: ContextMenuState,
    context_menu_window: Option<AnyWindowHandle>,
    palette: PaletteState,
    onboard: OnboardState,

    view_anim_seq: u64,
    sidebar_anim_seq: u64,
    composer_anim_seq: u64,
    tab_anim_seqs: [u64; 2],
    closing_sessions: HashMap<(String, String), std::time::Instant>,
    auto_opened_servers: HashSet<String>,
    probed_agents: HashMap<String, HashSet<String>>,
    probing_servers: HashSet<String>,
    dir_watch_stop: Option<mpsc::UnboundedSender<()>>,
    dir_watch_key: Option<(String, String)>,
    agent_follow_tab: Option<(String, String)>,

    access_server: String,
    access_modal: AccessModalState,
    invite_modal: Option<GrantView>,
    qr_copied_key: Option<String>,
    access_toast: Option<String>,
    main_window: AnyWindowHandle,
    code_window: Option<WindowHandle<CodeWindow>>,
    code_window_focus: Option<FocusHandle>,
    code_window_opening: bool,
    browser_window: Option<WindowHandle<BrowserWindow>>,
    browser_window_opening: bool,
    overlay_window: Option<WindowHandle<NotificationOverlay>>,
    toasts: Vec<ToastCardData>,
    toast_seq: u64,
    external_update_prompted: Option<String>,
    server_hover: theme::HoverCrossfade<String>,
    session_hover: theme::HoverCrossfade<String>,
    file_hover: theme::HoverCrossfade<String>,
    tab_hover: theme::HoverCrossfade<(usize, usize)>,
    pub(crate) settings_tab_hover: theme::HoverCrossfade<SettingsTab>,

    new_session_modal: NewSessionModal,
    rename_modal: RenameModal,
    pub(crate) confirm_modal: Option<ConfirmModal>,
    pub(crate) confirm_modal_window: Option<AnyWindowHandle>,
    confirm_modal_focus_touched: bool,
    confirm_cancel_focus: FocusHandle,
    confirm_secondary_focus: FocusHandle,
    confirm_primary_focus: FocusHandle,
    modal_trap_focus: FocusHandle,
    shortcuts_modal: bool,
    arcade_view: Option<Entity<ArcadeView>>,
    root_focus: FocusHandle,
    last_menu_fullscreen: bool,
    last_ambient_seed: Option<Option<u32>>,
    ambient_animating: bool,
    ambient_debounce_seq: u64,
    sidebar_spring: motion::Spring,
    composer_spring: motion::Spring,
    chameleon_wash: motion::Spring,
    island_spring: motion::Spring,
    island_dismissed_sid: Option<String>,
    cpu_history: HashMap<String, motion::SparklineHistory>,
    ram_history: HashMap<String, motion::SparklineHistory>,
    transfer_speed_history: motion::SparklineHistory,
    split_ratio_anim: Option<(usize, u64, Vec<(u64, f32)>, motion::Spring)>,
    hub_glint_card: Option<(usize, f32)>,
    motion_ticking: bool,
    last_motion_tick: std::time::Instant,
    _appearance_sub: Subscription,
    _activation_sub: Subscription,
    _focus_lost_sub: Subscription,
}

impl Workspace {
    pub fn new(rt: Arc<Runtime>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let config_path = config::default_path();
        let cfg = config::load_or_empty(&config_path).unwrap_or_default();
        let active_server = cfg
            .node_servers()
            .first()
            .map(|s| s.host.clone())
            .or_else(|| cfg.servers.first().map(|s| s.host.clone()))
            .unwrap_or_default();
        let access_server = active_server.clone();

        let ws_comp = cx.entity().clone();
        let ws_comp_esc = cx.entity().clone();
        let ws_comp_img = cx.entity().clone();
        let composer_input = cx.new(|cx| {
            TextInput::new(
                "Multi-line prompt (Enter to send, Shift+Enter for newline, Esc to close)...",
                cx,
            )
            .with_multiline(true)
            .on_submit(move |_, w, cx| {
                ws_comp.update(cx, |ws, cx| ws.send_composer(w, cx));
            })
            .on_escape(move |w, cx| {
                ws_comp_esc.update(cx, |ws, cx| {
                    ws.composer_open = false;
                    ws.restore_focus(w, cx);
                    cx.notify();
                });
            })
            .on_paste_image(move |w, cx| {
                let ws_i = ws_comp_img.clone();
                w.defer(cx, move |_, cx| {
                    ws_i.update(cx, |ws, cx| {
                        if let Some(pane) = ws.active_pane() {
                            pane.update(cx, |p, cx| p.paste_from_clipboard(cx));
                        } else {
                            ws.show_toast("Open a terminal session to paste screenshots", true, cx);
                        }
                    });
                });
            })
        });

        let ws_ns_dir_sub = cx.entity().clone();
        let ws_ns_dir_esc = cx.entity().clone();
        let ws_ns_name_sub = cx.entity().clone();
        let ws_ns_name_esc = cx.entity().clone();
        let new_session_modal = NewSessionModal {
            open: false,
            selected_agent: "claude".into(),
            dir_input: cx.new(|cx| {
                TextInput::new("~ or /path/to/project", cx)
                    .with_monospace(true)
                    .on_submit(move |_, w, cx| {
                        ws_ns_dir_sub.update(cx, |ws, cx| ws.submit_new_session(w, cx));
                    })
                    .on_escape(move |w, cx| {
                        ws_ns_dir_esc.update(cx, |ws, cx| {
                            ws.new_session_modal.open = false;
                            ws.restore_focus(w, cx);
                            cx.notify();
                        });
                    })
            }),
            name_input: cx.new(|cx| {
                TextInput::new("Custom session name (optional)", cx)
                    .on_submit(move |_, w, cx| {
                        ws_ns_name_sub.update(cx, |ws, cx| ws.submit_new_session(w, cx));
                    })
                    .on_escape(move |w, cx| {
                        ws_ns_name_esc.update(cx, |ws, cx| {
                            ws.new_session_modal.open = false;
                            ws.restore_focus(w, cx);
                            cx.notify();
                        });
                    })
            }),
            creating: false,
            error: None,
        };

        let ws_ren = cx.entity().clone();
        let ws_ren_esc = cx.entity().clone();
        let rename_modal = RenameModal {
            open: false,
            server_host: String::new(),
            session_id: String::new(),
            input: cx.new(|cx| {
                TextInput::new("Session name...", cx)
                    .on_submit(move |_, w, cx| {
                        ws_ren.update(cx, |ws, cx| ws.submit_rename(w, cx));
                    })
                    .on_escape(move |w, cx| {
                        ws_ren_esc.update(cx, |ws, cx| {
                            ws.rename_modal.open = false;
                            ws.restore_focus(w, cx);
                            cx.notify();
                        });
                    })
            }),
        };

        let ws_path_sub = cx.entity().clone();
        let ws_path_esc = cx.entity().clone();
        let path_input = cx.new(|cx| {
            TextInput::new("/path/on/server", cx)
                .with_monospace(true)
                .on_submit(move |_, w, cx| {
                    ws_path_sub.update(cx, |ws, cx| {
                        ws.handle_sidebar_action(SidebarAction::SubmitPathEdit, w, cx);
                    });
                })
                .on_escape(move |w, cx| {
                    ws_path_esc.update(cx, |ws, cx| {
                        ws.handle_sidebar_action(SidebarAction::CancelPathEdit, w, cx);
                    });
                })
        });

        let ws_fp_sub = cx.entity().clone();
        let ws_fp_esc = cx.entity().clone();
        let file_prompt_modal = FilePromptModal {
            open: false,
            server_host: String::new(),
            kind: FilePromptKind::NewFile { dir: "~".into() },
            input: cx.new(|cx| {
                TextInput::new("Name...", cx)
                    .with_monospace(true)
                    .on_submit(move |_, w, cx| {
                        ws_fp_sub.update(cx, |ws, cx| ws.submit_file_prompt(w, cx));
                    })
                    .on_escape(move |w, cx| {
                        ws_fp_esc.update(cx, |ws, cx| {
                            ws.file_prompt_modal.open = false;
                            ws.restore_focus(w, cx);
                            cx.notify();
                        });
                    })
            }),
            submitting: false,
            error: None,
        };

        let mut palette = PaletteState::new(cx);
        {
            let ws_pal_chg = cx.entity().clone();
            let ws_pal_sub = cx.entity().clone();
            let ws_pal_esc = cx.entity().clone();
            palette.input = cx.new(|cx| {
                TextInput::new("Search servers, sessions, and commands...", cx)
                    .on_change(move |_, _, cx| {
                        ws_pal_chg.update(cx, |w, cx| {
                            w.palette_query_changed(cx);
                        });
                    })
                    .on_submit(move |_, w, cx| {
                        ws_pal_sub.update(cx, |ws, cx| {
                            ws.submit_palette(w, cx);
                        });
                    })
                    .on_escape(move |w, cx| {
                        ws_pal_esc.update(cx, |ws, cx| {
                            ws.palette.open = false;
                            ws.restore_focus(w, cx);
                            cx.notify();
                        });
                    })
            });
        }
        let onboard = OnboardState::new(cx);
        let access_modal = AccessModalState::new(cx);
        let root_focus = cx.focus_handle();
        let settings_path = settings::default_path();
        let desktop_settings = settings::load_or_default(&settings_path);
        theme::set_system_appearance(window.appearance());
        theme::apply_settings(&desktop_settings);
        let settings_ui_state = SettingsUiState::for_settings(&desktop_settings);
        let ws_app = cx.entity().downgrade();
        let _appearance_sub = window.observe_window_appearance(move |window, cx| {
            let appearance = window.appearance();
            if let Some(ent) = ws_app.upgrade() {
                ent.update(cx, |ws, cx| ws.on_system_appearance_changed(appearance, cx));
            }
        });
        let _activation_sub = cx.observe_window_activation(window, |_, window, cx| {
            let win_handle = window.window_handle();
            cx.spawn(async move |this, cx| {
                let prev_rt = theme::reduced_transparency();
                cx.background_executor()
                    .spawn(async {
                        theme::refresh_os_accessibility();
                    })
                    .await;
                let bg_changed = theme::reduced_transparency() != prev_rt;
                let bg = theme::preferred_window_background();
                if bg_changed {
                    let _ = win_handle.update(cx, |_, w, _| w.set_background_appearance(bg));
                }
                let _ = this.update(cx, |ws, cx| {
                    if bg_changed {
                        ws.sync_secondary_window_backgrounds(bg, cx);
                    }
                    cx.notify();
                });
            })
            .detach();
            cx.notify();
        });
        let _focus_lost_sub = cx.on_focus_lost(window, |ws, window, cx| {
            if ws.confirm_modal_in_window(window) {
                ws.root_focus.focus(window);
            } else if ws.active_non_confirm_modal().is_some() {
                ws.modal_trap_focus.focus(window);
            } else if ws.palette.open {
                ws.palette.input.read(cx).focus_handle.focus(window);
            } else {
                ws.restore_focus(window, cx);
            }
        });
        let last_menu_fullscreen = window.is_fullscreen();

        let ws_dl_sub = cx.entity().clone();
        let ws_dl_esc = cx.entity().clone();
        let initial_dl = desktop_settings.download_dir.clone();
        let settings_download_input = cx.new(|cx| {
            let mut ti = TextInput::new("~/Downloads", cx)
                .with_monospace(true)
                .on_submit(move |_, w, cx| {
                    ws_dl_sub.update(cx, |ws, cx| {
                        ws.handle_settings_action(SettingsAction::ApplyDownloadDir, w, cx);
                    });
                })
                .on_escape(move |w, cx| {
                    ws_dl_esc.update(cx, |ws, cx| {
                        ws.restore_focus(w, cx);
                        cx.notify();
                    });
                });
            ti.set_value(initial_dl, cx);
            ti
        });

        let ws_mir_sub = cx.entity().clone();
        let ws_mir_esc = cx.entity().clone();
        let initial_mir = desktop_settings.custom_release_url.clone();
        let settings_mirror_input = cx.new(|cx| {
            let mut ti = TextInput::new("https://mirror.example.com", cx)
                .with_monospace(true)
                .on_submit(move |_, w, cx| {
                    ws_mir_sub.update(cx, |ws, cx| {
                        ws.handle_settings_action(SettingsAction::ApplyCustomReleaseUrl, w, cx);
                    });
                })
                .on_escape(move |w, cx| {
                    ws_mir_esc.update(cx, |ws, cx| {
                        ws.restore_focus(w, cx);
                        cx.notify();
                    });
                });
            ti.set_value(initial_mir, cx);
            ti
        });
        let (transfer_tx, mut transfer_rx) = mpsc::unbounded_channel::<TransferUpdate>();
        let groups = if desktop_settings.swap_blocks {
            [PaneGroup::new(GroupRole::Agent), PaneGroup::new(GroupRole::Code)]
        } else {
            [PaneGroup::new(GroupRole::Code), PaneGroup::new(GroupRole::Agent)]
        };
        let initial_agent_slot = if desktop_settings.swap_blocks { 0 } else { 1 };

        let mut ws = Self {
            config: cfg,
            config_path,
            rt,
            clients: HashMap::new(),
            event_stops: HashMap::new(),
            active_server,
            online_map: HashMap::new(),
            catalog_by_server: HashMap::new(),
            sessions_by_server: HashMap::new(),
            grants_by_server: HashMap::new(),
            stats_by_server: HashMap::new(),
            session_notifier: SessionNotifier::new(),
            view_mode: ViewMode::Terminal,
            sidebar_open: true,
            servers_expanded: true,
            personal_expanded: true,
            team_expanded: true,
            files_expanded: true,
            groups,
            active_group: initial_agent_slot,
            split_open: false,
            next_tab_id: 1,
            next_split_id: 1,
            next_split_branch_id: 1,
            pending_split: None,
            split_drag_active: false,
            pane_settings_popover: None,
            pane_settings_anim_seq: 0,
            settings: desktop_settings,
            settings_path,
            settings_tab: SettingsTab::All,
            settings_tab_anim_seq: 0,
            settings_tab_dir: 1,
            settings_download_input,
            settings_mirror_input,
            settings_ui_state,
            settings_window: None,
            settings_window_focus: None,
            settings_window_opening: false,
            transfers: Vec::new(),
            next_transfer_id: 1,
            transfer_tx,
            transfers_open: false,
            transfers_anim_seq: 0,
            pending_open_transfers: HashSet::new(),
            update_status: UpdateStatus::Idle,
            update_cancel: None,
            update_auto_restart: false,
            update_restart_countdown: None,
            update_restart_seq: 0,
            composer_open: false,
            composer_input,
            file_tree: FileTreeState::default(),
            path_editing: false,
            path_input,
            file_prompt_modal,
            context_menu: ContextMenuState::default(),
            context_menu_window: None,
            palette,
            onboard,
            view_anim_seq: 0,
            sidebar_anim_seq: 0,
            composer_anim_seq: 0,
            tab_anim_seqs: [0, 0],
            closing_sessions: HashMap::new(),
            auto_opened_servers: HashSet::new(),
            probed_agents: HashMap::new(),
            probing_servers: HashSet::new(),
            dir_watch_stop: None,
            dir_watch_key: None,
            agent_follow_tab: None,
            access_server,
            access_modal,
            invite_modal: None,
            qr_copied_key: None,
            access_toast: None,
            main_window: window.window_handle(),
            code_window: None,
            code_window_focus: None,
            code_window_opening: false,
            browser_window: None,
            browser_window_opening: false,
            overlay_window: None,
            toasts: Vec::new(),
            toast_seq: 0,
            external_update_prompted: None,
            server_hover: theme::HoverCrossfade::default(),
            session_hover: theme::HoverCrossfade::default(),
            file_hover: theme::HoverCrossfade::default(),
            tab_hover: theme::HoverCrossfade::default(),
            settings_tab_hover: theme::HoverCrossfade::default(),
            new_session_modal,
            rename_modal,
            confirm_modal: None,
            confirm_modal_window: None,
            confirm_modal_focus_touched: false,
            confirm_cancel_focus: cx.focus_handle().tab_stop(true),
            confirm_secondary_focus: cx.focus_handle().tab_stop(true),
            confirm_primary_focus: cx.focus_handle().tab_stop(true),
            modal_trap_focus: cx.focus_handle(),
            shortcuts_modal: false,
            arcade_view: None,
            root_focus,
            last_menu_fullscreen,
            last_ambient_seed: None,
            ambient_animating: false,
            ambient_debounce_seq: 0,
            sidebar_spring: motion::Spring::snappy(1.0),
            composer_spring: motion::Spring::snappy(0.0),
            chameleon_wash: motion::Spring::silky(1.0),
            island_spring: motion::Spring::bouncy(0.0),
            island_dismissed_sid: None,
            cpu_history: HashMap::new(),
            ram_history: HashMap::new(),
            transfer_speed_history: motion::SparklineHistory::new(24, 1024.0),
            split_ratio_anim: None,
            hub_glint_card: None,
            motion_ticking: false,
            last_motion_tick: std::time::Instant::now(),
            _appearance_sub,
            _activation_sub,
            _focus_lost_sub,
        };

        cx.spawn(async move |this, cx| {
            while let Some(upd) = transfer_rx.recv().await {
                let alive = this.update(cx, |ws, cx| {
                    let mut finished_upload_dir: Option<String> = None;
                    let mut open_when_ready: Option<(String, PathBuf)> = None;
                    let mut open_failed: Option<(String, String)> = None;
                    if let Some(item) = ws.transfers.iter_mut().find(|t| t.id == upd.id) {
                        if matches!(
                            item.state,
                            TransferState::Done | TransferState::Failed | TransferState::Cancelled
                        ) && upd.state == TransferState::Running
                        {
                            return;
                        }
                        if let Some(tr) = upd.transport {
                            item.transport = tr;
                        }
                        item.bytes_done = upd.bytes_done;
                        item.bytes_total = upd.bytes_total;
                        item.speed_bps = upd.speed_bps;
                        if upd.state == TransferState::Running && upd.speed_bps > 0.0 {
                            ws.transfer_speed_history.push(upd.speed_bps as f32);
                        }
                        if item.state != TransferState::Done && upd.state == TransferState::Done {
                            if item.direction == TransferDir::Upload {
                                let parent = item
                                    .remote_path
                                    .rsplit_once('/')
                                    .map(|(p, _)| if p.is_empty() { "/" } else { p })
                                    .unwrap_or("~")
                                    .to_string();
                                finished_upload_dir = Some(parent);
                            } else if ws.pending_open_transfers.remove(&upd.id) {
                                open_when_ready = Some((item.name.clone(), item.local_path.clone()));
                            }
                        } else if matches!(
                            upd.state,
                            TransferState::Failed | TransferState::Cancelled
                        ) && ws.pending_open_transfers.remove(&upd.id)
                        {
                            open_failed = Some((
                                item.name.clone(),
                                upd.error.clone().unwrap_or_else(|| "cancelled".into()),
                            ));
                        }
                        item.state = upd.state;
                        item.error = upd.error;
                    }
                    if let Some(up_dir) = finished_upload_dir {
                        let host = ws
                            .active_session_info(cx)
                            .map(|(h, _, _)| h)
                            .unwrap_or_else(|| ws.active_server.clone());
                        if up_dir == ws.file_tree.root_path {
                            ws.load_tree_root(&host, &up_dir, cx);
                        } else {
                            ws.load_tree_dir(&host, &up_dir, cx);
                        }
                    }
                    if let Some((fname, local_path)) = open_when_ready {
                        match updater::open_local_path(&local_path) {
                            Ok(()) => ws.show_toast(format!("Opened {fname} on PC"), false, cx),
                            Err(e) => ws.show_toast(format!("Failed to open {fname}: {e}"), true, cx),
                        }
                    } else if let Some((fname, err)) = open_failed {
                        ws.show_toast(format!("Cannot open {fname}: {err}"), true, cx);
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();

        ws.connect_all_nodes(cx);
        ws.start_stats_loop(cx);
        ws.start_notification_loop(cx);
        ws.start_auto_update_loop(cx);
        if ws.settings.show_files_in_explorer && !ws.active_server.is_empty() {
            let host = ws.active_server.clone();
            let dir = ws
                .config
                .server_by_host(&host)
                .map(|s| s.default_dir())
                .unwrap_or_else(|| "~".into());
            ws.load_tree_root(&host, &dir, cx);
        }
        let ws_close = cx.entity().downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            if let Some(ent) = ws_close.upgrade() {
                ent.update(cx, |ws, cx| ws.close_child_windows(cx));
            }
            true
        });
        ws.root_focus.focus(window);
        ws
    }

    pub(crate) fn on_system_appearance_changed(
        &mut self,
        appearance: WindowAppearance,
        cx: &mut Context<Self>,
    ) {
        if !theme::set_system_appearance(appearance) {
            return;
        }
        self.view_anim_seq = self.view_anim_seq.wrapping_add(1);
        for group in &self.groups {
            for tab in &group.tabs {
                tab.apply_settings(&self.settings, true, cx);
            }
        }
        cx.refresh_windows();
        cx.notify();
    }

    pub(crate) fn open_settings_window(
        &mut self,
        tab: Option<SettingsTab>,
        cx: &mut Context<Self>,
    ) {
        if let Some(t) = tab {
            self.settings_tab = t;
        } else if self.settings_tab == SettingsTab::All {
            self.settings_tab = SettingsTab::Appearance;
        }
        if let Some(handle) = self.settings_window {
            let focus_res = cx.spawn(async move |_, cx| {
                let _ = cx.update(|cx| {
                    let _ = handle.update(cx, |sw, window, _| {
                        window.activate_window();
                        sw.focus_window(window);
                    });
                });
            });
            focus_res.detach();
            cx.notify();
            return;
        }
        if self.settings_window_opening {
            return;
        }
        self.settings_window_opening = true;
        let ws_ent = cx.entity().clone();
        let ws_close = cx.entity().downgrade();
        let initial_title = self.settings_tab.normalized().label().to_string();
        cx.spawn(async move |this, cx| {
            let _ = cx.update(|cx| {
                let w = theme::sf(760.0).clamp(680.0, 1200.0).round();
                let h = theme::sf(580.0).clamp(500.0, 900.0).round();
                let win_size = size(px(w), px(h));
                let min_size = size(px(640.0), px(460.0));
                let bounds = Bounds::centered(None, win_size, cx);
                let opened = cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        titlebar: Some(crate::window_titlebar_options(initial_title)),
                        window_background: theme::preferred_window_background(),
                        kind: gpui::WindowKind::Floating,
                        is_minimizable: false,
                        is_resizable: true,
                        window_min_size: Some(min_size),
                        app_id: Some("srv-desktop".into()),
                        focus: true,
                        show: true,
                        ..Default::default()
                    },
                    move |window, cx| {
                        let ws_c = ws_close.clone();
                        window.on_window_should_close(cx, move |_, cx| {
                            if let Some(ent) = ws_c.upgrade() {
                                ent.update(cx, |ws, cx| ws.on_settings_window_closed(cx));
                            }
                            true
                        });
                        cx.new(|cx| SettingsWindow::new(ws_ent, window, cx))
                    },
                );
                if let Ok(handle) = opened {
                    crate::window_icon::apply();
                    if let Some(ent) = this.upgrade() {
                        ent.update(cx, |ws, cx| {
                            ws.settings_window_opening = false;
                            ws.settings_window = Some(handle);
                            cx.notify();
                        });
                    }
                } else if let Some(ent) = this.upgrade() {
                    ent.update(cx, |ws, cx| {
                        ws.settings_window_opening = false;
                        // Graceful single-sidebar fallback if OS refuses a second window.
                        ws.set_view_mode(ViewMode::Settings, None, cx);
                    });
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn set_settings_window_focus(&mut self, handle: Option<FocusHandle>) {
        self.settings_window_focus = handle;
    }

    pub(crate) fn on_settings_window_closed(&mut self, cx: &mut Context<Self>) {
        let closed_win = self.settings_window.take().map(Into::into);
        self.settings_window_opening = false;
        self.settings_window_focus = None;
        if closed_win.is_some() && self.confirm_modal_window == closed_win {
            self.confirm_modal = None;
            self.confirm_modal_window = None;
        }
        crate::trim_process_memory();
        cx.notify();
    }

    fn close_settings_window_if_open(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(handle) = self.settings_window.take() {
            let closed_win: AnyWindowHandle = handle.into();
            self.settings_window_opening = false;
            self.settings_window_focus = None;
            if self.confirm_modal_window == Some(closed_win) {
                self.confirm_modal = None;
                self.confirm_modal_window = None;
            }
            let _ = handle.update(cx, |_, w, _| w.remove_window());
            crate::trim_process_memory();
            cx.notify();
            true
        } else {
            false
        }
    }

    pub(crate) fn trigger_update_check(&mut self, cx: &mut Context<Self>) {
        self.check_for_updates(true, cx);
    }

    pub(crate) fn menu_new_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_blocking_overlay(window) {
            return;
        }
        self.open_new_session_modal(window, cx);
    }

    pub(crate) fn menu_open_onboard(
        &mut self,
        tab: OnboardTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.has_blocking_overlay(window) {
            return;
        }
        self.open_onboard_modal(tab, window, cx);
    }

    pub(crate) fn menu_close_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_blocking_overlay(window) {
            return;
        }
        self.close_focused_tab(window, cx);
    }

    pub(crate) fn menu_toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_blocking_overlay(window) {
            return;
        }
        self.toggle_sidebar(cx);
    }

    pub(crate) fn menu_open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_blocking_overlay(window)
            && !(self.palette.open && !self.confirm_modal_in_window(window))
        {
            return;
        }
        self.open_palette(window, cx);
    }

    pub(crate) fn menu_toggle_split(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_blocking_overlay(window) {
            return;
        }
        self.toggle_split(cx);
    }

    pub(crate) fn menu_toggle_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_blocking_overlay(window) {
            return;
        }
        self.toggle_browser_window(cx);
    }

    pub(crate) fn is_sidebar_open(&self) -> bool {
        self.sidebar_open
    }

    pub(crate) fn sync_native_menu_fullscreen(&mut self, is_fullscreen: bool, cx: &mut Context<Self>) {
        if self.last_menu_fullscreen != is_fullscreen {
            self.last_menu_fullscreen = is_fullscreen;
            crate::update_native_menus(self.sidebar_open, is_fullscreen, cx);
        }
    }

    fn sync_secondary_window_backgrounds(
        &self,
        bg: gpui::WindowBackgroundAppearance,
        cx: &mut Context<Self>,
    ) {
        if let Some(h) = self.settings_window {
            let _ = h.update(cx, |_, w, _| w.set_background_appearance(bg));
        }
        if let Some(h) = self.code_window {
            let _ = h.update(cx, |_, w, _| w.set_background_appearance(bg));
        }
        if let Some(h) = self.browser_window {
            let _ = h.update(cx, |_, w, _| w.set_background_appearance(bg));
        }
    }

    pub(crate) fn confirm_modal_focus_handles(&self) -> (&FocusHandle, &FocusHandle, &FocusHandle) {
        (
            &self.confirm_cancel_focus,
            &self.confirm_secondary_focus,
            &self.confirm_primary_focus,
        )
    }

    fn active_non_confirm_modal(&self) -> Option<ActiveBlockingModal> {
        active_non_confirm_modal_from_flags(
            self.shortcuts_modal,
            self.file_prompt_modal.open,
            self.rename_modal.open,
            self.new_session_modal.open,
            self.access_modal.open,
            self.invite_modal.is_some(),
            self.onboard.open,
        )
    }

    fn wrap_modal_focus_trap(&self, modal: AnyElement) -> AnyElement {
        div()
            .id("active-modal-focus-trap")
            .absolute()
            .inset_0()
            .track_focus(&self.modal_trap_focus)
            .child(modal)
            .into_any_element()
    }

    /// Strict keyboard focus trap cycling exclusively among tab stops inside the active
    /// non-confirm blocking modal so Tab / Shift+Tab never leaks to background controls.
    fn cycle_active_modal_focus(&self, reverse: bool, window: &mut Window, cx: &App) {
        let trap = &self.modal_trap_focus;
        step_trapped_focus(
            window,
            reverse,
            4096,
            |w| w.focused(cx),
            |w| trap.contains_focused(w, cx) && !trap.is_focused(w),
            |w| trap.focus(w),
            |w, rev| {
                if rev {
                    w.focus_prev();
                } else {
                    w.focus_next();
                }
            },
        );
    }

    /// Strict keyboard focus trap cycling exclusively among active confirm modal buttons
    /// (Cancel -> [Secondary] -> Primary) so Tab never escapes into the occluded background window.
    pub(crate) fn cycle_confirm_modal_focus(&mut self, reverse: bool, window: &mut Window) {
        let Some(modal) = &self.confirm_modal else {
            return;
        };
        let mut handles: Vec<&FocusHandle> = vec![&self.confirm_cancel_focus];
        if modal.secondary_label.is_some() {
            handles.push(&self.confirm_secondary_focus);
        }
        handles.push(&self.confirm_primary_focus);
        let cur = handles.iter().position(|h| h.is_focused(window));
        let next = next_modal_focus_index(cur, handles.len(), reverse);
        handles[next].focus(window);
        self.confirm_modal_focus_touched = true;
    }

    fn close_child_windows(&mut self, cx: &mut Context<Self>) {
        let code_win = self.code_window.take();
        let settings_win = self.settings_window.take();
        let browser_win = self.browser_window.take();
        let overlay_win = self.overlay_window.take();
        self.code_window_opening = false;
        self.code_window_focus = None;
        self.settings_window_opening = false;
        self.settings_window_focus = None;
        self.browser_window_opening = false;
        if let Some(handle) = code_win {
            let _ = handle.update(cx, |_, w, _| w.remove_window());
        }
        if let Some(handle) = settings_win {
            let _ = handle.update(cx, |_, w, _| w.remove_window());
        }
        if let Some(handle) = browser_win {
            let _ = handle.update(cx, |_, w, _| w.remove_window());
        }
        if let Some(handle) = overlay_win {
            let _ = handle.update(cx, |_, w, _| w.remove_window());
        }
    }

    pub(crate) fn menu_close_main_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_child_windows(cx);
        window.remove_window();
    }

    pub(crate) fn menu_close_window_secondary(
        &mut self,
        secondary_window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active = secondary_window.window_handle();
        if self
            .settings_window
            .is_some_and(|h| AnyWindowHandle::from(h) == active)
        {
            self.on_settings_window_closed(cx);
            secondary_window.remove_window();
            return;
        }
        if let Some(handle) = self.code_window {
            if AnyWindowHandle::from(handle) == active {
                let dock_tabs = !self.settings.open_files_in_window;
                self.on_code_window_closed(dock_tabs, cx);
                secondary_window.remove_window();
                return;
            }
        }
        if let Some(handle) = self.browser_window {
            if AnyWindowHandle::from(handle) == active {
                self.browser_window = None;
                self.browser_window_opening = false;
                secondary_window.remove_window();
                cx.notify();
                return;
            }
        }
        secondary_window.remove_window();
    }

    pub(crate) fn menu_close_active_secondary(
        &mut self,
        secondary_window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.confirm_modal_in_window(secondary_window) {
            return;
        }
        let active = secondary_window.window_handle();
        if self
            .settings_window
            .is_some_and(|h| AnyWindowHandle::from(h) == active)
        {
            self.on_settings_window_closed(cx);
            secondary_window.remove_window();
            return;
        }
        if let Some(handle) = self.code_window {
            if AnyWindowHandle::from(handle) == active {
                let slot = self.group_slot(GroupRole::Code);
                if let Some(idx) = self.groups[slot].active_idx {
                    self.close_tab(slot, idx, Some(secondary_window), cx);
                } else {
                    self.on_code_window_closed(false, cx);
                    secondary_window.remove_window();
                }
                return;
            }
        }
        if let Some(handle) = self.browser_window {
            if AnyWindowHandle::from(handle) == active {
                self.browser_window = None;
                self.browser_window_opening = false;
                secondary_window.remove_window();
                cx.notify();
                return;
            }
        }
        secondary_window.remove_window();
    }

    pub(crate) fn menu_toggle_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_blocking_overlay(window) {
            return;
        }
        self.toggle_composer(window, cx);
    }

    pub(crate) fn menu_show_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.confirm_modal_in_window(window) {
            return;
        }
        self.shortcuts_modal = !self.shortcuts_modal;
        if self.shortcuts_modal {
            self.modal_trap_focus.focus(window);
        } else {
            self.restore_focus(window, cx);
        }
        cx.notify();
    }

    pub(crate) fn menu_open_releases(&mut self, cx: &mut Context<Self>) {
        cx.open_url(updater::RELEASE_PAGE_URL);
    }

    pub(crate) fn menu_toggle_view_mode(
        &mut self,
        target: ViewMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.has_blocking_overlay(window) {
            return;
        }
        if self.view_mode == target {
            self.set_view_mode(ViewMode::Terminal, Some(window), cx);
        } else {
            if target == ViewMode::Access {
                self.access_server = self.active_server.clone();
                self.refresh_grants(self.access_server.clone(), cx);
            }
            self.set_view_mode(target, Some(window), cx);
        }
    }

    fn is_active_server_offline(&self) -> bool {
        self.config
            .server_by_host(&self.active_server)
            .is_some_and(|s| s.is_node() && !self.online_map.get(&s.host).copied().unwrap_or(false))
    }

    fn reconnect_server(&mut self, host: &str, cx: &mut Context<Self>) {
        let Some(srv) = self.config.server_by_host(host).cloned() else {
            return;
        };
        if !srv.is_node() {
            return;
        }
        if let Some(stop_tx) = self.event_stops.remove(host) {
            let _ = stop_tx.send(());
        }
        self.online_map.remove(host);
        self.stats_by_server.remove(host);
        if !self.connect_node(&srv, cx) {
            self.online_map.insert(host.to_string(), false);
        } else if self.settings.show_files_in_explorer && self.active_server == srv.host {
            let dir = if self.file_tree.root_path.is_empty() {
                srv.default_dir()
            } else {
                self.file_tree.root_path.clone()
            };
            self.load_tree_root(&srv.host, &dir, cx);
        }
        cx.notify();
    }

    fn connect_all_nodes(&mut self, cx: &mut Context<Self>) {
        for (_, stop_tx) in self.event_stops.drain() {
            let _ = stop_tx.send(());
        }
        self.clients.clear();

        let servers = self.config.servers.clone();
        for srv in servers {
            if !srv.is_node() {
                continue;
            }
            let _ = self.connect_node(&srv, cx);
        }
    }

    /// Connects a single node server (catalog, stats, and full `/api/events` stream with
    /// notifications, vanished-tab cleanup, closing filter, and auto-open support).
    fn connect_node(&mut self, srv: &Server, cx: &mut Context<Self>) -> bool {
        let Ok(client) = NodeClient::new(srv) else {
            return false;
        };
        let host = srv.host.clone();
        self.clients.insert(host.clone(), client.clone());

        // Fetch initial catalog & system stats.
        let cat_client = client.clone();
        let cat_host = host.clone();
        let (cat_tx, cat_rx) = tokio::sync::oneshot::channel();
        self.rt.spawn(async move {
            let cat = cat_client.catalog().await.ok();
            let stats = cat_client.system_stats().await.ok();
            let _ = cat_tx.send((cat, stats));
        });
        cx.spawn(async move |this, cx| {
            if let Ok((cat, stats)) = cat_rx.await {
                let _ = this.update(cx, |ws, cx| {
                    if let Some(c) = cat {
                        ws.catalog_by_server.insert(cat_host.clone(), c);
                        ws.probe_agents_if_needed(&cat_host, cx);
                    }
                    if let Some(st) = stats {
                        ws.record_telemetry_sample(&cat_host, &st);
                        ws.stats_by_server.insert(cat_host.clone(), st);
                    }
                    cx.notify();
                });
            }
        })
        .detach();

        // Subscribe to live `/api/events` WebSocket stream.
        let (stop_tx, mut ev_rx) = client.spawn_events_stream(self.rt.handle());
        self.event_stops.insert(host.clone(), stop_tx);
        let ev_host = host;
        cx.spawn(async move |this, cx| {
            while let Some(ev) = ev_rx.recv().await {
                let alive = this.update(cx, |ws, cx| {
                    match ev {
                        NodeEvent::Connected => {
                            ws.online_map.insert(ev_host.clone(), true);
                        }
                        NodeEvent::Disconnected(_) => {
                            ws.online_map.insert(ev_host.clone(), false);
                        }
                        NodeEvent::Sessions(list) => {
                            let was_online = ws.online_map.insert(ev_host.clone(), true);

                            // Retire closing markers once the server confirms the session is gone
                            // (or after 10s so a failed close never hides a live remote session forever).
                            let live_ids: HashSet<String> =
                                list.iter().map(|s| s.id.clone()).collect();
                            let now_close = std::time::Instant::now();
                            ws.closing_sessions.retain(|(h, sid), ts| {
                                h != &ev_host
                                    || (live_ids.contains(sid)
                                        && now_close.duration_since(*ts)
                                            < Duration::from_secs(10))
                            });

                            let list: Vec<SessionInfo> = list
                                .into_iter()
                                .filter(|s| {
                                    !ws.closing_sessions
                                        .contains_key(&(ev_host.clone(), s.id.clone()))
                                })
                                .collect();

                            // Detect question/approval, exit, and work activity across all sessions.
                            let notif_events = ws.session_notifier.update(
                                &ev_host,
                                &list,
                                std::time::Instant::now(),
                            );
                            for nev in notif_events {
                                ws.emit_session_notification(&nev, cx);
                            }

                            // Update metadata in open panes and remove tabs whose session closed on server.
                            let mut vanished: Vec<String> = Vec::new();
                            for group in &ws.groups {
                                for tab in &group.tabs {
                                    if tab.server_host == ev_host {
                                        if let (Some(sid), Some(pane)) =
                                            (tab.session_id(), tab.terminal_pane())
                                        {
                                            if let Some(updated) =
                                                list.iter().find(|s| s.id == sid)
                                            {
                                                let u = updated.clone();
                                                pane.update(cx, |p, cx| {
                                                    p.seen_in_server_list = true;
                                                    p.update_session_meta(u, cx);
                                                });
                                            } else {
                                                let (seen, keep_open, age) = {
                                                    let p = pane.read(cx);
                                                    (
                                                        p.seen_in_server_list,
                                                        p.keep_open_on_exit,
                                                        p.opened_at.elapsed(),
                                                    )
                                                };
                                                if should_close_vanished_tab(
                                                    was_online == Some(true),
                                                    seen,
                                                    keep_open,
                                                    age,
                                                ) {
                                                    vanished.push(sid.to_string());
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            for sid in vanished {
                                ws.close_tabs_for_remote_exit(&ev_host, &sid, cx);
                            }

                            // Skip full Workspace re-render if nothing visible in sidebar/tabs changed
                            // (ignores rapidly changing `updated` timestamps and `preview` lines).
                            let visible_changed = was_online != Some(true)
                                || ws
                                    .sessions_by_server
                                    .get(&ev_host)
                                    .map(|prev| {
                                        prev.len() != list.len()
                                            || prev.iter().zip(list.iter()).any(|(a, b)| {
                                                a.id != b.id
                                                    || a.name != b.name
                                                    || a.dir != b.dir
                                                    || a.agent != b.agent
                                                    || a.worker != b.worker
                                                    || a.exited != b.exited
                                                    || a.waiting != b.waiting
                                                    || a.read_only != b.read_only
                                            })
                                    })
                                    .unwrap_or(true);

                            // Auto-open the first live session ONCE per server connection (never reopen closed last tab).
                            let can_auto_open = ws.settings.auto_open_session
                                && ev_host == ws.active_server
                                && !ws.auto_opened_servers.contains(&ev_host)
                                && ws.total_tabs() == 0;
                            let first_live = list
                                .iter()
                                .find(|s| !s.exited)
                                .or_else(|| list.first())
                                .cloned();
                            ws.sessions_by_server.insert(ev_host.clone(), list);
                            let mut did_auto_open = false;
                            if can_auto_open {
                                if let Some(sess) = first_live {
                                    ws.auto_opened_servers.insert(ev_host.clone());
                                    ws.open_session_tab(&ev_host, sess, false, cx);
                                    did_auto_open = true;
                                }
                            }
                            if !visible_changed && !did_auto_open {
                                return;
                            }
                        }
                        NodeEvent::Grants(grants) => {
                            ws.grants_by_server.insert(ev_host.clone(), grants);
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
        true
    }

    fn start_stats_loop(&mut self, cx: &mut Context<Self>) {
        let (tx, mut rx) = mpsc::unbounded_channel::<(String, SystemStats)>();
        let clients_snapshot: Vec<(String, NodeClient)> = self
            .clients
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        self.rt.spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(6));
            interval.tick().await;
            loop {
                interval.tick().await;
                for (host, client) in &clients_snapshot {
                    if let Ok(st) = client.system_stats().await {
                        if tx.send((host.clone(), st)).is_err() {
                            return;
                        }
                    }
                }
            }
        });
        cx.spawn(async move |this, cx| {
            while let Some((host, st)) = rx.recv().await {
                let alive = this.update(cx, |ws, cx| {
                    let is_active = ws.active_server == host;
                    ws.record_telemetry_sample(&host, &st);
                    ws.stats_by_server.insert(host, st);
                    if is_active {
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

    fn start_notification_loop(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut ticks: u32 = 0;
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(1500))
                    .await;
                ticks = ticks.wrapping_add(1);
                let check_ext_update = ticks % 3 == 0;
                let alive = this.update(cx, |ws, cx| {
                    let done = ws.session_notifier.poll_completed(std::time::Instant::now());
                    for nev in done {
                        ws.emit_session_notification(&nev, cx);
                    }
                    if check_ext_update
                        && !matches!(ws.update_status, UpdateStatus::Applied { .. })
                    {
                        if let Some((newer_ver, target_exe)) =
                            updater::detect_newer_installed_version()
                        {
                            let asset_name = target_exe
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("srv-desktop")
                                .to_string();
                            ws.update_status = UpdateStatus::Applied {
                                version: Some(newer_ver.clone()),
                                asset: asset_name,
                                cli_updated: true,
                                target_exe,
                            };
                            if ws.external_update_prompted.as_deref() != Some(newer_ver.as_str()) {
                                ws.external_update_prompted = Some(newer_ver.clone());
                                if ws.settings.notify_sound {
                                    notifications::play_notification_sound_with(
                                        NotificationKind::Completed,
                                        ws.settings.sound_preset(),
                                        ws.settings.notify_sound_volume,
                                        false,
                                    );
                                }
                                ws.push_toast_inner(
                                    ToastTone::Success,
                                    None,
                                    format!("v{newer_ver}"),
                                    format!("SRV v{newer_ver} ready to restart"),
                                    Some("Click to restart into the installed release".into()),
                                    None,
                                    true,
                                    12000,
                                    cx,
                                );
                            }
                            cx.notify();
                        }
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn emit_session_notification(&mut self, ev: &SessionNotification, cx: &mut Context<Self>) {
        if !self.settings.allows_notification_kind(ev.kind) {
            return;
        }
        let active_win = cx.active_window();
        let app_focused = active_win == Some(self.main_window)
            || self.code_window.map(Into::into) == active_win;
        if app_focused && self.settings.notify_background_only {
            return;
        }
        let visual = self.settings.notify_on_waiting;
        let sound = self.settings.notify_sound && self.settings.notify_sound_volume > 0.01;
        if !visual && !sound {
            return;
        }
        let important = ev.kind.should_play_sound();

        // Only important events (Question, Completed, Stalled/Exited) play audible chimes;
        // intermediate checkpoints (`Bell`) stay visual-only.
        if sound && important {
            notifications::play_notification_sound_with(
                ev.kind,
                self.settings.sound_preset(),
                self.settings.notify_sound_volume,
                false,
            );
        }
        if !visual {
            return;
        }

        let (tone, tag, ttl) = match ev.kind {
            NotificationKind::Question => (ToastTone::Attention, "Question", 6400),
            NotificationKind::Completed => (ToastTone::Success, "Done", 4800),
            NotificationKind::Stalled => (ToastTone::Error, "Stopped", 6400),
            NotificationKind::Exited => (ToastTone::Error, "Exited", 5200),
            NotificationKind::Bell => (ToastTone::Info, "Checkpoint", 3800),
        };
        let label = if ev.title.is_empty() {
            ev.agent.clone()
        } else {
            ev.title.clone()
        };
        let agent = (!ev.agent.trim().is_empty()).then(|| ev.agent.clone());
        let target = if matches!(ev.kind, NotificationKind::Exited) {
            None
        } else {
            Some((ev.server_host.clone(), ev.session_id.clone()))
        };
        let eyebrow = format!("{tag} · {}", ev.server_host);

        if app_focused {
            // Inside focused SRV: ALWAYS show our Apple Communication Notification banner for every
            // sound-worthy event (never play a phantom chime with no visible banner!), and show
            // silent checkpoints only for background tabs.
            let is_active_tab = self
                .active_tab()
                .and_then(|t| {
                    t.session_id()
                        .map(|sid| t.server_host == ev.server_host && sid == ev.session_id)
                })
                .unwrap_or(false);
            if important || !is_active_tab {
                self.push_toast_with_agent(
                    tone,
                    agent,
                    eyebrow,
                    label,
                    ev.detail.clone(),
                    target,
                    ttl,
                    cx,
                );
            }
        } else if !self.settings.notify_system_overlay {
            // User disabled floating desktop overlay / OS push — keep quiet when unfocused.
        } else if notification_overlay::supports_system_overlay() {
            // Background on X11/Windows: render our own floating system-wide GPUI overlay banner
            // directly on the desktop instead of the plain OS notification daemon (with automatic
            // OS fallback if the WM/GPU refuses to open a popup window).
            self.toast_seq = self.toast_seq.wrapping_add(1);
            let card = ToastCardData {
                id: self.toast_seq,
                tone,
                agent,
                eyebrow,
                title: label,
                detail: ev.detail.clone(),
                ttl_ms: ttl,
                exiting: false,
                target_session: target,
                restart_on_click: false,
            };
            self.push_system_overlay_card(
                card,
                if important { Some(ev.clone()) } else { None },
                sound,
                cx,
            );
        } else if important {
            // Wayland background fallback: only for important events (never checkpoints, never while focused).
            notifications::dispatch_os_fallback(ev, sound);
        }
    }

    fn push_system_overlay_card(
        &mut self,
        card: ToastCardData,
        os_fallback: Option<SessionNotification>,
        suppress_os_sound: bool,
        cx: &mut Context<Self>,
    ) {
        let main_win = self.main_window;
        cx.spawn(async move |this, cx| {
            let _ = cx.update(|cx| {
                let existing = this.upgrade().and_then(|e| e.read(cx).overlay_window);
                if let Some(handle) = existing {
                    if handle
                        .update(cx, |ov, window, cx| {
                            ov.push_card(card.clone(), window, cx);
                        })
                        .is_ok()
                    {
                        return;
                    }
                }
                let ws_click = this.clone();
                let ws_closed = this.clone();
                let on_click = std::rc::Rc::new(move |clicked: ToastCardData, cx: &mut App| {
                    let ws_c = ws_click.clone();
                    cx.defer(move |cx| {
                        cx.activate(true);
                        let _ = main_win.update(cx, |_, window, cx| {
                            window.activate_window();
                            if let Some(ws_ent) = ws_c.upgrade() {
                                ws_ent.update(cx, |ws, cx| {
                                    if clicked.restart_on_click {
                                        ws.restart_for_update(cx);
                                        return;
                                    }
                                    if let Some((ref h, ref sid)) = clicked.target_session {
                                        ws.jump_to_notification_session(h, sid, window, cx);
                                    }
                                });
                            }
                        });
                    });
                });
                let on_closed = std::rc::Rc::new(move |cx: &mut App| {
                    if let Some(ws_ent) = ws_closed.upgrade() {
                        ws_ent.update(cx, |ws, _| {
                            ws.overlay_window = None;
                        });
                    }
                });
                let opened = notification_overlay::open_overlay_window(
                    card.clone(),
                    on_click,
                    on_closed,
                    cx,
                );
                if opened.is_some() {
                    if let Some(ws_ent) = this.upgrade() {
                        ws_ent.update(cx, |ws, _| {
                            ws.overlay_window = opened;
                        });
                    }
                } else if let Some(ev) = os_fallback {
                    // Never lose a sound-worthy notification if the compositor rejects PopUp.
                    notifications::dispatch_os_fallback(&ev, suppress_os_sound);
                } else if let Some(ws_ent) = this.upgrade() {
                    ws_ent.update(cx, |ws, cx| {
                        ws.push_toast_with_agent(
                            card.tone,
                            card.agent,
                            card.eyebrow,
                            card.title,
                            card.detail,
                            card.target_session,
                            card.ttl_ms,
                            cx,
                        );
                    });
                }
            });
        })
        .detach();
    }

    pub fn palette_query_changed(&mut self, cx: &mut Context<Self>) {
        self.palette.selected = 0;
        cx.notify();
    }

    fn reload_config(&mut self, cx: &mut Context<Self>) {
        if let Ok(cfg) = config::load_or_empty(&self.config_path) {
            self.config = cfg;
            if self.config.server_by_host(&self.active_server).is_none() {
                self.active_server = self
                    .config
                    .node_servers()
                    .first()
                    .map(|s| s.host.clone())
                    .or_else(|| self.config.servers.first().map(|s| s.host.clone()))
                    .unwrap_or_default();
            }
            if self.access_server.is_empty() {
                self.access_server = self.active_server.clone();
            }
            self.connect_all_nodes(cx);
            cx.notify();
        }
    }

    fn group_slot(&self, role: GroupRole) -> usize {
        if self.groups[0].role == role {
            0
        } else {
            1
        }
    }

    fn total_tabs(&self) -> usize {
        self.groups[0].tabs.len() + self.groups[1].tabs.len()
    }

    fn visible_single_slot(&self) -> usize {
        if self.code_window.is_some() {
            return self.group_slot(GroupRole::Agent);
        }
        if !self.groups[self.active_group].is_empty() {
            self.active_group
        } else if !self.groups[1 - self.active_group].is_empty() {
            1 - self.active_group
        } else {
            self.active_group
        }
    }

    fn active_tab(&self) -> Option<&OpenTab> {
        self.groups[self.active_group]
            .active_tab()
            .or_else(|| self.groups[1 - self.active_group].active_tab())
    }

    fn active_pane(&self) -> Option<Entity<TerminalPane>> {
        if let Some(pane) = self.groups[self.active_group]
            .active_tab()
            .and_then(|t| t.terminal_pane())
        {
            return Some(pane);
        }
        // If focused on the File View side of a split, prefer a terminal partner in the same split.
        if let Some((_, indices, _)) = self.groups[self.active_group].active_split() {
            for idx in indices {
                if let Some(pane) = self.groups[self.active_group]
                    .tabs
                    .get(idx)
                    .and_then(|t| t.terminal_pane())
                {
                    return Some(pane);
                }
            }
        }
        if let Some(pane) = self.groups[1 - self.active_group]
            .active_tab()
            .and_then(|t| t.terminal_pane())
        {
            return Some(pane);
        }
        for group in &self.groups {
            if let Some(pane) = group.tabs.iter().find_map(|t| t.terminal_pane()) {
                return Some(pane);
            }
        }
        None
    }

    fn active_editor(&self) -> Option<Entity<EditorPane>> {
        self.groups[self.active_group]
            .active_tab()
            .and_then(|t| t.editor_pane())
    }

    fn persist_layout(&mut self) {
        self.settings.clamp();
        let _ = settings::save_atomic(&self.settings_path, &self.settings);
    }

    fn record_recent_dir(&mut self, server_host: &str, dir: &str) {
        if self.settings.record_recent_dir(server_host, dir) {
            self.persist_layout();
        }
    }

    fn preferred_dir_for_server(&self, host: &str) -> String {
        if self.file_tree.server_host == host && !self.file_tree.root_path.trim().is_empty() {
            return self.file_tree.root_path.clone();
        }
        if let Some(recent) = self.settings.recent_dirs.get(host).and_then(|v| v.first()) {
            if !recent.trim().is_empty() {
                return recent.clone();
            }
        }
        self.config
            .server_by_host(host)
            .map(|s| s.default_dir())
            .unwrap_or_else(|| "~".into())
    }

    fn alloc_tab_id(&mut self) -> u64 {
        let id = self.next_tab_id;
        self.next_tab_id = self.next_tab_id.wrapping_add(1).max(1);
        id
    }

    fn swap_blocks(&mut self, cx: &mut Context<Self>) {
        if let Some((sid, _, _)) = self.groups[self.active_group].active_split() {
            self.rotate_or_reverse_chrome_split(self.active_group, sid, cx);
            return;
        }
        self.groups.swap(0, 1);
        self.active_group = 1 - self.active_group;
        self.settings.swap_blocks = self.groups[0].role == GroupRole::Agent;
        self.view_anim_seq = self.view_anim_seq.wrapping_add(1);
        self.persist_layout();
        cx.notify();
    }

    fn dock_sidebar(&mut self, right: bool, cx: &mut Context<Self>) {
        if self.settings.sidebar_right == right {
            return;
        }
        self.settings.sidebar_right = right;
        self.sidebar_anim_seq = self.sidebar_anim_seq.wrapping_add(1);
        self.persist_layout();
        cx.notify();
    }

    fn reorder_explorer_section(
        &mut self,
        from: SidebarSection,
        to: SidebarSection,
        cx: &mut Context<Self>,
    ) {
        if reorder_keys(&mut self.settings.explorer_order, from.key(), to.key()) {
            self.persist_layout();
            cx.notify();
        }
    }

    fn reorder_session(
        &mut self,
        from_id: &str,
        to_id: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let host = self.active_server.clone();
        if host.is_empty() {
            return;
        }
        let mut live = self
            .sessions_by_server
            .get(&host)
            .cloned()
            .unwrap_or_default();
        if let Some(existing) = self.settings.session_order.get(&host) {
            sidebar::sort_sessions_by_order(&mut live, existing);
        }
        let visible_ids: Vec<String> = live.iter().map(|s| s.id.clone()).collect();
        let entry = self.settings.session_order.entry(host).or_default();
        if reorder_session_ids(entry, &visible_ids, from_id, to_id) {
            self.persist_layout();
            cx.notify();
        }
    }

    fn clear_pending_split_if_invalid(&mut self) {
        if let Some(ps) = self.pending_split {
            let valid = ps.slot < 2
                && self.groups[ps.slot]
                    .index_of_tab_id(ps.anchor_tab_id)
                    .is_some_and(|aidx| {
                        self.groups[ps.slot].active_idx == Some(aidx)
                            || self.groups[ps.slot]
                                .active_split()
                                .is_some_and(|(_, idxs, _)| idxs.contains(&aidx))
                    });
            if !valid {
                self.pending_split = None;
            }
        }
        if let Some(ref pop) = self.pane_settings_popover {
            let valid = pop.slot < 2
                && self.groups[pop.slot].index_of_tab_id(pop.tab_id).is_some();
            if !valid {
                self.pane_settings_popover = None;
            }
        }
    }

    fn find_tab_by_terminal_pane(&self, pane: &Entity<TerminalPane>) -> Option<(usize, usize)> {
        let target_id = pane.entity_id();
        for (slot, group) in self.groups.iter().enumerate() {
            for (idx, tab) in group.tabs.iter().enumerate() {
                if tab.terminal_pane().is_some_and(|p| p.entity_id() == target_id) {
                    return Some((slot, idx));
                }
            }
        }
        None
    }

    fn find_tab_by_editor_pane(&self, pane: &Entity<EditorPane>) -> Option<(usize, usize)> {
        let target_id = pane.entity_id();
        for (slot, group) in self.groups.iter().enumerate() {
            for (idx, tab) in group.tabs.iter().enumerate() {
                if tab.editor_pane().is_some_and(|p| p.entity_id() == target_id) {
                    return Some((slot, idx));
                }
            }
        }
        None
    }

    fn pane_effective_font_size(&self, tab: &OpenTab) -> f32 {
        let key = tab.pane_settings_key();
        let fallback = if tab.editor_pane().is_some() {
            self.settings.editor_font_size
        } else {
            self.settings.terminal_font_size
        };
        self.settings
            .pane_settings
            .get(&key)
            .and_then(|o| o.font_size)
            .unwrap_or(fallback)
            .clamp(6.0, 24.0)
    }

    fn pane_has_custom_settings(&self, tab: &OpenTab) -> bool {
        let key = tab.pane_settings_key();
        self.settings
            .pane_settings
            .get(&key)
            .is_some_and(|o| !o.is_empty())
    }

    fn update_pane_settings(
        &mut self,
        slot: usize,
        tab_id: u64,
        mutate: impl FnOnce(&mut settings::PaneSettingsOverride),
        cx: &mut Context<Self>,
    ) {
        let Some(idx) = self.groups.get(slot).and_then(|g| g.index_of_tab_id(tab_id)) else {
            return;
        };
        let key = self.groups[slot].tabs[idx].pane_settings_key();
        let entry = self.settings.pane_settings.entry(key.clone()).or_default();
        mutate(entry);
        entry.clamp();
        if entry.is_empty() {
            self.settings.pane_settings.remove(&key);
        }
        self.groups[slot].tabs[idx].apply_settings(&self.settings, false, cx);
        self.persist_layout();
        cx.notify();
    }

    fn adjust_pane_font_size(
        &mut self,
        slot: usize,
        tab_id: u64,
        delta: Option<f32>,
        cx: &mut Context<Self>,
    ) {
        let Some(idx) = self.groups.get(slot).and_then(|g| g.index_of_tab_id(tab_id)) else {
            return;
        };
        let tab = &self.groups[slot].tabs[idx];
        let base = if tab.editor_pane().is_some() {
            self.settings.editor_font_size
        } else {
            self.settings.terminal_font_size
        };
        let cur = self.pane_effective_font_size(tab);
        let next_override = match delta {
            Some(d) => {
                let target = (((cur + d).clamp(6.0, 24.0)) * 2.0).round() / 2.0;
                if (target - base).abs() < 0.05 {
                    None
                } else {
                    Some(target)
                }
            }
            None => None,
        };
        self.update_pane_settings(slot, tab_id, |ov| ov.font_size = next_override, cx);
        if let Some(tab) = self.groups.get(slot).and_then(|g| g.tabs.get(idx)) {
            let eff = self.pane_effective_font_size(tab);
            let msg = if next_override.is_some() {
                format!("Pane font: {eff:.1} pt")
            } else {
                format!("Pane font reset ({eff:.1} pt)")
            };
            if let Some(tp) = tab.terminal_pane() {
                tp.update(cx, |p, cx| p.set_toast(msg, false, cx));
            } else if let Some(ep) = tab.editor_pane() {
                ep.update(cx, |p, cx| p.set_toast(msg, false, cx));
            }
        }
    }

    fn reset_pane_settings(&mut self, slot: usize, tab_id: u64, cx: &mut Context<Self>) {
        let Some(idx) = self.groups.get(slot).and_then(|g| g.index_of_tab_id(tab_id)) else {
            return;
        };
        let key = self.groups[slot].tabs[idx].pane_settings_key();
        self.settings.pane_settings.remove(&key);
        self.groups[slot].tabs[idx].apply_settings(&self.settings, false, cx);
        self.persist_layout();
        cx.notify();
    }

    fn open_pane_settings_popover(
        &mut self,
        slot: usize,
        tab_id: u64,
        pos: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if slot >= 2 || self.groups[slot].index_of_tab_id(tab_id).is_none() {
            return;
        }
        self.context_menu.close();
        self.context_menu_window = None;
        self.pane_settings_anim_seq = self.pane_settings_anim_seq.wrapping_add(1);
        self.pane_settings_popover = Some(PaneSettingsPopover {
            slot,
            tab_id,
            position: pos,
            window: window.window_handle(),
            anim_seq: self.pane_settings_anim_seq,
        });
        cx.notify();
    }

    fn pair_tabs_in_slot(
        &mut self,
        slot: usize,
        anchor_idx: usize,
        other_idx: usize,
        side: SplitSide,
        orientation: SplitOrientation,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> bool {
        if slot >= 2 {
            return false;
        }
        self.pending_split = None;
        let ratio = self.settings.split_ratio;
        let sid = self.groups[slot].add_to_split(
            anchor_idx,
            other_idx,
            side,
            orientation,
            ratio,
            &mut self.next_split_id,
            &mut self.next_split_branch_id,
        );
        if sid.is_none() {
            return false;
        }
        self.active_group = slot;
        self.tab_anim_seqs[slot] = self.tab_anim_seqs[slot].wrapping_add(1);
        if let Some(idx) = self.groups[slot].active_idx {
            if let Some(w) = window {
                if let Some(tab) = self.groups[slot].tabs.get(idx) {
                    tab.focus(w, cx);
                }
            }
            self.sync_explorer_to_session_tab(slot, idx, cx);
        }
        self.sync_dir_activity_watch(cx);
        cx.notify();
        true
    }

    fn replace_tab_in_split_in_slot(
        &mut self,
        slot: usize,
        target_idx: usize,
        new_idx: usize,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> bool {
        if slot >= 2 {
            return false;
        }
        self.pending_split = None;
        let sid = self.groups[slot].replace_in_split(target_idx, new_idx);
        if sid.is_none() {
            return false;
        }
        self.active_group = slot;
        self.tab_anim_seqs[slot] = self.tab_anim_seqs[slot].wrapping_add(1);
        if let Some(idx) = self.groups[slot].active_idx {
            if let Some(w) = window {
                if let Some(tab) = self.groups[slot].tabs.get(idx) {
                    tab.focus(w, cx);
                }
            }
            self.sync_explorer_to_session_tab(slot, idx, cx);
        }
        self.sync_dir_activity_watch(cx);
        cx.notify();
        true
    }

    fn swap_tabs_in_split_in_slot(
        &mut self,
        slot: usize,
        idx_a: usize,
        idx_b: usize,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> bool {
        if slot >= 2 || !self.groups[slot].swap_in_split(idx_a, idx_b) {
            return false;
        }
        self.active_group = slot;
        self.tab_anim_seqs[slot] = self.tab_anim_seqs[slot].wrapping_add(1);
        if let Some(idx) = self.groups[slot].active_idx {
            if let Some(w) = window {
                if let Some(tab) = self.groups[slot].tabs.get(idx) {
                    tab.focus(w, cx);
                }
            }
            self.sync_explorer_to_session_tab(slot, idx, cx);
        }
        cx.notify();
        true
    }

    fn detach_tab_from_split(&mut self, slot: usize, tab_idx: usize, cx: &mut Context<Self>) {
        if slot < 2 && self.groups[slot].detach_tab_from_split(tab_idx) {
            self.clear_pending_split_if_invalid();
            self.tab_anim_seqs[slot] = self.tab_anim_seqs[slot].wrapping_add(1);
            self.view_anim_seq = self.view_anim_seq.wrapping_add(1);
            cx.notify();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn split_tab_with_target(
        &mut self,
        from_group: usize,
        from_idx: usize,
        target_slot: usize,
        target_tab_id: Option<u64>,
        side: SplitSide,
        orientation: SplitOrientation,
        replace_target: bool,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if from_group >= 2 || target_slot >= 2 || from_idx >= self.groups[from_group].tabs.len() {
            return;
        }
        let mut other_idx = from_idx;
        if from_group != target_slot {
            self.groups[from_group].detach_tab_from_split(from_idx);
            let mut tab = self.groups[from_group].tabs.remove(from_idx);
            tab.split_id = None;
            let from_len = self.groups[from_group].tabs.len();
            adjust_active_on_close(&mut self.groups[from_group].active_idx, from_idx, from_len);
            self.groups[from_group].cleanup_orphan_splits();
            other_idx = self.groups[target_slot].tabs.len();
            self.groups[target_slot].tabs.push(tab);
            if self.groups[from_group].is_empty() {
                self.split_open = false;
            }
        }
        let other_tid = self.groups[target_slot].tabs[other_idx].id;
        if target_tab_id == Some(other_tid) {
            return;
        }
        let explicit_anchor = target_tab_id
            .and_then(|tid| self.groups[target_slot].index_of_tab_id(tid))
            .filter(|&a| a != other_idx);

        if replace_target {
            if let Some(anchor_idx) = explicit_anchor {
                if self.groups[target_slot].tabs[anchor_idx].split_id.is_some() {
                    self.replace_tab_in_split_in_slot(
                        target_slot,
                        anchor_idx,
                        other_idx,
                        window,
                        cx,
                    );
                    return;
                }
            }
        }

        let anchor_idx = if let Some(a) = explicit_anchor {
            a
        } else if let Some(ps) = self.pending_split.filter(|p| p.slot == target_slot) {
            if let Some(a) = self.groups[target_slot]
                .index_of_tab_id(ps.anchor_tab_id)
                .filter(|&a| a != other_idx)
            {
                a
            } else {
                self.groups[target_slot].active_idx.unwrap_or(0)
            }
        } else if let Some((_, indices, _)) = self.groups[target_slot].active_split() {
            if let Some(act) = self.groups[target_slot].active_idx.filter(|&a| a != other_idx) {
                act
            } else if let Some(&other_in_split) = indices.iter().find(|&&i| i != other_idx) {
                other_in_split
            } else {
                return;
            }
        } else if let Some(active) = self.groups[target_slot].active_idx {
            if active != other_idx {
                active
            } else if other_idx > 0 {
                other_idx - 1
            } else if self.groups[target_slot].tabs.len() > 1 {
                1
            } else {
                let anchor_tid = self.groups[target_slot].tabs[other_idx].id;
                self.pending_split = Some(PendingSplit {
                    slot: target_slot,
                    anchor_tab_id: anchor_tid,
                    side,
                    orientation,
                    replace_anchor: false,
                });
                self.active_group = target_slot;
                cx.notify();
                return;
            }
        } else {
            self.groups[target_slot].active_idx = Some(other_idx);
            self.active_group = target_slot;
            cx.notify();
            return;
        };
        self.pair_tabs_in_slot(
            target_slot,
            anchor_idx,
            other_idx,
            side,
            orientation,
            window,
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn split_tab_with_active(
        &mut self,
        from_group: usize,
        from_idx: usize,
        target_slot: usize,
        side: SplitSide,
        orientation: SplitOrientation,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.split_tab_with_target(
            from_group,
            from_idx,
            target_slot,
            None,
            side,
            orientation,
            false,
            window,
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn open_session_in_chrome_split_target(
        &mut self,
        server_host: &str,
        session: SessionInfo,
        target_slot: usize,
        target_tab_id: Option<u64>,
        side: SplitSide,
        orientation: SplitOrientation,
        replace_target: bool,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.transition_view_mode(ViewMode::Terminal, cx);
        let slot = if target_slot < 2 {
            target_slot
        } else {
            self.visible_single_slot()
        };
        if let Some((g, idx)) = self.find_session_tab(server_host, &session.id) {
            self.split_tab_with_target(
                g,
                idx,
                slot,
                target_tab_id,
                side,
                orientation,
                replace_target,
                window,
                cx,
            );
            return;
        }
        let anchor_tid = target_tab_id.or_else(|| self.groups[slot].active_tab().map(|t| t.id));
        self.pending_split = None;
        self.open_session_tab_into_slot(server_host, session, slot, cx);
        let Some(new_idx) = self.groups[slot].active_idx else {
            return;
        };
        let anchor_idx = anchor_tid
            .and_then(|tid| self.groups[slot].index_of_tab_id(tid))
            .filter(|&a| a != new_idx);
        if let Some(a_idx) = anchor_idx {
            if replace_target && self.groups[slot].tabs[a_idx].split_id.is_some() {
                self.replace_tab_in_split_in_slot(slot, a_idx, new_idx, window, cx);
            } else {
                self.pair_tabs_in_slot(slot, a_idx, new_idx, side, orientation, window, cx);
            }
        } else if let Some(w) = window {
            if let Some(tab) = self.groups[slot].tabs.get(new_idx) {
                tab.focus(w, cx);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn open_session_in_chrome_split(
        &mut self,
        server_host: &str,
        session: SessionInfo,
        target_slot: usize,
        side: SplitSide,
        orientation: SplitOrientation,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.open_session_in_chrome_split_target(
            server_host,
            session,
            target_slot,
            None,
            side,
            orientation,
            false,
            window,
            cx,
        );
    }

    fn active_chrome_file_split(&self) -> Option<(usize, u64, usize, u64)> {
        let slot = if self.split_open && self.code_window.is_none() {
            self.active_group
        } else {
            self.visible_single_slot()
        };
        let (sid, indices, _) = self.groups[slot].active_split()?;
        let editor_idx = self.groups[slot]
            .active_idx
            .filter(|&i| {
                indices.contains(&i)
                    && self.groups[slot]
                        .tabs
                        .get(i)
                        .and_then(|t| t.editor_pane())
                        .is_some()
            })
            .or_else(|| {
                indices
                    .into_iter()
                    .find(|&i| self.groups[slot].tabs[i].editor_pane().is_some())
            })?;
        let editor_tid = self.groups[slot].tabs[editor_idx].id;
        Some((slot, sid, editor_idx, editor_tid))
    }

    fn create_editor_pane(
        &self,
        server_host: &str,
        path: String,
        agent_line: Option<(usize, Option<&str>)>,
        cx: &mut Context<Self>,
    ) -> Option<Entity<EditorPane>> {
        let client = self.clients.get(server_host)?.clone();
        let rt_handle = self.rt.handle().clone();
        let host = server_host.to_string();
        let settings_snap = self.settings.clone();
        let pane = cx.new(|cx| {
            let mut ep = EditorPane::new(
                host.clone(),
                path.clone(),
                client,
                rt_handle,
                &settings_snap,
                cx,
            );
            if let Some((ln, note)) = agent_line {
                ep.agent_line = Some(ln.saturating_sub(1));
                ep.last_agent_note = note.map(str::to_string);
            }
            ep
        });
        let ws_ctx = cx.entity().clone();
        let ws_zoom = cx.entity().clone();
        let ws_toast = cx.entity().clone();
        let ws_pc = cx.entity().clone();
        let host_pc = host;
        let path_pc = path;
        let ed_for_ctx = pane.clone();
        let ed_for_zoom = pane.clone();
        pane.update(cx, |e, _| {
            e.set_on_context_menu(move |pos, w, cx| {
                let e_c = ed_for_ctx.clone();
                let ws_c = ws_ctx.clone();
                w.defer(cx, move |w, cx| {
                    ws_c.update(cx, |ws, cx| ws.show_editor_menu(e_c, pos, w, cx));
                });
            });
            e.set_on_zoom(move |delta, w, cx| {
                let e_z = ed_for_zoom.clone();
                let ws_z = ws_zoom.clone();
                w.defer(cx, move |_, cx| {
                    ws_z.update(cx, |ws, cx| {
                        if let Some((slot, idx)) = ws.find_tab_by_editor_pane(&e_z) {
                            let tid = ws.groups[slot].tabs[idx].id;
                            ws.adjust_pane_font_size(slot, tid, Some(delta), cx);
                        }
                    });
                });
            });
            e.set_on_toast(move |msg, is_err, cx| {
                let ws_t = ws_toast.clone();
                cx.spawn(async move |cx| {
                    let _ = ws_t.update(cx, |ws, cx| ws.show_toast(msg, is_err, cx));
                })
                .detach();
            });
            e.set_on_open_on_pc(move |w, cx| {
                let ws_o = ws_pc.clone();
                let h = host_pc.clone();
                let p = path_pc.clone();
                w.defer(cx, move |_, cx| {
                    ws_o.update(cx, |ws, cx| ws.open_file_on_pc(&h, p, cx));
                });
            });
        });
        Some(pane)
    }

    #[allow(clippy::too_many_arguments)]
    fn open_file_in_chrome_split_target(
        &mut self,
        server_host: &str,
        path: String,
        target_slot: usize,
        target_tab_id: Option<u64>,
        side: SplitSide,
        orientation: SplitOrientation,
        replace_target: bool,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.transition_view_mode(ViewMode::Terminal, cx);
        if self
            .agent_follow_tab
            .as_ref()
            .is_some_and(|(h, p)| h == server_host && p == &path)
        {
            self.agent_follow_tab = None;
        }
        let slot = if target_slot < 2 {
            target_slot
        } else {
            self.visible_single_slot()
        };
        let code_slot = self.group_slot(GroupRole::Code);
        if let Some((g, idx)) = self.find_editor_tab(server_host, &path) {
            let pulled_from_code_win = self.code_window.is_some() && g == code_slot && g != slot;
            self.split_tab_with_target(
                g,
                idx,
                slot,
                target_tab_id,
                side,
                orientation,
                replace_target,
                window,
                cx,
            );
            if pulled_from_code_win && self.groups[code_slot].is_empty() {
                self.dock_code_window(cx);
            }
            return;
        }
        let anchor_tid = target_tab_id.or_else(|| self.groups[slot].active_tab().map(|t| t.id));
        let Some(pane) = self.create_editor_pane(server_host, path.clone(), None, cx) else {
            return;
        };
        self.pending_split = None;
        let tab_flags = pane.read(cx).tab_flags();
        let tab_id = self.alloc_tab_id();
        let new_idx = self.groups[slot].tabs.len();
        self.groups[slot].tabs.push(OpenTab {
            id: tab_id,
            server_host: server_host.to_string(),
            kind: TabKind::Editor {
                path,
                pane,
                tab_flags,
            },
            split_id: None,
        });
        self.groups[slot].active_idx = Some(new_idx);
        self.tab_anim_seqs[slot] = self.tab_anim_seqs[slot].wrapping_add(1);
        let anchor_idx = anchor_tid
            .and_then(|tid| self.groups[slot].index_of_tab_id(tid))
            .filter(|&a| a != new_idx);
        if let Some(a_idx) = anchor_idx {
            if replace_target && self.groups[slot].tabs[a_idx].split_id.is_some() {
                self.replace_tab_in_split_in_slot(slot, a_idx, new_idx, window, cx);
            } else {
                self.pair_tabs_in_slot(slot, a_idx, new_idx, side, orientation, window, cx);
            }
        } else {
            self.active_group = slot;
            if let Some(w) = window {
                if let Some(tab) = self.groups[slot].tabs.get(new_idx) {
                    tab.focus(w, cx);
                }
            }
            self.sync_dir_activity_watch(cx);
            cx.notify();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn open_file_in_chrome_split(
        &mut self,
        server_host: &str,
        path: String,
        target_slot: usize,
        side: SplitSide,
        orientation: SplitOrientation,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.open_file_in_chrome_split_target(
            server_host,
            path,
            target_slot,
            None,
            side,
            orientation,
            false,
            window,
            cx,
        );
    }

    fn open_file_into_slot(
        &mut self,
        server_host: &str,
        path: String,
        target: usize,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.transition_view_mode(ViewMode::Terminal, cx);
        if target >= 2 {
            return;
        }
        let code_slot = self.group_slot(GroupRole::Code);
        if let Some((g, idx)) = self.find_editor_tab(server_host, &path) {
            if g == target {
                self.activate_tab_in_group(g, idx, window, cx);
                return;
            }
            let pulled_from_code_win = self.code_window.is_some() && g == code_slot;
            self.groups[g].detach_tab_from_split(idx);
            let mut tab = self.groups[g].tabs.remove(idx);
            tab.split_id = None;
            let from_len = self.groups[g].tabs.len();
            adjust_active_on_close(&mut self.groups[g].active_idx, idx, from_len);
            self.groups[g].cleanup_orphan_splits();
            let new_idx = self.groups[target].tabs.len();
            self.groups[target].tabs.push(tab);
            if pulled_from_code_win && self.groups[code_slot].is_empty() {
                self.dock_code_window(cx);
            }
            self.activate_tab_in_group(target, new_idx, window, cx);
            return;
        }
        let Some(pane) = self.create_editor_pane(server_host, path.clone(), None, cx) else {
            return;
        };
        let tab_flags = pane.read(cx).tab_flags();
        let tab_id = self.alloc_tab_id();
        let new_idx = self.groups[target].tabs.len();
        self.groups[target].tabs.push(OpenTab {
            id: tab_id,
            server_host: server_host.to_string(),
            kind: TabKind::Editor {
                path,
                pane,
                tab_flags,
            },
            split_id: None,
        });
        self.activate_tab_in_group(target, new_idx, window, cx);
    }

    fn ensure_file_tree_loaded(&mut self, cx: &mut Context<Self>) {
        if self.file_tree.root_path.is_empty() && !self.active_server.is_empty() {
            let host = self.active_server.clone();
            if self.clients.contains_key(&host) {
                let dir = self.preferred_dir_for_server(&host);
                self.load_tree_root(&host, &dir, cx);
            }
        }
    }

    fn start_pending_split_on_tab(
        &mut self,
        slot: usize,
        anchor_tab_id: u64,
        side: SplitSide,
        orientation: SplitOrientation,
        replace_anchor: bool,
        cx: &mut Context<Self>,
    ) {
        if slot >= 2 {
            return;
        }
        let Some(anchor_idx) = self.groups[slot].index_of_tab_id(anchor_tab_id) else {
            return;
        };
        if !replace_anchor {
            if let Some(sid) = self.groups[slot].tabs[anchor_idx].split_id {
                let count = self.groups[slot]
                    .splits
                    .get(&sid)
                    .map(|l| l.leaf_count())
                    .unwrap_or(0);
                if count >= MAX_SPLIT_PANES {
                    self.show_toast("Split View supports up to 4 panes (replace or close one first)", false, cx);
                    return;
                }
            }
        }
        self.groups[slot].active_idx = Some(anchor_idx);
        self.pending_split = Some(PendingSplit {
            slot,
            anchor_tab_id,
            side,
            orientation,
            replace_anchor,
        });
        self.active_group = slot;
        self.ensure_file_tree_loaded(cx);
        self.view_anim_seq = self.view_anim_seq.wrapping_add(1);
        cx.notify();
    }

    fn arrange_quad_split(&mut self, slot: usize, cx: &mut Context<Self>) {
        if slot >= 2 {
            return;
        }
        self.transition_view_mode(ViewMode::Terminal, cx);
        self.pending_split = None;
        let mut tab_ids: Vec<u64> = Vec::with_capacity(MAX_SPLIT_PANES);
        if let Some((_, indices, _)) = self.groups[slot].active_split() {
            for idx in indices {
                let tid = self.groups[slot].tabs[idx].id;
                if !tab_ids.contains(&tid) {
                    tab_ids.push(tid);
                }
            }
        } else if let Some(active) = self.groups[slot].active_tab() {
            tab_ids.push(active.id);
        }
        for tab in &self.groups[slot].tabs {
            if tab_ids.len() >= MAX_SPLIT_PANES {
                break;
            }
            if !tab_ids.contains(&tab.id) {
                tab_ids.push(tab.id);
            }
        }
        // Pull additional live sessions on the active server into tabs so 2x2 grid fills automatically.
        if tab_ids.len() < MAX_SPLIT_PANES && !self.active_server.is_empty() {
            let host = self.active_server.clone();
            let mut candidates = self
                .sessions_by_server
                .get(&host)
                .cloned()
                .unwrap_or_default();
            if let Some(order) = self.settings.session_order.get(&host) {
                sidebar::sort_sessions_by_order(&mut candidates, order);
            }
            candidates.retain(|s| !s.exited);
            for sess in candidates {
                if tab_ids.len() >= MAX_SPLIT_PANES {
                    break;
                }
                if let Some((g, idx)) = self.find_session_tab(&host, &sess.id) {
                    if g == slot {
                        let tid = self.groups[slot].tabs[idx].id;
                        if !tab_ids.contains(&tid) {
                            tab_ids.push(tid);
                        }
                    }
                    continue;
                }
                self.open_session_tab_into_slot(&host, sess, slot, cx);
                if let Some(tid) = self.groups[slot].active_tab().map(|t| t.id) {
                    if !tab_ids.contains(&tid) {
                        tab_ids.push(tid);
                    }
                }
            }
        }
        if tab_ids.len() >= 2 {
            self.groups[slot].arrange_quad(
                &tab_ids,
                &mut self.next_split_id,
                &mut self.next_split_branch_id,
            );
            self.active_group = slot;
            self.tab_anim_seqs[slot] = self.tab_anim_seqs[slot].wrapping_add(1);
            self.view_anim_seq = self.view_anim_seq.wrapping_add(1);
            // If fewer than 4 panes exist, open the picker on the last pane so user can add more right away.
            if tab_ids.len() < MAX_SPLIT_PANES {
                if let Some(&last_tid) = tab_ids.last() {
                    let orient = if tab_ids.len() == 2 {
                        SplitOrientation::Vertical
                    } else {
                        SplitOrientation::Horizontal
                    };
                    self.pending_split = Some(PendingSplit {
                        slot,
                        anchor_tab_id: last_tid,
                        side: SplitSide::Second,
                        orientation: orient,
                        replace_anchor: false,
                    });
                    self.ensure_file_tree_loaded(cx);
                }
            }
            self.sync_dir_activity_watch(cx);
            cx.notify();
        } else if let Some(&only_tid) = tab_ids.first() {
            self.start_pending_split_on_tab(
                slot,
                only_tid,
                SplitSide::Second,
                SplitOrientation::Horizontal,
                false,
                cx,
            );
        }
    }

    fn rotate_or_reverse_chrome_split(
        &mut self,
        slot: usize,
        split_id: u64,
        cx: &mut Context<Self>,
    ) {
        if slot >= 2 {
            return;
        }
        let changed = self.groups[slot].rotate_split(split_id);
        if changed {
            self.tab_anim_seqs[slot] = self.tab_anim_seqs[slot].wrapping_add(1);
            self.view_anim_seq = self.view_anim_seq.wrapping_add(1);
            cx.notify();
        }
    }

    fn reverse_chrome_split_branch(
        &mut self,
        slot: usize,
        split_id: u64,
        branch_id: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        if slot < 2 && self.groups[slot].reverse_split(split_id, branch_id) {
            self.tab_anim_seqs[slot] = self.tab_anim_seqs[slot].wrapping_add(1);
            self.view_anim_seq = self.view_anim_seq.wrapping_add(1);
            cx.notify();
        }
    }

    fn toggle_chrome_split_orientation_branch(
        &mut self,
        slot: usize,
        split_id: u64,
        branch_id: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        if slot < 2 && self.groups[slot].toggle_split_orientation(split_id, branch_id) {
            self.view_anim_seq = self.view_anim_seq.wrapping_add(1);
            cx.notify();
        }
    }

    fn equalize_chrome_split(&mut self, slot: usize, split_id: u64, cx: &mut Context<Self>) {
        if slot >= 2 {
            return;
        }
        let instant = self.settings.reduced_motion || theme::reduced_motion();
        if instant {
            if self.groups[slot].equalize_split(split_id) {
                self.settings.split_ratio = 0.50;
                self.persist_layout();
                cx.notify();
            }
            return;
        }
        if let Some(layout) = self.groups[slot].splits.get(&split_id) {
            let mut starts: Vec<(u64, f32)> = Vec::new();
            collect_branch_ratios(&layout.root, &mut starts);
            if starts.iter().any(|(_, r)| (*r - 0.50).abs() > 0.005) {
                let mut sp = motion::Spring::snappy(0.0);
                sp.set_target(1.0, false);
                self.split_ratio_anim = Some((slot, split_id, starts, sp));
                self.settings.split_ratio = 0.50;
                self.persist_layout();
                self.ensure_workspace_motion_ticker(cx);
                cx.notify();
            }
        }
    }

    fn separate_chrome_split(&mut self, slot: usize, split_id: u64, cx: &mut Context<Self>) {
        if slot < 2 && self.groups[slot].separate_split(split_id) {
            self.clear_pending_split_if_invalid();
            self.view_anim_seq = self.view_anim_seq.wrapping_add(1);
            cx.notify();
        }
    }

    fn reset_chrome_split_branch_ratio(
        &mut self,
        slot: usize,
        split_id: u64,
        branch_id: u64,
        cx: &mut Context<Self>,
    ) {
        if slot >= 2 {
            return;
        }
        let instant = self.settings.reduced_motion || theme::reduced_motion();
        if instant {
            if let Some(layout) = self.groups[slot].splits.get_mut(&split_id) {
                if layout.root.set_branch_ratio(branch_id, 0.50) {
                    self.settings.split_ratio = 0.50;
                    self.persist_layout();
                    cx.notify();
                }
            }
            return;
        }
        if let Some(layout) = self.groups[slot].splits.get(&split_id) {
            let mut starts: Vec<(u64, f32)> = Vec::new();
            collect_branch_ratios(&layout.root, &mut starts);
            starts.retain(|(id, r)| *id == branch_id && (*r - 0.50).abs() > 0.005);
            if !starts.is_empty() {
                let mut sp = motion::Spring::snappy(0.0);
                sp.set_target(1.0, false);
                self.split_ratio_anim = Some((slot, split_id, starts, sp));
                self.settings.split_ratio = 0.50;
                self.persist_layout();
                self.ensure_workspace_motion_ticker(cx);
                cx.notify();
            }
        }
    }

    fn close_tab_by_id(
        &mut self,
        slot: usize,
        tab_id: u64,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if let Some(idx) = self.groups.get(slot).and_then(|g| g.index_of_tab_id(tab_id)) {
            self.close_tab(slot, idx, window, cx);
        }
    }

    fn show_split_view_menu(
        &mut self,
        slot: usize,
        split_id: u64,
        pos: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(layout) = self.groups.get(slot).and_then(|g| g.splits.get(&split_id)).cloned()
        else {
            return;
        };
        let indices = self.groups[slot].split_indices(split_id);
        let pane_count = indices.len();
        let is_horiz = layout.root.root_orientation() == SplitOrientation::Horizontal;
        let active_tid = self.groups[slot]
            .active_idx
            .filter(|i| indices.contains(i))
            .or_else(|| indices.first().copied())
            .and_then(|i| self.groups[slot].tabs.get(i).map(|t| t.id));
        let split_file: Option<(String, String)> = indices.iter().find_map(|&idx| {
            let tab = self.groups[slot].tabs.get(idx)?;
            let path = tab.editor_path()?;
            Some((tab.server_host.clone(), path.to_string()))
        });

        let ws = cx.entity().clone();
        let mut items = Vec::new();
        if pane_count < MAX_SPLIT_PANES {
            if let Some(tid) = active_tid {
                let w_sr = ws.clone();
                items.push(ContextEntry::item(
                    icons::SPLIT_HORIZONTAL,
                    "Add Pane Right…",
                    None,
                    move |_, cx| {
                        w_sr.update(cx, |ws, cx| {
                            ws.start_pending_split_on_tab(
                                slot,
                                tid,
                                SplitSide::Second,
                                SplitOrientation::Horizontal,
                                false,
                                cx,
                            );
                        });
                    },
                ));
                let w_sd = ws.clone();
                items.push(ContextEntry::item(
                    icons::SPLIT_VERTICAL,
                    "Add Pane Down…",
                    None,
                    move |_, cx| {
                        w_sd.update(cx, |ws, cx| {
                            ws.start_pending_split_on_tab(
                                slot,
                                tid,
                                SplitSide::Second,
                                SplitOrientation::Vertical,
                                false,
                                cx,
                            );
                        });
                    },
                ));
            }
            let w_q = ws.clone();
            items.push(ContextEntry::item(
                icons::SPLIT_GRID,
                "Arrange 2×2 Grid (up to 4 Panes)",
                None,
                move |_, cx| {
                    w_q.update(cx, |ws, cx| ws.arrange_quad_split(slot, cx));
                },
            ));
            items.push(ContextEntry::Divider);
        }
        if let Some(tid) = active_tid {
            let w_rep = ws.clone();
            items.push(ContextEntry::item(
                icons::SPLIT_HORIZONTAL,
                "Replace Active Pane (Session / File)…",
                None,
                move |_, cx| {
                    w_rep.update(cx, |ws, cx| {
                        ws.start_pending_split_on_tab(
                            slot,
                            tid,
                            SplitSide::Second,
                            SplitOrientation::Horizontal,
                            true,
                            cx,
                        );
                    });
                },
            ));
            let w_cfg = ws.clone();
            items.push(ContextEntry::item(
                icons::SETTINGS_GEAR,
                "Active Pane Settings…",
                None,
                move |w, cx| {
                    w_cfg.update(cx, |ws, cx| {
                        ws.open_pane_settings_popover(slot, tid, pos, w, cx);
                    });
                },
            ));
            items.push(ContextEntry::Divider);
        }
        let w_rot = ws.clone();
        items.push(ContextEntry::item(
            icons::REFRESH,
            if pane_count <= 2 {
                if is_horiz {
                    "Reverse Views (Left ↔ Right)"
                } else {
                    "Reverse Views (Top ↔ Bottom)"
                }
            } else {
                "Rotate Panes"
            },
            None,
            move |_, cx| {
                w_rot.update(cx, |ws, cx| ws.rotate_or_reverse_chrome_split(slot, split_id, cx));
            },
        ));
        let w_ori = ws.clone();
        items.push(ContextEntry::item(
            if is_horiz {
                icons::SPLIT_VERTICAL
            } else {
                icons::SPLIT_HORIZONTAL
            },
            if is_horiz {
                "Flip to Stacked Layout"
            } else {
                "Flip to Side-by-Side Layout"
            },
            None,
            move |_, cx| {
                w_ori.update(cx, |ws, cx| {
                    ws.toggle_chrome_split_orientation_branch(slot, split_id, None, cx)
                });
            },
        ));
        let w_eq = ws.clone();
        items.push(ContextEntry::item(
            icons::CHEVRONS_UP_DOWN,
            "Equalize Pane Sizes (50/50)",
            None,
            move |_, cx| {
                w_eq.update(cx, |ws, cx| ws.equalize_chrome_split(slot, split_id, cx));
            },
        ));
        let w_sep = ws.clone();
        items.push(ContextEntry::item(
            icons::SCREEN_FULL,
            "Separate All Panes",
            Some("Ctrl+\\"),
            move |_, cx| {
                w_sep.update(cx, |ws, cx| ws.separate_chrome_split(slot, split_id, cx));
            },
        ));
        if let Some((f_host, f_path)) = split_file {
            let w_pop = ws.clone();
            items.push(ContextEntry::item(
                icons::OPEN_EXTERNAL,
                "Pop Out File View to Window",
                Some("Ctrl+Shift+O"),
                move |w, cx| {
                    w_pop.update(cx, |ws, cx| {
                        ws.open_editor_tab_with_target(
                            &f_host,
                            f_path.clone(),
                            FileOpenTarget::SeparateWindow,
                            Some(w),
                            cx,
                        );
                    });
                },
            ));
        }
        if let Some(tid) = active_tid {
            items.push(ContextEntry::Divider);
            if pane_count > 2 {
                let w_un = ws.clone();
                items.push(ContextEntry::item(
                    icons::OPEN_EXTERNAL,
                    "Pop Out Active Pane (Unsplit)",
                    None,
                    move |_, cx| {
                        w_un.update(cx, |ws, cx| {
                            if let Some(idx) = ws.groups[slot].index_of_tab_id(tid) {
                                ws.detach_tab_from_split(slot, idx, cx);
                            }
                        });
                    },
                ));
            }
            let w_cls = ws;
            items.push(ContextEntry::danger(
                icons::CLOSE,
                "Close Active Pane",
                None,
                move |w, cx| {
                    w_cls.update(cx, |ws, cx| ws.close_tab_by_id(slot, tid, Some(w), cx));
                },
            ));
        }
        self.pane_settings_popover = None;
        self.context_menu_window = Some(window.window_handle());
        self.context_menu.show(pos, items);
        cx.notify();
    }

    fn show_split_divider_menu(
        &mut self,
        slot: usize,
        split_id: u64,
        branch_id: u64,
        pos: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(layout) = self.groups.get(slot).and_then(|g| g.splits.get(&split_id)) else {
            return;
        };
        let is_horiz = layout
            .root
            .branch_orientation(branch_id)
            .unwrap_or(SplitOrientation::Horizontal)
            == SplitOrientation::Horizontal;
        let ws = cx.entity().clone();
        let w_res = ws.clone();
        let w_eq = ws.clone();
        let w_sw = ws.clone();
        let w_fl = ws.clone();
        let w_sep = ws;
        let items = vec![
            ContextEntry::item(
                icons::CHEVRONS_UP_DOWN,
                "Reset Divider (50/50)",
                None,
                move |_, cx| {
                    w_res.update(cx, |ws, cx| {
                        ws.reset_chrome_split_branch_ratio(slot, split_id, branch_id, cx);
                    });
                },
            ),
            ContextEntry::item(
                icons::LAYOUT_PANEL,
                "Equalize All Panes",
                None,
                move |_, cx| {
                    w_eq.update(cx, |ws, cx| ws.equalize_chrome_split(slot, split_id, cx));
                },
            ),
            ContextEntry::item(
                icons::REFRESH,
                if is_horiz {
                    "Swap Left ↔ Right"
                } else {
                    "Swap Top ↔ Bottom"
                },
                None,
                move |_, cx| {
                    w_sw.update(cx, |ws, cx| {
                        ws.reverse_chrome_split_branch(slot, split_id, Some(branch_id), cx);
                    });
                },
            ),
            ContextEntry::item(
                if is_horiz {
                    icons::SPLIT_VERTICAL
                } else {
                    icons::SPLIT_HORIZONTAL
                },
                if is_horiz {
                    "Flip Split to Stacked"
                } else {
                    "Flip Split to Side-by-Side"
                },
                None,
                move |_, cx| {
                    w_fl.update(cx, |ws, cx| {
                        ws.toggle_chrome_split_orientation_branch(
                            slot,
                            split_id,
                            Some(branch_id),
                            cx,
                        );
                    });
                },
            ),
            ContextEntry::Divider,
            ContextEntry::item(
                icons::SCREEN_FULL,
                "Separate All Panes",
                Some("Ctrl+\\"),
                move |_, cx| {
                    w_sep.update(cx, |ws, cx| ws.separate_chrome_split(slot, split_id, cx));
                },
            ),
        ];
        self.pane_settings_popover = None;
        self.context_menu_window = Some(window.window_handle());
        self.context_menu.show(pos, items);
        cx.notify();
    }

    fn show_pane_header_menu(
        &mut self,
        slot: usize,
        tab_id: u64,
        pos: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(idx) = self.groups.get(slot).and_then(|g| g.index_of_tab_id(tab_id)) else {
            return;
        };
        let split_id = self.groups[slot].tabs[idx].split_id;
        let pane_count = split_id
            .and_then(|sid| self.groups[slot].splits.get(&sid))
            .map(|l| l.leaf_count())
            .unwrap_or(1);
        let parent_branch = split_id
            .and_then(|sid| self.groups[slot].splits.get(&sid))
            .and_then(|l| l.root.parent_branch_id(tab_id));
        let eff_pt = self.pane_effective_font_size(&self.groups[slot].tabs[idx]);
        let has_custom_font = self
            .settings
            .pane_settings
            .get(&self.groups[slot].tabs[idx].pane_settings_key())
            .and_then(|o| o.font_size)
            .is_some();

        let ws = cx.entity().clone();
        let mut items = Vec::new();
        if pane_count < MAX_SPLIT_PANES {
            let w1 = ws.clone();
            items.push(ContextEntry::item(
                icons::SPLIT_HORIZONTAL,
                "Split Right…",
                None,
                move |_, cx| {
                    w1.update(cx, |ws, cx| {
                        ws.start_pending_split_on_tab(
                            slot,
                            tab_id,
                            SplitSide::Second,
                            SplitOrientation::Horizontal,
                            false,
                            cx,
                        );
                    });
                },
            ));
            let w2 = ws.clone();
            items.push(ContextEntry::item(
                icons::SPLIT_VERTICAL,
                "Split Down…",
                None,
                move |_, cx| {
                    w2.update(cx, |ws, cx| {
                        ws.start_pending_split_on_tab(
                            slot,
                            tab_id,
                            SplitSide::Second,
                            SplitOrientation::Vertical,
                            false,
                            cx,
                        );
                    });
                },
            ));
            let w_q = ws.clone();
            items.push(ContextEntry::item(
                icons::SPLIT_GRID,
                "Arrange 2×2 Grid",
                None,
                move |_, cx| {
                    w_q.update(cx, |ws, cx| ws.arrange_quad_split(slot, cx));
                },
            ));
        }
        if let Some(sid) = split_id {
            let w_rep = ws.clone();
            items.push(ContextEntry::item(
                icons::REFRESH,
                "Replace Pane (Session / File)…",
                None,
                move |_, cx| {
                    w_rep.update(cx, |ws, cx| {
                        ws.start_pending_split_on_tab(
                            slot,
                            tab_id,
                            SplitSide::Second,
                            SplitOrientation::Horizontal,
                            true,
                            cx,
                        );
                    });
                },
            ));
            let w_fl = ws.clone();
            items.push(ContextEntry::item(
                icons::SPLIT_VERTICAL,
                "Flip Split Orientation",
                None,
                move |_, cx| {
                    w_fl.update(cx, |ws, cx| {
                        ws.toggle_chrome_split_orientation_branch(slot, sid, parent_branch, cx);
                    });
                },
            ));
            let w_eq = ws.clone();
            items.push(ContextEntry::item(
                icons::CHEVRONS_UP_DOWN,
                "Equalize Pane Sizes",
                None,
                move |_, cx| {
                    w_eq.update(cx, |ws, cx| ws.equalize_chrome_split(slot, sid, cx));
                },
            ));
            if pane_count > 2 {
                let w_un = ws.clone();
                items.push(ContextEntry::item(
                    icons::OPEN_EXTERNAL,
                    "Pop Out Pane (Unsplit)",
                    None,
                    move |_, cx| {
                        w_un.update(cx, |ws, cx| {
                            if let Some(cur) = ws.groups[slot].index_of_tab_id(tab_id) {
                                ws.detach_tab_from_split(slot, cur, cx);
                            }
                        });
                    },
                ));
            }
            let w_sep = ws.clone();
            items.push(ContextEntry::item(
                icons::SCREEN_FULL,
                "Separate All Panes",
                Some("Ctrl+\\"),
                move |_, cx| {
                    w_sep.update(cx, |ws, cx| ws.separate_chrome_split(slot, sid, cx));
                },
            ));
        }
        items.push(ContextEntry::Divider);
        let w_dec = ws.clone();
        items.push(ContextEntry::item(
            icons::CHEVRON_DOWN,
            format!("Smaller Text (−1 pt · {eff_pt:.1}pt)"),
            None,
            move |_, cx| {
                w_dec.update(cx, |ws, cx| ws.adjust_pane_font_size(slot, tab_id, Some(-1.0), cx));
            },
        ));
        let w_inc = ws.clone();
        items.push(ContextEntry::item(
            icons::ARROW_UP,
            "Larger Text (+1 pt)",
            None,
            move |_, cx| {
                w_inc.update(cx, |ws, cx| ws.adjust_pane_font_size(slot, tab_id, Some(1.0), cx));
            },
        ));
        if has_custom_font {
            let w_rst = ws.clone();
            items.push(ContextEntry::item(
                icons::REFRESH,
                "Reset Text Size to Global",
                None,
                move |_, cx| {
                    w_rst.update(cx, |ws, cx| ws.adjust_pane_font_size(slot, tab_id, None, cx));
                },
            ));
        }
        let w_cfg = ws.clone();
        items.push(ContextEntry::item(
            icons::SETTINGS_GEAR,
            "Pane Settings…",
            None,
            move |w, cx| {
                w_cfg.update(cx, |ws, cx| {
                    ws.open_pane_settings_popover(slot, tab_id, pos, w, cx);
                });
            },
        ));
        items.push(ContextEntry::Divider);
        let w_cls = ws;
        items.push(ContextEntry::danger(
            icons::CLOSE,
            "Close Pane",
            None,
            move |w, cx| {
                w_cls.update(cx, |ws, cx| ws.close_tab_by_id(slot, tab_id, Some(w), cx));
            },
        ));

        self.pane_settings_popover = None;
        self.context_menu_window = Some(window.window_handle());
        self.context_menu.show(pos, items);
        cx.notify();
    }

    fn start_or_toggle_chrome_split(
        &mut self,
        slot: usize,
        allow_separate: bool,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if slot >= 2 {
            return;
        }
        if let Some((sid, _, _)) = self.groups[slot].active_split() {
            if allow_separate {
                self.separate_chrome_split(slot, sid, cx);
            }
            return;
        }
        if self.pending_split.is_some_and(|ps| ps.slot == slot) {
            self.pending_split = None;
            cx.notify();
            return;
        }
        let Some(active_idx) = self.groups[slot].active_idx else {
            // No active tab in this slot; fallback to legacy Code|Agent split toggle if code window isn't detached.
            if self.code_window.is_none() {
                self.split_open = !self.split_open;
                self.view_anim_seq = self.view_anim_seq.wrapping_add(1);
                cx.notify();
            }
            return;
        };
        let len = self.groups[slot].tabs.len();
        // Look for an unpaired neighbor tab in the same group (Chrome pairs with adjacent tab if available,
        // or opens the right-side Split Picker when only 1 tab is open!).
        let neighbor = if active_idx + 1 < len && self.groups[slot].tabs[active_idx + 1].split_id.is_none() {
            Some(active_idx + 1)
        } else if active_idx > 0 && self.groups[slot].tabs[active_idx - 1].split_id.is_none() {
            Some(active_idx - 1)
        } else {
            (0..len).find(|&i| i != active_idx && self.groups[slot].tabs[i].split_id.is_none())
        };
        if let Some(other_idx) = neighbor {
            let side = if other_idx > active_idx {
                SplitSide::Second
            } else {
                SplitSide::First
            };
            self.pair_tabs_in_slot(
                slot,
                active_idx,
                other_idx,
                side,
                SplitOrientation::Horizontal,
                window,
                cx,
            );
        } else {
            let anchor_tid = self.groups[slot].tabs[active_idx].id;
            self.pending_split = Some(PendingSplit {
                slot,
                anchor_tab_id: anchor_tid,
                side: SplitSide::Second,
                orientation: SplitOrientation::Horizontal,
                replace_anchor: false,
            });
            self.active_group = slot;
            self.ensure_file_tree_loaded(cx);
            self.view_anim_seq = self.view_anim_seq.wrapping_add(1);
            cx.notify();
        }
    }

    fn move_tab(
        &mut self,
        from_group: usize,
        from_idx: usize,
        to_group: usize,
        mut to_idx: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if from_group >= 2 || to_group >= 2 || from_idx >= self.groups[from_group].tabs.len() {
            return;
        }
        // Dragging one pane of a Split View onto another tab in the SAME split swaps their panes.
        if from_group == to_group {
            if let (Some(sid), Some(ti)) = (self.groups[from_group].tabs[from_idx].split_id, to_idx)
            {
                if self.groups[from_group].tabs.get(ti).and_then(|t| t.split_id) == Some(sid)
                    && ti != from_idx
                {
                    self.swap_tabs_in_split_in_slot(from_group, from_idx, ti, Some(window), cx);
                    return;
                }
            }
            // Don't split another split capsule in half when dropping an unrelated tab onto an inner chip.
            if let Some(ti) = to_idx {
                if let Some(target_sid) = self.groups[to_group].tabs.get(ti).and_then(|t| t.split_id)
                {
                    if self.groups[from_group].tabs[from_idx].split_id != Some(target_sid) {
                        let idxs = self.groups[to_group].split_indices(target_sid);
                        if let (Some(&first), Some(&last)) = (idxs.first(), idxs.last()) {
                            if ti > first {
                                to_idx = Some(if from_idx < first { last } else { first });
                            }
                        }
                    }
                }
            }
        }
        self.groups[from_group].detach_tab_from_split(from_idx);
        self.pending_split = None;
        let mut pairs = [
            (
                std::mem::take(&mut self.groups[0].tabs),
                self.groups[0].active_idx,
            ),
            (
                std::mem::take(&mut self.groups[1].tabs),
                self.groups[1].active_idx,
            ),
        ];
        let moved = move_tab_generic(&mut pairs, from_group, from_idx, to_group, to_idx);
        let [(t0, a0), (t1, a1)] = pairs;
        self.groups[0].tabs = t0;
        self.groups[0].active_idx = a0;
        self.groups[1].tabs = t1;
        self.groups[1].active_idx = a1;
        self.groups[0].cleanup_orphan_splits();
        self.groups[1].cleanup_orphan_splits();
        if !moved {
            return;
        }
        self.active_group = to_group;
        if from_group != to_group {
            if !self.groups[0].is_empty() && !self.groups[1].is_empty() {
                self.split_open = true;
            } else if self.groups[from_group].is_empty() {
                self.split_open = false;
            }
        }
        self.tab_anim_seqs[to_group] = self.tab_anim_seqs[to_group].wrapping_add(1);
        if let Some(tab) = self.groups[to_group].active_tab() {
            tab.focus(window, cx);
        }
        self.sync_dir_activity_watch(cx);
        cx.notify();
    }

    fn ensure_arcade_view(&mut self, cx: &mut Context<Self>) -> Entity<ArcadeView> {
        if let Some(ref view) = self.arcade_view {
            return view.clone();
        }
        let lang = self.settings.arcade_lang.clone();
        let theme_key = self.settings.arcade_theme.clone();
        let font_family = self.settings.terminal_font_family.clone();
        let ws_ent = cx.entity().clone();
        let view = cx.new(|cx| {
            let mut av = ArcadeView::new(&lang, &theme_key, font_family, cx);
            av.set_on_prefs_changed(move |new_lang, new_theme, cx| {
                ws_ent.update(cx, |ws, _| {
                    ws.settings.arcade_lang = new_lang.code().to_string();
                    ws.settings.arcade_theme = new_theme.to_string();
                    ws.persist_layout();
                });
            });
            av
        });
        self.arcade_view = Some(view.clone());
        view
    }

    fn transition_view_mode(&mut self, mode: ViewMode, cx: &mut Context<Self>) {
        let was_arcade = self.view_mode == ViewMode::Arcade;
        if self.view_mode != mode {
            let leaving_terminal = self.view_mode == ViewMode::Terminal && mode != ViewMode::Terminal;
            self.view_mode = mode;
            self.view_anim_seq = self.view_anim_seq.wrapping_add(1);
            if leaving_terminal {
                self.release_hidden_tab_caches(cx);
                crate::trim_process_memory();
            }
        }
        if was_arcade && mode != ViewMode::Arcade {
            if let Some(ref arcade) = self.arcade_view {
                arcade.update(cx, |v, cx| v.set_active(false, cx));
            }
            crate::trim_process_memory();
        } else if mode == ViewMode::Arcade {
            let arcade = self.ensure_arcade_view(cx);
            arcade.update(cx, |v, cx| v.set_active(true, cx));
        }
    }

    fn set_view_mode(
        &mut self,
        mode: ViewMode,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.transition_view_mode(mode, cx);
        if let Some(w) = window {
            if mode == ViewMode::Terminal {
                self.restore_focus(w, cx);
            } else if mode == ViewMode::Arcade {
                if let Some(ref arcade) = self.arcade_view {
                    arcade.read(cx).focus_handle(cx).focus(w);
                }
            } else {
                self.root_focus.focus(w);
            }
        }
        cx.notify();
    }

    fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_open = !self.sidebar_open;
        if self.sidebar_open {
            self.sidebar_anim_seq = self.sidebar_anim_seq.wrapping_add(1);
        }
        crate::update_native_menus(self.sidebar_open, self.last_menu_fullscreen, cx);
        cx.notify();
    }

    fn probe_agents_if_needed(&mut self, server_host: &str, cx: &mut Context<Self>) {
        let needs_probe = self
            .catalog_by_server
            .get(server_host)
            .map(|c| c.agents.iter().any(|a| a.id != "shell" && a.installed.is_none()))
            .unwrap_or(false);
        if !needs_probe
            || self.probed_agents.contains_key(server_host)
            || self.probing_servers.contains(server_host)
        {
            return;
        }
        let Some(client) = self.clients.get(server_host).cloned() else {
            return;
        };
        let host = server_host.to_string();
        self.probing_servers.insert(host.clone());
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.rt.spawn(async move {
            let mut found = HashSet::new();
            let mut any_ok = false;
            for dir in [
                "~/.local/bin",
                "~/.cargo/bin",
                "~/.grok/bin",
                "~/.opencode/bin",
                "~/.npm-global/bin",
                "/usr/local/lib/srv-web/agents",
                "/usr/local/bin",
                "/usr/bin",
            ] {
                if let Ok(listing) = client.list_files(dir, true).await {
                    any_ok = true;
                    for e in listing.entries {
                        if !e.is_dir {
                            found.insert(e.name);
                        }
                    }
                }
            }
            let _ = tx.send((any_ok, found));
        });
        cx.spawn(async move |this, cx| {
            if let Ok((any_ok, found)) = rx.await {
                let _ = this.update(cx, |ws, cx| {
                    ws.probing_servers.remove(&host);
                    if any_ok {
                        ws.probed_agents.insert(host.clone(), found);
                        if let Some(found_set) = ws.probed_agents.get(&host) {
                            let _ = found_set;
                        }
                        if ws.new_session_modal.open && ws.active_server == host {
                            let cur_valid = ws
                                .available_agents(&host)
                                .iter()
                                .any(|(id, _)| id == &ws.new_session_modal.selected_agent);
                            if !cur_valid {
                                ws.new_session_modal.selected_agent =
                                    ws.default_selected_agent(&host);
                            }
                        }
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    pub(crate) fn available_agents(&self, server_host: &str) -> Vec<(String, String)> {
        let raw = self
            .catalog_by_server
            .get(server_host)
            .map(|c| c.agents.clone())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| {
                vec![
                    client::AgentInfo { id: "claude".into(), name: "Claude Code".into(), installed: None },
                    client::AgentInfo { id: "opencode".into(), name: "OpenCode".into(), installed: None },
                    client::AgentInfo { id: "jcode".into(), name: "JCode".into(), installed: None },
                    client::AgentInfo { id: "agy".into(), name: "Agy".into(), installed: None },
                    client::AgentInfo { id: "codex".into(), name: "Codex".into(), installed: None },
                    client::AgentInfo { id: "shell".into(), name: "Shell".into(), installed: Some(true) },
                ]
            });
        let probed = self.probed_agents.get(server_host);
        rank_and_filter_agents(&raw, probed, &self.settings.agent_usage)
    }

    fn default_selected_agent(&self, server_host: &str) -> String {
        let avail = self.available_agents(server_host);
        if self.settings.default_agent != "auto"
            && avail.iter().any(|(id, _)| id == &self.settings.default_agent)
        {
            return self.settings.default_agent.clone();
        }
        avail
            .into_iter()
            .next()
            .map(|(id, _)| id)
            .unwrap_or_else(|| "shell".into())
    }

    fn sync_dir_activity_watch(&mut self, cx: &mut Context<Self>) {
        if !self.settings.follow_agent_code {
            if let Some(stop) = self.dir_watch_stop.take() {
                let _ = stop.send(());
            }
            self.dir_watch_key = None;
            return;
        }
        let target = self
            .active_pane()
            .map(|p| {
                let pr = p.read(cx);
                (pr.server_host.clone(), pr.session.dir.clone())
            })
            .filter(|(h, d)| !h.is_empty() && !d.is_empty());
        let Some((host, dir)) = target else {
            if let Some(stop) = self.dir_watch_stop.take() {
                let _ = stop.send(());
            }
            self.dir_watch_key = None;
            return;
        };
        if self.dir_watch_key.as_ref() == Some(&(host.clone(), dir.clone())) {
            return;
        }
        if let Some(stop) = self.dir_watch_stop.take() {
            let _ = stop.send(());
        }
        let Some(client) = self.clients.get(&host).cloned() else {
            self.dir_watch_key = None;
            return;
        };
        let (stop_tx, mut ev_rx) = client.spawn_dir_activity_watch(self.rt.handle(), dir.clone());
        self.dir_watch_stop = Some(stop_tx);
        self.dir_watch_key = Some((host.clone(), dir));
        cx.spawn(async move |this, cx| {
            while let Some(path) = ev_rx.recv().await {
                let alive = this.update(cx, |ws, cx| {
                    ws.open_agent_file_in_code_view(&host, path, None, Some("Live edit"), cx);
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn open_agent_file_in_code_view(
        &mut self,
        server_host: &str,
        path: String,
        line_1based: Option<usize>,
        note: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.follow_agent_code {
            return;
        }
        let code_slot = self.group_slot(GroupRole::Code);
        let inline_file_split = if !self.split_open && self.code_window.is_none() {
            self.active_chrome_file_split()
        } else {
            None
        };
        if !self.split_open
            && self.code_window.is_none()
            && self.groups[code_slot].is_empty()
            && inline_file_split.is_none()
        {
            return;
        }
        if let Some((slot, sid, editor_idx, editor_tid)) = inline_file_split {
            let keep_terminal_focus = self.groups[slot].active_idx != Some(editor_idx);
            let partner_sid = self.groups[slot].active_idx.and_then(|i| {
                self.groups[slot]
                    .tabs
                    .get(i)
                    .and_then(|t| t.session_id())
                    .map(str::to_string)
            });
            if let Some((g, idx)) = self.find_editor_tab(server_host, &path) {
                if !(g == slot && idx == editor_idx) {
                    self.open_file_in_chrome_split_target(
                        server_host,
                        path.clone(),
                        slot,
                        Some(editor_tid),
                        SplitSide::Second,
                        SplitOrientation::Horizontal,
                        true,
                        None,
                        cx,
                    );
                }
                if keep_terminal_focus {
                    if let Some(ref psid) = partner_sid {
                        if let Some((ps, pi)) = self.find_session_tab(server_host, psid) {
                            if ps == slot {
                                self.groups[slot].active_idx = Some(pi);
                            }
                        }
                    }
                }
                if let (Some(ln), Some((eg, ei))) =
                    (line_1based, self.find_editor_tab(server_host, &path))
                {
                    if let Some(ed) = self.groups[eg].tabs[ei].editor_pane() {
                        ed.update(cx, |pane, cx| pane.reveal_agent_line(ln, note, cx));
                    }
                }
                cx.notify();
                return;
            }
            let Some(pane) = self.create_editor_pane(
                server_host,
                path.clone(),
                line_1based.map(|ln| (ln, note)),
                cx,
            ) else {
                return;
            };
            let tab_flags = pane.read(cx).tab_flags();
            let host = server_host.to_string();
            let can_reuse_in_place = self
                .agent_follow_tab
                .as_ref()
                .is_some_and(|(fh, fp)| {
                    let cur = &self.groups[slot].tabs[editor_idx];
                    cur.server_host == *fh
                        && cur.editor_path() == Some(fp.as_str())
                        && !cur.editor_pane().map(|e| e.read(cx).dirty).unwrap_or(true)
                });
            if can_reuse_in_place {
                self.groups[slot].tabs[editor_idx] = OpenTab {
                    id: editor_tid,
                    server_host: host.clone(),
                    kind: TabKind::Editor {
                        path: path.clone(),
                        pane,
                        tab_flags,
                    },
                    split_id: Some(sid),
                };
                self.agent_follow_tab = Some((host, path));
                self.tab_anim_seqs[slot] = self.tab_anim_seqs[slot].wrapping_add(1);
                cx.notify();
                return;
            }
            let new_tid = self.alloc_tab_id();
            let new_idx = self.groups[slot].tabs.len();
            self.groups[slot].tabs.push(OpenTab {
                id: new_tid,
                server_host: host.clone(),
                kind: TabKind::Editor {
                    path: path.clone(),
                    pane,
                    tab_flags,
                },
                split_id: None,
            });
            self.agent_follow_tab = Some((host, path));
            self.replace_tab_in_split_in_slot(slot, editor_idx, new_idx, None, cx);
            if keep_terminal_focus {
                if let Some(ref psid) = partner_sid {
                    if let Some((ps, pi)) = self.find_session_tab(server_host, psid) {
                        if ps == slot {
                            self.groups[slot].active_idx = Some(pi);
                        }
                    }
                }
            }
            cx.notify();
            return;
        }
        if let Some((g, idx)) = self.find_editor_tab(server_host, &path) {
            self.groups[g].active_idx = Some(idx);
            if let (Some(ln), Some(ed)) = (line_1based, self.groups[g].tabs[idx].editor_pane()) {
                ed.update(cx, |pane, cx| pane.reveal_agent_line(ln, note, cx));
            }
            cx.notify();
            return;
        }
        let Some(pane) = self.create_editor_pane(
            server_host,
            path.clone(),
            line_1based.map(|ln| (ln, note)),
            cx,
        ) else {
            return;
        };
        let host = server_host.to_string();
        let replace_idx = find_reusable_follow_slot(
            self.groups[code_slot].tabs.iter().map(|t| {
                let dirty = t.editor_pane().map(|e| e.read(cx).dirty).unwrap_or(true);
                (t.server_host.as_str(), t.editor_path(), dirty)
            }),
            self.agent_follow_tab
                .as_ref()
                .map(|(h, p)| (h.as_str(), p.as_str())),
        );
        let tab_flags = pane.read(cx).tab_flags();
        let tab_id = self.alloc_tab_id();
        let tab = OpenTab {
            id: tab_id,
            server_host: host.clone(),
            kind: TabKind::Editor {
                path: path.clone(),
                pane,
                tab_flags,
            },
            split_id: None,
        };
        let idx = if let Some(slot) = replace_idx {
            self.groups[code_slot].tabs[slot] = tab;
            slot
        } else {
            let i = self.groups[code_slot].tabs.len();
            self.groups[code_slot].tabs.push(tab);
            i
        };
        self.agent_follow_tab = Some((host, path));
        self.groups[code_slot].active_idx = Some(idx);
        self.tab_anim_seqs[code_slot] = self.tab_anim_seqs[code_slot].wrapping_add(1);
        cx.notify();
    }

    fn handle_agent_file_hint(
        &mut self,
        server_host: String,
        session_id: String,
        workdir: String,
        raw_path: String,
        line_1based: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.follow_agent_code {
            return;
        }
        // Only the active terminal session may drive Follow Agent.
        let is_active_session = self.active_pane().is_some_and(|p| {
            let pr = p.read(cx);
            pr.server_host == server_host && pr.session.id == session_id
        });
        if !is_active_session {
            return;
        }
        let code_slot = self.group_slot(GroupRole::Code);
        if !self.split_open
            && self.code_window.is_none()
            && self.groups[code_slot].is_empty()
            && self.active_chrome_file_split().is_none()
        {
            return;
        }
        let resolved = resolve_hint_path(&workdir, &raw_path, self.file_tree.root_path.as_str());
        if let Some((g, idx)) = self.find_editor_tab(&server_host, &resolved) {
            self.groups[g].active_idx = Some(idx);
            if let (Some(ln), Some(ed)) = (line_1based, self.groups[g].tabs[idx].editor_pane()) {
                ed.update(cx, |pane, cx| pane.reveal_agent_line(ln, None, cx));
            }
            cx.notify();
            return;
        }
        let Some(client) = self.clients.get(&server_host).cloned() else {
            return;
        };
        let (tx, rx) = tokio::sync::oneshot::channel();
        let check_path = resolved.clone();
        self.rt.spawn(async move {
            let ok = matches!(client.preview_file(&check_path).await, Ok(p) if !p.binary);
            let _ = tx.send(ok);
        });
        cx.spawn(async move |this, cx| {
            if let Ok(true) = rx.await {
                let _ = this.update(cx, |ws, cx| {
                    ws.open_agent_file_in_code_view(
                        &server_host,
                        resolved,
                        line_1based,
                        Some("Agent inspecting"),
                        cx,
                    );
                });
            }
        })
        .detach();
    }

    fn toggle_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.composer_open = !self.composer_open;
        self.composer_anim_seq = self.composer_anim_seq.wrapping_add(1);
        if self.composer_open {
            self.composer_input.read(cx).focus_handle.focus(window);
        }
        cx.notify();
    }

    fn resolve_ambient_seed(&self, cx: &App) -> Option<u32> {
        let target_host = self
            .active_tab()
            .map(|t| t.server_host.clone())
            .filter(|h| !h.is_empty())
            .unwrap_or_else(|| self.active_server.clone());
        let active_agent = self
            .active_tab()
            .and_then(|t| t.terminal_pane())
            .map(|p| p.read(cx).session.agent.clone());
        let explicit_server = (!target_host.is_empty())
            .then(|| self.settings.server_accents.get(&target_host).map(String::as_str))
            .flatten();
        let legacy_server_color = (!target_host.is_empty())
            .then(|| self.config.server_by_host(&target_host).map(|s| s.color.as_str()))
            .flatten();
        resolve_ambient_seed_priority(
            self.view_mode,
            explicit_server,
            active_agent.as_deref(),
            legacy_server_color,
        )
    }

    fn record_telemetry_sample(&mut self, host: &str, st: &SystemStats) {
        let cores = st.cpu_cores.max(1) as f32;
        let cpu_pct = ((st.load1 as f32 / cores) * 100.0).clamp(0.0, 100.0);
        let ram_pct = if st.mem_total_mb > 0 {
            ((st.mem_used_mb as f32 / st.mem_total_mb as f32) * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        };
        let cpu_h = self
            .cpu_history
            .entry(host.to_string())
            .or_insert_with(|| motion::SparklineHistory::new(30, 100.0));
        if cpu_h.is_empty() {
            for k in 0..6 {
                let jitter = ((k as f32 * 1.7).sin() * 2.5).clamp(-4.0, 4.0);
                cpu_h.push((cpu_pct + jitter).clamp(2.0, 100.0));
            }
        }
        cpu_h.push(cpu_pct);

        let ram_h = self
            .ram_history
            .entry(host.to_string())
            .or_insert_with(|| motion::SparklineHistory::new(30, 100.0));
        if ram_h.is_empty() {
            for k in 0..6 {
                let jitter = ((k as f32 * 1.1).cos() * 1.2).clamp(-2.0, 2.0);
                ram_h.push((ram_pct + jitter).clamp(2.0, 100.0));
            }
        }
        ram_h.push(ram_pct);
    }

    /// Unified self-terminating 60Hz workspace motion driver (springs, Dynamic Island,
    /// Chameleon wash, split equalize morph, closing context menu). Exits cleanly to 0% CPU once settled.
    fn ensure_workspace_motion_ticker(&mut self, cx: &mut Context<Self>) {
        if self.motion_ticking {
            return;
        }
        self.motion_ticking = true;
        self.last_motion_tick = std::time::Instant::now();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let keep_going = this
                    .update(cx, |ws, cx| {
                        let dt = ws.last_motion_tick.elapsed().as_secs_f32().clamp(0.001, 0.05);
                        ws.last_motion_tick = std::time::Instant::now();
                        let instant = ws.settings.reduced_motion || theme::reduced_motion();
                        if instant {
                            ws.sidebar_spring.snap(ws.sidebar_spring.target);
                            ws.composer_spring.snap(ws.composer_spring.target);
                            ws.chameleon_wash.snap(1.0);
                            ws.island_spring.snap(ws.island_spring.target);
                            if let Some((slot, sid, starts, _)) = ws.split_ratio_anim.take() {
                                if let Some(layout) = ws.groups[slot].splits.get_mut(&sid) {
                                    for (bid, _) in starts {
                                        let _ = layout.root.set_branch_ratio(bid, 0.50);
                                    }
                                }
                            }
                            ws.context_menu.prune_closing();
                            ws.motion_ticking = false;
                            cx.notify();
                            return false;
                        }

                        let mut active = false;
                        active |= ws.sidebar_spring.step(dt);
                        active |= ws.composer_spring.step(dt);
                        active |= ws.chameleon_wash.step(dt);
                        active |= ws.island_spring.step(dt);

                        if let Some((slot, sid, ref starts, ref mut sp)) = ws.split_ratio_anim {
                            let still = sp.step(dt);
                            let t = sp.value.clamp(0.0, 1.0);
                            if let Some(layout) = ws.groups[slot].splits.get_mut(&sid) {
                                for &(bid, start_r) in starts {
                                    let r = start_r + (0.50 - start_r) * t;
                                    let _ = layout.root.set_branch_ratio(bid, r);
                                }
                            }
                            if still {
                                active = true;
                            } else {
                                ws.split_ratio_anim = None;
                            }
                        }

                        ws.context_menu.prune_closing();
                        if ws.context_menu.is_closing() {
                            active = true;
                        }

                        if ws.groups.iter().any(|g| {
                            g.tabs.iter().any(|t| {
                                t.terminal_pane()
                                    .is_some_and(|p| p.read(cx).activity_energy() > 0.04)
                            })
                        }) {
                            active = true;
                        }

                        cx.notify();
                        if !active {
                            ws.motion_ticking = false;
                        }
                        active
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    fn apply_ambient_seed(
        &mut self,
        seed: Option<u32>,
        instant: bool,
        from_render: bool,
        cx: &mut Context<Self>,
    ) {
        let animating = theme::set_ambient_target(seed, instant);
        if animating
            && seed.is_some()
            && !instant
            && !self.settings.reduced_motion
            && !theme::reduced_motion()
        {
            self.chameleon_wash.snap(0.0);
            self.chameleon_wash.set_target(1.0, false);
            self.ensure_workspace_motion_ticker(cx);
        } else {
            self.chameleon_wash.snap(1.0);
        }
        if !from_render {
            cx.refresh_windows();
        }
        if animating && !self.ambient_animating {
            self.ambient_animating = true;
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(16))
                        .await;
                    let keep_going = this
                        .update(cx, |ws, cx| {
                            let still = theme::tick_ambient_chrome();
                            cx.refresh_windows();
                            if !still {
                                ws.ambient_animating = false;
                            }
                            still
                        })
                        .unwrap_or(false);
                    if !keep_going {
                        break;
                    }
                }
            })
            .detach();
        }
    }

    fn sync_ambient_chrome(
        &mut self,
        instant: bool,
        debounced: bool,
        from_render: bool,
        cx: &mut Context<Self>,
    ) {
        let seed = self.resolve_ambient_seed(cx);
        if !instant && self.last_ambient_seed == Some(seed) {
            return;
        }
        self.last_ambient_seed = Some(seed);
        self.ambient_debounce_seq = self.ambient_debounce_seq.wrapping_add(1);
        let seq = self.ambient_debounce_seq;
        if debounced && !instant && !self.settings.reduced_motion && !theme::reduced_motion() {
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(70))
                    .await;
                let _ = this.update(cx, |ws, cx| {
                    if ws.ambient_debounce_seq == seq {
                        ws.apply_ambient_seed(seed, false, false, cx);
                    }
                });
            })
            .detach();
        } else {
            self.apply_ambient_seed(seed, instant, from_render, cx);
        }
    }

    fn set_server_accent(&mut self, host: String, color_key: Option<String>, cx: &mut Context<Self>) {
        match color_key {
            Some(ref key) => {
                if let Some(norm) = theme::normalize_accent_pref(key) {
                    self.settings.server_accents.insert(host.clone(), norm);
                    let label = theme::SERVER_ACCENT_PRESETS
                        .iter()
                        .find(|p| p.key == key.as_str())
                        .map(|p| p.label)
                        .unwrap_or(key.as_str());
                    self.show_toast(format!("{host}: accent set to {label}"), false, cx);
                }
            }
            None => {
                self.settings.server_accents.remove(&host);
                self.show_toast(format!("{host}: accent reset to Auto"), false, cx);
            }
        }
        self.persist_layout();
        self.last_ambient_seed = None;
        self.sync_ambient_chrome(false, false, false, cx);
        cx.notify();
    }

    fn save_and_apply_settings(&mut self, cx: &mut Context<Self>) {
        let prev_theme = theme::current_theme();
        let prev_scale = theme::ui_scale();
        let prev_reduced = theme::reduced_motion();
        let prev_adaptive = theme::adaptive_chrome_mode();
        self.settings.clamp();
        theme::apply_settings(&self.settings);
        let theme_changed = theme::current_theme() != prev_theme;
        let adaptive_changed = theme::adaptive_chrome_mode() != prev_adaptive;
        let global_visual_changed = theme_changed
            || adaptive_changed
            || (theme::ui_scale() - prev_scale).abs() > 0.001
            || theme::reduced_motion() != prev_reduced;
        if theme_changed {
            self.view_anim_seq = self.view_anim_seq.wrapping_add(1);
        }
        if theme_changed || adaptive_changed {
            self.last_ambient_seed = None;
            self.sync_ambient_chrome(false, false, false, cx);
        }
        // Persist settings asynchronously so every toggle/stepper click stays 0ms-latency on the UI thread.
        let path = self.settings_path.clone();
        let snap = self.settings.clone();
        cx.background_executor()
            .spawn(async move {
                let _ = settings::save_atomic(&path, &snap);
            })
            .detach();
        for group in &self.groups {
            for tab in &group.tabs {
                tab.apply_settings(&self.settings, theme_changed, cx);
            }
        }
        if let Some(ref arcade) = self.arcade_view {
            let font_family = self.settings.terminal_font_family.clone();
            arcade.update(cx, |v, cx| v.apply_font_family(font_family, cx));
        }
        if global_visual_changed {
            cx.refresh_windows();
        }
        cx.notify();
    }

    fn adjust_font_size(&mut self, delta: Option<f32>, ui_only: bool, cx: &mut Context<Self>) {
        // When viewing Settings, Access, or Welcome (no terminal/editor visible), plain Ctrl+=/-/0 scales the UI directly.
        let no_open_pane =
            self.view_mode == ViewMode::Terminal && self.active_pane().is_none() && self.active_editor().is_none();
        let scale_ui =
            ui_only || matches!(self.view_mode, ViewMode::Settings | ViewMode::Access) || no_open_pane;
        if !scale_ui {
            // Inside a multi-pane Split View (or when the active pane already has its own font override),
            // Ctrl+=/-/0 adjusts ONLY the focused pane's font size so tiny cells shrink independently.
            let slot = self.active_group;
            if let Some(tab) = self.groups[slot].active_tab() {
                let in_split = self.groups[slot].active_split().is_some();
                let has_pane_font = self
                    .settings
                    .pane_settings
                    .get(&tab.pane_settings_key())
                    .and_then(|o| o.font_size)
                    .is_some();
                if in_split || has_pane_font {
                    let tid = tab.id;
                    self.adjust_pane_font_size(slot, tid, delta, cx);
                    return;
                }
            }
        }
        if scale_ui {
            self.settings.ui_scale = match delta {
                Some(d) => {
                    let step = if d.abs() >= 0.25 {
                        d.signum() * 0.05
                    } else {
                        d
                    };
                    self.settings.ui_scale + step
                }
                None => theme::DEFAULT_UI_SCALE,
            };
        } else if self.active_editor().is_some() {
            self.settings.editor_font_size = match delta {
                Some(d) => self.settings.editor_font_size + d,
                None => theme::DEFAULT_FONT_SIZE,
            };
        } else {
            self.settings.terminal_font_size = match delta {
                Some(d) => self.settings.terminal_font_size + d,
                None => theme::DEFAULT_FONT_SIZE,
            };
        }
        self.save_and_apply_settings(cx);
    }

    fn adjust_editor_font_size(&mut self, delta: Option<f32>, ui_only: bool, cx: &mut Context<Self>) {
        if !ui_only {
            let code_slot = self.group_slot(GroupRole::Code);
            if let Some(tab) = self.groups[code_slot].active_tab() {
                let has_pane_font = self
                    .settings
                    .pane_settings
                    .get(&tab.pane_settings_key())
                    .and_then(|o| o.font_size)
                    .is_some();
                if has_pane_font {
                    let tid = tab.id;
                    self.adjust_pane_font_size(code_slot, tid, delta, cx);
                    return;
                }
            }
        }
        if ui_only {
            self.settings.ui_scale = match delta {
                Some(d) => self.settings.ui_scale + d,
                None => theme::DEFAULT_UI_SCALE,
            };
        } else {
            self.settings.editor_font_size = match delta {
                Some(d) => self.settings.editor_font_size + d,
                None => theme::DEFAULT_FONT_SIZE,
            };
        }
        self.save_and_apply_settings(cx);
    }

    pub(crate) fn handle_settings_action(
        &mut self,
        act: SettingsAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match act {
            SettingsAction::SelectTab(tab) => {
                if self.settings_tab != tab {
                    self.settings_tab_dir = if tab.index() >= self.settings_tab.index() {
                        1
                    } else {
                        -1
                    };
                    self.settings_tab = tab;
                    self.settings_tab_anim_seq = self.settings_tab_anim_seq.wrapping_add(1);
                    self.settings_ui_state.clear_transient_anims();
                    cx.notify();
                }
                return;
            }
            SettingsAction::HoverTab(tab, entered) => {
                if self.settings_tab_hover.set(tab, entered) {
                    cx.notify();
                }
                return;
            }
            SettingsAction::SetTheme(t) => {
                if self.settings.theme != t {
                    self.settings.theme = t;
                    self.settings_tab_anim_seq = self.settings_tab_anim_seq.wrapping_add(1);
                    self.view_anim_seq = self.view_anim_seq.wrapping_add(1);
                }
            }
            SettingsAction::SetAdaptiveChrome(mode) => {
                self.settings.adaptive_chrome = mode;
            }
            SettingsAction::UiScaleDelta(d) => self.settings.ui_scale += d,
            SettingsAction::UiScaleReset => self.settings.ui_scale = theme::DEFAULT_UI_SCALE,
            SettingsAction::TerminalSizeDelta(d) => self.settings.terminal_font_size += d,
            SettingsAction::EditorSizeDelta(d) => self.settings.editor_font_size += d,
            SettingsAction::TerminalLineHeightDelta(d) => self.settings.terminal_line_height += d,
            SettingsAction::TerminalLineHeightReset => self.settings.terminal_line_height = 1.30,
            SettingsAction::EditorLineHeightDelta(d) => self.settings.editor_line_height += d,
            SettingsAction::EditorLineHeightReset => self.settings.editor_line_height = 1.42,
            SettingsAction::SetTerminalFont(f) => self.settings.terminal_font_family = f,
            SettingsAction::SetEditorFont(f) => self.settings.editor_font_family = f,
            SettingsAction::SetUiFont(f) => self.settings.ui_font_family = f,
            SettingsAction::SetTerminalCursorShape(shape) => {
                self.settings.terminal_cursor_shape = shape;
            }
            SettingsAction::SetTerminalScrollback(lines) => {
                self.settings.terminal_scrollback = lines;
                self.show_toast(
                    format!("Scrollback set to {lines} lines (applies to new tabs)"),
                    false,
                    cx,
                );
            }
            SettingsAction::ToggleShowFilesInExplorer => {
                self.settings.show_files_in_explorer = !self.settings.show_files_in_explorer;
                if self.settings.show_files_in_explorer && self.file_tree.root_path.is_empty() {
                    let host = self.active_server.clone();
                    self.load_tree_root(&host, "~", cx);
                }
            }
            SettingsAction::ToggleAutoOpenSession => {
                self.settings.auto_open_session = !self.settings.auto_open_session;
            }
            SettingsAction::ToggleSidebarRight => {
                self.settings.sidebar_right = !self.settings.sidebar_right;
            }
            SettingsAction::ToggleSwapBlocks => {
                self.swap_blocks(cx);
                return;
            }
            SettingsAction::ToggleOpenFilesInWindow => {
                self.settings.open_files_in_window = !self.settings.open_files_in_window;
            }
            SettingsAction::ToggleFollowAgentCode => {
                self.settings.follow_agent_code = !self.settings.follow_agent_code;
                if !self.settings.follow_agent_code {
                    self.agent_follow_tab = None;
                }
                self.sync_dir_activity_watch(cx);
            }
            SettingsAction::SetDefaultAgent(a) => self.settings.default_agent = a,
            SettingsAction::TogglePredictiveEcho => {
                self.settings.predictive_echo = !self.settings.predictive_echo;
            }
            SettingsAction::ToggleCopyOnSelect => {
                self.settings.copy_on_select = !self.settings.copy_on_select;
            }
            SettingsAction::ToggleSmoothCursor => {
                self.settings.smooth_cursor = !self.settings.smooth_cursor;
            }
            SettingsAction::ToggleReducedMotion => {
                self.settings.reduced_motion = !self.settings.reduced_motion;
            }
            SettingsAction::ToggleNotifyOnWaiting => {
                self.settings.notify_on_waiting = !self.settings.notify_on_waiting;
            }
            SettingsAction::ToggleNotifySound => {
                self.settings.notify_sound = !self.settings.notify_sound;
            }
            SettingsAction::ToggleNotifyBackgroundOnly => {
                self.settings.notify_background_only = !self.settings.notify_background_only;
            }
            SettingsAction::ToggleNotifySystemOverlay => {
                self.settings.notify_system_overlay = !self.settings.notify_system_overlay;
            }
            SettingsAction::ToggleNotifyOnQuestion => {
                self.settings.notify_on_question = !self.settings.notify_on_question;
            }
            SettingsAction::ToggleNotifyOnCompleted => {
                self.settings.notify_on_completed = !self.settings.notify_on_completed;
            }
            SettingsAction::ToggleNotifyOnError => {
                self.settings.notify_on_error = !self.settings.notify_on_error;
            }
            SettingsAction::ToggleNotifyOnBell => {
                self.settings.notify_on_bell = !self.settings.notify_on_bell;
            }
            SettingsAction::NotifyVolumeDelta(d) => {
                self.settings.notify_sound_volume =
                    ((self.settings.notify_sound_volume + d) * 10.0).round() / 10.0;
                self.settings.clamp();
                if self.settings.notify_sound && self.settings.notify_sound_volume > 0.01 {
                    notifications::play_notification_sound_with(
                        NotificationKind::Question,
                        self.settings.sound_preset(),
                        self.settings.notify_sound_volume,
                        true,
                    );
                }
            }
            SettingsAction::NotifyVolumeReset => {
                self.settings.notify_sound_volume = 0.75;
                if self.settings.notify_sound {
                    notifications::play_notification_sound_with(
                        NotificationKind::Question,
                        self.settings.sound_preset(),
                        self.settings.notify_sound_volume,
                        true,
                    );
                }
            }
            SettingsAction::SetNotifySoundPreset(preset) => {
                self.settings.notify_sound_preset = preset;
                self.settings.clamp();
                notifications::play_notification_sound_with(
                    NotificationKind::Completed,
                    self.settings.sound_preset(),
                    self.settings.notify_sound_volume.max(0.25),
                    true,
                );
            }
            SettingsAction::TestNotificationSound(kind) => {
                notifications::play_notification_sound_with(
                    kind,
                    self.settings.sound_preset(),
                    self.settings.notify_sound_volume.max(0.25),
                    true,
                );
                return;
            }
            SettingsAction::TestNotification => {
                let preset = self.settings.sound_preset();
                let preview_agent = if self.settings.default_agent.is_empty()
                    || self.settings.default_agent.eq_ignore_ascii_case("auto")
                {
                    "claude".to_string()
                } else {
                    self.settings.default_agent.clone()
                };
                if self.settings.notify_sound && self.settings.notify_sound_volume > 0.01 {
                    notifications::play_notification_sound_with(
                        NotificationKind::Question,
                        preset,
                        self.settings.notify_sound_volume,
                        true,
                    );
                }
                let detail = format!("{} sound pack · hover to pause or dismiss", preset.label());
                if self.settings.notify_system_overlay && notification_overlay::supports_system_overlay() {
                    self.toast_seq = self.toast_seq.wrapping_add(1);
                    let card = ToastCardData {
                        id: self.toast_seq,
                        tone: ToastTone::Attention,
                        agent: Some(preview_agent),
                        eyebrow: "Question · local".into(),
                        title: "Ready to apply changes?".into(),
                        detail: Some(detail),
                        ttl_ms: 5200,
                        exiting: false,
                        target_session: None,
                        restart_on_click: false,
                    };
                    self.push_system_overlay_card(card, None, self.settings.notify_sound, cx);
                } else {
                    self.push_toast_with_agent(
                        ToastTone::Attention,
                        Some(preview_agent),
                        "Question · local".into(),
                        "Ready to apply changes?".into(),
                        Some(detail),
                        None,
                        5000,
                        cx,
                    );
                }
                return;
            }
            SettingsAction::SetEditorTabSize(n) => self.settings.editor_tab_size = n,
            SettingsAction::TerminalScrollDelta(d) => self.settings.terminal_scroll_speed += d,
            SettingsAction::TerminalScrollReset => self.settings.terminal_scroll_speed = 1.0,
            SettingsAction::TuiWheelDelta(d) => self.settings.tui_wheel_sensitivity += d,
            SettingsAction::TuiWheelReset => self.settings.tui_wheel_sensitivity = 1.0,
            SettingsAction::EditorScrollDelta(d) => self.settings.editor_scroll_speed += d,
            SettingsAction::EditorScrollReset => self.settings.editor_scroll_speed = 1.0,
            SettingsAction::SetTransferStreams(n) => self.settings.transfer_streams = n,
            SettingsAction::SetTransferChunkMb(n) => self.settings.transfer_chunk_mb = n,
            SettingsAction::ToggleQuicP2P => {
                self.settings.transfer_quic_p2p = !self.settings.transfer_quic_p2p;
            }
            SettingsAction::ApplyDownloadDir => {
                let val = self.settings_download_input.read(cx).value.trim().to_string();
                if !val.is_empty() {
                    self.settings.download_dir = val;
                    self.restore_focus(window, cx);
                    self.show_toast("Saved download folder", false, cx);
                }
            }
            SettingsAction::SetDownloadDirPreset(dir) => {
                self.settings.download_dir = dir.clone();
                self.settings_download_input
                    .update(cx, |i, cx| i.set_value(dir, cx));
                self.restore_focus(window, cx);
            }
            SettingsAction::SetUpdateSource(src) => self.settings.update_source = src,
            SettingsAction::ApplyCustomReleaseUrl => {
                let val = self.settings_mirror_input.read(cx).value.trim().to_string();
                self.settings.custom_release_url = val;
                self.restore_focus(window, cx);
                self.show_toast("Saved custom update URL", false, cx);
            }
            SettingsAction::ToggleAutoUpdate => {
                self.settings.auto_update = !self.settings.auto_update;
            }
            SettingsAction::CheckForUpdates => {
                self.check_for_updates(true, cx);
                return;
            }
            SettingsAction::CancelUpdate => {
                self.cancel_update(cx);
                return;
            }
            SettingsAction::RestartForUpdate => {
                self.restart_for_update(cx);
                return;
            }
            SettingsAction::CopyManualUpdateCmd => {
                self.copy_to_clipboard("update command", updater::manual_update_command(), cx);
                return;
            }
            SettingsAction::OpenReleasesPage => {
                cx.open_url(updater::RELEASE_PAGE_URL);
                return;
            }
            SettingsAction::CopyConfigPath => {
                let p = self.settings_path.display().to_string();
                self.copy_to_clipboard("settings path", &p, cx);
                return;
            }
            SettingsAction::ResetDefaults => {
                self.show_confirm_modal(
                    ConfirmModal {
                        title: "Reset settings to defaults?".into(),
                        detail: "Resets theme, fonts, layout, notifications, and transfer preferences back to SRV defaults. Your servers and recent directories are preserved.".into(),
                        confirm_label: "Reset Defaults",
                        secondary_label: None,
                        danger: true,
                        action: ConfirmAction::ResetSettings,
                    },
                    Some(window),
                    cx,
                );
                return;
            }
            SettingsAction::Close => {
                if !self.close_settings_window_if_open(cx) {
                    self.set_view_mode(ViewMode::Terminal, Some(window), cx);
                }
                return;
            }
            SettingsAction::OpenPopup(pos, opts) => {
                self.settings_ui_state.popup_menu.show(pos, opts);
                cx.notify();
                return;
            }
            SettingsAction::ToggleDisclosure(sec) => {
                self.settings_ui_state.toggle_disclosure(sec);
                cx.notify();
                return;
            }
        }
        self.save_and_apply_settings(cx);
    }

    fn reset_settings_to_defaults(&mut self, cx: &mut Context<Self>) {
        let usage = std::mem::take(&mut self.settings.agent_usage);
        let recent_dirs = std::mem::take(&mut self.settings.recent_dirs);
        self.settings = DesktopSettings::default();
        self.settings.agent_usage = usage;
        self.settings.recent_dirs = recent_dirs;
        let dl = self.settings.download_dir.clone();
        let mir = self.settings.custom_release_url.clone();
        self.settings_download_input
            .update(cx, |i, cx| i.set_value(dl, cx));
        self.settings_mirror_input
            .update(cx, |i, cx| i.set_value(mir, cx));
        self.save_and_apply_settings(cx);
        self.show_toast("Settings reset to defaults", false, cx);
    }

    fn has_dirty_editors(&self, cx: &App) -> bool {
        self.groups.iter().any(|g| {
            g.tabs
                .iter()
                .any(|t| t.editor_pane().is_some_and(|e| e.read(cx).dirty))
        })
    }

    fn start_auto_update_loop(&mut self, cx: &mut Context<Self>) {
        if !self.settings.auto_update || updater::is_running_dev_build() {
            return;
        }
        cx.spawn(async move |this, cx| {
            // Delay initial check slightly so UI & terminal startup stay 0-contention.
            cx.background_executor()
                .timer(std::time::Duration::from_secs(4))
                .await;
            loop {
                let should_check = this
                    .update(cx, |ws, cx| {
                        if ws.settings.auto_update
                            && !ws.update_status.is_busy()
                            && !matches!(ws.update_status, UpdateStatus::Applied { .. })
                        {
                            ws.check_for_updates(false, cx);
                        }
                        true
                    })
                    .unwrap_or(false);
                if !should_check {
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(4 * 3600))
                    .await;
            }
        })
        .detach();
    }

    fn cancel_update(&mut self, cx: &mut Context<Self>) {
        if let Some(flag) = self.update_cancel.take() {
            flag.store(true, Ordering::Relaxed);
        }
        if self.update_restart_countdown.take().is_some() {
            self.update_restart_seq = self.update_restart_seq.wrapping_add(1);
            self.update_auto_restart = false;
            self.show_toast("Auto-restart cancelled — click Update when ready", false, cx);
            cx.notify();
            return;
        }
        if self.update_status.is_busy() {
            self.update_status = UpdateStatus::Idle;
            self.update_auto_restart = false;
            cx.notify();
        }
    }

    fn restart_for_update(&mut self, cx: &mut Context<Self>) {
        if self.has_dirty_editors(cx) {
            self.update_restart_countdown = None;
            self.update_restart_seq = self.update_restart_seq.wrapping_add(1);
            self.show_confirm_modal(
                ConfirmModal {
                    title: "Unsaved changes in open files".into(),
                    detail: "Restarting SRV to finish updating will discard unsaved edits in your open editor tabs. Save your files first or restart anyway.".into(),
                    confirm_label: "Restart Anyway",
                    secondary_label: None,
                    danger: true,
                    action: ConfirmAction::RestartForUpdate,
                },
                None,
                cx,
            );
            return;
        }
        self.restart_for_update_force(cx);
    }

    fn restart_for_update_force(&mut self, cx: &mut Context<Self>) {
        self.update_restart_countdown = None;
        self.update_restart_seq = self.update_restart_seq.wrapping_add(1);
        let target = match &self.update_status {
            UpdateStatus::Applied { target_exe, .. } => Some(target_exe.as_path()),
            _ => None,
        };
        if let Err(e) = updater::restart_self(target) {
            let msg = format!("Restart failed: {e}");
            self.update_status = UpdateStatus::Error(msg.clone());
            self.show_toast(msg, true, cx);
            cx.notify();
        }
    }

    fn schedule_auto_restart(&mut self, version: Option<String>, cx: &mut Context<Self>) {
        let ver_label = version
            .as_deref()
            .map(|v| format!(" {v}"))
            .unwrap_or_default();
        if self.has_dirty_editors(cx) {
            self.update_restart_countdown = None;
            self.update_auto_restart = false;
            self.update_restart_seq = self.update_restart_seq.wrapping_add(1);
            self.push_toast(
                ToastTone::Attention,
                "UPDATE READY".into(),
                format!("SRV{ver_label} ready — save open files to restart"),
                Some("Auto-restart paused to protect unsaved edits. Click 'Update Ready — Restart' when ready.".into()),
                None,
                6500,
                cx,
            );
            cx.notify();
            return;
        }

        self.update_restart_seq = self.update_restart_seq.wrapping_add(1);
        let seq = self.update_restart_seq;
        self.update_restart_countdown = Some(2);
        self.show_toast(
            format!("SRV{ver_label} installed — restarting in 2s..."),
            false,
            cx,
        );
        cx.notify();

        let ver_for_dirty = ver_label;
        cx.spawn(async move |this, cx| {
            for next in [Some(1u8), Some(0u8)] {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                let keep_going = this
                    .update(cx, |ws, cx| {
                        if ws.update_restart_seq != seq
                            || !matches!(ws.update_status, UpdateStatus::Applied { .. })
                        {
                            return false;
                        }
                        if ws.has_dirty_editors(cx) {
                            ws.update_restart_countdown = None;
                            ws.update_auto_restart = false;
                            ws.push_toast(
                                ToastTone::Attention,
                                "UPDATE READY".into(),
                                format!("SRV{ver_for_dirty} ready — save open files to restart"),
                                Some("Auto-restart paused to protect unsaved edits.".into()),
                                None,
                                6500,
                                cx,
                            );
                            cx.notify();
                            return false;
                        }
                        match next {
                            Some(0) => {
                                ws.restart_for_update_force(cx);
                                false
                            }
                            other => {
                                ws.update_restart_countdown = other;
                                cx.notify();
                                true
                            }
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

    fn check_for_updates(&mut self, auto_restart: bool, cx: &mut Context<Self>) {
        if matches!(self.update_status, UpdateStatus::Applied { .. }) {
            self.restart_for_update(cx);
            return;
        }
        if self.update_status.is_busy() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.update_cancel = Some(cancel.clone());
        self.update_auto_restart = auto_restart;
        self.update_restart_countdown = None;
        self.update_restart_seq = self.update_restart_seq.wrapping_add(1);
        self.update_status = UpdateStatus::Checking;
        cx.notify();

        let pref = UpdateSourcePref::from_str(&self.settings.update_source);
        let custom_url = self.settings.custom_release_url.clone();
        let (tx, mut rx) = mpsc::unbounded_channel::<UpdateStatus>();
        let tx_task = tx.clone();
        self.rt.spawn(async move {
            let final_status =
                updater::check_and_apply_self_update_stream(pref, custom_url, cancel, tx_task.clone())
                    .await;
            let _ = tx_task.send(final_status);
        });
        cx.spawn(async move |this, cx| {
            while let Some(st) = rx.recv().await {
                let alive = this.update(cx, |ws, cx| {
                    let interactive = ws.update_auto_restart;
                    match &st {
                        UpdateStatus::Applied { version, .. } => {
                            let ver = version.clone();
                            ws.update_status = st;
                            if interactive {
                                ws.schedule_auto_restart(ver, cx);
                            } else {
                                let label = ver
                                    .as_deref()
                                    .map(|v| format!("SRV {v} ready — click Update to restart"))
                                    .unwrap_or_else(|| {
                                        "SRV update ready — click Update to restart".into()
                                    });
                                ws.show_toast(label, false, cx);
                            }
                        }
                        UpdateStatus::UpToDate { latest } => {
                            let ver = latest
                                .clone()
                                .unwrap_or_else(|| format!("v{}", updater::app_version()));
                            ws.update_status = st;
                            if interactive {
                                ws.show_toast(format!("SRV is up to date ({ver})"), false, cx);
                            }
                        }
                        UpdateStatus::Error(err) => {
                            let msg = format!("Update failed: {err}");
                            ws.update_status = st;
                            if interactive {
                                ws.show_toast(msg, true, cx);
                            }
                        }
                        UpdateStatus::ManualAction { message, .. } => {
                            let msg = message.clone();
                            ws.update_status = st;
                            if interactive {
                                ws.show_toast(msg, true, cx);
                            }
                        }
                        _ => {
                            ws.update_status = st;
                        }
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    return;
                }
            }
            // Guarantee Checking/Downloading never gets orphaned if worker task drops tx.
            let _ = this.update(cx, |ws, cx| {
                ws.update_cancel = None;
                if ws.update_status.is_busy() {
                    ws.update_status =
                        UpdateStatus::Error("Update check interrupted unexpectedly".into());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn start_file_download(&mut self, server_host: &str, remote_path: String, cx: &mut Context<Self>) {
        let fname = remote_path
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("download.bin");
        let local_target = self.settings.resolved_download_dir().join(fname);
        self.start_file_download_to(server_host, remote_path, local_target, false, cx);
    }

    fn open_file_on_pc(&mut self, server_host: &str, remote_path: String, cx: &mut Context<Self>) {
        if let Some(local) = local_existing_path(&remote_path) {
            if let Err(e) = updater::open_local_path(&local) {
                self.show_toast(format!("Failed to open file: {e}"), true, cx);
            }
            return;
        }
        let fname = remote_path
            .rsplit(['/', '\\'])
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("file.bin");
        let safe_host: String = server_host
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .collect();
        let dir = std::env::temp_dir().join("srv-open").join(safe_host);
        let _ = std::fs::create_dir_all(&dir);
        let local_target = dir.join(fname);
        let _ = std::fs::remove_file(&local_target);
        self.show_toast(format!("Opening {fname} on PC..."), false, cx);
        self.start_file_download_to(server_host, remote_path, local_target, true, cx);
    }

    fn start_file_download_to(
        &mut self,
        server_host: &str,
        remote_path: String,
        local_target: PathBuf,
        open_on_done: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.clients.get(server_host).cloned() else {
            if open_on_done {
                self.show_toast("Server offline — cannot download file", true, cx);
            }
            return;
        };
        let fname = local_target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("download.bin")
            .to_string();
        let id = self.next_transfer_id;
        self.next_transfer_id += 1;
        if open_on_done {
            self.pending_open_transfers.insert(id);
        }
        let cancel_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.transfers.insert(
            0,
            TransferItem {
                id,
                name: fname,
                direction: TransferDir::Download,
                transport: "starting...".into(),
                bytes_done: 0,
                bytes_total: 0,
                speed_bps: 0.0,
                state: TransferState::Running,
                error: None,
                local_path: local_target.clone(),
                remote_path: remote_path.clone(),
                cancel_flag: cancel_flag.clone(),
            },
        );
        self.transfers.truncate(16);
        transfer_engine::spawn_download(
            self.rt.handle(),
            id,
            client,
            remote_path,
            local_target,
            self.settings.clone(),
            cancel_flag,
            self.transfer_tx.clone(),
        );
        cx.notify();
    }

    fn handle_terminal_link(
        &mut self,
        server_host: &str,
        session_dir: &str,
        kind: TerminalLinkKind,
        prefer_pc: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_terminal_link_with_target(
            server_host,
            session_dir,
            kind,
            prefer_pc,
            FileOpenTarget::Default,
            window,
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_terminal_link_with_target(
        &mut self,
        server_host: &str,
        session_dir: &str,
        kind: TerminalLinkKind,
        prefer_pc: bool,
        target: FileOpenTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match kind {
            TerminalLinkKind::Url(uri) => {
                let lower = uri.to_ascii_lowercase();
                let is_loopback = lower.starts_with("http://localhost")
                    || lower.starts_with("https://localhost")
                    || lower.starts_with("http://127.0.0.1")
                    || lower.starts_with("https://127.0.0.1")
                    || lower.starts_with("http://[::1]")
                    || lower.starts_with("https://[::1]");
                if (is_loopback || self.browser_window.is_some())
                    && self.clients.contains_key(server_host)
                {
                    self.active_server = server_host.to_string();
                    self.open_browser_window(Some(uri), cx);
                } else {
                    cx.open_url(&uri);
                }
            }
            TerminalLinkKind::File { path, line } => {
                let open_on_pc = prefer_pc || should_open_on_pc_by_ext(&path);
                if open_on_pc {
                    if let Some(local) = local_existing_path(&path) {
                        if let Err(e) = updater::open_local_path(&local) {
                            self.show_toast(format!("Failed to open file: {e}"), true, cx);
                        }
                        return;
                    }
                }
                if let Some(client) = self.clients.get(server_host).cloned() {
                    let home = self
                        .config
                        .server_by_host(server_host)
                        .map(|s| s.default_dir())
                        .unwrap_or_else(|| "~".into());
                    let tree_root = if self.file_tree.server_host == server_host {
                        self.file_tree.root_path.as_str()
                    } else {
                        ""
                    };
                    let candidates =
                        collect_link_path_candidates(session_dir, tree_root, &home, &path);
                    if candidates.len() <= 1 {
                        let resolved = candidates
                            .into_iter()
                            .next()
                            .unwrap_or_else(|| resolve_hint_path(session_dir, &path, &home));
                        self.open_resolved_terminal_file(
                            server_host,
                            resolved,
                            line,
                            open_on_pc,
                            target,
                            Some(window),
                            cx,
                        );
                        return;
                    }
                    // Probe candidate bases (session dir, Explorer root, default dir) so relative
                    // paths still resolve cleanly even after `cd` or inside a different workspace.
                    let host = server_host.to_string();
                    let (tx, rx) = tokio::sync::oneshot::channel::<String>();
                    self.rt.spawn(async move {
                        let fallback = candidates[0].clone();
                        for cand in candidates {
                            if client.head_download(&cand).await.is_ok() {
                                let _ = tx.send(cand);
                                return;
                            }
                        }
                        let _ = tx.send(fallback);
                    });
                    cx.spawn(async move |this, cx| {
                        if let Ok(resolved) = rx.await {
                            let _ = this.update(cx, |ws, cx| {
                                ws.open_resolved_terminal_file(
                                    &host, resolved, line, open_on_pc, target, None, cx,
                                );
                            });
                        }
                    })
                    .detach();
                } else if let Some(local) = local_existing_path(&path) {
                    if let Err(e) = updater::open_local_path(&local) {
                        self.show_toast(format!("Failed to open file: {e}"), true, cx);
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn open_resolved_terminal_file(
        &mut self,
        server_host: &str,
        resolved: String,
        line: Option<usize>,
        open_on_pc: bool,
        target: FileOpenTarget,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if open_on_pc {
            self.open_file_on_pc(server_host, resolved, cx);
            return;
        }
        self.open_editor_tab_with_target(server_host, resolved.clone(), target, window, cx);
        if let Some(ln) = line {
            if let Some((g, idx)) = self.find_editor_tab(server_host, &resolved) {
                if let Some(ed) = self.groups[g].tabs[idx].editor_pane() {
                    ed.update(cx, |pane, cx| pane.reveal_agent_line(ln, None, cx));
                }
            }
        }
    }

    fn start_files_upload(
        &mut self,
        server_host: &str,
        paths: Vec<PathBuf>,
        remote_dir: String,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.clients.get(server_host).cloned() else {
            self.show_toast("Connect to a server first to upload files", true, cx);
            return;
        };
        let target_dir = if remote_dir.trim().is_empty() {
            "~".to_string()
        } else {
            remote_dir
        };
        let mut upload_files: Vec<PathBuf> = Vec::new();
        for p in paths {
            if p.is_file() {
                upload_files.push(p);
            } else if p.is_dir() {
                if let Ok(rd) = std::fs::read_dir(&p) {
                    for entry in rd.flatten() {
                        let ep = entry.path();
                        if ep.is_file() && upload_files.len() < 64 {
                            upload_files.push(ep);
                        }
                    }
                }
            }
        }
        if upload_files.is_empty() {
            self.show_toast("No readable files to upload", true, cx);
            return;
        }
        self.show_toast(
            format!("Uploading {} file(s) to {}...", upload_files.len(), target_dir),
            false,
            cx,
        );
        for local_path in upload_files {
            let fname = local_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("upload.bin")
                .to_string();
            let id = self.next_transfer_id;
            self.next_transfer_id += 1;
            let cancel_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let rpath = if target_dir.ends_with('/') {
                format!("{target_dir}{fname}")
            } else {
                format!("{target_dir}/{fname}")
            };
            self.transfers.insert(
                0,
                TransferItem {
                    id,
                    name: fname,
                    direction: TransferDir::Upload,
                    transport: "starting...".into(),
                    bytes_done: 0,
                    bytes_total: std::fs::metadata(&local_path).map(|m| m.len()).unwrap_or(0),
                    speed_bps: 0.0,
                    state: TransferState::Running,
                    error: None,
                    local_path: local_path.clone(),
                    remote_path: rpath,
                    cancel_flag: cancel_flag.clone(),
                },
            );
            self.transfers.truncate(16);
            transfer_engine::spawn_upload(
                self.rt.handle(),
                id,
                client.clone(),
                local_path,
                target_dir.clone(),
                self.settings.clone(),
                cancel_flag,
                self.transfer_tx.clone(),
                None,
            );
        }
        cx.notify();
    }

    fn restore_focus(&self, window: &mut Window, cx: &App) {
        if self
            .settings_window
            .is_some_and(|h| AnyWindowHandle::from(h) == window.window_handle())
        {
            if let Some(ref fh) = self.settings_window_focus {
                fh.focus(window);
                return;
            }
        }
        if self
            .code_window
            .is_some_and(|h| AnyWindowHandle::from(h) == window.window_handle())
        {
            let code_slot = self.group_slot(GroupRole::Code);
            if let Some(tab) = self.groups[code_slot].active_tab() {
                tab.focus(window, cx);
            } else if let Some(ref fh) = self.code_window_focus {
                fh.focus(window);
            }
            return;
        }
        if self.active_non_confirm_modal().is_some() {
            self.modal_trap_focus.focus(window);
            return;
        }
        if self.palette.open {
            self.palette.input.read(cx).focus_handle.focus(window);
            return;
        }
        if self.view_mode == ViewMode::Terminal
            && (self.code_window.is_none() || self.active_group != self.group_slot(GroupRole::Code))
        {
            if let Some(tab) = self.active_tab() {
                tab.focus(window, cx);
                return;
            }
        }
        self.root_focus.focus(window);
    }

    fn active_session_info(&self, cx: &App) -> Option<(String, SessionInfo, Option<u32>)> {
        let pane = self.active_pane()?;
        let p = pane.read(cx);
        Some((p.server_host.clone(), p.session.clone(), p.latency_ms))
    }

    fn find_session_tab(&self, server_host: &str, session_id: &str) -> Option<(usize, usize)> {
        for (g, group) in self.groups.iter().enumerate() {
            if let Some(idx) = group
                .tabs
                .iter()
                .position(|t| t.server_host == server_host && t.session_id() == Some(session_id))
            {
                return Some((g, idx));
            }
        }
        None
    }

    fn find_editor_tab(&self, server_host: &str, path: &str) -> Option<(usize, usize)> {
        for (g, group) in self.groups.iter().enumerate() {
            if let Some(idx) = group
                .tabs
                .iter()
                .position(|t| t.server_host == server_host && t.editor_path() == Some(path))
            {
                return Some((g, idx));
            }
        }
        None
    }

    fn open_session_tab(
        &mut self,
        server_host: &str,
        session: SessionInfo,
        into_other_block: bool,
        cx: &mut Context<Self>,
    ) {
        if into_other_block {
            let slot = self.visible_single_slot();
            self.open_session_in_chrome_split(
                server_host,
                session,
                slot,
                SplitSide::Second,
                SplitOrientation::Horizontal,
                None,
                cx,
            );
            return;
        }
        if let Some(ps) = self.pending_split.take() {
            if ps.slot < 2 && self.groups[ps.slot].index_of_tab_id(ps.anchor_tab_id).is_some() {
                self.open_session_in_chrome_split_target(
                    server_host,
                    session,
                    ps.slot,
                    Some(ps.anchor_tab_id),
                    ps.side,
                    ps.orientation,
                    ps.replace_anchor,
                    None,
                    cx,
                );
                return;
            }
        }
        let target = self.group_slot(GroupRole::Agent);
        self.open_session_tab_into_slot(server_host, session, target, cx);
    }

    fn open_session_tab_into_slot(
        &mut self,
        server_host: &str,
        session: SessionInfo,
        target: usize,
        cx: &mut Context<Self>,
    ) {
        self.transition_view_mode(ViewMode::Terminal, cx);
        if let Some((g, idx)) = self.find_session_tab(server_host, &session.id) {
            if self.code_window.is_none() && !self.groups[1 - g].is_empty() {
                self.split_open = true;
            }
            self.activate_tab_in_group(g, idx, None, cx);
            return;
        }
        let Some(client) = self.clients.get(server_host).cloned() else {
            return;
        };
        let rt_handle = self.rt.handle().clone();
        let host = server_host.to_string();
        let sid = session.id.clone();
        let dir_for_files = session.dir.clone();
        self.record_recent_dir(server_host, &dir_for_files);
        let fallback_title = session.display_title();
        let settings_snap = self.settings.clone();
        let pane = cx.new(|cx| {
            TerminalPane::new(
                host.clone(),
                session,
                client,
                rt_handle,
                &settings_snap,
                cx,
            )
        });
        let visible_flag = pane.read(cx).visible_flag();
        cx.observe(&pane, |ws, p, cx| {
            if !ws.settings.reduced_motion
                && !theme::reduced_motion()
                && p.read(cx).activity_energy() > 0.04
            {
                ws.ensure_workspace_motion_ticker(cx);
            }
        })
        .detach();
        let dir_for_hint = dir_for_files;
        let host_for_cbs = host.clone();
        let ws_ctx = cx.entity().clone();
        let ws_zoom = cx.entity().clone();
        let ws_link = cx.entity().clone();
        let ws_exit = cx.entity().clone();
        let ws_hint = cx.entity().clone();
        let ws_alert = cx.entity().clone();
        let ws_input = cx.entity().clone();
        let ws_close_tab = cx.entity().clone();
        let pane_for_ctx = pane.clone();
        let pane_for_zoom = pane.clone();
        let pane_for_link = pane.clone();
        let pane_for_alert = pane.clone();
        pane.update(cx, |p, _| {
            p.set_on_context_menu(move |pos, link_hit, w, cx| {
                let p_c = pane_for_ctx.clone();
                let ws_c = ws_ctx.clone();
                w.defer(cx, move |w, cx| {
                    ws_c.update(cx, |ws, cx| ws.show_terminal_menu(p_c, pos, link_hit, w, cx));
                });
            });
            p.set_on_zoom(move |delta, w, cx| {
                let p_z = pane_for_zoom.clone();
                let ws_z = ws_zoom.clone();
                w.defer(cx, move |_, cx| {
                    ws_z.update(cx, |ws, cx| {
                        if let Some((slot, idx)) = ws.find_tab_by_terminal_pane(&p_z) {
                            let tid = ws.groups[slot].tabs[idx].id;
                            ws.adjust_pane_font_size(slot, tid, Some(delta), cx);
                        }
                    });
                });
            });
            let h_close = host_for_cbs.clone();
            let sid_close = sid.clone();
            p.set_on_close_tab(move |w, cx| {
                let ws_c = ws_close_tab.clone();
                let h = h_close.clone();
                let s = sid_close.clone();
                w.defer(cx, move |w, cx| {
                    ws_c.update(cx, |ws, cx| {
                        if let Some((g, idx)) = ws.find_session_tab(&h, &s) {
                            ws.close_tab(g, idx, Some(w), cx);
                        }
                    });
                });
            });
            let h_link = host_for_cbs.clone();
            p.set_on_open_link(move |kind, prefer_pc, w, cx| {
                let h = h_link.clone();
                let p_l = pane_for_link.clone();
                let ws_l = ws_link.clone();
                w.defer(cx, move |w, cx| {
                    let live_dir = p_l.read(cx).session.dir.clone();
                    ws_l.update(cx, |ws, cx| {
                        ws.handle_terminal_link(&h, &live_dir, kind, prefer_pc, w, cx);
                    });
                });
            });
            let h_exit = host_for_cbs.clone();
            p.set_on_exit(move |exited_sid, cx| {
                ws_exit.update(cx, |ws, cx| {
                    ws.close_tabs_for_remote_exit(&h_exit, &exited_sid, cx);
                });
            });
            let h_alert = host_for_cbs.clone();
            p.set_on_alert(move |alert_sid, custom_body, cx| {
                let sess = pane_for_alert.read(cx).session.clone();
                let title = sess.display_title();
                let agent = sess.agent.clone();
                ws_alert.update(cx, |ws, cx| {
                    if let Some(nev) = ws.session_notifier.record_terminal_alert(
                        &h_alert,
                        &alert_sid,
                        &title,
                        &agent,
                        custom_body,
                        std::time::Instant::now(),
                    ) {
                        ws.emit_session_notification(&nev, cx);
                    }
                });
            });
            let h_input = host_for_cbs.clone();
            p.set_on_user_input(move |input_sid, submitted, cx| {
                ws_input.update(cx, |ws, _| {
                    ws.session_notifier.record_user_input(
                        &h_input,
                        &input_sid,
                        submitted,
                        std::time::Instant::now(),
                    );
                });
            });
            let h_hint = host_for_cbs;
            let sid_for_hint = sid.clone();
            p.set_on_file_hint(move |path, line, cx| {
                ws_hint.update(cx, |ws, cx| {
                    ws.handle_agent_file_hint(
                        h_hint.clone(),
                        sid_for_hint.clone(),
                        dir_for_hint.clone(),
                        path,
                        line,
                        cx,
                    );
                });
            });
        });
        let target = if target < 2 {
            target
        } else {
            self.group_slot(GroupRole::Agent)
        };
        let tab_id = self.alloc_tab_id();
        let idx = self.groups[target].tabs.len();
        self.groups[target].tabs.push(OpenTab {
            id: tab_id,
            server_host: host,
            kind: TabKind::Terminal {
                session_id: sid,
                pane,
                visible: visible_flag,
                fallback_title,
            },
            split_id: None,
        });
        self.groups[target].active_idx = Some(idx);
        self.active_group = target;
        self.active_server = server_host.to_string();
        if self.code_window.is_none() && !self.groups[1 - target].is_empty() {
            self.split_open = true;
        }
        self.sync_explorer_to_session_tab(target, idx, cx);
        self.release_hidden_tab_caches(cx);
        self.tab_anim_seqs[target] = self.tab_anim_seqs[target].wrapping_add(1);
        self.sync_dir_activity_watch(cx);
        cx.notify();
    }

    fn open_editor_tab(
        &mut self,
        server_host: &str,
        path: String,
        into_other_block: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = if into_other_block {
            FileOpenTarget::InlineSplit
        } else {
            FileOpenTarget::Default
        };
        self.open_editor_tab_with_target(server_host, path, target, Some(window), cx);
    }

    fn open_editor_tab_with_target(
        &mut self,
        server_host: &str,
        path: String,
        open_target: FileOpenTarget,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        // Clicking any file while the Split View picker is waiting fills that split slot.
        if open_target == FileOpenTarget::Default {
            if let Some(ps) = self.pending_split.take() {
                if ps.slot < 2 && self.groups[ps.slot].index_of_tab_id(ps.anchor_tab_id).is_some()
                {
                    self.open_file_in_chrome_split_target(
                        server_host,
                        path,
                        ps.slot,
                        Some(ps.anchor_tab_id),
                        ps.side,
                        ps.orientation,
                        ps.replace_anchor,
                        window,
                        cx,
                    );
                    return;
                }
            }
        }
        // Explicit "Open in Split File View" uses unified Split View (`[Session | File]` or adds a pane up to 4)
        // unless the user is already in a legacy 2-group side-by-side split.
        if open_target == FileOpenTarget::InlineSplit && !self.split_open {
            let slot = self.visible_single_slot();
            if let Some((_, _, _, ed_tid)) = self.active_chrome_file_split() {
                self.open_file_in_chrome_split_target(
                    server_host,
                    path,
                    slot,
                    Some(ed_tid),
                    SplitSide::Second,
                    SplitOrientation::Horizontal,
                    true,
                    window,
                    cx,
                );
                return;
            }
            let orient = self.groups[slot]
                .active_split()
                .map(|(_, _, l)| l.root.root_orientation())
                .unwrap_or(SplitOrientation::Horizontal);
            self.open_file_in_chrome_split(
                server_host,
                path,
                slot,
                SplitSide::Second,
                orient,
                window,
                cx,
            );
            return;
        }
        // When a File View pane is already visible inside an inline split, clicking another file
        // swaps that File View pane in-place without disrupting the agent panes.
        if open_target == FileOpenTarget::Default && self.code_window.is_none() {
            if let Some((slot, _, _, ed_tid)) = self.active_chrome_file_split() {
                self.open_file_in_chrome_split_target(
                    server_host,
                    path,
                    slot,
                    Some(ed_tid),
                    SplitSide::Second,
                    SplitOrientation::Horizontal,
                    true,
                    window,
                    cx,
                );
                return;
            }
        }

        let want_window = resolve_file_open_in_window(
            open_target,
            self.settings.open_files_in_window,
            self.code_window.is_some(),
            self.code_window_opening,
        );
        if !want_window {
            self.transition_view_mode(ViewMode::Terminal, cx);
        }
        if self.agent_follow_tab.as_ref().is_some_and(|(h, p)| h == server_host && p == &path) {
            self.agent_follow_tab = None;
        }
        let code_slot = self.group_slot(GroupRole::Code);
        if let Some((g, idx)) = self.find_editor_tab(server_host, &path) {
            if want_window {
                let target_idx = if g == code_slot {
                    idx
                } else {
                    self.groups[g].detach_tab_from_split(idx);
                    let mut tab = self.groups[g].tabs.remove(idx);
                    tab.split_id = None;
                    let len = self.groups[g].tabs.len();
                    adjust_active_on_close(&mut self.groups[g].active_idx, idx, len);
                    self.groups[g].cleanup_orphan_splits();
                    self.clear_pending_split_if_invalid();
                    let new_idx = self.groups[code_slot].tabs.len();
                    self.groups[code_slot].tabs.push(tab);
                    new_idx
                };
                self.groups[code_slot].active_idx = Some(target_idx);
                self.tab_anim_seqs[code_slot] = self.tab_anim_seqs[code_slot].wrapping_add(1);
                if self.code_window.is_some() {
                    self.focus_code_window(cx);
                } else {
                    self.pop_out_code_window(cx);
                }
                cx.notify();
                return;
            }
            if open_target == FileOpenTarget::InlineSplit && self.code_window.is_some() && g == code_slot {
                self.dock_code_window(cx);
            }
            self.groups[g].active_idx = Some(idx);
            self.active_group = g;
            if open_target == FileOpenTarget::InlineSplit || !self.groups[1 - g].is_empty() {
                self.split_open = true;
            }
            if let Some(w) = window {
                self.groups[g].tabs[idx].focus(w, cx);
            }
            cx.notify();
            return;
        }
        let Some(pane) = self.create_editor_pane(server_host, path.clone(), None, cx) else {
            return;
        };
        let host = server_host.to_string();
        if open_target == FileOpenTarget::InlineSplit && self.code_window.is_some() {
            self.dock_code_window(cx);
        }
        let target = if want_window {
            code_slot
        } else if open_target == FileOpenTarget::InlineSplit {
            1 - self.active_group
        } else {
            code_slot
        };
        let tab_flags = pane.read(cx).tab_flags();
        let tab_id = self.alloc_tab_id();
        let idx = self.groups[target].tabs.len();
        self.groups[target].tabs.push(OpenTab {
            id: tab_id,
            server_host: host,
            kind: TabKind::Editor {
                path,
                pane,
                tab_flags,
            },
            split_id: None,
        });
        self.groups[target].active_idx = Some(idx);
        self.tab_anim_seqs[target] = self.tab_anim_seqs[target].wrapping_add(1);
        if want_window {
            if self.code_window.is_some() {
                self.focus_code_window(cx);
            } else {
                self.pop_out_code_window(cx);
            }
            cx.notify();
            return;
        }
        self.active_group = target;
        if open_target == FileOpenTarget::InlineSplit || !self.groups[1 - target].is_empty() {
            self.split_open = true;
        }
        if let Some(w) = window {
            self.groups[target].tabs[idx].focus(w, cx);
        }
        cx.notify();
    }

    fn open_session_by_id(
        &mut self,
        server_host: &str,
        session_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sess = self
            .sessions_by_server
            .get(server_host)
            .and_then(|list| list.iter().find(|s| s.id == session_id))
            .cloned();
        if let Some(s) = sess {
            self.open_session_tab(server_host, s, false, cx);
            if let Some(tab) = self.active_tab() {
                tab.focus(window, cx);
            }
        }
    }

    fn send_close_session(&mut self, host: String, sid: String, cx: &mut Context<Self>) {
        let key = (host.clone(), sid.clone());
        self.closing_sessions
            .insert(key.clone(), std::time::Instant::now());
        if let Some(list) = self.sessions_by_server.get_mut(&host) {
            list.retain(|s| s.id != sid);
        }
        let Some(client) = self.clients.get(&host).cloned() else {
            self.closing_sessions.remove(&key);
            return;
        };
        let sid_req = sid.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.rt.spawn(async move {
            let mut res = client.close_session(&sid_req).await;
            if let Err(ref err) = res {
                let msg = err.to_string();
                if msg.contains("404") || msg.to_lowercase().contains("not found") {
                    res = Ok(());
                } else {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    res = client.close_session(&sid_req).await;
                    if let Err(ref err2) = res {
                        let msg2 = err2.to_string();
                        if msg2.contains("404") || msg2.to_lowercase().contains("not found") {
                            res = Ok(());
                        }
                    }
                }
            }
            let _ = tx.send(res.map_err(|e| e.to_string()));
        });
        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.await {
                let _ = this.update(cx, |ws, cx| match res {
                    Ok(()) => {
                        ws.show_toast("Terminated remote session", false, cx);
                    }
                    Err(err) => {
                        ws.closing_sessions.remove(&key);
                        ws.show_toast(format!("Failed to terminate session: {err}"), true, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn close_tabs_for_remote_exit(
        &mut self,
        server_host: &str,
        session_id: &str,
        cx: &mut Context<Self>,
    ) {
        let mut changed = false;
        for g_idx in 0..2 {
            while let Some(idx) = self.groups[g_idx]
                .tabs
                .iter()
                .position(|t| t.server_host == server_host && t.session_id() == Some(session_id))
            {
                self.groups[g_idx].tabs.remove(idx);
                let new_len = self.groups[g_idx].tabs.len();
                adjust_active_on_close(&mut self.groups[g_idx].active_idx, idx, new_len);
                changed = true;
            }
            self.groups[g_idx].cleanup_orphan_splits();
        }
        self.clear_pending_split_if_invalid();
        if let Some(list) = self.sessions_by_server.get_mut(server_host) {
            list.retain(|s| s.id != session_id);
        }
        if !changed {
            return;
        }
        for g_idx in 0..2 {
            if self.groups[g_idx].is_empty() && !self.groups[1 - g_idx].is_empty() {
                self.split_open = false;
                self.active_group = 1 - g_idx;
                break;
            }
        }
        self.sync_explorer_to_active_session(cx);
        self.sync_dir_activity_watch(cx);
        crate::trim_process_memory();
        cx.notify();
    }

    fn show_confirm_modal(
        &mut self,
        modal: ConfirmModal,
        window: Option<&Window>,
        cx: &mut Context<Self>,
    ) {
        self.context_menu.close();
        self.context_menu_window = None;
        self.confirm_modal = Some(modal);
        self.confirm_modal_window = window.map(|w| w.window_handle());
        self.confirm_modal_focus_touched = false;
        cx.notify();
    }

    pub(crate) fn dismiss_confirm_modal(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        self.confirm_modal = None;
        self.confirm_modal_window = None;
        if let Some(w) = window {
            self.restore_focus(w, cx);
        }
        cx.notify();
    }

    fn save_and_close_dirty_tabs(
        &mut self,
        action: ConfirmAction,
        window: Option<&Window>,
        cx: &mut Context<Self>,
    ) {
        let mut dirty_panes: Vec<Entity<EditorPane>> = Vec::new();
        let target_tab_identity: Option<(usize, String, String)> = match &action {
            ConfirmAction::CloseTab { group_idx, tab_idx } => {
                if let Some(tab) = self.groups.get(*group_idx).and_then(|g| g.tabs.get(*tab_idx)) {
                    if let Some(ed) = tab.editor_pane() {
                        if ed.read(cx).dirty {
                            dirty_panes.push(ed);
                        }
                    }
                    tab.editor_path()
                        .map(|p| (*group_idx, tab.server_host.clone(), p.to_string()))
                } else {
                    None
                }
            }
            ConfirmAction::CloseOtherTabs { group_idx, keep_idx } => {
                if let Some(group) = self.groups.get(*group_idx) {
                    for (i, tab) in group.tabs.iter().enumerate() {
                        if i == *keep_idx {
                            continue;
                        }
                        if let Some(ed) = tab.editor_pane() {
                            if ed.read(cx).dirty {
                                dirty_panes.push(ed);
                            }
                        }
                    }
                    group
                        .tabs
                        .get(*keep_idx)
                        .and_then(|t| t.editor_path().or(t.session_id()).map(|k| (*group_idx, t.server_host.clone(), k.to_string())))
                } else {
                    None
                }
            }
            ConfirmAction::CloseAllTabs { group_idx } => {
                if let Some(group) = self.groups.get(*group_idx) {
                    for tab in &group.tabs {
                        if let Some(ed) = tab.editor_pane() {
                            if ed.read(cx).dirty {
                                dirty_panes.push(ed);
                            }
                        }
                    }
                }
                None
            }
            _ => return,
        };

        for ed in &dirty_panes {
            ed.update(cx, |e, cx| e.save(false, cx));
        }
        let win_handle = window.map(|w| w.window_handle());
        cx.spawn(async move |this, cx| {
            // Wait until every initiated save finishes (up to 15s) before closing saved tabs.
            for _ in 0..375 {
                cx.background_executor()
                    .timer(Duration::from_millis(40))
                    .await;
                let still_saving = cx
                    .update(|cx| dirty_panes.iter().any(|ed| ed.read(cx).saving))
                    .unwrap_or(false);
                if !still_saving {
                    break;
                }
            }
            let _ = this.update(cx, |ws, cx| {
                let any_failed = dirty_panes.iter().any(|ed| ed.read(cx).dirty);
                match action {
                    ConfirmAction::CloseTab { group_idx, tab_idx } => {
                        if any_failed {
                            return;
                        }
                        let resolved = target_tab_identity
                            .as_ref()
                            .and_then(|(_, h, p)| ws.find_editor_tab(h, p))
                            .unwrap_or((group_idx, tab_idx));
                        ws.close_tab_force(resolved.0, resolved.1, None, cx);
                    }
                    ConfirmAction::CloseOtherTabs { group_idx, keep_idx } => {
                        if !any_failed {
                            let resolved_keep = target_tab_identity
                                .as_ref()
                                .and_then(|(g, h, key)| {
                                    ws.groups.get(*g).and_then(|grp| {
                                        grp.tabs.iter().position(|t| {
                                            t.server_host == *h
                                                && (t.editor_path() == Some(key.as_str())
                                                    || t.session_id() == Some(key.as_str()))
                                        })
                                    })
                                })
                                .unwrap_or(keep_idx);
                            ws.close_other_tabs_force(group_idx, resolved_keep, None, cx);
                        }
                    }
                    ConfirmAction::CloseAllTabs { group_idx } => {
                        if !any_failed {
                            ws.close_all_tabs_force(group_idx, None, cx);
                        }
                    }
                    _ => {}
                }
            });
            if let Some(wh) = win_handle {
                let _ = wh.update(cx, |_, w, app_cx| {
                    if let Some(ent) = this.upgrade() {
                        ent.read(app_cx).restore_focus(w, app_cx);
                    }
                });
            }
        })
        .detach();
    }

    pub(crate) fn confirm_modal_primary(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let Some(modal) = self.confirm_modal.take() else {
            return;
        };
        self.confirm_modal_window = None;
        match modal.action {
            ConfirmAction::CloseTab { .. }
            | ConfirmAction::CloseOtherTabs { .. }
            | ConfirmAction::CloseAllTabs { .. } => {
                // Primary action for dirty tabs is safe "Save & Close".
                self.save_and_close_dirty_tabs(modal.action, window.as_deref(), cx);
            }
            ConfirmAction::DeleteFile {
                server_host,
                path,
                is_dir,
            } => {
                self.delete_file_confirmed(&server_host, path, is_dir, cx);
            }
            ConfirmAction::KillSession {
                server_host,
                session_id,
            } => {
                self.close_remote_session_force(server_host, session_id, cx);
            }
            ConfirmAction::AccessKick { host, id } => {
                self.execute_access_kick(host, id, cx);
            }
            ConfirmAction::AccessRotate { host, id } => {
                self.execute_access_rotate(host, id, cx);
            }
            ConfirmAction::AccessDelete { host, id } => {
                self.execute_access_delete(host, id, cx);
            }
            ConfirmAction::RemoveServer { host } => {
                self.remove_server(host, cx);
            }
            ConfirmAction::ResetSettings => {
                self.reset_settings_to_defaults(cx);
            }
            ConfirmAction::RestartForUpdate => {
                self.restart_for_update_force(cx);
            }
        }
        if let Some(w) = window {
            self.restore_focus(w, cx);
        }
        cx.notify();
    }

    pub(crate) fn confirm_modal_secondary(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let Some(modal) = self.confirm_modal.take() else {
            return;
        };
        self.confirm_modal_window = None;
        match modal.action {
            ConfirmAction::CloseTab { group_idx, tab_idx } => {
                self.close_tab_force(group_idx, tab_idx, window, cx);
            }
            ConfirmAction::CloseOtherTabs { group_idx, keep_idx } => {
                self.close_other_tabs_force(group_idx, keep_idx, window, cx);
            }
            ConfirmAction::CloseAllTabs { group_idx } => {
                self.close_all_tabs_force(group_idx, window, cx);
            }
            _ => {
                if let Some(w) = window {
                    self.restore_focus(w, cx);
                }
                cx.notify();
            }
        }
    }

    fn close_tab(
        &mut self,
        group_idx: usize,
        tab_idx: usize,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if group_idx >= 2 || tab_idx >= self.groups[group_idx].tabs.len() {
            return;
        }
        if let Some(ed) = self.groups[group_idx].tabs[tab_idx].editor_pane() {
            let er = ed.read(cx);
            if er.dirty {
                let fname = er.file_name();
                self.show_confirm_modal(
                    ConfirmModal {
                        title: format!("Unsaved changes in {fname}"),
                        detail: "Save your changes before closing this tab, or discard them.".into(),
                        confirm_label: "Save & Close",
                        secondary_label: Some("Discard Changes"),
                        danger: false,
                        action: ConfirmAction::CloseTab { group_idx, tab_idx },
                    },
                    window.as_deref(),
                    cx,
                );
                return;
            }
        }
        self.close_tab_force(group_idx, tab_idx, window, cx);
    }

    fn close_tab_force(
        &mut self,
        group_idx: usize,
        tab_idx: usize,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if group_idx >= 2 || tab_idx >= self.groups[group_idx].tabs.len() {
            return;
        }
        let removed = self.groups[group_idx].tabs.remove(tab_idx);
        // Closing a tab only detaches the tab; keep the remote session alive in the sidebar
        // and prevent the next session poll from auto-reopening it.
        self.auto_opened_servers.insert(removed.server_host);
        let new_len = self.groups[group_idx].tabs.len();
        adjust_active_on_close(&mut self.groups[group_idx].active_idx, tab_idx, new_len);
        self.groups[group_idx].cleanup_orphan_splits();
        self.clear_pending_split_if_invalid();
        let code_slot = self.group_slot(GroupRole::Code);
        if self.code_window.is_some() && group_idx == code_slot {
            if self.groups[code_slot].is_empty() {
                self.dock_code_window(cx);
                let main_win = self.main_window;
                cx.spawn(async move |_, cx| {
                    let _ = cx.update(|cx| {
                        let _ = main_win.update(cx, |_, w, _| w.activate_window());
                    });
                })
                .detach();
            } else if let Some(w) = window {
                if let Some(tab) = self.groups[code_slot].active_tab() {
                    tab.focus(w, cx);
                }
            }
            cx.notify();
            return;
        }
        if self.groups[group_idx].is_empty() && !self.groups[1 - group_idx].is_empty() {
            self.split_open = false;
            self.active_group = 1 - group_idx;
        }
        self.sync_explorer_to_active_session(cx);
        self.sync_dir_activity_watch(cx);
        if let Some(w) = window {
            self.restore_focus(w, cx);
        }
        crate::trim_process_memory();
        cx.notify();
    }

    fn close_other_tabs(
        &mut self,
        group_idx: usize,
        keep_idx: usize,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if group_idx >= 2 || keep_idx >= self.groups[group_idx].tabs.len() {
            return;
        }
        let dirty_count = self.groups[group_idx]
            .tabs
            .iter()
            .enumerate()
            .filter(|(i, t)| *i != keep_idx && t.editor_pane().is_some_and(|e| e.read(cx).dirty))
            .count();
        if dirty_count > 0 {
            let noun = if dirty_count == 1 { "tab" } else { "tabs" };
            self.show_confirm_modal(
                ConfirmModal {
                    title: format!("Unsaved changes in {dirty_count} other {noun}"),
                    detail: "Save changes in those tabs before closing them, or discard all unsaved edits.".into(),
                    confirm_label: "Save & Close",
                    secondary_label: Some("Discard Changes"),
                    danger: false,
                    action: ConfirmAction::CloseOtherTabs { group_idx, keep_idx },
                },
                window.as_deref(),
                cx,
            );
            return;
        }
        self.close_other_tabs_force(group_idx, keep_idx, window, cx);
    }

    fn close_other_tabs_force(
        &mut self,
        group_idx: usize,
        keep_idx: usize,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if group_idx >= 2 || keep_idx >= self.groups[group_idx].tabs.len() {
            return;
        }
        let mut kept = self.groups[group_idx].tabs.remove(keep_idx);
        kept.split_id = None;
        let removed: Vec<OpenTab> = self.groups[group_idx].tabs.drain(..).collect();
        for tab in removed {
            self.auto_opened_servers.insert(tab.server_host);
        }
        self.groups[group_idx].tabs.push(kept);
        self.groups[group_idx].active_idx = Some(0);
        self.groups[group_idx].splits.clear();
        self.clear_pending_split_if_invalid();
        self.sync_explorer_to_active_session(cx);
        self.sync_dir_activity_watch(cx);
        if let Some(w) = window {
            self.restore_focus(w, cx);
        }
        crate::trim_process_memory();
        cx.notify();
    }

    fn close_all_tabs(
        &mut self,
        group_idx: usize,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if group_idx >= 2 {
            return;
        }
        let dirty_count = self.groups[group_idx]
            .tabs
            .iter()
            .filter(|t| t.editor_pane().is_some_and(|e| e.read(cx).dirty))
            .count();
        if dirty_count > 0 {
            let noun = if dirty_count == 1 { "tab" } else { "tabs" };
            self.show_confirm_modal(
                ConfirmModal {
                    title: format!("Unsaved changes in {dirty_count} {noun}"),
                    detail: "Save all modified files before closing these tabs, or discard all unsaved edits.".into(),
                    confirm_label: "Save & Close",
                    secondary_label: Some("Discard Changes"),
                    danger: false,
                    action: ConfirmAction::CloseAllTabs { group_idx },
                },
                window.as_deref(),
                cx,
            );
            return;
        }
        self.close_all_tabs_force(group_idx, window, cx);
    }

    fn close_all_tabs_force(
        &mut self,
        group_idx: usize,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if group_idx >= 2 {
            return;
        }
        let removed: Vec<OpenTab> = self.groups[group_idx].tabs.drain(..).collect();
        for tab in removed {
            self.auto_opened_servers.insert(tab.server_host);
        }
        self.groups[group_idx].active_idx = None;
        self.groups[group_idx].splits.clear();
        self.clear_pending_split_if_invalid();
        let code_slot = self.group_slot(GroupRole::Code);
        if self.code_window.is_some() && group_idx == code_slot {
            self.dock_code_window(cx);
            let main_win = self.main_window;
            cx.spawn(async move |_, cx| {
                let _ = cx.update(|cx| {
                    let _ = main_win.update(cx, |_, w, _| w.activate_window());
                });
            })
            .detach();
            cx.notify();
            return;
        }
        if !self.groups[1 - group_idx].is_empty() {
            self.split_open = false;
            self.active_group = 1 - group_idx;
        }
        self.sync_explorer_to_active_session(cx);
        self.sync_dir_activity_watch(cx);
        if let Some(w) = window {
            self.restore_focus(w, cx);
        }
        crate::trim_process_memory();
        cx.notify();
    }

    fn focused_group_slot(&self, window: &Window, cx: &App) -> usize {
        for slot in [self.active_group, 1 - self.active_group] {
            if let Some(tab) = self.groups[slot].active_tab() {
                if tab.is_focused(window, cx) {
                    return slot;
                }
            }
            if let Some((_, indices, _)) = self.groups[slot].active_split() {
                for idx in indices {
                    if self.groups[slot]
                        .tabs
                        .get(idx)
                        .is_some_and(|t| t.is_focused(window, cx))
                    {
                        return slot;
                    }
                }
            }
        }
        self.active_group
    }

    /// Keeps Explorer's File Tree aligned with the active session tab's `(server_host, dir)`.
    fn sync_explorer_to_session_tab(&mut self, slot: usize, idx: usize, cx: &mut Context<Self>) {
        let Some(tab) = self.groups.get(slot).and_then(|g| g.tabs.get(idx)) else {
            return;
        };
        let Some(pane) = tab.terminal_pane() else {
            return;
        };
        let (host, dir) = {
            let p = pane.read(cx);
            (p.server_host.clone(), p.session.dir.clone())
        };
        if host.is_empty() {
            return;
        }
        self.active_server = host.clone();
        if !self.settings.show_files_in_explorer || dir.is_empty() {
            return;
        }
        let norm_cur = self.file_tree.root_path.trim_end_matches('/');
        let norm_new = dir.trim_end_matches('/');
        if self.file_tree.server_host != host || norm_cur != norm_new {
            self.open_tree_root(&host, &dir, cx);
        }
    }

    fn sync_explorer_to_active_session(&mut self, cx: &mut Context<Self>) {
        for slot in [self.active_group, 1 - self.active_group] {
            if let Some(idx) = self.groups[slot].active_idx {
                if self.groups[slot]
                    .tabs
                    .get(idx)
                    .and_then(|t| t.terminal_pane())
                    .is_some()
                {
                    self.sync_explorer_to_session_tab(slot, idx, cx);
                    return;
                }
            }
        }
    }

    /// Frees shaped-line caches on terminal tabs that are not currently visible.
    fn release_hidden_tab_caches(&self, cx: &mut Context<Self>) {
        let single_slot = self.visible_single_slot();
        for (slot, group) in self.groups.iter().enumerate() {
            let slot_visible = self.view_mode == ViewMode::Terminal
                && (self.split_open || slot == single_slot);
            let active_split_idxs: Vec<usize> = group
                .active_split()
                .map(|(_, idxs, _)| idxs)
                .unwrap_or_default();
            for (idx, tab) in group.tabs.iter().enumerate() {
                let is_vis = slot_visible
                    && (group.active_idx == Some(idx) || active_split_idxs.contains(&idx));
                if is_vis {
                    continue;
                }
                if let TabKind::Terminal { pane, .. } = &tab.kind {
                    pane.update(cx, |p, _| p.clear_render_cache());
                }
            }
        }
    }

    fn activate_tab_in_group(
        &mut self,
        slot: usize,
        idx: usize,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if self.groups.get(slot).and_then(|g| g.tabs.get(idx)).is_none() {
            return;
        }
        self.context_menu.close();
        self.transition_view_mode(ViewMode::Terminal, cx);
        self.active_group = slot;
        self.groups[slot].active_idx = Some(idx);
        self.clear_pending_split_if_invalid();
        self.tab_anim_seqs[slot] = self.tab_anim_seqs[slot].wrapping_add(1);
        self.release_hidden_tab_caches(cx);
        if let Some(w) = window {
            self.groups[slot].tabs[idx].focus(w, cx);
        }
        self.sync_explorer_to_session_tab(slot, idx, cx);
        self.sync_dir_activity_watch(cx);
        cx.notify();
    }

    fn switch_tab_relative(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let cur_group = self.focused_group_slot(window, cx);
        let cur_idx = self.groups[cur_group].active_idx;
        let lengths = [self.groups[0].tabs.len(), self.groups[1].tabs.len()];
        let single_slot = self.visible_single_slot();
        if let Some((slot, idx)) = step_tab_slot(
            lengths,
            self.split_open,
            single_slot,
            cur_group,
            cur_idx,
            delta,
        ) {
            self.activate_tab_in_group(slot, idx, Some(window), cx);
            self.sync_ambient_chrome(false, true, false, cx);
        }
    }

    fn switch_tab_index(&mut self, target_idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        let lengths = [self.groups[0].tabs.len(), self.groups[1].tabs.len()];
        let single_slot = self.visible_single_slot();
        if let Some((slot, idx)) = nth_tab_slot(lengths, self.split_open, single_slot, target_idx) {
            self.activate_tab_in_group(slot, idx, Some(window), cx);
            self.sync_ambient_chrome(false, true, false, cx);
        }
    }

    fn close_focused_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let slot = self.focused_group_slot(window, cx);
        if let Some(idx) = self.groups[slot].active_idx {
            self.active_group = slot;
            self.close_tab(slot, idx, Some(window), cx);
        }
    }

    fn show_toast(&mut self, msg: impl Into<String>, is_err: bool, cx: &mut Context<Self>) {
        let tone = if is_err {
            ToastTone::Error
        } else {
            ToastTone::Success
        };
        let eyebrow = if is_err { "Error" } else { "now" };
        let ttl = if is_err { 4400 } else { 2900 };
        self.push_toast(tone, eyebrow.into(), msg.into(), None, None, ttl, cx);
    }

    #[allow(clippy::too_many_arguments)]
    fn push_toast(
        &mut self,
        tone: ToastTone,
        eyebrow: String,
        title: String,
        detail: Option<String>,
        target_session: Option<(String, String)>,
        ttl_ms: u64,
        cx: &mut Context<Self>,
    ) {
        self.push_toast_inner(
            tone,
            None,
            eyebrow,
            title,
            detail,
            target_session,
            false,
            ttl_ms,
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn push_toast_with_agent(
        &mut self,
        tone: ToastTone,
        agent: Option<String>,
        eyebrow: String,
        title: String,
        detail: Option<String>,
        target_session: Option<(String, String)>,
        ttl_ms: u64,
        cx: &mut Context<Self>,
    ) {
        self.push_toast_inner(
            tone,
            agent,
            eyebrow,
            title,
            detail,
            target_session,
            false,
            ttl_ms,
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn push_toast_inner(
        &mut self,
        tone: ToastTone,
        agent: Option<String>,
        eyebrow: String,
        title: String,
        detail: Option<String>,
        target_session: Option<(String, String)>,
        restart_on_click: bool,
        ttl_ms: u64,
        cx: &mut Context<Self>,
    ) {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let id = self.toast_seq;
        self.toasts.push(ToastCardData {
            id,
            tone,
            agent,
            eyebrow,
            title,
            detail,
            ttl_ms,
            exiting: false,
            target_session,
            restart_on_click,
        });
        while self.toasts.len() > 3 {
            self.toasts.remove(0);
        }
        cx.notify();

        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(ttl_ms))
                .await;
            while notification_overlay::is_toast_hovered(id) {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
            }
            let _ = this.update(cx, |ws, cx| {
                ws.dismiss_toast(id, cx);
            });
        })
        .detach();
    }

    fn dismiss_toast(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(item) = self.toasts.iter_mut().find(|t| t.id == id) else {
            return;
        };
        if item.exiting {
            return;
        }
        item.exiting = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(180))
                .await;
            let _ = this.update(cx, |ws, cx| {
                let before = ws.toasts.len();
                ws.toasts.retain(|t| t.id != id);
                if ws.toasts.len() != before {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn jump_to_notification_session(
        &mut self,
        host: &str,
        session_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.transition_view_mode(ViewMode::Terminal, cx);
        for slot in 0..2 {
            if let Some(idx) = self.groups[slot]
                .tabs
                .iter()
                .position(|t| t.server_host == host && t.session_id() == Some(session_id))
            {
                self.activate_tab_in_group(slot, idx, Some(window), cx);
                return;
            }
        }
        if let Some(sess) = self
            .sessions_by_server
            .get(host)
            .and_then(|list| list.iter().find(|s| s.id == session_id))
            .cloned()
        {
            self.active_server = host.to_string();
            self.open_session_tab(host, sess, false, cx);
            if let Some(tab) = self.active_tab() {
                tab.focus(window, cx);
            }
            cx.notify();
        }
    }

    fn set_qr_copied(&mut self, key: String, cx: &mut Context<Self>) {
        self.qr_copied_key = Some(key.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1800))
                .await;
            let _ = this.update(cx, |ws, cx| {
                if ws.qr_copied_key.as_deref() == Some(key.as_str()) {
                    ws.qr_copied_key = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn copy_to_clipboard(&mut self, label: &str, text: &str, cx: &mut Context<Self>) {
        clipboard::copy_text_to_system(text.to_string(), cx);
        self.show_toast(format!("Copied {label}"), false, cx);
    }

    fn refresh_tree_parent(&mut self, host: &str, dir: &str, cx: &mut Context<Self>) {
        if dir == self.file_tree.root_path || self.file_tree.root_path.is_empty() {
            self.load_tree_root(host, dir, cx);
        } else {
            self.file_tree.expanded.insert(dir.to_string());
            self.load_tree_dir(host, dir, cx);
        }
    }

    fn reveal_in_explorer(&mut self, host: &str, path: &str, cx: &mut Context<Self>) {
        let parent = path
            .rsplit_once('/')
            .map(|(p, _)| if p.is_empty() { "/" } else { p })
            .unwrap_or("~");
        self.sidebar_open = true;
        self.files_expanded = true;
        self.settings.show_files_in_explorer = true;
        self.file_tree.selected = Some(path.to_string());
        self.open_tree_root(host, parent, cx);
        cx.notify();
    }

    fn open_file_prompt(
        &mut self,
        server_host: String,
        kind: FilePromptKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let initial = match &kind {
            FilePromptKind::NewFile { .. } | FilePromptKind::NewFolder { .. } => String::new(),
            FilePromptKind::Rename { old_path } => old_path
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or("")
                .to_string(),
        };
        let placeholder = match &kind {
            FilePromptKind::NewFile { .. } => "filename.rs",
            FilePromptKind::NewFolder { .. } => "folder-name",
            FilePromptKind::Rename { .. } => "new-name",
        };
        self.file_prompt_modal.open = true;
        self.file_prompt_modal.server_host = server_host;
        self.file_prompt_modal.kind = kind;
        self.file_prompt_modal.submitting = false;
        self.file_prompt_modal.error = None;
        self.file_prompt_modal.input.update(cx, |i, cx| {
            i.placeholder = placeholder.into();
            i.set_value(initial, cx);
        });
        self.file_prompt_modal
            .input
            .read(cx)
            .focus_handle
            .focus(window);
        cx.notify();
    }

    fn submit_file_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_prompt_modal.submitting {
            return;
        }
        let raw_name = self.file_prompt_modal.input.read(cx).value.trim().to_string();
        if raw_name.is_empty() || raw_name == "." || raw_name == ".." || raw_name.contains('/') {
            self.file_prompt_modal.error =
                Some("Enter a valid name without path separators".into());
            cx.notify();
            return;
        }
        let host = self.file_prompt_modal.server_host.clone();
        let Some(client) = self.clients.get(&host).cloned() else {
            self.file_prompt_modal.error = Some("Server client unavailable".into());
            cx.notify();
            return;
        };
        self.file_prompt_modal.submitting = true;
        self.file_prompt_modal.error = None;
        cx.notify();

        let kind = self.file_prompt_modal.kind.clone();
        let win_handle = window.window_handle();

        match kind {
            FilePromptKind::NewFile { dir } => {
                let full = file_tree::join_remote_path(&dir, &raw_name);
                let full_req = full.clone();
                let (tx, rx) = tokio::sync::oneshot::channel();
                self.rt.spawn(async move {
                    let _ = tx.send(
                        client
                            .write_file(&full_req, "", 0)
                            .await
                            .map(|_| ())
                            .map_err(|e| e.to_string()),
                    );
                });
                let ws_entity = cx.entity().clone();
                cx.spawn(async move |this, cx| {
                    if let Ok(res) = rx.await {
                        let mut should_open = false;
                        let _ = this.update(cx, |ws, cx| {
                            ws.file_prompt_modal.submitting = false;
                            match res {
                                Ok(()) => {
                                    ws.file_prompt_modal.open = false;
                                    ws.file_tree.selected = Some(full.clone());
                                    ws.refresh_tree_parent(&host, &dir, cx);
                                    ws.show_toast(format!("Created {raw_name}"), false, cx);
                                    should_open = true;
                                }
                                Err(e) => ws.file_prompt_modal.error = Some(e),
                            }
                            cx.notify();
                        });
                        if should_open {
                            let _ = win_handle.update(cx, |_, window, app_cx| {
                                ws_entity.update(app_cx, |ws, cx| {
                                    ws.open_editor_tab(&host, full.clone(), false, window, cx);
                                });
                            });
                        }
                    }
                })
                .detach();
            }
            FilePromptKind::NewFolder { dir } => {
                let full = file_tree::join_remote_path(&dir, &raw_name);
                let full_req = full.clone();
                let (tx, rx) = tokio::sync::oneshot::channel();
                self.rt.spawn(async move {
                    let _ = tx.send(
                        client
                            .create_dir("local", &full_req)
                            .await
                            .map(|_| ())
                            .map_err(|e| e.to_string()),
                    );
                });
                cx.spawn(async move |this, cx| {
                    if let Ok(res) = rx.await {
                        let _ = this.update(cx, |ws, cx| {
                            ws.file_prompt_modal.submitting = false;
                            match res {
                                Ok(()) => {
                                    ws.file_prompt_modal.open = false;
                                    ws.file_tree.selected = Some(full.clone());
                                    ws.refresh_tree_parent(&host, &dir, cx);
                                    ws.show_toast(format!("Created folder {raw_name}"), false, cx);
                                }
                                Err(e) => ws.file_prompt_modal.error = Some(e),
                            }
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
            FilePromptKind::Rename { old_path } => {
                let parent = old_path
                    .trim_end_matches('/')
                    .rsplit_once('/')
                    .map(|(p, _)| if p.is_empty() { "/" } else { p })
                    .unwrap_or("~")
                    .to_string();
                let new_path = file_tree::join_remote_path(&parent, &raw_name);
                if new_path == old_path {
                    self.file_prompt_modal.submitting = false;
                    self.file_prompt_modal.open = false;
                    self.restore_focus(window, cx);
                    cx.notify();
                    return;
                }
                let old_req = old_path.clone();
                let new_req = new_path.clone();
                let (tx, rx) = tokio::sync::oneshot::channel();
                self.rt.spawn(async move {
                    let _ = tx.send(
                        client
                            .rename_file(&old_req, &new_req)
                            .await
                            .map_err(|e| e.to_string()),
                    );
                });
                cx.spawn(async move |this, cx| {
                    if let Ok(res) = rx.await {
                        let _ = this.update(cx, |ws, cx| {
                            ws.file_prompt_modal.submitting = false;
                            match res {
                                Ok(()) => {
                                    ws.file_prompt_modal.open = false;
                                    // Update any open editor tab referencing this file.
                                    for group in &mut ws.groups {
                                        for tab in &mut group.tabs {
                                            if tab.server_host == host {
                                                if let TabKind::Editor { path, pane, .. } = &mut tab.kind
                                                {
                                                    if *path == old_path {
                                                        *path = new_path.clone();
                                                        pane.update(cx, |ed, cx| {
                                                            ed.rename_path(new_path.clone(), cx);
                                                        });
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    ws.file_tree.selected = Some(new_path.clone());
                                    ws.refresh_tree_parent(&host, &parent, cx);
                                    ws.show_toast(format!("Renamed to {raw_name}"), false, cx);
                                }
                                Err(e) => ws.file_prompt_modal.error = Some(e),
                            }
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
        }
    }

    fn duplicate_file(&mut self, server_host: &str, src_path: String, cx: &mut Context<Self>) {
        let Some(client) = self.clients.get(server_host).cloned() else {
            return;
        };
        let host = server_host.to_string();
        let (parent, name) = match src_path.rsplit_once('/') {
            Some((p, n)) => (if p.is_empty() { "/" } else { p }.to_string(), n.to_string()),
            None => ("~".to_string(), src_path.clone()),
        };
        let copy_name = match name.rsplit_once('.') {
            Some((stem, ext)) if !stem.is_empty() => format!("{stem}.copy.{ext}"),
            _ => format!("{name}.copy"),
        };
        let dst_path = file_tree::join_remote_path(&parent, &copy_name);
        let dst_req = dst_path.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.rt.spawn(async move {
            let res = match client.preview_file(&src_path).await {
                Ok(prev) if prev.binary => Err("Cannot duplicate binary file in place".into()),
                Ok(prev) => client
                    .write_file(&dst_req, &prev.content, 0)
                    .await
                    .map(|_| ())
                    .map_err(|e| e.to_string()),
                Err(e) => Err(e.to_string()),
            };
            let _ = tx.send(res);
        });
        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.await {
                let _ = this.update(cx, |ws, cx| match res {
                    Ok(()) => {
                        ws.file_tree.selected = Some(dst_path.clone());
                        ws.refresh_tree_parent(&host, &parent, cx);
                        ws.show_toast(format!("Duplicated to {copy_name}"), false, cx);
                    }
                    Err(e) => ws.show_toast(format!("Duplicate failed: {e}"), true, cx),
                });
            }
        })
        .detach();
    }

    fn toggle_split(&mut self, cx: &mut Context<Self>) {
        let slot = if self.split_open && self.code_window.is_none() {
            self.active_group
        } else {
            self.visible_single_slot()
        };
        if self.groups[slot].active_split().is_some()
            || self.pending_split.is_some_and(|ps| ps.slot == slot)
            || !self.groups[slot].is_empty()
        {
            self.start_or_toggle_chrome_split(slot, true, None, cx);
            return;
        }
        if self.code_window.is_some() {
            self.dock_code_window(cx);
            return;
        }
        self.split_open = !self.split_open;
        self.view_anim_seq = self.view_anim_seq.wrapping_add(1);
        cx.notify();
    }

    fn code_window_title(&self, cx: &App) -> String {
        let code_slot = self.group_slot(GroupRole::Code);
        let name = self.groups[code_slot]
            .active_tab()
            .and_then(|t| t.editor_pane())
            .map(|e| e.read(cx).file_name());
        format_code_window_title(name.as_deref())
    }

    fn focus_code_window(&self, cx: &mut Context<Self>) {
        let Some(handle) = self.code_window else {
            return;
        };
        let ws = cx.entity().clone();
        cx.spawn(async move |_, cx| {
            let _ = cx.update(|cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    window.activate_window();
                    let active_tab = {
                        let r = ws.read(cx);
                        let slot = r.group_slot(GroupRole::Code);
                        r.groups[slot].active_tab().and_then(|t| t.editor_pane())
                    };
                    if let Some(ed) = active_tab {
                        ed.read(cx).focus_handle.focus(window);
                    }
                });
            });
        })
        .detach();
    }

    fn pop_out_code_window(&mut self, cx: &mut Context<Self>) {
        if self.code_window.is_some() {
            self.focus_code_window(cx);
            return;
        }
        if self.code_window_opening {
            return;
        }
        let code_slot = self.group_slot(GroupRole::Code);
        let agent_slot = self.group_slot(GroupRole::Agent);
        if self.groups[code_slot].is_empty() {
            // If an Editor tab is open inside Chrome Split View in the main group, move it out.
            let inline_ed_idx = self.groups[agent_slot]
                .active_idx
                .filter(|&i| {
                    self.groups[agent_slot]
                        .tabs
                        .get(i)
                        .and_then(|t| t.editor_pane())
                        .is_some()
                })
                .or_else(|| {
                    self.groups[agent_slot]
                        .active_split()
                        .and_then(|(_, indices, _)| {
                            indices.into_iter().find(|&i| {
                                self.groups[agent_slot].tabs[i].editor_pane().is_some()
                            })
                        })
                })
                .or_else(|| {
                    self.groups[agent_slot]
                        .tabs
                        .iter()
                        .position(|t| t.editor_pane().is_some())
                });
            if let Some(ed_idx) = inline_ed_idx {
                self.groups[agent_slot].detach_tab_from_split(ed_idx);
                let mut tab = self.groups[agent_slot].tabs.remove(ed_idx);
                tab.split_id = None;
                let len = self.groups[agent_slot].tabs.len();
                adjust_active_on_close(&mut self.groups[agent_slot].active_idx, ed_idx, len);
                self.groups[agent_slot].cleanup_orphan_splits();
                self.clear_pending_split_if_invalid();
                self.groups[code_slot].tabs.push(tab);
                self.groups[code_slot].active_idx = Some(0);
            } else {
                self.show_toast("Open a file first to pop out File View", false, cx);
                return;
            }
        }
        self.code_window_opening = true;
        let agent_slot = self.group_slot(GroupRole::Agent);
        self.split_open = false;
        self.active_group = agent_slot;
        self.context_menu.close();
        self.context_menu_window = None;
        let title = self.code_window_title(cx);
        let ws_entity = cx.entity().clone();
        cx.spawn(async move |this, cx| {
            let _ = cx.update(|cx| {
                if this.upgrade().is_some_and(|e| e.read(cx).code_window.is_some()) {
                    if let Some(ent) = this.upgrade() {
                        ent.update(cx, |ws, _| ws.code_window_opening = false);
                    }
                    return;
                }
                let bounds = Bounds::centered(None, size(px(1400.0), px(880.0)), cx);
                let ws_for_view = ws_entity.clone();
                let ws_for_close = ws_entity.downgrade();
                let title_for_view = title.clone();
                let opened = cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Maximized(bounds)),
                        titlebar: Some(crate::window_titlebar_options(title)),
                        window_background: theme::preferred_window_background(),
                        app_id: Some("srv-desktop".into()),
                        focus: true,
                        show: true,
                        ..Default::default()
                    },
                    move |window, cx| {
                        window.on_window_should_close(cx, move |_, cx| {
                            if let Some(ent) = ws_for_close.upgrade() {
                                ent.update(cx, |ws, cx| {
                                    let dock_tabs = !ws.settings.open_files_in_window;
                                    ws.on_code_window_closed(dock_tabs, cx);
                                });
                            }
                            true
                        });
                        let view =
                            cx.new(|cx| CodeWindow::new(ws_for_view.clone(), title_for_view, window, cx));
                        let active_ed = {
                            let r = ws_for_view.read(cx);
                            let slot = r.group_slot(GroupRole::Code);
                            r.groups[slot].active_tab().and_then(|t| t.editor_pane())
                        };
                        if let Some(ed) = active_ed {
                            ed.read(cx).focus_handle.focus(window);
                        }
                        view
                    },
                );
                if let Ok(handle) = opened {
                    crate::window_icon::apply();
                    if let Some(ent) = this.upgrade() {
                        ent.update(cx, |ws, cx| {
                            ws.code_window_opening = false;
                            ws.code_window = Some(handle);
                            ws.split_open = false;
                            ws.active_group = ws.group_slot(GroupRole::Agent);
                            cx.notify();
                        });
                    }
                } else if let Some(ent) = this.upgrade() {
                    ent.update(cx, |ws, _| ws.code_window_opening = false);
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn dock_code_window(&mut self, cx: &mut Context<Self>) {
        let handle = self.code_window;
        self.on_code_window_closed(true, cx);
        if let Some(h) = handle {
            cx.spawn(async move |_, cx| {
                let _ = cx.update(|cx| {
                    let _ = h.update(cx, |_, window, _| window.remove_window());
                });
            })
            .detach();
        }
    }

    fn on_code_window_closed(&mut self, dock_tabs: bool, cx: &mut Context<Self>) {
        let closed_win = self.code_window.take().map(Into::into);
        self.code_window_opening = false;
        self.code_window_focus = None;
        if closed_win.is_some() && self.confirm_modal_window == closed_win {
            self.confirm_modal = None;
            self.confirm_modal_window = None;
        }
        if self.context_menu_window != Some(self.main_window) {
            self.context_menu.close();
            self.context_menu_window = None;
        }
        if self
            .pane_settings_popover
            .as_ref()
            .is_some_and(|p| p.window != self.main_window)
        {
            self.pane_settings_popover = None;
        }
        let code_slot = self.group_slot(GroupRole::Code);
        let agent_slot = self.group_slot(GroupRole::Agent);
        let has_dirty = self.groups[code_slot]
            .tabs
            .iter()
            .any(|t| t.editor_pane().is_some_and(|e| e.read(cx).dirty));
        if !dock_tabs && !has_dirty {
            self.groups[code_slot].tabs.clear();
            self.groups[code_slot].active_idx = None;
            self.active_group = agent_slot;
            self.split_open = false;
            crate::trim_process_memory();
            cx.notify();
            return;
        }
        if !self.groups[code_slot].is_empty() {
            if !self.groups[agent_slot].is_empty() {
                // Dock popped-out files directly into Chrome Split View alongside the active session
                // so the unified 40px titlebar and `[Session | File]` split stay seamless.
                let active_code_rel = self.groups[code_slot]
                    .active_idx
                    .unwrap_or(0)
                    .min(self.groups[code_slot].tabs.len().saturating_sub(1));
                let anchor_idx = self.groups[agent_slot]
                    .active_split()
                    .and_then(|(_, idxs, _)| idxs.first().copied())
                    .or(self.groups[agent_slot].active_idx)
                    .unwrap_or(0);
                let base_idx = self.groups[agent_slot].tabs.len();
                let moved_tabs: Vec<OpenTab> = self.groups[code_slot]
                    .tabs
                    .drain(..)
                    .map(|mut t| {
                        t.split_id = None;
                        t
                    })
                    .collect();
                self.groups[code_slot].active_idx = None;
                self.groups[code_slot].splits.clear();
                self.groups[agent_slot].tabs.extend(moved_tabs);
                let target_file_idx = base_idx + active_code_rel;
                self.split_open = false;
                self.active_group = agent_slot;
                self.pair_tabs_in_slot(
                    agent_slot,
                    anchor_idx,
                    target_file_idx,
                    SplitSide::Second,
                    SplitOrientation::Horizontal,
                    None,
                    cx,
                );
            } else {
                self.active_group = code_slot;
                self.split_open = false;
            }
        } else {
            self.active_group = agent_slot;
            self.split_open = false;
        }
        crate::trim_process_memory();
        cx.notify();
    }

    fn toggle_code_window(&mut self, cx: &mut Context<Self>) {
        if self.code_window.is_some() {
            self.dock_code_window(cx);
        } else {
            self.pop_out_code_window(cx);
        }
    }

    fn focus_browser_window(&self, cx: &mut Context<Self>) {
        let Some(handle) = self.browser_window else {
            return;
        };
        cx.spawn(async move |_, cx| {
            let _ = cx.update(|cx| {
                let _ = handle.update(cx, |bw, window, _| {
                    window.activate_window();
                    bw.focus_page(window);
                });
            });
        })
        .detach();
    }

    fn open_browser_window(&mut self, initial_url: Option<String>, cx: &mut Context<Self>) {
        let host = self.active_server.clone();
        if let Some(handle) = self.browser_window {
            let nav_url = initial_url;
            cx.spawn(async move |_, cx| {
                let _ = cx.update(|cx| {
                    let _ = handle.update(cx, |bw, window, cx| {
                        window.activate_window();
                        if let Some(ref u) = nav_url {
                            bw.navigate(u, cx);
                        }
                        bw.focus_page(window);
                    });
                });
            })
            .detach();
            return;
        }
        if self.browser_window_opening {
            return;
        }
        let Some(client) = self.clients.get(&host).cloned() else {
            self.show_toast("Connect to an SRV HTTPS node first to open Remote Browser", true, cx);
            return;
        };
        self.browser_window_opening = true;
        let rt_handle = self.rt.handle().clone();
        let ws_for_close = cx.entity().downgrade();
        let title = format!("SRV — Browser ({host})");
        cx.spawn(async move |this, cx| {
            let _ = cx.update(|cx| {
                let bounds = Bounds::centered(None, size(px(1400.0), px(880.0)), cx);
                let opened = cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Maximized(bounds)),
                        titlebar: Some(crate::window_titlebar_options(title)),
                        window_background: theme::preferred_window_background(),
                        app_id: Some("srv-desktop".into()),
                        focus: true,
                        show: true,
                        ..Default::default()
                    },
                    move |window, cx| {
                        let ws_c = ws_for_close.clone();
                        window.on_window_should_close(cx, move |_, cx| {
                            if let Some(ent) = ws_c.upgrade() {
                                ent.update(cx, |ws, cx| {
                                    ws.browser_window = None;
                                    ws.browser_window_opening = false;
                                    cx.notify();
                                });
                            }
                            true
                        });
                        let view = cx.new(|cx| {
                            BrowserWindow::new(host, client, rt_handle, initial_url, window, cx)
                        });
                        view.read(cx).focus_page(window);
                        view
                    },
                );
                if let Ok(handle) = opened {
                    crate::window_icon::apply();
                    if let Some(ent) = this.upgrade() {
                        ent.update(cx, |ws, cx| {
                            ws.browser_window_opening = false;
                            ws.browser_window = Some(handle);
                            cx.notify();
                        });
                    }
                } else if let Some(ent) = this.upgrade() {
                    ent.update(cx, |ws, _| ws.browser_window_opening = false);
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn toggle_browser_window(&mut self, cx: &mut Context<Self>) {
        if self.browser_window.is_some() {
            self.focus_browser_window(cx);
        } else {
            self.open_browser_window(None, cx);
        }
    }

    fn load_tree_root(&mut self, server_host: &str, path: &str, cx: &mut Context<Self>) {
        self.load_tree_root_inner(server_host, path, false, false, cx);
    }

    fn open_tree_root(&mut self, server_host: &str, path: &str, cx: &mut Context<Self>) {
        self.load_tree_root_inner(server_host, path, true, false, cx);
    }

    fn load_tree_root_inner(
        &mut self,
        server_host: &str,
        path: &str,
        record_recent: bool,
        notify_toast: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.clients.get(server_host).cloned() else {
            let msg = "Select an HTTPS node to browse files";
            self.file_tree.error = Some(msg.into());
            if notify_toast {
                self.show_toast(msg, true, cx);
            }
            cx.notify();
            return;
        };
        let host = server_host.to_string();
        let req_path = path.to_string();
        let req_path_toast = req_path.clone();
        let hidden = self.file_tree.show_hidden;
        self.file_tree.loading.insert(req_path.clone());
        self.file_tree.error = None;
        cx.notify();

        let (tx, rx) = tokio::sync::oneshot::channel();
        self.rt.spawn(async move {
            let _ = tx.send(client.list_files(&req_path, hidden).await.map_err(|e| e.to_string()));
        });
        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.await {
                let _ = this.update(cx, |ws, cx| {
                    match res {
                        Ok(listing) => {
                            let canonical = listing.path.clone();
                            ws.file_tree.apply_root_listing(&host, listing);
                            if record_recent {
                                ws.record_recent_dir(&host, &canonical);
                            }
                            if notify_toast {
                                ws.show_toast(format!("Opened {canonical}"), false, cx);
                            }
                        }
                        Err(e) => {
                            ws.file_tree.loading.clear();
                            ws.file_tree.error = Some(e.clone());
                            if notify_toast {
                                ws.show_toast(format!("Cannot open {req_path_toast}: {e}"), true, cx);
                            }
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn load_tree_dir(&mut self, server_host: &str, dir_path: &str, cx: &mut Context<Self>) {
        let Some(client) = self.clients.get(server_host).cloned() else {
            return;
        };
        let req_path = dir_path.to_string();
        let hidden = self.file_tree.show_hidden;
        self.file_tree.loading.insert(req_path.clone());
        cx.notify();

        let (tx, rx) = tokio::sync::oneshot::channel();
        let req_clone = req_path.clone();
        self.rt.spawn(async move {
            let _ = tx.send(
                client
                    .list_files(&req_clone, hidden)
                    .await
                    .map_err(|e| e.to_string()),
            );
        });
        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.await {
                let _ = this.update(cx, |ws, cx| {
                    ws.file_tree.loading.remove(&req_path);
                    match res {
                        Ok(listing) => ws.file_tree.apply_child_listing(listing),
                        Err(e) => ws.file_tree.error = Some(e),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn refresh_file_tree(&mut self, cx: &mut Context<Self>) {
        let host = if !self.file_tree.server_host.is_empty() {
            self.file_tree.server_host.clone()
        } else {
            self.active_session_info(cx)
                .map(|(h, _, _)| h)
                .unwrap_or_else(|| self.active_server.clone())
        };
        let root = if self.file_tree.root_path.is_empty() {
            "~".to_string()
        } else {
            self.file_tree.root_path.clone()
        };
        let expanded_dirs: Vec<String> = self.file_tree.expanded.iter().cloned().collect();
        self.load_tree_root(&host, &root, cx);
        for d in expanded_dirs {
            self.load_tree_dir(&host, &d, cx);
        }
    }

    fn handle_sidebar_action(
        &mut self,
        action: SidebarAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let resolved_file_host = if !self.file_tree.server_host.is_empty()
            && self.file_tree.server_host == self.active_server
        {
            self.file_tree.server_host.clone()
        } else {
            self.active_session_info(cx)
                .map(|(h, _, _)| h)
                .unwrap_or_else(|| self.active_server.clone())
        };
        match action {
            SidebarAction::SelectServer(host) => {
                self.active_server = host.clone();
                self.set_view_mode(ViewMode::Terminal, Some(window), cx);
                if self.settings.show_files_in_explorer {
                    self.file_tree.reset_for_server(&host);
                    let dir = self
                        .config
                        .server_by_host(&host)
                        .map(|s| s.default_dir())
                        .unwrap_or_else(|| "~".into());
                    self.load_tree_root(&host, &dir, cx);
                }
            }
            SidebarAction::OpenOnboard => {
                self.open_onboard_modal(OnboardTab::Join, window, cx);
            }
            SidebarAction::OpenSession(sid) => {
                let host = self.active_server.clone();
                self.open_session_by_id(&host, &sid, window, cx);
            }
            SidebarAction::RenameSession(sid, cur) => {
                let host = self.active_server.clone();
                self.open_rename_modal(host, sid, cur, window, cx);
            }
            SidebarAction::CloseSession(sid) => {
                let host = self.active_server.clone();
                self.close_remote_session(host, sid, cx);
            }
            SidebarAction::NewSession => self.open_new_session_modal(window, cx),
            SidebarAction::ToggleSection(sec) => {
                match sec {
                    SidebarSection::Servers => self.servers_expanded = !self.servers_expanded,
                    SidebarSection::Personal => self.personal_expanded = !self.personal_expanded,
                    SidebarSection::Team => self.team_expanded = !self.team_expanded,
                    SidebarSection::Files => {
                        self.files_expanded = !self.files_expanded;
                        if self.files_expanded && self.file_tree.root_path.is_empty() {
                            let host = self.active_server.clone();
                            self.load_tree_root(&host, "~", cx);
                        }
                    }
                }
                cx.notify();
            }
            SidebarAction::ReorderSection { from, to } => {
                self.reorder_explorer_section(from, to, cx);
            }
            SidebarAction::ReorderSession { from_id, to_id } => {
                self.reorder_session(&from_id, to_id.as_deref(), cx);
            }
            SidebarAction::SessionDragStarted => {
                if !self.split_drag_active {
                    self.split_drag_active = true;
                    cx.notify();
                }
            }
            SidebarAction::ToggleTreeDir(path) => {
                if self.file_tree.toggle_dir(&path) {
                    self.load_tree_dir(&resolved_file_host, &path, cx);
                } else {
                    cx.notify();
                }
            }
            SidebarAction::SetTreeRoot(path) => {
                self.open_tree_root(&resolved_file_host, &path, cx);
            }
            SidebarAction::StartPathEdit => {
                let cur = if self.file_tree.root_path.is_empty() {
                    "~".to_string()
                } else {
                    self.file_tree.root_path.clone()
                };
                self.path_editing = true;
                self.path_input.update(cx, |i, cx| i.set_value(cur, cx));
                self.path_input.read(cx).focus_handle.focus(window);
                cx.notify();
            }
            SidebarAction::SubmitPathEdit => {
                let target = self.path_input.read(cx).value.trim().to_string();
                self.path_editing = false;
                if !target.is_empty() {
                    self.load_tree_root_inner(&resolved_file_host, &target, true, true, cx);
                }
                self.restore_focus(window, cx);
                cx.notify();
            }
            SidebarAction::CancelPathEdit => {
                self.path_editing = false;
                self.restore_focus(window, cx);
                cx.notify();
            }
            SidebarAction::PromptNewFile(dir) => {
                self.open_file_prompt(
                    resolved_file_host,
                    FilePromptKind::NewFile { dir },
                    window,
                    cx,
                );
            }
            SidebarAction::PromptNewFolder(dir) => {
                self.open_file_prompt(
                    resolved_file_host,
                    FilePromptKind::NewFolder { dir },
                    window,
                    cx,
                );
            }
            SidebarAction::RefreshTree => self.refresh_file_tree(cx),
            SidebarAction::ToggleTreeHidden => {
                self.file_tree.show_hidden = !self.file_tree.show_hidden;
                self.file_tree.children.clear();
                self.refresh_file_tree(cx);
            }
            SidebarAction::OpenFile(path, to_side) => {
                self.file_tree.selected = Some(path.clone());
                self.open_editor_tab(&resolved_file_host, path, to_side, window, cx);
            }
            SidebarAction::OpenFileInWindow(path) => {
                self.file_tree.selected = Some(path.clone());
                self.open_editor_tab_with_target(
                    &resolved_file_host,
                    path,
                    FileOpenTarget::SeparateWindow,
                    Some(window),
                    cx,
                );
            }
            SidebarAction::DeleteFile(path, is_dir) => {
                self.file_tree.selected = Some(path.clone());
                self.prompt_delete_file(&resolved_file_host, path, is_dir, cx);
            }
            SidebarAction::InsertPath(path) => {
                if let Some(pane) = self.active_pane() {
                    pane.update(cx, |p, cx| p.insert_path(&path, cx));
                }
            }
            SidebarAction::DropFiles(paths, dir) => {
                self.start_files_upload(&resolved_file_host, paths, dir, cx);
            }
            SidebarAction::ContextServer(host, pos) => {
                self.show_server_menu(host, pos, cx);
            }
            SidebarAction::ContextSession(sess, pos) => {
                self.show_session_menu(sess, pos, cx);
            }
            SidebarAction::ContextTreeRow(row, pos) => {
                self.file_tree.selected = Some(row.path.clone());
                self.show_tree_row_menu(resolved_file_host, row, pos, cx);
            }
            SidebarAction::ContextTreeEmpty(pos) => {
                self.show_tree_empty_menu(resolved_file_host, pos, cx);
            }
            SidebarAction::HoverServer(host, entered) => {
                if self.server_hover.set(host, entered) {
                    cx.notify();
                }
            }
            SidebarAction::HoverSession(sid, entered) => {
                if self.session_hover.set(sid, entered) {
                    cx.notify();
                }
            }
            SidebarAction::HoverFile(path, entered) => {
                if self.file_hover.set(path, entered) {
                    cx.notify();
                }
            }
        }
    }

    fn prompt_delete_file(
        &mut self,
        server_host: &str,
        path: String,
        is_dir: bool,
        cx: &mut Context<Self>,
    ) {
        let name = path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(&path);
        let (title, detail, confirm_label) = if is_dir {
            (
                format!("Delete folder '{name}'?"),
                format!("Permanently delete folder {path} and its contents on {server_host}. This cannot be undone."),
                "Delete Folder",
            )
        } else {
            (
                format!("Delete file '{name}'?"),
                format!("Permanently delete {path} on {server_host}. This cannot be undone."),
                "Delete File",
            )
        };
        self.show_confirm_modal(
            ConfirmModal {
                title,
                detail,
                confirm_label,
                secondary_label: None,
                danger: true,
                action: ConfirmAction::DeleteFile {
                    server_host: server_host.to_string(),
                    path,
                    is_dir,
                },
            },
            None,
            cx,
        );
    }

    fn delete_file_confirmed(
        &mut self,
        server_host: &str,
        path: String,
        is_dir: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.clients.get(server_host).cloned() else {
            return;
        };
        let host = server_host.to_string();
        let name = path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(&path)
            .to_string();
        let parent_dir = path
            .rsplit_once('/')
            .map(|(p, _)| if p.is_empty() { "/" } else { p })
            .unwrap_or("~")
            .to_string();
        let (tx, rx) = tokio::sync::oneshot::channel();
        let del_path = path.clone();
        self.rt.spawn(async move {
            let _ = tx.send(
                client
                    .delete_file(&del_path, is_dir)
                    .await
                    .map_err(|e| e.to_string()),
            );
        });
        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.await {
                let _ = this.update(cx, |ws, cx| match res {
                    Ok(()) => {
                        ws.file_tree.prune_deleted_path(&path);
                        if parent_dir == ws.file_tree.root_path {
                            ws.load_tree_root(&host, &parent_dir, cx);
                        } else {
                            ws.load_tree_dir(&host, &parent_dir, cx);
                        }
                        let kind = if is_dir { "folder" } else { "file" };
                        ws.show_toast(format!("Deleted {kind} {name}"), false, cx);
                    }
                    Err(e) => {
                        ws.file_tree.error = Some(e.clone());
                        ws.show_toast(format!("Delete failed: {e}"), true, cx);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn open_new_session_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let default_dir = self.preferred_dir_for_server(&self.active_server);
        self.open_new_session_modal_in_dir(default_dir, window, cx);
    }

    fn open_new_session_modal_for_agent(
        &mut self,
        agent_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let default_dir = self.preferred_dir_for_server(&self.active_server);
        self.open_new_session_modal_in_dir(default_dir, window, cx);
        self.new_session_modal.selected_agent = agent_id;
        cx.notify();
    }

    fn open_new_session_modal_in_dir(
        &mut self,
        dir: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_active_server_offline() {
            let host = self.active_server.clone();
            self.show_toast(
                format!("{host} is offline — reconnect or switch server first"),
                true,
                cx,
            );
            return;
        }
        self.new_session_modal.open = true;
        self.new_session_modal.creating = false;
        self.new_session_modal.error = None;
        self.new_session_modal.selected_agent = self.default_selected_agent(&self.active_server);
        let host = self.active_server.clone();
        self.probe_agents_if_needed(&host, cx);
        self.new_session_modal
            .dir_input
            .update(cx, |i, cx| i.set_value(dir, cx));
        self.new_session_modal
            .name_input
            .update(cx, |i, cx| i.clear(cx));
        self.new_session_modal
            .name_input
            .read(cx)
            .focus_handle
            .focus(window);
        cx.notify();
    }

    fn show_tree_row_menu(
        &mut self,
        host: String,
        row: VisibleTreeRow,
        pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let ws = cx.entity().clone();
        let root_prefix = self.file_tree.root_path.trim_end_matches('/').to_string();
        let rel_path = row
            .path
            .strip_prefix(&format!("{root_prefix}/"))
            .unwrap_or(&row.path)
            .to_string();

        let items = if !row.is_dir {
            let h1 = host.clone();
            let p1 = row.path.clone();
            let w1 = ws.clone();
            let h2 = host.clone();
            let p2 = row.path.clone();
            let w2 = ws.clone();
            let h3 = host.clone();
            let p3 = row.path.clone();
            let w3 = ws.clone();
            let h4 = host.clone();
            let p4 = row.path.clone();
            let w4 = ws.clone();
            let p5 = row.path.clone();
            let w5 = ws.clone();
            let p6 = rel_path;
            let w6 = ws.clone();
            let p7 = row.path.clone();
            let w7 = ws.clone();
            let h8 = host.clone();
            let p8 = row.path.clone();
            let w8 = ws.clone();
            let h_pc = host.clone();
            let p_pc = row.path.clone();
            let w_pc = ws.clone();
            let h9 = host;
            let p9 = row.path;
            let w9 = ws;

            vec![
                ContextEntry::item(
                    icons::OPEN_EXTERNAL,
                    "Open in Separate Window",
                    None,
                    move |w, cx| {
                        w1.update(cx, |ws, cx| {
                            ws.open_editor_tab_with_target(
                                &h1,
                                p1.clone(),
                                FileOpenTarget::SeparateWindow,
                                Some(w),
                                cx,
                            )
                        });
                    },
                ),
                ContextEntry::item(
                    icons::SPLIT_HORIZONTAL,
                    "Open in Split File View",
                    None,
                    move |w, cx| {
                        w2.update(cx, |ws, cx| {
                            ws.open_editor_tab_with_target(
                                &h2,
                                p2.clone(),
                                FileOpenTarget::InlineSplit,
                                Some(w),
                                cx,
                            )
                        });
                    },
                ),
                ContextEntry::item(
                    icons::CLOUD_DOWNLOAD,
                    "Open on PC",
                    None,
                    move |_, cx| {
                        w_pc.update(cx, |ws, cx| ws.open_file_on_pc(&h_pc, p_pc.clone(), cx));
                    },
                ),
                ContextEntry::Divider,
                ContextEntry::item(icons::EDIT, "Rename...", None, move |w, cx| {
                    w3.update(cx, |ws, cx| {
                        ws.open_file_prompt(
                            h3.clone(),
                            FilePromptKind::Rename {
                                old_path: p3.clone(),
                            },
                            w,
                            cx,
                        );
                    });
                }),
                ContextEntry::item(icons::COPY, "Duplicate", None, move |_, cx| {
                    w4.update(cx, |ws, cx| ws.duplicate_file(&h4, p4.clone(), cx));
                }),
                ContextEntry::Divider,
                ContextEntry::item(icons::COPY, "Copy Path", None, move |_, cx| {
                    w5.update(cx, |ws, cx| ws.copy_to_clipboard("path", &p5, cx));
                }),
                ContextEntry::item(icons::COPY, "Copy Relative Path", None, move |_, cx| {
                    w6.update(cx, |ws, cx| ws.copy_to_clipboard("relative path", &p6, cx));
                }),
                ContextEntry::item(
                    icons::TERMINAL,
                    "Insert Path in Terminal",
                    None,
                    move |_, cx| {
                        w7.update(cx, |ws, cx| {
                            if let Some(pane) = ws.active_pane() {
                                pane.update(cx, |p, cx| p.insert_path(&p7, cx));
                            }
                        });
                    },
                ),
                ContextEntry::Divider,
                ContextEntry::item(icons::CLOUD_DOWNLOAD, "Download", None, move |_, cx| {
                    w8.update(cx, |ws, cx| ws.start_file_download(&h8, p8.clone(), cx));
                }),
                ContextEntry::danger(icons::TRASH, "Delete", None, move |_, cx| {
                    w9.update(cx, |ws, cx| {
                        ws.prompt_delete_file(&h9, p9.clone(), false, cx);
                    });
                }),
            ]
        } else {
            let exp_label = if row.is_expanded { "Collapse" } else { "Expand" };
            let exp_icon = if row.is_expanded {
                icons::CHEVRON_DOWN
            } else {
                icons::CHEVRON_RIGHT
            };
            let h1 = host.clone();
            let p1 = row.path.clone();
            let w1 = ws.clone();
            let h2 = host.clone();
            let p2 = row.path.clone();
            let w2 = ws.clone();
            let h3 = host.clone();
            let p3 = row.path.clone();
            let w3 = ws.clone();
            let h4 = host.clone();
            let p4 = row.path.clone();
            let w4 = ws.clone();
            let h5 = host.clone();
            let p5 = row.path.clone();
            let w5 = ws.clone();
            let h6 = host.clone();
            let p6 = row.path.clone();
            let w6 = ws.clone();
            let p7 = row.path.clone();
            let w7 = ws.clone();
            let p8 = row.path.clone();
            let w8 = ws.clone();
            let h9 = host;
            let p9 = row.path;
            let w9 = ws;

            vec![
                ContextEntry::item(exp_icon, exp_label, None, move |_, cx| {
                    w1.update(cx, |ws, cx| {
                        if ws.file_tree.toggle_dir(&p1) {
                            ws.load_tree_dir(&h1, &p1, cx);
                        } else {
                            cx.notify();
                        }
                    });
                }),
                ContextEntry::item(icons::FOLDER_OPENED, "Open as Root", None, move |_, cx| {
                    w2.update(cx, |ws, cx| ws.open_tree_root(&h2, &p2, cx));
                }),
                ContextEntry::Divider,
                ContextEntry::item(icons::NEW_FILE, "New File...", None, move |w, cx| {
                    w3.update(cx, |ws, cx| {
                        ws.open_file_prompt(
                            h3.clone(),
                            FilePromptKind::NewFile { dir: p3.clone() },
                            w,
                            cx,
                        );
                    });
                }),
                ContextEntry::item(icons::NEW_FOLDER, "New Folder...", None, move |w, cx| {
                    w4.update(cx, |ws, cx| {
                        ws.open_file_prompt(
                            h4.clone(),
                            FilePromptKind::NewFolder { dir: p4.clone() },
                            w,
                            cx,
                        );
                    });
                }),
                ContextEntry::item(icons::TERMINAL, "New Session Here", None, move |w, cx| {
                    w5.update(cx, |ws, cx| {
                        ws.active_server = h5.clone();
                        ws.open_new_session_modal_in_dir(p5.clone(), w, cx);
                    });
                }),
                ContextEntry::Divider,
                ContextEntry::item(icons::EDIT, "Rename...", None, move |w, cx| {
                    w6.update(cx, |ws, cx| {
                        ws.open_file_prompt(
                            h6.clone(),
                            FilePromptKind::Rename {
                                old_path: p6.clone(),
                            },
                            w,
                            cx,
                        );
                    });
                }),
                ContextEntry::item(icons::COPY, "Copy Path", None, move |_, cx| {
                    w7.update(cx, |ws, cx| ws.copy_to_clipboard("path", &p7, cx));
                }),
                ContextEntry::item(
                    icons::TERMINAL,
                    "Insert Path in Terminal",
                    None,
                    move |_, cx| {
                        w8.update(cx, |ws, cx| {
                            if let Some(pane) = ws.active_pane() {
                                pane.update(cx, |p, cx| p.insert_path(&p8, cx));
                            }
                        });
                    },
                ),
                ContextEntry::Divider,
                ContextEntry::danger(icons::TRASH, "Delete", None, move |_, cx| {
                    w9.update(cx, |ws, cx| {
                        ws.prompt_delete_file(&h9, p9.clone(), true, cx);
                    });
                }),
            ]
        };

        self.context_menu_window = Some(self.main_window);
        self.context_menu.show(pos, items);
        cx.notify();
    }

    fn show_tree_empty_menu(
        &mut self,
        host: String,
        pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let ws = cx.entity().clone();
        let root = if self.file_tree.root_path.is_empty() {
            "~".to_string()
        } else {
            self.file_tree.root_path.clone()
        };
        let hidden_label = if self.file_tree.show_hidden {
            "Hide Dotfiles"
        } else {
            "Show Hidden Files"
        };
        let h1 = host.clone();
        let d1 = root.clone();
        let w1 = ws.clone();
        let h2 = host;
        let d2 = root;
        let w2 = ws.clone();
        let w3 = ws.clone();
        let w4 = ws.clone();
        let w5 = ws.clone();
        let w6 = ws;

        let items = vec![
            ContextEntry::item(icons::NEW_FILE, "New File...", None, move |w, cx| {
                w1.update(cx, |ws, cx| {
                    ws.open_file_prompt(
                        h1.clone(),
                        FilePromptKind::NewFile { dir: d1.clone() },
                        w,
                        cx,
                    );
                });
            }),
            ContextEntry::item(icons::NEW_FOLDER, "New Folder...", None, move |w, cx| {
                w2.update(cx, |ws, cx| {
                    ws.open_file_prompt(
                        h2.clone(),
                        FilePromptKind::NewFolder { dir: d2.clone() },
                        w,
                        cx,
                    );
                });
            }),
            ContextEntry::item(icons::EDIT, "Go to Path...", None, move |w, cx| {
                w3.update(cx, |ws, cx| {
                    ws.handle_sidebar_action(SidebarAction::StartPathEdit, w, cx);
                });
            }),
            ContextEntry::Divider,
            ContextEntry::item(icons::REFRESH, "Refresh Explorer", None, move |_, cx| {
                w4.update(cx, |ws, cx| ws.refresh_file_tree(cx));
            }),
            ContextEntry::item(icons::EYE, hidden_label, None, move |w, cx| {
                w5.update(cx, |ws, cx| {
                    ws.handle_sidebar_action(SidebarAction::ToggleTreeHidden, w, cx);
                });
            }),
            ContextEntry::item(icons::COLLAPSE_ALL, "Collapse All", None, move |_, cx| {
                w6.update(cx, |ws, cx| {
                    ws.file_tree.collapse_all();
                    cx.notify();
                });
            }),
        ];
        self.context_menu_window = Some(self.main_window);
        self.context_menu.show(pos, items);
        cx.notify();
    }

    fn prompt_remove_server(&mut self, host: String, cx: &mut Context<Self>) {
        self.show_confirm_modal(
            ConfirmModal {
                title: format!("Remove server '{host}'?"),
                detail: format!("Removes '{host}' from your local config.yaml and closes its open tabs. Running sessions on the remote host are not terminated."),
                confirm_label: "Remove Server",
                secondary_label: None,
                danger: true,
                action: ConfirmAction::RemoveServer { host },
            },
            None,
            cx,
        );
    }

    fn remove_server(&mut self, host: String, cx: &mut Context<Self>) {
        match config::remove_server(&self.config_path, &host) {
            Ok(cfg) => self.config = cfg,
            Err(e) => {
                self.show_toast(format!("Failed to remove {host}: {e}"), true, cx);
                return;
            }
        }

        if let Some(stop_tx) = self.event_stops.remove(&host) {
            let _ = stop_tx.send(());
        }
        self.clients.remove(&host);
        self.online_map.remove(&host);
        self.catalog_by_server.remove(&host);
        self.sessions_by_server.remove(&host);
        self.grants_by_server.remove(&host);
        self.stats_by_server.remove(&host);
        self.auto_opened_servers.remove(&host);
        self.probed_agents.remove(&host);
        self.probing_servers.remove(&host);

        if self
            .dir_watch_key
            .as_ref()
            .is_some_and(|(h, _)| h == &host)
        {
            if let Some(tx) = self.dir_watch_stop.take() {
                let _ = tx.send(());
            }
            self.dir_watch_key = None;
        }

        for g_idx in 0..2 {
            while let Some(idx) = self.groups[g_idx]
                .tabs
                .iter()
                .position(|t| t.server_host == host)
            {
                self.groups[g_idx].tabs.remove(idx);
                let new_len = self.groups[g_idx].tabs.len();
                adjust_active_on_close(&mut self.groups[g_idx].active_idx, idx, new_len);
            }
            self.groups[g_idx].cleanup_orphan_splits();
        }
        self.clear_pending_split_if_invalid();
        for g_idx in 0..2 {
            if self.groups[g_idx].is_empty() && !self.groups[1 - g_idx].is_empty() {
                self.split_open = false;
                self.active_group = 1 - g_idx;
                break;
            }
        }
        if self.groups[0].is_empty() && self.groups[1].is_empty() {
            self.split_open = false;
        }

        if self.active_server == host {
            self.active_server = self
                .config
                .node_servers()
                .first()
                .map(|s| s.host.clone())
                .or_else(|| self.config.servers.first().map(|s| s.host.clone()))
                .unwrap_or_default();
            if self.settings.show_files_in_explorer {
                let next_host = self.active_server.clone();
                self.file_tree.reset_for_server(&next_host);
                if !next_host.is_empty() {
                    let dir = self
                        .config
                        .server_by_host(&next_host)
                        .map(|s| s.default_dir())
                        .unwrap_or_else(|| "~".into());
                    self.load_tree_root(&next_host, &dir, cx);
                }
            }
        }
        if self.access_server == host {
            self.access_server = self.active_server.clone();
        }
        self.sync_explorer_to_active_session(cx);
        self.sync_dir_activity_watch(cx);
        self.show_toast(format!("Removed server {host}"), false, cx);
        cx.notify();
    }

    fn show_server_menu(&mut self, host: String, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let ws = cx.entity().clone();
        let h1 = host.clone();
        let w1 = ws.clone();
        let h2 = host.clone();
        let w2 = ws.clone();
        let h3 = host.clone();
        let w3 = ws.clone();
        let h4 = host.clone();
        let w4 = ws.clone();
        let cur_accent_hex = self
            .settings
            .server_accents
            .get(&host)
            .and_then(|v| theme::parse_accent_color(v));
        let mut swatches: Vec<SwatchOption> = Vec::with_capacity(theme::SERVER_ACCENT_PRESETS.len() + 1);
        {
            let w_auto = ws.clone();
            let h_auto = host.clone();
            swatches.push(SwatchOption {
                label: "Auto (match active agent)".to_string(),
                color: None,
                active: cur_accent_hex.is_none(),
                on_select: std::rc::Rc::new(move |_, cx| {
                    w_auto.update(cx, |ws, cx| ws.set_server_accent(h_auto.clone(), None, cx));
                }),
            });
        }
        for preset in theme::SERVER_ACCENT_PRESETS {
            let w_p = ws.clone();
            let h_p = host.clone();
            let k_p = preset.key.to_string();
            swatches.push(SwatchOption {
                label: preset.label.to_string(),
                color: Some(preset.hex),
                active: cur_accent_hex == Some(preset.hex),
                on_select: std::rc::Rc::new(move |_, cx| {
                    w_p.update(cx, |ws, cx| {
                        ws.set_server_accent(h_p.clone(), Some(k_p.clone()), cx)
                    });
                }),
            });
        }

        let h5 = host;
        let w5 = ws;

        let items = vec![
            ContextEntry::item(icons::SERVER, "Switch Server", None, move |w, cx| {
                w1.update(cx, |ws, cx| {
                    ws.handle_sidebar_action(SidebarAction::SelectServer(h1.clone()), w, cx);
                });
            }),
            ContextEntry::item(icons::ADD, "New Session Here", Some("Ctrl+Shift+N"), move |w, cx| {
                w2.update(cx, |ws, cx| {
                    ws.active_server = h2.clone();
                    ws.open_new_session_modal(w, cx);
                });
            }),
            ContextEntry::item(icons::SHIELD, "Access & Invites", None, move |w, cx| {
                w3.update(cx, |ws, cx| {
                    ws.access_server = h3.clone();
                    ws.refresh_grants(h3.clone(), cx);
                    ws.set_view_mode(ViewMode::Access, Some(w), cx);
                });
            }),
            ContextEntry::item(icons::REFRESH, "Refresh Explorer", None, move |_, cx| {
                w4.update(cx, |ws, cx| {
                    let dir = ws
                        .config
                        .server_by_host(&h4)
                        .map(|s| s.default_dir())
                        .unwrap_or_else(|| "~".into());
                    ws.load_tree_root(&h4, &dir, cx);
                });
            }),
            ContextEntry::Divider,
            ContextEntry::SwatchRow {
                label: "Server Accent Color".to_string(),
                swatches,
            },
            ContextEntry::Divider,
            ContextEntry::danger(icons::TRASH, "Remove Server", None, move |_, cx| {
                w5.update(cx, |ws, cx| {
                    ws.prompt_remove_server(h5.clone(), cx);
                });
            }),
        ];
        self.context_menu_window = Some(self.main_window);
        self.context_menu.show(pos, items);
        cx.notify();
    }

    fn show_session_menu(&mut self, sess: SessionInfo, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let ws = cx.entity().clone();
        let host = self.active_server.clone();
        let h1 = host.clone();
        let s1 = sess.id.clone();
        let w1 = ws.clone();
        let h2 = host.clone();
        let s2 = sess.clone();
        let w2 = ws.clone();
        let h3 = host.clone();
        let s3 = sess.id.clone();
        let n3 = sess.name.clone();
        let w3 = ws.clone();
        let d4 = sess.dir.clone();
        let w4 = ws.clone();
        let s5 = sess.id.clone();
        let w5 = ws.clone();
        let h6 = host;
        let s6 = sess.id;
        let w6 = ws;

        let items = vec![
            ContextEntry::item(icons::TERMINAL, "Open / Focus", None, move |w, cx| {
                w1.update(cx, |ws, cx| ws.open_session_by_id(&h1, &s1, w, cx));
            }),
            ContextEntry::item(icons::SPLIT_HORIZONTAL, "Open in Split View", None, move |w, cx| {
                w2.update(cx, |ws, cx| {
                    let slot = ws.visible_single_slot();
                    ws.open_session_in_chrome_split(
                        &h2,
                        s2.clone(),
                        slot,
                        SplitSide::Second,
                        SplitOrientation::Horizontal,
                        Some(w),
                        cx,
                    );
                });
            }),
            ContextEntry::item(icons::EDIT, "Rename...", Some("Alt+R"), move |w, cx| {
                w3.update(cx, |ws, cx| {
                    ws.open_rename_modal(h3.clone(), s3.clone(), n3.clone(), w, cx);
                });
            }),
            ContextEntry::item(
                icons::ADD,
                "New Session in Same Folder",
                None,
                move |w, cx| {
                    w4.update(cx, |ws, cx| {
                        ws.open_new_session_modal_in_dir(d4.clone(), w, cx);
                    });
                },
            ),
            ContextEntry::item(icons::COPY, "Copy Session ID", None, move |_, cx| {
                w5.update(cx, |ws, cx| ws.copy_to_clipboard("session ID", &s5, cx));
            }),
            ContextEntry::Divider,
            ContextEntry::danger(icons::TRASH, "Terminate Session", None, move |_, cx| {
                w6.update(cx, |ws, cx| {
                    ws.close_remote_session(h6.clone(), s6.clone(), cx);
                });
            }),
        ];
        self.context_menu_window = Some(self.main_window);
        self.context_menu.show(pos, items);
        cx.notify();
    }

    fn show_tab_menu(
        &mut self,
        slot: usize,
        idx: usize,
        pos: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.groups.get(slot).and_then(|g| g.tabs.get(idx)) else {
            return;
        };
        let ws = cx.entity().clone();
        let other = 1 - slot;
        let host = tab.server_host.clone();
        let popped = self.code_window.is_some() && slot == self.group_slot(GroupRole::Code);

        let tab_id = tab.id;
        let mut items = Vec::new();
        if !popped {
            if let Some(sid) = tab.split_id {
                let layout = self.groups[slot].splits.get(&sid);
                let pane_count = layout.map(|l| l.leaf_count()).unwrap_or(2);
                let is_horiz = layout
                    .map(|l| l.root.root_orientation() == SplitOrientation::Horizontal)
                    .unwrap_or(true);
                let parent_branch = layout.and_then(|l| l.root.parent_branch_id(tab_id));
                if pane_count < MAX_SPLIT_PANES {
                    let w_sr = ws.clone();
                    items.push(ContextEntry::item(
                        icons::SPLIT_HORIZONTAL,
                        "Split Right…",
                        None,
                        move |_, cx| {
                            w_sr.update(cx, |ws, cx| {
                                ws.start_pending_split_on_tab(
                                    slot,
                                    tab_id,
                                    SplitSide::Second,
                                    SplitOrientation::Horizontal,
                                    false,
                                    cx,
                                );
                            });
                        },
                    ));
                    let w_sd = ws.clone();
                    items.push(ContextEntry::item(
                        icons::SPLIT_VERTICAL,
                        "Split Down…",
                        None,
                        move |_, cx| {
                            w_sd.update(cx, |ws, cx| {
                                ws.start_pending_split_on_tab(
                                    slot,
                                    tab_id,
                                    SplitSide::Second,
                                    SplitOrientation::Vertical,
                                    false,
                                    cx,
                                );
                            });
                        },
                    ));
                    let w_q = ws.clone();
                    items.push(ContextEntry::item(
                        icons::SPLIT_GRID,
                        "Arrange 2×2 Grid",
                        None,
                        move |_, cx| {
                            w_q.update(cx, |ws, cx| ws.arrange_quad_split(slot, cx));
                        },
                    ));
                }
                let w_sw = ws.clone();
                items.push(ContextEntry::item(
                    icons::SPLIT_HORIZONTAL,
                    "Replace This Pane…",
                    None,
                    move |_, cx| {
                        w_sw.update(cx, |ws, cx| {
                            ws.start_pending_split_on_tab(
                                slot,
                                tab_id,
                                SplitSide::Second,
                                SplitOrientation::Horizontal,
                                true,
                                cx,
                            );
                        });
                    },
                ));
                let w_rev = ws.clone();
                items.push(ContextEntry::item(
                    icons::REFRESH,
                    if pane_count <= 2 {
                        if is_horiz {
                            "Reverse Split Views (Left ↔ Right)"
                        } else {
                            "Reverse Split Views (Top ↔ Bottom)"
                        }
                    } else {
                        "Rotate Split Panes"
                    },
                    None,
                    move |_, cx| {
                        w_rev.update(cx, |ws, cx| ws.rotate_or_reverse_chrome_split(slot, sid, cx));
                    },
                ));
                let w_ori = ws.clone();
                items.push(ContextEntry::item(
                    if is_horiz {
                        icons::SPLIT_VERTICAL
                    } else {
                        icons::SPLIT_HORIZONTAL
                    },
                    "Flip Split Orientation",
                    None,
                    move |_, cx| {
                        w_ori.update(cx, |ws, cx| {
                            ws.toggle_chrome_split_orientation_branch(slot, sid, parent_branch, cx)
                        });
                    },
                ));
                let w_eq = ws.clone();
                items.push(ContextEntry::item(
                    icons::CHEVRONS_UP_DOWN,
                    "Equalize Pane Sizes",
                    None,
                    move |_, cx| {
                        w_eq.update(cx, |ws, cx| ws.equalize_chrome_split(slot, sid, cx));
                    },
                ));
                if pane_count > 2 {
                    let w_un = ws.clone();
                    items.push(ContextEntry::item(
                        icons::OPEN_EXTERNAL,
                        "Pop Out Pane (Unsplit)",
                        None,
                        move |_, cx| {
                            w_un.update(cx, |ws, cx| {
                                if let Some(cur) = ws.groups[slot].index_of_tab_id(tab_id) {
                                    ws.detach_tab_from_split(slot, cur, cx);
                                }
                            });
                        },
                    ));
                }
                let w_sep = ws.clone();
                items.push(ContextEntry::item(
                    icons::SCREEN_FULL,
                    "Separate Split View",
                    Some("Ctrl+\\"),
                    move |_, cx| {
                        w_sep.update(cx, |ws, cx| ws.separate_chrome_split(slot, sid, cx));
                    },
                ));
                items.push(ContextEntry::Divider);
            } else {
                let cur_active = self.groups[slot].active_idx;
                if cur_active.is_some_and(|a| a != idx) {
                    let w_sp = ws.clone();
                    items.push(ContextEntry::item(
                        icons::SPLIT_HORIZONTAL,
                        "Split with Current Tab",
                        None,
                        move |w, cx| {
                            w_sp.update(cx, |ws, cx| {
                                ws.split_tab_with_active(
                                    slot,
                                    idx,
                                    slot,
                                    SplitSide::Second,
                                    SplitOrientation::Horizontal,
                                    Some(w),
                                    cx,
                                );
                            });
                        },
                    ));
                } else {
                    let w_sr = ws.clone();
                    items.push(ContextEntry::item(
                        icons::SPLIT_HORIZONTAL,
                        "Split Right…",
                        Some("Ctrl+\\"),
                        move |_, cx| {
                            w_sr.update(cx, |ws, cx| {
                                ws.start_pending_split_on_tab(
                                    slot,
                                    tab_id,
                                    SplitSide::Second,
                                    SplitOrientation::Horizontal,
                                    false,
                                    cx,
                                );
                            });
                        },
                    ));
                    let w_sd = ws.clone();
                    items.push(ContextEntry::item(
                        icons::SPLIT_VERTICAL,
                        "Split Down…",
                        None,
                        move |_, cx| {
                            w_sd.update(cx, |ws, cx| {
                                ws.start_pending_split_on_tab(
                                    slot,
                                    tab_id,
                                    SplitSide::Second,
                                    SplitOrientation::Vertical,
                                    false,
                                    cx,
                                );
                            });
                        },
                    ));
                    let w_q = ws.clone();
                    items.push(ContextEntry::item(
                        icons::SPLIT_GRID,
                        "Arrange 2×2 Grid",
                        None,
                        move |_, cx| {
                            w_q.update(cx, |ws, cx| ws.arrange_quad_split(slot, cx));
                        },
                    ));
                }
            }
            if self.code_window.is_none() && self.split_open {
                let w_mv = ws.clone();
                items.push(ContextEntry::item(
                    icons::SPLIT_HORIZONTAL,
                    "Move to Other Group",
                    None,
                    move |w, cx| {
                        w_mv.update(cx, |ws, cx| {
                            ws.split_open = true;
                            ws.move_tab(slot, idx, other, None, w, cx);
                        });
                    },
                ));
            }
        }
        {
            let w_cfg = ws.clone();
            items.push(ContextEntry::item(
                icons::SETTINGS_GEAR,
                "Pane Settings…",
                None,
                move |w, cx| {
                    w_cfg.update(cx, |ws, cx| {
                        ws.open_pane_settings_popover(slot, tab_id, pos, w, cx);
                    });
                },
            ));
            items.push(ContextEntry::Divider);
        }

        match &tab.kind {
            TabKind::Terminal { session_id, pane, .. } => {
                let sid = session_id.clone();
                let cur_name = pane.read(cx).session.name.clone();
                let h_ren = host.clone();
                let w_ren = ws.clone();
                let w_new = ws.clone();
                items.push(ContextEntry::item(
                    icons::EDIT,
                    "Rename Session...",
                    Some("Alt+R"),
                    move |w, cx| {
                        w_ren.update(cx, |ws, cx| {
                            ws.open_rename_modal(h_ren.clone(), sid.clone(), cur_name.clone(), w, cx);
                        });
                    },
                ));
                items.push(ContextEntry::item(
                    icons::ADD,
                    "New Session",
                    Some("Ctrl+Shift+N"),
                    move |w, cx| {
                        w_new.update(cx, |ws, cx| ws.open_new_session_modal(w, cx));
                    },
                ));
            }
            TabKind::Editor { path, .. } => {
                let p_win = path.clone();
                let h_win = host.clone();
                let w_win = ws.clone();
                let p_pc = path.clone();
                let h_pc = host.clone();
                let w_pc = ws.clone();
                let p_copy = path.clone();
                let w_copy = ws.clone();
                let p_rev = path.clone();
                let h_rev = host;
                let w_rev = ws.clone();
                if popped {
                    items.push(ContextEntry::item(
                        icons::SPLIT_HORIZONTAL,
                        "Dock File View to Main Window",
                        Some("Ctrl+Shift+O"),
                        move |_, cx| {
                            w_win.update(cx, |ws, cx| ws.dock_code_window(cx));
                        },
                    ));
                } else {
                    items.push(ContextEntry::item(
                        icons::OPEN_EXTERNAL,
                        "Open in Separate Window",
                        Some("Ctrl+Shift+O"),
                        move |w, cx| {
                            w_win.update(cx, |ws, cx| {
                                ws.open_editor_tab_with_target(
                                    &h_win,
                                    p_win.clone(),
                                    FileOpenTarget::SeparateWindow,
                                    Some(w),
                                    cx,
                                );
                            });
                        },
                    ));
                }
                items.push(ContextEntry::item(
                    icons::CLOUD_DOWNLOAD,
                    "Open on PC",
                    None,
                    move |_, cx| {
                        w_pc.update(cx, |ws, cx| ws.open_file_on_pc(&h_pc, p_pc.clone(), cx));
                    },
                ));
                items.push(ContextEntry::item(
                    icons::COPY,
                    "Copy Path",
                    None,
                    move |_, cx| {
                        w_copy.update(cx, |ws, cx| ws.copy_to_clipboard("path", &p_copy, cx));
                    },
                ));
                items.push(ContextEntry::item(
                    icons::FOLDER_OPENED,
                    "Reveal in Explorer",
                    None,
                    move |_, cx| {
                        w_rev.update(cx, |ws, cx| ws.reveal_in_explorer(&h_rev, &p_rev, cx));
                    },
                ));
            }
        }

        items.push(ContextEntry::Divider);
        {
            let w1 = ws.clone();
            let w2 = ws.clone();
            let w3 = ws;
            items.push(ContextEntry::item(
                icons::CLOSE,
                "Close",
                Some(if popped { "Ctrl+W" } else { "Ctrl+Shift+W" }),
                move |w, cx| {
                    w1.update(cx, |ws, cx| ws.close_tab(slot, idx, Some(w), cx));
                },
            ));
            items.push(ContextEntry::item(
                icons::CLOSE,
                "Close Others",
                None,
                move |w, cx| {
                    w2.update(cx, |ws, cx| ws.close_other_tabs(slot, idx, Some(w), cx));
                },
            ));
            items.push(ContextEntry::item(
                icons::CLOSE,
                "Close All",
                None,
                move |w, cx| {
                    w3.update(cx, |ws, cx| ws.close_all_tabs(slot, Some(w), cx));
                },
            ));
        }

        self.context_menu_window = Some(window.window_handle());
        self.context_menu.show(pos, items);
        cx.notify();
    }

    fn show_terminal_menu(
        &mut self,
        pane: Entity<TerminalPane>,
        pos: Point<Pixels>,
        link_hit: Option<TerminalLinkKind>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ws = cx.entity().clone();
        let found_tab = self.find_tab_by_terminal_pane(&pane);
        let (host, dir, has_sel) = {
            let p = pane.read(cx);
            (p.server_host.clone(), p.session.dir.clone(), p.has_selection())
        };
        let p_copy = pane.clone();
        let p1 = pane.clone();
        let p2 = pane.clone();
        let p3 = pane.clone();
        let p4 = pane;
        let w6 = ws.clone();
        let d6 = dir.clone();
        let h6 = host.clone();
        let w7 = ws.clone();
        let d7 = dir.clone();
        let h7 = host.clone();

        let mut items = Vec::new();
        if let Some(lk) = link_hit {
            match lk {
                TerminalLinkKind::Url(uri) => {
                    let u_srv = uri.clone();
                    let w_srv = ws.clone();
                    let u_open = uri.clone();
                    let u_copy = uri;
                    let w_copy = ws.clone();
                    items.push(ContextEntry::item(
                        icons::GLOBE,
                        "Open in Remote Browser",
                        Some("Ctrl+Shift+U"),
                        move |_, cx| {
                            w_srv.update(cx, |ws, cx| {
                                ws.open_browser_window(Some(u_srv.clone()), cx);
                            });
                        },
                    ));
                    items.push(ContextEntry::item(
                        icons::FILE_CODE,
                        "Open Link in Local Browser",
                        None,
                        move |_, cx| {
                            cx.open_url(&u_open);
                        },
                    ));
                    items.push(ContextEntry::item(
                        icons::COPY,
                        "Copy Link",
                        None,
                        move |_, cx| {
                            w_copy.update(cx, |ws, cx| ws.copy_to_clipboard("link", &u_copy, cx));
                        },
                    ));
                    items.push(ContextEntry::Divider);
                }
                TerminalLinkKind::File { path, line } => {
                    let h_win = host.clone();
                    let d_win = dir.clone();
                    let p_win = path.clone();
                    let w_win = ws.clone();
                    let h_pc = host.clone();
                    let d_pc = dir.clone();
                    let p_pc = path.clone();
                    let w_pc = ws.clone();
                    let h_cv = host.clone();
                    let d_cv = dir;
                    let p_cv = path.clone();
                    let w_cv = ws.clone();
                    let p_cp = path;
                    let w_cp = ws.clone();
                    items.push(ContextEntry::item(
                        icons::OPEN_EXTERNAL,
                        "Open in Separate Window",
                        None,
                        move |w, cx| {
                            w_win.update(cx, |ws, cx| {
                                ws.handle_terminal_link_with_target(
                                    &h_win,
                                    &d_win,
                                    TerminalLinkKind::File {
                                        path: p_win.clone(),
                                        line,
                                    },
                                    false,
                                    FileOpenTarget::SeparateWindow,
                                    w,
                                    cx,
                                );
                            });
                        },
                    ));
                    items.push(ContextEntry::item(
                        icons::SPLIT_HORIZONTAL,
                        "Open in Split File View",
                        None,
                        move |w, cx| {
                            w_cv.update(cx, |ws, cx| {
                                ws.handle_terminal_link_with_target(
                                    &h_cv,
                                    &d_cv,
                                    TerminalLinkKind::File {
                                        path: p_cv.clone(),
                                        line,
                                    },
                                    false,
                                    FileOpenTarget::InlineSplit,
                                    w,
                                    cx,
                                );
                            });
                        },
                    ));
                    items.push(ContextEntry::item(
                        icons::CLOUD_DOWNLOAD,
                        "Open on PC",
                        Some("Shift+Click"),
                        move |w, cx| {
                            w_pc.update(cx, |ws, cx| {
                                ws.handle_terminal_link(
                                    &h_pc,
                                    &d_pc,
                                    TerminalLinkKind::File {
                                        path: p_pc.clone(),
                                        line,
                                    },
                                    true,
                                    w,
                                    cx,
                                );
                            });
                        },
                    ));
                    items.push(ContextEntry::item(
                        icons::COPY,
                        "Copy File Path",
                        None,
                        move |_, cx| {
                            w_cp.update(cx, |ws, cx| ws.copy_to_clipboard("path", &p_cp, cx));
                        },
                    ));
                    items.push(ContextEntry::Divider);
                }
            }
        }

        items.extend(vec![
            ContextEntry::item(
                icons::COPY,
                if has_sel { "Copy" } else { "Copy Selection / View" },
                Some(if cfg!(target_os = "macos") { "Cmd+C" } else { "Ctrl+Shift+C" }),
                move |_, cx| {
                    p_copy.update(cx, |p, cx| {
                        if !p.copy_selection(cx) {
                            p.copy_screen(cx);
                        }
                    });
                },
            ),
            ContextEntry::item(icons::CLIPPY, "Paste", Some("Ctrl+V"), move |_, cx| {
                p1.update(cx, |p, cx| p.paste_from_clipboard(cx));
            }),
            ContextEntry::item(
                icons::COPY,
                "Copy Screen",
                Some("Ctrl+Shift+C"),
                move |_, cx| {
                    p2.update(cx, |p, cx| p.copy_screen(cx));
                },
            ),
            ContextEntry::Divider,
            ContextEntry::item(
                icons::TERMINAL,
                "Send Ctrl+C",
                Some(if cfg!(target_os = "macos") { "⌃C" } else { "Ctrl+C" }),
                move |_, cx| {
                    p3.update(cx, |p, cx| p.send_ctrl_c(cx));
                },
            ),
            ContextEntry::item(
                icons::REFRESH,
                "Redraw Terminal",
                Some(if cfg!(target_os = "macos") { "⌃L" } else { "Ctrl+L" }),
                move |_, cx| {
                    p4.update(cx, |p, cx| p.clear_redraw(cx));
                },
            ),
            ContextEntry::Divider,
        ]);

        if let Some((slot, idx)) = found_tab {
            let tab = &self.groups[slot].tabs[idx];
            let tab_id = tab.id;
            let split_id = tab.split_id;
            let pane_count = split_id
                .and_then(|sid| self.groups[slot].splits.get(&sid))
                .map(|l| l.leaf_count())
                .unwrap_or(1);
            let parent_branch = split_id
                .and_then(|sid| self.groups[slot].splits.get(&sid))
                .and_then(|l| l.root.parent_branch_id(tab_id));
            let eff_pt = self.pane_effective_font_size(tab);
            let has_custom_font = self
                .settings
                .pane_settings
                .get(&tab.pane_settings_key())
                .and_then(|o| o.font_size)
                .is_some();

            if pane_count < MAX_SPLIT_PANES {
                let w_sr = ws.clone();
                items.push(ContextEntry::item(
                    icons::SPLIT_HORIZONTAL,
                    "Split Right…",
                    None,
                    move |_, cx| {
                        w_sr.update(cx, |ws, cx| {
                            ws.start_pending_split_on_tab(
                                slot,
                                tab_id,
                                SplitSide::Second,
                                SplitOrientation::Horizontal,
                                false,
                                cx,
                            );
                        });
                    },
                ));
                let w_sd = ws.clone();
                items.push(ContextEntry::item(
                    icons::SPLIT_VERTICAL,
                    "Split Down…",
                    None,
                    move |_, cx| {
                        w_sd.update(cx, |ws, cx| {
                            ws.start_pending_split_on_tab(
                                slot,
                                tab_id,
                                SplitSide::Second,
                                SplitOrientation::Vertical,
                                false,
                                cx,
                            );
                        });
                    },
                ));
                let w_q = ws.clone();
                items.push(ContextEntry::item(
                    icons::SPLIT_GRID,
                    "Arrange 2×2 Grid",
                    None,
                    move |_, cx| {
                        w_q.update(cx, |ws, cx| ws.arrange_quad_split(slot, cx));
                    },
                ));
            }
            if let Some(sid) = split_id {
                let w_rep = ws.clone();
                items.push(ContextEntry::item(
                    icons::REFRESH,
                    "Replace Pane (Session / File)…",
                    None,
                    move |_, cx| {
                        w_rep.update(cx, |ws, cx| {
                            ws.start_pending_split_on_tab(
                                slot,
                                tab_id,
                                SplitSide::Second,
                                SplitOrientation::Horizontal,
                                true,
                                cx,
                            );
                        });
                    },
                ));
                let w_fl = ws.clone();
                items.push(ContextEntry::item(
                    icons::SPLIT_VERTICAL,
                    "Flip Split Orientation",
                    None,
                    move |_, cx| {
                        w_fl.update(cx, |ws, cx| {
                            ws.toggle_chrome_split_orientation_branch(slot, sid, parent_branch, cx);
                        });
                    },
                ));
                let w_eq = ws.clone();
                items.push(ContextEntry::item(
                    icons::CHEVRONS_UP_DOWN,
                    "Equalize Pane Sizes",
                    None,
                    move |_, cx| {
                        w_eq.update(cx, |ws, cx| ws.equalize_chrome_split(slot, sid, cx));
                    },
                ));
                if pane_count > 2 {
                    let w_un = ws.clone();
                    items.push(ContextEntry::item(
                        icons::OPEN_EXTERNAL,
                        "Pop Out Pane (Unsplit)",
                        None,
                        move |_, cx| {
                            w_un.update(cx, |ws, cx| {
                                if let Some(cur) = ws.groups[slot].index_of_tab_id(tab_id) {
                                    ws.detach_tab_from_split(slot, cur, cx);
                                }
                            });
                        },
                    ));
                }
                let w_sep = ws.clone();
                items.push(ContextEntry::item(
                    icons::SCREEN_FULL,
                    "Separate All Panes",
                    Some("Ctrl+\\"),
                    move |_, cx| {
                        w_sep.update(cx, |ws, cx| ws.separate_chrome_split(slot, sid, cx));
                    },
                ));
                let w_cls = ws.clone();
                items.push(ContextEntry::danger(
                    icons::CLOSE,
                    "Close Pane",
                    None,
                    move |w, cx| {
                        w_cls.update(cx, |ws, cx| ws.close_tab_by_id(slot, tab_id, Some(w), cx));
                    },
                ));
            }
            items.push(ContextEntry::Divider);
            let w_dec = ws.clone();
            items.push(ContextEntry::item(
                icons::CHEVRON_DOWN,
                format!("Smaller Text (−1 pt · {eff_pt:.1}pt)"),
                Some("Ctrl+-"),
                move |_, cx| {
                    w_dec.update(cx, |ws, cx| {
                        ws.adjust_pane_font_size(slot, tab_id, Some(-1.0), cx);
                    });
                },
            ));
            let w_inc = ws.clone();
            items.push(ContextEntry::item(
                icons::ARROW_UP,
                "Larger Text (+1 pt)",
                Some("Ctrl++"),
                move |_, cx| {
                    w_inc.update(cx, |ws, cx| {
                        ws.adjust_pane_font_size(slot, tab_id, Some(1.0), cx);
                    });
                },
            ));
            if has_custom_font {
                let w_rst = ws.clone();
                items.push(ContextEntry::item(
                    icons::REFRESH,
                    "Reset Text Size",
                    Some("Ctrl+0"),
                    move |_, cx| {
                        w_rst.update(cx, |ws, cx| {
                            ws.adjust_pane_font_size(slot, tab_id, None, cx);
                        });
                    },
                ));
            }
            let w_cfg = ws.clone();
            items.push(ContextEntry::item(
                icons::SETTINGS_GEAR,
                "Pane Settings…",
                None,
                move |w, cx| {
                    w_cfg.update(cx, |ws, cx| {
                        ws.open_pane_settings_popover(slot, tab_id, pos, w, cx);
                    });
                },
            ));
            items.push(ContextEntry::Divider);
        }

        items.extend(vec![
            ContextEntry::item(icons::ADD, "New Session Here", None, move |w, cx| {
                w6.update(cx, |ws, cx| {
                    ws.active_server = h6.clone();
                    ws.open_new_session_modal_in_dir(d6.clone(), w, cx);
                });
            }),
            ContextEntry::item(
                icons::FOLDER_OPENED,
                "Open Folder in Explorer",
                None,
                move |_, cx| {
                    w7.update(cx, |ws, cx| {
                        ws.sidebar_open = true;
                        ws.files_expanded = true;
                        ws.settings.show_files_in_explorer = true;
                        ws.open_tree_root(&h7, &d7, cx);
                    });
                },
            ),
        ]);
        self.pane_settings_popover = None;
        self.context_menu_window = Some(self.main_window);
        self.context_menu.show(pos, items);
        cx.notify();
    }

    fn show_editor_menu(
        &mut self,
        pane: Entity<EditorPane>,
        pos: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ws = cx.entity().clone();
        let found_tab = self.find_tab_by_editor_pane(&pane);
        let (host, path) = {
            let e = pane.read(cx);
            (e.server_host.clone(), e.path.clone())
        };
        let e_copy = pane.clone();
        let e1 = pane.clone();
        let e2 = pane.clone();
        let e3 = pane.clone();
        let e4 = pane;
        let p_cp = path.clone();
        let p_pc = path;
        let w_cp = ws.clone();
        let w_pc = ws.clone();
        let w6 = ws.clone();
        let popped = self.code_window.is_some()
            && window.window_handle() != self.main_window;

        let mut items = vec![
            ContextEntry::item(icons::CHECK, "Save", Some("Ctrl+S"), move |_, cx| {
                e1.update(cx, |e, cx| e.save(false, cx));
            }),
            ContextEntry::item(icons::SEARCH, "Find", Some("Ctrl+F"), move |_, cx| {
                e2.update(cx, |e, cx| e.open_search(cx));
            }),
            ContextEntry::Divider,
            ContextEntry::item(icons::COPY, "Copy", Some("Ctrl+C"), move |_, cx| {
                e_copy.update(cx, |e, cx| e.copy_selection_or_line(cx));
            }),
            ContextEntry::item(icons::COPY, "Copy All", None, move |_, cx| {
                e3.update(cx, |e, cx| e.copy_all(cx));
            }),
            ContextEntry::item(icons::COPY, "Copy Path", None, move |_, cx| {
                w_cp.update(cx, |ws, cx| ws.copy_to_clipboard("path", &p_cp, cx));
            }),
            ContextEntry::Divider,
            ContextEntry::item(icons::CLOUD_DOWNLOAD, "Open on PC", None, move |_, cx| {
                w_pc.update(cx, |ws, cx| ws.open_file_on_pc(&host, p_pc.clone(), cx));
            }),
            ContextEntry::item(icons::REFRESH, "Reload from Server", None, move |_, cx| {
                e4.update(cx, |e, cx| e.reload_from_remote(cx));
            }),
            ContextEntry::item(
                icons::OPEN_EXTERNAL,
                if popped {
                    "Dock File View to Main Window"
                } else {
                    "Pop Out File View to Fullscreen Window"
                },
                Some("Ctrl+Shift+O"),
                move |_, cx| {
                    w6.update(cx, |ws, cx| ws.toggle_code_window(cx));
                },
            ),
        ];

        if let Some((slot, idx)) = found_tab {
            let tab = &self.groups[slot].tabs[idx];
            let tab_id = tab.id;
            let split_id = tab.split_id;
            let pane_count = split_id
                .and_then(|sid| self.groups[slot].splits.get(&sid))
                .map(|l| l.leaf_count())
                .unwrap_or(1);
            let eff_pt = self.pane_effective_font_size(tab);
            let has_custom_font = self
                .settings
                .pane_settings
                .get(&tab.pane_settings_key())
                .and_then(|o| o.font_size)
                .is_some();

            if !popped {
                items.push(ContextEntry::Divider);
                if pane_count < MAX_SPLIT_PANES {
                    let w_sr = ws.clone();
                    items.push(ContextEntry::item(
                        icons::SPLIT_HORIZONTAL,
                        "Split Right…",
                        None,
                        move |_, cx| {
                            w_sr.update(cx, |ws, cx| {
                                ws.start_pending_split_on_tab(
                                    slot,
                                    tab_id,
                                    SplitSide::Second,
                                    SplitOrientation::Horizontal,
                                    false,
                                    cx,
                                );
                            });
                        },
                    ));
                    let w_sd = ws.clone();
                    items.push(ContextEntry::item(
                        icons::SPLIT_VERTICAL,
                        "Split Down…",
                        None,
                        move |_, cx| {
                            w_sd.update(cx, |ws, cx| {
                                ws.start_pending_split_on_tab(
                                    slot,
                                    tab_id,
                                    SplitSide::Second,
                                    SplitOrientation::Vertical,
                                    false,
                                    cx,
                                );
                            });
                        },
                    ));
                }
                if let Some(sid) = split_id {
                    let w_rep = ws.clone();
                    items.push(ContextEntry::item(
                        icons::REFRESH,
                        "Replace Pane…",
                        None,
                        move |_, cx| {
                            w_rep.update(cx, |ws, cx| {
                                ws.start_pending_split_on_tab(
                                    slot,
                                    tab_id,
                                    SplitSide::Second,
                                    SplitOrientation::Horizontal,
                                    true,
                                    cx,
                                );
                            });
                        },
                    ));
                    let w_sep = ws.clone();
                    items.push(ContextEntry::item(
                        icons::SCREEN_FULL,
                        "Separate All Panes",
                        Some("Ctrl+\\"),
                        move |_, cx| {
                            w_sep.update(cx, |ws, cx| ws.separate_chrome_split(slot, sid, cx));
                        },
                    ));
                    let w_cls = ws.clone();
                    items.push(ContextEntry::danger(
                        icons::CLOSE,
                        "Close Pane",
                        None,
                        move |w, cx| {
                            w_cls.update(cx, |ws, cx| ws.close_tab_by_id(slot, tab_id, Some(w), cx));
                        },
                    ));
                }
            }
            items.push(ContextEntry::Divider);
            let w_dec = ws.clone();
            items.push(ContextEntry::item(
                icons::CHEVRON_DOWN,
                format!("Smaller Text (−1 pt · {eff_pt:.1}pt)"),
                None,
                move |_, cx| {
                    w_dec.update(cx, |ws, cx| {
                        ws.adjust_pane_font_size(slot, tab_id, Some(-1.0), cx);
                    });
                },
            ));
            let w_inc = ws.clone();
            items.push(ContextEntry::item(
                icons::ARROW_UP,
                "Larger Text (+1 pt)",
                None,
                move |_, cx| {
                    w_inc.update(cx, |ws, cx| {
                        ws.adjust_pane_font_size(slot, tab_id, Some(1.0), cx);
                    });
                },
            ));
            if has_custom_font {
                let w_rst = ws.clone();
                items.push(ContextEntry::item(
                    icons::REFRESH,
                    "Reset Text Size",
                    None,
                    move |_, cx| {
                        w_rst.update(cx, |ws, cx| {
                            ws.adjust_pane_font_size(slot, tab_id, None, cx);
                        });
                    },
                ));
            }
            let w_cfg = ws;
            items.push(ContextEntry::item(
                icons::SETTINGS_GEAR,
                "Pane Settings…",
                None,
                move |w, cx| {
                    w_cfg.update(cx, |ws, cx| {
                        ws.open_pane_settings_popover(slot, tab_id, pos, w, cx);
                    });
                },
            ));
        }

        self.pane_settings_popover = None;
        self.context_menu_window = Some(window.window_handle());
        self.context_menu.show(pos, items);
        cx.notify();
    }

    fn submit_new_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.new_session_modal.creating {
            return;
        }
        let host = self.active_server.clone();
        let Some(client) = self.clients.get(&host).cloned() else {
            self.new_session_modal.error = Some("Active server is not an HTTPS node".into());
            cx.notify();
            return;
        };
        let dir = {
            let v = self.new_session_modal.dir_input.read(cx).value.trim().to_string();
            if v.is_empty() { "~".into() } else { v }
        };
        let name = self.new_session_modal.name_input.read(cx).value.trim().to_string();
        let agent = self.new_session_modal.selected_agent.clone();
        // Record usage frequency and persist atomically so the most-used harness floats to top & preselects.
        *self.settings.agent_usage.entry(agent.clone()).or_insert(0) += 1;
        self.persist_layout();
        self.new_session_modal.creating = true;
        self.new_session_modal.error = None;
        cx.notify();

        // Older daemons without catalog `installed` field only enable `desktop=yes` (exit-on-finish)
        // when `args` is non-empty for non-shell built-in agents; newer daemons use `X-Srv-No-Fallback-Shell`.
        let legacy_server = self
            .catalog_by_server
            .get(&host)
            .map(|c| c.agents.iter().all(|a| a.installed.is_none()))
            .unwrap_or(false);
        let compat_args = if legacy_server && agent != "shell" {
            vec![agent_binary_name(&agent).to_string()]
        } else {
            Vec::new()
        };

        let req_dir_for_recent = dir.clone();
        let req = CreateSessionReq {
            host: "local".into(),
            dir,
            agent,
            name,
            cols: 120,
            rows: 36,
            args: compat_args,
            create_dir: false,
        };
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.rt.spawn(async move {
            let _ = tx.send(client.create_session(&req).await.map_err(|e| e.to_string()));
        });
        let win_handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.await {
                let _ = this.update(cx, |ws, cx| {
                    ws.new_session_modal.creating = false;
                    match res {
                        Ok(sess) => {
                            let recorded_dir = if !sess.dir.trim().is_empty() {
                                sess.dir.clone()
                            } else {
                                req_dir_for_recent
                            };
                            ws.record_recent_dir(&host, &recorded_dir);
                            let entry = ws.sessions_by_server.entry(host.clone()).or_default();
                            if !entry.iter().any(|s| s.id == sess.id) {
                                entry.push(sess.clone());
                            }
                            ws.new_session_modal.open = false;
                            ws.open_session_tab(&host, sess, false, cx);
                            if let Some(pane) = ws.active_pane() {
                                let fh = pane.read(cx).focus_handle.clone();
                                let _ = win_handle.update(cx, |_, window, _| {
                                    fh.focus(window);
                                });
                            }
                        }
                        Err(e) => {
                            ws.new_session_modal.error = Some(e);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn open_rename_modal(
        &mut self,
        server_host: String,
        session_id: String,
        current_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.rename_modal.open = true;
        self.rename_modal.server_host = server_host;
        self.rename_modal.session_id = session_id;
        self.rename_modal
            .input
            .update(cx, |i, cx| i.set_value(current_name, cx));
        self.rename_modal.input.read(cx).focus_handle.focus(window);
        cx.notify();
    }

    fn submit_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let host = self.rename_modal.server_host.clone();
        let sid = self.rename_modal.session_id.clone();
        let new_name = self.rename_modal.input.read(cx).value.trim().to_string();
        self.rename_modal.open = false;
        self.restore_focus(window, cx);
        cx.notify();

        let Some(client) = self.clients.get(&host).cloned() else {
            return;
        };
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.rt.spawn(async move {
            let _ = tx.send(client.rename_session(&sid, &new_name).await.ok());
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Some(updated)) = rx.await {
                let _ = this.update(cx, |ws, cx| {
                    if let Some(list) = ws.sessions_by_server.get_mut(&host) {
                        if let Some(s) = list.iter_mut().find(|s| s.id == updated.id) {
                            *s = updated.clone();
                        }
                    }
                    for group in &ws.groups {
                        for tab in &group.tabs {
                            if tab.server_host == host
                                && tab.session_id() == Some(updated.id.as_str())
                            {
                                if let Some(pane) = tab.terminal_pane() {
                                    let u = updated.clone();
                                    pane.update(cx, |p, cx| p.update_session_meta(u, cx));
                                }
                            }
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn close_remote_session(&mut self, server_host: String, session_id: String, cx: &mut Context<Self>) {
        let sess_meta = self
            .sessions_by_server
            .get(&server_host)
            .and_then(|list| list.iter().find(|s| s.id == session_id));
        let is_exited = sess_meta
            .map(|s| s.exited)
            .or_else(|| {
                self.find_session_tab(&server_host, &session_id)
                    .and_then(|(g, idx)| self.groups[g].tabs[idx].terminal_pane())
                    .map(|p| p.read(cx).exited)
            })
            .unwrap_or(false);
        if is_exited {
            self.close_remote_session_force(server_host, session_id, cx);
            return;
        }
        let label = sess_meta
            .map(|s| s.display_title())
            .unwrap_or_else(|| session_id.clone());
        self.show_confirm_modal(
            ConfirmModal {
                title: format!("Terminate session '{label}'?"),
                detail: format!(
                    "This terminates the remote process tree on {server_host} (closing a tab only detaches)."
                ),
                confirm_label: "Terminate Session",
                secondary_label: None,
                danger: true,
                action: ConfirmAction::KillSession {
                    server_host,
                    session_id,
                },
            },
            None,
            cx,
        );
    }

    fn close_remote_session_force(
        &mut self,
        server_host: String,
        session_id: String,
        cx: &mut Context<Self>,
    ) {
        // Close every open tab referencing this session across both split groups, then
        // unconditionally terminate the remote session + agent process tree on the server.
        let mut closed_any_tab = false;
        for g_idx in 0..2 {
            while let Some(idx) = self.groups[g_idx].tabs.iter().position(|t| {
                t.server_host == server_host && t.session_id() == Some(session_id.as_str())
            }) {
                self.groups[g_idx].tabs.remove(idx);
                let new_len = self.groups[g_idx].tabs.len();
                adjust_active_on_close(&mut self.groups[g_idx].active_idx, idx, new_len);
                closed_any_tab = true;
            }
            self.groups[g_idx].cleanup_orphan_splits();
        }
        self.clear_pending_split_if_invalid();
        if closed_any_tab {
            for g_idx in 0..2 {
                if self.groups[g_idx].is_empty() && !self.groups[1 - g_idx].is_empty() {
                    self.split_open = false;
                    self.active_group = 1 - g_idx;
                    break;
                }
            }
            self.sync_explorer_to_active_session(cx);
            self.sync_dir_activity_watch(cx);
        }
        self.send_close_session(server_host, session_id, cx);
        cx.notify();
    }

    fn open_onboard_modal(
        &mut self,
        tab: OnboardTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.onboard.reset(cx);
        self.onboard.tab = tab;
        self.onboard.open = true;
        self.onboard.focus_primary_input(window, cx);
        cx.notify();
    }

    pub(crate) fn start_onboard(&mut self, cx: &mut Context<Self>) {
        if self.onboard.running {
            return;
        }
        let alias_input = self.onboard.alias_input.read(cx).value.trim().to_string();
        let prev_hosts: std::collections::HashSet<String> =
            self.config.servers.iter().map(|s| s.host.clone()).collect();

        let (mut rx, is_join, alias_hint) = match self.onboard.tab {
            OnboardTab::Join => {
                let raw = self.onboard.invite_input.read(cx).value.trim().to_string();
                let Some(url) = onboard::extract_invite_url(&raw) else {
                    self.onboard.error = Some(
                        "Paste a valid https://.../?key=... invite link or `srv join` command"
                            .into(),
                    );
                    cx.notify();
                    return;
                };
                let eff_alias = if alias_input.is_empty() {
                    onboard::extract_join_alias(&raw).unwrap_or_default()
                } else {
                    alias_input
                };
                let rx = client::spawn_join_server(self.rt.handle(), url, eff_alias.clone());
                (rx, true, eff_alias)
            }
            OnboardTab::Ssh => {
                let target = self.onboard.target_input.read(cx).value.trim().to_string();
                if target.is_empty() {
                    self.onboard.error =
                        Some("Enter user@host[:port], SSH alias, or paste an invite link".into());
                    cx.notify();
                    return;
                }
                // Smart Auto-Detect: if an invite URL or `srv join` command was pasted on the SSH tab, route to join cleanly.
                if let Some(url) = onboard::extract_invite_url(&target) {
                    self.onboard.tab = OnboardTab::Join;
                    let eff_alias = if alias_input.is_empty() {
                        onboard::extract_join_alias(&target).unwrap_or_default()
                    } else {
                        alias_input
                    };
                    let rx = client::spawn_join_server(self.rt.handle(), url, eff_alias.clone());
                    (rx, true, eff_alias)
                } else {
                    let domain = self.onboard.domain_input.read(cx).value.trim().to_string();
                    let mode = self.onboard.mode.clone();
                    let rx = client::spawn_add_server(
                        self.rt.handle(),
                        target,
                        alias_input.clone(),
                        domain,
                        mode,
                    );
                    (rx, false, alias_input)
                }
            }
        };

        self.onboard.running = true;
        self.onboard.logs.clear();
        self.onboard.error = None;
        self.onboard.done = false;
        self.onboard.done_message = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            while let Some(ev) = rx.recv().await {
                let alive = this.update(cx, |ws, cx| {
                    match ev {
                        OnboardOutput::Line(line) => {
                            ws.onboard.logs.push(line);
                        }
                        OnboardOutput::Finished(Ok(())) => {
                            ws.onboard.running = false;
                            ws.onboard.done = true;
                            ws.reload_config(cx);
                            let picked = ws
                                .config
                                .servers
                                .iter()
                                .find(|s| !prev_hosts.contains(&s.host))
                                .or_else(|| {
                                    if alias_hint.is_empty() {
                                        None
                                    } else {
                                        ws.config.server_by_host(&alias_hint)
                                    }
                                })
                                .or_else(|| ws.config.servers.last())
                                .cloned();
                            if let Some(srv) = picked {
                                let host = srv.host.clone();
                                let default_dir = srv.default_dir();
                                ws.active_server = host.clone();
                                ws.access_server = host.clone();
                                if ws.settings.show_files_in_explorer {
                                    ws.load_tree_root(&host, &default_dir, cx);
                                }
                                let verb = if is_join { "Joined" } else { "Added" };
                                ws.onboard.done_message = Some(format!("Connected to {host}!"));
                                ws.show_toast(format!("{verb} server {host}"), false, cx);
                            } else {
                                ws.onboard.done_message = Some("Connected!".into());
                                ws.show_toast("Server added and config reloaded", false, cx);
                            }
                        }
                        OnboardOutput::Finished(Err(e)) => {
                            ws.onboard.running = false;
                            ws.onboard.error = Some(e);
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

    fn refresh_grants(&mut self, host: String, cx: &mut Context<Self>) {
        let Some(client) = self.clients.get(&host).cloned() else {
            return;
        };
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.rt.spawn(async move {
            let _ = tx.send(client.list_grants().await.ok());
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Some(list)) = rx.await {
                let _ = this.update(cx, |ws, cx| {
                    ws.grants_by_server.insert(host, list);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn set_access_toast(&mut self, msg: String, cx: &mut Context<Self>) {
        self.access_toast = Some(msg.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(3))
                .await;
            let _ = this.update(cx, |ws, cx| {
                if ws.access_toast.as_deref() == Some(msg.as_str()) {
                    ws.access_toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn handle_access_action(
        &mut self,
        action: AccessAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let host = if self.access_server.is_empty() {
            self.active_server.clone()
        } else {
            self.access_server.clone()
        };

        match action {
            AccessAction::SelectServer(h) => {
                self.access_server = h.clone();
                self.refresh_grants(h, cx);
                cx.notify();
            }
            AccessAction::Refresh => {
                self.refresh_grants(host, cx);
            }
            AccessAction::OpenCreate => {
                self.access_modal.open = true;
                self.access_modal.editing_id = None;
                self.access_modal.id_input.update(cx, |i, cx| i.clear(cx));
                self.access_modal.label_input.update(cx, |i, cx| i.clear(cx));
                self.access_modal.allowed_dirs.clear();
                self.access_modal.target_servers.clear();
                self.access_modal.target_servers.insert(host.clone());
                self.access_modal.error = None;
                self.access_modal.saving = false;
                self.access_modal.folder_picker_open = false;
                self.access_modal.apply_preset("agent", cx);
                self.access_modal.id_input.read(cx).focus_handle.focus(window);
                cx.notify();
            }
            AccessAction::OpenEdit(gr) => {
                self.access_modal.load_from_grant(&gr, false, &host, cx);
                self.access_modal
                    .label_input
                    .read(cx)
                    .focus_handle
                    .focus(window);
                cx.notify();
            }
            AccessAction::OpenClone(gr) => {
                self.access_modal.load_from_grant(&gr, true, &host, cx);
                self.access_modal
                    .id_input
                    .read(cx)
                    .focus_handle
                    .focus(window);
                cx.notify();
            }
            AccessAction::OpenInvite(gr) => {
                self.invite_modal = Some(gr);
                self.modal_trap_focus.focus(window);
                cx.notify();
            }
            AccessAction::TogglePause(gr) => {
                let Some(client) = self.clients.get(&host).cloned() else {
                    return;
                };
                let next_status = if gr.status == "paused" {
                    "active"
                } else {
                    "paused"
                };
                let patch = PatchGrantReq {
                    status: Some(next_status.into()),
                    ..Default::default()
                };
                let id = gr.id.clone();
                let (tx, rx) = tokio::sync::oneshot::channel();
                self.rt.spawn(async move {
                    let _ = tx.send(client.update_grant(&id, &patch).await.map_err(|e| e.to_string()));
                });
                let h = host.clone();
                cx.spawn(async move |this, cx| {
                    if let Ok(res) = rx.await {
                        let _ = this.update(cx, |ws, cx| match res {
                            Ok(_) => {
                                ws.set_access_toast(format!("Worker set to {next_status}"), cx);
                                ws.refresh_grants(h, cx);
                            }
                            Err(e) => ws.set_access_toast(format!("Error: {e}"), cx),
                        });
                    }
                })
                .detach();
            }
            AccessAction::Kick(id) => {
                self.show_confirm_modal(
                    ConfirmModal {
                        title: format!("Kick worker '{id}'?"),
                        detail: format!(
                            "Immediately disconnects active sessions for '{id}' on {host}."
                        ),
                        confirm_label: "Kick Worker",
                        secondary_label: None,
                        danger: true,
                        action: ConfirmAction::AccessKick { host, id },
                    },
                    Some(window),
                    cx,
                );
            }
            AccessAction::Rotate(id) => {
                self.show_confirm_modal(
                    ConfirmModal {
                        title: format!("Rotate token for '{id}'?"),
                        detail: format!(
                            "Invalidates the current access token for '{id}' on {host} immediately. Existing devices will need the new invite link."
                        ),
                        confirm_label: "Rotate Token",
                        secondary_label: None,
                        danger: true,
                        action: ConfirmAction::AccessRotate { host, id },
                    },
                    Some(window),
                    cx,
                );
            }
            AccessAction::Delete(id) => {
                self.show_confirm_modal(
                    ConfirmModal {
                        title: format!("Delete worker '{id}'?"),
                        detail: format!(
                            "Revokes access and permanently deletes worker '{id}' from {host}. This cannot be undone."
                        ),
                        confirm_label: "Delete Worker",
                        secondary_label: None,
                        danger: true,
                        action: ConfirmAction::AccessDelete { host, id },
                    },
                    Some(window),
                    cx,
                );
            }
            AccessAction::OpenSession(sid) => {
                self.active_server = host.clone();
                self.open_session_by_id(&host, &sid, window, cx);
            }
            AccessAction::RenameSession(sid, cur) => {
                self.open_rename_modal(host, sid, cur, window, cx);
            }
            AccessAction::CloseSession(sid) => {
                self.close_remote_session(host, sid, cx);
            }
        }
    }

    fn execute_access_kick(&mut self, host: String, id: String, cx: &mut Context<Self>) {
        let Some(client) = self.clients.get(&host).cloned() else {
            return;
        };
        let (tx, rx) = tokio::sync::oneshot::channel();
        let id_c = id.clone();
        self.rt.spawn(async move {
            let _ = tx.send(client.kick_grant(&id_c).await.map_err(|e| e.to_string()));
        });
        let h = host;
        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.await {
                let _ = this.update(cx, |ws, cx| match res {
                    Ok(()) => {
                        ws.set_access_toast(format!("Kicked {id}"), cx);
                        ws.refresh_grants(h, cx);
                    }
                    Err(e) => ws.set_access_toast(format!("Kick failed: {e}"), cx),
                });
            }
        })
        .detach();
    }

    fn execute_access_rotate(&mut self, host: String, id: String, cx: &mut Context<Self>) {
        let Some(client) = self.clients.get(&host).cloned() else {
            return;
        };
        let (tx, rx) = tokio::sync::oneshot::channel();
        let id_c = id.clone();
        self.rt.spawn(async move {
            let _ = tx.send(client.rotate_grant(&id_c).await.map_err(|e| e.to_string()));
        });
        let h = host;
        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.await {
                let _ = this.update(cx, |ws, cx| match res {
                    Ok(gr) => {
                        ws.invite_modal = Some(gr);
                        let trap = ws.modal_trap_focus.clone();
                        let _ = ws.main_window.update(cx, |_, window, _| {
                            trap.focus(window);
                        });
                        ws.set_access_toast(format!("Rotated token for {id}"), cx);
                        ws.refresh_grants(h, cx);
                    }
                    Err(e) => ws.set_access_toast(format!("Rotate failed: {e}"), cx),
                });
            }
        })
        .detach();
    }

    fn execute_access_delete(&mut self, host: String, id: String, cx: &mut Context<Self>) {
        let Some(client) = self.clients.get(&host).cloned() else {
            return;
        };
        let (tx, rx) = tokio::sync::oneshot::channel();
        let id_c = id.clone();
        self.rt.spawn(async move {
            let _ = tx.send(client.delete_grant(&id_c).await.map_err(|e| e.to_string()));
        });
        let h = host;
        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.await {
                let _ = this.update(cx, |ws, cx| match res {
                    Ok(()) => {
                        ws.set_access_toast(format!("Deleted {id}"), cx);
                        ws.refresh_grants(h, cx);
                    }
                    Err(e) => ws.set_access_toast(format!("Delete failed: {e}"), cx),
                });
            }
        })
        .detach();
    }

    fn handle_access_modal_action(
        &mut self,
        action: AccessModalAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let host = if self.access_server.is_empty() {
            self.active_server.clone()
        } else {
            self.access_server.clone()
        };

        match action {
            AccessModalAction::Preset(p) => {
                self.access_modal.apply_preset(p, cx);
            }
            AccessModalAction::ToggleReadOnly => {
                self.access_modal.read_only = !self.access_modal.read_only;
            }
            AccessModalAction::ToggleShell => {
                self.access_modal.allow_shell = !self.access_modal.allow_shell;
            }
            AccessModalAction::ToggleDesktop => {
                self.access_modal.allow_desktop = !self.access_modal.allow_desktop;
            }
            AccessModalAction::ToggleWeb => {
                self.access_modal.allow_web = !self.access_modal.allow_web;
            }
            AccessModalAction::ToggleAllAgents => {
                self.access_modal.all_agents = !self.access_modal.all_agents;
            }
            AccessModalAction::ToggleAgent(ag) => {
                self.access_modal.all_agents = false;
                if !self.access_modal.selected_agents.remove(&ag) {
                    self.access_modal.selected_agents.insert(ag);
                }
            }
            AccessModalAction::AddDirFromInput => {
                let d = self.access_modal.dir_input.read(cx).value.trim().to_string();
                if !d.is_empty() && !self.access_modal.allowed_dirs.contains(&d) {
                    self.access_modal.allowed_dirs.push(d);
                    self.access_modal.dir_input.update(cx, |i, cx| i.clear(cx));
                }
            }
            AccessModalAction::RemoveDir(idx) => {
                if idx < self.access_modal.allowed_dirs.len() {
                    self.access_modal.allowed_dirs.remove(idx);
                }
            }
            AccessModalAction::ToggleFolderPicker => {
                self.access_modal.folder_picker_open = !self.access_modal.folder_picker_open;
                if self.access_modal.folder_picker_open {
                    self.browse_access_folder(host, "~".into(), cx);
                }
            }
            AccessModalAction::BrowseFolder(path) => {
                self.browse_access_folder(host, path, cx);
            }
            AccessModalAction::PickFolder(path) => {
                if !self.access_modal.allowed_dirs.contains(&path) {
                    self.access_modal.allowed_dirs.push(path);
                }
            }
            AccessModalAction::ToggleTargetServer(srv) => {
                if self.access_modal.target_servers.contains(&srv) {
                    if self.access_modal.target_servers.len() > 1 {
                        self.access_modal.target_servers.remove(&srv);
                    }
                } else {
                    self.access_modal.target_servers.insert(srv);
                }
            }
            AccessModalAction::Close => {
                if !self.access_modal.saving {
                    self.access_modal.open = false;
                    self.restore_focus(window, cx);
                }
            }
            AccessModalAction::Submit => {
                self.submit_access_modal(host, cx);
            }
        }
        cx.notify();
    }

    fn browse_access_folder(&mut self, host: String, path: String, cx: &mut Context<Self>) {
        let Some(client) = self.clients.get(&host).cloned() else {
            return;
        };
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.rt.spawn(async move {
            let _ = tx.send(client.list_dirs("local", &path).await.ok());
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Some(listing)) = rx.await {
                let _ = this.update(cx, |ws, cx| {
                    ws.access_modal.folder_listing = Some(listing);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn submit_access_modal(&mut self, host: String, cx: &mut Context<Self>) {
        if self.access_modal.saving {
            return;
        }
        let id = self.access_modal.id_input.read(cx).value.trim().to_string();
        let label = self.access_modal.label_input.read(cx).value.trim().to_string();
        if self.access_modal.editing_id.is_none() {
            if let Err(msg) = validate_worker_id(&id) {
                self.access_modal.error = Some(msg.into());
                cx.notify();
                return;
            }
        } else if id.is_empty() {
            self.access_modal.error = Some("Worker ID is required".into());
            cx.notify();
            return;
        }
        let raw_max_sessions = self.access_modal.max_sessions_input.read(cx).value.clone();
        let max_sessions = match parse_positive_quota(&raw_max_sessions, "Max sessions") {
            Ok(v) => v,
            Err(msg) => {
                self.access_modal.error = Some(msg);
                cx.notify();
                return;
            }
        };
        let raw_memory_mb = self.access_modal.memory_mb_input.read(cx).value.clone();
        let memory_mb = match parse_positive_quota(&raw_memory_mb, "Memory (MB)") {
            Ok(v) => v,
            Err(msg) => {
                self.access_modal.error = Some(msg);
                cx.notify();
                return;
            }
        };
        let raw_cpu_percent = self.access_modal.cpu_percent_input.read(cx).value.clone();
        let cpu_percent = match parse_positive_quota(&raw_cpu_percent, "CPU (%)") {
            Ok(v) => v,
            Err(msg) => {
                self.access_modal.error = Some(msg);
                cx.notify();
                return;
            }
        };
        let allowed_agents = if self.access_modal.all_agents {
            None
        } else {
            Some(self.access_modal.selected_agents.iter().cloned().collect())
        };
        let allowed_dirs = self.access_modal.allowed_dirs.clone();
        let read_only = self.access_modal.read_only;
        let allow_shell = self.access_modal.allow_shell;
        let allow_desktop = self.access_modal.allow_desktop;
        let allow_web = self.access_modal.allow_web;

        self.access_modal.saving = true;
        self.access_modal.error = None;

        if let Some(edit_id) = self.access_modal.editing_id.clone() {
            let Some(client) = self.clients.get(&host).cloned() else {
                self.access_modal.saving = false;
                self.access_modal.error = Some("Server client unavailable".into());
                return;
            };
            let patch = PatchGrantReq {
                label: Some(label),
                read_only: Some(read_only),
                allow_shell: Some(allow_shell),
                allow_desktop: Some(allow_desktop),
                allow_web: Some(allow_web),
                allowed_agents: Some(allowed_agents),
                allowed_dirs: Some(allowed_dirs),
                max_sessions: Some(max_sessions),
                memory_mb: Some(memory_mb),
                cpu_percent: Some(cpu_percent),
                ..Default::default()
            };
            let (tx, rx) = tokio::sync::oneshot::channel();
            self.rt.spawn(async move {
                let _ = tx.send(
                    client
                        .update_grant(&edit_id, &patch)
                        .await
                        .map_err(|e| e.to_string()),
                );
            });
            cx.spawn(async move |this, cx| {
                if let Ok(res) = rx.await {
                    let _ = this.update(cx, |ws, cx| {
                        ws.access_modal.saving = false;
                        match res {
                            Ok(_) => {
                                ws.access_modal.open = false;
                                ws.set_access_toast("Worker updated".into(), cx);
                                ws.refresh_grants(host, cx);
                            }
                            Err(e) => ws.access_modal.error = Some(e),
                        }
                        cx.notify();
                    });
                }
            })
            .detach();
        } else {
            let targets: Vec<String> = if self.access_modal.target_servers.is_empty() {
                vec![host.clone()]
            } else {
                self.access_modal.target_servers.iter().cloned().collect()
            };
            let target_clients: Vec<(String, NodeClient)> = targets
                .into_iter()
                .filter_map(|h| self.clients.get(&h).cloned().map(|c| (h, c)))
                .collect();
            let req = CreateGrantReq {
                id,
                label,
                read_only,
                allow_desktop,
                allow_web,
                allow_shell,
                allowed_agents,
                isolated_agents: Vec::new(),
                allowed_dirs,
                max_sessions,
                memory_mb,
                cpu_percent,
                expires_at: 0,
            };
            let (tx, rx) = tokio::sync::oneshot::channel();
            self.rt.spawn(async move {
                let mut first_created: Option<GrantView> = None;
                for (srv_name, client) in target_clients {
                    match client.create_grant(&req).await {
                        Ok(gr) => {
                            if first_created.is_none() {
                                first_created = Some(gr);
                            }
                        }
                        Err(e) => {
                            let _ = tx.send(Err(format!("{srv_name}: {e}")));
                            return;
                        }
                    }
                }
                let _ = tx.send(Ok(first_created));
            });
            cx.spawn(async move |this, cx| {
                if let Ok(res) = rx.await {
                    let _ = this.update(cx, |ws, cx| {
                        ws.access_modal.saving = false;
                        match res {
                            Ok(created) => {
                                ws.access_modal.open = false;
                                ws.invite_modal = created;
                                if ws.invite_modal.is_some() {
                                    let trap = ws.modal_trap_focus.clone();
                                    let _ = ws.main_window.update(cx, |_, window, _| {
                                        trap.focus(window);
                                    });
                                }
                                ws.set_access_toast("Worker created".into(), cx);
                                ws.refresh_grants(host, cx);
                            }
                            Err(e) => ws.access_modal.error = Some(e),
                        }
                        cx.notify();
                    });
                }
            })
            .detach();
        }
    }

    fn build_palette_items(&self) -> Vec<PaletteItem> {
        let mut items = Vec::new();

        for srv in &self.config.servers {
            items.push(PaletteItem {
                title: format!("Server: {}", srv.host),
                subtitle: if srv.is_node() {
                    srv.base_url()
                } else {
                    "SSH host".into()
                },
                badge: srv.display_group().to_string(),
                action: PaletteAction::SwitchServer(srv.host.clone()),
            });
        }

        for (host, list) in &self.sessions_by_server {
            for s in list {
                items.push(PaletteItem {
                    title: format!("{} · {}", host, s.display_title()),
                    subtitle: format!("{} · {}", s.agent, s.dir),
                    badge: if s.waiting {
                        "WAITING".into()
                    } else if s.exited {
                        "EXITED".into()
                    } else {
                        "SESSION".into()
                    },
                    action: PaletteAction::OpenSession {
                        server: host.clone(),
                        session_id: s.id.clone(),
                    },
                });
            }
        }

        items.extend([
            PaletteItem {
                title: "New Session".into(),
                subtitle: "Launch an AI agent or shell".into(),
                badge: "Ctrl+Shift+N".into(),
                action: PaletteAction::NewSession,
            },
            PaletteItem {
                title: "Next Open Tab".into(),
                subtitle: "Switch to the next open session or file tab".into(),
                badge: "Ctrl+Tab".into(),
                action: PaletteAction::NextTab,
            },
            PaletteItem {
                title: "Previous Open Tab".into(),
                subtitle: "Switch to the previous open session or file tab".into(),
                badge: "Ctrl+Shift+Tab".into(),
                action: PaletteAction::PrevTab,
            },
            PaletteItem {
                title: "Rename Active Session".into(),
                subtitle: "Set custom session label".into(),
                badge: "Alt+R".into(),
                action: PaletteAction::RenameActiveSession,
            },
            PaletteItem {
                title: "Toggle Split View".into(),
                subtitle: "Pair two windows side-by-side or stacked (Chrome Split View)".into(),
                badge: "Ctrl+\\".into(),
                action: PaletteAction::ToggleSplit,
            },
            PaletteItem {
                title: if self.code_window.is_some() {
                    "Dock File View to Main Window".into()
                } else {
                    "Pop Out File View to Fullscreen Window".into()
                },
                subtitle: "Open editor in its own OS window for Alt+Tab switching".into(),
                badge: "Ctrl+Shift+O".into(),
                action: PaletteAction::ToggleCodeWindow,
            },
            PaletteItem {
                title: if self.browser_window.is_some() {
                    "Focus Remote Browser Window".into()
                } else {
                    "Open Remote Browser (Live Chrome + /browser)".into()
                },
                subtitle: "Interactive Chrome window on server — live view of /browser & localhost".into(),
                badge: "Ctrl+Shift+U".into(),
                action: PaletteAction::ToggleBrowserWindow,
            },
            PaletteItem {
                title: if self.settings.open_files_in_window {
                    "Open Files in Separate Window: ON (switch to inline split)".into()
                } else {
                    "Open Files in Separate Window: OFF (switch to full window)".into()
                },
                subtitle: "Choose whether clicked files & terminal links open in a full OS window".into(),
                badge: "FILES".into(),
                action: PaletteAction::ToggleOpenFilesInWindow,
            },
            PaletteItem {
                title: "Swap Code & Agent Blocks".into(),
                subtitle: "Flip Left and Right workbench blocks".into(),
                badge: "LAYOUT".into(),
                action: PaletteAction::SwapBlocks,
            },
            PaletteItem {
                title: "Toggle Explorer Side Bar".into(),
                subtitle: "Show or hide Explorer sidebar".into(),
                badge: "Ctrl+Shift+B".into(),
                action: PaletteAction::ToggleSidebar,
            },
            PaletteItem {
                title: "Dock Explorer Left / Right".into(),
                subtitle: "Move Explorer sidebar to the opposite edge".into(),
                badge: "LAYOUT".into(),
                action: PaletteAction::ToggleSidebarSide,
            },
            PaletteItem {
                title: "Access Control".into(),
                subtitle: "Workers, limits, sessions & QR".into(),
                badge: "ACCESS".into(),
                action: PaletteAction::ToggleAccess,
            },
            PaletteItem {
                title: "SRV Arcade 3D".into(),
                subtitle: "37 GPU 3D ASCII games & live Ronin courtyard".into(),
                badge: "ARCADE".into(),
                action: PaletteAction::ToggleArcade,
            },
            PaletteItem {
                title: "Toggle Prompt Composer".into(),
                subtitle: "Bottom multi-line prompt panel".into(),
                badge: "Ctrl+Shift+M".into(),
                action: PaletteAction::ToggleComposer,
            },
            PaletteItem {
                title: "Paste Clipboard Image / Text".into(),
                subtitle: "Upload screenshot or paste text".into(),
                badge: "Ctrl+V".into(),
                action: PaletteAction::PasteClipboard,
            },
            PaletteItem {
                title: "Remote-SSH: Add Server".into(),
                subtitle: "Onboard a new Linux node".into(),
                badge: "ONBOARD".into(),
                action: PaletteAction::OpenOnboard,
            },
            PaletteItem {
                title: "Settings…".into(),
                subtitle: "Appearance, typography, notifications & updates".into(),
                badge: if cfg!(target_os = "macos") {
                    "⌘,".into()
                } else {
                    "Ctrl+,".into()
                },
                action: PaletteAction::OpenSettings,
            },
            PaletteItem {
                title: "Check & Install Updates".into(),
                subtitle: "1-click check, download, verify SHA-256 and relaunch".into(),
                badge: "UPDATE".into(),
                action: PaletteAction::CheckUpdates,
            },
            PaletteItem {
                title: "Keyboard Shortcuts".into(),
                subtitle: "Quick reference for all workbench, tab & terminal shortcuts".into(),
                badge: "Ctrl+Shift+?".into(),
                action: PaletteAction::SwitchServer(SHORTCUTS_PALETTE_SENTINEL.into()),
            },
        ]);

        items
    }

    fn submit_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.palette.open {
            return;
        }
        let all = self.build_palette_items();
        let filtered = self.palette.filtered_items(all, cx);
        if filtered.is_empty() {
            return;
        }
        let idx = self.palette.selected.min(filtered.len().saturating_sub(1));
        let action = filtered[idx].action.clone();
        self.execute_palette_action(action, window, cx);
    }

    fn execute_palette_action(
        &mut self,
        action: PaletteAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.palette.open = false;
        self.palette.input.update(cx, |i, cx| i.clear(cx));
        match action {
            PaletteAction::SwitchServer(host) if host == SHORTCUTS_PALETTE_SENTINEL => {
                self.shortcuts_modal = true;
                self.modal_trap_focus.focus(window);
            }
            PaletteAction::SwitchServer(host) => {
                self.active_server = host;
                self.transition_view_mode(ViewMode::Terminal, cx);
                self.restore_focus(window, cx);
            }
            PaletteAction::OpenSession { server, session_id } => {
                self.active_server = server.clone();
                self.open_session_by_id(&server, &session_id, window, cx);
            }
            PaletteAction::NewSession => self.open_new_session_modal(window, cx),
            PaletteAction::NextTab => self.switch_tab_relative(1, window, cx),
            PaletteAction::PrevTab => self.switch_tab_relative(-1, window, cx),
            PaletteAction::RenameActiveSession => {
                if let Some((host, s, _)) = self.active_session_info(cx) {
                    self.open_rename_modal(host, s.id, s.name, window, cx);
                }
            }
            PaletteAction::ToggleSplit => {
                self.toggle_split(cx);
                self.restore_focus(window, cx);
            }
            PaletteAction::ToggleCodeWindow => self.toggle_code_window(cx),
            PaletteAction::ToggleBrowserWindow => self.toggle_browser_window(cx),
            PaletteAction::ToggleOpenFilesInWindow => {
                self.settings.open_files_in_window = !self.settings.open_files_in_window;
                self.persist_layout();
                self.show_toast(
                    if self.settings.open_files_in_window {
                        "Files will now open in a full-size separate window"
                    } else {
                        "Files will now open inline in split File View"
                    },
                    false,
                    cx,
                );
                self.restore_focus(window, cx);
                cx.notify();
            }
            PaletteAction::SwapBlocks => {
                self.swap_blocks(cx);
                self.restore_focus(window, cx);
            }
            PaletteAction::ToggleSidebar => {
                self.toggle_sidebar(cx);
                self.restore_focus(window, cx);
            }
            PaletteAction::ToggleSidebarSide => {
                let next_right = !self.settings.sidebar_right;
                self.dock_sidebar(next_right, cx);
                self.restore_focus(window, cx);
            }
            PaletteAction::ToggleAccess => {
                if self.view_mode == ViewMode::Access {
                    self.set_view_mode(ViewMode::Terminal, Some(window), cx);
                } else {
                    self.access_server = self.active_server.clone();
                    self.refresh_grants(self.access_server.clone(), cx);
                    self.set_view_mode(ViewMode::Access, Some(window), cx);
                }
            }
            PaletteAction::ToggleArcade => {
                let next = if self.view_mode == ViewMode::Arcade {
                    ViewMode::Terminal
                } else {
                    ViewMode::Arcade
                };
                self.set_view_mode(next, Some(window), cx);
            }
            PaletteAction::ToggleComposer => self.toggle_composer(window, cx),
            PaletteAction::PasteClipboard => {
                if let Some(pane) = self.active_pane() {
                    pane.update(cx, |p, cx| p.paste_from_clipboard(cx));
                }
                self.restore_focus(window, cx);
            }
            PaletteAction::OpenOnboard => {
                self.open_onboard_modal(OnboardTab::Join, window, cx);
            }
            PaletteAction::OpenSettings => {
                self.open_settings_window(None, cx);
            }
            PaletteAction::CheckUpdates => {
                self.check_for_updates(true, cx);
                self.restore_focus(window, cx);
            }
        }
        cx.notify();
    }

    fn send_quick_action(&mut self, cmd: &str, cx: &mut Context<Self>) {
        if let Some(pane) = self.active_pane() {
            let (host, sid) = {
                let p = pane.read(cx);
                (p.server_host.clone(), p.session.id.clone())
            };
            self.session_notifier.record_user_input(
                &host,
                &sid,
                cmd != "^C",
                std::time::Instant::now(),
            );
            pane.update(cx, |p, _| {
                if cmd == "^C" {
                    p.send_raw_bytes(vec![0x03]);
                } else {
                    p.send_text_and_enter(cmd);
                }
            });
        }
    }

    fn send_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let txt = self.composer_input.read(cx).value.trim().to_string();
        if txt.is_empty() {
            return;
        }
        if let Some(pane) = self.active_pane() {
            let (host, sid) = {
                let p = pane.read(cx);
                (p.server_host.clone(), p.session.id.clone())
            };
            self.session_notifier.record_user_input(
                &host,
                &sid,
                true,
                std::time::Instant::now(),
            );
            pane.update(cx, |p, _| p.send_text_and_enter(&txt));
            pane.read(cx).focus_handle.focus(window);
        }
        self.composer_input.update(cx, |i, cx| i.clear(cx));
        self.composer_open = false;
        cx.notify();
    }

    fn confirm_modal_in_window(&self, window: &Window) -> bool {
        self.confirm_modal.is_some()
            && self
                .confirm_modal_window
                .is_none_or(|h| h == window.window_handle())
    }

    pub(crate) fn confirm_modal_allows_enter(&self, window: &Window) -> bool {
        self.confirm_modal_in_window(window)
            && confirm_modal_should_accept_enter(self.confirm_modal.as_ref())
    }

    fn has_blocking_overlay(&self, window: &Window) -> bool {
        should_block_background_hotkeys(
            self.confirm_modal_in_window(window),
            self.shortcuts_modal,
            self.palette.open,
            self.new_session_modal.open,
            self.rename_modal.open,
            self.file_prompt_modal.open,
            self.onboard.open,
            self.invite_modal.is_some(),
            self.access_modal.open,
            self.context_menu.open || self.pane_settings_popover.is_some(),
            self.transfers_open,
        )
    }

    fn dismiss_top_overlay(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.settings_ui_state.popup_menu.open {
            self.settings_ui_state.popup_menu.close();
            true
        } else if self.pane_settings_popover.is_some() {
            self.pane_settings_popover = None;
            true
        } else if self.context_menu.open {
            self.context_menu.close();
            self.context_menu_window = None;
            true
        } else if self.confirm_modal_in_window(window) {
            self.confirm_modal = None;
            self.confirm_modal_window = None;
            true
        } else if self.shortcuts_modal {
            self.shortcuts_modal = false;
            true
        } else if self.file_prompt_modal.open {
            if !self.file_prompt_modal.submitting {
                self.file_prompt_modal.open = false;
            }
            true
        } else if self.path_editing {
            self.path_editing = false;
            true
        } else if self.palette.open {
            self.palette.open = false;
            true
        } else if self.rename_modal.open {
            self.rename_modal.open = false;
            true
        } else if self.new_session_modal.open {
            if !self.new_session_modal.creating {
                self.new_session_modal.open = false;
            }
            true
        } else if self.onboard.open {
            if !self.onboard.running {
                self.onboard.open = false;
            }
            true
        } else if self.invite_modal.is_some() {
            self.invite_modal = None;
            self.qr_copied_key = None;
            true
        } else if self.access_modal.open {
            if !self.access_modal.saving {
                self.access_modal.open = false;
            }
            true
        } else if self.transfers_open {
            self.transfers_open = false;
            true
        } else if self.pending_split.is_some() {
            self.pending_split = None;
            true
        } else if self.composer_open {
            self.composer_open = false;
            true
        } else if self.view_mode == ViewMode::Arcade
            && self.arcade_view.as_ref().is_some_and(|a| {
                let r = a.read(cx);
                r.is_playing() || r.has_open_overlay()
            })
        {
            false
        } else if self.view_mode != ViewMode::Terminal {
            self.transition_view_mode(ViewMode::Terminal, cx);
            true
        } else {
            false
        }
    }

    fn handle_capture_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        let mods = ks.modifiers;
        if !mods.control
            && !mods.alt
            && !mods.platform
            && ks.key.eq_ignore_ascii_case("escape")
            && self.dismiss_top_overlay(window, cx)
        {
            cx.stop_propagation();
            self.restore_focus(window, cx);
            cx.notify();
            return;
        }
        if self.confirm_modal_in_window(window)
            && !mods.control
            && !mods.alt
            && !mods.platform
            && (ks.key.eq_ignore_ascii_case("enter") || ks.key.eq_ignore_ascii_case("return"))
        {
            cx.stop_propagation();
            // Apple HIG alerts.md: never auto-confirm destructive modals on Return, and
            // never override an explicitly Tab-focused modal button (such as Cancel).
            if self.confirm_modal_allows_enter(window) && !self.confirm_modal_focus_touched {
                self.confirm_modal_primary(Some(window), cx);
            }
            return;
        }
        // Full Keyboard Access: Tab / Shift+Tab navigates controls inside dialogs, Settings, and Access views
        // without ever stealing Tab completion from active Terminal or Editor panes, and stays trapped
        // inside active modals / Command Palette instead of leaking behind backdrops.
        let confirm_open = self.confirm_modal_in_window(window);
        let active_modal = self.active_non_confirm_modal();
        let tab_target = tab_nav_target(confirm_open, self.palette.open, active_modal, self.view_mode);
        if let Some(target) = tab_target {
            if !mods.control
                && !mods.alt
                && !mods.platform
                && ks.key.eq_ignore_ascii_case("tab")
            {
                cx.stop_propagation();
                window.prevent_default();
                match target {
                    TabNavTarget::ConfirmModal => {
                        self.cycle_confirm_modal_focus(mods.shift, window);
                    }
                    TabNavTarget::BlockingModal => {
                        self.cycle_active_modal_focus(mods.shift, window, cx);
                    }
                    TabNavTarget::Palette => {
                        self.palette.input.read(cx).focus_handle.focus(window);
                    }
                    TabNavTarget::FullKeyboardView => {
                        if mods.shift {
                            window.focus_prev();
                        } else {
                            window.focus_next();
                        }
                    }
                }
                cx.notify();
                return;
            }
        }
        let modal_open = self.has_blocking_overlay(window);
        if !modal_open {
            if let Some(tab_cmd) = crate::terminal::emulator::match_tab_hotkey(
                &ks.key,
                ks.key_char.as_deref(),
                mods.control,
                mods.alt,
                mods.shift,
                mods.platform,
            ) {
                cx.stop_propagation();
                match tab_cmd {
                    crate::terminal::emulator::TabHotkey::Next => {
                        self.switch_tab_relative(1, window, cx);
                    }
                    crate::terminal::emulator::TabHotkey::Prev => {
                        self.switch_tab_relative(-1, window, cx);
                    }
                    crate::terminal::emulator::TabHotkey::Index(idx) => {
                        self.switch_tab_index(idx, window, cx);
                    }
                }
            }
        }
    }

    fn handle_global_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        let key = ks.key.to_ascii_lowercase();
        let mods = ks.modifiers;

        // Only submit New Session on Enter when it is the topmost modal and focus is not already
        // on a focused modal button/chip (TextInputs submit via on_submit; focused controls activate via on_click).
        let modal_control_focused = self.modal_trap_focus.contains_focused(window, cx)
            && !self.modal_trap_focus.is_focused(window);
        if can_submit_new_session_on_enter(
            self.confirm_modal_in_window(window),
            self.palette.open,
            self.active_non_confirm_modal(),
            modal_control_focused,
        ) && !mods.control
            && !mods.alt
            && !mods.platform
            && (key == "enter" || key == "return")
        {
            cx.stop_propagation();
            self.submit_new_session(window, cx);
            return;
        }

        if key == "escape" && self.dismiss_top_overlay(window, cx) {
            cx.stop_propagation();
            self.restore_focus(window, cx);
            cx.notify();
            return;
        }

        let Some(cmd) = match_workbench_hotkey(
            &key,
            ks.key_char.as_deref(),
            mods.control,
            mods.alt,
            mods.shift,
            mods.platform,
        ) else {
            return;
        };

        // Block background workbench shortcuts whenever a modal/popover is active
        // (except toggling Command Palette itself or Shortcuts modal itself).
        let blocking = self.has_blocking_overlay(window);
        if blocking {
            let allow_self_toggle = (cmd == WorkbenchHotkey::TogglePalette
                && self.palette.open
                && !self.confirm_modal_in_window(window))
                || (cmd == WorkbenchHotkey::ToggleShortcuts
                    && self.shortcuts_modal
                    && !self.confirm_modal_in_window(window));
            if !allow_self_toggle {
                return;
            }
        }

        cx.stop_propagation();
        match cmd {
            WorkbenchHotkey::CloseTab => self.close_focused_tab(window, cx),
            WorkbenchHotkey::TogglePalette => self.open_palette(window, cx),
            WorkbenchHotkey::ToggleComposer => self.toggle_composer(window, cx),
            WorkbenchHotkey::ToggleSidebar => self.toggle_sidebar(cx),
            WorkbenchHotkey::ToggleSplit => self.toggle_split(cx),
            WorkbenchHotkey::ToggleCodeWindow => self.toggle_code_window(cx),
            WorkbenchHotkey::ToggleBrowserWindow => self.toggle_browser_window(cx),
            WorkbenchHotkey::NewSession => self.open_new_session_modal(window, cx),
            WorkbenchHotkey::ToggleSettings => {
                if !self.close_settings_window_if_open(cx) {
                    self.open_settings_window(None, cx);
                }
            }
            WorkbenchHotkey::ZoomIn { ui_only } => {
                self.adjust_font_size(Some(if ui_only { 0.05 } else { 0.5 }), ui_only, cx);
            }
            WorkbenchHotkey::ZoomOut { ui_only } => {
                self.adjust_font_size(Some(if ui_only { -0.05 } else { -0.5 }), ui_only, cx);
            }
            WorkbenchHotkey::ZoomReset { ui_only } => {
                self.adjust_font_size(None, ui_only, cx);
            }
            WorkbenchHotkey::RenameSession => {
                if let Some((host, s, _)) = self.active_session_info(cx) {
                    self.open_rename_modal(host, s.id, s.name, window, cx);
                }
            }
            WorkbenchHotkey::ToggleShortcuts => {
                self.shortcuts_modal = !self.shortcuts_modal;
                if self.shortcuts_modal {
                    self.modal_trap_focus.focus(window);
                } else {
                    self.restore_focus(window, cx);
                }
                cx.notify();
            }
        }
    }

    fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.open {
            self.palette.open = false;
            self.palette.selected = 0;
            self.restore_focus(window, cx);
        } else {
            self.palette.open();
            self.palette.input.update(cx, |i, cx| i.clear(cx));
            self.palette.input.read(cx).focus_handle.focus(window);
        }
        cx.notify();
    }

    fn waiting_sessions_count(&self) -> usize {
        self.sessions_by_server
            .values()
            .flat_map(|v| v.iter())
            .filter(|s| s.waiting && !s.exited)
            .count()
    }

    /// macOS Tahoe toolbar update pill: surfaces live download/verify progress and ready-to-restart state.
    fn render_titlebar_update_pill(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        match &self.update_status {
            UpdateStatus::Downloading {
                bytes_done,
                bytes_total,
                ..
            } => {
                let pct = if *bytes_total > 0 {
                    ((*bytes_done as f64 / *bytes_total as f64) * 100.0)
                        .clamp(0.0, 100.0)
                        .round() as i32
                } else {
                    0
                };
                return Some(
                    div()
                        .id("tb-update-progress-pill")
                        .h(theme::s(28.0))
                        .px(theme::s(10.0))
                        .rounded(theme::s(14.0))
                        .bg(theme::bg_surface())
                        .when(theme::is_light_theme(), |el| el.shadow_sm())
                        .hover(|s| s.bg(theme::bg_elevated()))
                        .active(|s| s.opacity(0.78))
                        .tooltip(tooltip::tip("Downloading update — click to inspect", None))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(theme::s(5.0))
                        .on_click(cx.listener(|ws, _, _, cx| {
                            cx.stop_propagation();
                            ws.open_settings_window(Some(SettingsTab::Updates), cx);
                        }))
                        .child(icons::icon(icons::CLOUD_DOWNLOAD, 12.5, theme::accent_link()))
                        .child(
                            div()
                                .whitespace_nowrap()
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(11.0))
                                .text_color(theme::ink_primary())
                                .child(SharedString::from(format!("Updating {pct}%"))),
                        )
                        .into_any_element(),
                );
            }
            UpdateStatus::Verifying { .. } => {
                return Some(
                    div()
                        .id("tb-update-verify-pill")
                        .h(theme::s(28.0))
                        .px(theme::s(10.0))
                        .rounded(theme::s(14.0))
                        .bg(theme::bg_surface())
                        .when(theme::is_light_theme(), |el| el.shadow_sm())
                        .hover(|s| s.bg(theme::bg_elevated()))
                        .tooltip(tooltip::tip("Verifying downloaded update", None))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(theme::s(5.0))
                        .on_click(cx.listener(|ws, _, _, cx| {
                            cx.stop_propagation();
                            ws.open_settings_window(Some(SettingsTab::Updates), cx);
                        }))
                        .child(icons::icon(icons::CLOUD_DOWNLOAD, 12.5, theme::accent_link()))
                        .child(
                            div()
                                .whitespace_nowrap()
                                .text_size(theme::st(11.0))
                                .text_color(theme::ink_primary())
                                .child("Verifying…"),
                        )
                        .into_any_element(),
                );
            }
            UpdateStatus::Applied { version, .. } => {
                let countdown = self.update_restart_countdown;
                let ver_tag = version.as_deref().unwrap_or("new build");
                let label = if let Some(secs) = countdown {
                    format!("Restart {secs}s")
                } else {
                    "Restart to Update".to_string()
                };
                return Some(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::s(3.0))
                        .child(
                            div()
                                .id("tb-update-pill")
                                .h(theme::s(28.0))
                                .px(theme::s(10.0))
                                .rounded(theme::s(14.0))
                                .bg(theme::ready_tint())
                                .border_1()
                                .border_color(theme::ready())
                                .hover(|s| s.bg(theme::bg_elevated()))
                                .active(|s| s.opacity(0.78))
                                .tooltip(tooltip::tip(
                                    format!("SRV {ver_tag} downloaded — click to restart now"),
                                    None,
                                ))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap(theme::s(5.0))
                                .on_click(cx.listener(|ws, _, _, cx| {
                                    cx.stop_propagation();
                                    ws.restart_for_update(cx);
                                }))
                                .child(icons::icon(icons::ARROW_UP, 12.0, theme::ready()))
                                .child(
                                    div()
                                        .whitespace_nowrap()
                                        .text_size(theme::st(11.5))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(theme::ready())
                                        .child(SharedString::from(label)),
                                ),
                        )
                        .when(countdown.is_some(), |row| {
                            row.child(
                                div()
                                    .id("tb-update-cancel-restart")
                                    .w(theme::s(22.0))
                                    .h(theme::s(24.0))
                                    .rounded(theme::s(6.0))
                                    .hover(|s| s.bg(theme::bg_elevated()))
                                    .tooltip(tooltip::tip("Cancel auto-restart", None))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_click(cx.listener(|ws, _, _, cx| {
                                        cx.stop_propagation();
                                        ws.cancel_update(cx);
                                    }))
                                    .child(icons::icon(
                                        icons::CLOSE,
                                        11.0,
                                        theme::ink_secondary(),
                                    )),
                            )
                        })
                        .into_any_element(),
                );
            }
            _ => return None,
        }
    }

    /// Toolbar live transfer pill: surfaces running file transfers without needing a bottom status bar.
    fn render_titlebar_transfer_pill(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let running = self
            .transfers
            .iter()
            .find(|t| t.state == TransferState::Running)?;
        let arrow = if running.direction == TransferDir::Download {
            "↓"
        } else {
            "↑"
        };
        let label = format!(
            "{arrow} {:.0}% · {}",
            running.progress() * 100.0,
            transfer_engine::format_speed(running.speed_bps)
        );
        let tip = format!("{} ({}) — click to inspect transfers", running.name, running.transport);
        let pill = div()
            .id("tb-transfer-pill")
            .h(theme::s(28.0))
            .px(theme::s(10.0))
            .rounded(theme::s(14.0))
            .bg(theme::accent_tint())
            .border_1()
            .border_color(theme::accent())
            .hover(|s| s.bg(theme::bg_elevated()))
            .active(|s| s.opacity(0.78))
            .tooltip(tooltip::tip(tip, None))
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(theme::s(5.0))
            .on_click(cx.listener(|ws, _, _, cx| {
                cx.stop_propagation();
                ws.transfers_open = !ws.transfers_open;
                if ws.transfers_open {
                    ws.transfers_anim_seq = ws.transfers_anim_seq.wrapping_add(1);
                }
                cx.notify();
            }))
            .child(
                div()
                    .whitespace_nowrap()
                    .font_family(theme::mono_font_family())
                    .text_size(theme::st(11.0))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(theme::accent_link())
                    .child(SharedString::from(label)),
            );
        Some(ui::maybe_animate(
            pill,
            "tb-xfer-live-pulse",
            Animation::new(Duration::from_millis(950))
                .repeat()
                .with_easing(gpui::pulsating_between(0.7, 1.0)),
            |p, d| p.opacity(d),
        ))
    }

    /// Toolbar waiting / muted notifications pill (shown only when sessions need input, or muted on macOS).
    fn render_titlebar_notify_pill(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let waiting_cnt = self.waiting_sessions_count();
        let muted = !self.settings.notify_on_waiting || !self.settings.notify_sound;
        if waiting_cnt == 0 && !(cfg!(target_os = "macos") && muted) {
            return None;
        }
        let tip = if waiting_cnt > 0 {
            format!("{waiting_cnt} session(s) waiting for input — click for Notification Settings · right-click to toggle sound")
        } else if !self.settings.notify_on_waiting {
            "Notifications muted — click for Settings · right-click to toggle sound".to_string()
        } else {
            "Alert sounds muted — click for Settings · right-click to unmute".to_string()
        };
        Some(
            div()
                .id("tb-notify-pill")
                .h(theme::s(28.0))
                .px(theme::s(9.0))
                .rounded(theme::s(14.0))
                .bg(if waiting_cnt > 0 {
                    theme::waiting_tint()
                } else {
                    theme::bg_surface()
                })
                .when(waiting_cnt > 0, |el| {
                    el.border_1().border_color(theme::waiting())
                })
                .when(waiting_cnt == 0 && theme::is_light_theme(), |el| el.shadow_sm())
                .hover(|s| s.bg(theme::bg_elevated()))
                .active(|s| s.opacity(0.78))
                .tooltip(tooltip::tip(tip, None))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap(theme::s(5.0))
                .on_click(cx.listener(|ws, _, _, cx| {
                    cx.stop_propagation();
                    ws.open_settings_window(Some(SettingsTab::Notifications), cx);
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|ws, _, _, cx| {
                        cx.stop_propagation();
                        ws.settings.notify_sound = !ws.settings.notify_sound;
                        let _ = settings::save_atomic(&ws.settings_path, &ws.settings);
                        let msg = if ws.settings.notify_sound {
                            "Alert sounds enabled"
                        } else {
                            "Alert sounds muted"
                        };
                        ws.show_toast(msg, false, cx);
                        cx.notify();
                    }),
                )
                .child(icons::icon(
                    icons::BELL,
                    13.0,
                    if waiting_cnt > 0 {
                        theme::waiting()
                    } else {
                        theme::ink_muted()
                    },
                ))
                .when(waiting_cnt > 0, |el| {
                    el.child(
                        div()
                            .whitespace_nowrap()
                            .text_size(theme::st(11.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme::waiting())
                            .child(SharedString::from(waiting_cnt.to_string())),
                    )
                })
                .into_any_element(),
        )
    }

    /// Returns the active single tab group slot when tabs should be hosted directly inside
    /// the unified 40px Apple Tahoe top bar (Safari Compact / Ghostty style) instead of
    /// stacking a redundant empty title bar above a separate tab strip.
    fn unified_tabs_slot(&self) -> Option<usize> {
        if self.view_mode != ViewMode::Terminal {
            return None;
        }
        let show_both = self.split_open && self.code_window.is_none();
        if show_both {
            return None;
        }
        let slot = self.visible_single_slot();
        if self.groups[slot].is_empty() {
            None
        } else {
            Some(slot)
        }
    }

    /// True macOS Tahoe Unified Tab & Toolbar (Safari Compact / Ghostty / HIG `toolbars.md`):
    /// - Leading (aligned over sidebar): sidebar toggle + live server badge
    /// - Center (fills space directly above terminal): live pill tabs + inline `+` + drag zone
    /// - Trailing: live status pills + compact search + grouped Browser/Split pill (zero duplicates)
    fn render_title_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_macos_chrome = cfg!(target_os = "macos") && !window.is_fullscreen();
        let window_active = window.is_window_active();
        let in_access = self.view_mode == ViewMode::Access;
        let in_settings = self.view_mode == ViewMode::Settings;
        let unified_slot = self.unified_tabs_slot();
        let show_sidebar_left = self.sidebar_open
            && !self.settings.sidebar_right
            && !matches!(self.view_mode, ViewMode::Arcade | ViewMode::Settings);
        let online_state = self.online_map.get(&self.active_server).copied();
        let active_srv = self.config.server_by_host(&self.active_server);
        let (_, conn_label, conn_state) =
            status_bar_server_badge(&self.active_server, active_srv, online_state);
        let srv_dot = match conn_state {
            ServerConnState::Connected => theme::ready(),
            ServerConnState::SshReady => theme::accent_link(),
            ServerConnState::Offline => theme::danger(),
            ServerConnState::Connecting | ServerConnState::None => theme::waiting(),
        };
        let search_shortcut = if cfg!(target_os = "macos") {
            "⇧⌘P"
        } else {
            "Ctrl+Shift+P"
        };
        let show_server_dot =
            self.view_mode == ViewMode::Terminal && !self.active_server.is_empty();
        let window_title = match self.view_mode {
            ViewMode::Settings => "Settings".to_string(),
            ViewMode::Access => "Access Control".to_string(),
            ViewMode::Arcade => "Arcade".to_string(),
            ViewMode::Terminal => {
                if self.active_server.is_empty() {
                    "Workspace".to_string()
                } else {
                    self.active_server.clone()
                }
            }
        };
        let title_tooltip = if show_server_dot {
            format!("{window_title} ({conn_label}) — click to switch server")
        } else {
            format!("{window_title} — click to open Spotlight")
        };

        let main_slot = if self.split_open && self.code_window.is_none() {
            self.active_group
        } else {
            self.visible_single_slot()
        };
        let active_cs = self.groups[main_slot].active_split();
        let pending_here = self.pending_split.is_some_and(|p| p.slot == main_slot);
        let split_active = !in_access && (active_cs.is_some() || pending_here || self.split_open);
        let split_icon = match &active_cs {
            Some((_, _, l)) if l.root.root_orientation() == SplitOrientation::Vertical => {
                icons::SPLIT_VERTICAL
            }
            _ => icons::SPLIT_HORIZONTAL,
        };
        let split_tip = if let Some((_, idxs, _)) = &active_cs {
            format!(
                "Split View ({}/{} panes · Add · 2×2 Grid · Equalize · Separate)",
                idxs.len(),
                MAX_SPLIT_PANES
            )
        } else if pending_here {
            "Cancel Split View".to_string()
        } else {
            "Split View (up to 4 panes)".to_string()
        };
        let browser_active = self.browser_window.is_some();
        let server_offline = conn_state == ServerConnState::Offline;
        let sidebar_w = theme::sf(self.settings.sidebar_width)
            .clamp(110.0, 520.0)
            .round();
        let leading_pad_px = if is_macos_chrome { 78.0 } else { theme::sf(12.0) };
        let bar_gap_px = theme::sf(8.0);
        let leading_min_w = if show_sidebar_left && unified_slot.is_some() {
            (sidebar_w + 10.0 - leading_pad_px - bar_gap_px).max(theme::sf(100.0))
        } else {
            0.0
        };

        let center_el: AnyElement = if let Some(slot) = unified_slot {
            let tab_elements = self.render_group_tab_items(slot, true, cx);
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .items_center()
                .gap(theme::s(4.0))
                .overflow_hidden()
                .child(
                    div()
                        .id(SharedString::from(format!("unified-tabs-scroll-{slot}")))
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .items_center()
                        .gap(theme::s(4.0))
                        .overflow_x_scroll()
                        .children(tab_elements)
                        // Remaining empty bar space: drag window on macOS + drop target for tabs/sessions
                        .child(
                            div()
                                .id(SharedString::from(format!("tab-trail-{slot}")))
                                .flex_1()
                                .min_w(theme::s(20.0))
                                .h_full()
                                .when(cfg!(target_os = "macos"), |el| {
                                    el.window_control_area(WindowControlArea::Drag)
                                        .on_mouse_down(MouseButton::Left, |ev, window, _| {
                                            if ev.click_count == 2 {
                                                window.titlebar_double_click();
                                            }
                                        })
                                })
                                .drag_over::<DragTab>(|s, _, _, _| s.bg(theme::bg_elevated()))
                                .on_drop(cx.listener(move |ws, dragged: &DragTab, w, cx| {
                                    cx.stop_propagation();
                                    ws.split_drag_active = false;
                                    ws.move_tab(dragged.from_group, dragged.tab_idx, slot, None, w, cx);
                                }))
                                .drag_over::<DragSession>(|s, _, _, _| s.bg(theme::bg_elevated()))
                                .on_drop(cx.listener(move |ws, dragged: &DragSession, w, cx| {
                                    cx.stop_propagation();
                                    ws.split_drag_active = false;
                                    if let Some(sess) = ws
                                        .sessions_by_server
                                        .get(&dragged.server_host)
                                        .and_then(|l| l.iter().find(|s| s.id == dragged.session_id))
                                        .cloned()
                                    {
                                        ws.open_session_tab_into_slot(
                                            &dragged.server_host,
                                            sess,
                                            slot,
                                            cx,
                                        );
                                        if let Some(tab) = ws.groups[slot].active_tab() {
                                            tab.focus(w, cx);
                                        }
                                    }
                                }))
                                .drag_over::<DragFile>(|s, _, _, _| s.bg(theme::bg_elevated()))
                                .on_drop(cx.listener(move |ws, dragged: &DragFile, w, cx| {
                                    cx.stop_propagation();
                                    ws.split_drag_active = false;
                                    ws.open_file_into_slot(
                                        &dragged.server_host,
                                        dragged.path.clone(),
                                        slot,
                                        Some(w),
                                        cx,
                                    );
                                })),
                        ),
                )
                .when(!self.config.servers.is_empty() && !server_offline, |row| {
                    row.child(
                        div()
                            .id(SharedString::from(format!("tab-add-{slot}")))
                            .w(theme::s(26.0))
                            .h(theme::s(26.0))
                            .rounded(theme::s(7.0))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(theme::bg_elevated()))
                            .active(|s| s.opacity(0.75))
                            .tooltip(tooltip::tip("New Session", Some("Ctrl+Shift+N")))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|ws, _, window, cx| {
                                    cx.stop_propagation();
                                    ws.open_new_session_modal(window, cx);
                                }),
                            )
                            .child(icons::icon(icons::ADD, 13.5, theme::ink_secondary())),
                    )
                })
                .into_any_element()
        } else {
            div()
                .flex_1()
                .h_full()
                .min_w(theme::s(16.0))
                .when(cfg!(target_os = "macos"), |el| {
                    el.window_control_area(WindowControlArea::Drag)
                        .on_mouse_down(MouseButton::Left, |ev, window, _| {
                            if ev.click_count == 2 {
                                window.titlebar_double_click();
                            }
                        })
                })
                .into_any_element()
        };

        div()
            .id("ws-titlebar")
            .relative()
            .h(theme::s(if cfg!(target_os = "macos") { 38.0 } else { 40.0 }))
            .pl(if is_macos_chrome {
                px(78.0)
            } else {
                theme::s(12.0)
            })
            .pr(theme::s(12.0))
            .bg(theme::bg_titlebar_vibrant())
            .when(!window_active, |el| el.opacity(0.62))
            .flex()
            .items_center()
            .justify_between()
            .gap(theme::s(8.0))
            .overflow_hidden()
            .when(
                !self.settings.reduced_motion
                    && !theme::reduced_motion()
                    && self.chameleon_wash.value < 0.99,
                |el| el.child(motion::render_chameleon_wash(self.chameleon_wash.value, theme::accent())),
            )
            // Leading edge: sidebar toggle + subtle server status dot & title (aligned over sidebar)
            .child(
                div()
                    .flex_shrink_0()
                    .when(leading_min_w > 0.0, |el| el.min_w(px(leading_min_w.min(theme::sf(260.0)))))
                    .max_w(theme::s(280.0))
                    .flex()
                    .items_center()
                    .gap(theme::s(6.0))
                    .overflow_hidden()
                    .when(!in_settings, |row| {
                        row.child(titlebar_icon_btn(
                            "tb-toggle-sidebar",
                            "Toggle Sidebar",
                            Some("Ctrl+Shift+B"),
                            if self.settings.sidebar_right {
                                if self.sidebar_open {
                                    icons::LAYOUT_SIDEBAR_RIGHT
                                } else {
                                    icons::LAYOUT_SIDEBAR_RIGHT_OFF
                                }
                            } else if self.sidebar_open {
                                icons::LAYOUT_SIDEBAR_LEFT
                            } else {
                                icons::LAYOUT_SIDEBAR_LEFT_OFF
                            },
                            false,
                            cx.listener(|ws, _, _, cx| ws.toggle_sidebar(cx)),
                        ))
                    })
                    .child(
                        div()
                            .id("tb-node-title")
                            .min_w_0()
                            .overflow_hidden()
                            .px(theme::s(6.0))
                            .py(theme::s(4.0))
                            .rounded(theme::s(7.0))
                            .when(!in_settings, |el| {
                                el.hover(|s| s.bg(theme::bg_elevated()))
                                    .active(|s| s.opacity(0.75))
                                    .tooltip(tooltip::tip(title_tooltip, Some(search_shortcut)))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|ws, _, window, cx| {
                                        cx.stop_propagation();
                                        ws.open_palette(window, cx);
                                    }))
                            })
                            .flex()
                            .items_center()
                            .gap(theme::s(6.0))
                            .when(show_server_dot, |el| {
                                el.child(
                                    div()
                                        .w(theme::s(6.5))
                                        .h(theme::s(6.5))
                                        .rounded_full()
                                        .flex_shrink_0()
                                        .bg(srv_dot),
                                )
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(theme::st(13.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme::ink_bright())
                                    .child(SharedString::from(window_title)),
                            ),
                    ),
            )
            // Center: live pill tabs (when in single-group workspace) OR open drag region
            .child(center_el)
            // Trailing edge: hidden when Settings is active so workspace chrome never leaks above Settings
            .when(!in_settings, |bar| {
                bar.child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(theme::s(6.0))
                        .when_some(self.render_titlebar_transfer_pill(cx), |el, pill| {
                            el.child(pill)
                        })
                        .when_some(self.render_titlebar_update_pill(cx), |el, pill| {
                            el.child(pill)
                        })
                        .when_some(self.render_titlebar_notify_pill(cx), |el, pill| {
                            el.child(pill)
                        })
                        // Quiet compact Search trigger (shortcut lives in tooltip — zero wasted width)
                        .child(
                            div()
                                .id("tb-search-trigger")
                                .h(theme::s(28.0))
                                .px(theme::s(9.0))
                                .rounded_full()
                                .bg(theme::bg_surface())
                                .when(theme::is_light_theme(), |el| el.shadow_sm())
                                .hover(|s| s.bg(theme::bg_elevated()))
                                .active(|s| s.opacity(0.78))
                                .tooltip(tooltip::tip(
                                    "Search servers, sessions, files & commands",
                                    Some(search_shortcut),
                                ))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap(theme::s(5.0))
                                .on_click(cx.listener(|ws, _, window, cx| {
                                    cx.stop_propagation();
                                    ws.open_palette(window, cx);
                                }))
                                .child(icons::icon(icons::SEARCH, 12.5, theme::ink_muted()))
                                .child(
                                    div()
                                        .whitespace_nowrap()
                                        .text_size(theme::st(12.0))
                                        .text_color(theme::ink_secondary())
                                        .child("Search"),
                                ),
                        )
                        // Active popped-out Files window pill (only visible when detached)
                        .when(self.code_window.is_some(), |el| {
                            el.child(
                                div()
                                    .id("tb-code-win-pill")
                                    .h(theme::s(28.0))
                                    .px(theme::s(10.0))
                                    .rounded_full()
                                    .bg(theme::bg_list_active())
                                    .hover(|s| s.bg(theme::bg_elevated()))
                                    .active(|s| s.opacity(0.75))
                                    .tooltip(tooltip::tip(
                                        if cfg!(target_os = "macos") {
                                            "Focus Pop-Out File View Window (⇧⌘O to dock)"
                                        } else {
                                            "Focus Pop-Out File View Window (Ctrl+Shift+O to dock)"
                                        },
                                        Some("Ctrl+Shift+O"),
                                    ))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap(theme::s(5.0))
                                    .text_size(theme::st(11.5))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(theme::accent_link())
                                    .on_click(cx.listener(|ws, _, _, cx| {
                                        cx.stop_propagation();
                                        ws.focus_code_window(cx);
                                    }))
                                    .child(icons::icon(icons::OPEN_EXTERNAL, 13.0, theme::accent_link()))
                                    .child("Files"),
                            )
                        })
                        // Borderless grouped icon cluster (Browser + Split — single source of truth)
                        .child(
                            div()
                                .h(theme::s(28.0))
                                .px(theme::s(3.0))
                                .rounded_full()
                                .bg(theme::bg_surface())
                                .when(theme::is_light_theme(), |el| el.shadow_sm())
                                .flex()
                                .items_center()
                                .gap(theme::s(2.0))
                                .child(
                                    div()
                                        .id("tb-browser-win")
                                        .w(theme::s(26.0))
                                        .h(theme::s(22.0))
                                        .rounded_full()
                                        .when(browser_active, |el| el.bg(theme::bg_list_active()))
                                        .hover(|s| s.bg(theme::bg_elevated()))
                                        .active(|s| s.opacity(0.75))
                                        .tooltip(tooltip::tip(
                                            if browser_active {
                                                "Focus Remote Browser Window"
                                            } else {
                                                "Open Remote Browser (Live Chrome + /browser)"
                                            },
                                            Some("Ctrl+Shift+U"),
                                        ))
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .on_click(cx.listener(move |ws, _, _, cx| {
                                            cx.stop_propagation();
                                            if ws.browser_window.is_some() {
                                                ws.focus_browser_window(cx);
                                            } else {
                                                ws.open_browser_window(None, cx);
                                            }
                                        }))
                                        .child(icons::icon(
                                            icons::GLOBE,
                                            14.0,
                                            if browser_active {
                                                theme::accent_link()
                                            } else {
                                                theme::ink_secondary()
                                            },
                                        )),
                                )
                                .child(
                                    div()
                                        .w(px(1.0))
                                        .h(theme::s(14.0))
                                        .bg(theme::border_subtle()),
                                )
                                .child(
                                    div()
                                        .id("tb-toggle-split")
                                        .w(theme::s(26.0))
                                        .h(theme::s(22.0))
                                        .rounded_full()
                                        .when(split_active, |el| el.bg(theme::bg_list_active()))
                                        .hover(|s| s.bg(theme::bg_elevated()))
                                        .active(|s| s.opacity(0.75))
                                        .tooltip(tooltip::tip(split_tip, Some("Ctrl+\\")))
                                        .drag_over::<DragTab>(|s, _, _, _| {
                                            s.bg(theme::bg_list_active())
                                                .border_1()
                                                .border_color(theme::accent())
                                        })
                                        .drag_over::<DragSession>(|s, _, _, _| {
                                            s.bg(theme::bg_list_active())
                                                .border_1()
                                                .border_color(theme::accent())
                                        })
                                        .drag_over::<DragFile>(|s, _, _, _| {
                                            s.bg(theme::bg_list_active())
                                                .border_1()
                                                .border_color(theme::accent())
                                        })
                                        .on_drop(cx.listener(move |ws, dragged: &DragTab, w, cx| {
                                            cx.stop_propagation();
                                            ws.split_drag_active = false;
                                            ws.split_tab_with_active(
                                                dragged.from_group,
                                                dragged.tab_idx,
                                                main_slot,
                                                SplitSide::Second,
                                                SplitOrientation::Horizontal,
                                                Some(w),
                                                cx,
                                            );
                                        }))
                                        .on_drop(cx.listener(
                                            move |ws, dragged: &DragSession, w, cx| {
                                                cx.stop_propagation();
                                                ws.split_drag_active = false;
                                                if let Some(sess) = ws
                                                    .sessions_by_server
                                                    .get(&dragged.server_host)
                                                    .and_then(|l| {
                                                        l.iter()
                                                            .find(|s| s.id == dragged.session_id)
                                                    })
                                                    .cloned()
                                                {
                                                    ws.open_session_in_chrome_split(
                                                        &dragged.server_host,
                                                        sess,
                                                        main_slot,
                                                        SplitSide::Second,
                                                        SplitOrientation::Horizontal,
                                                        Some(w),
                                                        cx,
                                                    );
                                                }
                                            },
                                        ))
                                        .on_drop(cx.listener(
                                            move |ws, dragged: &DragFile, w, cx| {
                                                cx.stop_propagation();
                                                ws.split_drag_active = false;
                                                ws.open_file_in_chrome_split(
                                                    &dragged.server_host,
                                                    dragged.path.clone(),
                                                    main_slot,
                                                    SplitSide::Second,
                                                    SplitOrientation::Horizontal,
                                                    Some(w),
                                                    cx,
                                                );
                                            },
                                        ))
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .on_click(cx.listener(move |ws, ev: &gpui::ClickEvent, window, cx| {
                                            cx.stop_propagation();
                                            ws.set_view_mode(ViewMode::Terminal, Some(window), cx);
                                            if let Some((sid, _, _)) =
                                                ws.groups[main_slot].active_split()
                                            {
                                                ws.show_split_view_menu(
                                                    main_slot,
                                                    sid,
                                                    ev.position(),
                                                    window,
                                                    cx,
                                                );
                                            } else {
                                                ws.start_or_toggle_chrome_split(
                                                    main_slot,
                                                    false,
                                                    Some(window),
                                                    cx,
                                                );
                                            }
                                        }))
                                        .on_mouse_down(
                                            MouseButton::Right,
                                            cx.listener(move |ws, ev: &gpui::MouseDownEvent, window, cx| {
                                                cx.stop_propagation();
                                                ws.set_view_mode(ViewMode::Terminal, Some(window), cx);
                                                if let Some((sid, _, _)) =
                                                    ws.groups[main_slot].active_split()
                                                {
                                                    ws.show_split_view_menu(
                                                        main_slot,
                                                        sid,
                                                        ev.position,
                                                        window,
                                                        cx,
                                                    );
                                                } else if let Some(tid) =
                                                    ws.groups[main_slot].active_tab().map(|t| t.id)
                                                {
                                                    ws.show_pane_header_menu(
                                                        main_slot,
                                                        tid,
                                                        ev.position,
                                                        window,
                                                        cx,
                                                    );
                                                }
                                            }),
                                        )
                                        .child(icons::icon(
                                            split_icon,
                                            14.0,
                                            if split_active {
                                                theme::accent_link()
                                            } else {
                                                theme::ink_secondary()
                                            },
                                        )),
                                ),
                        )
                        // Prominent primary CTA ONLY when tabs aren't already hosting the inline `+` button
                        .when(
                            unified_slot.is_none()
                                && !self.config.servers.is_empty()
                                && !server_offline,
                            |el| {
                                el.child(
                                    div()
                                        .id("tb-new-session")
                                        .ml(theme::s(2.0))
                                        .h(theme::s(28.0))
                                        .px(theme::s(12.0))
                                        .rounded_full()
                                        .bg(theme::btn_primary_bg())
                                        .hover(|s| s.bg(theme::btn_primary_hover()))
                                        .active(|s| s.opacity(0.8))
                                        .tooltip(tooltip::tip("New Session", Some("Ctrl+Shift+N")))
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .gap(theme::s(5.0))
                                        .on_click(cx.listener(|ws, _, window, cx| {
                                            cx.stop_propagation();
                                            ws.open_new_session_modal(window, cx);
                                        }))
                                        .child(icons::icon(
                                            icons::ADD,
                                            13.0,
                                            theme::btn_primary_fg(),
                                        ))
                                        .child(
                                            div()
                                                .whitespace_nowrap()
                                                .text_size(theme::st(12.0))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(theme::btn_primary_fg())
                                                .child("New Session"),
                                        ),
                                )
                            },
                        ),
                )
            })
    }

    /// Authentic macOS Source-List Primary Navigation Rows (Workspace & Access Control only).
    /// Arcade lives in the View menu and Command Palette so the primary working sidebar stays focused.
    fn render_sidebar_mode_strip(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let in_work = self.view_mode == ViewMode::Terminal;
        let in_access = self.view_mode == ViewMode::Access;
        let waiting_cnt = self.waiting_sessions_count();
        let grants_cnt = self
            .grants_by_server
            .get(&self.active_server)
            .map(|g| g.len())
            .unwrap_or(0);

        let make_row = |id: &'static str,
                        label: &'static str,
                        icon_path: &'static str,
                        active: bool,
                        badge: Option<usize>,
                        on_click: Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)>| {
            div()
                .id(id)
                .w_full()
                .h(theme::s(30.0))
                .px(theme::s(10.0))
                .rounded(theme::s(8.0))
                .overflow_hidden()
                .when(active, |el| el.bg(theme::bg_list_active()))
                .when(!active, |el| el.hover(|s| s.bg(theme::bg_elevated())))
                .active(|s| s.opacity(0.78))
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_between()
                .gap(theme::s(8.0))
                .on_click(move |ev, w, cx| {
                    cx.stop_propagation();
                    on_click(ev, w, cx);
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .gap(theme::s(9.0))
                        .child(icons::icon(icon_path, 14.5, theme::accent_link()))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(theme::st(13.0))
                                .font_weight(if active {
                                    gpui::FontWeight::SEMIBOLD
                                } else {
                                    gpui::FontWeight::NORMAL
                                })
                                .text_color(if active {
                                    theme::ink_bright()
                                } else {
                                    theme::ink_primary()
                                })
                                .child(label),
                        ),
                )
                .when_some(badge, |el, n| {
                    el.child(
                        div()
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .text_size(theme::st(11.5))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(theme::ink_muted())
                            .child(SharedString::from(n.to_string())),
                    )
                })
        };

        div()
            .id("sidebar-nav-drag")
            .px(theme::s(8.0))
            .pt(theme::s(10.0))
            .pb(theme::s(8.0))
            .border_b_1()
            .border_color(theme::border_subtle())
            .on_drag(DragSidebar, |_, _, _, cx| {
                cx.new(|_| DragGhost {
                    icon: icons::FILES,
                    label: "Sidebar".into(),
                })
            })
            .flex()
            .flex_col()
            .gap(theme::s(2.0))
            .child(make_row(
                "sb-nav-work",
                "Workspace",
                icons::TERMINAL,
                in_work,
                (waiting_cnt > 0).then_some(waiting_cnt),
                Box::new(cx.listener(|ws, _, window, cx| {
                    ws.set_view_mode(ViewMode::Terminal, Some(window), cx);
                })),
            ))
            .child(make_row(
                "sb-nav-access",
                "Access Control",
                icons::SHIELD,
                in_access,
                (grants_cnt > 0).then_some(grants_cnt),
                Box::new(cx.listener(|ws, _, window, cx| {
                    if ws.view_mode == ViewMode::Access {
                        ws.set_view_mode(ViewMode::Terminal, Some(window), cx);
                    } else {
                        ws.access_server = ws.active_server.clone();
                        ws.refresh_grants(ws.access_server.clone(), cx);
                        ws.set_view_mode(ViewMode::Access, Some(window), cx);
                    }
                })),
            ))
    }

    /// Quiet Settings trigger opening the dedicated macOS Settings window (⌘, / Ctrl+,).
    fn render_sidebar_settings_footer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let in_settings = self.settings_window.is_some() || self.view_mode == ViewMode::Settings;
        let shortcut_hint = if cfg!(target_os = "macos") {
            "⌘,"
        } else {
            "Ctrl+,"
        };
        div()
            .flex_shrink_0()
            .px(theme::s(8.0))
            .py(theme::s(8.0))
            .border_t_1()
            .border_color(theme::border_subtle())
            .child(
                div()
                    .id("sb-nav-settings")
                    .w_full()
                    .h(theme::s(30.0))
                    .px(theme::s(10.0))
                    .rounded(theme::s(8.0))
                    .overflow_hidden()
                    .when(in_settings, |el| el.bg(theme::bg_list_active()))
                    .when(!in_settings, |el| el.hover(|s| s.bg(theme::bg_elevated())))
                    .active(|s| s.opacity(0.78))
                    .tooltip(tooltip::tip("Open Settings Window", Some(shortcut_hint)))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(theme::s(8.0))
                    .on_click(cx.listener(|ws, _, _, cx| {
                        cx.stop_propagation();
                        ws.open_settings_window(None, cx);
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .gap(theme::s(9.0))
                            .child(icons::icon(
                                icons::SETTINGS_GEAR,
                                14.0,
                                if in_settings {
                                    theme::accent_link()
                                } else {
                                    theme::ink_secondary()
                                },
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(theme::st(13.0))
                                    .font_weight(if in_settings {
                                        gpui::FontWeight::SEMIBOLD
                                    } else {
                                        gpui::FontWeight::NORMAL
                                    })
                                    .text_color(if in_settings {
                                        theme::ink_bright()
                                    } else {
                                        theme::ink_primary()
                                    })
                                    .child("Settings"),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .font_family(theme::mono_font_family())
                            .text_size(theme::st(10.5))
                            .text_color(theme::ink_muted())
                            .child(shortcut_hint),
                    ),
            )
    }

    fn render_single_tab_chip(
        &self,
        slot: usize,
        idx: usize,
        in_split_capsule: bool,
        split_focused: bool,
        unified_pill: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let group = &self.groups[slot];
        let tab = &group.tabs[idx];
        let is_focused_group = self.active_group == slot;
        let is_active = group.active_idx == Some(idx);
        let tab_seq = self.tab_anim_seqs[slot];
        let ws_drag = cx.entity().clone();

        let (tab_icon, tab_icon_color, dot, title) = match &tab.kind {
            TabKind::Terminal {
                session_id,
                pane,
                fallback_title,
                ..
            } => {
                // Avoid calling `pane.read(cx)` on inactive tabs so background WS frames
                // never register hidden panes in GPUI's window invalidator set.
                let live_sess = self
                    .sessions_by_server
                    .get(&tab.server_host)
                    .and_then(|list| list.iter().find(|s| s.id == *session_id));
                let (exited, waiting, title, agent_id) = if let Some(s) = live_sess {
                    (s.exited, s.waiting, s.display_title(), s.agent.clone())
                } else if is_active || split_focused {
                    let p = pane.read(cx);
                    (
                        p.exited,
                        p.session.waiting,
                        p.session.display_title(),
                        p.session.agent.clone(),
                    )
                } else {
                    (false, false, fallback_title.clone(), String::new())
                };
                // Only show a trailing status dot when attention/exited is needed; avoid icon+dot clutter on healthy tabs.
                let dot = if exited {
                    Some(theme::ink_muted())
                } else if waiting {
                    Some(theme::waiting())
                } else {
                    None
                };
                let (_, brand_fg) = theme::agent_semantic_colors(&agent_id);
                (icons::agent_icon(&agent_id), Some(brand_fg), dot, title)
            }
            TabKind::Editor {
                path,
                pane,
                tab_flags,
            } => {
                let (dirty, has_diff, fname) = if is_active || split_focused {
                    let ed = pane.read(cx);
                    (
                        ed.dirty,
                        ed.added_count + ed.modified_count + ed.deleted_count > 0,
                        ed.file_name(),
                    )
                } else {
                    let f = tab_flags.load(Ordering::Relaxed);
                    (
                        (f & editor_pane::TAB_FLAG_DIRTY) != 0,
                        (f & editor_pane::TAB_FLAG_HAS_DIFF) != 0,
                        path.rsplit('/').next().unwrap_or(path).to_string(),
                    )
                };
                let dot = if dirty {
                    Some(theme::waiting())
                } else if has_diff {
                    Some(theme::diff_added_bar())
                } else {
                    None
                };
                (icons::FILE_CODE, None, dot, fname)
            }
        };
        let drag_title = title.clone();
        let tab_key = (slot, idx);
        let tab_hov_in = self.tab_hover.entering(&tab_key);
        let tab_hov_out = self.tab_hover.leaving(&tab_key);
        let tab_is_hovered = self.tab_hover.is_hovered(&tab_key);
        let pill_radius = if unified_pill && !in_split_capsule {
            theme::s(8.0)
        } else {
            px(0.0)
        };
        let tab_hov_bg = if is_active {
            None
        } else {
            theme::hover_backdrop(
                &format!("tab-hov-{slot}-{idx}"),
                tab_hov_in,
                tab_hov_out,
                if unified_pill {
                    theme::bg_elevated()
                } else {
                    theme::bg_canvas()
                },
                pill_radius,
            )
        };

        let mut chip = div()
            .id(SharedString::from(format!("tab-{slot}-{idx}")))
            .relative()
            .flex_shrink_0()
            .max_w(theme::s(if in_split_capsule { 160.0 } else { 232.0 }))
            .overflow_hidden();

        if unified_pill {
            chip = chip
                .when(in_split_capsule, |el| el.h_full())
                .when(!in_split_capsule, |el| el.h(theme::s(28.0)))
                .px(theme::s(if in_split_capsule { 8.0 } else { 10.0 }))
                .when(!in_split_capsule, |el| el.rounded(theme::s(8.0)))
                .when(is_active, |el| {
                    el.bg(if theme::is_light_theme() {
                        theme::bg_surface()
                    } else {
                        theme::bg_elevated()
                    })
                    .when(!in_split_capsule, |e| {
                        e.border_1()
                            .border_color(theme::glass_rim())
                            .when(theme::is_light_theme(), |l| l.shadow_sm())
                    })
                })
                .when(!is_active && in_split_capsule && split_focused, |el| {
                    el.bg(theme::bg_surface())
                });
        } else {
            chip = chip
                .h_full()
                .px(theme::s(if in_split_capsule { 9.0 } else { 11.0 }))
                .bg(if is_active {
                    theme::bg_canvas()
                } else if in_split_capsule && split_focused {
                    theme::bg_elevated()
                } else {
                    theme::bg_rail()
                })
                .when(!in_split_capsule, |el| {
                    el.border_r_1()
                        .when(!is_active, |e| e.border_b_1())
                        .border_color(theme::border_subtle())
                });
        }

        chip.on_hover(cx.listener(move |ws, &entered, _, cx| {
            if ws.tab_hover.set((slot, idx), entered) {
                cx.notify();
            }
        }))
        .when_some(tab_hov_bg, |el, b| el.child(b))
        .when(!unified_pill && !is_active && !in_split_capsule, |el| {
            el.when_some(tab_hov_in, |el, hseq| {
                el.child(ui::maybe_animate(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .h(px(1.5))
                        .bg(theme::border_strong()),
                    SharedString::from(format!("tab-htop-{slot}-{idx}-{hseq}")),
                    Animation::new(Duration::from_millis(160))
                        .with_easing(theme::ease_out_cubic),
                    |bar, d| bar.w(relative(0.2 + 0.8 * d)).opacity(0.65 * d),
                ))
            })
        })
        .drag_over::<DragTab>(|s, _, _, _| s.border_l_2().border_color(theme::accent()))
        .on_drag(
            DragTab {
                from_group: slot,
                tab_idx: idx,
                title: drag_title,
                icon: tab_icon,
            },
            move |d, _, _, cx| {
                ws_drag.update(cx, |ws, cx| {
                    ws.split_drag_active = true;
                    cx.notify();
                });
                let lbl = d.title.clone();
                let ic = d.icon;
                cx.new(|_| DragGhost {
                    icon: ic,
                    label: lbl,
                })
            },
        )
        .on_drop(cx.listener(move |ws, dragged: &DragTab, w, cx| {
            cx.stop_propagation();
            ws.move_tab(dragged.from_group, dragged.tab_idx, slot, Some(idx), w, cx);
        }))
        .drag_over::<DragBlock>(|s, _, _, _| s.bg(theme::bg_list_active()))
        .on_drop(cx.listener(move |ws, dragged: &DragBlock, _, cx| {
            cx.stop_propagation();
            if dragged.from_slot != slot {
                ws.swap_blocks(cx);
            }
        }))
        .flex()
        .items_center()
        .gap(theme::s(6.0))
        .cursor_pointer()
        .on_click(cx.listener(move |ws, _, window, cx| {
            cx.stop_propagation();
            ws.activate_tab_in_group(slot, idx, Some(window), cx);
        }))
        .on_mouse_down(
            MouseButton::Middle,
            cx.listener(move |ws, _, window, cx| {
                cx.stop_propagation();
                ws.close_tab(slot, idx, Some(window), cx);
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |ws, ev: &gpui::MouseDownEvent, w, cx| {
                cx.stop_propagation();
                ws.show_tab_menu(slot, idx, ev.position, w, cx);
            }),
        )
        .when(!unified_pill && is_active, |el| {
            el.child(ui::maybe_animate(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .h(px(2.0))
                    .bg(if is_focused_group {
                        theme::accent()
                    } else {
                        theme::border_widget()
                    }),
                SharedString::from(format!("tab-bar-{slot}-{idx}-{tab_seq}")),
                Animation::new(Duration::from_millis(185)).with_easing(theme::ease_out_cubic),
                |bar, d| bar.w(relative(0.25 + 0.75 * d)).opacity(0.2 + 0.8 * d),
            ))
        })
        .child(icons::icon(
            tab_icon,
            13.0,
            tab_icon_color.unwrap_or_else(|| {
                if is_active && is_focused_group {
                    theme::accent_link()
                } else if is_active || (in_split_capsule && split_focused) {
                    theme::ink_primary()
                } else {
                    theme::ink_muted()
                }
            }),
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(theme::st(12.0))
                .font_weight(if is_active && unified_pill {
                    gpui::FontWeight::MEDIUM
                } else {
                    gpui::FontWeight::NORMAL
                })
                .text_color(if is_active || tab_is_hovered || (in_split_capsule && split_focused) {
                    theme::ink_bright()
                } else {
                    theme::ink_secondary()
                })
                .child(SharedString::from(title)),
        )
        .when_some(dot, |el, dot_color| {
            el.child(
                div()
                    .w(theme::s(6.0))
                    .h(theme::s(6.0))
                    .rounded_full()
                    .flex_shrink_0()
                    .bg(dot_color),
            )
        })
        .child(
            div()
                .flex_shrink_0()
                .ml(theme::s(1.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .id(SharedString::from(format!("tab-close-{slot}-{idx}")))
                        .w(theme::s(20.0))
                        .h(theme::s(20.0))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover(|s| s.bg(theme::bg_surface()))
                        .active(|s| s.opacity(0.75))
                        .tooltip(tooltip::tip("Close Tab", Some("Ctrl+Shift+W")))
                        .on_click(cx.listener(move |ws, _, window, cx| {
                            cx.stop_propagation();
                            ws.close_tab(slot, idx, Some(window), cx);
                        }))
                        .child(icons::icon(
                            icons::CLOSE,
                            10.5,
                            if is_active {
                                theme::ink_primary()
                            } else {
                                theme::ink_muted()
                            },
                        )),
                ),
        )
        .into_any_element()
    }

    fn render_pending_split_picker(
        &self,
        slot: usize,
        ps: PendingSplit,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut excluded_sids: HashSet<String> = HashSet::new();
        let mut seen_files: HashSet<(String, String)> = HashSet::new();
        if let Some(aidx) = self.groups[slot].index_of_tab_id(ps.anchor_tab_id) {
            let mut related = vec![aidx];
            if let Some(sid) = self.groups[slot].tabs[aidx].split_id {
                for i in self.groups[slot].split_indices(sid) {
                    if !related.contains(&i) {
                        related.push(i);
                    }
                }
            }
            for i in related {
                if let Some(t) = self.groups[slot].tabs.get(i) {
                    if let Some(s) = t.session_id() {
                        excluded_sids.insert(s.to_string());
                    }
                    if let Some(p) = t.editor_path() {
                        seen_files.insert((t.server_host.clone(), p.to_string()));
                    }
                }
            }
        }
        let host = self.active_server.clone();
        let mut sessions = self
            .sessions_by_server
            .get(&host)
            .cloned()
            .unwrap_or_default();
        if let Some(order) = self.settings.session_order.get(&host) {
            sidebar::sort_sessions_by_order(&mut sessions, order);
        }
        sessions.retain(|s| !excluded_sids.contains(&s.id));

        // Collect File View choices: open files first (including detached CodeWindow),
        // followed by files visible in the Explorer tree.
        struct PickerFile {
            host: String,
            path: String,
            name: String,
            sub: String,
            is_open: bool,
        }
        let mut files: Vec<PickerFile> = Vec::new();
        for group in &self.groups {
            for tab in &group.tabs {
                if let Some(path) = tab.editor_path() {
                    let key = (tab.server_host.clone(), path.to_string());
                    if seen_files.insert(key) {
                        let name = path.rsplit('/').next().unwrap_or(path).to_string();
                        files.push(PickerFile {
                            host: tab.server_host.clone(),
                            path: path.to_string(),
                            name,
                            sub: format!("Open in File View · {}", path),
                            is_open: true,
                        });
                    }
                }
            }
        }
        let file_host = if !self.file_tree.server_host.is_empty() {
            self.file_tree.server_host.clone()
        } else {
            host.clone()
        };
        if !file_host.is_empty() && self.clients.contains_key(&file_host) {
            for row in self.file_tree.visible_rows() {
                if files.len() >= 12 {
                    break;
                }
                if row.is_dir || row.is_empty_placeholder {
                    continue;
                }
                let key = (file_host.clone(), row.path.clone());
                if seen_files.insert(key) {
                    files.push(PickerFile {
                        host: file_host.clone(),
                        path: row.path,
                        name: row.name,
                        sub: row.parent_dir,
                        is_open: false,
                    });
                }
            }
        }

        let side = ps.side;
        let orient = ps.orientation;
        let anchor_tid = ps.anchor_tab_id;
        let replace_anchor = ps.replace_anchor;
        let heading = if replace_anchor {
            "Replace Split Pane"
        } else {
            "Open in Split View"
        };

        div()
            .id(SharedString::from(format!("split-picker-{slot}-{anchor_tid}")))
            .flex_1()
            .size_full()
            .min_w_0()
            .min_h_0()
            .bg(theme::bg_canvas())
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .p(theme::s(12.0))
            .drag_over::<DragTab>(|s, _, _, _| s.border_2().border_color(theme::accent()))
            .on_drop(cx.listener(move |ws, dragged: &DragTab, w, cx| {
                cx.stop_propagation();
                ws.split_drag_active = false;
                ws.split_tab_with_target(
                    dragged.from_group,
                    dragged.tab_idx,
                    slot,
                    Some(anchor_tid),
                    side,
                    orient,
                    replace_anchor,
                    Some(w),
                    cx,
                );
            }))
            .drag_over::<DragSession>(|s, _, _, _| s.border_2().border_color(theme::accent()))
            .on_drop(cx.listener(move |ws, dragged: &DragSession, w, cx| {
                cx.stop_propagation();
                ws.split_drag_active = false;
                if let Some(sess) = ws
                    .sessions_by_server
                    .get(&dragged.server_host)
                    .and_then(|l| l.iter().find(|s| s.id == dragged.session_id))
                    .cloned()
                {
                    ws.open_session_in_chrome_split_target(
                        &dragged.server_host,
                        sess,
                        slot,
                        Some(anchor_tid),
                        side,
                        orient,
                        replace_anchor,
                        Some(w),
                        cx,
                    );
                }
            }))
            .drag_over::<DragFile>(|s, _, _, _| s.border_2().border_color(theme::accent()))
            .on_drop(cx.listener(move |ws, dragged: &DragFile, w, cx| {
                cx.stop_propagation();
                ws.split_drag_active = false;
                ws.open_file_in_chrome_split_target(
                    &dragged.server_host,
                    dragged.path.clone(),
                    slot,
                    Some(anchor_tid),
                    side,
                    orient,
                    replace_anchor,
                    Some(w),
                    cx,
                );
            }))
            .child(
                div()
                    .w(theme::s(330.0))
                    .max_w_full()
                    .rounded(theme::s(10.0))
                    .bg(theme::bg_rail())
                    .border_1()
                    .border_color(theme::border_subtle())
                    .p(theme::s(12.0))
                    .flex()
                    .flex_col()
                    .gap(theme::s(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(theme::s(8.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(theme::s(7.0))
                                    .child(icons::icon(
                                        icons::SPLIT_HORIZONTAL,
                                        15.0,
                                        theme::accent_link(),
                                    ))
                                    .child(
                                        div()
                                            .text_size(theme::st(13.0))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(theme::ink_bright())
                                            .child(heading),
                                    ),
                            )
                            .child(
                                div()
                                    .id("split-picker-cancel")
                                    .w(theme::s(22.0))
                                    .h(theme::s(22.0))
                                    .rounded(theme::s(5.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(theme::bg_elevated()))
                                    .tooltip(tooltip::tip("Cancel Split View", Some("Esc")))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|ws, _, _, cx| {
                                            cx.stop_propagation();
                                            ws.pending_split = None;
                                            cx.notify();
                                        }),
                                    )
                                    .child(icons::icon(icons::CLOSE, 13.0, theme::ink_muted())),
                            ),
                    )
                    .child(
                        div()
                            .text_size(theme::st(11.0))
                            .text_color(theme::ink_muted())
                            .child(
                                "Pick a session or file below, click one in Explorer, or drag any tab/file here.",
                            ),
                    )
                    .when(!sessions.is_empty(), |card| {
                        card.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(theme::s(4.0))
                                .child(
                                    div()
                                        .text_size(theme::st(10.0))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(theme::ink_muted())
                                        .child("SESSIONS"),
                                )
                                .child(
                                    div()
                                        .id("split-picker-list")
                                        .max_h(theme::s(135.0))
                                        .overflow_y_scroll()
                                        .flex()
                                        .flex_col()
                                        .gap(theme::s(2.0))
                                        .children(sessions.into_iter().enumerate().map(|(i, s)| {
                                            let host_c = host.clone();
                                            let s_clone = s.clone();
                                            let dot = if s.exited {
                                                theme::ink_muted()
                                            } else if s.waiting {
                                                theme::waiting()
                                            } else {
                                                theme::ready()
                                            };
                                            let title = s.display_title();
                                            let sub = format!("{} · {}", s.agent, s.short_dir());
                                            div()
                                                .id(SharedString::from(format!("sp-pick-{i}")))
                                                .px(theme::s(8.0))
                                                .py(theme::s(5.0))
                                                .rounded(theme::s(6.0))
                                                .bg(theme::bg_canvas())
                                                .hover(|st| st.bg(theme::bg_elevated()))
                                                .cursor_pointer()
                                                .flex()
                                                .items_center()
                                                .gap(theme::s(7.0))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |ws, _, w, cx| {
                                                        cx.stop_propagation();
                                                        ws.open_session_in_chrome_split_target(
                                                            &host_c,
                                                            s_clone.clone(),
                                                            slot,
                                                            Some(anchor_tid),
                                                            side,
                                                            orient,
                                                            replace_anchor,
                                                            Some(w),
                                                            cx,
                                                        );
                                                    }),
                                                )
                                                .child(icons::icon(
                                                    icons::TERMINAL,
                                                    13.0,
                                                    theme::ink_secondary(),
                                                ))
                                                .child(
                                                    div()
                                                        .w(theme::s(6.0))
                                                        .h(theme::s(6.0))
                                                        .rounded(theme::s(3.0))
                                                        .flex_shrink_0()
                                                        .bg(dot),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .overflow_hidden()
                                                        .flex()
                                                        .flex_col()
                                                        .child(
                                                            div()
                                                                .whitespace_nowrap()
                                                                .overflow_hidden()
                                                                .text_size(theme::st(12.0))
                                                                .text_color(theme::ink_bright())
                                                                .child(SharedString::from(title)),
                                                        )
                                                        .child(
                                                            div()
                                                                .whitespace_nowrap()
                                                                .overflow_hidden()
                                                                .font_family(
                                                                    theme::mono_font_family(),
                                                                )
                                                                .text_size(theme::st(10.0))
                                                                .text_color(theme::ink_muted())
                                                                .child(SharedString::from(sub)),
                                                        ),
                                                )
                                        })),
                                ),
                        )
                    })
                    .when(!files.is_empty(), |card| {
                        card.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(theme::s(4.0))
                                .child(
                                    div()
                                        .text_size(theme::st(10.0))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(theme::ink_muted())
                                        .child("FILE VIEW"),
                                )
                                .child(
                                    div()
                                        .id("split-picker-files")
                                        .max_h(theme::s(135.0))
                                        .overflow_y_scroll()
                                        .flex()
                                        .flex_col()
                                        .gap(theme::s(2.0))
                                        .children(files.into_iter().enumerate().map(|(i, f)| {
                                            let f_host = f.host;
                                            let f_path = f.path;
                                            let (f_icon, f_color) =
                                                file_tree::file_icon_and_color(&f.name, false, false);
                                            div()
                                                .id(SharedString::from(format!("sp-file-{i}")))
                                                .px(theme::s(8.0))
                                                .py(theme::s(5.0))
                                                .rounded(theme::s(6.0))
                                                .bg(theme::bg_canvas())
                                                .hover(|st| st.bg(theme::bg_elevated()))
                                                .cursor_pointer()
                                                .flex()
                                                .items_center()
                                                .gap(theme::s(7.0))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |ws, _, w, cx| {
                                                        cx.stop_propagation();
                                                        ws.open_file_in_chrome_split_target(
                                                            &f_host,
                                                            f_path.clone(),
                                                            slot,
                                                            Some(anchor_tid),
                                                            side,
                                                            orient,
                                                            replace_anchor,
                                                            Some(w),
                                                            cx,
                                                        );
                                                    }),
                                                )
                                                .child(icons::icon(f_icon, 13.5, f_color))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .overflow_hidden()
                                                        .flex()
                                                        .flex_col()
                                                        .child(
                                                            div()
                                                                .whitespace_nowrap()
                                                                .overflow_hidden()
                                                                .text_size(theme::st(12.0))
                                                                .text_color(theme::ink_bright())
                                                                .child(SharedString::from(f.name)),
                                                        )
                                                        .child(
                                                            div()
                                                                .whitespace_nowrap()
                                                                .overflow_hidden()
                                                                .font_family(
                                                                    theme::mono_font_family(),
                                                                )
                                                                .text_size(theme::st(10.0))
                                                                .text_color(if f.is_open {
                                                                    theme::accent_link()
                                                                } else {
                                                                    theme::ink_muted()
                                                                })
                                                                .child(SharedString::from(f.sub)),
                                                        ),
                                                )
                                        })),
                                ),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme::s(6.0))
                            .child(
                                div()
                                    .id("split-picker-new")
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .h(theme::s(28.0))
                                    .px(theme::s(6.0))
                                    .rounded(theme::s(6.0))
                                    .bg(theme::btn_primary_bg())
                                    .hover(|s| s.bg(theme::btn_primary_hover()))
                                    .active(|s| s.opacity(0.8))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap(theme::s(6.0))
                                    .whitespace_nowrap()
                                    .text_size(theme::st(11.5))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(theme::btn_primary_fg())
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|ws, _, w, cx| {
                                            cx.stop_propagation();
                                            ws.open_new_session_modal(w, cx);
                                        }),
                                    )
                                    .child(icons::icon(icons::ADD, 13.0, theme::btn_primary_fg()))
                                    .child("New Session"),
                            )
                            .child(
                                div()
                                    .id("split-picker-browse-files")
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .h(theme::s(28.0))
                                    .px(theme::s(6.0))
                                    .rounded(theme::s(6.0))
                                    .bg(theme::bg_surface())
                                    .border_1()
                                    .border_color(theme::border_subtle())
                                    .hover(|s| {
                                        s.bg(theme::bg_elevated())
                                            .border_color(theme::border_strong())
                                    })
                                    .active(|s| s.opacity(0.8))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap(theme::s(6.0))
                                    .whitespace_nowrap()
                                    .text_size(theme::st(11.5))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(theme::ink_primary())
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|ws, _, _, cx| {
                                            cx.stop_propagation();
                                            ws.sidebar_open = true;
                                            ws.files_expanded = true;
                                            ws.settings.show_files_in_explorer = true;
                                            if ws.file_tree.root_path.is_empty() {
                                                let host = ws.active_server.clone();
                                                if !host.is_empty() {
                                                    ws.load_tree_root(&host, "~", cx);
                                                }
                                            }
                                            ws.show_toast(
                                                "Click or drag any file in Explorer to open it in Split View",
                                                false,
                                                cx,
                                            );
                                            cx.notify();
                                        }),
                                    )
                                    .child(icons::icon(
                                        icons::FILES,
                                        13.0,
                                        theme::accent_link(),
                                    ))
                                    .child("Browse Files"),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_chrome_split_drop_zones(&self, slot: usize, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let zones: [(&str, &str, SplitSide, SplitOrientation); 4] = [
            ("left", "Split Left", SplitSide::First, SplitOrientation::Horizontal),
            ("right", "Split Right", SplitSide::Second, SplitOrientation::Horizontal),
            ("top", "Split Top", SplitSide::First, SplitOrientation::Vertical),
            ("bottom", "Split Bottom", SplitSide::Second, SplitOrientation::Vertical),
        ];
        zones
            .into_iter()
            .map(|(tag, label, side, orientation)| {
                let mut z = div()
                    .id(SharedString::from(format!("chrome-drop-{slot}-{tag}")))
                    .absolute()
                    .overflow_hidden()
                    .p(theme::s(2.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme::s(8.0))
                    .m(theme::s(6.0))
                    .border_1()
                    .border_color(theme::border_strong())
                    .bg(theme::bg_rail())
                    .opacity(0.66)
                    .when(!self.settings.reduced_motion && !theme::reduced_motion(), |el| {
                        el.child(motion::render_cursor_glint(
                            0.5,
                            0.0,
                            theme::accent_link(),
                            theme::s(8.0),
                        ))
                    })
                    .drag_over::<DragTab>(|s, _, _, _| {
                        s.opacity(0.94)
                            .bg(theme::bg_list_active())
                            .border_2()
                            .border_color(theme::accent())
                    })
                    .drag_over::<DragSession>(|s, _, _, _| {
                        s.opacity(0.94)
                            .bg(theme::bg_list_active())
                            .border_2()
                            .border_color(theme::accent())
                    })
                    .drag_over::<DragFile>(|s, _, _, _| {
                        s.opacity(0.94)
                            .bg(theme::bg_list_active())
                            .border_2()
                            .border_color(theme::accent())
                    })
                    .on_drop(cx.listener(move |ws, dragged: &DragTab, w, cx| {
                        cx.stop_propagation();
                        ws.split_drag_active = false;
                        ws.split_tab_with_active(
                            dragged.from_group,
                            dragged.tab_idx,
                            slot,
                            side,
                            orientation,
                            Some(w),
                            cx,
                        );
                    }))
                    .on_drop(cx.listener(move |ws, dragged: &DragSession, w, cx| {
                        cx.stop_propagation();
                        ws.split_drag_active = false;
                        if let Some(sess) = ws
                            .sessions_by_server
                            .get(&dragged.server_host)
                            .and_then(|l| l.iter().find(|s| s.id == dragged.session_id))
                            .cloned()
                        {
                            ws.open_session_in_chrome_split(
                                &dragged.server_host,
                                sess,
                                slot,
                                side,
                                orientation,
                                Some(w),
                                cx,
                            );
                        }
                    }))
                    .on_drop(cx.listener(move |ws, dragged: &DragFile, w, cx| {
                        cx.stop_propagation();
                        ws.split_drag_active = false;
                        ws.open_file_in_chrome_split(
                            &dragged.server_host,
                            dragged.path.clone(),
                            slot,
                            side,
                            orientation,
                            Some(w),
                            cx,
                        );
                    }))
                    .child(
                        div()
                            .max_w_full()
                            .overflow_hidden()
                            .px(theme::s(10.0))
                            .py(theme::s(5.0))
                            .rounded(theme::s(8.0))
                            .bg(theme::bg_surface())
                            .border_1()
                            .border_color(theme::accent())
                            .flex()
                            .items_center()
                            .gap(theme::s(5.0))
                            .child(icons::icon(icons::ADD, 13.0, theme::accent_link()))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(theme::st(11.5))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme::ink_bright())
                                    .child(label),
                            ),
                    );
                z = match tag {
                    "left" => z.top_0().bottom_0().left_0().w(relative(0.24)),
                    "right" => z.top_0().bottom_0().right_0().w(relative(0.24)),
                    "top" => z
                        .top_0()
                        .left(relative(0.25))
                        .right(relative(0.25))
                        .h(relative(0.24)),
                    _ => z
                        .bottom_0()
                        .left(relative(0.25))
                        .right(relative(0.25))
                        .h(relative(0.24)),
                };
                ui::maybe_animate(
                    z,
                    SharedString::from(format!("chrome-drop-in-{slot}-{tag}")),
                    Animation::new(Duration::from_millis(130)).with_easing(theme::ease_apple_spring),
                    |el, d| el.opacity(0.15 + 0.51 * d),
                )
            })
            .collect()
    }

    /// Per-pane drag targets shown on every cell in a multi-pane Split View:
    /// edges split/move against this cell; center swaps (within split) or replaces this cell.
    fn render_pane_drop_zones(
        &self,
        slot: usize,
        tab_id: u64,
        leaf_count: usize,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let can_grow = leaf_count < MAX_SPLIT_PANES;
        let compact = leaf_count >= 3;
        let zones: [(&str, &str, SplitSide, SplitOrientation, bool); 5] = [
            (
                "left",
                if compact { "←" } else if can_grow { "Left" } else { "Move L" },
                SplitSide::First,
                SplitOrientation::Horizontal,
                false,
            ),
            (
                "right",
                if compact { "→" } else if can_grow { "Right" } else { "Move R" },
                SplitSide::Second,
                SplitOrientation::Horizontal,
                false,
            ),
            (
                "top",
                if compact { "↑" } else if can_grow { "Top" } else { "Move T" },
                SplitSide::First,
                SplitOrientation::Vertical,
                false,
            ),
            (
                "bottom",
                if compact { "↓" } else if can_grow { "Bottom" } else { "Move B" },
                SplitSide::Second,
                SplitOrientation::Vertical,
                false,
            ),
            (
                "center",
                if compact { "Swap" } else { "Swap / Replace" },
                SplitSide::Second,
                SplitOrientation::Horizontal,
                true,
            ),
        ];
        zones
            .into_iter()
            .map(|(tag, label, side, orientation, is_center)| {
                let mut z = div()
                    .id(SharedString::from(format!("pane-drop-{slot}-{tab_id}-{tag}")))
                    .absolute()
                    .overflow_hidden()
                    .p(theme::s(2.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme::s(6.0))
                    .m(theme::s(3.0))
                    .border_1()
                    .border_color(if is_center {
                        theme::border_subtle()
                    } else {
                        theme::border_strong()
                    })
                    .bg(theme::bg_rail())
                    .opacity(if is_center { 0.42 } else { 0.58 })
                    .when(
                        !is_center && !self.settings.reduced_motion && !theme::reduced_motion(),
                        |el| {
                            el.child(motion::render_cursor_glint(
                                0.5,
                                0.0,
                                theme::accent_link(),
                                theme::s(6.0),
                            ))
                        },
                    )
                    .drag_over::<DragTab>(|s, _, _, _| {
                        s.opacity(0.94)
                            .bg(theme::bg_list_active())
                            .border_2()
                            .border_color(theme::accent())
                    })
                    .drag_over::<DragSession>(|s, _, _, _| {
                        s.opacity(0.94)
                            .bg(theme::bg_list_active())
                            .border_2()
                            .border_color(theme::accent())
                    })
                    .drag_over::<DragFile>(|s, _, _, _| {
                        s.opacity(0.94)
                            .bg(theme::bg_list_active())
                            .border_2()
                            .border_color(theme::accent())
                    })
                    .on_drop(cx.listener(move |ws, dragged: &DragTab, w, cx| {
                        cx.stop_propagation();
                        ws.split_drag_active = false;
                        ws.split_tab_with_target(
                            dragged.from_group,
                            dragged.tab_idx,
                            slot,
                            Some(tab_id),
                            side,
                            orientation,
                            is_center,
                            Some(w),
                            cx,
                        );
                    }))
                    .on_drop(cx.listener(move |ws, dragged: &DragSession, w, cx| {
                        cx.stop_propagation();
                        ws.split_drag_active = false;
                        if let Some(sess) = ws
                            .sessions_by_server
                            .get(&dragged.server_host)
                            .and_then(|l| l.iter().find(|s| s.id == dragged.session_id))
                            .cloned()
                        {
                            ws.open_session_in_chrome_split_target(
                                &dragged.server_host,
                                sess,
                                slot,
                                Some(tab_id),
                                side,
                                orientation,
                                is_center,
                                Some(w),
                                cx,
                            );
                        }
                    }))
                    .on_drop(cx.listener(move |ws, dragged: &DragFile, w, cx| {
                        cx.stop_propagation();
                        ws.split_drag_active = false;
                        ws.open_file_in_chrome_split_target(
                            &dragged.server_host,
                            dragged.path.clone(),
                            slot,
                            Some(tab_id),
                            side,
                            orientation,
                            is_center,
                            Some(w),
                            cx,
                        );
                    }))
                    .child(
                        div()
                            .max_w_full()
                            .overflow_hidden()
                            .px(theme::s(7.0))
                            .py(theme::s(3.0))
                            .rounded(theme::s(6.0))
                            .bg(theme::bg_surface())
                            .border_1()
                            .border_color(theme::accent())
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(theme::st(10.5))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme::ink_bright())
                                    .child(label),
                            ),
                    );
                z = match tag {
                    "left" => z.top_0().bottom_0().left_0().w(relative(0.24)),
                    "right" => z.top_0().bottom_0().right_0().w(relative(0.24)),
                    "top" => z
                        .top_0()
                        .left(relative(0.24))
                        .right(relative(0.24))
                        .h(relative(0.24)),
                    "bottom" => z
                        .bottom_0()
                        .left(relative(0.24))
                        .right(relative(0.24))
                        .h(relative(0.24)),
                    _ => z
                        .top(relative(0.24))
                        .bottom(relative(0.24))
                        .left(relative(0.24))
                        .right(relative(0.24)),
                };
                let target_op = if is_center { 0.42 } else { 0.58 };
                ui::maybe_animate(
                    z,
                    SharedString::from(format!("pane-drop-in-{slot}-{tab_id}-{tag}")),
                    Animation::new(Duration::from_millis(130)).with_easing(theme::ease_apple_spring),
                    move |el, d| el.opacity(0.12 + (target_op - 0.12) * d),
                )
            })
            .collect()
    }

    /// Builds tab elements for a group (grouping multi-pane Split View tabs into one capsule),
    /// shared cleanly between the unified 40px Apple top bar and legacy 2-group side-by-side splits.
    fn render_group_tab_items(
        &self,
        slot: usize,
        unified_pill: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let group = &self.groups[slot];
        let active_idx = group.active_idx;
        let mut tab_elements: Vec<AnyElement> = Vec::new();
        let mut idx = 0;
        while idx < group.tabs.len() {
            if let Some(sid) = group.tabs[idx].split_id {
                let mut end = idx + 1;
                while end < group.tabs.len() && group.tabs[end].split_id == Some(sid) {
                    end += 1;
                }
                if end - idx >= 2 {
                    let group_active = active_idx.is_some_and(|a| a >= idx && a < end);
                    let mut capsule = div()
                        .id(SharedString::from(format!("split-pill-{slot}-{sid}")))
                        .h(theme::s(if unified_pill { 28.0 } else { 29.0 }))
                        .when(!unified_pill, |el| el.my(theme::s(3.0)).mx(theme::s(3.0)))
                        .flex_shrink_0()
                        .rounded(theme::s(8.0))
                        .overflow_hidden()
                        .border_1()
                        .border_color(if group_active && self.active_group == slot {
                            theme::accent()
                        } else if group_active {
                            theme::border_strong()
                        } else {
                            theme::border_subtle()
                        })
                        .bg(if group_active {
                            if unified_pill {
                                theme::bg_elevated()
                            } else {
                                theme::bg_canvas()
                            }
                        } else {
                            theme::bg_rail()
                        })
                        .flex()
                        .items_center();
                    for sub_i in idx..end {
                        if sub_i > idx {
                            capsule = capsule.child(
                                div()
                                    .w(px(1.0))
                                    .h(theme::s(15.0))
                                    .flex_shrink_0()
                                    .bg(theme::border_strong()),
                            );
                        }
                        capsule = capsule.child(self.render_single_tab_chip(
                            slot,
                            sub_i,
                            true,
                            group_active,
                            unified_pill,
                            cx,
                        ));
                    }
                    tab_elements.push(capsule.into_any_element());
                    idx = end;
                    continue;
                }
            }
            tab_elements.push(self.render_single_tab_chip(
                slot,
                idx,
                false,
                false,
                unified_pill,
                cx,
            ));
            idx += 1;
        }
        tab_elements
    }

    /// Compact 24px draggable header shown atop every pane in a multi-pane Split View:
    /// drag to swap/move pane, `- 11pt +` quick font size, gear for Per-Pane Settings, `×` close, RMB menu.
    fn render_split_pane_header(
        &self,
        slot: usize,
        tab_idx: usize,
        is_focused: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tab = &self.groups[slot].tabs[tab_idx];
        let tab_id = tab.id;
        let ws_drag = cx.entity().clone();
        let (pane_icon, icon_color, dot, title, pane_activity) = match &tab.kind {
            TabKind::Terminal {
                session_id,
                pane,
                fallback_title,
                ..
            } => {
                let p = pane.read(cx);
                let act_energy = p.activity_energy();
                let act_bars = p.activity_bars();
                let live = self
                    .sessions_by_server
                    .get(&tab.server_host)
                    .and_then(|l| l.iter().find(|s| s.id == *session_id));
                let (exited, waiting, title, agent) = if let Some(s) = live {
                    (s.exited, s.waiting, s.display_title(), s.agent.clone())
                } else {
                    (
                        p.exited,
                        p.session.waiting,
                        p.session.display_title(),
                        p.session.agent.clone(),
                    )
                };
                let title = if title.is_empty() {
                    fallback_title.clone()
                } else {
                    title
                };
                let dot = if exited {
                    theme::ink_muted()
                } else if waiting {
                    theme::waiting()
                } else {
                    theme::ready()
                };
                let (_, brand_fg) = theme::agent_semantic_colors(&agent);
                let act = (!exited && !waiting && act_energy > 0.04)
                    .then_some((act_bars, act_energy, brand_fg));
                (icons::agent_icon(&agent), brand_fg, dot, title, act)
            }
            TabKind::Editor { pane, .. } => {
                let ed = pane.read(cx);
                let name = ed.file_name();
                let (ic, col) = file_tree::file_icon_and_color(&name, false, false);
                let dot = if ed.dirty {
                    theme::waiting()
                } else {
                    theme::ready()
                };
                (ic, col, dot, name, None)
            }
        };
        let eff_pt = self.pane_effective_font_size(tab);
        let has_custom = self.pane_has_custom_settings(tab);
        let pt_label = if (eff_pt.fract()).abs() < 0.05 {
            format!("{:.0}pt", eff_pt)
        } else {
            format!("{:.1}pt", eff_pt)
        };
        let drag_title = title.clone();

        div()
            .id(SharedString::from(format!("sp-hdr-{slot}-{tab_id}")))
            .relative()
            .h(theme::s(25.0))
            .px(theme::s(6.0))
            .flex_shrink_0()
            .bg(if is_focused {
                theme::bg_elevated()
            } else {
                theme::bg_rail()
            })
            .border_b_1()
            .border_color(theme::border_subtle())
            .when(is_focused, |el| {
                el.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(2.0))
                        .bg(theme::accent()),
                )
            })
            .flex()
            .items_center()
            .justify_between()
            .gap(theme::s(4.0))
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |ws, ev: &gpui::MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    ws.show_pane_header_menu(slot, tab_id, ev.position, window, cx);
                }),
            )
            // Draggable handle + identity
            .child(
                div()
                    .id(SharedString::from(format!("sp-drag-{slot}-{tab_id}")))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(theme::s(5.0))
                    .overflow_hidden()
                    .cursor(CursorStyle::OpenHand)
                    .tooltip(tooltip::tip(
                        "Drag onto another pane to swap or re-split · Right-click for options",
                        None,
                    ))
                    .on_drag(
                        DragTab {
                            from_group: slot,
                            tab_idx,
                            title: drag_title,
                            icon: pane_icon,
                        },
                        move |d, _, _, cx| {
                            ws_drag.update(cx, |ws, cx| {
                                ws.split_drag_active = true;
                                cx.notify();
                            });
                            let lbl = d.title.clone();
                            let ic = d.icon;
                            cx.new(|_| DragGhost {
                                icon: ic,
                                label: lbl,
                            })
                        },
                    )
                    .child(
                        div()
                            .w(theme::s(5.5))
                            .h(theme::s(5.5))
                            .rounded_full()
                            .flex_shrink_0()
                            .bg(dot),
                    )
                    .child(icons::icon(pane_icon, 11.5, icon_color))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(theme::st(11.0))
                            .font_weight(if is_focused {
                                gpui::FontWeight::SEMIBOLD
                            } else {
                                gpui::FontWeight::NORMAL
                            })
                            .text_color(if is_focused {
                                theme::ink_bright()
                            } else {
                                theme::ink_secondary()
                            })
                            .child(SharedString::from(title)),
                    )
                    .when_some(
                        pane_activity.filter(|_| {
                            !self.settings.reduced_motion && !theme::reduced_motion()
                        }),
                        |row, (bars, energy, col)| {
                            row.child(motion::render_activity_bars(
                                bars,
                                energy,
                                theme::s(12.0),
                                theme::s(10.0),
                                col,
                            ))
                        },
                    ),
            )
            // Right controls: compact - 11pt + stepper, gear Pane Settings, close pane
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(theme::s(2.0))
                    .child(
                        div()
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .rounded(theme::s(5.0))
                            .bg(if has_custom {
                                theme::bg_list_active()
                            } else {
                                theme::bg_surface()
                            })
                            .border_1()
                            .border_color(if has_custom {
                                theme::accent()
                            } else {
                                theme::border_subtle()
                            })
                            .child(
                                div()
                                    .id(SharedString::from(format!("sp-fdec-{slot}-{tab_id}")))
                                    .w(theme::s(16.0))
                                    .h(theme::s(18.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(theme::bg_elevated()))
                                    .text_size(theme::st(11.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(theme::ink_secondary())
                                    .tooltip(tooltip::tip(
                                        "Smaller Text (−1 pt · Ctrl+Wheel Down)",
                                        None,
                                    ))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |ws, _, _, cx| {
                                            cx.stop_propagation();
                                            ws.adjust_pane_font_size(slot, tab_id, Some(-1.0), cx);
                                        }),
                                    )
                                    .child("−"),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("sp-fval-{slot}-{tab_id}")))
                                    .h(theme::s(18.0))
                                    .px(theme::s(4.0))
                                    .whitespace_nowrap()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(theme::bg_elevated()))
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(9.5))
                                    .text_color(if has_custom {
                                        theme::accent_link()
                                    } else {
                                        theme::ink_muted()
                                    })
                                    .tooltip(tooltip::tip(
                                        "Pane Settings (Font, Line Height, Cursor, Scroll)",
                                        None,
                                    ))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |ws, ev: &gpui::MouseDownEvent, w, cx| {
                                            cx.stop_propagation();
                                            ws.open_pane_settings_popover(
                                                slot,
                                                tab_id,
                                                ev.position,
                                                w,
                                                cx,
                                            );
                                        }),
                                    )
                                    .child(SharedString::from(pt_label)),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("sp-finc-{slot}-{tab_id}")))
                                    .w(theme::s(16.0))
                                    .h(theme::s(18.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(theme::bg_elevated()))
                                    .text_size(theme::st(11.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(theme::ink_secondary())
                                    .tooltip(tooltip::tip(
                                        "Larger Text (+1 pt · Ctrl+Wheel Up)",
                                        None,
                                    ))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |ws, _, _, cx| {
                                            cx.stop_propagation();
                                            ws.adjust_pane_font_size(slot, tab_id, Some(1.0), cx);
                                        }),
                                    )
                                    .child("+"),
                            ),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("sp-cfg-{slot}-{tab_id}")))
                            .w(theme::s(19.0))
                            .h(theme::s(19.0))
                            .rounded(theme::s(4.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(theme::bg_surface()))
                            .tooltip(tooltip::tip("Pane Settings (Independent)", None))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |ws, ev: &gpui::MouseDownEvent, w, cx| {
                                    cx.stop_propagation();
                                    ws.open_pane_settings_popover(slot, tab_id, ev.position, w, cx);
                                }),
                            )
                            .child(icons::icon(
                                icons::SETTINGS_GEAR,
                                11.5,
                                if has_custom {
                                    theme::accent_link()
                                } else {
                                    theme::ink_muted()
                                },
                            )),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("sp-cls-{slot}-{tab_id}")))
                            .w(theme::s(19.0))
                            .h(theme::s(19.0))
                            .rounded(theme::s(4.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(theme::danger_tint()))
                            .tooltip(tooltip::tip("Close Pane", None))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |ws, _, w, cx| {
                                    cx.stop_propagation();
                                    ws.close_tab_by_id(slot, tab_id, Some(w), cx);
                                }),
                            )
                            .child(icons::icon(icons::CLOSE, 11.0, theme::ink_muted())),
                    ),
            )
            .into_any_element()
    }

    /// Recursively renders a 2..=4 pane SplitNode binary tree with per-branch 60fps resize dividers,
    /// compact draggable pane headers, per-pane drop zones, and inline pending split picker support.
    #[allow(clippy::too_many_arguments)]
    fn render_split_node(
        &self,
        slot: usize,
        split_id: u64,
        node: &SplitNode,
        leaf_count: usize,
        pending_here: Option<PendingSplit>,
        show_drop_zones: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match node {
            SplitNode::Leaf(tab_id) => {
                let tab_id = *tab_id;
                let group = &self.groups[slot];
                let Some(tab_idx) = group.index_of_tab_id(tab_id) else {
                    return div().flex_1().into_any_element();
                };
                if let Some(ps) = pending_here.filter(|p| p.anchor_tab_id == tab_id && p.replace_anchor)
                {
                    let picker_el = self.render_pending_split_picker(slot, ps, cx);
                    return div()
                        .id(SharedString::from(format!("cs-rep-{slot}-{tab_id}")))
                        .relative()
                        .flex_1()
                        .size_full()
                        .min_w_0()
                        .min_h_0()
                        .overflow_hidden()
                        .border_1()
                        .border_color(theme::accent())
                        .child(picker_el)
                        .into_any_element();
                }

                let is_focused = self.active_group == slot && group.active_idx == Some(tab_idx);
                let header = self.render_split_pane_header(slot, tab_idx, is_focused, cx);
                let bc = self.render_tab_breadcrumbs(
                    &group.tabs[tab_idx],
                    &format!("{slot}-t{tab_id}"),
                    true,
                    cx,
                );
                let pane_el = group.tabs[tab_idx].into_pane_element();
                let beam_info = if !self.settings.reduced_motion && !theme::reduced_motion() {
                    group.tabs[tab_idx].terminal_pane().and_then(|p| {
                        let r = p.read(cx);
                        let e = r.activity_energy();
                        (!r.exited && e > 0.04).then(|| {
                            (
                                r.activity_phase() / std::f32::consts::TAU,
                                e,
                                theme::agent_semantic_colors(&r.session.agent).1,
                            )
                        })
                    })
                } else {
                    None
                };
                let leaf_el = div()
                    .id(SharedString::from(format!("cs-leaf-{slot}-{tab_id}")))
                    .relative()
                    .flex_1()
                    .size_full()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .border_1()
                    .border_color(if is_focused {
                        theme::accent()
                    } else {
                        theme::border_subtle()
                    })
                    .capture_any_mouse_down(cx.listener(move |ws, _, window, cx| {
                        if let Some(cur_idx) = ws.groups[slot].index_of_tab_id(tab_id) {
                            if ws.active_group != slot || ws.groups[slot].active_idx != Some(cur_idx)
                            {
                                ws.active_group = slot;
                                ws.groups[slot].active_idx = Some(cur_idx);
                                if let Some(tab) = ws.groups[slot].tabs.get(cur_idx) {
                                    tab.focus(window, cx);
                                }
                                ws.sync_explorer_to_session_tab(slot, cur_idx, cx);
                                ws.sync_dir_activity_watch(cx);
                                cx.notify();
                            }
                        }
                    }))
                    .child(header)
                    .when_some(bc, |el, b| el.child(b))
                    .child(
                        div()
                            .flex_1()
                            .size_full()
                            .min_h_0()
                            .overflow_hidden()
                            .child(pane_el),
                    )
                    .when(show_drop_zones, |el| {
                        el.children(self.render_pane_drop_zones(slot, tab_id, leaf_count, cx))
                    })
                    .when_some(beam_info, |el, (phase, energy, col)| {
                        el.child(motion::render_border_beam(phase, energy, col, px(0.0)))
                    });

                if let Some(ps) =
                    pending_here.filter(|p| p.anchor_tab_id == tab_id && !p.replace_anchor)
                {
                    let is_horiz = ps.orientation == SplitOrientation::Horizontal;
                    let picker_el = self.render_pending_split_picker(slot, ps, cx);
                    let mut anchor_wrap = div()
                        .min_w_0()
                        .min_h_0()
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .child(leaf_el);
                    let mut picker_wrap = div()
                        .min_w_0()
                        .min_h_0()
                        .overflow_hidden()
                        .border_1()
                        .border_color(theme::accent())
                        .flex()
                        .flex_col()
                        .child(picker_el);
                    if is_horiz {
                        anchor_wrap = anchor_wrap.w(relative(0.5)).h_full();
                        picker_wrap = picker_wrap.flex_1().h_full();
                    } else {
                        anchor_wrap = anchor_wrap.h(relative(0.5)).w_full();
                        picker_wrap = picker_wrap.flex_1().w_full();
                    }
                    let sep = if is_horiz {
                        div()
                            .w(px(4.0))
                            .h_full()
                            .flex_shrink_0()
                            .bg(theme::border_subtle())
                    } else {
                        div()
                            .h(px(4.0))
                            .w_full()
                            .flex_shrink_0()
                            .bg(theme::border_subtle())
                    };
                    let mut split_box = div()
                        .flex_1()
                        .size_full()
                        .min_w_0()
                        .min_h_0()
                        .flex()
                        .overflow_hidden();
                    split_box = if is_horiz {
                        split_box.flex_row()
                    } else {
                        split_box.flex_col()
                    };
                    return match ps.side {
                        SplitSide::First => split_box.child(picker_wrap).child(sep).child(anchor_wrap),
                        SplitSide::Second => split_box.child(anchor_wrap).child(sep).child(picker_wrap),
                    }
                    .into_any_element();
                }

                leaf_el.into_any_element()
            }
            SplitNode::Branch {
                id: branch_id,
                orientation,
                ratio,
                first,
                second,
            } => {
                let branch_id = *branch_id;
                let is_horiz = *orientation == SplitOrientation::Horizontal;
                let ratio = ratio.clamp(0.18, 0.82);
                let first_inner = self.render_split_node(
                    slot,
                    split_id,
                    first,
                    leaf_count,
                    pending_here,
                    show_drop_zones,
                    cx,
                );
                let second_inner = self.render_split_node(
                    slot,
                    split_id,
                    second,
                    leaf_count,
                    pending_here,
                    show_drop_zones,
                    cx,
                );
                let mut first_wrap = div()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(first_inner);
                first_wrap = if is_horiz {
                    first_wrap.w(relative(ratio)).h_full()
                } else {
                    first_wrap.h(relative(ratio)).w_full()
                };
                let second_wrap = div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .size_full()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(second_inner);

                let drag_token = DragSplitter::ChromeSplit {
                    slot,
                    split_id,
                    branch_id,
                };
                let divider = if is_horiz {
                    div()
                        .id(SharedString::from(format!("cs-div-{slot}-{split_id}-{branch_id}")))
                        .w(px(6.0))
                        .h_full()
                        .flex_shrink_0()
                        .bg(theme::bg_rail())
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(CursorStyle::ResizeLeftRight)
                        .hover(|s| s.bg(theme::bg_elevated()))
                        .tooltip(tooltip::tip(
                            "Drag to resize · Double-click 50/50 · Right-click options",
                            None,
                        ))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |ws, ev: &gpui::MouseDownEvent, _, cx| {
                                if ev.click_count >= 2 {
                                    cx.stop_propagation();
                                    ws.reset_chrome_split_branch_ratio(slot, split_id, branch_id, cx);
                                }
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |ws, ev: &gpui::MouseDownEvent, w, cx| {
                                cx.stop_propagation();
                                ws.show_split_divider_menu(slot, split_id, branch_id, ev.position, w, cx);
                            }),
                        )
                        .on_drag(drag_token, |_, _, _, cx| cx.new(|_| EmptyDrag))
                        .child(
                            div()
                                .w(px(2.5))
                                .h(theme::s(26.0))
                                .rounded(px(2.0))
                                .bg(theme::border_strong()),
                        )
                } else {
                    div()
                        .id(SharedString::from(format!("cs-div-{slot}-{split_id}-{branch_id}")))
                        .h(px(6.0))
                        .w_full()
                        .flex_shrink_0()
                        .bg(theme::bg_rail())
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(CursorStyle::ResizeUpDown)
                        .hover(|s| s.bg(theme::bg_elevated()))
                        .tooltip(tooltip::tip(
                            "Drag to resize · Double-click 50/50 · Right-click options",
                            None,
                        ))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |ws, ev: &gpui::MouseDownEvent, _, cx| {
                                if ev.click_count >= 2 {
                                    cx.stop_propagation();
                                    ws.reset_chrome_split_branch_ratio(slot, split_id, branch_id, cx);
                                }
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |ws, ev: &gpui::MouseDownEvent, w, cx| {
                                cx.stop_propagation();
                                ws.show_split_divider_menu(slot, split_id, branch_id, ev.position, w, cx);
                            }),
                        )
                        .on_drag(drag_token, |_, _, _, cx| cx.new(|_| EmptyDrag))
                        .child(
                            div()
                                .h(px(2.5))
                                .w(theme::s(26.0))
                                .rounded(px(2.0))
                                .bg(theme::border_strong()),
                        )
                };

                let mut stage = div()
                    .id(SharedString::from(format!("cs-br-{slot}-{split_id}-{branch_id}")))
                    .flex_1()
                    .size_full()
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .overflow_hidden()
                    .on_drag_move::<DragSplitter>(cx.listener(
                        move |ws, ev: &DragMoveEvent<DragSplitter>, _, cx| {
                            if *ev.drag(cx) != drag_token {
                                return;
                            }
                            let rel = if is_horiz {
                                let total = f32::from(ev.bounds.size.width).max(1.0);
                                (f32::from(ev.event.position.x - ev.bounds.origin.x) / total)
                                    .clamp(0.18, 0.82)
                            } else {
                                let total = f32::from(ev.bounds.size.height).max(1.0);
                                (f32::from(ev.event.position.y - ev.bounds.origin.y) / total)
                                    .clamp(0.18, 0.82)
                            };
                            if let Some(layout) = ws.groups[slot].splits.get_mut(&split_id) {
                                ws.split_ratio_anim = None;
                                if layout.root.set_branch_ratio(branch_id, rel) {
                                    ws.settings.split_ratio = rel;
                                    cx.notify();
                                }
                            }
                        },
                    ))
                    .on_drop(cx.listener(move |ws, d: &DragSplitter, _, _| {
                        if *d == drag_token {
                            ws.persist_layout();
                        }
                    }));
                stage = if is_horiz {
                    stage.flex_row()
                } else {
                    stage.flex_col()
                };
                stage
                    .child(first_wrap)
                    .child(divider)
                    .child(second_wrap)
                    .into_any_element()
            }
        }
    }

    /// Renders one independent dockable Block Group (Code or Agent) with:
    /// - Google Chrome 1-to-1 Split View (paired tab capsules, side-by-side / stacked panes,
    ///   draggable resize bar with double-click 50/50 reset, Left/Right/Bottom drag-to-split)
    /// - Draggable block role handle (drag onto other block to swap Left <-> Right)
    /// - Scoped breadcrumbs directly above the block's active Editor or Agent Terminal
    fn render_block_group(
        &self,
        slot: usize,
        show_both: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let group = &self.groups[slot];
        let role = group.role;
        let active_idx = group.active_idx;
        let other_slot = 1 - slot;
        let active_chrome_split = group.active_split();
        let pending_here = self.pending_split.filter(|ps| {
            ps.slot == slot
                && group
                    .index_of_tab_id(ps.anchor_tab_id)
                    .is_some_and(|aidx| {
                        active_idx == Some(aidx)
                            || active_chrome_split
                                .as_ref()
                                .is_some_and(|(_, idxs, _)| idxs.contains(&aidx))
                    })
        });
        let show_drop_zones = self.split_drag_active && cx.has_active_drag() && !group.is_empty();
        let show_outer_drop_zones = show_drop_zones && active_chrome_split.is_none();
        let tabs_in_titlebar = !show_both && self.unified_tabs_slot() == Some(slot);

        let role_label = role.label();
        let role_icon = role.icon();
        let active_tab_el = group.active_tab().map(|t| t.into_pane_element());
        let breadcrumbs = if active_chrome_split.is_none() && pending_here.is_none() {
            let scope = format!("{slot}-s");
            group
                .active_tab()
                .and_then(|t| self.render_tab_breadcrumbs(t, &scope, show_both, cx))
        } else {
            None
        };

        let tab_elements = if tabs_in_titlebar {
            Vec::new()
        } else {
            self.render_group_tab_items(slot, false, cx)
        };

        // Block Header / Tab Strip (clean 1:1 VS Code + Chrome Split View capsules)
        let tab_strip = div()
            .h(theme::s(35.0))
            .bg(theme::bg_rail())
            .flex()
            .items_center()
            .justify_between()
            .overflow_hidden()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .child(
                        div()
                            .id(SharedString::from(format!("main-tabs-scroll-{slot}")))
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .items_center()
                            .overflow_x_scroll()
                            // Draggable Tabs & Chrome Split View capsules belonging to this group
                            .children(tab_elements)
                            // Trailing Tab Bar Zone: drag empty bar to swap groups, or drop a tab/session to append
                            .child(
                                div()
                                    .id(SharedString::from(format!("tab-trail-{slot}")))
                                    .flex_1()
                                    .min_w(theme::s(24.0))
                                    .h_full()
                                    .border_b_1()
                                    .border_color(theme::border_subtle())
                                    .when(show_both, |el| el.cursor(CursorStyle::OpenHand))
                                    .on_drag(
                                        DragBlock {
                                            from_slot: slot,
                                            title: format!("{role_label} Group"),
                                            icon: role_icon,
                                        },
                                        move |d, _, _, cx| {
                                            let lbl = d.title.clone();
                                            let ic = d.icon;
                                            cx.new(|_| DragGhost {
                                                icon: ic,
                                                label: lbl,
                                            })
                                        },
                                    )
                                    .drag_over::<DragTab>(|s, _, _, _| {
                                        s.bg(theme::bg_elevated()).border_color(theme::accent())
                                    })
                                    .on_drop(cx.listener(move |ws, dragged: &DragTab, w, cx| {
                                        cx.stop_propagation();
                                        ws.split_drag_active = false;
                                        ws.move_tab(
                                            dragged.from_group,
                                            dragged.tab_idx,
                                            slot,
                                            None,
                                            w,
                                            cx,
                                        );
                                    }))
                                    .drag_over::<DragSession>(|s, _, _, _| {
                                        s.bg(theme::bg_elevated()).border_color(theme::accent())
                                    })
                                    .on_drop(cx.listener(move |ws, dragged: &DragSession, w, cx| {
                                        cx.stop_propagation();
                                        ws.split_drag_active = false;
                                        if let Some(sess) = ws
                                            .sessions_by_server
                                            .get(&dragged.server_host)
                                            .and_then(|l| l.iter().find(|s| s.id == dragged.session_id))
                                            .cloned()
                                        {
                                            ws.open_session_tab_into_slot(
                                                &dragged.server_host,
                                                sess,
                                                slot,
                                                cx,
                                            );
                                            if let Some(tab) = ws.groups[slot].active_tab() {
                                                tab.focus(w, cx);
                                            }
                                        }
                                    }))
                                    .drag_over::<DragFile>(|s, _, _, _| {
                                        s.bg(theme::bg_elevated()).border_color(theme::accent())
                                    })
                                    .on_drop(cx.listener(move |ws, dragged: &DragFile, w, cx| {
                                        cx.stop_propagation();
                                        ws.split_drag_active = false;
                                        ws.open_file_into_slot(
                                            &dragged.server_host,
                                            dragged.path.clone(),
                                            slot,
                                            Some(w),
                                            cx,
                                        );
                                    }))
                                    .drag_over::<DragBlock>(|s, _, _, _| {
                                        s.bg(theme::bg_list_active()).border_color(theme::accent())
                                    })
                                    .on_drop(cx.listener(move |ws, dragged: &DragBlock, _, cx| {
                                        cx.stop_propagation();
                                        if dragged.from_slot != slot {
                                            ws.swap_blocks(cx);
                                        }
                                    })),
                            ),
                    )
                    // Pinned `+` button outside scroll strip so it never scrolls off-screen
                    .when(role == GroupRole::Agent || !show_both, |row| {
                        row.child(
                            div()
                                .h_full()
                                .px(theme::s(4.0))
                                .border_b_1()
                                .border_color(theme::border_subtle())
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_shrink_0()
                                .child(
                                    div()
                                        .id(SharedString::from(format!("tab-add-{slot}")))
                                        .w(theme::s(24.0))
                                        .h(theme::s(24.0))
                                        .rounded(theme::s(5.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(theme::bg_elevated()))
                                        .active(|s| s.opacity(0.75))
                                        .tooltip(tooltip::tip("New Session", Some("Ctrl+Shift+N")))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|ws, _, window, cx| {
                                                cx.stop_propagation();
                                                ws.open_new_session_modal(window, cx);
                                            }),
                                        )
                                        .child(icons::icon(icons::ADD, 13.5, theme::ink_primary())),
                                ),
                        )
                    }),
            )
            // Right: Block Group Actions
            .child(
                div()
                    .h_full()
                    .px(theme::s(6.0))
                    .border_b_1()
                    .border_color(theme::border_subtle())
                    .flex()
                    .items_center()
                    .gap(theme::s(2.0))
                    .when(role == GroupRole::Agent, |row| {
                        row.child(titlebar_icon_btn(
                            SharedString::from(format!("blk-paste-{slot}")),
                            "Paste Clipboard (Image or Text)",
                            Some("Ctrl+V"),
                            icons::CLIPPY,
                            false,
                            cx.listener(|ws, _, _, cx| {
                                if let Some(pane) = ws.active_pane() {
                                    pane.update(cx, |p, cx| p.paste_from_clipboard(cx));
                                }
                            }),
                        ))
                        .child(titlebar_icon_btn(
                            SharedString::from(format!("blk-rename-{slot}")),
                            "Rename Active Session",
                            Some("Alt+R"),
                            icons::EDIT,
                            false,
                            cx.listener(|ws, _, window, cx| {
                                if let Some((host, s, _)) = ws.active_session_info(cx) {
                                    ws.open_rename_modal(host, s.id, s.name, window, cx);
                                }
                            }),
                        ))
                    })
                    .when(role == GroupRole::Code && !group.is_empty(), |row| {
                        row.child(titlebar_icon_btn(
                            SharedString::from(format!("blk-popout-{slot}")),
                            "Pop Out File View to Fullscreen Window (Alt+Tab)",
                            Some("Ctrl+Shift+O"),
                            icons::OPEN_EXTERNAL,
                            false,
                            cx.listener(|ws, _, _, cx| ws.pop_out_code_window(cx)),
                        ))
                    })
                    // Split View control button (click = menu when active / new split otherwise; drop tab/session/file to split)
                    .child({
                        let split_active =
                            active_chrome_split.is_some() || pending_here.is_some() || show_both;
                        let split_icon = match &active_chrome_split {
                            Some((_, _, l))
                                if l.root.root_orientation() == SplitOrientation::Vertical =>
                            {
                                icons::SPLIT_VERTICAL
                            }
                            _ => icons::SPLIT_HORIZONTAL,
                        };
                        let split_tip = if let Some((_, idxs, _)) = &active_chrome_split {
                            format!(
                                "Split View ({}/{} panes · Add · 2×2 Grid · Equalize · Separate)",
                                idxs.len(),
                                MAX_SPLIT_PANES
                            )
                        } else if pending_here.is_some() {
                            "Cancel Split View".to_string()
                        } else {
                            "New Split View (up to 4 panes)".to_string()
                        };
                        div()
                            .id(SharedString::from(format!("blk-split-btn-{slot}")))
                            .w(theme::s(25.0))
                            .h(theme::s(25.0))
                            .flex_shrink_0()
                            .rounded(theme::s(6.0))
                            .bg(if split_active {
                                theme::bg_elevated()
                            } else {
                                theme::bg_rail()
                            })
                            .hover(|s| s.bg(theme::bg_elevated()))
                            .active(|s| s.opacity(0.75))
                            .tooltip(tooltip::tip(split_tip, Some("Ctrl+\\")))
                            .drag_over::<DragTab>(|s, _, _, _| {
                                s.bg(theme::bg_list_active())
                                    .border_1()
                                    .border_color(theme::accent())
                            })
                            .drag_over::<DragSession>(|s, _, _, _| {
                                s.bg(theme::bg_list_active())
                                    .border_1()
                                    .border_color(theme::accent())
                            })
                            .drag_over::<DragFile>(|s, _, _, _| {
                                s.bg(theme::bg_list_active())
                                    .border_1()
                                    .border_color(theme::accent())
                            })
                            .on_drop(cx.listener(move |ws, dragged: &DragTab, w, cx| {
                                cx.stop_propagation();
                                ws.split_drag_active = false;
                                ws.split_tab_with_active(
                                    dragged.from_group,
                                    dragged.tab_idx,
                                    slot,
                                    SplitSide::Second,
                                    SplitOrientation::Horizontal,
                                    Some(w),
                                    cx,
                                );
                            }))
                            .on_drop(cx.listener(move |ws, dragged: &DragSession, w, cx| {
                                cx.stop_propagation();
                                ws.split_drag_active = false;
                                if let Some(sess) = ws
                                    .sessions_by_server
                                    .get(&dragged.server_host)
                                    .and_then(|l| l.iter().find(|s| s.id == dragged.session_id))
                                    .cloned()
                                {
                                    ws.open_session_in_chrome_split(
                                        &dragged.server_host,
                                        sess,
                                        slot,
                                        SplitSide::Second,
                                        SplitOrientation::Horizontal,
                                        Some(w),
                                        cx,
                                    );
                                }
                            }))
                            .on_drop(cx.listener(move |ws, dragged: &DragFile, w, cx| {
                                cx.stop_propagation();
                                ws.split_drag_active = false;
                                ws.open_file_in_chrome_split(
                                    &dragged.server_host,
                                    dragged.path.clone(),
                                    slot,
                                    SplitSide::Second,
                                    SplitOrientation::Horizontal,
                                    Some(w),
                                    cx,
                                );
                            }))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |ws, ev: &gpui::MouseDownEvent, window, cx| {
                                    cx.stop_propagation();
                                    if let Some((sid, _, _)) = ws.groups[slot].active_split() {
                                        ws.show_split_view_menu(slot, sid, ev.position, window, cx);
                                    } else {
                                        ws.start_or_toggle_chrome_split(
                                            slot,
                                            false,
                                            Some(window),
                                            cx,
                                        );
                                    }
                                }),
                            )
                            .child(icons::icon(
                                split_icon,
                                14.5,
                                if split_active {
                                    theme::accent_link()
                                } else {
                                    theme::ink_primary()
                                },
                            ))
                    })
                    .when(show_both && group.is_empty(), |row| {
                        row.child(titlebar_icon_btn(
                            SharedString::from(format!("blk-close-empty-{slot}")),
                            "Close Empty Group",
                            None,
                            icons::CLOSE,
                            false,
                            cx.listener(move |ws, _, _, cx| {
                                ws.split_open = false;
                                ws.active_group = other_slot;
                                cx.notify();
                            }),
                        ))
                    }),
            );

        // Block Body: Recursive 2..=4 pane Split View OR Pending Split Picker OR Single Pane
        let body_inner: AnyElement = if let Some((sid, indices, layout)) = active_chrome_split {
            let leaf_count = indices.len();
            self.render_split_node(
                slot,
                sid,
                &layout.root,
                leaf_count,
                pending_here,
                show_drop_zones,
                cx,
            )
        } else if let Some(ps) = pending_here {
            let is_horiz = ps.orientation == SplitOrientation::Horizontal;
            let anchor_el = group
                .index_of_tab_id(ps.anchor_tab_id)
                .and_then(|i| group.tabs.get(i))
                .map(|t| t.into_pane_element())
                .unwrap_or_else(|| div().into_any_element());
            let picker_el = self.render_pending_split_picker(slot, ps, cx);
            let mut anchor_wrap = div()
                .min_w_0()
                .min_h_0()
                .overflow_hidden()
                .border_1()
                .border_color(theme::border_subtle())
                .child(anchor_el);
            let mut picker_wrap = div()
                .min_w_0()
                .min_h_0()
                .overflow_hidden()
                .border_1()
                .border_color(theme::accent())
                .child(picker_el);
            if is_horiz {
                anchor_wrap = anchor_wrap.w(relative(0.5)).h_full();
                picker_wrap = picker_wrap.flex_1().h_full();
            } else {
                anchor_wrap = anchor_wrap.h(relative(0.5)).w_full();
                picker_wrap = picker_wrap.flex_1().w_full();
            }
            let sep = if is_horiz {
                div().w(px(4.0)).h_full().flex_shrink_0().bg(theme::border_subtle())
            } else {
                div().h(px(4.0)).w_full().flex_shrink_0().bg(theme::border_subtle())
            };
            let mut stage = div()
                .flex_1()
                .size_full()
                .min_w_0()
                .min_h_0()
                .flex()
                .overflow_hidden();
            stage = if is_horiz {
                stage.flex_row()
            } else {
                stage.flex_col()
            };
            match ps.side {
                SplitSide::First => stage.child(picker_wrap).child(sep).child(anchor_wrap),
                SplitSide::Second => stage.child(anchor_wrap).child(sep).child(picker_wrap),
            }
            .into_any_element()
        } else if let Some(pane) = active_tab_el {
            div()
                .flex_1()
                .w_full()
                .min_h_0()
                .overflow_hidden()
                .child(pane)
                .into_any_element()
        } else {
            let hint = match role {
                GroupRole::Code => "Click any file in Explorer or drag a tab here",
                GroupRole::Agent => "Click a session in Explorer, drag a tab, or launch a new agent",
            };
            div()
                .flex_1()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(theme::s(10.0))
                .p(theme::s(20.0))
                .child(icons::icon(role_icon, 36.0, theme::bg_watermark()))
                .child(
                    div()
                        .text_size(theme::st(13.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme::ink_secondary())
                        .child(SharedString::from(format!("{role_label} BLOCK"))),
                )
                .child(
                    div()
                        .text_size(theme::st(11.5))
                        .text_color(theme::ink_muted())
                        .child(hint),
                )
                .when(role == GroupRole::Agent, |c| {
                    c.child(
                        div()
                            .mt(theme::s(4.0))
                            .px(theme::s(12.0))
                            .py(theme::s(5.0))
                            .rounded(theme::s(6.0))
                            .bg(theme::btn_primary_bg())
                            .hover(|s| s.bg(theme::btn_primary_hover()))
                            .text_size(theme::st(11.5))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(theme::btn_primary_fg())
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|ws, _, w, cx| {
                                    cx.stop_propagation();
                                    ws.open_new_session_modal(w, cx);
                                }),
                            )
                            .child("New Agent Session"),
                    )
                })
                .into_any_element()
        };

        // Block Body container with Chrome drag-to-split Left / Right / Bottom edge overlays
        let body = div()
            .id(SharedString::from(format!("blk-body-{slot}")))
            .relative()
            .flex_1()
            .w_full()
            .min_h_0()
            .bg(theme::bg_canvas())
            .flex()
            .flex_col()
            .overflow_hidden()
            .drag_over::<DragTab>(|s, _, _, _| s.border_2().border_color(theme::accent()))
            .on_drop(cx.listener(move |ws, dragged: &DragTab, w, cx| {
                cx.stop_propagation();
                ws.split_drag_active = false;
                if dragged.from_group != slot {
                    ws.move_tab(dragged.from_group, dragged.tab_idx, slot, None, w, cx);
                }
            }))
            .drag_over::<DragSession>(|s, _, _, _| s.border_2().border_color(theme::accent()))
            .on_drop(cx.listener(move |ws, dragged: &DragSession, w, cx| {
                cx.stop_propagation();
                ws.split_drag_active = false;
                if let Some(sess) = ws
                    .sessions_by_server
                    .get(&dragged.server_host)
                    .and_then(|l| l.iter().find(|s| s.id == dragged.session_id))
                    .cloned()
                {
                    if ws.groups[slot].is_empty() {
                        ws.open_session_tab_into_slot(&dragged.server_host, sess, slot, cx);
                        if let Some(tab) = ws.groups[slot].active_tab() {
                            tab.focus(w, cx);
                        }
                    } else {
                        ws.open_session_in_chrome_split(
                            &dragged.server_host,
                            sess,
                            slot,
                            SplitSide::Second,
                            SplitOrientation::Horizontal,
                            Some(w),
                            cx,
                        );
                    }
                }
            }))
            .drag_over::<DragFile>(|s, _, _, _| s.border_2().border_color(theme::accent()))
            .on_drop(cx.listener(move |ws, dragged: &DragFile, w, cx| {
                cx.stop_propagation();
                ws.split_drag_active = false;
                if ws.groups[slot].is_empty() {
                    ws.open_file_into_slot(
                        &dragged.server_host,
                        dragged.path.clone(),
                        slot,
                        Some(w),
                        cx,
                    );
                } else {
                    ws.open_file_in_chrome_split(
                        &dragged.server_host,
                        dragged.path.clone(),
                        slot,
                        SplitSide::Second,
                        SplitOrientation::Horizontal,
                        Some(w),
                        cx,
                    );
                }
            }))
            .drag_over::<DragBlock>(|s, _, _, _| s.border_2().border_color(theme::accent()))
            .on_drop(cx.listener(move |ws, dragged: &DragBlock, _, cx| {
                cx.stop_propagation();
                if dragged.from_slot != slot {
                    ws.swap_blocks(cx);
                }
            }))
            .child(body_inner)
            .when(show_outer_drop_zones, |el| {
                el.children(self.render_chrome_split_drop_zones(slot, cx))
            });

        let inner_stage = div()
            .h_full()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .when(tabs_in_titlebar, |el| {
                el.rounded(theme::s(12.0))
                    .border_1()
                    .border_color(theme::border_subtle())
                    .bg(theme::bg_canvas())
            })
            .capture_any_mouse_down(cx.listener(move |ws, _, _, cx| {
                if ws.active_group != slot {
                    ws.active_group = slot;
                    ws.sync_dir_activity_watch(cx);
                    cx.notify();
                }
            }))
            .when(!tabs_in_titlebar, |col| col.child(tab_strip))
            .when_some(breadcrumbs, |col, bc| col.child(bc))
            .child(body);

        if tabs_in_titlebar {
            div()
                .h_full()
                .w_full()
                .min_w_0()
                .pb(theme::s(10.0))
                .when(!self.settings.sidebar_right, |el| el.pr(theme::s(10.0)))
                .when(self.settings.sidebar_right, |el| el.pl(theme::s(10.0)))
                .when(!self.sidebar_open, |el| {
                    el.pl(theme::s(10.0)).pr(theme::s(10.0))
                })
                .bg(theme::bg_window_root())
                .child(inner_stage)
                .into_any_element()
        } else {
            inner_stage.into_any_element()
        }
    }

    /// Scoped VS Code Breadcrumbs Bar for a specific Editor or Terminal tab inside its block.
    fn render_tab_breadcrumbs(
        &self,
        tab: &OpenTab,
        id_scope: &str,
        in_split: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if let Some(editor) = tab.editor_pane() {
            let ed = editor.read(cx);
            let host = ed.server_host.clone();
            let path = ed.path.clone();
            let live_badge = if ed.live_ws { "live" } else { "poll" };
            let added = ed.added_count;
            let modified = ed.modified_count;
            let deleted = ed.deleted_count;
            let follow = ed.follow_edits;
            let follow_agent = self.settings.follow_agent_code;
            let agent_note = ed.last_agent_note.clone();
            let dirty = ed.dirty;
            let saving = ed.saving;
            let conflict = ed.external_conflict;
            let cursor_pos_label = if cfg!(target_os = "macos") && !ed.binary {
                Some(format!("Ln {}, Col {}", ed.cursor_line + 1, ed.cursor_col + 1))
            } else {
                None
            };
            let host_pc = host.clone();
            let path_pc = path.clone();
            let host_win = host.clone();
            let path_win = path.clone();
            let ed_follow = editor.clone();
            let ed_reload = editor.clone();
            let ed_save = editor.clone();

            return Some(
                div()
                    .h(theme::s(28.0))
                    .px(theme::s(12.0))
                    .bg(theme::bg_canvas())
                    .border_b_1()
                    .border_color(theme::border_subtle())
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(theme::s(8.0))
                    .overflow_hidden()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(theme::s(5.0))
                            .overflow_hidden()
                            .when(!in_split, |el| {
                                el.child(icons::icon(icons::SERVER, 12.0, theme::ink_muted()))
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .whitespace_nowrap()
                                            .text_size(theme::st(11.0))
                                            .text_color(theme::ink_secondary())
                                            .child(SharedString::from(host)),
                                    )
                                    .child(icons::icon(icons::CHEVRON_RIGHT, 12.0, theme::ink_muted()))
                            })
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.5))
                                    .text_color(theme::ink_primary())
                                    .child(SharedString::from(path)),
                            )
                            .child(
                                div()
                                    .ml(theme::s(4.0))
                                    .flex_shrink_0()
                                    .px(theme::s(6.0))
                                    .rounded(theme::s(4.0))
                                    .bg(theme::ready_tint())
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.5))
                                    .text_color(theme::ready())
                                    .child(SharedString::from(format!("● {live_badge}"))),
                            )
                            .when_some(agent_note, |el, note| {
                                el.child(
                                    div()
                                        .flex_shrink_0()
                                        .px(theme::s(6.0))
                                        .rounded(theme::s(4.0))
                                        .bg(theme::accent())
                                        .font_family(theme::mono_font_family())
                                        .text_size(theme::st(10.5))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(theme::accent_fg())
                                        .child(SharedString::from(note)),
                                )
                            })
                            .when(added > 0, |el| {
                                el.child(
                                    div()
                                        .flex_shrink_0()
                                        .font_family(theme::mono_font_family())
                                        .text_size(theme::st(10.0))
                                        .text_color(theme::diff_added_bar())
                                        .child(SharedString::from(format!("+{added}"))),
                                )
                            })
                            .when(modified > 0, |el| {
                                el.child(
                                    div()
                                        .flex_shrink_0()
                                        .font_family(theme::mono_font_family())
                                        .text_size(theme::st(10.0))
                                        .text_color(theme::diff_modified_bar())
                                        .child(SharedString::from(format!("~{modified}"))),
                                )
                            })
                            .when(deleted > 0, |el| {
                                el.child(
                                    div()
                                        .flex_shrink_0()
                                        .font_family(theme::mono_font_family())
                                        .text_size(theme::st(10.0))
                                        .text_color(theme::diff_deleted_bar())
                                        .child(SharedString::from(format!("-{deleted}"))),
                                )
                            })
                            .when_some(cursor_pos_label, |el, pos| {
                                el.child(
                                    div()
                                        .ml(theme::s(6.0))
                                        .flex_shrink_0()
                                        .font_family(theme::mono_font_family())
                                        .text_size(theme::st(10.5))
                                        .text_color(theme::ink_muted())
                                        .child(SharedString::from(pos)),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(theme::s(4.0))
                            .child(
                                div()
                                    .id(SharedString::from(format!("ed-follow-agent-{id_scope}")))
                                    .h(theme::s(22.0))
                                    .px(theme::s(if in_split { 5.5 } else { 7.0 }))
                                    .rounded(theme::s(5.0))
                                    .flex_shrink_0()
                                    .whitespace_nowrap()
                                    .bg(if follow_agent {
                                        theme::bg_list_active()
                                    } else {
                                        theme::bg_rail()
                                    })
                                    .hover(|s| s.bg(theme::bg_elevated()))
                                    .active(|s| s.opacity(0.75))
                                    .tooltip(tooltip::tip(
                                        "Automatically open files modified or inspected by the active agent",
                                        None,
                                    ))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.0))
                                    .text_color(if follow_agent {
                                        theme::accent_link()
                                    } else {
                                        theme::ink_muted()
                                    })
                                    .on_click(cx.listener(|ws, _, _, cx| {
                                        cx.stop_propagation();
                                        ws.settings.follow_agent_code =
                                            !ws.settings.follow_agent_code;
                                        if !ws.settings.follow_agent_code {
                                            ws.agent_follow_tab = None;
                                        }
                                        ws.persist_layout();
                                        ws.sync_dir_activity_watch(cx);
                                        cx.notify();
                                    }))
                                    .child(if in_split {
                                        if follow_agent { "Auto✓" } else { "Auto" }
                                    } else if follow_agent {
                                        "Auto-Open Files: ON"
                                    } else {
                                        "Auto-Open Files: OFF"
                                    }),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("ed-follow-edits-{id_scope}")))
                                    .h(theme::s(22.0))
                                    .px(theme::s(if in_split { 5.5 } else { 7.0 }))
                                    .rounded(theme::s(5.0))
                                    .flex_shrink_0()
                                    .whitespace_nowrap()
                                    .bg(if follow {
                                        theme::bg_list_active()
                                    } else {
                                        theme::bg_rail()
                                    })
                                    .hover(|s| s.bg(theme::bg_elevated()))
                                    .active(|s| s.opacity(0.75))
                                    .tooltip(tooltip::tip(
                                        "Auto-scroll to live remote edits",
                                        None,
                                    ))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.0))
                                    .text_color(if follow {
                                        theme::ink_bright()
                                    } else {
                                        theme::ink_muted()
                                    })
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        ed_follow.update(cx, |e, cx| e.toggle_follow_edits(cx));
                                    })
                                    .child(if in_split {
                                        if follow { "Scroll✓" } else { "Scroll" }
                                    } else if follow {
                                        "Auto-Scroll: ON"
                                    } else {
                                        "Auto-Scroll: OFF"
                                    }),
                            )
                            .when(conflict || dirty, |el| {
                                el.child(breadcrumb_action(
                                    SharedString::from(format!("bc-ed-reload-{id_scope}")),
                                    "Reload",
                                    "Reload file from server",
                                    None,
                                    move |_, _, cx| {
                                        ed_reload.update(cx, |e, cx| e.reload_from_remote(cx));
                                    },
                                ))
                            })
                            .child(breadcrumb_action(
                                SharedString::from(format!("bc-ed-open-pc-{id_scope}")),
                                if in_split { "PC" } else { "Open on PC" },
                                "Download and open this file in your OS default app",
                                None,
                                cx.listener(move |ws, _, _, cx| {
                                    ws.open_file_on_pc(&host_pc, path_pc.clone(), cx);
                                }),
                            ))
                            .child(
                                div()
                                    .id(SharedString::from(format!("ed-save-btn-{id_scope}")))
                                    .h(theme::s(22.0))
                                    .px(theme::s(8.0))
                                    .rounded(theme::s(5.0))
                                    .flex_shrink_0()
                                    .whitespace_nowrap()
                                    .bg(if saving {
                                        theme::bg_rail()
                                    } else if dirty {
                                        theme::btn_primary_bg()
                                    } else {
                                        theme::bg_rail()
                                    })
                                    .when(!saving, |el| {
                                        el.hover(|s| {
                                            s.bg(if dirty {
                                                theme::btn_primary_hover()
                                            } else {
                                                theme::bg_elevated()
                                            })
                                        })
                                        .active(|s| s.opacity(0.75))
                                        .cursor_pointer()
                                    })
                                    .when(saving, |el| el.opacity(0.65))
                                    .tooltip(tooltip::tip(
                                        if saving { "Saving file…" } else { "Save file" },
                                        Some("Ctrl+S"),
                                    ))
                                    .flex()
                                    .items_center()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.0))
                                    .text_color(if saving {
                                        theme::ink_muted()
                                    } else if dirty {
                                        theme::btn_primary_fg()
                                    } else {
                                        theme::ink_muted()
                                    })
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        if !saving {
                                            ed_save.update(cx, |e, cx| e.save(false, cx));
                                        }
                                    })
                                    .child(if saving { "Saving…" } else { "Save" }),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("ed-popout-window-{id_scope}")))
                                    .h(theme::s(22.0))
                                    .px(theme::s(if in_split { 6.0 } else { 7.0 }))
                                    .rounded(theme::s(5.0))
                                    .flex_shrink_0()
                                    .whitespace_nowrap()
                                    .bg(theme::bg_surface())
                                    .border_1()
                                    .border_color(theme::border_subtle())
                                    .hover(|s| s.bg(theme::bg_elevated()).border_color(theme::accent()))
                                    .active(|s| s.opacity(0.75))
                                    .tooltip(tooltip::tip(
                                        "Open in Separate Full-Size Window",
                                        Some("Ctrl+Shift+O"),
                                    ))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap(theme::s(4.0))
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.0))
                                    .text_color(theme::ink_primary())
                                    .on_click(cx.listener(move |ws, _, window, cx| {
                                        cx.stop_propagation();
                                        ws.open_editor_tab_with_target(
                                            &host_win,
                                            path_win.clone(),
                                            FileOpenTarget::SeparateWindow,
                                            Some(window),
                                            cx,
                                        );
                                    }))
                                    .child(icons::icon(
                                        icons::OPEN_EXTERNAL,
                                        11.0,
                                        theme::accent_link(),
                                    ))
                                    .when(!in_split, |el| el.child("Window")),
                            ),
                    )
                    .into_any_element(),
            );
        }

        let pane = tab.terminal_pane()?;
        let pr = pane.read(cx);
        let host = pr.server_host.clone();
        let title = pr.session.display_title();
        let short_dir = pr.session.short_dir();
        let agent = pr.session.agent.clone();
        let lat_str = pr.latency_ms.map(|ms| format!("{ms}ms")).unwrap_or_default();

        let show_dir = !short_dir.is_empty() && short_dir != title;
        let show_agent_cmds = is_ai_coding_agent(&agent);
        Some(
            div()
                .h(theme::s(28.0))
                .px(theme::s(12.0))
                .bg(theme::bg_canvas())
                .border_b_1()
                .border_color(theme::border_subtle())
                .flex()
                .items_center()
                .justify_between()
                .gap(theme::s(8.0))
                .overflow_hidden()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(theme::s(4.0))
                        .overflow_hidden()
                        .when(!in_split, |el| {
                            el.child(icons::icon(icons::SERVER, 12.0, theme::ink_muted()))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .whitespace_nowrap()
                                        .text_size(theme::st(11.0))
                                        .text_color(theme::ink_secondary())
                                        .child(SharedString::from(host)),
                                )
                                .when(show_dir, |el| {
                                    el.child(icons::icon(
                                        icons::CHEVRON_RIGHT,
                                        12.0,
                                        theme::ink_muted(),
                                    ))
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .whitespace_nowrap()
                                            .font_family(theme::mono_font_family())
                                            .text_size(theme::st(10.5))
                                            .text_color(theme::ink_secondary())
                                            .child(SharedString::from(short_dir)),
                                    )
                                })
                                .child(icons::icon(icons::CHEVRON_RIGHT, 12.0, theme::ink_muted()))
                        })
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(theme::st(11.0))
                                .text_color(theme::ink_primary())
                                .child(SharedString::from(title)),
                        )
                        .child(
                            div()
                                .ml(theme::s(6.0))
                                .flex_shrink_0()
                                .whitespace_nowrap()
                                .px(theme::s(6.0))
                                .rounded(theme::s(4.0))
                                .bg(theme::bg_rail())
                                .border_1()
                                .border_color(theme::border_subtle())
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(10.5))
                                .text_color(theme::ink_muted())
                                .child(SharedString::from(agent)),
                        )
                        .when(!lat_str.is_empty(), |el| {
                            el.child(
                                div()
                                    .flex_shrink_0()
                                    .whitespace_nowrap()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.0))
                                    .text_color(theme::ink_muted())
                                    .child(SharedString::from(lat_str)),
                            )
                        }),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(theme::s(2.0))
                        .when(show_agent_cmds && !in_split, |row| {
                            row.child(breadcrumb_action(
                                SharedString::from(format!("bc-compact-{id_scope}")),
                                "/compact",
                                "Send /compact to active agent",
                                None,
                                cx.listener(|ws, _, _, cx| ws.send_quick_action("/compact", cx)),
                            ))
                            .child(breadcrumb_action(
                                SharedString::from(format!("bc-clear-{id_scope}")),
                                "/clear",
                                "Send /clear to active agent",
                                None,
                                cx.listener(|ws, _, _, cx| ws.send_quick_action("/clear", cx)),
                            ))
                            .child(breadcrumb_action(
                                SharedString::from(format!("bc-model-{id_scope}")),
                                "/model",
                                "Send /model to active agent",
                                None,
                                cx.listener(|ws, _, _, cx| ws.send_quick_action("/model", cx)),
                            ))
                        })
                        .child(breadcrumb_action(
                            SharedString::from(format!("bc-ctrlc-{id_scope}")),
                            "^C",
                            "Send interrupt signal",
                            Some(if cfg!(target_os = "macos") { "⌃C" } else { "Ctrl+C" }),
                            cx.listener(|ws, _, _, cx| ws.send_quick_action("^C", cx)),
                        ))
                        .child(
                            div()
                                .mx(theme::s(3.0))
                                .w(px(1.0))
                                .h(theme::s(12.0))
                                .bg(theme::border_subtle()),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("bc-paste-{id_scope}")))
                                .w(theme::s(22.0))
                                .h(theme::s(20.0))
                                .rounded(theme::s(5.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(theme::bg_elevated()))
                                .active(|s| s.opacity(0.75))
                                .tooltip(tooltip::tip(
                                    "Paste Clipboard (Image or Text)",
                                    Some("Ctrl+V"),
                                ))
                                .on_click(cx.listener(|ws, _, _, cx| {
                                    cx.stop_propagation();
                                    if let Some(pane) = ws.active_pane() {
                                        pane.update(cx, |p, cx| p.paste_from_clipboard(cx));
                                    }
                                }))
                                .child(icons::icon(icons::CLIPPY, 12.0, theme::ink_muted())),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("bc-rename-{id_scope}")))
                                .w(theme::s(22.0))
                                .h(theme::s(20.0))
                                .rounded(theme::s(5.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(theme::bg_elevated()))
                                .active(|s| s.opacity(0.75))
                                .tooltip(tooltip::tip("Rename Active Session", Some("Alt+R")))
                                .on_click(cx.listener(|ws, _, window, cx| {
                                    cx.stop_propagation();
                                    if let Some((host, s, _)) = ws.active_session_info(cx) {
                                        ws.open_rename_modal(host, s.id, s.name, window, cx);
                                    }
                                }))
                                .child(icons::icon(icons::EDIT, 12.0, theme::ink_muted())),
                        ),
                )
                .into_any_element(),
        )
    }

    /// Collapsible Bottom Panel (Prompt Composer) with draggable top resize handle.
    fn render_bottom_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let panel = div()
            .h(px(self.settings.composer_height))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(theme::bg_rail())
            .child(
                div()
                    .id("composer-resize-handle")
                    .w_full()
                    .h(px(5.0))
                    .flex_shrink_0()
                    .bg(theme::border_subtle())
                    .hover(|s| s.bg(theme::accent()))
                    .cursor(CursorStyle::ResizeUpDown)
                    .on_drag(DragSplitter::Composer, |_, _, _, cx| cx.new(|_| EmptyDrag)),
            )
            .child(
                div()
                    .h(theme::s(32.0))
                    .px(theme::s(12.0))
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
                            .h_full()
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .gap(theme::s(12.0))
                            .child(
                                div()
                                    .relative()
                                    .h_full()
                                    .flex_shrink_0()
                                    .whitespace_nowrap()
                                    .flex()
                                    .items_center()
                                    .text_size(theme::st(11.0))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(theme::ink_bright())
                                    .child("PROMPT COMPOSER")
                                    .child(
                                        div()
                                            .absolute()
                                            .bottom_0()
                                            .left_0()
                                            .right_0()
                                            .h(px(2.0))
                                            .rounded_t(px(2.0))
                                            .bg(theme::accent()),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.0))
                                    .text_color(theme::ink_muted())
                                    .child(if cfg!(target_os = "macos") {
                                        "Return to send · ⇧Return newline · ⌘V image"
                                    } else {
                                        "Enter to send · Shift+Enter newline · Ctrl+V image"
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(theme::s(2.0))
                            .child(titlebar_icon_btn(
                                "comp-paste",
                                "Paste Clipboard Image or Text",
                                Some("Ctrl+V"),
                                icons::CLIPPY,
                                false,
                                cx.listener(|ws, _, _, cx| {
                                    if let Some(pane) = ws.active_pane() {
                                        pane.update(cx, |p, cx| p.paste_from_clipboard(cx));
                                    }
                                }),
                            ))
                            .child(titlebar_icon_btn(
                                "comp-close",
                                "Close Prompt Composer",
                                Some("Esc"),
                                icons::CLOSE,
                                false,
                                cx.listener(|ws, _, window, cx| ws.toggle_composer(window, cx)),
                            )),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .p(theme::s(10.0))
                    .flex()
                    .items_end()
                    .gap(theme::s(8.0))
                    .child(div().flex_1().min_w_0().overflow_hidden().child(self.composer_input.clone()))
                    .child(
                        div()
                            .id("comp-send-btn")
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .h(theme::s(29.0))
                            .px(theme::s(14.0))
                            .rounded(theme::s(6.0))
                            .bg(theme::btn_primary_bg())
                            .hover(|s| s.bg(theme::btn_primary_hover()))
                            .active(|s| s.opacity(0.75))
                            .tooltip(tooltip::tip("Send prompt to terminal", Some("Enter")))
                            .flex()
                            .items_center()
                            .text_size(theme::st(12.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(theme::btn_primary_fg())
                            .cursor_pointer()
                            .on_click(cx.listener(|ws, _, window, cx| {
                                cx.stop_propagation();
                                ws.send_composer(window, cx);
                            }))
                            .child("Send"),
                    ),
            );
        panel.into_any_element()
    }

    /// Scaled Bottom Status Bar with high-contrast Remote corner & live transfer HUD.
    fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let active_srv = self.config.server_by_host(&self.active_server);
        let online_state = self.online_map.get(&self.active_server).copied();
        let (remote_label, conn_label, conn_state) =
            status_bar_server_badge(&self.active_server, active_srv, online_state);
        let active_meta = self.active_session_info(cx);
        let (session_status, session_agent, latency_label) = match &active_meta {
            Some((_, sess, lat)) => (
                format!("{} · {}", sess.agent, sess.display_title()),
                sess.agent.clone(),
                lat.map(|ms| format!("{ms} ms")).unwrap_or_default(),
            ),
            None => (String::new(), String::new(), String::new()),
        };
        let telemetry_stats = self.stats_by_server.get(&self.active_server).map(|st| {
            let cpu_pct = if st.cpu_cores > 0 {
                (st.load1 / st.cpu_cores as f64) * 100.0
            } else {
                0.0
            };
            let ram_pct = if st.mem_total_mb > 0 {
                (st.mem_used_mb as f64 / st.mem_total_mb as f64) * 100.0
            } else {
                0.0
            };
            let disk_pct = if st.disk_total_gb > 0.0 {
                (st.disk_used_gb / st.disk_total_gb) * 100.0
            } else {
                0.0
            };
            (
                format!("{:.1}/{}", st.load1, st.cpu_cores),
                cpu_pct,
                format!("{:.0}%", ram_pct.clamp(0.0, 100.0)),
                ram_pct,
                format!("{:.0}%", disk_pct.clamp(0.0, 100.0)),
                disk_pct,
            )
        });
        let waiting_cnt = self.waiting_sessions_count();
        let editor_pos = self.active_editor().map(|ed| {
            let e = ed.read(cx);
            format!("Ln {}, Col {}", e.cursor_line + 1, e.cursor_col + 1)
        });
        let theme_name = theme::current_theme().meta().name;
        let active_tab_ref = self.active_tab();
        let active_pane_font = active_tab_ref.map(|t| (self.pane_effective_font_size(t), self.pane_has_custom_settings(t)));
        let font_label = if editor_pos.is_some() {
            let (sz, custom) = active_pane_font.unwrap_or((self.settings.editor_font_size, false));
            let tag = if custom { " (pane)" } else { "" };
            format!("{sz:.1}pt{tag} · {theme_name}")
        } else {
            let (sz, custom) = active_pane_font.unwrap_or((self.settings.terminal_font_size, false));
            let tag = if custom { " (pane)" } else { "" };
            format!("{sz:.1}pt{tag} · {theme_name}")
        };
        let font_tooltip = format!(
            "Open Settings & Themes · {} · UI {}%",
            if editor_pos.is_some() {
                &self.settings.editor_font_family
            } else {
                &self.settings.terminal_font_family
            },
            (self.settings.ui_scale * 100.0).round() as i32,
        );
        let any_running_xfer = self.transfers.iter().any(|t| t.state == TransferState::Running);
        let active_transfer_label = self
            .transfers
            .iter()
            .find(|t| t.state == TransferState::Running)
            .map(|t| {
                let arrow = if t.direction == TransferDir::Download {
                    "↓"
                } else {
                    "↑"
                };
                format!(
                    "{arrow} {} {:.0}% · {} ({})",
                    t.name,
                    t.progress() * 100.0,
                    transfer_engine::format_speed(t.speed_bps),
                    t.transport
                )
            })
            .or_else(|| {
                self.transfers.first().map(|t| {
                    let arrow = if t.direction == TransferDir::Download {
                        "↓"
                    } else {
                        "↑"
                    };
                    match t.state {
                        TransferState::Done => format!(
                            "{arrow} {} done ({})",
                            t.name,
                            transfer_engine::format_speed(t.speed_bps)
                        ),
                        TransferState::Failed => format!("{arrow} {} failed", t.name),
                        TransferState::Cancelled => format!("{arrow} {} cancelled", t.name),
                        TransferState::Running => String::new(),
                    }
                })
            });

        div()
            .h(theme::s(22.0))
            .w_full()
            .bg(theme::bg_canvas())
            .border_t_1()
            .border_color(theme::border_subtle())
            .flex()
            .items_center()
            .justify_between()
            .overflow_hidden()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .child(
                        div()
                            .id("sb-remote-btn")
                            .h_full()
                            .flex_shrink_0()
                            .px(theme::s(10.0))
                            .hover(|s| s.bg(theme::bg_elevated()))
                            .active(|s| s.opacity(0.75))
                            .tooltip(tooltip::tip(
                                "Switch server or open Spotlight",
                                Some("Ctrl+Shift+P"),
                            ))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(theme::s(5.0))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|ws, _, window, cx| {
                                    cx.stop_propagation();
                                    ws.open_palette(window, cx);
                                }),
                            )
                            .child(icons::icon(icons::REMOTE, 12.0, theme::accent_link()))
                            .child(
                                div()
                                    .whitespace_nowrap()
                                    .text_size(theme::st(10.5))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(theme::ink_secondary())
                                    .child(SharedString::from(remote_label)),
                            ),
                    )
                    .when(conn_state != ServerConnState::None, |row| {
                        let dot_color = match conn_state {
                            ServerConnState::Connected => theme::ready(),
                            ServerConnState::SshReady => theme::accent_link(),
                            ServerConnState::Offline => theme::danger(),
                            ServerConnState::Connecting | ServerConnState::None => theme::waiting(),
                        };
                        row.child(
                            div()
                                .h_full()
                                .flex_shrink_0()
                                .px(theme::s(8.0))
                                .hover(|s| s.bg(theme::bg_elevated()))
                                .flex()
                                .items_center()
                                .gap(theme::s(5.0))
                                .child(
                                    div()
                                        .w(theme::s(6.5))
                                        .h(theme::s(6.5))
                                        .rounded(theme::s(4.0))
                                        .flex_shrink_0()
                                        .bg(dot_color),
                                )
                                .child(
                                    div()
                                        .whitespace_nowrap()
                                        .text_size(theme::st(11.0))
                                        .text_color(if conn_state == ServerConnState::Offline {
                                            theme::danger()
                                        } else {
                                            theme::ink_primary()
                                        })
                                        .child(conn_label),
                                ),
                        )
                    })
                    .when(!session_status.is_empty(), |el| {
                        el.child(
                            div()
                                .h_full()
                                .min_w_0()
                                .px(theme::s(8.0))
                                .hover(|s| s.bg(theme::bg_elevated()))
                                .flex()
                                .items_center()
                                .gap(theme::s(5.0))
                                .overflow_hidden()
                                .child(icons::icon(
                                    icons::agent_icon(&session_agent),
                                    12.0,
                                    theme::agent_semantic_colors(&session_agent).1,
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(theme::st(11.0))
                                        .text_color(theme::ink_primary())
                                        .child(SharedString::from(session_status)),
                                ),
                        )
                    })
                    .when(!latency_label.is_empty(), |el| {
                        el.child(
                            div()
                                .h_full()
                                .flex_shrink_0()
                                .px(theme::s(6.0))
                                .flex()
                                .items_center()
                                .whitespace_nowrap()
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(10.5))
                                .text_color(theme::ink_secondary())
                                .child(SharedString::from(latency_label)),
                        )
                    }),
            )
            // Right status items
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .h_full()
                    .pr(theme::s(8.0))
                    .flex()
                    .items_center()
                    .gap(theme::s(2.0))
                    .when_some(
                        match &self.update_status {
                            UpdateStatus::Applied { version, .. } => Some((
                                version
                                    .as_deref()
                                    .map(|v| format!("Update {v} ready — Restart"))
                                    .unwrap_or_else(|| "Update ready — Restart".to_string()),
                                true,
                            )),
                            UpdateStatus::Downloading {
                                bytes_done,
                                bytes_total,
                                ..
                            } => {
                                let tot = (*bytes_total).max(*bytes_done).max(1);
                                let pct = (((*bytes_done as f64) / (tot as f64)) * 100.0)
                                    .round()
                                    .clamp(0.0, 100.0) as u32;
                                Some((format!("Updating {pct}%"), false))
                            }
                            UpdateStatus::Verifying { .. } => Some(("Verifying update...".into(), false)),
                            _ => None,
                        },
                        |el, (upd_txt, can_restart)| {
                            el.child(
                                div()
                                    .id("sb-update-btn")
                                    .h_full()
                                    .px(theme::s(8.0))
                                    .bg(if can_restart {
                                        theme::ready_tint()
                                    } else {
                                        theme::bg_elevated()
                                    })
                                    .hover(|s| s.bg(theme::bg_elevated()))
                                    .active(|s| s.opacity(0.75))
                                    .tooltip(tooltip::tip(
                                        if can_restart {
                                            "Restart SRV Desktop to apply update"
                                        } else {
                                            "View update progress"
                                        },
                                        None,
                                    ))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .whitespace_nowrap()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(if can_restart {
                                        theme::ready()
                                    } else {
                                        theme::accent_link()
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |ws, _, _, cx| {
                                            cx.stop_propagation();
                                            if can_restart {
                                                ws.restart_for_update(cx);
                                            } else {
                                                ws.open_settings_window(Some(SettingsTab::Updates), cx);
                                            }
                                        }),
                                    )
                                    .child(SharedString::from(upd_txt)),
                            )
                        },
                    )
                    .when_some(active_transfer_label, |el, xfer_txt| {
                        let pill = div()
                            .id("sb-xfer-btn")
                            .h_full()
                            .max_w(theme::s(180.0))
                            .overflow_hidden()
                            .px(theme::s(8.0))
                            .bg(if self.transfers_open {
                                theme::bg_list_active()
                            } else {
                                theme::bg_rail()
                            })
                            .hover(|s| s.bg(theme::bg_elevated()))
                            .active(|s| s.opacity(0.75))
                            .tooltip(tooltip::tip("Toggle File Transfers HUD", None))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|ws, _, _, cx| {
                                    cx.stop_propagation();
                                    ws.transfers_open = !ws.transfers_open;
                                    if ws.transfers_open {
                                        ws.transfers_anim_seq = ws.transfers_anim_seq.wrapping_add(1);
                                    }
                                    cx.notify();
                                }),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.0))
                                    .text_color(theme::ready())
                                    .child(SharedString::from(xfer_txt)),
                            );
                        if any_running_xfer && !self.settings.reduced_motion && !theme::reduced_motion() {
                            el.child(pill.with_animation(
                                "xfer-live-pulse",
                                Animation::new(Duration::from_millis(950))
                                    .repeat()
                                    .with_easing(gpui::pulsating_between(0.65, 1.0)),
                                |p, d| p.opacity(d),
                            ))
                        } else {
                            el.child(pill)
                        }
                    })
                    .when_some(editor_pos, |el, pos| {
                        el.child(
                            div()
                                .h_full()
                                .px(theme::s(7.0))
                                .flex()
                                .items_center()
                                .whitespace_nowrap()
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(10.5))
                                .text_color(theme::ink_primary())
                                .child(SharedString::from(pos)),
                        )
                    })
                    .child(
                        div()
                            .id("sb-font-settings-btn")
                            .h_full()
                            .max_w(theme::s(165.0))
                            .overflow_hidden()
                            .px(theme::s(7.0))
                            .hover(|s| s.bg(theme::bg_elevated()))
                            .active(|s| s.opacity(0.75))
                            .tooltip(tooltip::tip(font_tooltip, Some("Ctrl+,")))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|ws, _, _, cx| {
                                    cx.stop_propagation();
                                    ws.open_settings_window(None, cx);
                                }),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.0))
                                    .text_color(theme::ink_secondary())
                                    .child(SharedString::from(font_label)),
                            ),
                    )
                    .child(
                        div()
                            .id("sb-version-btn")
                            .h_full()
                            .px(theme::s(6.0))
                            .hover(|s| s.bg(theme::bg_elevated()).text_color(theme::ink_bright()))
                            .active(|s| s.opacity(0.75))
                            .tooltip(tooltip::tip("Click to check & install SRV updates (1-click)", None))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .whitespace_nowrap()
                            .font_family(theme::mono_font_family())
                            .text_size(theme::st(10.0))
                            .text_color(theme::ink_muted())
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|ws, _, _, cx| {
                                    cx.stop_propagation();
                                    if matches!(ws.update_status, UpdateStatus::ManualAction { .. }) {
                                        ws.open_settings_window(Some(SettingsTab::Updates), cx);
                                    } else {
                                        ws.check_for_updates(true, cx);
                                    }
                                }),
                            )
                            .child(SharedString::from(format!("v{}", updater::app_version()))),
                    )
                    .when_some(telemetry_stats, |el, (cpu_s, cpu_p, ram_s, ram_p, disk_s, disk_p)| {
                        let cpu_pts = self
                            .cpu_history
                            .get(&self.active_server)
                            .map(|h| h.normalized_points());
                        let ram_pts = self
                            .ram_history
                            .get(&self.active_server)
                            .map(|h| h.normalized_points());
                        el.child(
                            div()
                                .h_full()
                                .px(theme::s(7.0))
                                .flex()
                                .items_center()
                                .gap(theme::s(9.0))
                                .child(status_stat_meter("CPU", cpu_s, cpu_p, cpu_pts))
                                .child(status_stat_meter("RAM", ram_s, ram_p, ram_pts))
                                .child(status_stat_meter("Disk", disk_s, disk_p, None)),
                        )
                    })
                    .child(
                        div()
                            .id("sb-composer-btn")
                            .flex_shrink_0()
                            .h_full()
                            .px(theme::s(7.0))
                            .hover(|s| s.bg(theme::bg_elevated()))
                            .active(|s| s.opacity(0.75))
                            .tooltip(tooltip::tip(
                                "Toggle Multi-line Prompt Composer",
                                Some("Ctrl+Shift+M"),
                            ))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .whitespace_nowrap()
                            .text_size(theme::st(11.0))
                            .text_color(if self.composer_open {
                                theme::ink_bright()
                            } else {
                                theme::ink_primary()
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|ws, _, window, cx| {
                                    cx.stop_propagation();
                                    ws.toggle_composer(window, cx);
                                }),
                            )
                            .child("Composer"),
                    )
                    .child(
                        div()
                            .id("sb-shortcuts-btn")
                            .flex_shrink_0()
                            .h_full()
                            .px(theme::s(7.0))
                            .bg(if self.shortcuts_modal {
                                theme::bg_list_active()
                            } else {
                                theme::bg_rail()
                            })
                            .hover(|s| s.bg(theme::bg_elevated()).text_color(theme::ink_bright()))
                            .active(|s| s.opacity(0.75))
                            .tooltip(tooltip::tip("Keyboard Shortcuts", Some("Ctrl+Shift+?")))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .font_family(theme::mono_font_family())
                            .text_size(theme::st(11.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(if self.shortcuts_modal {
                                theme::ink_bright()
                            } else {
                                theme::ink_secondary()
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|ws, _, w, cx| {
                                    cx.stop_propagation();
                                    ws.shortcuts_modal = !ws.shortcuts_modal;
                                    if ws.shortcuts_modal {
                                        ws.modal_trap_focus.focus(w);
                                    } else {
                                        ws.restore_focus(w, cx);
                                    }
                                    cx.notify();
                                }),
                            )
                            .child("?"),
                    )
                    .child(
                        div()
                            .id("sb-bell-btn")
                            .flex_shrink_0()
                            .h_full()
                            .px(theme::s(7.0))
                            .hover(|s| s.bg(theme::bg_elevated()))
                            .active(|s| s.opacity(0.75))
                            .tooltip(tooltip::tip(
                                if !self.settings.notify_on_waiting && !self.settings.notify_sound {
                                    "Notifications & Sounds Muted · Click for Settings · Right-click to toggle sound"
                                } else if !self.settings.notify_sound {
                                    "Sounds Muted · Click for Notification Settings · Right-click to unmute"
                                } else {
                                    "Notifications & Sounds Settings · Right-click to mute sound"
                                },
                                None,
                            ))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(theme::s(4.0))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|ws, _, _, cx| {
                                    cx.stop_propagation();
                                    ws.open_settings_window(Some(SettingsTab::Notifications), cx);
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(|ws, _, _, cx| {
                                    cx.stop_propagation();
                                    ws.settings.notify_sound = !ws.settings.notify_sound;
                                    let _ = settings::save_atomic(&ws.settings_path, &ws.settings);
                                    let msg = if ws.settings.notify_sound {
                                        "Alert sounds enabled"
                                    } else {
                                        "Alert sounds muted"
                                    };
                                    ws.show_toast(msg, false, cx);
                                    cx.notify();
                                }),
                            )
                            .child(icons::icon(
                                icons::BELL,
                                13.0,
                                if waiting_cnt > 0 {
                                    theme::waiting()
                                } else if !self.settings.notify_sound || !self.settings.notify_on_waiting {
                                    theme::ink_muted()
                                } else {
                                    theme::ink_primary()
                                },
                            ))
                            .when(!self.settings.notify_on_waiting && !self.settings.notify_sound, |el| {
                                el.child(
                                    div()
                                        .whitespace_nowrap()
                                        .text_size(theme::st(10.5))
                                        .text_color(theme::ink_muted())
                                        .child("OFF"),
                                )
                            })
                            .when(self.settings.notify_on_waiting && !self.settings.notify_sound, |el| {
                                el.child(
                                    div()
                                        .whitespace_nowrap()
                                        .text_size(theme::st(10.5))
                                        .text_color(theme::ink_muted())
                                        .child("MUTE"),
                                )
                            })
                            .when(waiting_cnt > 0, |el| {
                                el.child(
                                    div()
                                        .whitespace_nowrap()
                                        .text_size(theme::st(10.5))
                                        .text_color(theme::waiting())
                                        .child(SharedString::from(waiting_cnt.to_string())),
                                )
                            }),
                    ),
            )
    }

    fn render_new_session_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let agents = self.available_agents(&self.active_server);

        let current_root = (self.file_tree.server_host == self.active_server
            && !self.file_tree.root_path.trim().is_empty())
        .then_some(self.file_tree.root_path.as_str());
        let recent_dirs = self
            .settings
            .recent_dirs
            .get(&self.active_server)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let live_sessions = self
            .sessions_by_server
            .get(&self.active_server)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let pinned_dirs = self
            .config
            .server_by_host(&self.active_server)
            .map(|s| s.pinned_dirs.as_slice())
            .unwrap_or(&[]);
        let quick_dirs = collect_quick_dirs(current_root, recent_dirs, live_sessions, pinned_dirs);

        let selected_agent_label = agents
            .iter()
            .find(|(id, _)| *id == self.new_session_modal.selected_agent)
            .map(|(_, name)| name.clone())
            .unwrap_or_else(|| "Session".to_string());
        let current_dir_val = self.new_session_modal.dir_input.read(cx).value.trim().to_string();

        div()
            .id("new-sess-backdrop")
            .absolute()
            .inset_0()
            .bg(theme::bg_overlay())
            .flex()
            .justify_center()
            .items_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|ws, _, w, cx| {
                    cx.stop_propagation();
                    if ws.new_session_modal.creating {
                        return;
                    }
                    ws.new_session_modal.open = false;
                    ws.restore_focus(w, cx);
                    cx.notify();
                }),
            )
            .child(ui::maybe_animate(
                div()
                    .w(theme::s(530.0))
                    .bg(theme::glass_surface())
                    .border_1()
                    .border_color(theme::border_widget())
                    .rounded(theme::s(16.0))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .h(theme::s(44.0))
                            .px(theme::s(16.0))
                            .bg(theme::bg_rail())
                            .border_b_1()
                            .border_color(theme::border_subtle())
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(theme::s(9.0))
                                    .child(sidebar::render_srv_brand_badge(20.0))
                                    .child(
                                        div()
                                            .text_size(theme::st(13.0))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(theme::ink_bright())
                                            .child(SharedString::from(format!(
                                                "New Session — {}",
                                                self.active_server
                                            ))),
                                    ),
                            )
                            .child(titlebar_icon_btn(
                                "ns-close",
                                "Close",
                                Some("Esc"),
                                icons::CLOSE,
                                false,
                                cx.listener(|ws, _, w, cx| {
                                    ws.new_session_modal.open = false;
                                    ws.restore_focus(w, cx);
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(
                        div()
                            .p(theme::s(16.0))
                            .flex()
                            .flex_col()
                            .gap(theme::s(14.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(theme::s(6.0))
                                    .child(
                                        div()
                                            .text_size(theme::st(10.5))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(theme::ink_muted())
                                            .child("AGENT / SHELL PROFILE"),
                                    )
                                    .child(div().flex().flex_wrap().gap(theme::s(6.0)).children(
                                        agents.into_iter().map(|(id, name)| {
                                            let active = self.new_session_modal.selected_agent == id;
                                            let id_c = id.clone();
                                            let ico_path = icons::agent_icon(&id);
                                            div()
                                                .id(SharedString::from(format!("ns-agent-{id}")))
                                                .px(theme::s(11.0))
                                                .py(theme::s(6.0))
                                                .rounded(theme::s(9.0))
                                                .bg(if active {
                                                    theme::bg_list_active()
                                                } else {
                                                    theme::bg_input()
                                                })
                                                .border_1()
                                                .border_color(if active {
                                                    theme::accent()
                                                } else {
                                                    theme::border_strong()
                                                })
                                                .tab_index(0)
                                                .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                                .hover(|s| {
                                                    if active {
                                                        s.bg(theme::bg_list_active())
                                                    } else {
                                                        s.bg(theme::bg_input_hover())
                                                    }
                                                })
                                                .active(|s| s.opacity(0.78))
                                                .flex()
                                                .items_center()
                                                .gap(theme::s(6.0))
                                                .text_size(theme::st(12.0))
                                                .font_weight(if active {
                                                    gpui::FontWeight::SEMIBOLD
                                                } else {
                                                    gpui::FontWeight::NORMAL
                                                })
                                                .text_color(if active {
                                                    theme::ink_bright()
                                                } else {
                                                    theme::ink_primary()
                                                })
                                                .cursor_pointer()
                                                .on_click(cx.listener(move |ws, _, _, cx| {
                                                    cx.stop_propagation();
                                                    ws.new_session_modal.selected_agent =
                                                        id_c.clone();
                                                    cx.notify();
                                                }))
                                                .child(icons::icon(
                                                    ico_path,
                                                    13.0,
                                                    theme::agent_semantic_colors(&id).1,
                                                ))
                                                .child(SharedString::from(name))
                                        }),
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(theme::s(6.0))
                                    .child(
                                        div()
                                            .text_size(theme::st(10.5))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(theme::ink_muted())
                                            .child("WORKING DIRECTORY"),
                                    )
                                    .child(self.new_session_modal.dir_input.clone())
                                    .child(div().flex().flex_wrap().gap(theme::s(5.0)).children(
                                        quick_dirs.into_iter().enumerate().map(|(qidx, d)| {
                                            let is_cur = current_dir_val == d;
                                            let d_c = d.clone();
                                            div()
                                                .id(SharedString::from(format!("ns-qdir-{qidx}")))
                                                .px(theme::s(8.0))
                                                .py(theme::s(3.0))
                                                .rounded(theme::s(6.0))
                                                .bg(if is_cur {
                                                    theme::bg_list_active()
                                                } else {
                                                    theme::bg_input()
                                                })
                                                .border_1()
                                                .border_color(if is_cur {
                                                    theme::accent()
                                                } else {
                                                    theme::border_strong()
                                                })
                                                .tab_index(0)
                                                .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                                .hover(|s| {
                                                    if is_cur {
                                                        s.bg(theme::bg_list_active())
                                                    } else {
                                                        s.bg(theme::bg_input_hover())
                                                    }
                                                })
                                                .active(|s| s.opacity(0.78))
                                                .flex()
                                                .items_center()
                                                .gap(theme::s(5.0))
                                                .font_family(theme::mono_font_family())
                                                .text_size(theme::st(11.0))
                                                .text_color(if is_cur {
                                                    theme::ink_bright()
                                                } else {
                                                    theme::ink_primary()
                                                })
                                                .cursor_pointer()
                                                .on_click(cx.listener(move |ws, _, _, cx| {
                                                    cx.stop_propagation();
                                                    ws.new_session_modal.dir_input.update(
                                                        cx,
                                                        |i, cx| i.set_value(d_c.clone(), cx),
                                                    );
                                                }))
                                                .child(icons::icon(
                                                    icons::FOLDER,
                                                    11.5,
                                                    theme::folder_tint(),
                                                ))
                                                .child(SharedString::from(d))
                                        }),
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(theme::s(6.0))
                                    .child(
                                        div()
                                            .text_size(theme::st(10.5))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(theme::ink_muted())
                                            .child("SESSION NAME (OPTIONAL)"),
                                    )
                                    .child(self.new_session_modal.name_input.clone()),
                            )
                            .when_some(self.new_session_modal.error.clone(), |el, err| {
                                el.child(
                                    div()
                                        .px(theme::s(8.0))
                                        .py(theme::s(5.0))
                                        .rounded(theme::s(6.0))
                                        .bg(theme::danger_tint())
                                        .border_1()
                                        .border_color(theme::danger())
                                        .text_size(theme::st(11.5))
                                        .text_color(theme::danger())
                                        .child(SharedString::from(err)),
                                )
                            }),
                    )
                    .child(
                        div()
                            .px(theme::s(16.0))
                            .py(theme::s(10.0))
                            .border_t_1()
                            .border_color(theme::border_subtle())
                            .bg(theme::bg_rail())
                            .flex()
                            .justify_end()
                            .gap(theme::s(8.0))
                            .child(secondary_btn(
                                "Cancel",
                                cx.listener(|ws, _, w, cx| {
                                    ws.new_session_modal.open = false;
                                    ws.restore_focus(w, cx);
                                    cx.notify();
                                }),
                            ))
                            .child(
                                div()
                                    .id("new-sess-launch-btn")
                                    .px(theme::s(16.0))
                                    .py(theme::s(6.0))
                                    .rounded(theme::s(8.0))
                                    .bg(theme::btn_primary_bg())
                                    .hover(|s| s.bg(theme::btn_primary_hover()))
                                    .tab_index(0)
                                    .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                    .text_size(theme::st(12.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme::btn_primary_fg())
                                    .cursor_pointer()
                                    .on_click(cx.listener(|ws, _, window, cx| {
                                        cx.stop_propagation();
                                        ws.submit_new_session(window, cx);
                                    }))
                                    .child(SharedString::from(if self.new_session_modal.creating {
                                        "Launching...".to_string()
                                    } else {
                                        format!("Launch {selected_agent_label}")
                                    })),
                            ),
                    ),
                "new-sess-enter",
                Animation::new(Duration::from_millis(210)).with_easing(theme::ease_apple_spring),
                |el, d| el.opacity(0.15 + 0.85 * d).mt(theme::s((1.0 - d) * 6.0)),
            ))
            .into_any_element()
    }

    fn render_rename_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("rename-backdrop")
            .absolute()
            .inset_0()
            .bg(theme::bg_overlay())
            .flex()
            .justify_center()
            .items_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|ws, _, w, cx| {
                    cx.stop_propagation();
                    ws.rename_modal.open = false;
                    ws.restore_focus(w, cx);
                    cx.notify();
                }),
            )
            .child(ui::maybe_animate(
                div()
                    .w(theme::s(420.0))
                    .bg(theme::bg_canvas())
                    .border_1()
                    .border_color(theme::border_widget())
                    .rounded(theme::s(12.0))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .h(theme::s(38.0))
                            .px(theme::s(16.0))
                            .bg(theme::bg_rail())
                            .border_b_1()
                            .border_color(theme::border_subtle())
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(theme::st(13.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme::ink_bright())
                                    .child("Rename Session"),
                            )
                            .child(titlebar_icon_btn(
                                "ren-close",
                                "Close",
                                Some("Esc"),
                                icons::CLOSE,
                                false,
                                cx.listener(|ws, _, w, cx| {
                                    ws.rename_modal.open = false;
                                    ws.restore_focus(w, cx);
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(div().p(theme::s(14.0)).child(self.rename_modal.input.clone()))
                    .child(
                        div()
                            .px(theme::s(16.0))
                            .py(theme::s(10.0))
                            .bg(theme::bg_rail())
                            .border_t_1()
                            .border_color(theme::border_subtle())
                            .flex()
                            .justify_end()
                            .gap(theme::s(8.0))
                            .child(secondary_btn(
                                "Cancel",
                                cx.listener(|ws, _, w, cx| {
                                    ws.rename_modal.open = false;
                                    ws.restore_focus(w, cx);
                                    cx.notify();
                                }),
                            ))
                            .child(
                                div()
                                    .id("rename-modal-save-btn")
                                    .px(theme::s(14.0))
                                    .py(theme::s(5.0))
                                    .rounded(theme::s(6.0))
                                    .bg(theme::btn_primary_bg())
                                    .hover(|s| s.bg(theme::btn_primary_hover()))
                                    .active(|s| s.opacity(0.75))
                                    .tab_index(0)
                                    .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                    .text_size(theme::st(12.0))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(theme::btn_primary_fg())
                                    .cursor_pointer()
                                    .on_click(cx.listener(|ws, _, w, cx| {
                                        cx.stop_propagation();
                                        ws.submit_rename(w, cx);
                                    }))
                                    .child("Save"),
                            ),
                    ),
                "rename-enter",
                Animation::new(Duration::from_millis(120)).with_easing(theme::ease_out_cubic),
                |el, d| el.opacity(0.25 + 0.75 * d),
            ))
            .into_any_element()
    }

    fn render_file_prompt_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let (title, icon, context_line, submit_lbl) = match &self.file_prompt_modal.kind {
            FilePromptKind::NewFile { dir } => (
                "New File",
                icons::NEW_FILE,
                format!("Create in {dir}"),
                "Create File",
            ),
            FilePromptKind::NewFolder { dir } => (
                "New Folder",
                icons::NEW_FOLDER,
                format!("Create in {dir}"),
                "Create Folder",
            ),
            FilePromptKind::Rename { old_path } => (
                "Rename",
                icons::EDIT,
                format!("Current: {old_path}"),
                "Rename",
            ),
        };

        div()
            .id("file-prompt-backdrop")
            .absolute()
            .inset_0()
            .bg(theme::bg_overlay())
            .flex()
            .justify_center()
            .items_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|ws, _, w, cx| {
                    cx.stop_propagation();
                    let cur = ws.file_prompt_modal.input.read(cx).value.trim().to_string();
                    let dirty = match &ws.file_prompt_modal.kind {
                        FilePromptKind::NewFile { .. } | FilePromptKind::NewFolder { .. } => {
                            !cur.is_empty()
                        }
                        FilePromptKind::Rename { old_path } => {
                            let initial = old_path
                                .trim_end_matches('/')
                                .rsplit('/')
                                .next()
                                .unwrap_or("");
                            cur != initial
                        }
                    };
                    if ws.file_prompt_modal.submitting || dirty {
                        return;
                    }
                    ws.file_prompt_modal.open = false;
                    ws.restore_focus(w, cx);
                    cx.notify();
                }),
            )
            .child(ui::maybe_animate(
                div()
                    .w(theme::s(440.0))
                    .bg(theme::bg_canvas())
                    .border_1()
                    .border_color(theme::border_widget())
                    .rounded(theme::s(12.0))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .h(theme::s(38.0))
                            .px(theme::s(16.0))
                            .bg(theme::bg_rail())
                            .border_b_1()
                            .border_color(theme::border_subtle())
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(theme::s(8.0))
                                    .child(icons::icon(icon, 15.0, theme::accent_link()))
                                    .child(
                                        div()
                                            .text_size(theme::st(13.0))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(theme::ink_bright())
                                            .child(title),
                                    ),
                            )
                            .child(titlebar_icon_btn(
                                "fp-close",
                                "Close",
                                Some("Esc"),
                                icons::CLOSE,
                                false,
                                cx.listener(|ws, _, w, cx| {
                                    ws.file_prompt_modal.open = false;
                                    ws.restore_focus(w, cx);
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(
                        div()
                            .p(theme::s(14.0))
                            .flex()
                            .flex_col()
                            .gap(theme::s(8.0))
                            .child(
                                div()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.5))
                                    .text_color(theme::ink_muted())
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .child(SharedString::from(context_line)),
                            )
                            .child(self.file_prompt_modal.input.clone())
                            .when_some(self.file_prompt_modal.error.clone(), |el, err| {
                                el.child(
                                    div()
                                        .px(theme::s(8.0))
                                        .py(theme::s(5.0))
                                        .rounded(theme::s(6.0))
                                        .bg(theme::danger_tint())
                                        .border_1()
                                        .border_color(theme::danger())
                                        .text_size(theme::st(11.0))
                                        .text_color(theme::danger())
                                        .child(SharedString::from(err)),
                                )
                            }),
                    )
                    .child(
                        div()
                            .px(theme::s(16.0))
                            .py(theme::s(10.0))
                            .bg(theme::bg_rail())
                            .border_t_1()
                            .border_color(theme::border_subtle())
                            .flex()
                            .justify_end()
                            .gap(theme::s(8.0))
                            .child(secondary_btn(
                                "Cancel",
                                cx.listener(|ws, _, w, cx| {
                                    ws.file_prompt_modal.open = false;
                                    ws.restore_focus(w, cx);
                                    cx.notify();
                                }),
                            ))
                            .child(
                                div()
                                    .id("file-prompt-submit-btn")
                                    .px(theme::s(14.0))
                                    .py(theme::s(5.0))
                                    .rounded(theme::s(6.0))
                                    .bg(theme::btn_primary_bg())
                                    .hover(|s| s.bg(theme::btn_primary_hover()))
                                    .active(|s| s.opacity(0.75))
                                    .tab_index(0)
                                    .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                    .text_size(theme::st(12.0))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(theme::btn_primary_fg())
                                    .cursor_pointer()
                                    .on_click(cx.listener(|ws, _, w, cx| {
                                        cx.stop_propagation();
                                        ws.submit_file_prompt(w, cx);
                                    }))
                                    .child(if self.file_prompt_modal.submitting {
                                        "Working..."
                                    } else {
                                        submit_lbl
                                    }),
                            ),
                    ),
                "fp-enter",
                Animation::new(Duration::from_millis(120)).with_easing(theme::ease_out_cubic),
                |el, d| el.opacity(0.25 + 0.75 * d),
            ))
            .into_any_element()
    }

    fn render_confirm_modal(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.confirm_modal_in_window(window) {
            return None;
        }
        let modal = self.confirm_modal.as_ref()?;
        Some(render_confirm_modal_view(
            modal,
            self.settings.reduced_motion,
            cx.entity().clone(),
            self.confirm_modal_focus_handles(),
        ))
    }

    fn render_shortcuts_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let card = div()
            .w(theme::s(620.0))
            .max_h(theme::s(560.0))
            .bg(theme::bg_canvas())
            .border_1()
            .border_color(theme::border_widget())
            .rounded(theme::s(12.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .h(theme::s(40.0))
                    .px(theme::s(16.0))
                    .bg(theme::bg_rail())
                    .border_b_1()
                    .border_color(theme::border_subtle())
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme::s(8.0))
                            .child(icons::icon(icons::TERMINAL, 14.5, theme::accent_link()))
                            .child(
                                div()
                                    .text_size(theme::st(13.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme::ink_bright())
                                    .child("Keyboard Shortcuts"),
                            ),
                    )
                    .child(titlebar_icon_btn(
                        "sc-close",
                        "Close",
                        Some("Esc"),
                        icons::CLOSE,
                        false,
                        cx.listener(|ws, _, w, cx| {
                            ws.shortcuts_modal = false;
                            ws.restore_focus(w, cx);
                            cx.notify();
                        }),
                    )),
            )
            .child(
                div()
                    .id("shortcuts-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(theme::s(16.0))
                    .flex()
                    .flex_col()
                    .gap(theme::s(14.0))
                    .child(
                        div()
                            .flex()
                            .gap(theme::s(20.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(theme::s(14.0))
                                    .child(shortcut_group(
                                        "Workbench",
                                        &[
                                            ("Command Palette", "Ctrl+Shift+P"),
                                            ("Command Palette (alt)", "F1"),
                                            ("New Session", "Ctrl+Shift+N"),
                                            ("Toggle Explorer", "Ctrl+Shift+B"),
                                            ("Split View", "Ctrl+\\"),
                                            ("Split View (alt)", "Ctrl+Shift+D · Alt+Shift+N"),
                                            ("Pop Out / Dock Files", "Ctrl+Shift+O"),
                                            ("Remote Browser Window", "Ctrl+Shift+U"),
                                            ("Prompt Composer", "Ctrl+Shift+M"),
                                            ("Settings & Themes", "Ctrl+,"),
                                            ("Keyboard Shortcuts", "Ctrl+Shift+?"),
                                        ],
                                    )),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(theme::s(14.0))
                                    .child(shortcut_group(
                                        "Tabs & Navigation",
                                        if cfg!(target_os = "macos") {
                                            &[
                                                ("Next Tab", "Ctrl+Tab"),
                                                ("Previous Tab", "Ctrl+Shift+Tab"),
                                                ("Jump to Tab 1–9", "Alt+1"),
                                                ("Close Tab", "Ctrl+W"),
                                                ("Close Window", "Ctrl+Shift+W"),
                                                ("Rename Session", "Alt+R"),
                                            ]
                                        } else {
                                            &[
                                                ("Next Tab", "Ctrl+Tab"),
                                                ("Previous Tab", "Ctrl+Shift+Tab"),
                                                ("Jump to Tab 1–9", "Alt+1"),
                                                ("Close Tab (Main)", "Ctrl+Shift+W"),
                                                ("Close Tab (Files Window)", "Ctrl+W"),
                                                ("Rename Session", "Alt+R"),
                                            ]
                                        },
                                    ))
                                    .child(shortcut_group(
                                        "Editor & Terminal",
                                        &[
                                            ("Save File", "Ctrl+S"),
                                            ("Find in File", "Ctrl+F"),
                                            ("Copy Selection", "Ctrl+Shift+C"),
                                            ("Paste Text / Screenshot", "Ctrl+V"),
                                            ("Zoom Font", "Ctrl+="),
                                            ("Zoom UI Scale", "Ctrl+Shift+="),
                                        ],
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .px(theme::s(10.0))
                            .py(theme::s(7.0))
                            .rounded(theme::s(7.0))
                            .bg(theme::bg_rail())
                            .border_1()
                            .border_color(theme::border_subtle())
                            .text_size(theme::st(11.0))
                            .text_color(theme::ink_secondary())
                            .child(if cfg!(target_os = "macos") {
                                "App commands use ⌘; raw terminal keys (⌃C, ⌃D, ⌃W, ⌃B, ⌃K, ⌃N) pass directly to bash, vim, and tmux."
                            } else {
                                "Raw terminal keys (Ctrl+C, Ctrl+D, Ctrl+W, Ctrl+B, Ctrl+K, Ctrl+N) pass directly to bash, vim, and tmux."
                            }),
                    ),
            )
            .child(
                div()
                    .px(theme::s(16.0))
                    .py(theme::s(10.0))
                    .bg(theme::bg_rail())
                    .border_t_1()
                    .border_color(theme::border_subtle())
                    .flex()
                    .justify_end()
                    .child(secondary_btn(
                        "Close",
                        cx.listener(|ws, _, w, cx| {
                            ws.shortcuts_modal = false;
                            ws.restore_focus(w, cx);
                            cx.notify();
                        }),
                    )),
            );

        let card_el = if self.settings.reduced_motion || theme::reduced_motion() {
            card.into_any_element()
        } else {
            card.with_animation(
                "shortcuts-enter",
                Animation::new(Duration::from_millis(120)).with_easing(theme::ease_out_cubic),
                |el, d| el.opacity(0.25 + 0.75 * d),
            )
            .into_any_element()
        };

        div()
            .id("shortcuts-backdrop")
            .absolute()
            .inset_0()
            .bg(theme::bg_overlay())
            .flex()
            .justify_center()
            .items_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|ws, _, w, cx| {
                    cx.stop_propagation();
                    ws.shortcuts_modal = false;
                    ws.restore_focus(w, cx);
                    cx.notify();
                }),
            )
            .child(card_el)
            .into_any_element()
    }

    fn render_global_toast(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.toasts.is_empty() {
            return None;
        }
        let toast_bottom = if !cfg!(target_os = "macos")
            && self.transfers_open
            && !self.transfers.is_empty()
        {
            let popover_h = (52.0 + self.transfers.len() as f32 * 74.0).min(324.0);
            30.0 + popover_h + 12.0
        } else {
            36.0
        };
        let ws_ent = cx.entity().downgrade();
        Some(
            div()
                .id("global-toast-stack")
                .absolute()
                .bottom(theme::s(toast_bottom))
                .right(theme::s(16.0))
                .flex()
                .flex_col()
                .items_end()
                .gap(theme::s(2.0))
                .children(self.toasts.iter().map(|t| {
                    let id = t.id;
                    let target = t.target_session.clone();
                    let restart_on_click = t.restart_on_click;
                    let ws_h = ws_ent.clone();
                    let ws_c = ws_ent.clone();
                    let ws_d = ws_ent.clone();
                    notification_overlay::render_toast_card(
                        t,
                        "toast",
                        move |_, _, cx| {
                            if let Some(ent) = ws_h.upgrade() {
                                ent.update(cx, |_, cx| cx.notify());
                            }
                        },
                        move |window, cx| {
                            if let Some(ent) = ws_c.upgrade() {
                                ent.update(cx, |ws, cx| {
                                    if restart_on_click {
                                        ws.restart_for_update(cx);
                                        return;
                                    }
                                    if let Some((ref h, ref sid)) = target {
                                        ws.jump_to_notification_session(h, sid, window, cx);
                                    }
                                    ws.dismiss_toast(id, cx);
                                });
                            }
                        },
                        move |_, cx| {
                            if let Some(ent) = ws_d.upgrade() {
                                ent.update(cx, |ws, cx| ws.dismiss_toast(id, cx));
                            }
                        },
                    )
                }))
                .into_any_element(),
        )
    }

    fn resolve_island_waiting(&mut self, active_sid: Option<&str>) -> Option<(String, SessionInfo)> {
        let mut first_match: Option<(String, SessionInfo)> = None;
        let mut dismissed_still_waiting = false;
        let dismissed = self.island_dismissed_sid.as_deref();

        // Check active server first so local workspace alerts take priority.
        let mut hosts: Vec<&String> = Vec::with_capacity(self.sessions_by_server.len());
        if self.sessions_by_server.contains_key(&self.active_server) {
            hosts.push(&self.active_server);
        }
        for h in self.sessions_by_server.keys() {
            if h != &self.active_server {
                hosts.push(h);
            }
        }
        for host in hosts {
            if let Some(list) = self.sessions_by_server.get(host) {
                for s in list {
                    if s.exited || !s.waiting {
                        continue;
                    }
                    if dismissed == Some(s.id.as_str()) {
                        dismissed_still_waiting = true;
                        continue;
                    }
                    if active_sid == Some(s.id.as_str()) {
                        continue;
                    }
                    if first_match.is_none() {
                        first_match = Some((host.clone(), s.clone()));
                    }
                }
            }
        }
        if dismissed.is_some() && !dismissed_still_waiting {
            self.island_dismissed_sid = None;
        }
        first_match
    }

    fn render_dynamic_island(
        &self,
        waiting_alert: Option<(String, SessionInfo)>,
        bottom_offset_px: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let spring_v = self.island_spring.value.clamp(0.0, 1.0);
        if spring_v <= 0.02 {
            return None;
        }
        let no_motion = self.settings.reduced_motion || theme::reduced_motion();
        let running_xfer = self
            .transfers
            .iter()
            .find(|t| t.state == TransferState::Running);

        enum IslandKind {
            Transfer {
                label: String,
                pct: String,
                speed: String,
                spark: Vec<(f32, f32)>,
            },
            Update {
                label: String,
                can_restart: bool,
            },
            Waiting {
                host: String,
                sid: String,
                agent: String,
                title: String,
            },
        }

        let payload = if let Some(t) = running_xfer {
            let arrow = if t.direction == TransferDir::Download {
                "↓"
            } else {
                "↑"
            };
            IslandKind::Transfer {
                label: format!("{arrow} {}", t.name),
                pct: format!("{:.0}%", (t.progress() * 100.0).clamp(0.0, 100.0)),
                speed: transfer_engine::format_speed(t.speed_bps),
                spark: if !self.transfer_speed_history.is_empty() {
                    self.transfer_speed_history.normalized_points()
                } else {
                    Vec::new()
                },
            }
        } else if let UpdateStatus::Applied { version, .. } = &self.update_status {
            let v = version.as_deref().unwrap_or("new");
            IslandKind::Update {
                label: format!("Update {v} ready · Restart"),
                can_restart: true,
            }
        } else if let UpdateStatus::Downloading {
            bytes_done,
            bytes_total,
            ..
        } = &self.update_status
        {
            let tot = (*bytes_total).max(*bytes_done).max(1);
            let pct = (((*bytes_done as f64) / (tot as f64)) * 100.0)
                .round()
                .clamp(0.0, 100.0) as u32;
            IslandKind::Update {
                label: format!("Downloading update · {pct}%"),
                can_restart: false,
            }
        } else if let Some((host, sess)) = waiting_alert {
            IslandKind::Waiting {
                host,
                sid: sess.id.clone(),
                agent: sess.agent.clone(),
                title: sess.display_title(),
            }
        } else {
            return None;
        };

        let accent_col = match &payload {
            IslandKind::Transfer { .. } => theme::ready(),
            IslandKind::Update { can_restart, .. } => {
                if *can_restart {
                    theme::ready()
                } else {
                    theme::accent_link()
                }
            }
            IslandKind::Waiting { agent, .. } => theme::agent_semantic_colors(agent).1,
        };
        let mut border_col = accent_col;
        border_col.a = 0.45;
        let mut fill_tint = accent_col;
        fill_tint.a = 0.22;

        let capsule = match payload {
            IslandKind::Transfer {
                label,
                pct,
                speed,
                spark,
            } => div()
                .id("dynamic-island-xfer")
                .relative()
                .overflow_hidden()
                .h(theme::s(28.0))
                .max_w(theme::s(360.0))
                .px(theme::s(11.0))
                .rounded_full()
                .bg(theme::glass_surface())
                .border_1()
                .border_color(border_col)
                .shadow_lg()
                .cursor_pointer()
                .hover(|s| s.bg(theme::bg_elevated()))
                .flex()
                .items_center()
                .gap(theme::s(7.0))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|ws, _, _, cx| {
                        cx.stop_propagation();
                        ws.transfers_open = !ws.transfers_open;
                        if ws.transfers_open {
                            ws.transfers_anim_seq = ws.transfers_anim_seq.wrapping_add(1);
                        }
                        cx.notify();
                    }),
                )
                .when(!no_motion, |el| {
                    el.child(motion::render_cursor_glint(0.5, 0.0, accent_col, theme::s(14.0)))
                })
                .child(
                    div()
                        .w(theme::s(6.0))
                        .h(theme::s(6.0))
                        .rounded_full()
                        .flex_shrink_0()
                        .bg(accent_col),
                )
                .child(
                    div()
                        .min_w_0()
                        .max_w(theme::s(140.0))
                        .truncate()
                        .text_size(theme::st(11.0))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(theme::ink_bright())
                        .child(SharedString::from(label)),
                )
                .when(spark.len() >= 2, |row| {
                    row.child(motion::render_sparkline(
                        spark,
                        theme::s(36.0),
                        theme::s(14.0),
                        accent_col,
                        fill_tint,
                    ))
                })
                .child(
                    div()
                        .flex_shrink_0()
                        .whitespace_nowrap()
                        .font_family(theme::mono_font_family())
                        .text_size(theme::st(10.5))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(accent_col)
                        .child(SharedString::from(format!("{pct} · {speed}"))),
                ),
            IslandKind::Update { label, can_restart } => div()
                .id("dynamic-island-update")
                .relative()
                .overflow_hidden()
                .h(theme::s(28.0))
                .max_w(theme::s(320.0))
                .px(theme::s(12.0))
                .rounded_full()
                .bg(theme::glass_surface())
                .border_1()
                .border_color(border_col)
                .shadow_lg()
                .cursor_pointer()
                .hover(|s| s.bg(theme::bg_elevated()))
                .flex()
                .items_center()
                .gap(theme::s(7.0))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |ws, _, _, cx| {
                        cx.stop_propagation();
                        if can_restart {
                            ws.restart_for_update(cx);
                        } else {
                            ws.open_settings_window(Some(SettingsTab::Updates), cx);
                        }
                    }),
                )
                .when(!no_motion, |el| {
                    el.child(motion::render_cursor_glint(0.5, 0.0, accent_col, theme::s(14.0)))
                })
                .child(
                    div()
                        .w(theme::s(6.0))
                        .h(theme::s(6.0))
                        .rounded_full()
                        .flex_shrink_0()
                        .bg(accent_col),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(theme::st(11.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme::ink_bright())
                        .child(SharedString::from(label)),
                ),
            IslandKind::Waiting {
                host,
                sid,
                agent,
                title,
            } => {
                let h_jump = host.clone();
                let s_jump = sid.clone();
                let s_dis = sid.clone();
                let wait_badge = ui::maybe_animate(
                    div()
                        .px(theme::s(5.0))
                        .py(theme::s(1.0))
                        .rounded_full()
                        .flex_shrink_0()
                        .bg(theme::waiting_tint())
                        .font_family(theme::mono_font_family())
                        .text_size(theme::st(9.5))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme::waiting())
                        .child("WAIT"),
                    SharedString::from(format!("island-wait-pulse-{sid}")),
                    Animation::new(Duration::from_millis(1400))
                        .repeat()
                        .with_easing(gpui::pulsating_between(0.72, 1.0)),
                    |el, d| el.opacity(d),
                );
                div()
                    .id("dynamic-island-wait")
                    .relative()
                    .overflow_hidden()
                    .h(theme::s(28.0))
                    .max_w(theme::s(340.0))
                    .pl(theme::s(10.0))
                    .pr(theme::s(6.0))
                    .rounded_full()
                    .bg(theme::glass_surface())
                    .border_1()
                    .border_color(border_col)
                    .shadow_lg()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::bg_elevated()))
                    .flex()
                    .items_center()
                    .gap(theme::s(6.0))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |ws, _, w, cx| {
                            cx.stop_propagation();
                            ws.jump_to_notification_session(&h_jump, &s_jump, w, cx);
                        }),
                    )
                    .when(!no_motion, |el| {
                        el.child(motion::render_cursor_glint(0.5, 0.0, accent_col, theme::s(14.0)))
                    })
                    .child(icons::icon(icons::agent_icon(&agent), 12.0, accent_col))
                    .child(
                        div()
                            .min_w_0()
                            .max_w(theme::s(155.0))
                            .truncate()
                            .text_size(theme::st(11.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(theme::ink_bright())
                            .child(SharedString::from(title)),
                    )
                    .child(wait_badge)
                    .child(
                        div()
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .text_size(theme::st(10.5))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme::accent_link())
                            .child("Jump"),
                    )
                    .child(
                        div()
                            .id("dynamic-island-dismiss")
                            .w(theme::s(18.0))
                            .h(theme::s(18.0))
                            .rounded_full()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(|s| s.bg(theme::bg_surface()))
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |ws, _, _, cx| {
                                    cx.stop_propagation();
                                    ws.island_dismissed_sid = Some(s_dis.clone());
                                    cx.notify();
                                }),
                            )
                            .child(icons::icon(icons::CLOSE, 10.0, theme::ink_muted())),
                    )
            }
        };

        let slide_y = px(theme::sf((1.0 - spring_v) * -10.0));
        Some(
            div()
                .absolute()
                .bottom(theme::s(bottom_offset_px))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(capsule.mb(slide_y).opacity(spring_v))
                .into_any_element(),
        )
    }
}

impl Focusable for Workspace {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.root_focus.clone()
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cur_fs = window.is_fullscreen();
        if cur_fs != self.last_menu_fullscreen {
            self.last_menu_fullscreen = cur_fs;
            crate::update_native_menus(self.sidebar_open, cur_fs, cx);
        }
        if self.split_drag_active && !cx.has_active_drag() {
            self.split_drag_active = false;
        }
        // Keep Chameleon Chrome target continuously synced with the focused tab, server, or view mode.
        let desired_ambient = self.resolve_ambient_seed(cx);
        if self.last_ambient_seed != Some(desired_ambient) {
            self.sync_ambient_chrome(false, false, true, cx);
        }
        // Sync terminal visibility atomics before rendering so background tabs skip snapshot & repaint work.
        let code_slot_vis = self.group_slot(GroupRole::Code);
        let main_show_both = self.view_mode == ViewMode::Terminal
            && self.split_open
            && self.code_window.is_none();
        let main_single_slot = self.visible_single_slot();
        for (slot, group) in self.groups.iter().enumerate() {
            let group_visible = (self.view_mode == ViewMode::Terminal
                && (main_show_both || slot == main_single_slot))
                || (self.code_window.is_some() && slot == code_slot_vis);
            let active_split_idxs: Vec<usize> = group
                .active_split()
                .map(|(_, idxs, _)| idxs)
                .unwrap_or_default();
            for (idx, tab) in group.tabs.iter().enumerate() {
                if let TabKind::Terminal { visible, .. } = &tab.kind {
                    let is_vis = group_visible
                        && (group.active_idx == Some(idx) || active_split_idxs.contains(&idx));
                    visible.store(is_vis, Ordering::Relaxed);
                }
            }
        }

        let active_session_id = self
            .active_tab()
            .and_then(|t| t.session_id().map(|s| s.to_string()))
            .or_else(|| {
                self.active_pane()
                    .map(|p| p.read(cx).session.id.clone())
            });
        let mut split_session_ids: Vec<String> = Vec::new();
        let mut split_file_paths: Vec<String> = Vec::new();
        for slot in [self.active_group, 1 - self.active_group] {
            if let Some((_, indices, _)) = self.groups[slot].active_split() {
                for idx in indices {
                    if let Some(tab) = self.groups[slot].tabs.get(idx) {
                        if let Some(sid) = tab.session_id() {
                            if !split_session_ids.iter().any(|x| x == sid) {
                                split_session_ids.push(sid.to_string());
                            }
                        }
                        if let Some(path) = tab.editor_path() {
                            if !split_file_paths.iter().any(|x| x == path) {
                                split_file_paths.push(path.to_string());
                            }
                        }
                    }
                }
            }
        }
        let active_latency_ms = self.active_pane().and_then(|p| p.read(cx).latency_ms);
        let sidebar_right = self.settings.sidebar_right;
        let sidebar_w = theme::sf(self.settings.sidebar_width)
            .clamp(110.0, 520.0)
            .round();

        let ws_entity = cx.entity().clone();

        // Collect live PTY activity meters across open terminals for sidebar & header equalizers
        let mut session_activity: HashMap<String, ([f32; 3], f32)> = HashMap::new();
        for group in &self.groups {
            for tab in &group.tabs {
                if let TabKind::Terminal {
                    session_id, pane, ..
                } = &tab.kind
                {
                    let p = pane.read(cx);
                    let energy = p.activity_energy();
                    if energy > 0.04 {
                        session_activity.insert(session_id.clone(), (p.activity_bars(), energy));
                    }
                }
            }
        }

        // Sync spring targets for Sidebar, Composer, and Dynamic Island; kick 60Hz ticker only when moving
        let show_sidebar = self.sidebar_open
            && !matches!(self.view_mode, ViewMode::Arcade | ViewMode::Settings);
        let island_waiting = if self.view_mode == ViewMode::Terminal {
            self.resolve_island_waiting(active_session_id.as_deref())
        } else {
            None
        };
        let has_island = self.transfers.iter().any(|t| t.state == TransferState::Running)
            || matches!(
                self.update_status,
                UpdateStatus::Downloading { .. } | UpdateStatus::Applied { .. }
            )
            || island_waiting.is_some();
        let instant_motion = self.settings.reduced_motion || theme::reduced_motion();
        let mut need_motion = false;
        need_motion |= self
            .sidebar_spring
            .set_target(if show_sidebar { 1.0 } else { 0.0 }, instant_motion);
        need_motion |= self
            .composer_spring
            .set_target(if self.composer_open { 1.0 } else { 0.0 }, instant_motion);
        need_motion |= self
            .island_spring
            .set_target(if has_island { 1.0 } else { 0.0 }, instant_motion);
        if need_motion || self.context_menu.is_closing() {
            self.ensure_workspace_motion_ticker(cx);
        }

        // Floating Inset macOS Tahoe Source-List Sidebar (smooth interruptible spring glide, zero reflow)
        let sb_ent = ws_entity.clone();
        let sb_spring_v = self.sidebar_spring.value.clamp(0.0, 1.0);
        let sidebar_el = if sb_spring_v > 0.02 {
            let inner = sidebar::render_sidebar(
                SidebarProps {
                    servers: &self.config.servers,
                    active_server: &self.active_server,
                    online_map: &self.online_map,
                    sessions_by_server: &self.sessions_by_server,
                    session_order: self
                        .settings
                        .session_order
                        .get(&self.active_server)
                        .map(|v| v.as_slice()),
                    active_session_id: active_session_id.as_deref(),
                    split_session_ids: &split_session_ids,
                    split_file_paths: &split_file_paths,
                    active_latency_ms,
                    servers_expanded: self.servers_expanded,
                    personal_expanded: self.personal_expanded,
                    team_expanded: self.team_expanded,
                    show_files: self.settings.show_files_in_explorer,
                    files_expanded: self.files_expanded,
                    file_tree: &self.file_tree,
                    path_editing: self.path_editing,
                    path_input: &self.path_input,
                    width_px: sidebar_w,
                    docked_right: sidebar_right,
                    section_order: &self.settings.explorer_order,
                    server_hover: &self.server_hover,
                    session_hover: &self.session_hover,
                    file_hover: &self.file_hover,
                    server_accents: &self.settings.server_accents,
                    session_activity: &session_activity,
                },
                move |act, w, cx| {
                    sb_ent.update(cx, |ws, cx| ws.handle_sidebar_action(act, w, cx));
                },
            );
            let floating_card = div()
                .w(px(sidebar_w))
                .h_full()
                .flex_shrink_0()
                .pb(theme::s(10.0))
                .when(!sidebar_right, |el| el.pl(theme::s(10.0)))
                .when(sidebar_right, |el| el.pr(theme::s(10.0)))
                .drag_over::<DragSidebar>(|s, _, _, _| s.opacity(0.9))
                .on_drop(cx.listener(move |ws, _: &DragSidebar, _, cx| {
                    ws.dock_sidebar(sidebar_right, cx);
                }))
                .child(
                    div()
                        .size_full()
                        .rounded(theme::s(16.0))
                        .bg(if cfg!(target_os = "macos") {
                            theme::bg_rail_vibrant()
                        } else {
                            theme::bg_rail()
                        })
                        .when(theme::is_light_theme(), |el| el.shadow_sm())
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .child(self.render_sidebar_mode_strip(cx))
                        .child(inner)
                        .child(self.render_sidebar_settings_footer(cx)),
                )
                .into_any_element();
            if (sb_spring_v - 1.0).abs() < 0.005 {
                Some(floating_card)
            } else {
                let clip_w = (sidebar_w * sb_spring_v).round().max(1.0);
                Some(
                    div()
                        .w(px(clip_w))
                        .h_full()
                        .flex_shrink_0()
                        .overflow_hidden()
                        .opacity(sb_spring_v)
                        .flex()
                        .when(sidebar_right, |el| el.justify_start())
                        .when(!sidebar_right, |el| el.justify_end())
                        .child(floating_card)
                        .into_any_element(),
                )
            }
        } else {
            None
        };

        let sidebar_splitter = if sb_spring_v > 0.85 {
            Some(
                div()
                    .id("sidebar-resize-handle")
                    .w(px(10.0))
                    .h_full()
                    .flex_shrink_0()
                    .bg(theme::bg_window_root())
                    .cursor(CursorStyle::ResizeLeftRight)
                    .on_drag(DragSplitter::Sidebar, |_, _, _, cx| cx.new(|_| EmptyDrag)),
            )
        } else {
            None
        };

        let dynamic_island_el = self.render_dynamic_island(island_waiting, 12.0, cx);

        // Main center content: fallback single-sidebar Settings OR Access Control OR Workbench Stage
        let main_area: AnyElement = if self.view_mode == ViewMode::Settings {
            let es = ws_entity.clone();
            let agent_choices = self.available_agents(&self.active_server);
            settings_view::render_settings_view(
                &self.settings,
                self.settings_tab,
                &self.settings_tab_hover,
                &self.update_status,
                &agent_choices,
                &self.settings_download_input,
                &self.settings_mirror_input,
                &self.settings_ui_state,
                true,
                false,
                move |act, w, cx| {
                    es.update(cx, |ws, cx| ws.handle_settings_action(act, w, cx));
                },
            )
        } else if self.view_mode == ViewMode::Access {
            let node_servers: Vec<Server> = self
                .config
                .servers
                .iter()
                .filter(|s| s.is_node())
                .cloned()
                .collect();
            let sel = if self.access_server.is_empty() {
                self.active_server.clone()
            } else {
                self.access_server.clone()
            };
            let grants = self.grants_by_server.get(&sel).cloned().unwrap_or_default();
            let sessions = self.sessions_by_server.get(&sel).cloned().unwrap_or_default();
            let ea = ws_entity.clone();
            access::render_access_view(
                &node_servers,
                &sel,
                &grants,
                &sessions,
                self.access_toast.as_deref(),
                move |act, w, cx| {
                    ea.update(cx, |ws, cx| ws.handle_access_action(act, w, cx));
                },
            )
        } else if self.view_mode == ViewMode::Arcade {
            let arcade = self.ensure_arcade_view(cx);
            arcade.into_any_element()
        } else {
            let agent_slot = self.group_slot(GroupRole::Agent);
            let show_watermark = if self.code_window.is_some() {
                self.groups[agent_slot].is_empty()
            } else {
                !self.split_open && self.total_tabs() == 0
            };
            let blocks_area: AnyElement = if show_watermark {
                let no_servers = self.config.servers.is_empty();
                let online_state = self.online_map.get(&self.active_server).copied();
                let active_srv = self.config.server_by_host(&self.active_server);
                let (_, _, conn_state) =
                    status_bar_server_badge(&self.active_server, active_srv, online_state);
                let is_offline = !no_servers && conn_state == ServerConnState::Offline;
                let is_connecting = !no_servers && conn_state == ServerConnState::Connecting;
                let is_ready = !no_servers && !is_offline && !is_connecting;

                let hub_agents: Vec<(String, String)> = if is_ready {
                    self.available_agents(&self.active_server)
                        .into_iter()
                        .take(4)
                        .collect()
                } else {
                    Vec::new()
                };
                let recent_dirs = self
                    .settings
                    .recent_dirs
                    .get(&self.active_server)
                    .map(|v| v.as_slice())
                    .unwrap_or(&[]);
                let live_sessions = self
                    .sessions_by_server
                    .get(&self.active_server)
                    .map(|v| v.as_slice())
                    .unwrap_or(&[]);
                let pinned_dirs = self
                    .config
                    .server_by_host(&self.active_server)
                    .map(|s| s.pinned_dirs.as_slice())
                    .unwrap_or(&[]);
                let quick_dirs: Vec<String> = if is_ready {
                    collect_quick_dirs(
                        (!self.file_tree.root_path.is_empty())
                            .then_some(self.file_tree.root_path.as_str()),
                        recent_dirs,
                        live_sessions,
                        pinned_dirs,
                    )
                    .into_iter()
                    .take(5)
                    .collect()
                } else {
                    Vec::new()
                };
                let hub_stats = self.stats_by_server.get(&self.active_server).cloned();
                let hub_status_line = match &hub_stats {
                    Some(st) => {
                        let ram_pct = if st.mem_total_mb > 0 {
                            ((st.mem_used_mb as f64 / st.mem_total_mb as f64) * 100.0)
                                .clamp(0.0, 100.0)
                        } else {
                            0.0
                        };
                        let disk_pct = if st.disk_total_gb > 0.0 {
                            ((st.disk_used_gb / st.disk_total_gb) * 100.0).clamp(0.0, 100.0)
                        } else {
                            0.0
                        };
                        format!(
                            "CPU {:.1}/{} · RAM {:.0}% · Disk {:.0}%",
                            st.load1, st.cpu_cores, ram_pct, disk_pct
                        )
                    }
                    None => "Connected · Choose a recent project or start a session".to_string(),
                };
                let active_host_display = if self.active_server.is_empty() {
                    "Server".to_string()
                } else {
                    self.active_server.clone()
                };
                let has_other_servers = self.config.servers.len() > 1;

                div()
                    .id("workspace-hub-scroll")
                    .flex_1()
                    .h_full()
                    .bg(theme::bg_canvas())
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .items_center()
                    .when(no_servers || is_offline || is_connecting, |el| {
                        el.justify_center()
                    })
                    .px(theme::s(32.0))
                    .py(theme::s(30.0))
                    // Honest Offline State: zero clickable agent rows or ghost workspace folders!
                    .when(is_offline, |stage| {
                        let host_reconn = self.active_server.clone();
                        let ws_reconn = ws_entity.clone();
                        let ws_switch = ws_entity.clone();
                        let switch_label = if has_other_servers {
                            "Switch Server"
                        } else {
                            "Add Server"
                        };
                        let icon_badge = div()
                            .w(theme::s(56.0))
                            .h(theme::s(56.0))
                            .rounded(theme::s(16.0))
                            .bg(theme::danger_tint())
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icons::icon(icons::SERVER_OFFLINE, 26.0, theme::danger()))
                            .into_any_element();
                        stage.child(ui::empty_state(
                            icon_badge,
                            format!("{active_host_display} is Offline"),
                            "Reconnect to start sessions and browse remote files, or switch to another server.",
                            vec![
                                ui::push_button(
                                    "hub-offline-reconnect",
                                    "Reconnect",
                                    ButtonStyle::Prominent,
                                    false,
                                    move |_, cx| {
                                        ws_reconn.update(cx, |ws, cx| {
                                            ws.reconnect_server(&host_reconn, cx);
                                        });
                                    },
                                ),
                                ui::push_button(
                                    "hub-offline-switch",
                                    switch_label,
                                    ButtonStyle::Secondary,
                                    false,
                                    move |w, cx| {
                                        ws_switch.update(cx, |ws, cx| {
                                            if has_other_servers {
                                                ws.open_palette(w, cx);
                                            } else {
                                                ws.open_onboard_modal(OnboardTab::Ssh, w, cx);
                                            }
                                        });
                                    },
                                ),
                            ],
                        ))
                    })
                    // Honest Connecting State
                    .when(is_connecting, |stage| {
                        let icon_badge = div()
                            .w(theme::s(56.0))
                            .h(theme::s(56.0))
                            .rounded(theme::s(16.0))
                            .bg(theme::bg_surface())
                            .when(theme::is_light_theme(), |el| el.shadow_sm())
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icons::icon(icons::SERVER, 24.0, theme::waiting()))
                            .into_any_element();
                        stage.child(ui::empty_state(
                            icon_badge,
                            format!("Connecting to {active_host_display}…"),
                            "Establishing a live session stream and loading your workspace.",
                            vec![],
                        ))
                    })
                    // Online Hub: calm, focused, zero competing 10-row double cards
                    .when(is_ready, |stage| {
                        let dir_count = quick_dirs.len();
                        let dir_rows: Vec<AnyElement> = quick_dirs
                            .into_iter()
                            .enumerate()
                            .map(|(idx, dir)| {
                                let d_c = dir.clone();
                                let is_first = idx == 0;
                                let is_last = idx + 1 == dir_count;
                                let short = dir
                                    .trim_end_matches('/')
                                    .rsplit('/')
                                    .next()
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or(dir.as_str())
                                    .to_string();
                                div()
                                    .id(SharedString::from(format!("hub-dir-{idx}")))
                                    .w_full()
                                    .px(theme::s(16.0))
                                    .py(theme::s(11.0))
                                    .when(is_first, |el| el.rounded_t(theme::s(12.0)))
                                    .when(is_last, |el| el.rounded_b(theme::s(12.0)))
                                    .hover(|s| s.bg(theme::bg_elevated()))
                                    .active(|s| s.bg(theme::bg_input_hover()))
                                    .cursor_pointer()
                                    .overflow_hidden()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(theme::s(12.0))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |ws, _, window, cx| {
                                            cx.stop_propagation();
                                            ws.open_new_session_modal_in_dir(
                                                d_c.clone(),
                                                window,
                                                cx,
                                            );
                                        }),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .flex()
                                            .items_center()
                                            .gap(theme::s(10.0))
                                            .child(icons::icon(
                                                icons::FOLDER,
                                                16.0,
                                                theme::folder_tint(),
                                            ))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(theme::st(13.5))
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(theme::ink_bright())
                                                    .child(SharedString::from(short)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .max_w(relative(0.55))
                                            .min_w_0()
                                            .overflow_hidden()
                                            .flex()
                                            .items_center()
                                            .gap(theme::s(8.0))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(theme::st(12.0))
                                                    .text_color(theme::ink_muted())
                                                    .child(SharedString::from(dir)),
                                            )
                                            .child(icons::icon(
                                                icons::CHEVRON_RIGHT,
                                                13.0,
                                                theme::ink_muted(),
                                            )),
                                    )
                                    .into_any_element()
                            })
                            .collect();

                        stage.child(
                            div()
                                .w_full()
                                .max_w(theme::s(600.0))
                                .flex()
                                .flex_col()
                                .gap(theme::s(24.0))
                                // Calm editorial macOS Hub header
                                .child(
                                    div()
                                        .px(theme::s(4.0))
                                        .flex()
                                        .items_center()
                                        .gap(theme::s(14.0))
                                        .child(sidebar::render_srv_brand_badge(40.0))
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(theme::s(2.0))
                                                .min_w_0()
                                                .child(
                                                    div()
                                                        .text_size(theme::st(21.0))
                                                        .font_weight(gpui::FontWeight::BOLD)
                                                        .text_color(theme::ink_bright())
                                                        .child("Workspace"),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(theme::st(12.5))
                                                        .text_color(theme::ink_muted())
                                                        .child(SharedString::from(hub_status_line)),
                                                ),
                                        ),
                                )
                                // Single compact horizontal Quick Start agent bar (no 6-row competing stack)
                                .when(!hub_agents.is_empty(), |col| {
                                    col.child(
                                        div()
                                            .w_full()
                                            .flex()
                                            .flex_col()
                                            .gap(theme::s(8.0))
                                            .child(
                                                div()
                                                    .px(theme::s(12.0))
                                                    .text_size(theme::st(12.5))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(theme::ink_secondary())
                                                    .child("Quick Start"),
                                            )
                                            .child(
                                                div()
                                                    .w_full()
                                                    .flex()
                                                    .gap(theme::s(10.0))
                                                    .children(hub_agents.into_iter().enumerate().map(
                                                        |(idx, (id, name))| {
                                                            let id_c = id.clone();
                                                            let ico_path = icons::agent_icon(&id);
                                                            let (badge_bg, icon_fg) =
                                                                theme::agent_semantic_colors(&id);
                                                            let is_glint = self
                                                                .hub_glint_card
                                                                .is_some_and(|(i, _)| i == idx);
                                                            div()
                                                                .id(SharedString::from(format!(
                                                                    "hub-ag-{idx}"
                                                                )))
                                                                .relative()
                                                                .overflow_hidden()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .px(theme::s(12.0))
                                                                .py(theme::s(11.0))
                                                                .rounded(theme::s(12.0))
                                                                .bg(theme::bg_surface())
                                                                .when(theme::is_light_theme(), |el| {
                                                                    el.shadow_sm()
                                                                })
                                                                .hover(|s| s.bg(theme::bg_elevated()))
                                                                .active(|s| s.opacity(0.8))
                                                                .cursor_pointer()
                                                                .flex()
                                                                .items_center()
                                                                .gap(theme::s(9.0))
                                                                .on_hover(cx.listener(
                                                                    move |ws, &entered, _, cx| {
                                                                        if entered {
                                                                            ws.hub_glint_card =
                                                                                Some((idx, 0.5));
                                                                            cx.notify();
                                                                        } else if ws
                                                                            .hub_glint_card
                                                                            .is_some_and(|(i, _)| {
                                                                                i == idx
                                                                            })
                                                                        {
                                                                            ws.hub_glint_card =
                                                                                None;
                                                                            cx.notify();
                                                                        }
                                                                    },
                                                                ))
                                                                .when(
                                                                    is_glint && !instant_motion,
                                                                    |el| {
                                                                        el.child(
                                                                            motion::render_cursor_glint(
                                                                                0.5,
                                                                                0.0,
                                                                                icon_fg,
                                                                                theme::s(12.0),
                                                                            ),
                                                                        )
                                                                    },
                                                                )
                                                                .on_mouse_down(
                                                                    MouseButton::Left,
                                                                    cx.listener(
                                                                        move |ws, _, window, cx| {
                                                                            cx.stop_propagation();
                                                                            ws.open_new_session_modal_for_agent(
                                                                                id_c.clone(),
                                                                                window,
                                                                                cx,
                                                                            );
                                                                        },
                                                                    ),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .w(theme::s(26.0))
                                                                        .h(theme::s(26.0))
                                                                        .rounded(theme::s(7.0))
                                                                        .bg(badge_bg)
                                                                        .flex_shrink_0()
                                                                        .flex()
                                                                        .items_center()
                                                                        .justify_center()
                                                                        .child(icons::icon(
                                                                            ico_path, 14.0, icon_fg,
                                                                        )),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .flex_1()
                                                                        .min_w_0()
                                                                        .truncate()
                                                                        .text_size(theme::st(13.0))
                                                                        .font_weight(
                                                                            gpui::FontWeight::MEDIUM,
                                                                        )
                                                                        .text_color(
                                                                            theme::ink_bright(),
                                                                        )
                                                                        .child(SharedString::from(
                                                                            name,
                                                                        )),
                                                                )
                                                        },
                                                    )),
                                            ),
                                    )
                                })
                                // Borderless Recent Workspaces card (shared ui::inset_group_with_inset)
                                .when(!dir_rows.is_empty(), |col| {
                                    col.child(ui::inset_group_with_inset(
                                        Some("Recent Workspaces"),
                                        None,
                                        42.0,
                                        dir_rows,
                                    ))
                                }),
                        )
                    })
                    .when(no_servers, |stage| {
                        let ws_ssh = ws_entity.clone();
                        let ws_join = ws_entity.clone();
                        stage.child(ui::empty_state(
                            div()
                                .rounded(theme::s(18.0))
                                .shadow_lg()
                                .child(sidebar::render_srv_brand_badge(68.0))
                                .into_any_element(),
                            "Welcome to SRV",
                            "Connect a Linux server over SSH or join a team node with an invite link.",
                            vec![
                                ui::push_button(
                                    "wm-add-ssh-btn",
                                    "Add Server",
                                    ButtonStyle::Prominent,
                                    false,
                                    move |w, cx| {
                                        ws_ssh.update(cx, |ws, cx| {
                                            ws.open_onboard_modal(OnboardTab::Ssh, w, cx);
                                        });
                                    },
                                ),
                                ui::push_button(
                                    "wm-join-invite-btn",
                                    "Join via Invite",
                                    ButtonStyle::Secondary,
                                    false,
                                    move |w, cx| {
                                        ws_join.update(cx, |ws, cx| {
                                            ws.open_onboard_modal(OnboardTab::Join, w, cx);
                                        });
                                    },
                                ),
                            ],
                        ))
                    })
                    .into_any_element()
            } else if self.split_open && self.code_window.is_none() {
                let left_el = self.render_block_group(0, true, cx);
                let right_el = self.render_block_group(1, true, cx);
                let ratio = self.settings.split_ratio.clamp(0.22, 0.78);
                div()
                    .id("blocks-stage")
                    .flex_1()
                    .w_full()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    .on_drag_move::<DragSplitter>(cx.listener(
                        |ws, ev: &DragMoveEvent<DragSplitter>, _, cx| {
                            if *ev.drag(cx) != DragSplitter::CenterSplit {
                                return;
                            }
                            let total_w = f32::from(ev.bounds.size.width).max(1.0);
                            let rel = (f32::from(ev.event.position.x - ev.bounds.origin.x)
                                / total_w)
                                .clamp(0.22, 0.78);
                            if (ws.settings.split_ratio - rel).abs() >= 0.002 {
                                ws.settings.split_ratio = rel;
                                cx.notify();
                            }
                        },
                    ))
                    .on_drop(cx.listener(|ws, d: &DragSplitter, _, _| {
                        if *d == DragSplitter::CenterSplit {
                            ws.persist_layout();
                        }
                    }))
                    .child(
                        div()
                            .w(gpui::relative(ratio))
                            .min_w_0()
                            .h_full()
                            .overflow_hidden()
                            .child(left_el),
                    )
                    .child(
                        div()
                            .id("center-split-handle")
                            .w(px(5.0))
                            .h_full()
                            .flex_shrink_0()
                            .bg(theme::border_subtle())
                            .hover(|s| s.bg(theme::accent()))
                            .cursor(CursorStyle::ResizeLeftRight)
                            .on_drag(DragSplitter::CenterSplit, |_, _, _, cx| {
                                cx.new(|_| EmptyDrag)
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_hidden()
                            .child(right_el),
                    )
                    .into_any_element()
            } else {
                let slot = self.visible_single_slot();
                let single_el = self.render_block_group(slot, false, cx);
                div()
                    .flex_1()
                    .w_full()
                    .min_h_0()
                    .overflow_hidden()
                    .child(single_el)
                    .into_any_element()
            };

            let comp_v = self.composer_spring.value.clamp(0.0, 1.0);
            div()
                .flex_1()
                .h_full()
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .w_full()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .child(blocks_area)
                        .when_some(dynamic_island_el, |el, isl| el.child(isl)),
                )
                .when(comp_v > 0.02, |col| {
                    let inner = self.render_bottom_panel(cx);
                    if (comp_v - 1.0).abs() < 0.005 {
                        col.child(inner)
                    } else {
                        let clip_h = (self.settings.composer_height * comp_v).round().max(1.0);
                        col.child(
                            div()
                                .w_full()
                                .h(px(clip_h))
                                .flex_shrink_0()
                                .overflow_hidden()
                                .opacity(comp_v)
                                .child(inner),
                        )
                    }
                })
                .into_any_element()
        };

        // Modals
        let active_trap = self.active_non_confirm_modal();
        let onboard_modal = if self.onboard.open {
            let e_tab = ws_entity.clone();
            let e_mode = ws_entity.clone();
            let e_start = ws_entity.clone();
            let e_cls = ws_entity.clone();
            let el = onboard::render_onboard_modal(
                &self.onboard,
                move |tab, w, cx| {
                    e_tab.update(cx, |ws, cx| {
                        ws.onboard.tab = tab;
                        ws.onboard.error = None;
                        ws.onboard.focus_primary_input(w, cx);
                        cx.notify();
                    });
                },
                move |m, _, cx| {
                    e_mode.update(cx, |ws, cx| {
                        ws.onboard.mode = m;
                        cx.notify();
                    });
                },
                move |w, cx| {
                    e_start.update(cx, |ws, cx| {
                        if ws.onboard.done {
                            ws.onboard.open = false;
                            ws.restore_focus(w, cx);
                            cx.notify();
                        } else {
                            ws.start_onboard(cx);
                        }
                    });
                },
                move |w, cx| {
                    e_cls.update(cx, |ws, cx| {
                        ws.onboard.open = false;
                        ws.restore_focus(w, cx);
                        cx.notify();
                    });
                },
            );
            Some(if active_trap == Some(ActiveBlockingModal::Onboard) {
                self.wrap_modal_focus_trap(el)
            } else {
                el
            })
        } else {
            None
        };

        let invite_modal = self.invite_modal.as_ref().map(|gr| {
            let e_copy = ws_entity.clone();
            let e_cls = ws_entity.clone();
            let el = access::render_invite_qr_modal(
                gr,
                self.qr_copied_key.as_deref(),
                move |label, val, _, cx| {
                    let res = clipboard::write_clipboard_text(&val);
                    e_copy.update(cx, |ws, cx| match res {
                        Ok(()) => {
                            ws.set_qr_copied(label.clone(), cx);
                            ws.show_toast(format!("Copied {label}"), false, cx);
                            ws.set_access_toast(format!("Copied {label}"), cx);
                        }
                        Err(e) => {
                            ws.show_toast(format!("Copy failed: {e}"), true, cx);
                        }
                    });
                },
                move |w, cx| {
                    e_cls.update(cx, |ws, cx| {
                        ws.invite_modal = None;
                        ws.qr_copied_key = None;
                        ws.restore_focus(w, cx);
                        cx.notify();
                    });
                },
            );
            if active_trap == Some(ActiveBlockingModal::Invite) {
                self.wrap_modal_focus_trap(el)
            } else {
                el
            }
        });

        let access_modal = if self.access_modal.open {
            let node_servers: Vec<Server> = self
                .config
                .servers
                .iter()
                .filter(|s| s.is_node())
                .cloned()
                .collect();
            let e_act = ws_entity.clone();
            let el = access::render_access_modal(
                &self.access_modal,
                &node_servers,
                move |act, w, cx| {
                    e_act.update(cx, |ws, cx| ws.handle_access_modal_action(act, w, cx));
                },
            );
            Some(if active_trap == Some(ActiveBlockingModal::Access) {
                self.wrap_modal_focus_trap(el)
            } else {
                el
            })
        } else {
            None
        };

        let palette_modal = if self.palette.open {
            let all = self.build_palette_items();
            let filtered = self.palette.filtered_items(all, cx);
            let e_sel = ws_entity.clone();
            let e_cls = ws_entity.clone();
            let e_nav = ws_entity.clone();
            let count = filtered.len();
            Some(palette::render_palette(
                &self.palette,
                filtered,
                move |act, w, cx| {
                    e_sel.update(cx, |ws, cx| ws.execute_palette_action(act, w, cx));
                },
                move |w, cx| {
                    e_cls.update(cx, |ws, cx| {
                        ws.palette.open = false;
                        ws.restore_focus(w, cx);
                        cx.notify();
                    });
                },
                move |delta, _, cx| {
                    e_nav.update(cx, |ws, cx| {
                        if count > 0 {
                            let cur = ws.palette.selected as i32;
                            ws.palette.selected = (cur + delta).rem_euclid(count as i32) as usize;
                            cx.notify();
                        }
                    });
                },
            ))
        } else {
            None
        };

        let new_session_modal = if self.new_session_modal.open {
            let el = self.render_new_session_modal(cx);
            Some(if active_trap == Some(ActiveBlockingModal::NewSession) {
                self.wrap_modal_focus_trap(el)
            } else {
                el
            })
        } else {
            None
        };

        let rename_modal = if self.rename_modal.open {
            let el = self.render_rename_modal(cx);
            Some(if active_trap == Some(ActiveBlockingModal::Rename) {
                self.wrap_modal_focus_trap(el)
            } else {
                el
            })
        } else {
            None
        };

        let file_prompt_modal = if self.file_prompt_modal.open {
            let el = self.render_file_prompt_modal(cx);
            Some(if active_trap == Some(ActiveBlockingModal::FilePrompt) {
                self.wrap_modal_focus_trap(el)
            } else {
                el
            })
        } else {
            None
        };

        let shortcuts_modal = if self.shortcuts_modal {
            let el = self.render_shortcuts_modal(cx);
            Some(if active_trap == Some(ActiveBlockingModal::Shortcuts) {
                self.wrap_modal_focus_trap(el)
            } else {
                el
            })
        } else {
            None
        };

        let confirm_modal = self.render_confirm_modal(window, cx);

        let global_toast_el = self.render_global_toast(cx);

        let settings_popup_el = if self.settings_ui_state.popup_menu.open {
            let e_sh = ws_entity.clone();
            let e_sp = ws_entity.clone();
            Some(ui::render_popup_menu(
                &self.settings_ui_state.popup_menu,
                window.viewport_size(),
                self.settings.reduced_motion,
                move |idx, _, cx| {
                    e_sh.update(cx, |ws, cx| {
                        if ws.settings_ui_state.popup_menu.set_highlighted(idx) {
                            cx.notify();
                        }
                    });
                },
                move |_, cx| {
                    e_sp.update(cx, |ws, cx| {
                        ws.settings_ui_state.popup_menu.close();
                        cx.notify();
                    });
                },
            ))
        } else {
            None
        };

        let context_menu_el = if self.context_menu.open
            && self.context_menu_window != self.code_window.map(Into::into)
        {
            let e_cm = ws_entity.clone();
            Some(context_menu::render_context_menu(
                &self.context_menu,
                window.viewport_size(),
                move |_, cx| {
                    e_cm.update(cx, |ws, cx| {
                        ws.context_menu.close();
                        ws.context_menu_window = None;
                        ws.ensure_workspace_motion_ticker(cx);
                        cx.notify();
                    });
                },
            ))
        } else if self.context_menu.is_closing() {
            context_menu::render_closing_context_menu(&self.context_menu, window.viewport_size())
        } else {
            None
        };

        let transfers_popover = if self.transfers_open && !self.transfers.is_empty() {
            let items = self.transfers.clone();
            let popover = div()
                .absolute()
                .when(cfg!(target_os = "macos"), |el| el.top(theme::s(44.0)))
                .when(!cfg!(target_os = "macos"), |el| el.bottom(theme::s(30.0)))
                .right(theme::s(12.0))
                .w(theme::s(400.0))
                .max_h(theme::s(320.0))
                .bg(theme::bg_rail())
                .border_1()
                .border_color(theme::border_widget())
                .rounded(theme::s(12.0))
                .flex()
                .flex_col()
                .overflow_hidden()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .h(theme::s(32.0))
                            .px(theme::s(12.0))
                            .border_b_1()
                            .border_color(theme::border_subtle())
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(theme::st(11.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme::ink_bright())
                                    .child("FILE TRANSFERS"),
                            )
                            .child(
                                div()
                                    .id("transfers-close-btn")
                                    .px(theme::s(6.0))
                                    .py(theme::s(2.0))
                                    .rounded(theme::s(4.0))
                                    .tab_index(0)
                                    .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                    .hover(|s| {
                                        s.bg(theme::bg_elevated())
                                            .text_color(theme::ink_primary())
                                    })
                                    .active(|s| s.opacity(0.75))
                                    .text_size(theme::st(10.5))
                                    .text_color(theme::ink_muted())
                                    .cursor_pointer()
                                    .on_click(cx.listener(|ws, _, w, cx| {
                                        cx.stop_propagation();
                                        ws.transfers_open = false;
                                        ws.restore_focus(w, cx);
                                        cx.notify();
                                    }))
                                    .child("Close"),
                            ),
                    )
                    .child(
                        div()
                            .id("transfers-list")
                            .overflow_y_scroll()
                            .p(theme::s(8.0))
                            .flex()
                            .flex_col()
                            .gap(theme::s(6.0))
                            .children(items.into_iter().map(|t| {
                                let frac = t.progress().clamp(0.0, 1.0);
                                let pct = (frac * 100.0).round() as i32;
                                let arrow = if t.direction == TransferDir::Download {
                                    "↓"
                                } else {
                                    "↑"
                                };
                                let cf = t.cancel_flag.clone();
                                let is_running = t.state == TransferState::Running;
                                let is_done_local = t.state == TransferState::Done;
                                let open_path = t.local_path.clone();
                                let open_ws = ws_entity.clone();
                                let bar_color = match t.state {
                                    TransferState::Done => theme::ready(),
                                    TransferState::Failed | TransferState::Cancelled => theme::danger(),
                                    TransferState::Running => theme::accent(),
                                };
                                let sub = if let Some(err) = t.error {
                                    err
                                } else {
                                    format!(
                                        "{} · {} / {} · {}",
                                        t.transport,
                                        file_tree::format_size(t.bytes_done as i64),
                                        file_tree::format_size(t.bytes_total as i64),
                                        transfer_engine::format_speed(t.speed_bps)
                                    )
                                };
                                div()
                                    .p(theme::s(8.0))
                                    .rounded(theme::s(8.0))
                                    .bg(theme::bg_canvas())
                                    .border_1()
                                    .border_color(theme::border_subtle())
                                    .flex()
                                    .flex_col()
                                    .gap(theme::s(4.0))
                                    .child(
                                        div()
                                            .overflow_hidden()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(theme::s(6.0))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(theme::st(11.5))
                                                    .text_color(theme::ink_primary())
                                                    .child(SharedString::from(format!(
                                                        "{arrow} {} ({pct}%)",
                                                        t.name
                                                    ))),
                                            )
                                            .when(is_running, |row| {
                                                let tid = t.id;
                                                row.child(
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "transfer-cancel-{tid}"
                                                        )))
                                                        .flex_shrink_0()
                                                        .whitespace_nowrap()
                                                        .px(theme::s(6.0))
                                                        .py(theme::s(1.5))
                                                        .rounded(theme::s(4.0))
                                                        .bg(theme::danger_tint())
                                                        .tab_index(0)
                                                        .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                                        .hover(|s| s.opacity(0.88))
                                                        .active(|s| s.opacity(0.72))
                                                        .text_size(theme::st(10.0))
                                                        .text_color(theme::danger())
                                                        .cursor_pointer()
                                                        .on_click(move |_, _, cx| {
                                                            cx.stop_propagation();
                                                            cf.store(
                                                                true,
                                                                std::sync::atomic::Ordering::Relaxed,
                                                            );
                                                        })
                                                        .child("Cancel"),
                                                )
                                            })
                                            .when(is_done_local, |row| {
                                                let tid = t.id;
                                                row.child(
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "transfer-open-{tid}"
                                                        )))
                                                        .flex_shrink_0()
                                                        .whitespace_nowrap()
                                                        .px(theme::s(7.0))
                                                        .py(theme::s(1.5))
                                                        .rounded(theme::s(4.0))
                                                        .bg(theme::ready_tint())
                                                        .tab_index(0)
                                                        .focus(|s| s.shadow(ui::focus_ring_shadow()))
                                                        .hover(|s| s.opacity(0.88))
                                                        .active(|s| s.opacity(0.72))
                                                        .text_size(theme::st(10.0))
                                                        .text_color(theme::ready())
                                                        .cursor_pointer()
                                                        .on_click(move |_, _, cx| {
                                                            cx.stop_propagation();
                                                            if let Err(e) = updater::open_local_path(&open_path) {
                                                                let msg = e.to_string();
                                                                open_ws.update(cx, |ws, cx| {
                                                                    ws.show_toast(format!("Failed to open: {msg}"), true, cx);
                                                                });
                                                            }
                                                        })
                                                        .child("Open"),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .h(theme::s(4.0))
                                            .rounded(theme::s(2.0))
                                            .bg(theme::bg_rail())
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .h_full()
                                                    .w(gpui::relative(frac))
                                                    .rounded(theme::s(2.0))
                                                    .bg(bar_color),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .font_family(theme::mono_font_family())
                                            .text_size(theme::st(10.5))
                                            .text_color(theme::ink_muted())
                                            .child(SharedString::from(sub)),
                                    )
                            })),
                    );
            let popover_el = if self.settings.reduced_motion || theme::reduced_motion() {
                popover.into_any_element()
            } else {
                popover
                    .with_animation(
                        SharedString::from(format!("transfers-pop-enter-{}", self.transfers_anim_seq)),
                        Animation::new(Duration::from_millis(200))
                            .with_easing(theme::ease_out_cubic),
                        |el, d| el.opacity(d),
                    )
                    .into_any_element()
            };
            Some(
                div()
                    .id("transfers-backdrop")
                    .absolute()
                    .inset_0()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|ws, _, w, cx| {
                            cx.stop_propagation();
                            ws.transfers_open = false;
                            ws.restore_focus(w, cx);
                            cx.notify();
                        }),
                    )
                    .child(popover_el)
                    .into_any_element(),
            )
        } else {
            None
        };

        let ui_font_fam: SharedString = self.settings.ui_font_family.clone().into();
        let view_seq = self.view_anim_seq;
        let main_stage_dock = div()
            .id("main-stage-dock")
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(theme::bg_canvas())
            .flex()
            .flex_col()
            .overflow_hidden()
            .drag_over::<DragSidebar>(move |s, _, _, _| {
                if sidebar_right {
                    s.border_l_2().border_color(theme::accent())
                } else {
                    s.border_r_2().border_color(theme::accent())
                }
            })
            .on_drop(cx.listener(move |ws, _: &DragSidebar, _, cx| {
                cx.stop_propagation();
                ws.dock_sidebar(!sidebar_right, cx);
            }))
            .child(main_area);

        // Emil remove-animations: core view switches (Workspace/Settings/Access) are instant (0ms)
        let _ = view_seq;
        let animated_main = main_stage_dock.into_any_element();

        let pane_settings_el = render_pane_settings_popover(self, ws_entity.clone(), window, cx);
        let workbench_body = {
            let row = div()
                .flex_1()
                .w_full()
                .min_h_0()
                .bg(theme::bg_window_root())
                .flex()
                .flex_row()
                .overflow_hidden();
            if sidebar_right {
                row.child(animated_main)
                    .when_some(sidebar_splitter, |r, sp| r.child(sp))
                    .when_some(sidebar_el, |r, sb| r.child(sb))
            } else {
                row.when_some(sidebar_el, |r, sb| r.child(sb))
                    .when_some(sidebar_splitter, |r, sp| r.child(sp))
                    .child(animated_main)
            }
        };

        // Workbench Frame with global 60fps Sidebar & Composer resize splitters
        div()
            .id("srv-root")
            .track_focus(&self.root_focus)
            .capture_key_down(cx.listener(Self::handle_capture_key_down))
            .on_key_down(cx.listener(Self::handle_global_key_down))
            .on_drag_move::<DragSplitter>(cx.listener(
                |ws, ev: &DragMoveEvent<DragSplitter>, _, cx| match *ev.drag(cx) {
                    DragSplitter::Sidebar => {
                        let rendered_w = if ws.settings.sidebar_right {
                            f32::from(
                                ev.bounds.origin.x + ev.bounds.size.width - ev.event.position.x,
                            )
                        } else {
                            f32::from(ev.event.position.x - ev.bounds.origin.x)
                        }
                        .clamp(160.0, 520.0);
                        let new_w = (rendered_w / theme::ui_scale().max(0.5))
                            .clamp(130.0, 520.0)
                            .round();
                        if (ws.settings.sidebar_width - new_w).abs() >= 1.0 {
                            ws.settings.sidebar_width = new_w;
                            cx.notify();
                        }
                    }
                    DragSplitter::Composer => {
                        let new_h = (f32::from(
                            ev.bounds.origin.y + ev.bounds.size.height - ev.event.position.y,
                        ) - theme::sf(24.0))
                        .clamp(88.0, 360.0)
                        .round();
                        if (ws.settings.composer_height - new_h).abs() >= 1.0 {
                            ws.settings.composer_height = new_h;
                            cx.notify();
                        }
                    }
                    DragSplitter::CenterSplit | DragSplitter::ChromeSplit { .. } => {}
                },
            ))
            .on_drop(cx.listener(|ws, d: &DragSplitter, _, _| {
                if matches!(d, DragSplitter::Sidebar | DragSplitter::Composer) {
                    ws.persist_layout();
                }
            }))
            .relative()
            .size_full()
            .bg(theme::bg_window_root())
            .text_color(theme::ink_primary())
            .font_family(ui_font_fam)
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(self.render_title_bar(window, cx))
            .child(workbench_body)
            // Apple HIG windows.md: macOS omits VS Code-style bottom status bars (status pills live in the unified toolbar).
            .when(
                !cfg!(target_os = "macos")
                    && ((self.view_mode == ViewMode::Terminal && self.total_tabs() > 0)
                        || self.transfers.iter().any(|t| t.state == TransferState::Running)),
                |root| root.child(self.render_status_bar(cx)),
            )
            .when_some(transfers_popover, |root, p| root.child(p))
            .when_some(onboard_modal, |root, m| root.child(m))
            .when_some(invite_modal, |root, m| root.child(m))
            .when_some(access_modal, |root, m| root.child(m))
            .when_some(new_session_modal, |root, m| root.child(m))
            .when_some(rename_modal, |root, m| root.child(m))
            .when_some(file_prompt_modal, |root, m| root.child(m))
            .when_some(palette_modal, |root, m| root.child(m))
            .when_some(shortcuts_modal, |root, m| root.child(m))
            .when_some(confirm_modal, |root, m| root.child(m))
            .when_some(global_toast_el, |root, t| root.child(t))
            .when_some(settings_popup_el, |root, p| root.child(p))
            .when_some(pane_settings_el, |root, p| root.child(p))
            .when_some(context_menu_el, |root, cm| root.child(cm))
    }
}

fn render_pane_settings_popover(
    ws: &Workspace,
    ws_entity: Entity<Workspace>,
    window: &Window,
    cx: &App,
) -> Option<AnyElement> {
    let pop = ws.pane_settings_popover.as_ref()?;
    if pop.window != window.window_handle() {
        return None;
    }
    let idx = ws.groups.get(pop.slot)?.index_of_tab_id(pop.tab_id)?;
    let tab = &ws.groups[pop.slot].tabs[idx];
    let slot = pop.slot;
    let tab_id = pop.tab_id;
    let seq = pop.anim_seq;
    let key = tab.pane_settings_key();
    let ov = ws
        .settings
        .pane_settings
        .get(&key)
        .cloned()
        .unwrap_or_default();
    let has_custom = !ov.is_empty();
    let is_editor = tab.editor_pane().is_some();

    let (title, pane_icon, icon_color, editor_ent, editor_follow) = match &tab.kind {
        TabKind::Terminal {
            session_id,
            pane,
            fallback_title,
            ..
        } => {
            let live = ws
                .sessions_by_server
                .get(&tab.server_host)
                .and_then(|l| l.iter().find(|s| s.id == *session_id));
            let (title, agent) = if let Some(s) = live {
                (s.display_title(), s.agent.clone())
            } else {
                let p = pane.read(cx);
                (p.session.display_title(), p.session.agent.clone())
            };
            let title = if title.is_empty() {
                fallback_title.clone()
            } else {
                title
            };
            let (_, brand_fg) = theme::agent_semantic_colors(&agent);
            (title, icons::agent_icon(&agent), brand_fg, None, false)
        }
        TabKind::Editor { pane, .. } => {
            let ed = pane.read(cx);
            let name = ed.file_name();
            let (ic, col) = file_tree::file_icon_and_color(&name, false, false);
            (name, ic, col, Some(pane.clone()), ed.follow_edits)
        }
    };

    let global_font = if is_editor {
        ws.settings.editor_font_size
    } else {
        ws.settings.terminal_font_size
    };
    let eff_font = ov.font_size.unwrap_or(global_font).clamp(6.0, 24.0);
    let global_lh = if is_editor {
        ws.settings.editor_line_height
    } else {
        ws.settings.terminal_line_height
    };
    let lh_min = if is_editor { 1.05 } else { 1.00 };
    let lh_max = if is_editor { 1.80 } else { 1.60 };
    let eff_lh = ov.line_height.unwrap_or(global_lh).clamp(lh_min, lh_max);
    let global_scroll = if is_editor {
        ws.settings.editor_scroll_speed
    } else {
        ws.settings.terminal_scroll_speed
    };
    let eff_scroll = ov.scroll_speed.unwrap_or(global_scroll).clamp(0.25, 3.0);
    let eff_tui = ov
        .tui_wheel_sensitivity
        .unwrap_or(ws.settings.tui_wheel_sensitivity)
        .clamp(0.25, 3.0);
    let reduced_motion = ws.settings.reduced_motion || theme::reduced_motion();

    let viewport = window.viewport_size();
    let card_w = theme::sf(292.0).min((f32::from(viewport.width) - 16.0).max(220.0));
    let est_h = theme::sf(if is_editor { 315.0 } else { 445.0 });
    let vh = f32::from(viewport.height).max(260.0);
    let (x, y) = context_menu::clamp_menu_origin(pop.position, card_w, est_h.min(vh - 16.0), viewport);

    let chip_btn = |id: String,
                    label: &'static str,
                    active: bool,
                    on_click: Box<dyn Fn(&mut Window, &mut App)>| {
        div()
            .id(SharedString::from(id))
            .flex_shrink_0()
            .whitespace_nowrap()
            .h(theme::s(21.0))
            .px(theme::s(6.5))
            .rounded(theme::s(5.0))
            .bg(if active {
                theme::bg_list_active()
            } else {
                theme::bg_rail()
            })
            .border_1()
            .border_color(if active {
                theme::accent()
            } else {
                theme::border_subtle()
            })
            .hover(|s| s.bg(theme::bg_elevated()))
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .text_size(theme::st(10.5))
            .font_weight(if active {
                gpui::FontWeight::SEMIBOLD
            } else {
                gpui::FontWeight::NORMAL
            })
            .text_color(if active {
                theme::accent_link()
            } else {
                theme::ink_secondary()
            })
            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                cx.stop_propagation();
                on_click(w, cx);
            })
            .child(label)
    };

    let stepper_row = |row_id: &str,
                       label: &str,
                       value: String,
                       is_custom: bool,
                       on_dec: Box<dyn Fn(&mut Window, &mut App)>,
                       on_inc: Box<dyn Fn(&mut Window, &mut App)>| {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(theme::s(8.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(theme::st(11.5))
                    .text_color(if is_custom {
                        theme::ink_bright()
                    } else {
                        theme::ink_secondary()
                    })
                    .child(SharedString::from(label.to_string())),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .rounded(theme::s(6.0))
                    .bg(theme::bg_rail())
                    .border_1()
                    .border_color(if is_custom {
                        theme::accent()
                    } else {
                        theme::border_subtle()
                    })
                    .child(
                        div()
                            .id(SharedString::from(format!("ps-{row_id}-dec-{seq}")))
                            .w(theme::s(24.0))
                            .h(theme::s(22.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(theme::bg_elevated()))
                            .text_size(theme::st(12.0))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(theme::ink_primary())
                            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                cx.stop_propagation();
                                on_dec(w, cx);
                            })
                            .child("−"),
                    )
                    .child(
                        div()
                            .min_w(theme::s(52.0))
                            .px(theme::s(4.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .font_family(theme::mono_font_family())
                            .text_size(theme::st(11.0))
                            .text_color(if is_custom {
                                theme::accent_link()
                            } else {
                                theme::ink_bright()
                            })
                            .child(SharedString::from(value)),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("ps-{row_id}-inc-{seq}")))
                            .w(theme::s(24.0))
                            .h(theme::s(22.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(theme::bg_elevated()))
                            .text_size(theme::st(12.0))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(theme::ink_primary())
                            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                cx.stop_propagation();
                                on_inc(w, cx);
                            })
                            .child("+"),
                    ),
            )
    };

    let ws_close = ws_entity.clone();
    let ws_close_l = ws_entity.clone();
    let ws_close_r = ws_entity.clone();
    let ws_reset = ws_entity.clone();
    let ws_fdec = ws_entity.clone();
    let ws_finc = ws_entity.clone();
    let ws_ldec = ws_entity.clone();
    let ws_linc = ws_entity.clone();
    let ws_sdec = ws_entity.clone();
    let ws_sinc = ws_entity.clone();

    let font_presets: [(f32, &'static str); 7] = [
        (8.0, "8"),
        (9.0, "9"),
        (10.0, "10"),
        (11.0, "11"),
        (12.0, "12"),
        (13.0, "13"),
        (14.0, "14"),
    ];
    let font_families: [(Option<&'static str>, &'static str); 5] = [
        (None, "Global"),
        (Some("SF Mono"), "SF Mono"),
        (Some("JetBrains Mono"), "JetBrains"),
        (Some("Cascadia Code"), "Cascadia"),
        (Some("Fira Code"), "Fira Code"),
    ];

    let mut card = div()
        .id(SharedString::from(format!("pane-settings-card-{seq}")))
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(card_w))
        .max_h(px((vh - 16.0).max(200.0)))
        .overflow_y_scroll()
        .p(theme::s(12.0))
        .rounded(theme::s(10.0))
        .bg(theme::bg_surface())
        .border_1()
        .border_color(theme::border_widget())
        .shadow_lg()
        .flex()
        .flex_col()
        .gap(theme::s(9.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .when(!reduced_motion, |el| {
            el.child(motion::render_cursor_glint(
                0.5,
                0.0,
                theme::accent_link(),
                theme::s(10.0),
            ))
        })
        // Header
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(theme::s(6.0))
                .pb(theme::s(6.0))
                .border_b_1()
                .border_color(theme::border_subtle())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(theme::s(6.0))
                        .overflow_hidden()
                        .child(icons::icon(pane_icon, 13.0, icon_color))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(theme::st(12.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme::ink_bright())
                                .child(SharedString::from(title)),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(theme::s(4.0))
                        .when(has_custom, |row| {
                            row.child(
                                div()
                                    .id(SharedString::from(format!("ps-reset-all-{seq}")))
                                    .px(theme::s(6.0))
                                    .py(theme::s(2.0))
                                    .rounded(theme::s(5.0))
                                    .bg(theme::bg_list_active())
                                    .hover(|s| s.bg(theme::bg_elevated()))
                                    .cursor_pointer()
                                    .text_size(theme::st(10.0))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(theme::accent_link())
                                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                        cx.stop_propagation();
                                        ws_reset.update(cx, |ws, cx| {
                                            ws.reset_pane_settings(slot, tab_id, cx);
                                        });
                                    })
                                    .child("Reset"),
                            )
                        })
                        .child(
                            div()
                                .id(SharedString::from(format!("ps-close-{seq}")))
                                .w(theme::s(20.0))
                                .h(theme::s(20.0))
                                .rounded(theme::s(5.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(theme::bg_elevated()))
                                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                    cx.stop_propagation();
                                    ws_close.update(cx, |ws, cx| {
                                        ws.pane_settings_popover = None;
                                        cx.notify();
                                    });
                                })
                                .child(icons::icon(icons::CLOSE, 12.0, theme::ink_muted())),
                        ),
                ),
        )
        // Font Size stepper + presets
        .child(stepper_row(
            "font",
            "Font Size",
            format!("{eff_font:.1} pt"),
            ov.font_size.is_some(),
            Box::new(move |_, cx| {
                ws_fdec.update(cx, |ws, cx| ws.adjust_pane_font_size(slot, tab_id, Some(-0.5), cx));
            }),
            Box::new(move |_, cx| {
                ws_finc.update(cx, |ws, cx| ws.adjust_pane_font_size(slot, tab_id, Some(0.5), cx));
            }),
        ))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(theme::s(3.0))
                .children(font_presets.into_iter().map(|(pt, lbl)| {
                    let w_p = ws_entity.clone();
                    let active = (eff_font - pt).abs() < 0.05;
                    chip_btn(
                        format!("ps-pt-{lbl}-{seq}"),
                        lbl,
                        active,
                        Box::new(move |_, cx| {
                            w_p.update(cx, |ws, cx| {
                                let g = if is_editor {
                                    ws.settings.editor_font_size
                                } else {
                                    ws.settings.terminal_font_size
                                };
                                let val = if (pt - g).abs() < 0.05 { None } else { Some(pt) };
                                ws.update_pane_settings(slot, tab_id, |o| o.font_size = val, cx);
                            });
                        }),
                    )
                })),
        )
        // Line Height stepper
        .child(stepper_row(
            "lh",
            "Line Height",
            format!("{eff_lh:.2}×"),
            ov.line_height.is_some(),
            Box::new(move |_, cx| {
                ws_ldec.update(cx, |ws, cx| {
                    let next = ((eff_lh - 0.05).clamp(lh_min, lh_max) * 20.0).round() / 20.0;
                    let val = if (next - global_lh).abs() < 0.01 { None } else { Some(next) };
                    ws.update_pane_settings(slot, tab_id, |o| o.line_height = val, cx);
                });
            }),
            Box::new(move |_, cx| {
                ws_linc.update(cx, |ws, cx| {
                    let next = ((eff_lh + 0.05).clamp(lh_min, lh_max) * 20.0).round() / 20.0;
                    let val = if (next - global_lh).abs() < 0.01 { None } else { Some(next) };
                    ws.update_pane_settings(slot, tab_id, |o| o.line_height = val, cx);
                });
            }),
        ))
        // Font Family chips
        .child(
            div()
                .flex()
                .flex_col()
                .gap(theme::s(4.0))
                .child(
                    div()
                        .text_size(theme::st(11.0))
                        .text_color(if ov.font_family.is_some() {
                            theme::ink_bright()
                        } else {
                            theme::ink_secondary()
                        })
                        .child("Font Family"),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(theme::s(4.0))
                        .children(font_families.into_iter().map(|(fam, lbl)| {
                            let w_f = ws_entity.clone();
                            let active = ov.font_family.as_deref() == fam;
                            chip_btn(
                                format!("ps-fam-{lbl}-{seq}"),
                                lbl,
                                active,
                                Box::new(move |_, cx| {
                                    w_f.update(cx, |ws, cx| {
                                        ws.update_pane_settings(
                                            slot,
                                            tab_id,
                                            |o| o.font_family = fam.map(str::to_string),
                                            cx,
                                        );
                                    });
                                }),
                            )
                        })),
                ),
        )
        // Scroll Speed stepper
        .child(stepper_row(
            "scroll",
            "Scroll Speed",
            format!("{eff_scroll:.2}×"),
            ov.scroll_speed.is_some(),
            Box::new(move |_, cx| {
                ws_sdec.update(cx, |ws, cx| {
                    let next = ((eff_scroll - 0.25).clamp(0.25, 3.0) * 4.0).round() / 4.0;
                    let val = if (next - global_scroll).abs() < 0.01 { None } else { Some(next) };
                    ws.update_pane_settings(slot, tab_id, |o| o.scroll_speed = val, cx);
                });
            }),
            Box::new(move |_, cx| {
                ws_sinc.update(cx, |ws, cx| {
                    let next = ((eff_scroll + 0.25).clamp(0.25, 3.0) * 4.0).round() / 4.0;
                    let val = if (next - global_scroll).abs() < 0.01 { None } else { Some(next) };
                    ws.update_pane_settings(slot, tab_id, |o| o.scroll_speed = val, cx);
                });
            }),
        ));

    if !is_editor {
        let ws_tdec = ws_entity.clone();
        let ws_tinc = ws_entity.clone();
        let global_tui = ws.settings.tui_wheel_sensitivity;
        let cursors: [(Option<&'static str>, &'static str); 5] = [
            (None, "Global"),
            (Some("auto"), "Auto"),
            (Some("block"), "Block"),
            (Some("beam"), "Beam"),
            (Some("underline"), "Line"),
        ];
        let tri_opts: [(Option<bool>, &'static str); 3] = [
            (None, "Global"),
            (Some(true), "On"),
            (Some(false), "Off"),
        ];
        card = card
            .child(stepper_row(
                "tui",
                "TUI Wheel",
                format!("{eff_tui:.2}×"),
                ov.tui_wheel_sensitivity.is_some(),
                Box::new(move |_, cx| {
                    ws_tdec.update(cx, |ws, cx| {
                        let next = ((eff_tui - 0.25).clamp(0.25, 3.0) * 4.0).round() / 4.0;
                        let val = if (next - global_tui).abs() < 0.01 { None } else { Some(next) };
                        ws.update_pane_settings(slot, tab_id, |o| o.tui_wheel_sensitivity = val, cx);
                    });
                }),
                Box::new(move |_, cx| {
                    ws_tinc.update(cx, |ws, cx| {
                        let next = ((eff_tui + 0.25).clamp(0.25, 3.0) * 4.0).round() / 4.0;
                        let val = if (next - global_tui).abs() < 0.01 { None } else { Some(next) };
                        ws.update_pane_settings(slot, tab_id, |o| o.tui_wheel_sensitivity = val, cx);
                    });
                }),
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme::s(4.0))
                    .child(
                        div()
                            .text_size(theme::st(11.0))
                            .text_color(if ov.cursor_shape.is_some() {
                                theme::ink_bright()
                            } else {
                                theme::ink_secondary()
                            })
                            .child("Cursor"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(theme::s(4.0))
                            .children(cursors.into_iter().map(|(cur, lbl)| {
                                let w_c = ws_entity.clone();
                                let active = ov.cursor_shape.as_deref() == cur;
                                chip_btn(
                                    format!("ps-cur-{lbl}-{seq}"),
                                    lbl,
                                    active,
                                    Box::new(move |_, cx| {
                                        w_c.update(cx, |ws, cx| {
                                            ws.update_pane_settings(
                                                slot,
                                                tab_id,
                                                |o| o.cursor_shape = cur.map(str::to_string),
                                                cx,
                                            );
                                        });
                                    }),
                                )
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(theme::s(6.0))
                    .child(
                        div()
                            .text_size(theme::st(11.0))
                            .text_color(if ov.predictive_echo.is_some() {
                                theme::ink_bright()
                            } else {
                                theme::ink_secondary()
                            })
                            .child("Predictive Echo"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme::s(3.0))
                            .children(tri_opts.into_iter().map(|(val, lbl)| {
                                let w_p = ws_entity.clone();
                                let active = ov.predictive_echo == val;
                                chip_btn(
                                    format!("ps-pe-{lbl}-{seq}"),
                                    lbl,
                                    active,
                                    Box::new(move |_, cx| {
                                        w_p.update(cx, |ws, cx| {
                                            ws.update_pane_settings(
                                                slot,
                                                tab_id,
                                                |o| o.predictive_echo = val,
                                                cx,
                                            );
                                        });
                                    }),
                                )
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(theme::s(6.0))
                    .child(
                        div()
                            .text_size(theme::st(11.0))
                            .text_color(if ov.copy_on_select.is_some() {
                                theme::ink_bright()
                            } else {
                                theme::ink_secondary()
                            })
                            .child("Copy on Select"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme::s(3.0))
                            .children(tri_opts.into_iter().map(|(val, lbl)| {
                                let w_c = ws_entity.clone();
                                let active = ov.copy_on_select == val;
                                chip_btn(
                                    format!("ps-cs-{lbl}-{seq}"),
                                    lbl,
                                    active,
                                    Box::new(move |_, cx| {
                                        w_c.update(cx, |ws, cx| {
                                            ws.update_pane_settings(
                                                slot,
                                                tab_id,
                                                |o| o.copy_on_select = val,
                                                cx,
                                            );
                                        });
                                    }),
                                )
                            })),
                    ),
            );
    } else {
        let tab_sizes: [(Option<usize>, &'static str); 4] = [
            (None, "Global"),
            (Some(2), "2"),
            (Some(4), "4"),
            (Some(8), "8"),
        ];
        card = card.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(theme::s(6.0))
                .child(
                    div()
                        .text_size(theme::st(11.0))
                        .text_color(if ov.tab_size.is_some() {
                            theme::ink_bright()
                        } else {
                            theme::ink_secondary()
                        })
                        .child("Tab Size"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::s(3.0))
                        .children(tab_sizes.into_iter().map(|(val, lbl)| {
                            let w_t = ws_entity.clone();
                            let active = ov.tab_size == val;
                            chip_btn(
                                format!("ps-ts-{lbl}-{seq}"),
                                lbl,
                                active,
                                Box::new(move |_, cx| {
                                    w_t.update(cx, |ws, cx| {
                                        ws.update_pane_settings(
                                            slot,
                                            tab_id,
                                            |o| o.tab_size = val,
                                            cx,
                                        );
                                    });
                                }),
                            )
                        })),
                ),
        );
        if let Some(ed_ent) = editor_ent {
            let e_on = ed_ent.clone();
            let e_off = ed_ent;
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(theme::s(6.0))
                    .child(
                        div()
                            .text_size(theme::st(11.0))
                            .text_color(theme::ink_secondary())
                            .child("Follow Edits"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme::s(3.0))
                            .child(chip_btn(
                                format!("ps-fe-on-{seq}"),
                                "On",
                                editor_follow,
                                Box::new(move |_, cx| {
                                    e_on.update(cx, |e, cx| {
                                        e.follow_edits = true;
                                        cx.notify();
                                    });
                                }),
                            ))
                            .child(chip_btn(
                                format!("ps-fe-off-{seq}"),
                                "Off",
                                !editor_follow,
                                Box::new(move |_, cx| {
                                    e_off.update(cx, |e, cx| {
                                        e.follow_edits = false;
                                        cx.notify();
                                    });
                                }),
                            )),
                    ),
            );
        }
    }

    card = card.child(
        div()
            .pt(theme::s(5.0))
            .border_t_1()
            .border_color(theme::border_subtle())
            .font_family(theme::mono_font_family())
            .text_size(theme::st(10.0))
            .text_color(theme::ink_muted())
            .child("Scoped to this pane only · Ctrl+Wheel to zoom"),
    );

    let animated_card: AnyElement = if reduced_motion {
        card.into_any_element()
    } else {
        card.with_animation(
            SharedString::from(format!("pane-settings-pop-{seq}")),
            Animation::new(Duration::from_millis(155)).with_easing(theme::ease_apple_spring),
            move |el, d| el.opacity(0.15 + 0.85 * d).top(px(y + theme::sf((1.0 - d) * -6.0))),
        )
        .into_any_element()
    };

    Some(
        div()
            .id(SharedString::from(format!("pane-settings-backdrop-{seq}")))
            .absolute()
            .inset_0()
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                cx.stop_propagation();
                ws_close_l.update(cx, |ws, cx| {
                    ws.pane_settings_popover = None;
                    cx.notify();
                });
            })
            .on_mouse_down(MouseButton::Right, move |_, _, cx| {
                cx.stop_propagation();
                ws_close_r.update(cx, |ws, cx| {
                    ws.pane_settings_popover = None;
                    cx.notify();
                });
            })
            .child(animated_card)
            .into_any_element(),
    )
}

fn format_code_window_title(active_file: Option<&str>) -> String {
    match active_file.map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) => format!("SRV — {name}"),
        None => "SRV — File View".to_string(),
    }
}

/// Detached OS window hosting the Workspace's Code group (`GroupRole::Code`) full-screen
/// so the user can native Alt+Tab between the terminal window and full-width files.
pub struct CodeWindow {
    ws: Entity<Workspace>,
    focus_handle: FocusHandle,
    last_title: String,
    confirm_focus_touched: bool,
    _ws_sub: Subscription,
    _activation_sub: Subscription,
    _focus_lost_sub: Subscription,
}

impl CodeWindow {
    fn new(
        ws: Entity<Workspace>,
        initial_title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let _ws_sub = cx.observe(&ws, |_, _, cx| cx.notify());
        let _activation_sub = cx.observe_window_activation(window, |_, window, cx| {
            window.set_background_appearance(theme::preferred_window_background());
            cx.notify();
        });
        let _focus_lost_sub = cx.on_focus_lost(window, |cw, window, cx| {
            let ws_r = cw.ws.read(cx);
            let has_confirm = ws_r.confirm_modal.is_some()
                && ws_r.confirm_modal_window == Some(window.window_handle());
            if has_confirm {
                cw.focus_handle.focus(window);
                return;
            }
            let slot = ws_r.group_slot(GroupRole::Code);
            if let Some(tab) = ws_r.groups[slot].active_tab() {
                tab.focus(window, cx);
            } else {
                cw.focus_handle.focus(window);
            }
        });
        let focus_handle = cx.focus_handle();
        ws.update(cx, |ws, _| {
            ws.code_window_focus = Some(focus_handle.clone());
        });
        Self {
            ws,
            focus_handle,
            last_title: initial_title,
            confirm_focus_touched: false,
            _ws_sub,
            _activation_sub,
            _focus_lost_sub,
        }
    }

    fn dock_back(&self, window: &mut Window, cx: &mut Context<Self>) {
        let main_win = self.ws.read(cx).main_window;
        self.ws
            .update(cx, |ws, cx| ws.on_code_window_closed(true, cx));
        window.remove_window();
        cx.spawn(async move |_, cx| {
            let _ = cx.update(|cx| {
                let _ = main_win.update(cx, |_, w, _| w.activate_window());
            });
        })
        .detach();
    }

    fn switch_code_tab_relative(
        &self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ws.update(cx, |ws, cx| {
            let slot = ws.group_slot(GroupRole::Code);
            let len = ws.groups[slot].tabs.len();
            if len == 0 {
                return;
            }
            let cur = ws.groups[slot].active_idx.unwrap_or(0) as isize;
            let next = (cur + delta).rem_euclid(len as isize) as usize;
            ws.groups[slot].active_idx = Some(next);
            ws.tab_anim_seqs[slot] = ws.tab_anim_seqs[slot].wrapping_add(1);
            ws.groups[slot].tabs[next].focus(window, cx);
            cx.notify();
        });
    }

    fn switch_code_tab_index(
        &self,
        target_idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ws.update(cx, |ws, cx| {
            let slot = ws.group_slot(GroupRole::Code);
            let len = ws.groups[slot].tabs.len();
            if len == 0 {
                return;
            }
            let idx = if target_idx == 8 {
                len - 1
            } else if target_idx < len {
                target_idx
            } else {
                return;
            };
            ws.groups[slot].active_idx = Some(idx);
            ws.tab_anim_seqs[slot] = ws.tab_anim_seqs[slot].wrapping_add(1);
            ws.groups[slot].tabs[idx].focus(window, cx);
            cx.notify();
        });
    }

    fn handle_capture_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        let mods = ks.modifiers;
        let (has_cm, has_ps, has_confirm) = {
            let ws_r = self.ws.read(cx);
            (
                ws_r.context_menu.open,
                ws_r.pane_settings_popover
                    .as_ref()
                    .is_some_and(|p| p.window == window.window_handle()),
                ws_r.confirm_modal.is_some()
                    && ws_r.confirm_modal_window == Some(window.window_handle()),
            )
        };
        if !mods.control && !mods.alt && !mods.platform && ks.key.eq_ignore_ascii_case("escape") {
            if has_ps {
                cx.stop_propagation();
                self.ws.update(cx, |ws, cx| {
                    ws.pane_settings_popover = None;
                    cx.notify();
                });
                return;
            }
            if has_cm {
                cx.stop_propagation();
                self.ws.update(cx, |ws, cx| {
                    ws.context_menu.close();
                    ws.context_menu_window = None;
                    cx.notify();
                });
                return;
            }
            if has_confirm {
                cx.stop_propagation();
                self.ws.update(cx, |ws, cx| {
                    ws.dismiss_confirm_modal(Some(window), cx);
                });
                return;
            }
        }
        if !has_confirm {
            self.confirm_focus_touched = false;
        }
        if has_confirm
            && !mods.control
            && !mods.alt
            && !mods.platform
            && ks.key.eq_ignore_ascii_case("tab")
        {
            cx.stop_propagation();
            window.prevent_default();
            self.confirm_focus_touched = true;
            self.ws
                .update(cx, |ws, _| ws.cycle_confirm_modal_focus(mods.shift, window));
            cx.notify();
            return;
        }
        if has_confirm
            && !mods.control
            && !mods.alt
            && !mods.platform
            && (ks.key.eq_ignore_ascii_case("enter") || ks.key.eq_ignore_ascii_case("return"))
        {
            cx.stop_propagation();
            let allow = self.ws.read(cx).confirm_modal_allows_enter(window);
            if allow && !self.confirm_focus_touched {
                self.ws.update(cx, |ws, cx| {
                    ws.confirm_modal_primary(Some(window), cx);
                });
            }
            return;
        }
        if has_cm || has_ps || has_confirm {
            return;
        }
        if let Some(tab_cmd) = crate::terminal::emulator::match_tab_hotkey(
            &ks.key,
            ks.key_char.as_deref(),
            mods.control,
            mods.alt,
            mods.shift,
            mods.platform,
        ) {
            cx.stop_propagation();
            match tab_cmd {
                crate::terminal::emulator::TabHotkey::Next => {
                    self.switch_code_tab_relative(1, window, cx);
                }
                crate::terminal::emulator::TabHotkey::Prev => {
                    self.switch_code_tab_relative(-1, window, cx);
                }
                crate::terminal::emulator::TabHotkey::Index(idx) => {
                    self.switch_code_tab_index(idx, window, cx);
                }
            }
        }
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let has_confirm = {
            let ws_r = self.ws.read(cx);
            ws_r.confirm_modal.is_some()
                && ws_r.confirm_modal_window == Some(window.window_handle())
        };
        if has_confirm {
            return;
        }
        let ks = &event.keystroke;
        let key = ks.key.to_ascii_lowercase();
        let mods = ks.modifiers;
        let norm = normalize_hotkey(&key, ks.key_char.as_deref());

        if !mods.control && !mods.alt && !mods.platform && key == "f11" {
            cx.stop_propagation();
            window.toggle_fullscreen();
            return;
        }
        if (mods.control || mods.platform) && mods.shift && !mods.alt && norm == Some('o') {
            cx.stop_propagation();
            self.dock_back(window, cx);
            return;
        }
        if (mods.control || mods.platform) && !mods.alt && norm == Some('w') {
            cx.stop_propagation();
            self.ws.update(cx, |ws, cx| {
                let slot = ws.group_slot(GroupRole::Code);
                if let Some(idx) = ws.groups[slot].active_idx {
                    ws.close_tab(slot, idx, Some(window), cx);
                }
            });
            return;
        }
        if (mods.control || mods.platform) && !mods.alt && (key == "=" || key == "+") {
            cx.stop_propagation();
            self.ws.update(cx, |ws, cx| {
                ws.adjust_editor_font_size(
                    Some(if mods.shift { 0.05 } else { 0.5 }),
                    mods.shift,
                    cx,
                );
            });
            return;
        }
        if (mods.control || mods.platform) && !mods.alt && (key == "-" || key == "_") {
            cx.stop_propagation();
            self.ws.update(cx, |ws, cx| {
                ws.adjust_editor_font_size(
                    Some(if mods.shift { -0.05 } else { -0.5 }),
                    mods.shift,
                    cx,
                );
            });
            return;
        }
        if (mods.control || mods.platform) && !mods.alt && (key == "0" || key == ")") {
            cx.stop_propagation();
            self.ws.update(cx, |ws, cx| {
                ws.adjust_editor_font_size(None, mods.shift, cx);
            });
        }
    }
}

impl Focusable for CodeWindow {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for CodeWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self.ws.read(cx).code_window_title(cx);
        if title != self.last_title {
            window.set_window_title(&title);
            self.last_title = title;
        }

        let ws_r = self.ws.read(cx);
        let code_slot = ws_r.group_slot(GroupRole::Code);
        let group = &ws_r.groups[code_slot];
        let active_idx = group.active_idx;
        let follow_agent = ws_r.settings.follow_agent_code;
        let ui_font_fam: SharedString = ws_r.settings.ui_font_family.clone().into();
        let editor_font_fam = ws_r.settings.editor_font_family.clone();
        let editor_font_size = ws_r.settings.editor_font_size;
        let editor_tab_size = ws_r.settings.editor_tab_size;
        let reduced_motion = ws_r.settings.reduced_motion;
        let show_cm =
            ws_r.context_menu.open && ws_r.context_menu_window == Some(window.window_handle());
        let confirm_snap = if ws_r.confirm_modal_window == Some(window.window_handle()) {
            ws_r.confirm_modal.clone()
        } else {
            None
        };
        let toasts_snap = if cx.active_window() == Some(window.window_handle()) {
            ws_r.toasts.clone()
        } else {
            Vec::new()
        };

        struct TabSnap {
            idx: usize,
            title: String,
            icon: &'static str,
            dirty: bool,
            has_diff: bool,
            active: bool,
        }
        let tabs: Vec<TabSnap> = group
            .tabs
            .iter()
            .enumerate()
            .map(|(idx, tab)| {
                let is_active = active_idx == Some(idx);
                let (title, icon, dirty, has_diff) = match &tab.kind {
                    TabKind::Editor {
                        path,
                        pane,
                        tab_flags,
                    } => {
                        let (dirty, has_diff) = if is_active {
                            let ed = pane.read(cx);
                            (
                                ed.dirty,
                                ed.added_count + ed.modified_count + ed.deleted_count > 0,
                            )
                        } else {
                            let f = tab_flags.load(Ordering::Relaxed);
                            (
                                (f & editor_pane::TAB_FLAG_DIRTY) != 0,
                                (f & editor_pane::TAB_FLAG_HAS_DIFF) != 0,
                            )
                        };
                        (
                            path.rsplit('/').next().unwrap_or(path).to_string(),
                            icons::FILE_CODE,
                            dirty,
                            has_diff,
                        )
                    }
                    TabKind::Terminal {
                        session_id,
                        pane,
                        visible,
                        fallback_title,
                    } => {
                        visible.store(is_active, Ordering::Relaxed);
                        let title = ws_r
                            .sessions_by_server
                            .get(&tab.server_host)
                            .and_then(|list| list.iter().find(|s| s.id == *session_id))
                            .map(|s| s.display_title())
                            .unwrap_or_else(|| {
                                if is_active {
                                    pane.read(cx).session.display_title()
                                } else {
                                    fallback_title.clone()
                                }
                            });
                        (title, icons::TERMINAL, false, false)
                    }
                };
                TabSnap {
                    idx,
                    title,
                    icon,
                    dirty,
                    has_diff,
                    active: is_active,
                }
            })
            .collect();

        let active_editor = group.active_tab().and_then(|t| t.editor_pane());
        let active_tab_host = group.active_tab().map(|t| t.server_host.clone());
        let active_el = group.active_tab().map(|t| t.into_pane_element());

        let context_menu_el = if show_cm {
            let ws_cm = self.ws.clone();
            Some(context_menu::render_context_menu(
                &ws_r.context_menu,
                window.viewport_size(),
                move |_, cx| {
                    ws_cm.update(cx, |ws, cx| {
                        ws.context_menu.close();
                        ws.context_menu_window = None;
                        cx.notify();
                    });
                },
            ))
        } else {
            None
        };

        let ws_entity = self.ws.clone();
        let is_macos_chrome = cfg!(target_os = "macos") && !window.is_fullscreen();
        let window_active = window.is_window_active();
        let tab_strip = div()
            .id("cw-titlebar")
            .h(theme::s(if cfg!(target_os = "macos") { 38.0 } else { 36.0 }))
            .w_full()
            .when(is_macos_chrome, |el| el.pl(px(78.0)))
            .when(!window_active, |el| el.opacity(0.62))
            .flex_shrink_0()
            .bg(theme::bg_rail())
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .id("code-win-tabs-scroll")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .overflow_x_scroll()
                    .children(tabs.into_iter().map(|t| {
                        let idx = t.idx;
                        let is_active = t.active;
                        let ws_click = ws_entity.clone();
                        let ws_mid = ws_entity.clone();
                        let ws_rclick = ws_entity.clone();
                        let ws_close = ws_entity.clone();
                        div()
                            .id(SharedString::from(format!("cw-tab-{idx}")))
                            .relative()
                            .h_full()
                            .max_w(theme::s(210.0))
                            .overflow_hidden()
                            .px(theme::s(11.0))
                            .flex_shrink_0()
                            .bg(if is_active {
                                theme::bg_canvas()
                            } else {
                                theme::bg_rail()
                            })
                            .border_r_1()
                            .border_color(theme::border_subtle())
                            .when(!is_active, |el| el.border_b_1())
                            .hover(|s| {
                                s.bg(if is_active {
                                    theme::bg_canvas()
                                } else {
                                    theme::bg_surface()
                                })
                            })
                            .flex()
                            .items_center()
                            .gap(theme::s(7.0))
                            .cursor_pointer()
                            .on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                ws_click.update(cx, |ws, cx| {
                                    let slot = ws.group_slot(GroupRole::Code);
                                    if idx < ws.groups[slot].tabs.len() {
                                        ws.groups[slot].active_idx = Some(idx);
                                        ws.groups[slot].tabs[idx].focus(window, cx);
                                        cx.notify();
                                    }
                                });
                            })
                            .on_mouse_down(MouseButton::Middle, move |_, window, cx| {
                                cx.stop_propagation();
                                ws_mid.update(cx, |ws, cx| {
                                    let slot = ws.group_slot(GroupRole::Code);
                                    ws.close_tab(slot, idx, Some(window), cx);
                                });
                            })
                            .on_mouse_down(MouseButton::Right, move |ev, window, cx| {
                                cx.stop_propagation();
                                ws_rclick.update(cx, |ws, cx| {
                                    let slot = ws.group_slot(GroupRole::Code);
                                    ws.show_tab_menu(slot, idx, ev.position, window, cx);
                                });
                            })
                            .when(is_active, |el| {
                                el.child(
                                    div()
                                        .absolute()
                                        .top_0()
                                        .left_0()
                                        .right_0()
                                        .h(px(2.0))
                                        .bg(theme::accent()),
                                )
                            })
                            .child(icons::icon(
                                t.icon,
                                13.0,
                                if is_active {
                                    theme::accent_link()
                                } else {
                                    theme::ink_muted()
                                },
                            ))
                            .when_some(
                                if t.dirty {
                                    Some(theme::waiting())
                                } else if t.has_diff {
                                    Some(theme::diff_added_bar())
                                } else {
                                    None
                                },
                                |el, dot_color| {
                                    el.child(
                                        div()
                                            .w(theme::s(6.0))
                                            .h(theme::s(6.0))
                                            .rounded(theme::s(3.0))
                                            .flex_shrink_0()
                                            .bg(dot_color),
                                    )
                                },
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(theme::st(12.0))
                                    .text_color(if is_active {
                                        theme::ink_bright()
                                    } else {
                                        theme::ink_secondary()
                                    })
                                    .child(SharedString::from(t.title)),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("cw-tab-close-{idx}")))
                                    .flex_shrink_0()
                                    .ml(theme::s(2.0))
                                    .w(theme::s(22.0))
                                    .h(theme::s(22.0))
                                    .rounded(theme::s(5.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(|s| s.bg(theme::bg_elevated()))
                                    .active(|s| s.opacity(0.75))
                                    .tooltip(tooltip::tip("Close Tab", Some("Ctrl+W")))
                                    .on_click(move |_, window, cx| {
                                        cx.stop_propagation();
                                        ws_close.update(cx, |ws, cx| {
                                            let slot = ws.group_slot(GroupRole::Code);
                                            ws.close_tab(slot, idx, Some(window), cx);
                                        });
                                    })
                                    .child(icons::icon(
                                        icons::CLOSE,
                                        12.0,
                                        if is_active {
                                            theme::ink_primary()
                                        } else {
                                            theme::ink_muted()
                                        },
                                    )),
                            )
                    }))
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .border_b_1()
                            .border_color(theme::border_subtle())
                            .when(cfg!(target_os = "macos"), |el| {
                                el.window_control_area(WindowControlArea::Drag)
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
                    .h_full()
                    .px(theme::s(8.0))
                    .border_b_1()
                    .border_color(theme::border_subtle())
                    .flex()
                    .items_center()
                    .gap(theme::s(6.0))
                    .child(titlebar_icon_btn(
                        "cw-fullscreen",
                        "Toggle Fullscreen",
                        Some("F11"),
                        icons::SCREEN_FULL,
                        window.is_fullscreen(),
                        |_, window, _| window.toggle_fullscreen(),
                    ))
                    .child(
                        div()
                            .id("cw-dock-back")
                            .h(theme::s(23.0))
                            .px(theme::s(8.0))
                            .rounded(theme::s(6.0))
                            .bg(theme::bg_surface())
                            .border_1()
                            .border_color(theme::border_subtle())
                            .hover(|s| s.bg(theme::bg_elevated()).border_color(theme::accent()))
                            .active(|s| s.opacity(0.75))
                            .tooltip(tooltip::tip(
                                "Dock File View back into Main Window",
                                Some("Ctrl+Shift+O"),
                            ))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(theme::s(5.0))
                            .text_size(theme::st(11.0))
                            .text_color(theme::ink_primary())
                            .on_click(cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.dock_back(window, cx);
                            }))
                            .child(icons::icon(
                                icons::SPLIT_HORIZONTAL,
                                12.5,
                                theme::accent_link(),
                            ))
                            .child("Dock"),
                    ),
            );

        let cw_status_info = active_editor.as_ref().map(|editor| {
            let ed = editor.read(cx);
            (
                ed.server_host.clone(),
                ed.cursor_line + 1,
                ed.cursor_col + 1,
                ed.binary,
                ed.truncated,
                ed.live_ws,
            )
        });

        let breadcrumbs = active_editor.map(|editor| {
            let ed = editor.read(cx);
            let host = ed.server_host.clone();
            let path = ed.path.clone();
            let live_badge = if ed.live_ws { "live" } else { "poll" };
            let added = ed.added_count;
            let modified = ed.modified_count;
            let deleted = ed.deleted_count;
            let agent_note = ed.last_agent_note.clone();
            let follow = ed.follow_edits;
            let dirty = ed.dirty;
            let saving = ed.saving;
            let conflict = ed.external_conflict;
            let cw_cursor_pos = if cfg!(target_os = "macos") && !ed.binary {
                Some(format!("Ln {}, Col {}", ed.cursor_line + 1, ed.cursor_col + 1))
            } else {
                None
            };
            let ed_follow = editor.clone();
            let ed_reload = editor.clone();
            let ed_save = editor.clone();
            let ws_fa = ws_entity.clone();
            let ws_pc = ws_entity.clone();
            let host_pc = host.clone();
            let path_pc = path.clone();

            div()
                .h(theme::s(28.0))
                .px(theme::s(12.0))
                .bg(theme::bg_canvas())
                .border_b_1()
                .border_color(theme::border_subtle())
                .flex()
                .items_center()
                .justify_between()
                .gap(theme::s(8.0))
                .overflow_hidden()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(theme::s(5.0))
                        .overflow_hidden()
                        .child(icons::icon(icons::SERVER, 12.0, theme::ink_muted()))
                        .child(
                            div()
                                .flex_shrink_0()
                                .whitespace_nowrap()
                                .text_size(theme::st(11.0))
                                .text_color(theme::ink_secondary())
                                .child(SharedString::from(host)),
                        )
                        .child(icons::icon(icons::CHEVRON_RIGHT, 12.0, theme::ink_muted()))
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(10.5))
                                .text_color(theme::ink_primary())
                                .child(SharedString::from(path)),
                        )
                        .child(
                            div()
                                .ml(theme::s(4.0))
                                .flex_shrink_0()
                                .px(theme::s(6.0))
                                .rounded(theme::s(4.0))
                                .bg(theme::ready_tint())
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(10.5))
                                .text_color(theme::ready())
                                .child(SharedString::from(format!("● {live_badge}"))),
                        )
                        .when_some(agent_note, |el, note| {
                            el.child(
                                div()
                                    .flex_shrink_0()
                                    .px(theme::s(6.0))
                                    .rounded(theme::s(4.0))
                                    .bg(theme::accent())
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.5))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme::accent_fg())
                                    .child(SharedString::from(note)),
                            )
                        })
                        .when(added > 0, |el| {
                            el.child(
                                div()
                                    .flex_shrink_0()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.0))
                                    .text_color(theme::diff_added_bar())
                                    .child(SharedString::from(format!("+{added}"))),
                            )
                        })
                        .when(modified > 0, |el| {
                            el.child(
                                div()
                                    .flex_shrink_0()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.0))
                                    .text_color(theme::diff_modified_bar())
                                    .child(SharedString::from(format!("~{modified}"))),
                            )
                        })
                        .when(deleted > 0, |el| {
                            el.child(
                                div()
                                    .flex_shrink_0()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.0))
                                    .text_color(theme::diff_deleted_bar())
                                    .child(SharedString::from(format!("-{deleted}"))),
                            )
                        })
                        .when_some(cw_cursor_pos, |el, pos| {
                            el.child(
                                div()
                                    .ml(theme::s(6.0))
                                    .flex_shrink_0()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.5))
                                    .text_color(theme::ink_muted())
                                    .child(SharedString::from(pos)),
                            )
                        }),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(theme::s(4.0))
                        .child(
                            div()
                                .id("cw-follow-agent")
                                .h(theme::s(22.0))
                                .px(theme::s(7.0))
                                .rounded(theme::s(5.0))
                                .bg(if follow_agent {
                                    theme::bg_list_active()
                                } else {
                                    theme::bg_rail()
                                })
                                .hover(|s| s.bg(theme::bg_elevated()))
                                .active(|s| s.opacity(0.75))
                                .tooltip(tooltip::tip(
                                    "Automatically open files modified or inspected by the active agent",
                                    None,
                                ))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(10.0))
                                .text_color(if follow_agent {
                                    theme::accent_link()
                                } else {
                                    theme::ink_muted()
                                })
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    ws_fa.update(cx, |ws, cx| {
                                        ws.settings.follow_agent_code =
                                            !ws.settings.follow_agent_code;
                                        if !ws.settings.follow_agent_code {
                                            ws.agent_follow_tab = None;
                                        }
                                        ws.persist_layout();
                                        ws.sync_dir_activity_watch(cx);
                                        cx.notify();
                                    });
                                })
                                .child(if follow_agent {
                                    "Auto-Open Files: ON"
                                } else {
                                    "Auto-Open Files: OFF"
                                }),
                        )
                        .child(
                            div()
                                .id("cw-follow-edits")
                                .h(theme::s(22.0))
                                .px(theme::s(7.0))
                                .rounded(theme::s(5.0))
                                .bg(if follow {
                                    theme::bg_list_active()
                                } else {
                                    theme::bg_rail()
                                })
                                .hover(|s| s.bg(theme::bg_elevated()))
                                .active(|s| s.opacity(0.75))
                                .tooltip(tooltip::tip(
                                    "Auto-scroll to live remote edits",
                                    None,
                                ))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(10.0))
                                .text_color(if follow {
                                    theme::ink_bright()
                                } else {
                                    theme::ink_muted()
                                })
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    ed_follow.update(cx, |e, cx| e.toggle_follow_edits(cx));
                                })
                                .child(if follow {
                                    "Auto-Scroll: ON"
                                } else {
                                    "Auto-Scroll: OFF"
                                }),
                        )
                        .when(conflict || dirty, |el| {
                            el.child(breadcrumb_action(
                                "cw-ed-reload",
                                "Reload",
                                "Reload file from server",
                                None,
                                move |_, _, cx| {
                                    ed_reload.update(cx, |e, cx| e.reload_from_remote(cx));
                                },
                            ))
                        })
                        .child(breadcrumb_action(
                            "cw-ed-open-pc",
                            "Open on PC",
                            "Download and open this file in your OS default app",
                            None,
                            move |_, _, cx| {
                                ws_pc.update(cx, |ws, cx| {
                                    ws.open_file_on_pc(&host_pc, path_pc.clone(), cx);
                                });
                            },
                        ))
                        .child(
                            div()
                                .id("cw-ed-save")
                                .h(theme::s(22.0))
                                .px(theme::s(8.0))
                                .rounded(theme::s(5.0))
                                .bg(if saving {
                                    theme::bg_rail()
                                } else if dirty {
                                    theme::btn_primary_bg()
                                } else {
                                    theme::bg_rail()
                                })
                                .when(!saving, |el| {
                                    el.hover(|s| {
                                        s.bg(if dirty {
                                            theme::btn_primary_hover()
                                        } else {
                                            theme::bg_elevated()
                                        })
                                    })
                                    .active(|s| s.opacity(0.75))
                                    .cursor_pointer()
                                })
                                .when(saving, |el| el.opacity(0.65))
                                .tooltip(tooltip::tip(
                                    if saving {
                                        "Saving file…"
                                    } else {
                                        "Save file to server"
                                    },
                                    Some("Ctrl+S"),
                                ))
                                .flex()
                                .items_center()
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(10.0))
                                .text_color(if saving {
                                    theme::ink_muted()
                                } else if dirty {
                                    theme::btn_primary_fg()
                                } else {
                                    theme::ink_muted()
                                })
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    if !saving {
                                        ed_save.update(cx, |e, cx| e.save(false, cx));
                                    }
                                })
                                .child(if saving { "Saving…" } else { "Save" }),
                        ),
                )
        });

        let cw_status_bar = {
            let (srv_host, ln_col, encoding, extra_note) = match cw_status_info {
                Some((host, ln, col, binary, truncated, _)) => (
                    host,
                    if binary {
                        None
                    } else {
                        Some(format!("Ln {ln}, Col {col}"))
                    },
                    if binary { "Binary" } else { "UTF-8" },
                    if truncated { Some("Preview truncated") } else { None },
                ),
                None => (
                    active_tab_host.unwrap_or_default(),
                    None,
                    "UTF-8",
                    None,
                ),
            };
            div()
                .h(theme::s(22.0))
                .w_full()
                .flex_shrink_0()
                .px(theme::s(10.0))
                .bg(theme::bg_rail())
                .border_t_1()
                .border_color(theme::border_subtle())
                .flex()
                .items_center()
                .justify_between()
                .gap(theme::s(12.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::s(8.0))
                        .when(!srv_host.is_empty(), |row| {
                            row.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(theme::s(4.0))
                                    .child(icons::icon(icons::SERVER, 11.5, theme::accent_link()))
                                    .child(
                                        div()
                                            .font_family(theme::mono_font_family())
                                            .text_size(theme::st(10.0))
                                            .text_color(theme::ink_primary())
                                            .child(SharedString::from(format!("Node: {srv_host}"))),
                                    ),
                            )
                        })
                        .when_some(extra_note, |row, note| {
                            row.child(
                                div()
                                    .font_family(theme::mono_font_family())
                                    .text_size(theme::st(10.0))
                                    .text_color(theme::waiting())
                                    .child(note),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::s(12.0))
                        .font_family(theme::mono_font_family())
                        .text_size(theme::st(10.0))
                        .text_color(theme::ink_secondary())
                        .when_some(ln_col, |row, pos| {
                            row.child(
                                div()
                                    .text_color(theme::ink_primary())
                                    .child(SharedString::from(pos)),
                            )
                        })
                        .child(SharedString::from(format!("Spaces: {editor_tab_size}")))
                        .child(encoding)
                        .child(SharedString::from(format!(
                            "{editor_font_fam} {editor_font_size:.1}px"
                        ))),
                )
        };

        let confirm_modal_el = confirm_snap.as_ref().map(|m| {
            let ws_r = self.ws.read(cx);
            let handles = ws_r.confirm_modal_focus_handles();
            render_confirm_modal_view(m, reduced_motion, self.ws.clone(), handles)
        });

        let toast_el = if toasts_snap.is_empty() {
            None
        } else {
            let ws_weak = self.ws.downgrade();
            Some(
                div()
                    .id("cw-toast-stack")
                    .absolute()
                    .bottom(theme::s(32.0))
                    .right(theme::s(16.0))
                    .flex()
                    .flex_col()
                    .items_end()
                    .gap(theme::s(2.0))
                    .children(toasts_snap.into_iter().map(|t| {
                        let id = t.id;
                        let w0 = ws_weak.clone();
                        let w1 = ws_weak.clone();
                        let w2 = ws_weak.clone();
                        notification_overlay::render_toast_card(
                            &t,
                            "cw-toast",
                            move |_, _, cx| {
                                if let Some(ent) = w0.upgrade() {
                                    ent.update(cx, |_, cx| cx.notify());
                                }
                            },
                            move |_, cx| {
                                if let Some(ent) = w1.upgrade() {
                                    ent.update(cx, |ws, cx| ws.dismiss_toast(id, cx));
                                }
                            },
                            move |_, cx| {
                                if let Some(ent) = w2.upgrade() {
                                    ent.update(cx, |ws, cx| ws.dismiss_toast(id, cx));
                                }
                            },
                        )
                    })),
            )
        };

        let pane_settings_el =
            render_pane_settings_popover(self.ws.read(cx), self.ws.clone(), window, cx);

        div()
            .id("code-window-root")
            .track_focus(&self.focus_handle)
            .capture_key_down(cx.listener(Self::handle_capture_key_down))
            .on_key_down(cx.listener(Self::handle_key_down))
            .relative()
            .size_full()
            .bg(theme::bg_canvas())
            .text_color(theme::ink_primary())
            .font_family(ui_font_fam)
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(tab_strip)
            .when_some(breadcrumbs, |col, bc| col.child(bc))
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .min_h_0()
                    .overflow_hidden()
                    .when_some(active_el, |el, pane| el.child(pane)),
            )
            .when(!cfg!(target_os = "macos"), |col| col.child(cw_status_bar))
            .when_some(confirm_modal_el, |root, m| root.child(m))
            .when_some(toast_el, |root, t| root.child(t))
            .when_some(pane_settings_el, |root, p| root.child(p))
            .when_some(context_menu_el, |root, cm| root.child(cm))
    }
}

/// Pure decision rule for whether pressing Return/Enter may trigger the primary confirm action.
/// Apple HIG `alerts.md`: destructive confirmations must NEVER auto-confirm on Return.
pub(crate) fn confirm_modal_should_accept_enter(modal: Option<&ConfirmModal>) -> bool {
    modal.is_some_and(|m| !m.danger)
}

pub(crate) fn next_modal_focus_index(cur: Option<usize>, len: usize, reverse: bool) -> usize {
    if len == 0 {
        return 0;
    }
    match (cur, reverse) {
        (None, false) => 0,
        (None, true) => len - 1,
        (Some(i), false) => (i + 1) % len,
        (Some(i), true) => (i + len - 1) % len,
    }
}

fn active_non_confirm_modal_from_flags(
    shortcuts: bool,
    file_prompt: bool,
    rename: bool,
    new_session: bool,
    access: bool,
    invite: bool,
    onboard: bool,
) -> Option<ActiveBlockingModal> {
    if shortcuts {
        Some(ActiveBlockingModal::Shortcuts)
    } else if file_prompt {
        Some(ActiveBlockingModal::FilePrompt)
    } else if rename {
        Some(ActiveBlockingModal::Rename)
    } else if new_session {
        Some(ActiveBlockingModal::NewSession)
    } else if access {
        Some(ActiveBlockingModal::Access)
    } else if invite {
        Some(ActiveBlockingModal::Invite)
    } else if onboard {
        Some(ActiveBlockingModal::Onboard)
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TabNavTarget {
    ConfirmModal,
    BlockingModal,
    Palette,
    FullKeyboardView,
}

fn tab_nav_target(
    confirm_open: bool,
    palette_open: bool,
    active_modal: Option<ActiveBlockingModal>,
    view_mode: ViewMode,
) -> Option<TabNavTarget> {
    if confirm_open {
        Some(TabNavTarget::ConfirmModal)
    } else if active_modal == Some(ActiveBlockingModal::Shortcuts) {
        Some(TabNavTarget::BlockingModal)
    } else if palette_open {
        Some(TabNavTarget::Palette)
    } else if active_modal.is_some() {
        Some(TabNavTarget::BlockingModal)
    } else if matches!(view_mode, ViewMode::Settings | ViewMode::Access) {
        Some(TabNavTarget::FullKeyboardView)
    } else {
        None
    }
}

fn can_submit_new_session_on_enter(
    confirm_open: bool,
    palette_open: bool,
    active_modal: Option<ActiveBlockingModal>,
    modal_control_focused: bool,
) -> bool {
    !confirm_open
        && !palette_open
        && active_modal == Some(ActiveBlockingModal::NewSession)
        && !modal_control_focused
}

/// Steps focus forward or backward strictly inside a focus-trap container, skipping any
/// background tab stops and preventing focus from leaking outside the active modal.
fn step_trapped_focus<S, Id: PartialEq>(
    state: &mut S,
    reverse: bool,
    max_steps: usize,
    mut current: impl FnMut(&S) -> Option<Id>,
    mut is_in_trap: impl FnMut(&S) -> bool,
    mut focus_trap: impl FnMut(&mut S),
    mut step: impl FnMut(&mut S, bool),
) -> bool {
    if !is_in_trap(state) {
        focus_trap(state);
    }
    let mut first_outside: Option<Id> = None;
    for _ in 0..max_steps {
        step(state, reverse);
        if is_in_trap(state) {
            return true;
        }
        let cur = current(state);
        match (&first_outside, cur) {
            (_, None) => break,
            (Some(first), Some(ref id)) if first == id => break,
            (None, Some(id)) => first_outside = Some(id),
            _ => {}
        }
    }
    focus_trap(state);
    false
}

pub(crate) fn render_confirm_modal_view(
    modal: &ConfirmModal,
    reduced_motion: bool,
    ws: Entity<Workspace>,
    focus_handles: (&FocusHandle, &FocusHandle, &FocusHandle),
) -> AnyElement {
    let (cancel_focus, secondary_focus, primary_focus) = focus_handles;
    let ws_cancel_x = ws.clone();
    let ws_cancel = ws.clone();
    let ws_secondary = ws.clone();
    let ws_primary = ws;
    let danger = modal.danger;
    let no_motion = reduced_motion || theme::reduced_motion();
    let icon_path = if danger { icons::TRASH } else { icons::FILE_CODE };
    let icon_color = if danger { theme::danger() } else { theme::waiting() };

    let card = div()
        .w(theme::s(450.0))
        .bg(theme::bg_canvas())
        .border_1()
        .border_color(if danger {
            theme::danger()
        } else {
            theme::border_widget()
        })
        .rounded(theme::s(12.0))
        .overflow_hidden()
        .flex()
        .flex_col()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .h(theme::s(40.0))
                .px(theme::s(16.0))
                .bg(theme::bg_rail())
                .border_b_1()
                .border_color(theme::border_subtle())
                .flex()
                .items_center()
                .justify_between()
                .gap(theme::s(8.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(theme::s(8.0))
                        .child(icons::icon(icon_path, 15.0, icon_color))
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_size(theme::st(13.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme::ink_bright())
                                .child(SharedString::from(modal.title.clone())),
                        ),
                )
                .child(titlebar_icon_btn(
                    "confirm-close",
                    "Cancel",
                    Some("Esc"),
                    icons::CLOSE,
                    false,
                    move |_, w, cx| {
                        ws_cancel_x.update(cx, |ws, cx| ws.dismiss_confirm_modal(Some(w), cx));
                    },
                )),
        )
        .child(
            div()
                .p(theme::s(16.0))
                .text_size(theme::st(12.0))
                .text_color(theme::ink_primary())
                .child(SharedString::from(modal.detail.clone())),
        )
        .child(
            div()
                .px(theme::s(16.0))
                .py(theme::s(10.0))
                .bg(theme::bg_rail())
                .border_t_1()
                .border_color(theme::border_subtle())
                .flex()
                .items_center()
                .justify_end()
                .gap(theme::s(8.0))
                .child(
                    div()
                        .id("confirm-cancel-btn")
                        .px(theme::s(12.0))
                        .py(theme::s(5.0))
                        .rounded(theme::s(6.0))
                        .bg(theme::bg_input())
                        .border_1()
                        .border_color(theme::border_strong())
                        .track_focus(cancel_focus)
                        .focus(|s| s.shadow(ui::focus_ring_shadow()))
                        .hover(|s| s.bg(theme::bg_input_hover()).text_color(theme::ink_bright()))
                        .active(|s| s.opacity(0.75))
                        .tooltip(tooltip::tip("Cancel", Some("Esc")))
                        .text_size(theme::st(12.0))
                        .font_weight(if danger {
                            gpui::FontWeight::SEMIBOLD
                        } else {
                            gpui::FontWeight::NORMAL
                        })
                        .text_color(if danger {
                            theme::ink_bright()
                        } else {
                            theme::ink_primary()
                        })
                        .cursor_pointer()
                        .on_click(move |_, w, cx| {
                            cx.stop_propagation();
                            ws_cancel.update(cx, |ws, cx| ws.dismiss_confirm_modal(Some(w), cx));
                        })
                        .child("Cancel"),
                )
                .when_some(modal.secondary_label, |row, sec_lbl| {
                    row.child(
                        div()
                            .id("confirm-secondary-btn")
                            .px(theme::s(12.0))
                            .py(theme::s(5.0))
                            .rounded(theme::s(6.0))
                            .bg(theme::danger_tint())
                            .border_1()
                            .border_color(theme::danger())
                            .track_focus(secondary_focus)
                            .focus(|s| s.shadow(ui::focus_ring_shadow()))
                            .hover(|s| s.bg(theme::bg_elevated()))
                            .active(|s| s.opacity(0.75))
                            .text_size(theme::st(12.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(theme::danger())
                            .cursor_pointer()
                            .on_click(move |_, w, cx| {
                                cx.stop_propagation();
                                ws_secondary
                                    .update(cx, |ws, cx| ws.confirm_modal_secondary(Some(w), cx));
                            })
                            .child(sec_lbl),
                    )
                })
                .child(
                    div()
                        .id("confirm-primary-btn")
                        .px(theme::s(14.0))
                        .py(theme::s(5.0))
                        .rounded(theme::s(6.0))
                        .bg(if danger {
                            theme::danger_btn_bg()
                        } else {
                            theme::btn_primary_bg()
                        })
                        .track_focus(primary_focus)
                        .focus(|s| s.shadow(ui::focus_ring_shadow()))
                        .hover(|s| {
                            if danger {
                                s.bg(theme::danger_btn_hover())
                            } else {
                                s.bg(theme::btn_primary_hover())
                            }
                        })
                        .active(|s| s.opacity(0.75))
                        .tooltip(tooltip::tip(
                            modal.confirm_label,
                            (!danger).then_some("Enter"),
                        ))
                        .text_size(theme::st(12.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(if danger {
                            theme::danger_btn_fg()
                        } else {
                            theme::btn_primary_fg()
                        })
                        .cursor_pointer()
                        .on_click(move |_, w, cx| {
                            cx.stop_propagation();
                            ws_primary.update(cx, |ws, cx| ws.confirm_modal_primary(Some(w), cx));
                        })
                        .child(modal.confirm_label),
                ),
        );

    let card_el = if no_motion {
        card.into_any_element()
    } else {
        card.with_animation(
            "confirm-modal-enter",
            Animation::new(Duration::from_millis(120)).with_easing(theme::ease_out_cubic),
            |el, d| el.opacity(0.25 + 0.75 * d),
        )
        .into_any_element()
    };

    // Blocking backdrop: absorbs outside clicks without dismissing destructive confirmation.
    div()
        .id("confirm-modal-backdrop")
        .absolute()
        .inset_0()
        .bg(theme::bg_overlay())
        .flex()
        .justify_center()
        .items_center()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(card_el)
        .into_any_element()
}

fn shortcut_group(title: &'static str, rows: &[(&'static str, &'static str)]) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(theme::s(6.0))
        .child(
            div()
                .text_size(theme::st(11.0))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(theme::ink_muted())
                .child(title),
        )
        .children(rows.iter().map(|&(label, keys)| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(theme::s(10.0))
                .child(
                    div()
                        .text_size(theme::st(12.0))
                        .text_color(theme::ink_primary())
                        .child(label),
                )
                .child(palette::render_keybinding_caps(keys, false))
        }))
}

fn titlebar_icon_btn(
    id: impl Into<gpui::ElementId>,
    tip_label: &'static str,
    shortcut: Option<&'static str>,
    icon_path: &'static str,
    active: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .w(theme::s(25.0))
        .h(theme::s(25.0))
        .flex_shrink_0()
        .rounded(theme::s(6.0))
        .when(active, |el| el.bg(theme::bg_elevated()))
        .hover(|s| s.bg(theme::bg_elevated()))
        .active(|s| s.opacity(0.75))
        .tooltip(tooltip::tip(tip_label, shortcut))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .on_click(move |ev, w, cx| {
            cx.stop_propagation();
            on_click(ev, w, cx);
        })
        .child(icons::icon(
            icon_path,
            15.0,
            if active {
                theme::ink_bright()
            } else {
                theme::ink_primary()
            },
        ))
}

fn breadcrumb_action(
    id: impl Into<gpui::ElementId>,
    label: &'static str,
    tip_label: &'static str,
    shortcut: Option<&'static str>,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .h(theme::s(22.0))
        .px(theme::s(7.0))
        .rounded(theme::s(5.0))
        .flex_shrink_0()
        .whitespace_nowrap()
        .flex()
        .items_center()
        .font_family(theme::mono_font_family())
        .text_size(theme::st(10.0))
        .text_color(theme::ink_muted())
        .hover(|s| s.bg(theme::bg_elevated()).text_color(theme::ink_primary()))
        .active(|s| s.opacity(0.75))
        .tooltip(tooltip::tip(tip_label, shortcut))
        .cursor_pointer()
        .on_click(move |ev, w, cx| {
            cx.stop_propagation();
            on_click(ev, w, cx);
        })
        .child(label)
}

fn secondary_btn(
    label: &'static str,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(SharedString::from(format!("sec-btn-{label}")))
        .px(theme::s(12.0))
        .py(theme::s(5.0))
        .rounded(theme::s(6.0))
        .bg(theme::bg_input())
        .border_1()
        .border_color(theme::border_strong())
        .tab_index(0)
        .focus(|s| s.shadow(ui::focus_ring_shadow()))
        .hover(|s| s.bg(theme::bg_input_hover()).text_color(theme::ink_bright()))
        .active(|s| s.opacity(0.75))
        .text_size(theme::st(12.0))
        .text_color(theme::ink_primary())
        .cursor_pointer()
        .on_click(move |ev, w, cx| {
            cx.stop_propagation();
            on_click(ev, w, cx);
        })
        .child(label)
}

fn resolve_ambient_seed_priority(
    view_mode: ViewMode,
    explicit_server_accent: Option<&str>,
    active_agent: Option<&str>,
    legacy_server_color: Option<&str>,
) -> Option<u32> {
    match view_mode {
        ViewMode::Access => return Some(0xFF9F0A),
        ViewMode::Arcade => return Some(0xBF5AF2),
        ViewMode::Settings => return None,
        ViewMode::Terminal => {}
    }
    // 1. Explicit Desktop Server Accent pin (set via Server RMB menu; None = Auto).
    if let Some(hex) = explicit_server_accent.and_then(theme::parse_accent_color) {
        return Some(hex);
    }
    // 2. Active AI coding agent brand hue (takes precedence over config.yaml's auto-assigned badge color).
    if let Some(hex) = active_agent.and_then(theme::agent_ambient_seed) {
        return Some(hex);
    }
    // 3. Fallback for Welcome Hub / plain Shell / Editor tabs: legacy server.color from config.yaml.
    legacy_server_color.and_then(theme::parse_accent_color)
}

fn collect_branch_ratios(node: &SplitNode, out: &mut Vec<(u64, f32)>) {
    if let SplitNode::Branch {
        id,
        ratio,
        first,
        second,
        ..
    } = node
    {
        out.push((*id, *ratio));
        collect_branch_ratios(first, out);
        collect_branch_ratios(second, out);
    }
}

fn status_stat_meter(
    label: &'static str,
    value: String,
    pct: f64,
    sparkline: Option<Vec<(f32, f32)>>,
) -> impl IntoElement {
    let clamped = pct.clamp(0.0, 100.0);
    let bar_w = 24.0_f32;
    let fill_w = (bar_w * (clamped as f32 / 100.0)).max(if clamped > 0.5 { 2.0 } else { 0.0 });
    let fill_color = if clamped >= 85.0 {
        theme::danger()
    } else if clamped >= 65.0 {
        theme::waiting()
    } else {
        theme::accent()
    };
    let mut area_tint = fill_color;
    area_tint.a = 0.22;
    let viz: AnyElement = match sparkline {
        Some(pts) if pts.len() >= 2 => {
            motion::render_sparkline(pts, theme::s(30.0), theme::s(13.0), fill_color, area_tint)
        }
        _ => div()
            .w(theme::s(bar_w))
            .h(theme::s(3.5))
            .rounded(theme::s(2.0))
            .bg(theme::bg_elevated())
            .overflow_hidden()
            .child(
                div()
                    .w(theme::s(fill_w))
                    .h_full()
                    .rounded(theme::s(2.0))
                    .bg(fill_color),
            )
            .into_any_element(),
    };
    div()
        .flex()
        .items_center()
        .gap(theme::s(4.0))
        .child(
            div()
                .font_family(theme::mono_font_family())
                .text_size(theme::st(10.5))
                .text_color(theme::ink_muted())
                .child(label),
        )
        .child(viz)
        .child(
            div()
                .whitespace_nowrap()
                .font_family(theme::mono_font_family())
                .text_size(theme::st(10.0))
                .text_color(theme::ink_secondary())
                .child(SharedString::from(value)),
        )
}

fn agent_binary_name(agent_id: &str) -> &str {
    match agent_id.to_ascii_lowercase().as_str() {
        "cursor" => "agent",
        other => match other {
            "" => "shell",
            _ => agent_id,
        },
    }
}

fn rank_and_filter_agents(
    raw: &[client::AgentInfo],
    probed_bins: Option<&HashSet<String>>,
    usage: &HashMap<String, u32>,
) -> Vec<(String, String)> {
    let mut kept: Vec<(usize, u32, bool, String, String)> = raw
        .iter()
        .enumerate()
        .filter_map(|(idx, a)| {
            let is_shell = a.id == "shell";
            let is_installed = if is_shell {
                true
            } else if let Some(flag) = a.installed {
                flag
            } else if let Some(bins) = probed_bins {
                let bin = agent_binary_name(&a.id);
                bins.contains(bin)
            } else {
                true
            };
            if !is_installed {
                return None;
            }
            let freq = usage.get(&a.id).copied().unwrap_or(0);
            Some((idx, freq, is_shell, a.id.clone(), a.name.clone()))
        })
        .collect();

    kept.sort_by(|a, b| {
        // Most frequently used first; tie-break non-shell before shell, then catalog order.
        b.1.cmp(&a.1)
            .then_with(|| a.2.cmp(&b.2))
            .then_with(|| a.0.cmp(&b.0))
    });

    kept.into_iter().map(|(_, _, _, id, name)| (id, name)).collect()
}

fn find_reusable_follow_slot<'a>(
    tabs: impl IntoIterator<Item = (&'a str, Option<&'a str>, bool)>,
    follow_key: Option<(&str, &str)>,
) -> Option<usize> {
    let (target_host, target_path) = follow_key?;
    tabs.into_iter().enumerate().find_map(|(idx, (host, path, dirty))| {
        if !dirty && host == target_host && path == Some(target_path) {
            Some(idx)
        } else {
            None
        }
    })
}

fn resolve_hint_path(workdir: &str, raw: &str, tree_root: &str) -> String {
    let raw = raw.trim();
    if raw.starts_with('/') || raw.starts_with("~/") {
        return raw.to_string();
    }
    let base = if !workdir.trim().is_empty() && workdir.trim() != "~" {
        workdir.trim()
    } else if !tree_root.trim().is_empty() {
        tree_root.trim()
    } else {
        "~"
    };
    let clean_raw = raw.strip_prefix("./").unwrap_or(raw);
    format!("{}/{}", base.trim_end_matches('/'), clean_raw)
}

fn collect_link_path_candidates(
    session_dir: &str,
    tree_root: &str,
    default_dir: &str,
    raw: &str,
) -> Vec<String> {
    let raw = raw.trim();
    if raw.starts_with('/') || raw.starts_with("~/") {
        return vec![raw.to_string()];
    }
    let mut out = Vec::new();
    for base in [session_dir, tree_root, default_dir] {
        let b = base.trim();
        if b.is_empty() {
            continue;
        }
        let cand = resolve_hint_path(b, raw, default_dir);
        if !out.iter().any(|x| x == &cand) {
            out.push(cand);
        }
    }
    if out.is_empty() {
        out.push(resolve_hint_path(session_dir, raw, default_dir));
    }
    out
}

fn local_existing_path(raw: &str) -> Option<PathBuf> {
    let clean = raw.trim();
    if clean.is_empty() {
        return None;
    }
    let candidate = if let Some(rest) = clean
        .strip_prefix("~/")
        .or_else(|| clean.strip_prefix("~\\"))
    {
        let home = std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .ok()?;
        PathBuf::from(home).join(rest)
    } else {
        PathBuf::from(clean)
    };
    candidate.exists().then_some(candidate)
}

/// Avoids closing a newly created tab when an in-flight `/api/events` snapshot arrives
/// from before `POST /api/sessions` completed, or when a crashed startup tab is kept open.
fn should_close_vanished_tab(
    was_online: bool,
    seen_in_server_list: bool,
    keep_open_on_exit: bool,
    age: Duration,
) -> bool {
    if !was_online || keep_open_on_exit {
        return false;
    }
    seen_in_server_list || age >= Duration::from_secs(12)
}

fn collect_quick_dirs(
    current_root: Option<&str>,
    recent: &[String],
    sessions: &[SessionInfo],
    pinned: &[String],
) -> Vec<String> {
    const MAX_CHIPS: usize = 10;
    let mut out: Vec<String> = Vec::new();
    let push_dir = |out: &mut Vec<String>, raw: &str| {
        if out.len() >= MAX_CHIPS - 1 {
            return;
        }
        if let Some(norm) = settings::normalize_recent_dir(raw) {
            if !out.contains(&norm) {
                out.push(norm);
            }
        }
    };
    if let Some(root) = current_root {
        push_dir(&mut out, root);
    }
    for d in recent {
        push_dir(&mut out, d);
    }
    let mut sorted_sessions: Vec<&SessionInfo> = sessions.iter().collect();
    sorted_sessions.sort_by_key(|s| std::cmp::Reverse(s.updated.max(s.started)));
    for s in sorted_sessions {
        push_dir(&mut out, &s.dir);
    }
    for d in pinned {
        push_dir(&mut out, d);
    }
    if !out.iter().any(|d| d == "~") {
        out.push("~".into());
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FileOpenTarget {
    Default,
    SeparateWindow,
    InlineSplit,
}

fn resolve_file_open_in_window(
    target: FileOpenTarget,
    open_files_in_window: bool,
    code_window_open: bool,
    code_window_opening: bool,
) -> bool {
    match target {
        FileOpenTarget::SeparateWindow => true,
        FileOpenTarget::InlineSplit => false,
        FileOpenTarget::Default => open_files_in_window || code_window_open || code_window_opening,
    }
}

fn should_open_on_pc_by_ext(path: &str) -> bool {
    let Some((_, ext)) = path.rsplit_once('.') else {
        return false;
    };
    // Images (png/jpg/webp/gif/bmp/tiff/svg) and text/code/html/csv open directly inside SRV File View.
    // Only non-viewable binary/office/archive/media containers download to open on the user's PC.
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "zip" | "tar" | "gz" | "7z"
            | "rar" | "exe" | "dmg" | "deb" | "mp4" | "mov" | "mkv" | "mp3" | "wav" | "flac"
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WorkbenchHotkey {
    CloseTab,
    TogglePalette,
    ToggleComposer,
    ToggleSidebar,
    ToggleSplit,
    ToggleCodeWindow,
    ToggleBrowserWindow,
    NewSession,
    ToggleSettings,
    ZoomIn { ui_only: bool },
    ZoomOut { ui_only: bool },
    ZoomReset { ui_only: bool },
    RenameSession,
    ToggleShortcuts,
}

fn match_workbench_hotkey(
    key: &str,
    key_char: Option<&str>,
    ctrl: bool,
    alt: bool,
    shift: bool,
    platform: bool,
) -> Option<WorkbenchHotkey> {
    let cmd = ctrl || platform;
    let norm = normalize_hotkey(key, key_char);

    if !ctrl && !alt && !shift && !platform && key == "f1" {
        return Some(WorkbenchHotkey::TogglePalette);
    }
    if cmd && shift && !alt {
        match norm {
            Some('p') => return Some(WorkbenchHotkey::TogglePalette),
            Some('m') => return Some(WorkbenchHotkey::ToggleComposer),
            Some('b') => return Some(WorkbenchHotkey::ToggleSidebar),
            Some('d') => return Some(WorkbenchHotkey::ToggleSplit),
            Some('w') => return Some(WorkbenchHotkey::CloseTab),
            Some('n') => return Some(WorkbenchHotkey::NewSession),
            Some('o') => return Some(WorkbenchHotkey::ToggleCodeWindow),
            Some('u') => return Some(WorkbenchHotkey::ToggleBrowserWindow),
            _ => {}
        }
        if key == "?" || key == "/" {
            return Some(WorkbenchHotkey::ToggleShortcuts);
        }
    }
    if cmd && !alt && key == "\\" {
        return Some(WorkbenchHotkey::ToggleSplit);
    }
    if alt && shift && !ctrl && !platform && norm == Some('n') {
        return Some(WorkbenchHotkey::ToggleSplit);
    }
    if cmd && !alt && !shift && key == "," {
        return Some(WorkbenchHotkey::ToggleSettings);
    }
    if cmd && !alt && (key == "=" || key == "+") {
        return Some(WorkbenchHotkey::ZoomIn { ui_only: shift });
    }
    if cmd && !alt && (key == "-" || key == "_") {
        return Some(WorkbenchHotkey::ZoomOut { ui_only: shift });
    }
    if cmd && !alt && (key == "0" || key == ")") {
        return Some(WorkbenchHotkey::ZoomReset { ui_only: shift });
    }
    if alt && !ctrl && !platform && !shift && norm == Some('r') {
        return Some(WorkbenchHotkey::RenameSession);
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn should_block_background_hotkeys(
    confirm_open: bool,
    shortcuts_open: bool,
    palette_open: bool,
    new_session_open: bool,
    rename_open: bool,
    file_prompt_open: bool,
    onboard_open: bool,
    invite_open: bool,
    access_modal_open: bool,
    context_menu_open: bool,
    transfers_open: bool,
) -> bool {
    confirm_open
        || shortcuts_open
        || palette_open
        || new_session_open
        || rename_open
        || file_prompt_open
        || onboard_open
        || invite_open
        || access_modal_open
        || context_menu_open
        || transfers_open
}

fn validate_worker_id(id: &str) -> Result<(), &'static str> {
    let bytes = id.as_bytes();
    if bytes.is_empty() {
        return Err("Worker ID is required");
    }
    if !(2..=21).contains(&bytes.len()) {
        return Err("Worker ID must be 2-21 chars starting with a-z (allowed: a-z, 0-9, _, -)");
    }
    if !bytes[0].is_ascii_lowercase() {
        return Err("Worker ID must start with a lowercase letter (a-z)");
    }
    if !bytes[1..]
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_' || *b == b'-')
    {
        return Err("Worker ID may only contain lowercase letters, digits, '_' or '-'");
    }
    Ok(())
}

fn parse_positive_quota(raw: &str, field: &str) -> Result<i32, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("{field} is required"));
    }
    let val = trimmed
        .parse::<i32>()
        .map_err(|_| format!("{field} must be a valid whole number"))?;
    if val <= 0 {
        return Err(format!("{field} must be greater than 0"));
    }
    Ok(val)
}

fn is_ai_coding_agent(agent: &str) -> bool {
    matches!(
        agent.trim().to_ascii_lowercase().as_str(),
        "claude" | "codex" | "opencode" | "gemini" | "agy"
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ServerConnState {
    Connected,
    Offline,
    Connecting,
    SshReady,
    None,
}

fn status_bar_server_badge(
    active_server: &str,
    server: Option<&Server>,
    online_state: Option<bool>,
) -> (String, &'static str, ServerConnState) {
    if active_server.is_empty() {
        return ("Connect".to_string(), "", ServerConnState::None);
    }
    if server.is_some_and(|s| s.is_node()) {
        let (label, state) = match online_state {
            Some(true) => ("Connected", ServerConnState::Connected),
            Some(false) => ("Offline", ServerConnState::Offline),
            None => ("Connecting", ServerConnState::Connecting),
        };
        (format!("Node: {active_server}"), label, state)
    } else {
        (
            format!("SSH: {active_server}"),
            "SSH Ready",
            ServerConnState::SshReady,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destructive_confirm_modal_blocks_enter_confirmation() {
        let destructive = ConfirmModal {
            title: "Delete File".into(),
            detail: "Permanently delete README.md?".into(),
            confirm_label: "Delete",
            secondary_label: None,
            danger: true,
            action: ConfirmAction::ResetSettings,
        };
        let non_destructive = ConfirmModal {
            title: "Save Changes".into(),
            detail: "Save before closing?".into(),
            confirm_label: "Save",
            secondary_label: Some("Don't Save"),
            danger: false,
            action: ConfirmAction::ResetSettings,
        };
        assert!(!confirm_modal_should_accept_enter(Some(&destructive)));
        assert!(confirm_modal_should_accept_enter(Some(&non_destructive)));
        assert!(!confirm_modal_should_accept_enter(None));
    }

    #[test]
    fn drag_move_and_reorder_tabs_across_blocks() {
        let mut groups = [
            (vec!["main.go", "schema.sql"], Some(1)),
            (vec!["app"], Some(0)),
        ];

        // Reorder within group 0: move index 1 -> 0
        assert!(move_tab_generic(&mut groups, 0, 1, 0, Some(0)));
        assert_eq!(groups[0].0, vec!["schema.sql", "main.go"]);
        assert_eq!(groups[0].1, Some(0));

        // Move tab across blocks: group 0[0] -> group 1 append
        assert!(move_tab_generic(&mut groups, 0, 0, 1, None));
        assert_eq!(groups[0].0, vec!["main.go"]);
        assert_eq!(groups[0].1, Some(0));
        assert_eq!(groups[1].0, vec!["app", "schema.sql"]);
        assert_eq!(groups[1].1, Some(1));

        // Move last remaining tab from group 0 -> group 1 at index 0
        assert!(move_tab_generic(&mut groups, 0, 0, 1, Some(0)));
        assert!(groups[0].0.is_empty());
        assert_eq!(groups[0].1, None);
        assert_eq!(groups[1].0, vec!["main.go", "app", "schema.sql"]);
        assert_eq!(groups[1].1, Some(0));
    }

    #[test]
    fn reorder_explorer_sections_roundtrip() {
        let mut order: Vec<String> = vec!["servers".into(), "sessions".into(), "files".into()];
        assert!(reorder_keys(&mut order, "files", "servers"));
        assert_eq!(order, vec!["files", "servers", "sessions"]);
        assert!(!reorder_keys(&mut order, "files", "files"));
    }

    #[test]
    fn adjust_active_index_on_tab_close() {
        let mut active = Some(2);
        adjust_active_on_close(&mut active, 0, 2);
        assert_eq!(active, Some(1));
        adjust_active_on_close(&mut active, 1, 1);
        assert_eq!(active, Some(0));
        adjust_active_on_close(&mut active, 0, 0);
        assert_eq!(active, None);
    }

    #[test]
    fn filters_installed_agents_and_sorts_by_usage_frequency() {
        let raw = vec![
            client::AgentInfo { id: "claude".into(), name: "Claude Code".into(), installed: Some(true) },
            client::AgentInfo { id: "cursor".into(), name: "Cursor".into(), installed: Some(false) },
            client::AgentInfo { id: "agy".into(), name: "Agy".into(), installed: Some(true) },
            client::AgentInfo { id: "codex".into(), name: "Codex".into(), installed: Some(true) },
            client::AgentInfo { id: "shell".into(), name: "Shell".into(), installed: Some(true) },
        ];
        let mut usage = HashMap::new();
        usage.insert("agy".to_string(), 7);
        usage.insert("codex".to_string(), 2);

        let ranked = rank_and_filter_agents(&raw, None, &usage);
        let ids: Vec<&str> = ranked.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, vec!["agy", "codex", "claude", "shell"]);

        // Legacy server (`installed == None`) uses fallback binary probe set and keeps Cursor when `"agent"` exists.
        let legacy = vec![
            client::AgentInfo { id: "claude".into(), name: "Claude Code".into(), installed: None },
            client::AgentInfo { id: "cursor".into(), name: "Cursor".into(), installed: None },
            client::AgentInfo { id: "aider".into(), name: "Aider".into(), installed: None },
            client::AgentInfo { id: "shell".into(), name: "Shell".into(), installed: None },
        ];
        let mut bins = HashSet::new();
        bins.insert("agent".to_string());
        let ranked_legacy = rank_and_filter_agents(&legacy, Some(&bins), &HashMap::new());
        let legacy_ids: Vec<&str> = ranked_legacy.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(legacy_ids, vec!["cursor", "shell"]);
    }

    #[test]
    fn resolves_relative_agent_file_hints() {
        assert_eq!(
            resolve_hint_path("/root/srv", "./src/main.rs", "/root/srv"),
            "/root/srv/src/main.rs"
        );
        assert_eq!(
            resolve_hint_path("~", "workspace.rs", "/root/srv"),
            "/root/srv/workspace.rs"
        );
        assert_eq!(
            resolve_hint_path("/root/srv", "/etc/hosts", "/root/srv"),
            "/etc/hosts"
        );
        assert!(!should_open_on_pc_by_ext("/tmp/clip.png"));
        assert!(!should_open_on_pc_by_ext("diagram.svg"));
        assert!(!should_open_on_pc_by_ext("page.html"));
        assert!(should_open_on_pc_by_ext("report.PDF"));
        assert!(!should_open_on_pc_by_ext("src/main.rs"));
        assert_eq!(
            collect_link_path_candidates(
                "~",
                "/root/parserx-work",
                "~",
                "docs/superpowers/plans/p.md"
            ),
            vec![
                "~/docs/superpowers/plans/p.md".to_string(),
                "/root/parserx-work/docs/superpowers/plans/p.md".to_string(),
            ]
        );
        assert_eq!(
            collect_link_path_candidates("~", "/root/parserx-work", "~", "/tmp/a.md"),
            vec!["/tmp/a.md".to_string()]
        );
    }

    #[test]
    fn cycles_and_jumps_visible_tabs_across_single_and_split_groups() {
        // Single-group mode: only the visible slot cycles and wraps cleanly.
        assert_eq!(step_tab_slot([2, 3], false, 1, 1, Some(0), 1), Some((1, 1)));
        assert_eq!(step_tab_slot([2, 3], false, 1, 1, Some(2), 1), Some((1, 0)));
        assert_eq!(step_tab_slot([2, 3], false, 1, 1, Some(0), -1), Some((1, 2)));
        assert_eq!(nth_tab_slot([2, 3], false, 1, 1), Some((1, 1)));
        assert_eq!(nth_tab_slot([2, 3], false, 1, 8), Some((1, 2))); // Ctrl+9 -> last tab
        assert_eq!(nth_tab_slot([2, 3], false, 1, 5), None);

        // Split mode: cycles continuously across left (0) and right (1) groups.
        assert_eq!(step_tab_slot([2, 2], true, 0, 0, Some(1), 1), Some((1, 0)));
        assert_eq!(step_tab_slot([2, 2], true, 0, 1, Some(1), 1), Some((0, 0)));
        assert_eq!(step_tab_slot([2, 2], true, 0, 0, Some(0), -1), Some((1, 1)));
        assert_eq!(nth_tab_slot([2, 2], true, 0, 2), Some((1, 0)));
        assert_eq!(nth_tab_slot([0, 0], true, 0, 0), None);
    }

    #[test]
    fn quick_dirs_prioritizes_current_recent_and_live_sessions_before_pinned() {
        let sessions = vec![
            SessionInfo {
                dir: "/root/old-proj".into(),
                updated: 100,
                ..Default::default()
            },
            SessionInfo {
                dir: "/root/srv/".into(),
                updated: 500,
                ..Default::default()
            },
        ];
        let recent = vec!["/root/parserx-work".to_string(), "/var/www".to_string()];
        let pinned = vec![
            "/money/qyzdar".to_string(),
            "/root/parserx-work/".to_string(),
            "/".to_string(),
        ];
        let chips = collect_quick_dirs(Some("/root/srv"), &recent, &sessions, &pinned);
        assert_eq!(
            chips,
            vec![
                "/root/srv",
                "/root/parserx-work",
                "/var/www",
                "/root/old-proj",
                "/money/qyzdar",
                "/",
                "~",
            ]
        );
    }

    #[test]
    fn vanished_tab_guard_protects_fresh_and_early_exit_tabs() {
        // Freshly created tab before server `/api/events` includes it must stay open.
        assert!(!should_close_vanished_tab(true, false, false, Duration::from_millis(400)));
        // Once seen in server list, vanishing means it genuinely closed remotely.
        assert!(should_close_vanished_tab(true, true, false, Duration::from_millis(400)));
        // After 12s grace without ever appearing, clean up.
        assert!(should_close_vanished_tab(true, false, false, Duration::from_secs(12)));
        // Early-exit startup error tab kept open for inspection must not auto-close.
        assert!(!should_close_vanished_tab(true, true, true, Duration::from_secs(30)));
        // Reconnecting from offline never drops tabs.
        assert!(!should_close_vanished_tab(false, true, false, Duration::from_secs(30)));
    }

    #[test]
    fn reusable_follow_slot_replaces_only_clean_follow_tab() {
        let tabs = [
            ("srv1", Some("/root/PLAN.md"), false),
            ("srv1", Some("/root/a.py"), false),
        ];
        assert_eq!(
            find_reusable_follow_slot(tabs, Some(("srv1", "/root/a.py"))),
            Some(1)
        );
        // Dirty tab edited by user must not be replaced.
        let dirty_tabs = [
            ("srv1", Some("/root/PLAN.md"), false),
            ("srv1", Some("/root/a.py"), true),
        ];
        assert_eq!(
            find_reusable_follow_slot(dirty_tabs, Some(("srv1", "/root/a.py"))),
            None
        );
        // Unrelated user tabs or missing follow slot return None.
        assert_eq!(find_reusable_follow_slot(tabs, None), None);
        assert_eq!(
            find_reusable_follow_slot(tabs, Some(("srv1", "/root/closed.py"))),
            None
        );
    }

    #[test]
    fn code_window_title_formats_active_filename_and_fallback() {
        assert_eq!(
            format_code_window_title(Some("lead_copilot.py")),
            "SRV — lead_copilot.py"
        );
        assert_eq!(format_code_window_title(Some("  ")), "SRV — File View");
        assert_eq!(format_code_window_title(None), "SRV — File View");
    }

    #[test]
    fn file_open_target_resolves_separate_window_and_inline_overrides() {
        // Default follows user preference and active detached CodeWindow.
        assert!(resolve_file_open_in_window(FileOpenTarget::Default, true, false, false));
        assert!(!resolve_file_open_in_window(FileOpenTarget::Default, false, false, false));
        assert!(resolve_file_open_in_window(FileOpenTarget::Default, false, true, false));
        assert!(resolve_file_open_in_window(FileOpenTarget::Default, false, false, true));
        // Explicit targets override preference and current window state.
        assert!(resolve_file_open_in_window(FileOpenTarget::SeparateWindow, false, false, false));
        assert!(!resolve_file_open_in_window(FileOpenTarget::InlineSplit, true, true, false));
    }

    #[test]
    fn validates_access_worker_id_regex_and_positive_quotas() {
        assert!(validate_worker_id("ab").is_ok());
        assert!(validate_worker_id("alex_dev-01").is_ok());
        assert!(validate_worker_id("a12345678901234567890").is_ok()); // 21 chars max
        assert!(validate_worker_id("").is_err());
        assert!(validate_worker_id("a").is_err()); // too short (< 2)
        assert!(validate_worker_id("a123456789012345678901").is_err()); // 22 chars (> 21)
        assert!(validate_worker_id("1worker").is_err()); // starts with digit
        assert!(validate_worker_id("Alex").is_err()); // uppercase
        assert!(validate_worker_id("alex.dev").is_err()); // dot not allowed
        assert!(validate_worker_id("alex dev").is_err()); // space not allowed

        assert_eq!(parse_positive_quota("4", "Max sessions").unwrap(), 4);
        assert_eq!(parse_positive_quota(" 4096 ", "Memory (MB)").unwrap(), 4096);
        assert!(parse_positive_quota("", "Max sessions").is_err());
        assert!(parse_positive_quota("abc", "Max sessions").is_err());
        assert!(parse_positive_quota("0", "Max sessions").is_err());
        assert!(parse_positive_quota("-5", "Memory (MB)").is_err());
        assert!(parse_positive_quota("12.5", "CPU (%)").is_err());
    }

    #[test]
    fn workbench_hotkeys_preserve_terminal_keys_and_map_safe_chords() {
        // Safe workbench chords
        assert_eq!(
            match_workbench_hotkey("p", None, true, false, true, false),
            Some(WorkbenchHotkey::TogglePalette)
        );
        assert_eq!(
            match_workbench_hotkey("f1", None, false, false, false, false),
            Some(WorkbenchHotkey::TogglePalette)
        );
        assert_eq!(
            match_workbench_hotkey("m", None, true, false, true, false),
            Some(WorkbenchHotkey::ToggleComposer)
        );
        assert_eq!(
            match_workbench_hotkey("b", None, true, false, true, false),
            Some(WorkbenchHotkey::ToggleSidebar)
        );
        assert_eq!(
            match_workbench_hotkey("\\", None, true, false, false, false),
            Some(WorkbenchHotkey::ToggleSplit)
        );
        assert_eq!(
            match_workbench_hotkey("d", None, true, false, true, false),
            Some(WorkbenchHotkey::ToggleSplit)
        );
        assert_eq!(
            match_workbench_hotkey("n", None, false, true, true, false),
            Some(WorkbenchHotkey::ToggleSplit)
        );
        assert_eq!(
            match_workbench_hotkey("w", None, true, false, true, false),
            Some(WorkbenchHotkey::CloseTab)
        );
        assert_eq!(
            match_workbench_hotkey("n", None, true, false, true, false),
            Some(WorkbenchHotkey::NewSession)
        );
        assert_eq!(
            match_workbench_hotkey("o", None, true, false, true, false),
            Some(WorkbenchHotkey::ToggleCodeWindow)
        );
        assert_eq!(
            match_workbench_hotkey("u", None, true, false, true, false),
            Some(WorkbenchHotkey::ToggleBrowserWindow)
        );
        assert_eq!(
            match_workbench_hotkey("?", None, true, false, true, false),
            Some(WorkbenchHotkey::ToggleShortcuts)
        );
        // Shifted UI zoom keys produce "_" and ")" on X11/macOS/Windows.
        assert_eq!(
            match_workbench_hotkey("_", Some("_"), true, false, true, false),
            Some(WorkbenchHotkey::ZoomOut { ui_only: true })
        );
        assert_eq!(
            match_workbench_hotkey("+", Some("+"), true, false, true, false),
            Some(WorkbenchHotkey::ZoomIn { ui_only: true })
        );
        assert_eq!(
            match_workbench_hotkey(")", Some(")"), true, false, true, false),
            Some(WorkbenchHotkey::ZoomReset { ui_only: true })
        );

        // Raw terminal control keys MUST NOT be hijacked in Main Window
        for key in ["k", "b", "d", "w", "n", "p", "m", "o", "c", "l", "r"] {
            assert_eq!(
                match_workbench_hotkey(key, None, true, false, false, false),
                None,
                "Ctrl+{key} must pass through to terminal"
            );
        }
    }

    #[test]
    fn modal_overlay_guard_blocks_all_overlays_including_popovers() {
        assert!(!should_block_background_hotkeys(
            false, false, false, false, false, false, false, false, false, false, false
        ));
        for i in 0..11 {
            let mut flags = [false; 11];
            flags[i] = true;
            assert!(should_block_background_hotkeys(
                flags[0], flags[1], flags[2], flags[3], flags[4], flags[5], flags[6], flags[7],
                flags[8], flags[9], flags[10]
            ));
        }
    }

    #[test]
    fn scopes_slash_commands_to_ai_coding_agents_and_formats_status_badges() {
        for agent in ["claude", "Claude", "codex", "opencode", "gemini", "agy"] {
            assert!(is_ai_coding_agent(agent));
        }
        for shell in ["shell", "bash", "zsh", "fish", ""] {
            assert!(!is_ai_coding_agent(shell));
        }

        let node = Server {
            host: "prod1".into(),
            url: "https://prod1.example.com".into(),
            token: "tok".into(),
            ..Default::default()
        };
        let ssh = Server {
            host: "bastion".into(),
            ..Default::default()
        };
        assert_eq!(
            status_bar_server_badge("", None, None),
            ("Connect".into(), "", ServerConnState::None)
        );
        assert_eq!(
            status_bar_server_badge("prod1", Some(&node), Some(true)),
            ("Node: prod1".into(), "Connected", ServerConnState::Connected)
        );
        assert_eq!(
            status_bar_server_badge("prod1", Some(&node), Some(false)),
            ("Node: prod1".into(), "Offline", ServerConnState::Offline)
        );
        assert_eq!(
            status_bar_server_badge("prod1", Some(&node), None),
            ("Node: prod1".into(), "Connecting", ServerConnState::Connecting)
        );
        assert_eq!(
            status_bar_server_badge("bastion", Some(&ssh), None),
            ("SSH: bastion".into(), "SSH Ready", ServerConnState::SshReady)
        );
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct MockTab(u64, &'static str, Option<u64>);
    impl SplitSlot for MockTab {
        fn tab_id(&self) -> u64 {
            self.0
        }
        fn split_id(&self) -> Option<u64> {
            self.2
        }
        fn set_split_id(&mut self, id: Option<u64>) {
            self.2 = id;
        }
    }

    #[test]
    fn chrome_split_view_pair_reverse_separate_and_orphan_cleanup() {
        let mut tabs = vec![
            MockTab(1, "a", None),
            MockTab(2, "b", None),
            MockTab(3, "c", None),
        ];
        let mut active = Some(0);
        let mut splits = HashMap::new();
        let mut next_id = 1u64;
        let mut next_bid = 1u64;

        // Pair "a" (0) with "c" (2) on Right -> [a(1), c(1), b(None)], focus on c (1).
        let sid = add_to_split_in(
            &mut tabs,
            &mut active,
            &mut splits,
            0,
            2,
            SplitSide::Second,
            SplitOrientation::Horizontal,
            0.5,
            &mut next_id,
            &mut next_bid,
        )
        .expect("paired");
        assert_eq!(
            tabs,
            vec![
                MockTab(1, "a", Some(sid)),
                MockTab(3, "c", Some(sid)),
                MockTab(2, "b", None),
            ]
        );
        assert_eq!(active, Some(1));
        assert_eq!(split_indices_in(&tabs, &splits, sid), vec![0, 1]);

        // Reverse views swaps positions and keeps focus on "c" (now index 0).
        assert!(reverse_split_in(&mut tabs, &mut active, &mut splits, sid, None));
        assert_eq!(
            tabs,
            vec![
                MockTab(3, "c", Some(sid)),
                MockTab(1, "a", Some(sid)),
                MockTab(2, "b", None),
            ]
        );
        assert_eq!(active, Some(0));

        // Closing "c" auto-unsplits "a".
        tabs.remove(0);
        adjust_active_on_close(&mut active, 0, tabs.len());
        cleanup_orphan_splits_in(&mut tabs, &mut active, &mut splits);
        assert_eq!(tabs, vec![MockTab(1, "a", None), MockTab(2, "b", None)]);
        assert!(splits.is_empty());

        // Pair "b" on Left of "a" stacked -> [b(2), a(2)], then separate keeps both tabs open.
        let sid2 = add_to_split_in(
            &mut tabs,
            &mut active,
            &mut splits,
            0,
            1,
            SplitSide::First,
            SplitOrientation::Vertical,
            0.6,
            &mut next_id,
            &mut next_bid,
        )
        .expect("paired stacked");
        assert_eq!(
            tabs,
            vec![MockTab(2, "b", Some(sid2)), MockTab(1, "a", Some(sid2))]
        );
        assert_eq!(splits[&sid2].root.root_orientation(), SplitOrientation::Vertical);
        assert!(separate_split_in(&mut tabs, &mut splits, sid2));
        assert_eq!(tabs, vec![MockTab(2, "b", None), MockTab(1, "a", None)]);
        assert!(splits.is_empty());
    }

    #[test]
    fn split_tree_four_panes_drag_swap_move_detach_and_quad_grid() {
        let mut tabs = vec![
            MockTab(10, "a", None),
            MockTab(20, "b", None),
            MockTab(30, "c", None),
            MockTab(40, "d", None),
            MockTab(50, "e", None),
        ];
        let mut active = Some(0);
        let mut splits = HashMap::new();
        let mut next_sid = 1u64;
        let mut next_bid = 1u64;

        // 1 -> 2 panes: [a | b]
        let sid = add_to_split_in(
            &mut tabs,
            &mut active,
            &mut splits,
            0,
            1,
            SplitSide::Second,
            SplitOrientation::Horizontal,
            0.5,
            &mut next_sid,
            &mut next_bid,
        )
        .expect("2-pane");
        assert_eq!(splits[&sid].leaf_count(), 2);

        // 2 -> 3 panes: split "b" (idx 1) Down with "c" (idx 2) -> [a | [b / c]]
        let sid3 = add_to_split_in(
            &mut tabs,
            &mut active,
            &mut splits,
            1,
            2,
            SplitSide::Second,
            SplitOrientation::Vertical,
            0.5,
            &mut next_sid,
            &mut next_bid,
        )
        .expect("3-pane");
        assert_eq!(sid3, sid);
        assert_eq!(splits[&sid].leaf_count(), 3);
        assert_eq!(splits[&sid].leaf_ids(), vec![10, 20, 30]);

        // 3 -> 4 panes: split "a" (idx 0) Down with "d" (idx 3) -> [[a / d] | [b / c]]
        let sid4 = add_to_split_in(
            &mut tabs,
            &mut active,
            &mut splits,
            0,
            3,
            SplitSide::Second,
            SplitOrientation::Vertical,
            0.5,
            &mut next_sid,
            &mut next_bid,
        )
        .expect("4-pane");
        assert_eq!(sid4, sid);
        assert_eq!(splits[&sid].leaf_count(), 4);
        assert_eq!(splits[&sid].leaf_ids(), vec![10, 40, 20, 30]);
        assert_eq!(split_indices_in(&tabs, &splits, sid), vec![0, 1, 2, 3]);

        // Swap "a" (0) and "c" (3) via drag-to-center: preserves 4-pane tree!
        assert!(swap_in_split_in(&mut tabs, &mut active, &mut splits, 0, 3));
        assert_eq!(splits[&sid].leaf_ids(), vec![30, 40, 20, 10]);

        // Dragging 5th tab "e" (idx 4) onto pane 0 when already at max 4 replaces pane 0 cleanly!
        let sid_rep = add_to_split_in(
            &mut tabs,
            &mut active,
            &mut splits,
            0,
            4,
            SplitSide::Second,
            SplitOrientation::Horizontal,
            0.5,
            &mut next_sid,
            &mut next_bid,
        )
        .expect("replace when full");
        assert_eq!(sid_rep, sid);
        assert_eq!(splits[&sid].leaf_count(), 4);
        assert_eq!(splits[&sid].leaf_ids(), vec![50, 40, 20, 10]);
        // Replaced tab "c" (id 30) is still open as a normal unsplit tab!
        assert_eq!(tabs.iter().find(|t| t.0 == 30).unwrap().2, None);

        // Detach 1 pane ("e", id 50) -> remaining 3 panes stay split!
        let idx_e = tabs.iter().position(|t| t.0 == 50).unwrap();
        assert!(detach_tab_from_split_in(&mut tabs, &mut active, &mut splits, idx_e));
        assert_eq!(splits[&sid].leaf_count(), 3);
        assert_eq!(splits[&sid].leaf_ids(), vec![40, 20, 10]);

        // Move leaf inside the same 3-pane split (re-split "a" onto Top of "d").
        let idx_d = tabs.iter().position(|t| t.0 == 40).unwrap();
        let idx_a = tabs.iter().position(|t| t.0 == 10).unwrap();
        assert_eq!(
            add_to_split_in(
                &mut tabs,
                &mut active,
                &mut splits,
                idx_d,
                idx_a,
                SplitSide::First,
                SplitOrientation::Vertical,
                0.5,
                &mut next_sid,
                &mut next_bid,
            ),
            Some(sid)
        );
        assert_eq!(splits[&sid].leaf_count(), 3);
        assert_eq!(splits[&sid].leaf_ids(), vec![10, 40, 20]);

        // Arrange 2x2 quad grid from 4 tab IDs.
        let qsid = arrange_quad_in(
            &mut tabs,
            &mut active,
            &mut splits,
            &[10, 20, 30, 40],
            &mut next_sid,
            &mut next_bid,
        )
        .expect("quad");
        assert_eq!(splits[&qsid].leaf_count(), 4);
        assert_eq!(splits[&qsid].leaf_ids(), vec![10, 20, 30, 40]);
        assert_eq!(splits[&qsid].root.root_orientation(), SplitOrientation::Vertical);
    }

    #[test]
    fn file_split_side_and_switch_target_preserve_session_and_focus() {
        // `[Session | Session]` -> file goes on Second (Right/Bottom)
        assert_eq!(preferred_file_split_side(false, false), SplitSide::Second);
        // `[Session | File]` -> new file replaces Second (File half), keeping Session
        assert_eq!(preferred_file_split_side(false, true), SplitSide::Second);
        // `[File | Session]` -> new file replaces First (File half), keeping Session
        assert_eq!(preferred_file_split_side(true, false), SplitSide::First);
        // `[File | File]` -> new file goes on Second
        assert_eq!(preferred_file_split_side(true, true), SplitSide::Second);

        // Switching a split view anchors the focused pane and replaces the opposite side
        assert_eq!(switch_split_target(Some(0), 0, 1), (0, SplitSide::Second));
        assert_eq!(switch_split_target(Some(1), 0, 1), (1, SplitSide::First));
        assert_eq!(switch_split_target(None, 2, 3), (2, SplitSide::Second));
    }

    #[test]
    fn sessions_sidebar_drag_reorder_and_stable_sort() {
        let live = vec!["s1".to_string(), "s2".to_string(), "s3".to_string()];
        let mut order: Vec<String> = Vec::new();

        // Drag s3 above s1 -> [s3, s1, s2]
        assert!(reorder_session_ids(&mut order, &live, "s3", Some("s1")));
        assert_eq!(order, vec!["s3", "s1", "s2"]);

        // Drag s3 down onto s1 -> [s1, s3, s2]
        assert!(reorder_session_ids(&mut order, &live, "s3", Some("s1")));
        assert_eq!(order, vec!["s1", "s3", "s2"]);

        // Drag s1 to end -> [s3, s2, s1]
        assert!(reorder_session_ids(&mut order, &live, "s1", None));
        assert_eq!(order, vec!["s3", "s2", "s1"]);

        // Stable sort puts ordered sessions first and preserves newly arrived sessions after.
        let mut infos: Vec<SessionInfo> = ["s1", "s2", "s3", "s4_new"]
            .into_iter()
            .map(|id| SessionInfo {
                id: id.into(),
                ..Default::default()
            })
            .collect();
        sidebar::sort_sessions_by_order(&mut infos, &order);
        let ids: Vec<&str> = infos.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec!["s3", "s2", "s1", "s4_new"]);
    }

    #[test]
    fn confirm_modal_focus_cycle_traps_strictly_within_modal_buttons() {
        // 2-button destructive modal: [Cancel (0), Delete (1)]
        assert_eq!(next_modal_focus_index(None, 2, false), 0);
        assert_eq!(next_modal_focus_index(Some(0), 2, false), 1);
        assert_eq!(next_modal_focus_index(Some(1), 2, false), 0); // wraps strictly inside modal
        assert_eq!(next_modal_focus_index(None, 2, true), 1);
        assert_eq!(next_modal_focus_index(Some(0), 2, true), 1);
        assert_eq!(next_modal_focus_index(Some(1), 2, true), 0);

        // 3-button unsaved-changes modal: [Cancel (0), Don't Save (1), Save & Close (2)]
        assert_eq!(next_modal_focus_index(None, 3, false), 0);
        assert_eq!(next_modal_focus_index(Some(0), 3, false), 1);
        assert_eq!(next_modal_focus_index(Some(1), 3, false), 2);
        assert_eq!(next_modal_focus_index(Some(2), 3, false), 0);
        assert_eq!(next_modal_focus_index(Some(0), 3, true), 2);
    }

    #[test]
    fn active_non_confirm_modal_priority_matches_overlay_stack() {
        assert_eq!(
            active_non_confirm_modal_from_flags(false, false, false, false, false, false, false),
            None
        );
        assert_eq!(
            active_non_confirm_modal_from_flags(false, false, false, false, false, false, true),
            Some(ActiveBlockingModal::Onboard)
        );
        assert_eq!(
            active_non_confirm_modal_from_flags(false, false, false, false, false, true, true),
            Some(ActiveBlockingModal::Invite)
        );
        assert_eq!(
            active_non_confirm_modal_from_flags(false, false, false, false, true, true, true),
            Some(ActiveBlockingModal::Access)
        );
        assert_eq!(
            active_non_confirm_modal_from_flags(false, false, false, true, true, true, true),
            Some(ActiveBlockingModal::NewSession)
        );
        assert_eq!(
            active_non_confirm_modal_from_flags(false, false, true, true, true, true, true),
            Some(ActiveBlockingModal::Rename)
        );
        assert_eq!(
            active_non_confirm_modal_from_flags(false, true, true, true, true, true, true),
            Some(ActiveBlockingModal::FilePrompt)
        );
        assert_eq!(
            active_non_confirm_modal_from_flags(true, true, true, true, true, true, true),
            Some(ActiveBlockingModal::Shortcuts)
        );
    }

    #[test]
    fn non_confirm_modal_focus_trap_stays_strictly_inside_modal_subtree() {
        // Simulate GPUI TabStopMap order:
        // [B0(stop), B1(stop), B2(stop), Trap(non-stop), M0(stop), M1(stop), M2(stop)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Node {
            Bg(usize),
            Trap,
            Modal(usize),
        }

        fn run_step(
            order: &[Node],
            focused: &mut Option<Node>,
            reverse: bool,
        ) -> bool {
            let is_stop = |n: Node| !matches!(n, Node::Trap);
            step_trapped_focus(
                focused,
                reverse,
                128,
                |cur| *cur,
                |cur| matches!(*cur, Some(Node::Modal(_))),
                |cur| *cur = Some(Node::Trap),
                |cur, rev| {
                    let stops: Vec<(usize, Node)> = order
                        .iter()
                        .copied()
                        .enumerate()
                        .filter(|(_, n)| is_stop(*n))
                        .collect();
                    if stops.is_empty() {
                        return;
                    }
                    let next = match (*cur).and_then(|c| order.iter().position(|x| *x == c)) {
                        None => {
                            if rev {
                                stops.last().unwrap().1
                            } else {
                                stops.first().unwrap().1
                            }
                        }
                        Some(pos) => {
                            if rev {
                                stops
                                    .iter()
                                    .rev()
                                    .find(|(idx, _)| *idx < pos)
                                    .unwrap_or_else(|| stops.last().unwrap())
                                    .1
                            } else {
                                stops
                                    .iter()
                                    .find(|(idx, _)| *idx > pos)
                                    .unwrap_or_else(|| stops.first().unwrap())
                                    .1
                            }
                        }
                    };
                    *cur = Some(next);
                },
            )
        }

        let order = [
            Node::Bg(0),
            Node::Bg(1),
            Node::Bg(2),
            Node::Trap,
            Node::Modal(0),
            Node::Modal(1),
            Node::Modal(2),
        ];

        // Starting outside modal (background focused): Tab enters first modal control; Shift+Tab enters last.
        let mut focus = Some(Node::Bg(1));
        assert!(run_step(&order, &mut focus, false));
        assert_eq!(focus, Some(Node::Modal(0)));

        let mut focus_rev = Some(Node::Bg(1));
        assert!(run_step(&order, &mut focus_rev, true));
        assert_eq!(focus_rev, Some(Node::Modal(2)));

        // Forward cycling strictly wraps M0 -> M1 -> M2 -> M0 (never lands on Bg).
        assert!(run_step(&order, &mut focus, false));
        assert_eq!(focus, Some(Node::Modal(1)));
        assert!(run_step(&order, &mut focus, false));
        assert_eq!(focus, Some(Node::Modal(2)));
        assert!(run_step(&order, &mut focus, false));
        assert_eq!(focus, Some(Node::Modal(0)));

        // Reverse cycling strictly wraps M0 -> M2 -> M1 -> M0 (never lands on Bg).
        assert!(run_step(&order, &mut focus, true));
        assert_eq!(focus, Some(Node::Modal(2)));
        assert!(run_step(&order, &mut focus, true));
        assert_eq!(focus, Some(Node::Modal(1)));

        // Single-control modal (e.g. Shortcuts Close button): stays trapped on M0.
        let single_modal = [Node::Bg(0), Node::Bg(1), Node::Trap, Node::Modal(0)];
        let mut single_focus = Some(Node::Modal(0));
        assert!(run_step(&single_modal, &mut single_focus, false));
        assert_eq!(single_focus, Some(Node::Modal(0)));
        assert!(run_step(&single_modal, &mut single_focus, true));
        assert_eq!(single_focus, Some(Node::Modal(0)));

        // Zero-control modal (e.g. pre-first-paint frame): parks on Trap, never leaks to Bg.
        let empty_modal = [Node::Bg(0), Node::Bg(1), Node::Trap];
        let mut empty_focus = Some(Node::Bg(0));
        assert!(!run_step(&empty_modal, &mut empty_focus, false));
        assert_eq!(empty_focus, Some(Node::Trap));

        // Window with zero tab stops anywhere: terminates cleanly on Trap.
        let no_stops = [Node::Trap];
        let mut none_focus = None;
        assert!(!run_step(&no_stops, &mut none_focus, false));
        assert_eq!(none_focus, Some(Node::Trap));
    }

    #[test]
    fn tab_nav_target_respects_overlay_stack_and_traps_palette() {
        assert_eq!(tab_nav_target(false, false, None, ViewMode::Terminal), None);
        assert_eq!(
            tab_nav_target(false, false, None, ViewMode::Settings),
            Some(TabNavTarget::FullKeyboardView)
        );
        assert_eq!(
            tab_nav_target(false, false, None, ViewMode::Access),
            Some(TabNavTarget::FullKeyboardView)
        );
        // Command Palette must trap Tab even when Settings or Access view is underneath.
        assert_eq!(
            tab_nav_target(false, true, None, ViewMode::Settings),
            Some(TabNavTarget::Palette)
        );
        assert_eq!(
            tab_nav_target(false, true, Some(ActiveBlockingModal::Access), ViewMode::Access),
            Some(TabNavTarget::Palette)
        );
        // Shortcuts and Confirm modals sit above Command Palette in Workspace::render.
        assert_eq!(
            tab_nav_target(false, true, Some(ActiveBlockingModal::Shortcuts), ViewMode::Terminal),
            Some(TabNavTarget::BlockingModal)
        );
        assert_eq!(
            tab_nav_target(true, true, Some(ActiveBlockingModal::Shortcuts), ViewMode::Terminal),
            Some(TabNavTarget::ConfirmModal)
        );
    }

    #[test]
    fn new_session_enter_submit_requires_topmost_modal_and_unfocused_controls() {
        assert!(can_submit_new_session_on_enter(
            false,
            false,
            Some(ActiveBlockingModal::NewSession),
            false
        ));
        assert!(!can_submit_new_session_on_enter(
            false,
            false,
            Some(ActiveBlockingModal::NewSession),
            true
        ));
        // Higher modals (Shortcuts, Palette, Confirm) must block background NewSession Enter submit.
        assert!(!can_submit_new_session_on_enter(
            false,
            false,
            Some(ActiveBlockingModal::Shortcuts),
            false
        ));
        assert!(!can_submit_new_session_on_enter(
            false,
            true,
            Some(ActiveBlockingModal::NewSession),
            false
        ));
        assert!(!can_submit_new_session_on_enter(
            true,
            false,
            Some(ActiveBlockingModal::NewSession),
            false
        ));
    }

    #[test]
    fn active_agent_beats_legacy_config_server_color_unless_explicitly_pinned() {
        // Legacy config.yaml assigns e.g. `#b4befe` / `#89b4fa` to every server automatically;
        // opening Claude Code must still morph the chrome to Claude terracotta (`#D97757`).
        assert_eq!(
            resolve_ambient_seed_priority(
                ViewMode::Terminal,
                None,
                Some("claude"),
                Some("#b4befe"),
            ),
            Some(0xD97757)
        );
        // Switching to Codex morphs to emerald, even with legacy server.color set.
        assert_eq!(
            resolve_ambient_seed_priority(
                ViewMode::Terminal,
                None,
                Some("codex"),
                Some("#89b4fa"),
            ),
            Some(0x30D158)
        );
        // Explicit Server Accent pin from Desktop RMB menu overrides the active agent.
        assert_eq!(
            resolve_ambient_seed_priority(
                ViewMode::Terminal,
                Some("crimson"),
                Some("claude"),
                Some("#b4befe"),
            ),
            Some(0xE5484D)
        );
        // Plain shell / Welcome Hub falls back cleanly to legacy server.color.
        assert_eq!(
            resolve_ambient_seed_priority(
                ViewMode::Terminal,
                None,
                Some("shell"),
                Some("#b4befe"),
            ),
            Some(0xB4BEFE)
        );
    }
}
