use anyhow::Result;
use gpui::{px, svg, AssetSource, Rgba, SharedString, Styled, Svg};
use std::borrow::Cow;

/// Embedded SVG icon set: SRV emblem, agent marks & VS Code Codicons.
pub struct EmbeddedAssets;

pub const SRV_MARK: &str = "icons/srv-mark.svg";
pub const SRV_MARK_UPPER: &str = "icons/srv-mark-upper.svg";
pub const SRV_MARK_LOWER: &str = "icons/srv-mark-lower.svg";
pub const AGENT_CLAUDE: &str = "icons/agent-claude.svg";
pub const AGENT_CODEX: &str = "icons/agent-codex.svg";
pub const AGENT_AGY: &str = "icons/agent-agy.svg";
pub const AGENT_GEMINI: &str = "icons/agent-gemini.svg";
pub const AGENT_OPENCODE: &str = "icons/agent-opencode.svg";
pub const AGENT_PI: &str = "icons/agent-pi.svg";
pub const AGENT_GENERIC: &str = "icons/agent-generic.svg";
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
pub const SPLIT_GRID: &str = "icons/split-grid.svg";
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
pub const CHEVRONS_UP_DOWN: &str = "icons/chevrons-up-down.svg";
pub const SERVER_OFFLINE: &str = "icons/server-offline.svg";
pub const MUSIC_NOTE: &str = "icons/music-note.svg";
pub const PLAY: &str = "icons/play.svg";
pub const PAUSE: &str = "icons/pause.svg";
pub const SKIP_PREV: &str = "icons/skip-prev.svg";
pub const SKIP_NEXT: &str = "icons/skip-next.svg";
pub const VOLUME: &str = "icons/volume.svg";
pub const VOLUME_MUTE: &str = "icons/volume-mute.svg";
pub const REPEAT: &str = "icons/repeat.svg";
pub const SHUFFLE: &str = "icons/shuffle.svg";
pub const RADIO: &str = "icons/radio.svg";

pub const ALL_ICONS: &[&str] = &[
    SRV_MARK,
    SRV_MARK_UPPER,
    SRV_MARK_LOWER,
    AGENT_CLAUDE,
    AGENT_CODEX,
    AGENT_AGY,
    AGENT_GEMINI,
    AGENT_OPENCODE,
    AGENT_PI,
    AGENT_GENERIC,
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
    SPLIT_GRID,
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
    CHEVRONS_UP_DOWN,
    SERVER_OFFLINE,
    MUSIC_NOTE,
    PLAY,
    PAUSE,
    SKIP_PREV,
    SKIP_NEXT,
    VOLUME,
    VOLUME_MUTE,
    REPEAT,
    SHUFFLE,
    RADIO,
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

pub fn icon_rotated(path: &'static str, size_px: f32, color: Rgba, angle_rad: f32) -> Svg {
    icon(path, size_px, color)
        .with_transformation(gpui::Transformation::rotate(gpui::radians(angle_rad)))
}

pub fn agent_icon(agent_id: &str) -> &'static str {
    let k = agent_id.trim().to_ascii_lowercase();
    if k.contains("claude") {
        AGENT_CLAUDE
    } else if k.contains("codex") || k.contains("openai") || k.contains("gpt") {
        AGENT_CODEX
    } else if k.contains("agy") || k.contains("antigravity") {
        AGENT_AGY
    } else if k.contains("gemini") {
        AGENT_GEMINI
    } else if k.contains("opencode") {
        AGENT_OPENCODE
    } else if k == "pi" || k.starts_with("pi-") || k.ends_with("-pi") {
        AGENT_PI
    } else if k.is_empty()
        || k.contains("shell")
        || k.contains("bash")
        || k.contains("zsh")
        || k == "sh"
    {
        TERMINAL
    } else {
        AGENT_GENERIC
    }
}

pub fn lookup_svg(path: &str) -> Option<&'static [u8]> {
    match path {
        // SRV Obsidian Terminal Prompt + Block Cursor mark (full monochrome)
        SRV_MARK => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <path fill="#000" d="M 5.15 4.40 L 12.45 10.80 A 1.60 1.60 0 0 1 12.45 13.20 L 5.15 19.60 A 1.60 1.60 0 0 1 3.05 17.20 L 8.33 12.56 Q 8.97 12.00 8.33 11.44 L 3.05 6.80 A 1.60 1.60 0 0 1 5.15 4.40 Z"/>
  <rect x="16.0" y="4.35" width="5.5" height="15.3" rx="1.85" fill="#000"/>
</svg>"##,
        ),
        // Two-tone SRV emblem — glowing accent block cursor
        SRV_MARK_UPPER => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <rect x="16.0" y="4.35" width="5.5" height="15.3" rx="1.85" fill="#000"/>
</svg>"##,
        ),
        // Two-tone SRV emblem — satin titanium chevron prompt
        SRV_MARK_LOWER => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <path fill="#000" d="M 5.15 4.40 L 12.45 10.80 A 1.60 1.60 0 0 1 12.45 13.20 L 5.15 19.60 A 1.60 1.60 0 0 1 3.05 17.20 L 8.33 12.56 Q 8.97 12.00 8.33 11.44 L 3.05 6.80 A 1.60 1.60 0 0 1 5.15 4.40 Z"/>
</svg>"##,
        ),
        // Agent: Claude (official Anthropic spark mark, optically inset to [1.68..22.32])
        AGENT_CLAUDE => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#000">
  <g transform="translate(1.68,1.68) scale(0.86)"><path d="m4.7144 15.9555 4.7174-2.6471.079-.2307-.079-.1275h-.2307l-.7893-.0486-2.6956-.0729-2.3375-.0971-2.2646-.1214-.5707-.1215-.5343-.7042.0546-.3522.4797-.3218.686.0608 1.5179.1032 2.2767.1578 1.6514.0972 2.4468.255h.3886l.0546-.1579-.1336-.0971-.1032-.0972L6.973 9.8356l-2.55-1.6879-1.3356-.9714-.7225-.4918-.3643-.4614-.1578-1.0078.6557-.7225.8803.0607.2246.0607.8925.686 1.9064 1.4754 2.4893 1.8336.3643.3035.1457-.1032.0182-.0728-.164-.2733-1.3539-2.4467-1.445-2.4893-.6435-1.032-.17-.6194c-.0607-.255-.1032-.4674-.1032-.7285L6.287.1335 6.6997 0l.9957.1336.419.3642.6192 1.4147 1.0018 2.2282 1.5543 3.0296.4553.8985.2429.8318.091.255h.1579v-.1457l.1275-1.706.2368-2.0947.2307-2.6957.0789-.7589.3764-.9107.7468-.4918.5828.2793.4797.686-.0668.4433-.2853 1.8517-.5586 2.9021-.3643 1.9429h.2125l.2429-.2429.9835-1.3053 1.6514-2.0643.7286-.8196.85-.9046.5464-.4311h1.0321l.759 1.1293-.34 1.1657-1.0625 1.3478-.8804 1.1414-1.2628 1.7-.7893 1.36.0729.1093.1882-.0183 2.8535-.607 1.5421-.2794 1.8396-.3157.8318.3886.091.3946-.3278.8075-1.967.4857-2.3072.4614-3.4364.8136-.0425.0304.0486.0607 1.5482.1457.6618.0364h1.621l3.0175.2247.7892.522.4736.6376-.079.4857-1.2142.6193-1.6393-.3886-3.825-.9107-1.3113-.3279h-.1822v.1093l1.0929 1.0686 2.0035 1.8092 2.5075 2.3314.1275.5768-.3218.4554-.34-.0486-2.2039-1.6575-.85-.7468-1.9246-1.621h-.1275v.17l.4432.6496 2.3436 3.5214.1214 1.0807-.17.3521-.6071.2125-.6679-.1214-1.3721-1.9246L14.38 17.959l-1.1414-1.9428-.1397.079-.674 7.2552-.3156.3703-.7286.2793-.6071-.4614-.3218-.7468.3218-1.4753.3886-1.9246.3157-1.53.2853-1.9004.17-.6314-.0121-.0425-.1397.0182-1.4328 1.9672-2.1796 2.9446-1.7243 1.8456-.4128.164-.7164-.3704.0667-.6618.4008-.5889Z"/></g>
</svg>"##,
        ),
        // Agent: Codex / OpenAI (official blossom knot mark, optically inset to [1.68..22.32])
        AGENT_CODEX => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#000">
  <g transform="translate(1.68,1.68) scale(0.86)"><path d="M22.2819 9.8211a5.9847 5.9847 0 0 0-.5157-4.9108 6.0462 6.0462 0 0 0-6.5098-2.9A6.0651 6.0651 0 0 0 4.9807 4.1818a5.9847 5.9847 0 0 0-3.9977 2.9 6.0462 6.0462 0 0 0 .7427 7.0966 5.98 5.98 0 0 0 .511 4.9107 6.051 6.051 0 0 0 6.5146 2.9001A5.9847 5.9847 0 0 0 13.2599 24a6.0557 6.0557 0 0 0 5.7718-4.2058 5.9894 5.9894 0 0 0 3.9977-2.9001 6.0557 6.0557 0 0 0-.7475-7.0729zm-9.022 12.6081a4.4755 4.4755 0 0 1-2.8764-1.0408l.1419-.0804 4.7783-2.7582a.7948.7948 0 0 0 .3927-.6813v-6.7369l2.02 1.1686a.071.071 0 0 1 .038.052v5.5826a4.504 4.504 0 0 1-4.4945 4.4944zm-9.6607-4.1254a4.4708 4.4708 0 0 1-.5346-3.0137l.142.0852 4.783 2.7582a.7712.7712 0 0 0 .7806 0l5.8428-3.3685v2.3324a.0804.0804 0 0 1-.0332.0615L9.74 19.9502a4.4992 4.4992 0 0 1-6.1408-1.6464zM2.3408 7.8956a4.485 4.485 0 0 1 2.3655-1.9728V11.6a.7664.7664 0 0 0 .3879.6765l5.8144 3.3543-2.0201 1.1685a.0757.0757 0 0 1-.071 0l-4.8303-2.7865A4.504 4.504 0 0 1 2.3408 7.872zm16.5963 3.8558L13.1038 8.364 15.1192 7.2a.0757.0757 0 0 1 .071 0l4.8303 2.7913a4.4944 4.4944 0 0 1-.6765 8.1042v-5.6772a.79.79 0 0 0-.407-.667zm2.0107-3.0231l-.142-.0852-4.7735-2.7818a.7759.7759 0 0 0-.7854 0L9.409 9.2297V6.8974a.0662.0662 0 0 1 .0284-.0615l4.8303-2.7866a4.4992 4.4992 0 0 1 6.6802 4.66zM8.3065 12.863l-2.02-1.1638a.0804.0804 0 0 1-.038-.0567V6.0742a4.4992 4.4992 0 0 1 7.3757-3.4537l-.142.0805L8.704 5.459a.7948.7948 0 0 0-.3927.6813zm1.0976-2.3654l2.602-1.4998 2.6069 1.4998v2.9994l-2.5974 1.4997-2.6067-1.4997Z"/></g>
</svg>"##,
        ),
        // Agent: Agy / Google Antigravity (levitating A-arch with optically reinforced rounded tips)
        AGENT_AGY => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#000">
  <path d="M12 2.8c1.92 0 3.06 1.44 3.88 3.36 1.06 2.48 2.02 5.42 3.14 8.26.82 2.08 1.68 3.74 2.64 4.86.44.52.38 1.28-.12 1.66-.48.36-1.16.32-1.64-.12-1.58-1.44-2.82-3.22-3.98-4.52-1.08-1.22-2.3-2.18-3.92-2.18s-2.84.96-3.92 2.18c-1.16 1.3-2.4 3.08-3.98 4.52-.48.44-1.16.48-1.64.12-.5-.38-.56-1.14-.12-1.66.96-1.12 1.82-2.78 2.64-4.86 1.12-2.84 2.08-5.78 3.14-8.26C8.94 4.24 10.08 2.8 12 2.8Z"/>
</svg>"##,
        ),
        // Agent: Gemini (4-way symmetric cubic-Bezier sparkle star inset to [1.75..22.25])
        AGENT_GEMINI => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#000">
  <path d="M12 1.75C12 7.29 16.71 12 22.25 12 16.71 12 12 16.71 12 22.25 12 16.71 7.29 12 1.75 12 7.29 12 12 7.29 12 1.75Z"/>
</svg>"##,
        ),
        // Agent: OpenCode (official bold frame + shaded inner bottom block)
        AGENT_OPENCODE => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M16 6H8v12h8V6zm4 16H4V2h16v20z"/>
  <rect x="8" y="10" width="8" height="8" fill-opacity="0.38"/>
</svg>"##,
        ),
        // Agent: Pi glyph (refined editorial pi centered on 24x24)
        AGENT_PI => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#000">
  <path d="M6.4 4.45h14.4c.44 0 .7.32.7.72v1.36c0 .4-.26.72-.7.72h-3.85v7.95c0 1.05.55 1.55 1.48 1.55.56 0 1.05-.12 1.48-.32.34-.16.69.06.69.44v1.45c0 .32-.18.58-.48.72-.68.32-1.52.51-2.46.51-2.38 0-3.66-1.36-3.66-3.9V7.25H9.95v6.45c0 2.48-.44 4.28-1.46 5.45-.28.32-.66.4-1.08.4H6.15c-.44 0-.7-.36-.52-.78.92-1.58 1.37-3.42 1.37-5.57V7.25H5.75c-.86 0-1.45.46-1.82 1.24-.16.34-.56.48-.9.32l-.4-.18c-.32-.16-.44-.54-.28-.88.78-1.84 2.16-3.3 4.05-3.3Z"/>
</svg>"##,
        ),
        // Agent: generic rounded-hex AI spark badge (24x24)
        AGENT_GENERIC => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <path d="M10.01 3.55Q12 2.4 13.99 3.55L18.32 6.05Q20.31 7.2 20.31 9.5L20.31 14.5Q20.31 16.8 18.32 17.95L13.99 20.45Q12 21.6 10.01 20.45L5.68 17.95Q3.69 16.8 3.69 14.5L3.69 9.5Q3.69 7.2 5.68 6.05Z" stroke="#000" stroke-width="1.85" stroke-linejoin="round"/>
  <path d="M12 6.75C12 9.65 14.35 12 17.25 12 14.35 12 12 14.35 12 17.25 12 14.35 9.65 12 6.75 12 9.65 12 12 9.65 12 6.75Z" fill="#000"/>
</svg>"##,
        ),
        // Codicon: terminal
        TERMINAL => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M1.5 2h13l.5.5v11l-.5.5h-13l-.5-.5v-11l.5-.5zM2 3v10h12V3H2zm2.146 2.146l.708-.707L7.707 7.293v.707L4.854 10.854l-.708-.708L6.646 7.646 4.146 5.146zM8 10h4v1H8v-1z"/>
</svg>"##,
        ),
        // Codicon: files (Explorer, stacked two-document icon with 1px+ inset margin)
        FILES => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M13.71 4.29l-3-3L10 1H5L4 2v10l1 1h8l1-1V5l-.29-.71zM13 12H5V2h4v4h4v6zm-3-7V2.41L12.59 5H10zM3 4H2v10l1 1h9v-1H3V4z"/>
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
        // 2x2 four-pane rounded-cell grid icon (1px+ inset margin)
        SPLIT_GRID => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.1">
  <rect x="2" y="2" width="4.75" height="4.75" rx="1"/>
  <rect x="9.25" y="2" width="4.75" height="4.75" rx="1"/>
  <rect x="2" y="9.25" width="4.75" height="4.75" rx="1"/>
  <rect x="9.25" y="9.25" width="4.75" height="4.75" rx="1"/>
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
        // Codicon: layout-panel (filled, divider aligned identically to LAYOUT_PANEL_OFF at y=9)
        LAYOUT_PANEL => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M2 2h12l.5.5v11l-.5.5H2l-.5-.5v-11L2 2zm.5 1v6h11V3h-11z"/>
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
        // Codicon: folder-opened (left/top/bottom edges locked to FOLDER at x=1.5..14.5, y=2..13.5)
        FOLDER_OPENED => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1" stroke-linejoin="round" stroke-linecap="round">
  <path d="M2 13V2.5h4.1l1.4 1.5H13v2.5"/>
  <path d="M2 13l1.15-6.5H14L12.85 13H2z"/>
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
        // Codicon: file-code (centered <> with clean clearance from document walls)
        FILE_CODE => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M13.71 4.29l-3-3L10 1H4L3 2v12l1 1h9l1-1V5l-.29-.71zM13 14H4V2h5v4h4v8zm-3-9V2.41L12.59 5H10z"/>
  <path fill="none" stroke="#000" stroke-width="1.05" stroke-linecap="round" stroke-linejoin="round" d="M7.35 8.15L5.45 10.05L7.35 11.95M9.65 8.15L11.55 10.05L9.65 11.95"/>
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
        // Codicon: cloud-upload (smooth tangent cloud, centered at 8,8 in 16x16)
        CLOUD_UPLOAD => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.15" stroke-linecap="round" stroke-linejoin="round">
  <path d="M4.4 10.7A2.45 2.45 0 0 1 4.75 5.83A3.35 3.35 0 0 1 11.41 6.25A2.25 2.25 0 0 1 11.9 10.7"/>
  <path d="M8 12.95V6.95M5.8 9.15L8 6.95L10.2 9.15"/>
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
        // Codicon: trash (centered at 8,8)
        TRASH => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M10.5 3.5h3v1h-1v9l-1 1h-7l-1-1v-9h-1v-1h3v-1a1 1 0 0 1 1-1h3a1 1 0 0 1 1 1v1zm-1-1h-3v1h3v-1zm-5 11h7v-9h-7v9zm2-8h-1v7h1v-7zm2 0h-1v7h1v-7zm2 0h-1v7h1v-7z"/>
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
        // Codicon: plug (connect server, centered at 8,8)
        PLUG => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M6.5 1.5h-1v3H4l-.5.5v3a4.5 4.5 0 0 0 4 4.47V14.5h1v-2.03a4.5 4.5 0 0 0 4-4.47V5l-.5-.5h-1.5v-3h-1v3h-3v-3zm-2 4h7V8a3.5 3.5 0 1 1-7 0V5.5z"/>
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
        // Codicon: cloud-download (smooth tangent cloud, centered at 8,8 with arrowhead clearance)
        CLOUD_DOWNLOAD => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.15" stroke-linecap="round" stroke-linejoin="round">
  <path d="M4.4 10.7A2.45 2.45 0 0 1 4.75 5.83A3.35 3.35 0 0 1 11.41 6.25A2.25 2.25 0 0 1 11.9 10.7"/>
  <path d="M8 6.75V12.95M5.9 10.85L8 12.95L10.1 10.85"/>
</svg>"##,
        ),
        // Codicon: new-file (1px+ margin on all 4 sides)
        NEW_FILE => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1" stroke-linecap="round" stroke-linejoin="round">
  <path d="M8 14H2.5V2h6l3 3v3"/>
  <path d="M8.5 2v3h3"/>
  <path d="M12 9.75v4.5M9.75 12h4.5"/>
</svg>"##,
        ),
        // Codicon: new-folder (1px+ margin on all 4 sides, aligned with FOLDER)
        NEW_FOLDER => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1" stroke-linecap="round" stroke-linejoin="round">
  <path d="M8 13H2V2.5h4.1L7.5 4h6v4"/>
  <path d="M12 9.75v4.5M9.75 12h4.5"/>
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
        // Codicon: screen-full (cohesive 1px inner frame matching outer corner brackets)
        SCREEN_FULL => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M4 4.5h8v7H4v-7zm1 1v5h6v-5H5zM2.5 5.5h-1V2.5l.5-.5h3v1H2.5v2.5zm12-3v3h-1V3H11V2h3l.5.5zm-1 8h1v3l-.5.5h-3v-1h2.5v-2.5zm-11 2.5H5v1H2l-.5-.5v-3h1V13z"/>
</svg>"##,
        ),
        // Codicon-style 16x16 gamepad (inset >= 1.2px on all 4 sides)
        GAMEPAD => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M4.2 3.8h7.6a2.2 2.2 0 0 1 2.14 1.75l.74 3.72A2.05 2.05 0 0 1 12.67 12c-.78 0-1.49-.44-1.84-1.14L10.1 9.5H5.9l-.73 1.36A2.05 2.05 0 0 1 3.33 12a2.05 2.05 0 0 1-2.01-2.73l.74-3.72A2.2 2.2 0 0 1 4.2 3.8zm0 1a1.2 1.2 0 0 0-1.16.95l-.74 3.72A1.05 1.05 0 0 0 3.33 11c.4 0 .76-.22.94-.58L5.3 8.5h5.4l1.03 1.92c.18.36.54.58.94.58a1.05 1.05 0 0 0 1.03-1.53l-.74-3.72a1.2 1.2 0 0 0-1.16-.95H4.2zM5 5.5h.9v.9h.9v.9h-.9v.9H5v-.9h-.9v-.9H5v-.9zm4.95.6a.65.65 0 1 1 0 1.3.65.65 0 0 1 0-1.3zm1.65.9a.65.65 0 1 1 0 1.3.65.65 0 0 1 0-1.3z"/>
</svg>"##,
        ),
        // Codicon: globe
        GLOBE => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M8 1a7 7 0 1 0 0 14A7 7 0 0 0 8 1zm0 1a6 6 0 0 1 5.65 4H10.9c-.24-1.56-.8-2.93-1.56-3.85A5.99 5.99 0 0 1 8 2zM6.66 2.15C5.9 3.07 5.34 4.44 5.1 6H2.35A6.01 6.01 0 0 1 6.66 2.15zM2.08 7h2.94c-.06.33-.09.66-.09 1s.03.67.09 1H2.08A5.9 5.9 0 0 1 2 8c0-.34.03-.67.08-1zm.27 3H5.1c.24 1.56.8 2.93 1.56 3.85A6.01 6.01 0 0 1 2.35 10zM8 14c-.98 0-1.88-1.5-2.16-4h4.32c-.28 2.5-1.18 4-2.16 4zm-2.2-5c-.06-.33-.1-.66-.1-1s.04-.67.1-1h4.4c.06.33.1.66.1 1s-.04.67-.1 1H5.8zm.04-3C6.12 3.5 7.02 2 8 2s1.88 1.5 2.16 4H5.84zm3.5 7.85c.76-.92 1.32-2.29 1.56-3.85h2.75a6.01 6.01 0 0 1-4.31 3.85zM13.92 9h-2.94c.06-.33.09-.66.09-1s-.03-.67-.09-1h2.94c.05.33.08.66.08 1s-.03.67-.08 1z"/>
</svg>"##,
        ),
        // Codicon: arrow-left (centered at 8,8)
        ARROW_LEFT => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M6.646 3.293l.708.708L3.854 7.5H13.707v1H3.854l3.5 3.5-.708.708L2.293 8.354v-.708l4.353-4.353z"/>
</svg>"##,
        ),
        // Codicon: arrow-right (centered at 8,8)
        ARROW_RIGHT => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M9.354 3.293l-.708.708L12.146 7.5H2.293v1h9.853l-3.5 3.5.708.708 4.353-4.354v-.708L9.354 3.293z"/>
</svg>"##,
        ),
        // macOS Pop-Up button up/down chevron pair (uniform 1.25px optical stroke weight)
        CHEVRONS_UP_DOWN => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M8 2.4l3.35 3.35-.88.88L8 4.16 5.53 6.63l-.88-.88L8 2.4zm0 11.2l-3.35-3.35.88-.88L8 11.84l2.47-2.47.88.88L8 13.6z"/>
</svg>"##,
        ),
        // Offline server badge icon (uniform stroke weight matching SERVER)
        SERVER_OFFLINE => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path fill-rule="evenodd" clip-rule="evenodd" d="M2 2.5l.5-.5h11l.5.5v4l-.5.5H8.56l-1-1H13V3H3v3h2.44l-1 1H2.5L2 6.5v-4zm0 7l.5-.5h4.94l1 1H3v3h10v-3h-2.44l-1-1h3.94l.5.5v4l-.5.5h-11l-.5-.5v-4z"/>
  <path d="M2.35 1.65l12 12-.7.7-12-12 .7-.7z"/>
</svg>"##,
        ),
        // Music player icons (clean 16x16 Codicon proportions)
        MUSIC_NOTE => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path d="M6 12.25a2.25 2.25 0 1 1-1-1.87V3.6l8-1.45v7.6a2.25 2.25 0 1 1-1-1.87V4.45L6 5.54v6.71z"/>
</svg>"##,
        ),
        PLAY => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <path d="M4.2 2.65a.65.65 0 0 1 .98-.56l8.4 5.35a.65.65 0 0 1 0 1.12l-8.4 5.35a.65.65 0 0 1-.98-.56V2.65z"/>
</svg>"##,
        ),
        PAUSE => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <rect x="3.5" y="2.5" width="3.2" height="11" rx="0.9"/>
  <rect x="9.3" y="2.5" width="3.2" height="11" rx="0.9"/>
</svg>"##,
        ),
        SKIP_PREV => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <rect x="2.75" y="3" width="1.5" height="10" rx="0.5"/>
  <path d="M12.6 3.1a.6.6 0 0 1 .9.52v8.76a.6.6 0 0 1-.9.52L5.5 8.52a.6.6 0 0 1 0-1.04l7.1-4.38z"/>
</svg>"##,
        ),
        SKIP_NEXT => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000">
  <rect x="11.75" y="3" width="1.5" height="10" rx="0.5"/>
  <path d="M3.4 3.1a.6.6 0 0 0-.9.52v8.76a.6.6 0 0 0 .9.52l7.1-4.38a.6.6 0 0 0 0-1.04L3.4 3.1z"/>
</svg>"##,
        ),
        VOLUME => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round">
  <path fill="#000" stroke="none" d="M2.2 6h2.6l3.4-2.8v9.6L4.8 10H2.2a.7.7 0 0 1-.7-.7V6.7a.7.7 0 0 1 .7-.7z"/>
  <path d="M10.4 5.6a3.2 3.2 0 0 1 0 4.8"/>
  <path d="M12.2 3.8a5.6 5.6 0 0 1 0 8.4"/>
</svg>"##,
        ),
        VOLUME_MUTE => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round">
  <path fill="#000" stroke="none" d="M2.2 6h2.6l3.4-2.8v9.6L4.8 10H2.2a.7.7 0 0 1-.7-.7V6.7a.7.7 0 0 1 .7-.7z"/>
  <path d="M10.5 5.8l4 4.4M14.5 5.8l-4 4.4"/>
</svg>"##,
        ),
        REPEAT => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round">
  <path d="M11.5 2.5l2 2-2 2"/>
  <path d="M2.5 7.5V6a1.5 1.5 0 0 1 1.5-1.5h9.5"/>
  <path d="M4.5 13.5l-2-2 2-2"/>
  <path d="M13.5 8.5V10a1.5 1.5 0 0 1-1.5 1.5H2.5"/>
</svg>"##,
        ),
        SHUFFLE => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round">
  <path d="M11.8 2.8l2 2-2 2"/>
  <path d="M11.8 9.2l2 2-2 2"/>
  <path d="M2.2 4.8h2.6l5.4 6.4h3.5"/>
  <path d="M2.2 11.2h2.6l1.8-2.1M9.2 6.5l1-1.7h3.5"/>
</svg>"##,
        ),
        RADIO => Some(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round">
  <circle cx="8" cy="8.5" r="1.4" fill="#000" stroke="none"/>
  <path d="M5.4 11.1a3.7 3.7 0 0 1 0-5.2M10.6 5.9a3.7 3.7 0 0 1 0 5.2"/>
  <path d="M3.4 13.1a6.5 6.5 0 0 1 0-9.2M12.6 3.9a6.5 6.5 0 0 1 0 9.2"/>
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
