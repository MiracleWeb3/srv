use gpui::{
    div, prelude::*, Animation, AnimationExt, AnyElement, Context, Entity, KeyDownEvent,
    MouseButton, SharedString, Window,
};
use std::cell::RefCell;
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
    CheckUpdates,
}

impl PaletteAction {
    pub fn icon_path(&self) -> &'static str {
        match self {
            PaletteAction::SwitchServer(_) => icons::SERVER,
            PaletteAction::OpenSession { .. } => icons::TERMINAL,
            PaletteAction::NewSession => icons::ADD,
            PaletteAction::NextTab => icons::CHEVRON_RIGHT,
            PaletteAction::PrevTab => icons::TERMINAL,
            PaletteAction::RenameActiveSession => icons::EDIT,
            PaletteAction::ToggleSplit => icons::SPLIT_HORIZONTAL,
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

pub struct PaletteState {
    pub open: bool,
    pub input: Entity<TextInput>,
    pub selected: usize,
    submit_selected: Rc<RefCell<Option<SubmitCallback>>>,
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
            submit_selected,
        }
    }

    pub fn filtered_items(&self, all: Vec<PaletteItem>, cx: &gpui::App) -> Vec<PaletteItem> {
        let query = self.input.read(cx).value.trim().to_ascii_lowercase();
        if query.is_empty() {
            return all;
        }
        all.into_iter()
            .filter(|item| {
                item.title.to_ascii_lowercase().contains(&query)
                    || item.subtitle.to_ascii_lowercase().contains(&query)
                    || item.badge.to_ascii_lowercase().contains(&query)
            })
            .collect()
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

    div()
        .id("palette-backdrop")
        .absolute()
        .inset_0()
        .bg(theme::bg_overlay())
        .flex()
        .justify_center()
        .items_start()
        .pt(theme::s(42.0))
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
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
        .child(
            div()
                .w(theme::s(600.0))
                .max_w(gpui::relative(0.92))
                .max_h(theme::s(450.0))
                .bg(theme::bg_surface())
                .border_1()
                .border_color(theme::border_widget())
                .rounded(theme::s(12.0))
                .flex()
                .flex_col()
                .overflow_hidden()
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                // Quick Input search header
                .child(div().p(theme::s(8.0)).child(state.input.clone()))
                // Quick Input list
                .child(
                    div()
                        .id("palette-list")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px(theme::s(8.0))
                        .pb(theme::s(8.0))
                        .flex()
                        .flex_col()
                        .gap(theme::s(2.0))
                        .when(items.is_empty(), |el| {
                            el.child(
                                div()
                                    .px(theme::s(10.0))
                                    .py(theme::s(12.0))
                                    .text_size(theme::st(12.5))
                                    .text_color(theme::ink_muted())
                                    .child("No matching results"),
                            )
                        })
                        .children(items.into_iter().enumerate().map(|(idx, item)| {
                            let is_sel = idx == selected;
                            let icon_path = item.action.icon_path();
                            let act = item.action.clone();
                            let cb = on_select.clone();
                            div()
                                .id(SharedString::from(format!("pal-{idx}")))
                                .h(theme::s(30.0))
                                .px(theme::s(9.0))
                                .rounded(theme::s(6.0))
                                .bg(if is_sel {
                                    theme::bg_list_active()
                                } else {
                                    theme::bg_surface()
                                })
                                .hover(|s| {
                                    if is_sel {
                                        s.bg(theme::bg_list_active())
                                    } else {
                                        s.bg(theme::bg_elevated())
                                    }
                                })
                                .active(|s| s.opacity(0.75))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(theme::s(10.0))
                                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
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
                                        .gap(theme::s(8.0))
                                        .child(icons::icon(
                                            icon_path,
                                            15.0,
                                            if is_sel {
                                                theme::ink_bright()
                                            } else {
                                                theme::ink_secondary()
                                            },
                                        ))
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .whitespace_nowrap()
                                                .text_size(theme::st(12.5))
                                                .text_color(if is_sel {
                                                    theme::ink_bright()
                                                } else {
                                                    theme::ink_primary()
                                                })
                                                .child(SharedString::from(item.title)),
                                        )
                                        .when(!item.subtitle.is_empty(), |el| {
                                            el.child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .whitespace_nowrap()
                                                    .overflow_hidden()
                                                    .text_size(theme::st(11.0))
                                                    .text_color(if is_sel {
                                                        theme::ink_primary()
                                                    } else {
                                                        theme::ink_muted()
                                                    })
                                                    .child(SharedString::from(item.subtitle)),
                                            )
                                        }),
                                )
                                .when(!item.badge.is_empty(), |row| {
                                    let is_shortcut = item.badge.contains('+') || item.badge == "F1";
                                    if is_shortcut {
                                        row.child(render_keybinding_caps(&item.badge, is_sel))
                                    } else {
                                        let is_waiting = item.badge == "WAITING";
                                        row.child(
                                            div()
                                                .flex_shrink_0()
                                                .whitespace_nowrap()
                                                .px(theme::s(6.0))
                                                .py(theme::s(1.5))
                                                .rounded(theme::s(4.0))
                                                .bg(if is_waiting {
                                                    theme::waiting_tint()
                                                } else if is_sel {
                                                    theme::bg_elevated()
                                                } else {
                                                    theme::bg_rail()
                                                })
                                                .when(is_sel && !is_waiting, |el| {
                                                    el.border_1().border_color(theme::border_strong())
                                                })
                                                .font_family(theme::mono_font_family())
                                                .text_size(theme::st(10.5))
                                                .text_color(if is_waiting {
                                                    theme::waiting()
                                                } else if is_sel {
                                                    theme::ink_bright()
                                                } else {
                                                    theme::ink_muted()
                                                })
                                                .child(SharedString::from(item.badge)),
                                        )
                                    }
                                })
                        })),
                )
                // Keyboard hint footer
                .child(
                    div()
                        .px(theme::s(12.0))
                        .py(theme::s(6.0))
                        .border_t_1()
                        .border_color(theme::border_subtle())
                        .bg(theme::bg_rail())
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(theme::st(10.5))
                        .text_color(theme::ink_muted())
                        .child("↑↓ Navigate  ·  ↵ Select  ·  Esc Close"),
                )
                .with_animation(
                    "palette-enter",
                    Animation::new(Duration::from_millis(185)).with_easing(theme::ease_out_quart),
                    |el, delta| el.opacity(delta).mt(theme::s((1.0 - delta) * -6.0)),
                ),
        )
        .into_any_element()
}

/// Renders a VS Code style split keybinding sequence (`Ctrl` + `Shift` + `P`).
pub fn render_keybinding_caps(combo: &str, selected: bool) -> AnyElement {
    let parts: Vec<&str> = combo.split('+').collect();
    let mut row = div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(theme::s(3.0));
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            row = row.child(
                div()
                    .text_size(theme::st(10.5))
                    .text_color(if selected {
                        theme::ink_primary()
                    } else {
                        theme::ink_muted()
                    })
                    .child("+"),
            );
        }
        row = row.child(
            div()
                .whitespace_nowrap()
                .px(theme::s(6.0))
                .py(theme::s(1.5))
                .rounded(theme::s(5.0))
                .bg(if selected {
                    theme::bg_elevated()
                } else {
                    theme::bg_input()
                })
                .border_1()
                .border_color(if selected {
                    theme::border_widget()
                } else {
                    theme::border_strong()
                })
                .font_family(theme::mono_font_family())
                .text_size(theme::st(10.5))
                .text_color(if selected {
                    theme::ink_bright()
                } else {
                    theme::ink_primary()
                })
                .child(SharedString::from((*part).to_string())),
        );
    }
    row.into_any_element()
}
