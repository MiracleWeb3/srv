use gpui::{
    div, prelude::*, px, Animation, AnimationExt, AnyElement, Context, Entity, ExternalPaths,
    MouseButton, SharedString, Window,
};
use std::time::Duration;

use crate::client::{FileListing, FilePreview};
use crate::icons;
use crate::theme;
use crate::views::file_tree;
use crate::views::text_input::TextInput;

pub struct FilesDrawerState {
    pub open: bool,
    pub loading: bool,
    pub show_hidden: bool,
    pub listing: Option<FileListing>,
    pub error: Option<String>,
    pub preview: Option<FilePreview>,
    pub upload_open: bool,
    pub upload_path_input: Entity<TextInput>,
}

impl FilesDrawerState {
    pub fn new(cx: &mut Context<crate::views::workspace::Workspace>) -> Self {
        Self {
            open: false,
            loading: false,
            show_hidden: false,
            listing: None,
            error: None,
            preview: None,
            upload_open: false,
            upload_path_input: cx
                .new(|cx| TextInput::new("/local/path/to/file.txt", cx).with_monospace(true)),
        }
    }
}

pub fn format_size(bytes: i64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_files_drawer(
    state: &FilesDrawerState,
    on_navigate: impl Fn(String, &mut Window, &mut gpui::App) + 'static + Clone,
    on_open_editor: impl Fn(String, bool, &mut Window, &mut gpui::App) + 'static + Clone,
    on_download: impl Fn(String, &mut Window, &mut gpui::App) + 'static + Clone,
    on_drop_files: impl Fn(Vec<std::path::PathBuf>, String, &mut Window, &mut gpui::App) + 'static + Clone,
    on_insert_path: impl Fn(String, &mut Window, &mut gpui::App) + 'static + Clone,
    on_delete: impl Fn(String, &mut Window, &mut gpui::App) + 'static + Clone,
    on_toggle_upload: impl Fn(&mut Window, &mut gpui::App) + 'static + Clone,
    on_submit_upload: impl Fn(&mut Window, &mut gpui::App) + 'static + Clone,
    on_toggle_hidden: impl Fn(&mut Window, &mut gpui::App) + 'static + Clone,
    on_refresh: impl Fn(&mut Window, &mut gpui::App) + 'static + Clone,
    on_close: impl Fn(&mut Window, &mut gpui::App) + 'static + Clone,
) -> AnyElement {
    let cur_path = state
        .listing
        .as_ref()
        .map(|l| l.path.clone())
        .unwrap_or_else(|| "~".into());
    let parent_path = state
        .listing
        .as_ref()
        .map(|l| l.parent.clone())
        .unwrap_or_else(|| "~".into());
    let nav_up = on_navigate.clone();
    let entries = state
        .listing
        .as_ref()
        .map(|l| l.entries.clone())
        .unwrap_or_default();

    let drop_dir = cur_path.clone();
    let drop_cb = on_drop_files.clone();
    div()
        .w(theme::s(272.0))
        .h_full()
        .bg(theme::bg_rail())
        .border_l_1()
        .border_color(theme::border_subtle())
        .flex()
        .flex_col()
        .overflow_hidden()
        .on_drop(move |paths: &ExternalPaths, w, cx| {
            drop_cb(paths.paths().to_vec(), drop_dir.clone(), w, cx);
        })
        // Secondary Side Bar Header
        .child(
            div()
                .h(theme::s(36.0))
                .pl(theme::s(14.0))
                .pr(theme::s(6.0))
                .border_b_1()
                .border_color(theme::border_subtle())
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(theme::st(11.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme::ink_secondary())
                        .child("REMOTE FILES"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::s(2.0))
                        .child(drawer_icon_btn(
                            icons::ARROW_UP,
                            false,
                            move |w, cx| nav_up(parent_path.clone(), w, cx),
                        ))
                        .child(drawer_icon_btn(
                            icons::EYE,
                            state.show_hidden,
                            on_toggle_hidden,
                        ))
                        .child(drawer_icon_btn(
                            icons::CLOUD_UPLOAD,
                            state.upload_open,
                            on_toggle_upload,
                        ))
                        .child(drawer_icon_btn(icons::REFRESH, false, on_refresh))
                        .child(drawer_icon_btn(icons::CLOSE, false, on_close)),
                ),
        )
        // Path bar
        .child(
            div()
                .h(theme::s(25.0))
                .px(theme::s(10.0))
                .border_b_1()
                .border_color(theme::border_subtle())
                .bg(theme::bg_canvas())
                .flex()
                .items_center()
                .font_family(theme::mono_font_family())
                .text_size(theme::st(10.5))
                .text_color(theme::ink_secondary())
                .overflow_hidden()
                .child(SharedString::from(cur_path.clone())),
        )
        // Inline upload bar when toggled
        .when(state.upload_open, |el| {
            let submit = on_submit_upload.clone();
            el.child(
                div()
                    .p(theme::s(8.0))
                    .border_b_1()
                    .border_color(theme::border_subtle())
                    .bg(theme::bg_surface())
                    .flex()
                    .flex_col()
                    .gap(theme::s(6.0))
                    .child(state.upload_path_input.clone())
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .child(
                                div()
                                    .px(theme::s(10.0))
                                    .py(theme::s(4.0))
                                    .rounded(theme::s(6.0))
                                    .bg(theme::btn_primary_bg())
                                    .hover(|s| s.bg(theme::btn_primary_hover()))
                                    .text_size(theme::st(11.5))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(theme::btn_primary_fg())
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                        submit(w, cx);
                                    })
                                    .child("Upload to Directory"),
                            ),
                    ),
            )
        })
        // Error banner
        .when_some(state.error.clone(), |el, err| {
            el.child(
                div()
                    .px(theme::s(10.0))
                    .py(theme::s(6.0))
                    .bg(theme::danger_tint())
                    .border_b_1()
                    .border_color(theme::danger())
                    .text_size(theme::st(11.5))
                    .text_color(theme::danger())
                    .child(SharedString::from(err)),
            )
        })
        // File list
        .child(
            div()
                .id("files-drawer-list")
                .flex_1()
                .overflow_y_scroll()
                .py(theme::s(4.0))
                .flex()
                .flex_col()
                .gap(theme::s(1.0))
                .when(state.loading, |el| {
                    el.child(
                        div()
                            .px(theme::s(14.0))
                            .py(theme::s(8.0))
                            .text_size(theme::st(12.0))
                            .text_color(theme::ink_muted())
                            .child("Loading directory..."),
                    )
                })
                .when(!state.loading && entries.is_empty(), |el| {
                    el.child(
                        div()
                            .px(theme::s(14.0))
                            .py(theme::s(8.0))
                            .text_size(theme::st(12.0))
                            .text_color(theme::ink_muted())
                            .child("Empty directory"),
                    )
                })
                .children(entries.into_iter().enumerate().map(|(idx, entry)| {
                    let full_path = file_tree::join_remote_path(&cur_path, &entry.name);
                    let (icon_svg, icon_color) =
                        file_tree::file_icon_and_color(&entry.name, entry.is_dir, false);
                    let nav = on_navigate.clone();
                    let open_ed = on_open_editor.clone();
                    let open_side = on_open_editor.clone();
                    let dl = on_download.clone();
                    let ins = on_insert_path.clone();
                    let del = on_delete.clone();
                    let click_path = full_path.clone();
                    let side_path = full_path.clone();
                    let dl_path = full_path.clone();
                    let ins_path = full_path.clone();
                    let del_path = full_path;
                    let is_dir = entry.is_dir;

                    div()
                        .id(SharedString::from(format!("fentry-{idx}")))
                        .h(theme::s(24.0))
                        .mx(theme::s(6.0))
                        .px(theme::s(8.0))
                        .rounded(theme::s(5.0))
                        .hover(|s| s.bg(theme::bg_elevated()))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(theme::s(4.0))
                        .child(
                            div()
                                .flex_1()
                                .overflow_hidden()
                                .flex()
                                .items_center()
                                .gap(theme::s(6.0))
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                    if is_dir {
                                        nav(click_path.clone(), w, cx);
                                    } else {
                                        open_ed(click_path.clone(), false, w, cx);
                                    }
                                })
                                .child(icons::icon(icon_svg, 14.0, icon_color))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .whitespace_nowrap()
                                        .overflow_hidden()
                                        .text_size(theme::st(12.0))
                                        .text_color(if is_dir {
                                            theme::ink_primary()
                                        } else {
                                            theme::ink_secondary()
                                        })
                                        .child(SharedString::from(entry.name)),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(theme::s(2.0))
                                .when(!is_dir, |row| {
                                    row.child(
                                        div()
                                            .mr(theme::s(2.0))
                                            .font_family(theme::mono_font_family())
                                            .text_size(theme::st(9.5))
                                            .text_color(theme::ink_muted())
                                            .child(SharedString::from(format_size(entry.size))),
                                    )
                                    .child(
                                        div()
                                            .w(theme::s(20.0))
                                            .h(theme::s(20.0))
                                            .rounded(theme::s(4.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .hover(|s| s.bg(theme::bg_input()))
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                                cx.stop_propagation();
                                                open_side(side_path.clone(), true, w, cx);
                                            })
                                            .child(icons::icon(
                                                icons::SPLIT_HORIZONTAL,
                                                12.0,
                                                theme::ink_secondary(),
                                            )),
                                    )
                                    .child(
                                        div()
                                            .w(theme::s(20.0))
                                            .h(theme::s(20.0))
                                            .rounded(theme::s(4.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .hover(|s| s.bg(theme::bg_input()))
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                                cx.stop_propagation();
                                                dl(dl_path.clone(), w, cx);
                                            })
                                            .child(icons::icon(
                                                icons::CLOUD_DOWNLOAD,
                                                13.0,
                                                theme::accent_link(),
                                            )),
                                    )
                                })
                                .child(
                                    div()
                                        .w(theme::s(20.0))
                                        .h(theme::s(20.0))
                                        .rounded(theme::s(4.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .hover(|s| s.bg(theme::bg_input()))
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                            cx.stop_propagation();
                                            ins(ins_path.clone(), w, cx);
                                        })
                                        .child(icons::icon(
                                            icons::ADD,
                                            13.0,
                                            theme::ink_secondary(),
                                        )),
                                )
                                .when(!is_dir, |row| {
                                    row.child(
                                        div()
                                            .w(theme::s(20.0))
                                            .h(theme::s(20.0))
                                            .rounded(theme::s(4.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .hover(|s| s.bg(theme::danger_tint()))
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                                cx.stop_propagation();
                                                del(del_path.clone(), w, cx);
                                            })
                                            .child(icons::icon(
                                                icons::TRASH,
                                                13.0,
                                                theme::ink_muted(),
                                            )),
                                    )
                                }),
                        )
                })),
        )
        .into_any_element()
}

pub fn render_file_preview_modal(
    preview: &FilePreview,
    on_insert: impl Fn(String, &mut Window, &mut gpui::App) + 'static + Clone,
    on_close: impl Fn(&mut Window, &mut gpui::App) + 'static + Clone,
) -> AnyElement {
    let close_bg = on_close.clone();
    let close_btn = on_close.clone();
    let path_for_ins = preview.path.clone();

    div()
        .id("preview-backdrop")
        .absolute()
        .inset_0()
        .bg(theme::bg_overlay())
        .flex()
        .justify_center()
        .items_center()
        .on_mouse_down(MouseButton::Left, move |_, w, cx| close_bg(w, cx))
        .child(
            div()
                .w(theme::s(760.0))
                .h(theme::s(560.0))
                .bg(theme::bg_canvas())
                .border_1()
                .border_color(theme::border_widget())
                .rounded(theme::s(12.0))
                .flex()
                .flex_col()
                .overflow_hidden()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .h(theme::s(38.0))
                        .px(theme::s(14.0))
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
                                .overflow_hidden()
                                .child(icons::icon(icons::FILE, 14.0, theme::ink_secondary()))
                                .child(
                                    div()
                                        .font_family(theme::mono_font_family())
                                        .text_size(theme::st(12.0))
                                        .text_color(theme::ink_primary())
                                        .child(SharedString::from(format!(
                                            "{} ({}){}",
                                            preview.path,
                                            format_size(preview.size),
                                            if preview.truncated {
                                                " · truncated"
                                            } else {
                                                ""
                                            }
                                        ))),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(theme::s(6.0))
                                .child(
                                    div()
                                        .px(theme::s(10.0))
                                        .py(theme::s(4.0))
                                        .rounded(theme::s(6.0))
                                        .bg(theme::btn_primary_bg())
                                        .hover(|s| s.bg(theme::btn_primary_hover()))
                                        .text_size(theme::st(11.5))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(theme::btn_primary_fg())
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                            on_insert(path_for_ins.clone(), w, cx);
                                        })
                                        .child("Insert Path"),
                                )
                                .child(drawer_icon_btn(icons::CLOSE, false, move |w, cx| {
                                    close_btn(w, cx)
                                })),
                        ),
                )
                .child(
                    div()
                        .id("preview-body")
                        .flex_1()
                        .overflow_y_scroll()
                        .p(theme::s(14.0))
                        .bg(theme::bg_canvas())
                        .font_family(theme::mono_font_family())
                        .text_size(theme::st(12.0))
                        .text_color(theme::ink_primary())
                        .child(if preview.binary {
                            SharedString::from("Binary file — preview unavailable.")
                        } else {
                            SharedString::from(preview.content.clone())
                        }),
                )
                .with_animation(
                    "preview-enter",
                    Animation::new(Duration::from_millis(160)).with_easing(theme::ease_out_cubic),
                    |el, delta| el.mt(px((1.0 - delta) * 14.0)).opacity(0.4 + 0.6 * delta),
                ),
        )
        .into_any_element()
}

fn drawer_icon_btn(
    icon_path: &'static str,
    active: bool,
    on_click: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .w(theme::s(23.0))
        .h(theme::s(23.0))
        .rounded(theme::s(5.0))
        .bg(if active {
            theme::bg_input()
        } else {
            theme::bg_rail()
        })
        .hover(|s| s.bg(theme::bg_elevated()))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, w, cx| on_click(w, cx))
        .child(icons::icon(
            icon_path,
            14.0,
            if active {
                theme::ink_bright()
            } else {
                theme::ink_primary()
            },
        ))
}
