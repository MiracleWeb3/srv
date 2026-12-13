use gpui::{div, prelude::*, px, Render, SharedString, Window};

use crate::icons;
use crate::theme;
use crate::views::sidebar::SidebarSection;

/// Drag payload for moving/reordering any Code or Agent tab across blocks.
#[derive(Clone, Debug)]
pub struct DragTab {
    pub from_group: usize,
    pub tab_idx: usize,
    pub title: String,
    pub icon: &'static str,
}

/// Drag payload for swapping Left <-> Right workbench blocks (Code <-> Agent).
#[derive(Clone, Debug)]
pub struct DragBlock {
    pub from_slot: usize,
    pub title: String,
    pub icon: &'static str,
}

/// Drag payload for docking the Explorer sidebar on the Left or Right edge.
#[derive(Clone, Debug)]
pub struct DragSidebar;

/// Drag payload for reordering sections inside the Explorer sidebar.
#[derive(Clone, Debug)]
pub struct DragExplorerSection {
    pub section: SidebarSection,
    pub title: String,
}

/// Drag payload for reordering sessions in the SESSIONS block or dropping into Split View.
#[derive(Clone, Debug)]
pub struct DragSession {
    pub server_host: String,
    pub session_id: String,
    pub title: String,
}

/// Drag payload for dragging a file from the Explorer FILES tree into Split View.
#[derive(Clone, Debug)]
pub struct DragFile {
    pub server_host: String,
    pub path: String,
    pub title: String,
    pub icon: &'static str,
}

/// Drag payload for 60fps mouse-driven resize splitters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragSplitter {
    Sidebar,
    CenterSplit,
    ChromeSplit {
        slot: usize,
        split_id: u64,
        branch_id: u64,
    },
    Composer,
}

/// Floating pill ghost that follows the cursor during tab/block/section drag.
pub struct DragGhost {
    pub icon: &'static str,
    pub label: String,
}

impl Render for DragGhost {
    fn render(&mut self, _window: &mut Window, _cx: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
            .px(theme::s(10.0))
            .py(theme::s(5.0))
            .rounded(theme::s(8.0))
            .bg(theme::bg_surface())
            .border_1()
            .border_color(theme::accent())
            .flex()
            .items_center()
            .gap(theme::s(6.0))
            .opacity(0.94)
            .child(icons::icon(self.icon, 13.5, theme::accent_link()))
            .child(
                div()
                    .whitespace_nowrap()
                    .text_size(theme::st(12.0))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(theme::ink_bright())
                    .child(SharedString::from(self.label.clone())),
            )
    }
}

/// Invisible drag view for crisp zero-clutter resize splitters.
pub struct EmptyDrag;

impl Render for EmptyDrag {
    fn render(&mut self, _window: &mut Window, _cx: &mut gpui::Context<Self>) -> impl IntoElement {
        div().w(px(1.0)).h(px(1.0))
    }
}
