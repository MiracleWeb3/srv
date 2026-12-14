use gpui::{
    div, prelude::*, px, rgba, Animation, AnimationExt, AnyElement, App, Context, Entity, EntityId,
    FontWeight, KeyDownEvent, MouseButton, MouseMoveEvent, SharedString, Window,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use crate::icons;
use crate::theme::{self, ThemeId};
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
    ToggleComposer,
    PasteClipboard,
    OpenOnboard,
    OpenSettings,
    CheckUpdates,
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
            PaletteAction::ToggleComposer => icons::LAYOUT_PANEL,
            PaletteAction::PasteClipboard => icons::CLIPPY,
            PaletteAction::OpenOnboard => icons::PLUG,
            PaletteAction::OpenSettings => icons::SETTINGS_GEAR,
            PaletteAction::CheckUpdates => icons::CLOUD_DOWNLOAD,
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
        }
    }

    #[allow(dead_code)]
    pub fn open(&mut self) {
        self.open = true;
        self.selected = 0;
        self.open_seq = self.open_seq.wrapping_add(1);
    }

    pub fn filtered_items(&self, all: Vec<PaletteItem>, cx: &gpui::App) -> Vec<PaletteItem> {
        let query = self.input.read(cx).value.trim().to_ascii_lowercase();
        if query.is_empty() {
            return all;
        }
        all.into_iter()
            .filter(|item| {
                let (disp_title, disp_sub) = display_copy(item);
                item.title.to_ascii_lowercase().contains(&query)
                    || item.subtitle.to_ascii_lowercase().contains(&query)
                    || item.badge.to_ascii_lowercase().contains(&query)
                    || disp_title.to_ascii_lowercase().contains(&query)
                    || disp_sub.to_ascii_lowercase().contains(&query)
            })
            .collect()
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
    if theme::current_theme() == ThemeId::AppleLight {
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

/// Normalizes overly verbose titles/subtitles so Spotlight rows stay crisp and never truncate mid-word.
fn display_copy(item: &PaletteItem) -> (String, String) {
    match &item.action {
        PaletteAction::SwitchServer(host) if host.starts_with('\0') => (
            "Keyboard Shortcuts".to_string(),
            "All workbench and terminal shortcuts".to_string(),
        ),
        PaletteAction::SwitchServer(_) => {
            let clean_title = item
                .title
                .strip_prefix("Server: ")
                .unwrap_or(&item.title)
                .to_string();
            (clean_title, item.subtitle.clone())
        }
        PaletteAction::OpenSession { .. } => (item.title.clone(), item.subtitle.clone()),
        PaletteAction::NewSession => (
            "New Session".to_string(),
            "Launch an AI agent or shell".to_string(),
        ),
        PaletteAction::NextTab => (
            "Next Open Tab".to_string(),
            "Switch to next open tab".to_string(),
        ),
        PaletteAction::PrevTab => (
            "Previous Open Tab".to_string(),
            "Switch to previous open tab".to_string(),
        ),
        PaletteAction::RenameActiveSession => (
            "Rename Active Session".to_string(),
            "Set a custom session label".to_string(),
        ),
        PaletteAction::ToggleSplit => (
            "Toggle Split View".to_string(),
            "Pair panes side-by-side or stacked".to_string(),
        ),
        PaletteAction::ToggleMissionControl => (
            "Agent Mission Control".to_string(),
            "Spatial overview of all live agent sessions".to_string(),
        ),
        PaletteAction::ToggleRadialRing => (
            "Radial Command Ring".to_string(),
            "6-sector Apple Liquid Glass command wheel".to_string(),
        ),
        PaletteAction::QuickLookSelectedFile => (
            "Quick Look Selected File".to_string(),
            "Preview file without opening a tab".to_string(),
        ),
        PaletteAction::ToggleCodeWindow => {
            let title = if item.title.starts_with("Dock") {
                "Dock File View"
            } else {
                "Pop Out File View"
            };
            (
                title.to_string(),
                "Open file in standalone window".to_string(),
            )
        }
        PaletteAction::ToggleBrowserWindow => {
            let title = if item.title.starts_with("Focus") {
                "Focus Remote Browser"
            } else {
                "Open Remote Browser"
            };
            (title.to_string(), "Live Chrome session".to_string())
        }
        PaletteAction::ToggleOpenFilesInWindow => {
            let sub = if item.title.contains(": ON") {
                "Currently standalone — switch to inline split"
            } else {
                "Currently inline — switch to standalone window"
            };
            (
                "Open Files in Separate Window".to_string(),
                sub.to_string(),
            )
        }
        PaletteAction::SwapBlocks => (
            "Swap Code & Agent Panes".to_string(),
            "Flip left and right panes".to_string(),
        ),
        PaletteAction::ToggleSidebar => (
            "Toggle Sidebar".to_string(),
            "Show or hide Explorer sidebar".to_string(),
        ),
        PaletteAction::ToggleSidebarSide => (
            "Move Sidebar Left / Right".to_string(),
            "Dock Explorer on opposite edge".to_string(),
        ),
        PaletteAction::ToggleAccess => (
            "Access Control".to_string(),
            "Workers, limits, sessions & QR".to_string(),
        ),
        PaletteAction::ToggleArcade => (
            "SRV Arcade 3D".to_string(),
            "3D ASCII games & courtyard".to_string(),
        ),
        PaletteAction::ToggleComposer => (
            "Toggle Prompt Composer".to_string(),
            "Multi-line prompt panel".to_string(),
        ),
        PaletteAction::PasteClipboard => (
            "Paste Clipboard".to_string(),
            "Upload screenshot or paste text".to_string(),
        ),
        PaletteAction::OpenOnboard => (
            "Add Server".to_string(),
            "Connect a new Linux node".to_string(),
        ),
        PaletteAction::OpenSettings => (
            "Settings…".to_string(),
            "Appearance, fonts, notifications & updates".to_string(),
        ),
        PaletteAction::CheckUpdates => (
            "Check for Updates".to_string(),
            "Check and install app updates".to_string(),
        ),
    }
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
