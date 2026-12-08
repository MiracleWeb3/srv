use anyhow::Result;
use gpui::{px, svg, AssetSource, Rgba, SharedString, Styled, Svg};
use std::borrow::Cow;

/// Embedded SVG icon set: approved SRV Blade Conduit S logo + VS Code Codicons (16x16 grid).
pub struct EmbeddedAssets;

pub const SRV_MARK: &str = "icons/srv-mark.svg";
pub const TERMINAL: &str = "icons/terminal.svg";
pub const FILES: &str = "icons/files.svg";
pub const SEARCH: &str = "icons/search.svg";
pub const SHIELD: &str = "icons/shield.svg";
pub const SERVER: &str = "icons/server.svg";
pub const REMOTE: &str = "icons/remote.svg";
pub const ADD: &str = "icons/add.svg";
pub const CLOSE: &str = "icons/close.svg";
pub const CHEVRON_DOWN: &str = "icons/chevron-down.svg";
pub const CHEVRON_RIGHT: &str = "icons/chevron-right.svg";
pub const SPLIT_HORIZONTAL: &str = "icons/split-horizontal.svg";
pub const SPLIT_VERTICAL: &str = "icons/split-vertical.svg";
pub const LAYOUT_SIDEBAR_LEFT: &str = "icons/layout-sidebar-left.svg";
pub const LAYOUT_SIDEBAR_LEFT_OFF: &str = "icons/layout-sidebar-left-off.svg";
pub const LAYOUT_PANEL: &str = "icons/layout-panel.svg";
pub const LAYOUT_PANEL_OFF: &str = "icons/layout-panel-off.svg";
pub const LAYOUT_SIDEBAR_RIGHT: &str = "icons/layout-sidebar-right.svg";
pub const LAYOUT_SIDEBAR_RIGHT_OFF: &str = "icons/layout-sidebar-right-off.svg";
pub const FOLDER: &str = "icons/folder.svg";
pub const FOLDER_OPENED: &str = "icons/folder-opened.svg";
pub const COLLAPSE_ALL: &str = "icons/collapse-all.svg";
pub const FILE: &str = "icons/file.svg";
pub const FILE_CODE: &str = "icons/file-code.svg";
pub const FILE_MEDIA: &str = "icons/file-media.svg";
pub const CHECK: &str = "icons/check.svg";
pub const ARROW_UP: &str = "icons/arrow-up.svg";
pub const REFRESH: &str = "icons/refresh.svg";
pub const CLOUD_UPLOAD: &str = "icons/cloud-upload.svg";
pub const EYE: &str = "icons/eye.svg";
pub const EDIT: &str = "icons/edit.svg";
pub const TRASH: &str = "icons/trash.svg";
pub const CLIPPY: &str = "icons/clippy.svg";
pub const BELL: &str = "icons/bell.svg";
pub const PLUG: &str = "icons/plug.svg";
pub const PERSON: &str = "icons/person.svg";
pub const SETTINGS_GEAR: &str = "icons/settings-gear.svg";
pub const CLOUD_DOWNLOAD: &str = "icons/cloud-download.svg";
pub const NEW_FILE: &str = "icons/new-file.svg";
pub const NEW_FOLDER: &str = "icons/new-folder.svg";
pub const COPY: &str = "icons/copy.svg";
pub const OPEN_EXTERNAL: &str = "icons/open-external.svg";
pub const SCREEN_FULL: &str = "icons/screen-full.svg";
pub const GAMEPAD: &str = "icons/gamepad.svg";
pub const GLOBE: &str = "icons/globe.svg";
pub const ARROW_LEFT: &str = "icons/arrow-left.svg";
pub const ARROW_RIGHT: &str = "icons/arrow-right.svg";

pub const ALL_ICONS: &[&str] = &[
    SRV_MARK,
    TERMINAL,
    FILES,
    SEARCH,
    SHIELD,
    SERVER,
    REMOTE,
    ADD,
    CLOSE,
    CHEVRON_DOWN,
    CHEVRON_RIGHT,
    SPLIT_HORIZONTAL,
    SPLIT_VERTICAL,
    LAYOUT_SIDEBAR_LEFT,
    LAYOUT_SIDEBAR_LEFT_OFF,
    LAYOUT_PANEL,
    LAYOUT_PANEL_OFF,
    LAYOUT_SIDEBAR_RIGHT,
    LAYOUT_SIDEBAR_RIGHT_OFF,
    FOLDER,
    FOLDER_OPENED,
    COLLAPSE_ALL,
    FILE,
    FILE_CODE,
    FILE_MEDIA,
    CHECK,
    ARROW_UP,
    REFRESH,
    CLOUD_UPLOAD,
    EYE,
    EDIT,
    TRASH,
    CLIPPY,
    BELL,
    PLUG,
    PERSON,
    SETTINGS_GEAR,
    CLOUD_DOWNLOAD,
    NEW_FILE,
    NEW_FOLDER,
    COPY,
    OPEN_EXTERNAL,
    SCREEN_FULL,
    GAMEPAD,
    GLOBE,
    ARROW_LEFT,
    ARROW_RIGHT,
];

pub fn icon(path: &'static str, size_px: f32, color: Rgba) -> Svg {
    let sz = px(crate::theme::sf(size_px));
    svg()
        .path(path)
        .w(sz)
        .h(sz)
        .flex_shrink_0()
        .text_color(color)
}

pub fn lookup_svg(path: &str) -> Option<&'static [u8]> {
    match path {
        // Approved SRV "Blade Conduit S" mark
        SRV_MARK => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" fill="none">
  <path fill="#000" d="M 58 34 H 222 V 78 H 78 V 106 H 132 L 88 150 H 34 V 58 Z"/>
  <path fill="#000" d="M 198 222 H 34 V 178 H 178 V 150 H 124 L 168 106 H 222 V 198 Z"/>
</svg>"##,
        ),
        // Codicon: terminal
        TERMINAL => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M1.5 2h13l.5.5v11l-.5.5h-13l-.5-.5v-11l.5-.5zM2 3v10h12V3H2zm2.146 2.146l.708-.707L7.707 7.293v.707L4.854 10.854l-.708-.708L6.646 7.646 4.146 5.146zM8 10h4v1H8v-1z"/>
</svg>"##,
        ),
        // Codicon: files (Explorer)
        FILES => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M13.71 4.29l-3-3L10 1H4L3 2v10l1 1h6l1-1V5l-.29-.71zM10 12H4V2h5v3h1v7zm0-8V2.41L11.59 4H10zM2 5H1v9.5l.5.5H10v-1H2V5z"/>
</svg>"##,
        ),
        // Codicon: search
        SEARCH => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M6.5 1.5a5 5 0 1 0 0 10 5 5 0 0 0 0-10zm0 1.25a3.75 3.75 0 1 1 0 7.5 3.75 3.75 0 0 1 0-7.5z"/>
  <path d="M10.45 9.6l4.05 4.05-.85.85-4.05-4.05.85-.85z"/>
</svg>"##,
        ),
        // Codicon: shield
        SHIELD => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M8 1.2L2 3.5v4.3c0 3.4 2.55 6.45 6 7.2 3.45-.75 6-3.8 6-7.2V3.5L8 1.2zm5 6.6c0 2.86-2.06 5.45-5 6.16-2.94-.71-5-3.3-5-6.16V4.2l5-1.92 5 1.92v3.6z"/>
</svg>"##,
        ),
        // Codicon: server
        SERVER => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M2 2.5l.5-.5h11l.5.5v4l-.5.5h-11l-.5-.5v-4zM3 3v3h10V3H3zm1 1h1v1H4V4zm2 0h5v1H6V4zm-4 5.5l.5-.5h11l.5.5v4l-.5.5h-11l-.5-.5v-4zM3 10v3h10v-3H3zm1 1h1v1H4v-1zm2 0h5v1H6v-1z"/>
</svg>"##,
        ),
        // Codicon: remote (iconic VS Code >< remote window corner mark)
        REMOTE => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path d="M1.6 3.6l.8-.8 4.2 4.2v.8L2.4 12l-.8-.8 3.8-3.8-3.8-3.8z"/>
  <path d="M14.4 5.2l-.8-.8-4.2 4.2v.8l4.2 4.2.8-.8-3.8-3.8 3.8-3.8z"/>
</svg>"##,
        ),
        // Codicon: add (+)
        ADD => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path d="M14 7.5v1H8.5V14h-1V8.5H2v-1h5.5V2h1v5.5H14z"/>
</svg>"##,
        ),
        // Codicon: close (x)
        CLOSE => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M8 8.707l3.646 3.647.708-.707L8.707 8l3.647-3.646-.707-.708L8 7.293 4.354 3.646l-.707.708L7.293 8l-3.646 3.646.707.708L8 8.707z"/>
</svg>"##,
        ),
        // Codicon: chevron-down
        CHEVRON_DOWN => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M7.976 10.072l4.357-4.357.62.618L8.284 11h-.618L3 6.333l.619-.618 4.357 4.357z"/>
</svg>"##,
        ),
        // Codicon: chevron-right
        CHEVRON_RIGHT => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M10.072 8.024L5.715 3.667l.618-.62L11 7.716v.618L6.333 13l-.618-.619 4.357-4.357z"/>
</svg>"##,
        ),
        // Codicon: split-horizontal
        SPLIT_HORIZONTAL => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M14 2H2l-.5.5v11l.5.5h12l.5-.5v-11L14 2zM7.5 13H2.5V3h5v10zm6 0h-5V3h5v10z"/>
</svg>"##,
        ),
        // Codicon: split-vertical
        SPLIT_VERTICAL => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M14 2H2l-.5.5v11l.5.5h12l.5-.5v-11L14 2zM13.5 7.5h-11V3h11v4.5zm0 5.5h-11V8.5h11V13z"/>
</svg>"##,
        ),
        // Codicon: layout-sidebar-left (filled)
        LAYOUT_SIDEBAR_LEFT => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M2 2h12l.5.5v11l-.5.5H2l-.5-.5v-11L2 2zm4 1v10h7.5V3H6z"/>
</svg>"##,
        ),
        // Codicon: layout-sidebar-left-off (outline)
        LAYOUT_SIDEBAR_LEFT_OFF => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M2 2h12l.5.5v11l-.5.5H2l-.5-.5v-11L2 2zm.5 1v10H5V3H2.5zM6 3v10h7.5V3H6z"/>
</svg>"##,
        ),
        // Codicon: layout-panel (filled)
        LAYOUT_PANEL => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M2 2h12l.5.5v11l-.5.5H2l-.5-.5v-11L2 2zm.5 1v6.5h11V3h-11z"/>
</svg>"##,
        ),
        // Codicon: layout-panel-off (outline)
        LAYOUT_PANEL_OFF => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M2 2h12l.5.5v11l-.5.5H2l-.5-.5v-11L2 2zm.5 1v6h11V3h-11zm0 7v3h11v-3h-11z"/>
</svg>"##,
        ),
        // Codicon: layout-sidebar-right (filled)
        LAYOUT_SIDEBAR_RIGHT => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M2 2h12l.5.5v11l-.5.5H2l-.5-.5v-11L2 2zm.5 1v10H10V3H2.5z"/>
</svg>"##,
        ),
        // Codicon: layout-sidebar-right-off (outline)
        LAYOUT_SIDEBAR_RIGHT_OFF => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M2 2h12l.5.5v11l-.5.5H2l-.5-.5v-11L2 2zm.5 1v10H10V3H2.5zm8.5 0v10h2.5V3H11z"/>
</svg>"##,
        ),
        // Codicon: folder
        FOLDER => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M1.5 2.5L2 2h4.2l.35.15L7.9 3.5H14l.5.5v9l-.5.5H2l-.5-.5v-10zm1 .5v9.5h11v-8H7.7l-.35-.15L6 3H2.5z"/>
</svg>"##,
        ),
        // Codicon: folder-opened
        FOLDER_OPENED => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M1.5 2.5L2 2h4.2l.35.15L7.9 3.5H14l.5.5v2.5h-1V4.5H7.7l-.35-.15L6 3H2.5v3.5h12l.48.62-1.5 6-.48.38H2l-.48-.38-1-5.5L1 7h.5V2.5zm.62 5.5l.82 4.5h9.68l1.12-4.5H2.12z"/>
</svg>"##,
        ),
        // Codicon: collapse-all
        COLLAPSE_ALL => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M9 9H4v1h5V9z"/>
  <path fill-rule="evenodd" clip-rule="evenodd" d="M5 3l1-1h7l1 1v7l-1 1h-2v2l-1 1H3l-1-1V6l1-1h2V3zm1 2h4l1 1v4h2V3H6v2zm4 1H3v7h7V6z"/>
</svg>"##,
        ),
        // Codicon: file
        FILE => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M13.71 4.29l-3-3L10 1H4L3 2v12l1 1h9l1-1V5l-.29-.71zM13 14H4V2h5v4h4v8zm-3-9V2.41L12.59 5H10z"/>
</svg>"##,
        ),
        // Codicon: file-code
        FILE_CODE => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M13.71 4.29l-3-3L10 1H4L3 2v12l1 1h9l1-1V5l-.29-.71zM13 14H4V2h5v4h4v8zm-3-9V2.41L12.59 5H10zM6.85 8.15L5 10l1.85 1.85-.7.7L3.6 10l2.55-2.55.7.7zm2.3 0l.7-.7L12.4 10l-2.55 2.55-.7-.7L11 10 9.15 8.15z"/>
</svg>"##,
        ),
        // Codicon: file-media
        FILE_MEDIA => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M1.5 2h13l.5.5v11l-.5.5h-13l-.5-.5v-11l.5-.5zM2 3v10h12V3H2zm3.5 2a1.5 1.5 0 1 1 0 3 1.5 1.5 0 0 1 0-3zM3 12l2.5-3 2 2 2.5-3.5L13 12H3z"/>
</svg>"##,
        ),
        // Codicon: check
        CHECK => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M14.431 3.323l-8.47 10-.79-.036-3.35-4.77.818-.574 2.978 4.24 8.051-9.506.763.646z"/>
</svg>"##,
        ),
        // Codicon: arrow-up
        ARROW_UP => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M13.854 7.146l-5.5-5.5h-.708l-5.5 5.5.708.708L7.5 3.207V14h1V3.207l4.646 4.647.708-.708z"/>
</svg>"##,
        ),
        // Codicon: refresh
        REFRESH => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M4.681 3H2V2h3.5l.5.5V6H5V4a5 5 0 1 0 4.53-.761l.302-.954A6 6 0 1 1 4.681 3z"/>
</svg>"##,
        ),
        // Codicon: cloud-upload
        CLOUD_UPLOAD => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M8.5 6.707V13h-1V6.707L5.354 8.854l-.708-.708 3-3h.708l3 3-.708.708L8.5 6.707zM4.5 11H4a3 3 0 0 1-.4-5.97A4.5 4.5 0 0 1 12.43 6H12.5a2.5 2.5 0 0 1 0 5h-1v-1h1a1.5 1.5 0 0 0 0-3h-.95l-.05-.5A3.5 3.5 0 0 0 4.56 5.8l-.14.48-.5.07A2 2 0 0 0 4 10h.5v1z"/>
</svg>"##,
        ),
        // Codicon: eye
        EYE => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M1 8c1.5-3 4-4.5 7-4.5S13.5 5 15 8c-1.5 3-4 4.5-7 4.5S2.5 11 1 8zm1.16 0c1.3 2.3 3.35 3.5 5.84 3.5S12.54 10.3 13.84 8c-1.3-2.3-3.35-3.5-5.84-3.5S3.46 5.7 2.16 8zM8 5.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5zM6.5 8a1.5 1.5 0 1 1 3 0 1.5 1.5 0 0 1-3 0z"/>
</svg>"##,
        ),
        // Codicon: edit (pencil)
        EDIT => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M13.23 1h-1.46L3.52 9.25l-.16.22L1 13.59 2.41 15l4.12-2.36.22-.16L15 4.23V2.77L13.23 1zM2.41 13.59l1.51-3 1.45 1.45-2.96 1.55zm3.83-2.06L4.47 9.76l6.79-6.79 1.77 1.77-6.79 6.79z"/>
</svg>"##,
        ),
        // Codicon: trash
        TRASH => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M10 3h3v1h-1v9l-1 1H4l-1-1V4H2V3h3V2a1 1 0 0 1 1-1h3a1 1 0 0 1 1 1v1zM9 2H6v1h3V2zM4 13h7V4H4v9zm2-8H5v7h1V5zm2 0H7v7h1V5zm2 0H9v7h1V5z"/>
</svg>"##,
        ),
        // Codicon: clippy (paste clipboard)
        CLIPPY => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M10 1.5v.5h2.5l.5.5v11l-.5.5h-9l-.5-.5v-11l.5-.5H6v-.5L6.5 1h3l.5.5zM6 3H4v10h8V3h-2v1H6V3zm1-1v1h2V2H7z"/>
</svg>"##,
        ),
        // Codicon: bell
        BELL => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M8 1.5a4 4 0 0 1 4 4v3.086l1.354 1.354-.354.853H3l-.354-.853L4 8.586V5.5a4 4 0 0 1 4-4zm3 7.5V5.5a3 3 0 0 0-6 0V9l-1 1h8l-1-1zm-4.5 3h3a1.5 1.5 0 0 1-3 0z"/>
</svg>"##,
        ),
        // Codicon: plug (connect server)
        PLUG => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M6 2H5v3H3.5l-.5.5v3a4.5 4.5 0 0 0 4 4.47V15h1v-2.03A4.5 4.5 0 0 0 12 8.5v-3l-.5-.5H10V2H9v3H6V2zm-2 4h7v2.5a3.5 3.5 0 1 1-7 0V6z"/>
</svg>"##,
        ),
        // Codicon: person / account
        PERSON => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M8 2a3 3 0 1 0 0 6 3 3 0 0 0 0-6zM6 5a2 2 0 1 1 4 0 2 2 0 0 1-4 0zm-3 8.5c0-2.485 2.239-4.5 5-4.5s5 2.015 5 4.5v.5h-1v-.5c0-1.93-1.79-3.5-4-3.5s-4 1.57-4 3.5v.5H3v-.5z"/>
</svg>"##,
        ),
        // Codicon: settings-gear
        SETTINGS_GEAR => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M9.1 4.4L8.6 2H7.4l-.5 2.4-.7.3-2-1.3-.9.8 1.3 2-.2.7-2.4.5v1.2l2.4.5.3.8-1.3 2 .8.8 2-1.3.8.3.4 2.3h1.2l.5-2.4.8-.3 2 1.3.8-.8-1.3-2 .3-.8 2.3-.4V7.4l-2.4-.5-.3-.8 1.3-2-.8-.8-2 1.3-.7-.2zM9.4 1l.5 2.4L12 2.1l2 2-1.4 2.1 2.4.4v2.8l-2.4.5L14 12l-2 2-2.1-1.4-.5 2.4H6.6l-.5-2.4L4 13.9l-2-2 1.4-2.1L1 9.4V6.6l2.4-.5L2.1 4l2-2 2.1 1.4.4-2.4h2.8zm.6 7c0 1.1-.9 2-2 2s-2-.9-2-2 .9-2 2-2 2 .9 2 2zM8 9c.6 0 1-.4 1-1s-.4-1-1-1-1 .4-1 1 .4 1 1 1z"/>
</svg>"##,
        ),
        // Codicon: cloud-download
        CLOUD_DOWNLOAD => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M8.5 11.293V5h-1v6.293L5.354 9.146l-.708.708 3 3h.708l3-3-.708-.708L8.5 11.293zM4.5 11H4a3 3 0 0 1-.4-5.97A4.5 4.5 0 0 1 12.43 6H12.5a2.5 2.5 0 0 1 0 5h-1v-1h1a1.5 1.5 0 0 0 0-3h-.95l-.05-.5A3.5 3.5 0 0 0 4.56 5.8l-.14.48-.5.07A2 2 0 0 0 4 10h.5v1z"/>
</svg>"##,
        ),
        // Codicon: new-file
        NEW_FILE => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M9.5 1.1l3.4 3.5.1.4v2h-1V6H8V2H3v11h4v1H2.5l-.5-.5v-12l.5-.5h6.7l.3.1zM9 2v3h2.9L9 2zm4 14h-1v-3H9v-1h3V9h1v3h3v1h-3v3z"/>
</svg>"##,
        ),
        // Codicon: new-folder
        NEW_FOLDER => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M14.5 3H7.71l-.85-.85L6.51 2h-5l-.5.5v11l.5.5H7v-1H1.99V3h4.29l.85.85.36.15H14v3h1V3.5l-.5-.5zM13 16h-1v-3H9v-1h3V9h1v3h3v1h-3v3z"/>
</svg>"##,
        ),
        // Codicon: copy
        COPY => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M4 4l1-1h5.414L14 6.586V14l-1 1H5l-1-1V4zm9 3l-3-3H5v10h8V7z"/>
  <path fill-rule="evenodd" clip-rule="evenodd" d="M3 1L2 2v10l1 1V2h6.414l-1-1H3z"/>
</svg>"##,
        ),
        // Codicon: link-external (Pop out to separate OS window)
        OPEN_EXTERNAL => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path d="M1.5 1H6v1H2v12h12v-4h1v4.5l-.5.5h-13l-.5-.5v-13l.5-.5z"/>
  <path d="M15 1.5V8h-1V2.707L7.243 9.465l-.707-.708L13.293 2H8V1h6.5l.5.5z"/>
</svg>"##,
        ),
        // Codicon: screen-full (Toggle OS fullscreen)
        SCREEN_FULL => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path d="M3 12h10V4H3v8zm2-6h6v4H5V6zM2 6H1V2.5l.5-.5H5v1H2v3zm13-3.5V6h-1V3h-3V2h3.5l.5.5zM14 10h1v3.5l-.5.5H11v-1h3v-3zM2 13h3v1H1.5l-.5-.5V10h1v3z"/>
</svg>"##,
        ),
        // Codicon-style 16x16 gamepad (SRV Arcade 3D)
        GAMEPAD => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M3.5 3.5h9a2.5 2.5 0 0 1 2.45 2.02l.95 4.76A2.25 2.25 0 0 1 13.7 13c-.86 0-1.65-.49-2.03-1.26L10.8 10H5.2l-.87 1.74A2.26 2.26 0 0 1 2.3 13a2.25 2.25 0 0 1-2.2-2.72l.95-4.76A2.5 2.5 0 0 1 3.5 3.5zm0 1a1.5 1.5 0 0 0-1.47 1.21l-.95 4.76A1.25 1.25 0 0 0 2.3 12c.48 0 .92-.27 1.13-.7L4.58 9h6.84l1.15 2.3c.21.43.65.7 1.13.7a1.25 1.25 0 0 0 1.22-1.53l-.95-4.76A1.5 1.5 0 0 0 12.5 4.5h-9zM4.5 5.5h1v1h1v1h-1v1h-1v-1h-1v-1h1v-1zm5.75.75a.75.75 0 1 1 0 1.5.75.75 0 0 1 0-1.5zm1.75 1a.75.75 0 1 1 0 1.5.75.75 0 0 1 0-1.5z"/>
</svg>"##,
        ),
        // Codicon: globe
        GLOBE => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M8 1a7 7 0 1 0 0 14A7 7 0 0 0 8 1zm0 1a6 6 0 0 1 5.65 4H10.9c-.24-1.56-.8-2.93-1.56-3.85A5.99 5.99 0 0 1 8 2zM6.66 2.15C5.9 3.07 5.34 4.44 5.1 6H2.35A6.01 6.01 0 0 1 6.66 2.15zM2.08 7h2.94c-.06.33-.09.66-.09 1s.03.67.09 1H2.08A5.9 5.9 0 0 1 2 8c0-.34.03-.67.08-1zm.27 3H5.1c.24 1.56.8 2.93 1.56 3.85A6.01 6.01 0 0 1 2.35 10zM8 14c-.98 0-1.88-1.5-2.16-4h4.32c-.28 2.5-1.18 4-2.16 4zm-2.2-5c-.06-.33-.1-.66-.1-1s.04-.67.1-1h4.4c.06.33.1.66.1 1s-.04.67-.1 1H5.8zm.04-3C6.12 3.5 7.02 2 8 2s1.88 1.5 2.16 4H5.84zm3.5 7.85c.76-.92 1.32-2.29 1.56-3.85h2.75a6.01 6.01 0 0 1-4.31 3.85zM13.92 9h-2.94c.06-.33.09-.66.09-1s-.03-.67-.09-1h2.94c.05.33.08.66.08 1s-.03.67-.08 1z"/>
</svg>"##,
        ),
        // Codicon: arrow-left
        ARROW_LEFT => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M7.03 3.47l-.7-.7-4 4v.7l4 4 .7-.7-3.15-3.15H13.5v-1H3.88L7.03 3.47z"/>
</svg>"##,
        ),
        // Codicon: arrow-right
        ARROW_RIGHT => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M8.97 3.47l.7-.7 4 4v.7l-4 4-.7-.7 3.15-3.15H2.5v-1h9.62L8.97 3.47z"/>
</svg>"##,
        ),
        _ => None,
    }
}

impl AssetSource for EmbeddedAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(lookup_svg(path).map(Cow::Borrowed))
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(ALL_ICONS.iter().map(|s| SharedString::from(*s)).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_embedded_svgs_load_and_are_well_formed() {
        let assets = EmbeddedAssets;
        for path in ALL_ICONS {
            let bytes = assets
                .load(path)
                .expect("asset load failed")
                .unwrap_or_else(|| panic!("missing icon: {path}"));
            let txt = std::str::from_utf8(&bytes).expect("svg utf8");
            assert!(txt.contains("<svg"), "{path} missing <svg");
            assert!(txt.contains("</svg>"), "{path} missing </svg>");
            assert!(txt.contains("viewBox="), "{path} missing viewBox");
        }
    }
}
